// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures and light profiles from files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use image::{ColorType, DynamicImage, ImageReader};
use orrastra_geometry::{Bench, Dots, Formula, Math, MathTwo, Picture, RowMath, ValueKind, Wrap, light};

use super::values;
use crate::{Call, Data, NodeCode, Reads, Sort};

pub(super) const CODES: &[NodeCode] = &[
    file("value_ies", &[Reads::File("file")], lamp),
    file("value_image", &[Reads::File("image")], picture),
    file("value_image_info", &[Reads::File("image")], info),
];

/// A type that reads a file.
pub(crate) const fn file(of: &'static str, reads: &'static [Reads], work: super::Work) -> NodeCode {
    NodeCode {
        sort: Sort::Rows,
        ..super::quick_reads(of, reads, work)
    }
}

/// Where the file is that is wired in or typed. None while no name is given.
pub(super) fn chosen(call: &Call, id: &str) -> Result<Option<PathBuf>> {
    match call.texts(id).next() {
        Some(name) if name.trim().is_empty() => Ok(None),
        Some(name) => call.file_named(name).map(Some),
        None => typed(call, id),
    }
}

/// Where the typed file is. None while no name is given.
pub(crate) fn typed(call: &Call, id: &str) -> Result<Option<PathBuf>> {
    match call.word(id).trim() {
        "" => Ok(None),
        _ => call.file(id).map(Some),
    }
}

const MOST_DOTS: u64 = 8192 * 8192;
/// Bytes of a light profile. Real ones have some thousand.
const MOST_PROFILE: u64 = 16 << 20;

/// `screen`: its colors are as a screen gets them.
pub(crate) fn read(bench: &Bench, path: &Path, screen: bool) -> Result<Picture> {
    let said = path.display();
    let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if ending == "hdr" {
        let long = std::fs::metadata(path)?.len();
        ensure!(long <= 5 * MOST_DOTS, "{said} is too big for a picture");
        bench.needs(long)?;
        return radiance(bench, &std::fs::read(path)?).with_context(|| format!("Can't read {said}"));
    }
    let open = || Ok::<_, anyhow::Error>(ImageReader::open(path)?.with_guessed_format()?);
    let [wide, high] = match open()?.into_dimensions() {
        Ok((wide, high)) => [wide, high].map(u64::from),
        Err(why) => bail!("{said} is no picture that can be read here (PNG, JPEG, BMP, WebP or Radiance HDR): {why}"),
    };
    ensure!(wide * high > 0, "{said} is an empty picture");
    let of_million = MOST_DOTS / 1_000_000;
    ensure!(
        wide * high <= MOST_DOTS,
        "{said} has more than {of_million} million dots"
    );
    bench.needs(24 * wide * high)?;
    let mut open = open()?;
    open.no_limits(); // the size was looked at above
    let mut made = open.decode().with_context(|| format!("Can't read {said}"))?;
    made.apply_orientation(image::metadata::Orientation::FlipVertical); // the first row of a file is the top one
    let deep = !matches!(
        made.color(),
        ColorType::L8 | ColorType::La8 | ColorType::Rgb8 | ColorType::Rgba8
    );
    let dots = if deep {
        Dots::Reals(numbers(&made, screen))
    } else {
        Dots::Bytes {
            all: made.into_rgba8().pixels().map(|dot| dot.0).collect::<Vec<_>>().into(),
            screen,
        }
    };
    Ok(Picture::new(wide as usize, dots))
}

/// Dots of 16 bits or more.
fn numbers(picture: &DynamicImage, screen: bool) -> Vec<[f32; 4]> {
    let all = picture.to_rgba32f();
    let dot = |[r, g, b, a]: [f32; 4]| match screen {
        true => [light(r), light(g), light(b), a],
        false => [r, g, b, a],
    };
    all.pixels().map(|p| dot(p.0)).collect()
}

