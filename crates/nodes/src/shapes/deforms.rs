// SPDX-License-Identifier: GPL-3.0-or-later
//! Shapes bent, waved, pushed and laid along curves.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::{Change, Deform, Gauge, Heights, ShapeKind};
use orrastra_scene::Value;

use super::{P3, ZERO, axis, change, list};
use crate::{Call, Data};

fn deform(call: &Call, deform: Deform) -> Result<Vec<Data>> {
    change(call, Change::Deform(deform))
}

/// The shape as it comes in: there is nothing to do.
fn as_it_is(call: &Call) -> Result<Vec<Data>> {
    Ok(vec![Data::Field(call.shape("field")?)])
}

/// The box around the shape that comes in.
fn bounds(call: &Call) -> Result<[P3; 2]> {
    Ok(Gauge::new(&call.shape("field")?).bounds())
}

/// Angles go over the whole length of the shape.
pub(super) fn simple(call: &Call) -> Result<Vec<Data>> {
    let axis = axis(call, "axis");
    let [low, high] = bounds(call)?;
    let long = (high[axis] - low[axis]).max(1e-6);
    let (angle, factor) = (call.number("angle").to_radians(), call.number("factor"));
    let (how, still) = match call.word("mode") {
        "twist" => (
            Deform::Twist {
                axis,
                rate: angle / long,
            },
            angle == 0.0,
        ),
        "taper" => (
            Deform::Taper {
                axis,
                rate: factor / long,
            },
            factor == 0.0,
        ),
        "stretch" => {
            let along = (1.0 + factor).max(0.05);
            let across = 1.0 / along.sqrt();
            (Deform::Stretch { axis, along, across }, factor == 0.0)
        }
        _ => {
            let toward = super::axis(call, "toward");
            ensure!(
                toward != axis,
                "A bend goes toward another axis than the one it runs along"
            );
            let radius = long / angle;
            (Deform::Bend { axis, toward, radius }, (angle / long).abs() < 1e-12)
        }
    };
    if still { as_it_is(call) } else { deform(call, how) }
}

pub(super) fn wave(call: &Call) -> Result<Vec<Data>> {
    let (axis, toward) = (axis(call, "axis"), super::axis(call, "toward"));
    ensure!(
        toward != axis,
        "A wave moves things along another axis than the one it runs along"
    );
    let (height, length) = (call.number("amplitude"), call.number("wavelength"));
    if height == 0.0 {
        return as_it_is(call);
    }
    deform(
        call,
        Deform::Wave {
            axis,
            toward,
            height,
            length,
            phase: call.number("phase").to_radians(),
        },
    )
}

pub(super) fn cage(call: &Call) -> Result<Vec<Data>> {
    let [low, high] = bounds(call)?;
    let margin = call.number("margin");
    let counts = call.numbers::<3>("counts").map(|x| x.round().clamp(2.0, 4.0) as usize);
    let moved: Option<Vec<P3>> = list(call.word("offsets"))?.iter().map(Value::numbers).collect();
    let moved = moved.context("The offsets are a list of [x, y, z]")?;
    let many: usize = counts.iter().product();
    let moved = if moved.is_empty() { vec![ZERO; many] } else { moved };
    ensure!(
        moved.len() == many,
        "A lattice of {counts:?} needs {many} offsets, not {}",
        moved.len()
    );
    let (low, high) = (low.map(|x| x - margin), high.map(|x| x + margin));
    deform(
        call,
        Deform::Cage {
            low,
            high,
            counts,
            moved,
        },
    )
}

/// Along the points of a curve: what is wired in has to be one, as it was made.
pub(super) fn along_curve(call: &Call) -> Result<Vec<Data>> {
    let (axis, curve) = (axis(call, "axis"), call.shape("curve")?);
    let ShapeKind::Sweep(sweep) = &curve.kind else {
        bail!("Wire a Spline, or a Curve to Tube with one line, straight into Curve");
    };
    deform(
        call,
        Deform::Curve {
            axis,
            points: sweep.line(),
        },
    )
}

pub(super) fn texture(call: &Call) -> Result<Vec<Data>> {
    let height = call.number("amplitude");
    let how = match call.word("source") {
        "image" if call.word("image").is_empty() => return as_it_is(call),
        "image" => Deform::Picture {
            height,
            picture: heights(&call.file("image")?)?.into(),
            wide: call.number("scale"),
            axis: axis(call, "axis"),
        },
        _ => Deform::Noise {
            height,
            scale: call.number("scale"),
            octaves: call.number("octaves") as u32,
            seed: call.number("seed") as i64,
        },
    };
    if height == 0.0 {
        as_it_is(call)
    } else {
        deform(call, how)
    }
}

/// A picture as heights: how bright it is, and 1 where it is brightest.
fn heights(path: &Path) -> Result<Heights> {
    let file = File::open(path).with_context(|| format!("The picture {} can't be opened", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().context("Only PNG pictures can be heights")?;
    let size = reader.output_buffer_size().context("The picture is too big")?;
    let mut bytes = vec![0; size];
    let info = reader.next_frame(&mut bytes)?;
    let wide = info.width as usize;
    ensure!(wide >= 2 && info.height >= 2, "The picture needs at least 2 x 2 pixels");
    let deep = info.bit_depth == png::BitDepth::Sixteen;
    let many = info.color_type.samples();
    let each = many * if deep { 2 } else { 1 };
    let pixels = bytes[..info.buffer_size()].chunks_exact(each);
    let grey = pixels.map(|pixel| {
        let all: [f32; 3] = std::array::from_fn(|k| {
            let k = if many < 3 { 0 } else { k };
            match deep {
                true => f32::from(u16::from_be_bytes([pixel[2 * k], pixel[2 * k + 1]])) / 65535.0,
                false => f32::from(pixel[k]) / 255.0,
            }
        });
        if many < 3 {
            return all[0];
        }
        // as bright as the color looks (sRGB), in whole steps as the old app had it
        let light = |x: f32| {
            if x <= 0.04045 {
                x / 12.92
            } else {
                libm::powf((x + 0.055) / 1.055, 2.4)
            }
        };
        let [r, g, b] = all.map(light);
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let grey = if y <= 0.003_130_8 {
            y * 12.92
        } else {
            1.055 * libm::powf(y, 1.0 / 2.4) - 0.055
        };
        (grey * 255.0).round() / 255.0
    });
    let mut all: Vec<f32> = grey.collect();
    let most = all.iter().fold(1e-12f32, |a, x| a.max(*x));
    all.iter_mut().for_each(|x| *x /= most);
    Ok(Heights { wide, all })
}
