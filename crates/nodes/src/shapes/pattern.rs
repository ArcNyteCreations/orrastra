// SPDX-License-Identifier: GPL-3.0-or-later
//! Steps made again in rows and rings. Nothing of them is worked out anew: what a step joined to the shape or cut out of it stands in
//! the shape itself, and is joined or cut out once more at each copy. So one step holds all copies, and a change of the first is one
//! of all.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_field::{Change, Ends, Gauge, Operation, Pulled, Seam, Shape, ShapeKind, Spot, add, scale, sub};
use orrastra_scene::{Map, Name, Value};

use super::cut::{face, place};
use super::{P3, ZERO, path, shape};
use crate::{Call, Data};

/// The first copy of the second row has this number, that of the third row twice as much. So a copy keeps its number whatever becomes
/// of the count, and a change of it stays with it.
pub const ROW: i64 = 10_000;
/// The most copies that one pattern makes.
const MOST: usize = 10_000;

/// What one step did to the shape.
struct Layer {
    solids: Vec<Arc<Shape>>,
    how: Operation,
    seam: Seam,
}

/// How a copy is unlike the others.
#[derive(Default)]
struct Own {
    skip: bool,
    moved: [f64; 2],
    turn: f64,
    size: Option<f64>,
    deeper: f64,
}

pub(super) fn pattern(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let named = call.setting("steps").list().unwrap_or_default();
    let steps: Vec<&Name> = named.iter().filter_map(|one| one.map()?.text("step")).collect();
    let layers = layers(&of, &steps)?;
    let Some(first) = layers.first() else {
        return Ok(vec![Data::Field(of)]);
    };
    let on = match call.on("stays") {
        true => None,
        false => face(call, &of, "on")?,
    };
    let there = place(call, on.as_ref().map(|(anchor, now)| (anchor, now)));
    let seat = seat(&first.solids[0], there);
    let own = changes(call.setting("changes").list().unwrap_or_default());
    let mut spots = vec![];
    // those that are deeper than the others are solids of their own
    let mut deeper = vec![];
    let places = match call.word("layout") {
        "along" => path::along_line(call, there, seat, &first.solids[0])?,
        "area" => path::over_area(call, there, seat, &first.solids[0], MOST)?,
        _ => places(call, there, seat)?,
    };
    for (id, spot) in places {
        let Some(own) = own.get(&id) else {
            spots.push((id, spot));
            continue;
        };
        if own.skip {
            continue;
        }
        let [x, y] = own.moved;
        let moved = Spot::new([x, y, 0.0], [0.0, 0.0, own.turn], own.size.unwrap_or(1.0));
        let spot = spot.then(&seat.then(&moved).then(&back(seat)));
        match own.deeper == 0.0 {
            true => spots.push((id, spot)),
            false => deeper.push((id, spot, own.deeper)),
        }
    }
    let mut all = of;
    for Layer { solids, how, seam } in layers {
        let copies = |of: &Arc<Shape>, spots: Vec<(i64, Spot)>| {
            let (of, change) = (of.clone(), Change::Copies(spots));
            shape(call, ShapeKind::Changed { of, change })
        };
        let mut b: Vec<Arc<Shape>> = vec![];
        for solid in &solids {
            if !spots.is_empty() {
                b.push(copies(solid, spots.clone()));
            }
            b.extend(
                deeper
                    .iter()
                    .map(|(id, spot, by)| copies(&longer(solid, how, *by), vec![(*id, *spot)])),
            );
        }
        if !b.is_empty() {
            all = shape(call, ShapeKind::Joined { a: all, b, how, seam });
        }
    }
    Ok(vec![Data::Field(all)])
}