/// A picture of Radiance: light itself, each dot three bytes and one that says how big they are.
fn radiance(bench: &Bench, all: &[u8]) -> Result<Picture> {
    let broken = "it is no Radiance picture, or it is broken";
    ensure!(all.starts_with(b"#?RADIANCE") || all.starts_with(b"#?RGBE"), broken);
    let end = all.windows(2).position(|two| two == b"\n\n").context(broken)? + 2;
    let line = all[end..].iter().position(|b| *b == b'\n').context(broken)?;
    let size = std::str::from_utf8(&all[end..end + line])?;
    let words: Vec<&str> = size.split_whitespace().collect();
    let ["-Y", high, "+X", wide] = words[..] else {
        bail!("its rows are in an order that can't be read here ({size})");
    };
    let (wide, high) = (wide.parse::<u32>()? as usize, high.parse::<u32>()? as usize);
    ensure!(
        wide > 0 && high > 0 && wide as u64 * high as u64 <= MOST_DOTS,
        "it is empty or too big"
    );
    bench.needs(16 * wide as u64 * high as u64)?;
    let mut rest = &all[end + line + 1..];
    let mut dots = vec![[0.0; 4]; wide * high];
    let mut row = vec![[0u8; 4]; wide];
    for line in dots.chunks_mut(wide).rev() {
        let packed = [2, 2, (wide >> 8) as u8, wide as u8];
        if (8..32768).contains(&wide) && rest.starts_with(&packed) {
            rest = &rest[4..];
            for k in 0..4 {
                let mut x = 0;
                while x < wide {
                    // more than 128: one byte so many times; else so many bytes
                    let many = usize::from(*rest.first().context(broken)?);
                    let (many, again) = if many > 128 { (many - 128, true) } else { (many, false) };
                    let takes = if again { 1 } else { many };
                    ensure!(many > 0 && x + many <= wide && rest.len() > takes, broken);
                    for (i, dot) in row[x..x + many].iter_mut().enumerate() {
                        dot[k] = rest[1 + if again { 0 } else { i }];
                    }
                    rest = &rest[1 + takes..];
                    x += many;
                }
            }
        } else {
            ensure!(rest.len() >= 4 * wide, broken);
            row.copy_from_slice(rest[..4 * wide].as_chunks::<4>().0);
            rest = &rest[4 * wide..];
        }
        for (dot, [r, g, b, e]) in line.iter_mut().zip(&row) {
            let much = if *e > 0 {
                libm::scalbn(1.0, i32::from(*e) - 136) as f32
            } else {
                0.0
            };
            *dot = [f32::from(*r), f32::from(*g), f32::from(*b), 0.0].map(|x| (x + 0.5) * much);
            dot[3] = 1.0;
        }
    }
    Ok(Picture::new(wide, Dots::Reals(dots)))
}

fn picture(call: &Call) -> Result<Vec<Data>> {
    let Some(path) = chosen(call, "image")? else {
        return values([Formula::fixed(&[1.0; 3], ValueKind::Color), 1.0.into()]);
    };
    let at = call.wired("at", ValueKind::Vector);
    let at = at.unwrap_or_else(|| Formula::attribute_or("uv", &Formula::attribute_or("obj_own", &Formula::place())));
    let picture = read(call.bench, &path, call.word("holds") != "data")?;
    let wrap = match call.word("outside") {
        "hold the edge" => Wrap::Extend,
        "nothing outside" => Wrap::Clip,
        "mirror" => Wrap::Mirror,
        _ => Wrap::Repeat,
    };
    let how = RowMath::picture(Arc::new(picture), wrap, call.on("smooth"));
    let dot = Formula::rows(how, &[&at.sized(3)], ValueKind::Several(4));
    let [r, g, b, a] = dot.picks();
    values([Formula::join([r, g, b]).named(ValueKind::Color), a])
}

fn info(call: &Call) -> Result<Vec<Data>> {
    let (mut wide, mut high, mut see_through) = (0.0, 0.0, false);
    if let Some(path) = chosen(call, "image")? {
        let picture = read(call.bench, &path, false)?;
        [wide, high] = picture.size().map(|x| x as f64);
        see_through = picture.see_through();
    }
    values([
        Formula::fixed(&[wide], ValueKind::Whole),
        Formula::fixed(&[high], ValueKind::Whole),
        (if high > 0.0 { wide / high } else { 1.0 }).into(),
        Formula::yes(see_through),
    ])
}

/// From candela to the watts of white light that lamps are given in, as Cycles counts them.
const WATTS: f64 = 4.0 * std::f64::consts::PI / 177.83;
/// A profile as a picture: every 5 degrees round, every degree from down to up.
const PROFILE: [usize; 2] = [73, 181];

/// How much light a real lamp sends each way, as its maker measured it.
fn lamp(call: &Call) -> Result<Vec<Data>> {
    let strength = call.value("strength");
    let Some(path) = typed(call, "file")? else {
        return values([strength]);
    };
    let long = std::fs::metadata(&path)?.len();
    ensure!(
        long <= MOST_PROFILE,
        "{} is too big for a light profile",
        path.display()
    );
    call.bench.needs(6 * long)?;
    let bytes = std::fs::read(&path)?;
    let text: String = bytes.into_iter().map(char::from).collect(); // each byte a letter, as such old files have it
    let dots = profile(&text)?.into_iter().map(|x| [x as f32; 4]).collect();
    let picture = Picture::new(PROFILE[0], Dots::Reals(dots));
    let [x, y, z] = call.place("direction").unit().picks();
    let turn = x.with(MathTwo::Arctangent, y) / std::f64::consts::TAU;
    let round = [
        turn.math(Math::Fraction),
        (-z).math(Math::Arccosine) / std::f64::consts::PI,
    ];
    // from the middle of the first dot to the middle of the last
    let [u, v] = std::array::from_fn(|k| (&round[k] * (PROFILE[k] - 1) as f64 + 0.5) / PROFILE[k] as f64);
    let how = RowMath::picture(Arc::new(picture), Wrap::Extend, true);
    let much = Formula::rows(how, &[&Formula::join([u, v, 0.0.into()])], ValueKind::Several(4));
    values([much.pick(0) * strength])
}

