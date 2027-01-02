// SPDX-License-Identifier: GPL-3.0-or-later
//! What a part is like inside: rings of wood, layers of stone, a hollow hull with ribs, bars that are cast in, a core.

use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::{
    Bar, Bend, Change, Contour, Gauge, Inside, Material, Operation, Probe, Seam, Shape, ShapeKind, Spot, add, cross,
    dot, scale, unit,
};

use super::{P3, ZERO, change, changed, shape, straight};
use crate::{Call, Data};

/// The most bars and ribs one node makes.
const BARS: usize = 64;
const RIBS: f64 = 256.0;

/// So far along a line.
fn along(a: P3, b: P3, by: f64) -> P3 {
    add(a, scale(b, by))
}

/// How far a box reaches along a line, from the middle of everything.
fn span([low, high]: [P3; 2], way: P3) -> [f64; 2] {
    let ends = |pick: fn(f64, f64) -> f64| (0..3).map(|k| pick(low[k] * way[k], high[k] * way[k])).sum();
    [ends(f64::min), ends(f64::max)]
}

/// The longest stretch of a line that is this deep inside, to a thousandth of its length.
fn stretch(probe: &mut Probe, from: P3, way: P3, [first, last]: [f64; 2], deep: f64) -> Option<[f64; 2]> {
    const MANY: usize = 512;
    let mut inside = |t: f64| probe.value(along(from, way, t)) <= -deep;
    let at = |i: usize| first + (last - first) * i as f64 / MANY as f64;
    let (mut best, mut start) = (None::<[usize; 2]>, None);
    for i in 0..=MANY {
        if inside(at(i)) {
            let from = *start.get_or_insert(i);
            if best.is_none_or(|[a, b]| i - from > b - a) {
                best = Some([from, i]);
            }
        } else {
            start = None;
        }
    }
    let [a, b] = best?;
    let mut end = |mut inner: f64, mut outer: f64| {
        for _ in 0..30 {
            let middle = 0.5 * (inner + outer);
            if inside(middle) { inner = middle } else { outer = middle }
        }
        // what goes all the way through comes out of the surface there
        if deep == 0.0 { outer } else { inner }
    };
    Some([
        if a > 0 { end(at(a), at(a - 1)) } else { first },
        if b < MANY { end(at(b), at(b + 1)) } else { last },
    ])
}

/// What says what a shape is made of, taken off it: the outermost first.
fn bare(shape: Arc<Shape>) -> (Arc<Shape>, Vec<Change>) {
    let (mut shape, mut off) = (shape, vec![]);
    while let ShapeKind::Changed {
        of,
        change: change @ (Change::Material(_) | Change::Inside(_) | Change::Coat),
    } = &shape.kind
    {
        off.push(change.clone());
        shape = of.clone();
    }
    (shape, off)
}