/// What these steps did, the first of them first. Steps that did nothing are not there: one that is off, or a cut that reached nothing.
fn layers(of: &Arc<Shape>, steps: &[&Name]) -> Result<Vec<Layer>> {
    let is = |s: &Arc<Shape>| steps.iter().any(|step| ***step == *s.by);
    let (mut all, mut at, mut there) = (vec![], of, Spot::HERE);
    let mut found: HashSet<&str> = HashSet::new();
    loop {
        match &at.kind {
            ShapeKind::Joined { a, b, how, seam } => {
                if is(at) {
                    ensure!(
                        *how != Operation::Intersect,
                        "A step that keeps only what is inside it can't be made again elsewhere: nothing would be left"
                    );
                    found.insert(&at.by);
                    let put = |s: &Arc<Shape>| match there == Spot::HERE {
                        true => s.clone(),
                        false => Shape::new(ShapeKind::Placed(there, s.clone()), &s.by),
                    };
                    all.push(Layer {
                        solids: b.iter().map(put).collect(),
                        how: *how,
                        seam: Seam {
                            size: seam.size * there.size,
                            ..*seam
                        },
                    });
                }
                at = a;
            }
            ShapeKind::Placed(spot, a) => (there, at) = (there.then(spot), a),
            ShapeKind::Changed {
                of,
                change: Change::Material(_) | Change::Inside(_) | Change::Coat,
            } => at = of,
            _ => break,
        }
    }
    let missing: HashSet<&str> = steps.iter().map(|s| &***s).filter(|s| !found.contains(s)).collect();
    ensure!(
        !missing.contains(&*at.by),
        "One of the steps makes or changes the whole shape. Only what is cut out, put on or pulled can be repeated"
    );
    // what is behind a bend or a mirror would have to be bent in another way at each copy
    let (mut left, mut seen) = (at.from(), HashSet::new());
    while let Some(s) = left.pop().filter(|_| !missing.is_empty()) {
        ensure!(
            !missing.contains(&*s.by),
            "Between a step and its pattern the whole shape is changed. Move the pattern before that"
        );
        if seen.insert(Arc::as_ptr(s)) {
            left.extend(s.from());
        }
    }
    all.reverse();
    Ok(all)
}

/// Where a solid stands on its face: Z points out of it. Of one that says nothing of a face it is its middle, turned as the pattern.
fn seat(solid: &Arc<Shape>, there: Spot) -> Spot {
    if let ShapeKind::Placed(spot, of) = &solid.kind
        && let ShapeKind::Pulled(Pulled { at: [x, y, _], .. }) = &of.kind
    {
        return Spot {
            at: spot.outside([*x, *y, 0.0]),
            size: 1.0,
            axes: spot.axes,
        };
    }
    let [low, high] = Gauge::new(solid).bounds();
    Spot {
        at: scale(add(low, high), 0.5),
        size: 1.0,
        axes: there.axes,
    }
}

/// The way back from a place of size 1.
pub(super) fn back(spot: Spot) -> Spot {
    Spot {
        at: spot.inside(ZERO),
        size: 1.0,
        axes: std::array::from_fn(|i| std::array::from_fn(|k| spot.axes[k][i])),
    }
}

