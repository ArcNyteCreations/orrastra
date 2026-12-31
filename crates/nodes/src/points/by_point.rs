// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that work a new attribute out for each point from what it has.

use std::array::from_fn;

use anyhow::{Result, anyhow, ensure};
use orrastra_geometry::noise::{SEEDS, curl, noise, rand};
use orrastra_geometry::{Column, ColumnKind, Domain, Geometry, Loaded};

use super::{code, group, named};
use crate::{Call, Data, NodeCode, Reads, Sort};

pub(super) const CODES: &[NodeCode] = &[
    code("point_math", Sort::Rows, math),
    NodeCode {
        reads: &[Reads::TimeUnless0("speed")],
        ..code("point_noise", Sort::Rows, make_noise)
    },
    code("point_remap", Sort::Rows, remap),
];

/// Attributes that count as there, and how many numbers they have. All are 0 then, but colors, which are light gray.
fn expected(name: &str) -> Option<(usize, f32)> {
    match name {
        "Cd" => Some((3, 0.8)),
        "v" | "glow" | "N" => Some((3, 0.0)),
        "age" | "life" | "id" => Some((1, 0.0)),
        _ => None,
    }
}

/// An attribute of points as it is read here.
struct Read {
    column: Option<Column>,
    size: usize,
    without: f32,
}

impl Read {
    fn new(geometry: &Geometry, name: &str) -> Result<Read> {
        let column = geometry.points.get(name).cloned();
        if let Some(column) = &column {
            ensure!(column.kind != ColumnKind::Text, "{name} holds text, not numbers");
        }
        let expected = expected(name);
        let size = column.as_ref().map(Column::size).or(expected.map(|(size, _)| size));
        Ok(Read {
            size: size.ok_or_else(|| {
                let there: Vec<&str> = geometry.points.attributes.iter().map(|(name, _)| &**name).collect();
                anyhow!("The points have no {name}; they have {}", there.join(", "))
            })?,
            without: expected.map_or(0.0, |(_, x)| x),
            column,
        })
    }
}

type Row = [f32; 4];

/// Works `to` out for the points in the group: `each` gets the numbers of what is read and gives up to four, or one for all of them.
fn worked(
    call: &Call,
    geometry: &Geometry,
    to: &str,
    size: usize,
    reads: &[&Read],
    each: impl Fn(&[Row]) -> Row + Send + Sync + 'static,
) -> Result<Vec<Data>> {
    let had = geometry.points.get(to).cloned();
    let whole = had.as_ref().is_some_and(|c| c.kind == ColumnKind::Whole);
    ensure!(
        had.as_ref().is_none_or(|c| c.kind != ColumnKind::Text),
        "{to} holds text, not numbers"
    );
    let only = group(call, geometry, Domain::Point)?;
    let rest = expected(to).filter(|_| reads.iter().any(|r| r.column.is_none() && r.without > 0.0));
    let rest = rest.map_or(0.0, |(_, x)| x);
    let place = |all: &mut Vec<Column>, column: Column| {
        all.push(column);
        all.len() - 1
    };
    let mut from = vec![];
    let reads: Vec<(Option<usize>, usize, f32)> = reads
        .iter()
        .map(|r| (r.column.clone().map(|c| place(&mut from, c)), r.size, r.without))
        .collect();
    let (only, old) = (only.map(|c| place(&mut from, c)), had.map(|c| place(&mut from, c)));
    // there is always one, whose rows count
    place(
        &mut from,
        geometry.points.get("P").expect("points have a place").clone(),
    );
    let name = to.to_string();
    let run = move |all: &[Loaded]| -> Result<Vec<f32>> {
        let many = all.last().expect("the places").len() / 3;
        let mut made = Vec::with_capacity(many * size);
        let mut rows = vec![[0.0; 4]; reads.len()];
        for i in 0..many {
            if only.is_some_and(|only| all[only][i] == 0.0) {
                match old {
                    Some(old) => made.extend_from_slice(&all[old][i * size..][..size]),
                    None => made.extend((0..size).map(|_| rest)),
                }
                continue;
            }
            for (row, (column, size, without)) in rows.iter_mut().zip(&reads) {
                *row = [*without; 4];
                if let Some(column) = column {
                    row[..*size].copy_from_slice(&all[*column][i * size..][..*size]);
                }
            }
            made.extend_from_slice(&each(&rows)[..size]);
        }
        ensure!(
            made.iter().all(|x| x.is_finite()),
            "{name} would become something that is no number, or infinite"
        );
        Ok(made)
    };
    let cuts = &geometry.points.cuts;
    let made = match whole {
        true => Column::make_from(call.bench, cuts, 1, from, move |_, all| {
            let made = run(all)?;
            Ok(made.iter().map(|x| (f64::from(*x) + 0.5).floor() as i64).collect())
        })?,
        false => Column::make_from(call.bench, cuts, size, from, move |_, all| run(all))?,
    };
    let mut new = geometry.clone();
    new.points.set(to, made);
    Ok(vec![new.into()])
}