/// A light profile of the IESNA (LM-63, type C): the first row straight down, the first in each row towards y and then round by x.
fn profile(text: &str) -> Result<Vec<f64>> {
    let broken = "This light profile is broken";
    let mut lines = text.lines().map(str::trim);
    let tilt = lines.find_map(|line| Some(line.to_uppercase().strip_prefix("TILT=")?.trim().to_string()));
    let tilt = tilt.context("This is no IES light profile: it has no TILT line")?;
    let rest = lines.collect::<Vec<_>>().join(" ").replace(',', " ");
    let all: Result<Vec<f64>, _> = rest.split_whitespace().map(str::parse).collect();
    let all = all.context(broken)?;
    let mut all = &all[..];
    if tilt == "INCLUDE" {
        let many = *all.get(1).context(broken)?;
        ensure!((0.0..1e6).contains(&many), broken);
        all = all.get(2 + 2 * many as usize..).context(broken)?;
    }
    ensure!(all.len() > 13, broken);
    ensure!(all[5] == 1.0, "Only light profiles of type C can be read");
    let (much, [many, turns]) = (all[2] * all[10] * all[11] * WATTS, [all[3], all[4]]);
    ensure!((1.0..4e6).contains(&many) && (1.0..4e6).contains(&turns), broken);
    let (many, turns) = (many as usize, turns as usize);
    let rest = &all[13..];
    ensure!(rest.len() >= many + turns + many * turns, broken);
    let (down, rest) = rest.split_at(many);
    let (round, rest) = rest.split_at(turns);
    let rows = rest.chunks(many).take(turns);
    let mut rows: Vec<Vec<f64>> = rows.map(|row| row.iter().map(|x| x * much).collect()).collect();
    let grows = |all: &[f64]| all.is_sorted_by(|a, b| a < b);
    ensure!(
        rows.iter().flatten().all(|x| x.is_finite()) && grows(down) && grows(round),
        broken
    );

    // a part of the way round, mirrored to all of it
    let (mut round, mut shift) = (round.to_vec(), 0.0);
    if turns > 1 {
        if round[0] >= 89.9 && round[turns - 1] <= 270.1 {
            round.iter_mut().for_each(|x| *x -= 90.0);
            shift = 90.0;
        }
        for whole in [180.0, 360.0] {
            if round[round.len() - 1] <= whole / 2.0 + 0.1 {
                let more: Vec<f64> = round.iter().rev().skip(1).map(|x| whole - x).collect();
                let back: Vec<Vec<f64>> = rows.iter().rev().skip(1).cloned().collect();
                round.extend(more);
                rows.extend(back);
            }
        }
    }
    let last = round.len() - 1;
    let full = round.len() > 2 && round[last] - round[0] >= 359.9;
    let [wide, high] = PROFILE;
    let mut made = Vec::with_capacity(wide * high);
    for v in 0..high {
        let row: Vec<f64> = rows.iter().map(|row| between(v as f64, down, row, [0.0; 2])).collect();
        let ends = if full { [row[last - 1], row[1]] } else { [0.0; 2] };
        made.extend((0..wide).map(|u| between((u as f64 * 5.0 - shift).rem_euclid(360.0), &round, &row, ends)));
    }
    Ok(made)
}

/// What is at `x` between the numbers `of` that are at these places: a curve through the four around it, as Cycles reads a
/// profile. 0 outside. `ends`: what comes before the first and after the last.
fn between(x: f64, places: &[f64], of: &[f64], ends: [f64; 2]) -> f64 {
    let many = places.len();
    if many == 1 {
        return of[0];
    }
    if x < places[0] - 1e-9 || x > places[many - 1] + 1e-9 {
        return 0.0;
    }
    let k = places.partition_point(|p| *p <= x).clamp(1, many - 1) - 1;
    let t = ((x - places[k]) / (places[k + 1] - places[k])).clamp(0.0, 1.0);
    let (a, b, c) = (if k > 0 { of[k - 1] } else { ends[0] }, of[k], of[k + 1]);
    let d = of.get(k + 2).copied().unwrap_or(ends[1]);
    let curve = ((d + 3.0 * (b - c) - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d)) * t + (c - a);
    (0.5 * curve * t + b).max(0.0)
}