/// Each copy but the first, which the steps themselves make: its number, and how it gets from the first to where it stands.
fn places(call: &Call, there: Spot, seat: Spot) -> Result<Vec<(i64, Spot)>> {
    // with keys on it there are parts of a copy, which count neither for their number nor for how far apart they are
    let mut count = call.number("count").floor();
    let numbers = |count: f64| -> std::ops::Range<i64> {
        let count = count as i64;
        match call.on("centered") {
            true => (1 - count) / 2..count / 2 + 1,
            false => 0..count,
        }
    };
    if call.word("layout") == "ring" {
        let whole = call.number("angle");
        let step = if whole.abs() >= 360.0 {
            whole / count
        } else {
            whole / (count - 1.0).max(1.0)
        };
        let way_back = back(there);
        let one = |i: i64| {
            let turned = Spot::new(ZERO, [0.0, 0.0, step * i as f64], 1.0);
            let round = there.then(&turned).then(&way_back);
            let spot = match call.on("turns") {
                true => round,
                false => moved(sub(round.outside(seat.at), seat.at)),
            };
            (i, spot)
        };
        return Ok(numbers(count).filter(|i| *i != 0).map(one).collect());
    }
    let (mut spacing, length) = (call.number("spacing"), call.number("length"));
    match call.word("fit") {
        "length" => spacing = length / (count - 1.0).max(1.0),
        "fill" => {
            ensure!(
                spacing != 0.0,
                "With a spacing of 0 any number has room: give it a spacing"
            );
            spacing = spacing.abs().copysign(length);
            count = (length / spacing + 1e-6).floor() + 1.0;
        }
        _ => {}
    }
    let mut rows = call.number("rows").floor();
    // where a drag begins none lies on top of another, which would double its bevels
    if spacing == 0.0 {
        count = 1.0;
    }
    if call.number("row_spacing") == 0.0 {
        rows = 1.0;
    }
    ensure!(
        count * rows <= MOST as f64 && count <= (ROW / 2) as f64,
        "{} copies are too many: {MOST} is the most, and {} in one row",
        count * rows,
        ROW / 2
    );
    let (sin, cos) = libm::sincos(call.number("turn").to_radians());
    let mut all = vec![];
    for row in numbers(rows) {
        let half = call.on("stagger") && row % 2 != 0;
        for i in numbers(count).filter(|i| (*i, row) != (0, 0)) {
            let x = spacing * (i as f64 + if half { 0.5 } else { 0.0 });
            let y = call.number("row_spacing") * row as f64;
            let to = [x * cos - y * sin, x * sin + y * cos, 0.0];
            all.push((row * ROW + i, moved(there.turn(to))));
        }
    }
    Ok(all)
}

pub(super) fn moved(at: P3) -> Spot {
    Spot { at, ..Spot::HERE }
}

/// By the number of the copy. What a script or a later build wrote in another way costs only itself.
fn changes(all: &[Value]) -> BTreeMap<i64, Own> {
    let read = |one: &Map| {
        let number = |id: &str| one.get(id).and_then(Value::number).filter(|x| x.is_finite());
        let own = Own {
            skip: one.get("skip") == Some(&Value::Bool(true)),
            moved: one.get("move").and_then(Value::numbers).unwrap_or_default(),
            turn: number("turn").unwrap_or_default(),
            size: number("size").filter(|x| *x > 0.0),
            deeper: number("deeper").unwrap_or_default(),
        };
        Some((number("copy")? as i64, own))
    };
    all.iter().filter_map(|one| read(one.map()?)).collect()
}

/// A solid that goes farther into the shape, or farther out of it when it is put on. One that isn't an outline stays as it is.
pub(super) fn longer(solid: &Arc<Shape>, how: Operation, by: f64) -> Arc<Shape> {
    let ShapeKind::Placed(spot, of) = &solid.kind else {
        return solid.clone();
    };
    let ShapeKind::Pulled(pulled) = &of.kind else {
        return solid.clone();
    };
    // the end at the face stays, and so do its own axes
    let by = by.max(-1.98 * pulled.tall);
    let far = 0.5 * if how == Operation::Union { by } else { -by };
    let (mut at, mut off) = (pulled.at, pulled.off);
    at[2] += far;
    off[2] += far;
    let mut ends = pulled.ends;
    if let Ends::Open([low, high]) | Ends::Pushed([low, high]) = &mut ends {
        let air = if how == Operation::Union { high } else { low };
        *air = (*air - by.max(0.0)).max(0.0);
    }
    // its walls lean from where they did
    let mut lean = pulled.lean;
    lean.level -= far;
    let of = Pulled {
        at,
        off,
        lean,
        tall: pulled.tall + 0.5 * by,
        ends,
        ..pulled.clone()
    };
    let of = Shape::new(ShapeKind::Pulled(of), &solid.by);
    Shape::new(ShapeKind::Placed(*spot, of), &solid.by)
}