/// How many numbers `to` will have when `size` are put there. One number fills all of them.
fn size_after(geometry: &Geometry, to: &str, size: usize) -> Result<usize> {
    let there = geometry.points.get(to).map(Column::size);
    let want = there.or(expected(to).map(|(n, _)| n)).unwrap_or(size);
    ensure!(
        size == 1 || size == want,
        "{to} has {want} number{}, and this gives {size}",
        if want > 1 { "s" } else { "" }
    );
    Ok(want)
}

fn length(x: &[f32]) -> f32 {
    match x {
        [x] => x.abs(),
        _ => x.iter().map(|x| x * x).sum::<f32>().sqrt(),
    }
}

fn divided(a: f32, b: f32) -> f32 {
    if b == 0.0 { 0.0 } else { a / b }
}

fn math(call: &Call) -> Result<Vec<Data>> {
    let name = named("Attribute", call.word("attribute"))?;
    let other = Some(call.word("other")).filter(|other| !other.trim().is_empty());
    let other = other.map(|other| named("Second Attribute", other)).transpose()?;
    let to = match call.word("result").trim() {
        "" => name,
        to => named("Result", to)?,
    };
    let geometry = call.with_copies("geometry")?;
    if geometry.points.many() == 0 {
        return Ok(vec![geometry.clone().into()]);
    }
    let a = Read::new(geometry, name)?;
    let b = match other {
        Some(other) => Read::new(geometry, other)?,
        None => Read {
            column: None,
            size: 1,
            without: call.number("value") as f32,
        },
    };
    let how = call.word("operation").to_string();
    let (m, n) = (a.size, b.size);
    let alone = ["length", "normalize", "absolute", "floor"].contains(&&*how);
    ensure!(
        alone || how == "set" || m == n || m == 1 || n == 1,
        "{name} has {m} numbers and {} has {n}",
        other.unwrap_or_default()
    );
    ensure!(
        how != "random" || n == 1,
        "The seed must be one number, and this has {n}"
    );
    let size = match &*how {
        "length" | "random" => 1,
        "set" => n,
        "normalize" | "absolute" | "floor" => m,
        _ => m.max(n),
    };
    let want = size_after(geometry, to, size)?;
    let two: fn(f32, f32) -> f32 = match &*how {
        "add" => |x, y| x + y,
        "subtract" => |x, y| x - y,
        "multiply" => |x, y| x * y,
        "divide" => divided,
        "power" => |x, y| libm::powf(x.max(1e-30), y),
        "minimum" => f32::min,
        "maximum" => f32::max,
        "wrap" => |x, y| x - y * divided(x, y).floor(),
        "absolute" => |x, _| x.abs(),
        "sine" => |x, y| libm::sinf(x * y),
        "floor" => |x, _| x.floor(),
        _ => |_, y| y,
    };
    worked(call, geometry, to, want, &[&a, &b], move |rows| {
        let (x, y) = (&rows[0], &rows[1]);
        let one = |row: &Row, size: usize, k: usize| if size == 1 { row[0] } else { row[k] };
        let made: Row = match &*how {
            "length" => [length(&x[..m]); 4],
            "normalize" => {
                let long = length(&x[..m]);
                x.map(|x| divided(x, long))
            }
            "random" => [rand(&x[..m], y[0], 0); 4],
            _ => from_fn(|k| two(one(x, m, k), one(y, n, k))),
        };
        if size == 1 { [made[0]; 4] } else { made }
    })
}