pub(super) fn interior(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let gauge = Gauge::new(&of);
    let around = gauge.bounds();
    let [low, high] = around;
    let long: P3 = std::array::from_fn(|k| high[k] - low[k]);
    let longest = long.iter().copied().fold(0.0, f64::max);
    ensure!(longest <= 500.0, "The shape has no end: cut it with another one first");
    let mut axis: P3 = call.numbers("axis");
    if dot(axis, axis) < 1e-18 {
        let first = long.iter().position(|x| *x == longest).unwrap_or(0);
        axis = std::array::from_fn(|k| if k == first { 1.0 } else { 0.0 });
    }
    let axis = unit(axis);
    let origin = add(scale(add(low, high), 0.5), call.numbers("origin"));
    let [spacing, size, wall] = ["spacing", "size", "wall"].map(|id| call.number(id));
    let kind = call.word("kind");
    ensure!(
        spacing > 0.0 || matches!(kind, "ribs" | "core"),
        "It needs a spacing above 0"
    );
    if let "rings" | "layers" = kind {
        ensure!(
            gauge.materials().iter().any(|part| part.bar.is_none()),
            "Rings and layers belong to a part: put a Physical Material node before this one"
        );
        let rings = kind == "rings";
        return change(
            call,
            Change::Inside(Inside {
                rings,
                axis,
                origin,
                spacing,
            }),
        );
    }

    let mut probe = gauge.probe();
    let beside = if axis[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = unit(cross(beside, axis));
    let axes = [u, cross(axis, u), axis];
    let foot = along(origin, axis, -dot(origin, axis)); // the axis goes through here
    let through = stretch(&mut probe, foot, axis, span(around, axis), 0.0);
    let [start, end] = through.context("The axis misses the part: set an offset")?;
    let made = match kind {
        "ribs" => ribs(
            call,
            of,
            foot,
            axes,
            [start, end],
            longest,
            long.iter().copied().fold(f64::MAX, f64::min),
        )?,
        "rebar" | "core" => {
            ensure!(size > 0.0, "The bars need a size above 0");
            let r = 0.5 * size;
            let is_core = kind == "core";
            let deep = if is_core { 0.0 } else { wall.max(0.0) };
            let mut lines = vec![foot];
            if !is_core {
                let middle = along(foot, axis, 0.5 * (start + end));
                let mut rows = |way: P3| -> Result<Vec<f64>> {
                    let from = along(middle, way, -dot(middle, way));
                    let room = stretch(&mut probe, from, way, span(around, way), deep + r);
                    let [a, b] =
                        room.context("The part is too thin for bars this deep inside: make the wall thinner")?;
                    let many = (((b - a) / spacing).floor() + 1.0).max(2.0);
                    ensure!(many <= BARS as f64, "More than {BARS} bars: make the spacing wider");
                    let last = many - 1.0;
                    Ok((0..many as u32).map(|i| a + (b - a) * f64::from(i) / last).collect())
                };
                let (first, second) = (rows(axes[0])?, rows(axes[1])?);
                ensure!(
                    first.len() * second.len() <= BARS,
                    "More than {BARS} bars: make the spacing wider"
                );
                let line = |a: &f64, b: &f64| along(scale(axes[0], *a), axes[1], *b);
                lines = first
                    .iter()
                    .flat_map(|a| second.iter().map(move |b| line(a, b)))
                    .collect();
            }
            let mut found = vec![];
            for line in lines {
                let Some([a, b]) = stretch(&mut probe, line, axis, [start, end], deep) else {
                    continue;
                };
                // all of it, not only its middle line: at the corners of a round column there is no room
                let mut fits = || {
                    (0..9).all(|i| {
                        let t = a + r + (b - a - 2.0 * r) * f64::from(i) / 8.0;
                        probe.value(along(line, axis, t)) <= 1e-6 - deep - r
                    })
                };
                if is_core || b - a > 2.0 * r && fits() {
                    found.push((along(line, axis, 0.5 * (a + b)), b - a));
                }
            }
            let bars = bars(call, &found, axes, r, is_core);
            ensure!(
                !bars.is_empty(),
                "No bar fits inside: make the wall or the bars thinner, or set an offset"
            );
            // where a bar comes out of the part its end is its own
            let cast = cut(call, of, bars.clone());
            let kind = ShapeKind::Joined {
                a: one(call, bars),
                b: vec![cast],
                how: Operation::Union,
                seam: Seam::SHARP,
            };
            shape(call, kind)
        }
        other => bail!("There is no interior {other}"),
    };
    probe.check()?;
    Ok(vec![Data::Field(made)])
}

fn cut(call: &Call, a: Arc<Shape>, b: Vec<Arc<Shape>>) -> Arc<Shape> {
    let kind = ShapeKind::Joined {
        a,
        b,
        how: Operation::Subtract,
        seam: Seam::SHARP,
    };
    shape(call, kind)
}

fn one(call: &Call, mut all: Vec<Arc<Shape>>) -> Arc<Shape> {
    if all.len() == 1 {
        return all.remove(0);
    }
    let kind = ShapeKind::Joined {
        a: all.remove(0),
        b: all,
        how: Operation::Union,
        seam: Seam::SHARP,
    };
    shape(call, kind)
}

fn bars(call: &Call, all: &[(P3, f64)], axes: [P3; 3], r: f64, is_core: bool) -> Vec<Arc<Shape>> {
    let make = |(i, (at, long)): (usize, &(P3, f64))| {
        let bar = straight(Contour::Circle, [r, r], long / 2.0, Bend::default());
        let spot = Spot {
            at: *at,
            size: 1.0,
            axes,
        };
        let bar = shape(call, ShapeKind::Placed(spot, shape(call, ShapeKind::Pulled(bar))));
        let by = if all.len() == 1 {
            call.id().clone()
        } else {
            format!("{}.{i}", call.id()).into()
        };
        let material = Material {
            by,
            name: call.word("material").into(),
            thickness: None,
            grain: ZERO,
            bar: Some(Bar {
                size: 2.0 * r,
                long: *long,
                is_core,
            }),
        };
        changed(call, bar, Change::Material(material.into()))
    };
    all.iter().enumerate().map(make).collect()
}

fn ribs(
    call: &Call,
    of: Arc<Shape>,
    foot: P3,
    axes: [P3; 3],
    [start, end]: [f64; 2],
    longest: f64,
    thinnest: f64,
) -> Result<Arc<Shape>> {
    let [spacing, size, wall] = ["spacing", "size", "wall"].map(|id| call.number(id));
    ensure!(wall > 0.0, "Ribs need a wall above 0");
    ensure!(
        2.0 * wall < thinnest,
        "The wall is as thick as the part: nothing is left hollow"
    );
    // the ribs are of the part itself
    let (of, said) = bare(of);
    let mut hollow = changed(call, of.clone(), Change::Offset(-wall));
    let many = ((end - start - 2.0 * wall) / spacing).floor();
    if spacing > 0.0 && size > 0.0 && many >= 1.0 {
        ensure!(many <= RIBS, "{many} ribs, {RIBS} is the most: make the spacing wider");
        let wide = 2.0 * longest;
        let first = start + 0.5 * (end - start - (many - 1.0) * spacing);
        let rib = straight(Contour::Box, [wide, wide], size / 2.0, Bend::default());
        let spot = Spot {
            at: along(foot, axes[2], first),
            size: 1.0,
            axes,
        };
        let rib = shape(call, ShapeKind::Placed(spot, shape(call, ShapeKind::Pulled(rib))));
        let array = Change::Array {
            count: many as u32,
            step: axes[2].map(|x| x * spacing),
        };
        hollow = cut(call, hollow, vec![changed(call, rib, array)]);
    }
    let made = cut(call, of, vec![hollow]);
    Ok(said
        .into_iter()
        .rev()
        .fold(made, |of, change| changed(call, of, change)))
}