fn make_noise(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let name = named("Attribute", call.word("attribute"))?;
    let how = call.word("how").to_string();
    let there = geometry.points.get(name).is_some() || ["v", "glow", "Cd"].contains(&name);
    ensure!(
        there || how == "set",
        "The points have no {name} to change; choose \"set\" to make it"
    );
    if geometry.points.many() == 0 {
        return Ok(vec![geometry.clone().into()]);
    }
    let [strength, wide, speed, octaves, seed] =
        ["strength", "size", "speed", "octaves", "seed"].map(|id| call.number(id) as f32);
    let time = call.seconds() as f32 * speed;
    let kind = call.word("kind").to_string();
    let size = if kind == "value" { 1 } else { 3 };
    let place = Read::new(geometry, "P")?;
    let old = match how == "set" {
        true => None,
        false => Some(Read::new(geometry, name)?),
    };
    let had = old.as_ref().map_or(1, |old| old.size);
    let want = size_after(geometry, name, size.max(had))?;
    ensure!(
        had == 1 || size == 1 || had == size,
        "{name} has {had} numbers, and this noise {size}"
    );
    let reads: Vec<&Read> = [&place].into_iter().chain(&old).collect();
    worked(call, geometry, name, want, &reads, move |rows| {
        let p = from_fn(|k| rows[0][k] / wide);
        let made = match &*kind {
            "swirl" => curl(p, time, octaves, seed),
            "vector" => {
                let seeds = SEEDS.map(|more| [seed + more]);
                noise(p.map(|x| [x]), [time], [octaves], seeds).map(|[x]| x)
            }
            _ => [noise(p.map(|x| [x]), [time], [octaves], [[seed]])[0][0]; 3],
        };
        let of = |k: usize| strength * made.get(k).copied().unwrap_or(made[0]);
        from_fn(|k| {
            let old = rows.get(1).map_or(0.0, |old| if had == 1 { old[0] } else { old[k] });
            match &*how {
                "add" => old + of(k),
                "multiply" => old * (1.0 + of(k)),
                _ => of(k),
            }
        })
    })
}

fn remap(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let (name, to) = (named("From", call.word("source"))?, named("To", call.word("result"))?);
    ensure!(
        geometry.points.get(name).is_some() || ["age", "v"].contains(&name),
        "The points have no attribute called {name}"
    );
    if geometry.points.many() == 0 {
        return Ok(vec![geometry.clone().into()]);
    }
    let from = Read::new(geometry, name)?;
    let one = match geometry.points.get(to) {
        Some(there) => there.size() == 1,
        None => ["pscale", "energy", "life", "age", "mass"].contains(&to),
    };
    let size = if one { 1 } else { 3 };
    let want = size_after(geometry, to, size)?;
    let [low, high, strength] = ["low", "high", "strength"].map(|id| call.number(id) as f32);
    let [first, middle, last] = ["first", "middle", "last"].map(|id| call.numbers::<3>(id).map(|x| x as f32));
    // a vector counts by its length
    let many = from.size;
    worked(call, geometry, to, want, &[&from], move |rows| {
        let x = if many > 1 { length(&rows[0][..many]) } else { rows[0][0] };
        let t = 2.0 * divided(x - low, high - low).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let of = |k: usize| mix(mix(first[k], middle[k], t.min(1.0)), last[k], (t - 1.0).max(0.0)) * strength;
        from_fn(|k| if size == 1 { of(0) } else { of(k.min(2)) })
    })
}
