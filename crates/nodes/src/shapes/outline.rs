// SPDX-License-Identifier: GPL-3.0-or-later
//! A cutter in one node: a drawn outline with its corners, a bevel on its floor, a wall, copies and a mirror.

use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::{Bend, Contour, Ends, Pulled, ShapeKind, Spot};
use orrastra_scene::Value;

use super::{P3, ZERO, all, axis, list, made, middle, shape, straight};
use crate::{Call, Data};

type P2 = [f64; 2];

pub(super) fn outline(call: &Call) -> Result<Vec<Data>> {
    let along = axis(call, "along");
    let size: P3 = call.numbers("size");
    let [w, h, thick] = [1, 2, 3].map(|i| size[(along + i) % 3]);
    let [mut corner, mut cap, wall, turn] = ["corner", "cap", "wall", "turn"].map(|id| call.number(id));
    let (every, tall) = (call.number("corner_radius"), thick / 2.0);
    let (copies, mirror) = (call.word("copies") != "none", call.word("mirror") != "none");
    let (mut names, mut ids) = (vec![], vec![]);
    let points = match call.word("shape") {
        "circle" => None,
        "ngon" => {
            let n = call.number("sides").max(3.0) as u32;
            let at = |i| {
                let (sin, cos) = libm::sincos(2.0 * PI * f64::from(i) / f64::from(n) + FRAC_PI_2);
                [0.5 * w * cos, 0.5 * w * sin]
            };
            Some((0..n).map(at).collect::<Vec<P2>>())
        }
        "lasso" => {
            let points;
            (points, names, ids) = drawn(call.word("points"))?;
            Some(points)
        }
        _ => Some(vec![
            [-0.5 * w, -0.5 * h],
            [0.5 * w, -0.5 * h],
            [0.5 * w, 0.5 * h],
            [-0.5 * w, 0.5 * h],
        ]),
    };
    let here = |solid: Pulled| {
        ShapeKind::Pulled(Pulled {
            at: middle(call),
            degrees: call.numbers("rotation"),
            off: call.numbers("off"),
            along,
            ..solid
        })
    };
    if [corner, cap, wall, turn] == [0.0; 4] && !copies && !mirror {
        // a plain slab has one rounding at every edge
        let half = [w / 2.0, h / 2.0];
        let bend = |most: f64| Bend {
            size: every.min(most),
            flat: false,
        };
        return made(
            call,
            here(match (call.word("shape"), points) {
                ("box", _) => straight(Contour::Box, half, tall, bend(half[0].min(half[1]).min(tall))),
                (_, None) => straight(Contour::Circle, [half[0]; 2], tall, bend(half[0].min(tall))),
                // what was a box is round at every edge, as the box was
                (_, Some(points)) if every > 0.0 && names.iter().any(|n| n.starts_with(['+', '-'])) => {
                    let size = every.min(tall).min(corner_limit(&points, true));
                    Pulled {
                        names,
                        points: ids,
                        ..straight(Contour::Drawn(inset(&points, size)), half, tall, bend(size))
                    }
                }
                (_, Some(points)) => Pulled {
                    corner: Bend::default(),
                    names,
                    points: ids,
                    ..straight(Contour::Drawn(points), half, tall, bend(tall))
                },
            }),
        );
    }

    ensure!(
        along == 2 || !copies && !mirror,
        "With copies or a mirror an outline can only go along Z"
    );
    let (mut flat, mut flat_cap) = (call.word("corner_style") == "flat", call.word("cap_style") == "flat");
    if corner <= 0.0 && every > 0.0 {
        (corner, flat) = (every, false);
    }
    if cap <= 0.0 && every > 0.0 {
        (cap, flat_cap) = (every, false);
    }
    let bevel = Bend {
        size: cap.min(0.999 * thick),
        flat: flat_cap,
    };
    let [low, high] = match call.word("cap_end") {
        "top" => [Bend::default(), bevel],
        _ => [bevel, Bend::default()],
    };
    let one = |mirrored: bool| {
        let (mut outline, mut round) = (Contour::Circle, 0.0);
        let (mut names, mut ids) = (names.clone(), ids.clone());
        if let Some(points) = &points {
            let mut points = points.clone();
            if mirrored {
                points.iter_mut().for_each(|p| p[0] = -p[0]);
                turn_round(&mut points, &mut names, &mut ids);
            }
            if corner > 0.0 && flat {
                (points, [names, ids]) = cut_corners(&points, [&names, &ids], corner);
            } else if corner > 0.0 {
                round = corner.min(corner_limit(&points, true));
                points = inset(&points, round);
            }
            outline = Contour::Drawn(points);
        }
        let mut off: P3 = call.numbers("off");
        if mirrored {
            off[0] = 0.0 - off[0];
        }
        Pulled {
            at: off,
            off,
            corner: Bend {
                size: round,
                flat: false,
            },
            low,
            high,
            ends: Ends::Cut,
            wall,
            names,
            points: ids,
            along,
            ..straight(outline, [w / 2.0; 2], tall, Bend::default())
        }
    };
    let whole = Spot::new(call.numbers("center"), call.numbers("rotation"), 1.0);
    let made = places(call, turn).into_iter().map(|(at, turn, mirrored)| {
        let degrees = std::array::from_fn(|k| if k == along { turn } else { 0.0 });
        let own = Spot::new(at, degrees, 1.0);
        let spot = Spot {
            at: whole.outside(own.at),
            size: 1.0,
            axes: own.axes.map(|axis| whole.turn(axis)),
        };
        let solid = shape(call, ShapeKind::Pulled(one(mirrored)));
        match spot == Spot::new(ZERO, ZERO, 1.0) {
            true => solid,
            false => shape(call, ShapeKind::Placed(spot, solid)),
        }
    });
    let made: Vec<_> = made.collect();
    match &made[..] {
        [one] => Ok(vec![Data::Field(one.clone())]),
        _ => all(call, made),
    }
}

/// The points of an outline, what the side at each is called, and what the point itself is.
pub type Drawn = (Vec<P2>, Vec<Arc<str>>, Vec<Arc<str>>);

/// An outline drawn by hand, the way round that has its inside on the left.
/// Its points may have ids; the names are left out when none has.
pub fn drawn(text: &str) -> Result<Drawn> {
    let ((points, names, ids), has_ids) = called(text)?;
    Ok(if has_ids {
        (points, names, ids)
    } else {
        (points, vec![], vec![])
    })
}

/// For the sides and for the points of a drawn outline, as the shape counts them: what each is called in the list as it is written,
/// by its id or its place there. `flat` is how far its corners are cut off flat. The bool says whether the shape itself has these names.
pub fn drawn_names(text: &str, flat: f64) -> Result<([Vec<Arc<str>>; 2], bool)> {
    let ((points, names, ids), has_ids) = called(text)?;
    let all = match flat > 0.0 {
        true => cut_corners(&points, [&names, &ids], flat).1,
        false => [names, ids],
    };
    Ok((all, has_ids))
}

/// Where a point has no id, its place in the list is its name.
fn called(text: &str) -> Result<(Drawn, bool)> {
    let points: Option<Vec<_>> = list(text)?.iter().map(Value::outline_point).collect();
    let points = points.context("An outline is a list of points [x, y]")?;
    let has_ids = points.iter().any(|(_, id)| id.is_some());
    let name = |(i, (_, id)): (usize, &(P2, Option<Arc<str>>))| id.clone().unwrap_or_else(|| i.to_string().into());
    let mut names: Vec<_> = points.iter().enumerate().map(name).collect();
    let mut ids = names.clone();
    let mut points: Vec<P2> = points.iter().map(|(p, _)| *p).collect();
    ensure!(points.len() >= 3, "A drawn outline needs at least 3 points");
    ensure!(
        points.iter().flatten().all(|x| x.is_finite()),
        "A point of the outline is no place"
    );
    if around(&points)
        .map(|[_, p, next]| p[0] * next[1] - next[0] * p[1])
        .sum::<f64>()
        < 0.0
    {
        turn_round(&mut points, &mut names, &mut ids);
    }
    Ok(((points, names, ids), has_ids))
}

/// The other way round. Each side keeps its name, though it starts at its other end now.
fn turn_round(points: &mut [P2], names: &mut [Arc<str>], ids: &mut [Arc<str>]) {
    points.reverse();
    ids.reverse();
    names.reverse();
    names.rotate_left(names.len().min(1));
}

/// Each point with the one before and the one after it.
fn around(points: &[P2]) -> impl Iterator<Item = [P2; 3]> {
    let n = points.len();
    (0..n).map(move |i| [points[(i + n - 1) % n], points[i], points[(i + 1) % n]])
}

fn way(a: P2, b: P2) -> (P2, f64) {
    let to = [b[0] - a[0], b[1] - a[1]];
    let long = libm::hypot(to[0], to[1]);
    (to.map(|x| x / long), long)
}

/// The largest corners that leave something of every side.
pub(super) fn corner_limit(points: &[P2], round: bool) -> f64 {
    let uses: Vec<f64> = around(points)
        .map(|[before, p, after]| {
            let ((a, _), (b, _)) = (way(before, p), way(p, after));
            let turn = libm::atan2(a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1]); // above 0 at an outside corner
            match round {
                true => libm::tan(0.5 * turn.clamp(0.0, 3.0)),
                false => f64::from(u8::from(turn > 0.1)),
            }
        })
        .collect();
    let mut most = f64::INFINITY;
    for (i, [_, p, after]) in around(points).enumerate() {
        let need = uses[i] + uses[(i + 1) % uses.len()];
        if need > 1e-6 {
            most = most.min(way(p, after).1 / need);
        }
    }
    let most = if most.is_finite() { 0.999 * most } else { 0.0 };
    if !round || fits(points, most) {
        return most;
    }
    // a thin neck: no rounder than half of it, or the outline would turn inside out there
    let (mut low, mut high) = (0.0, most);
    for _ in 0..30 {
        let middle = 0.5 * (low + high);
        if fits(points, middle) {
            low = middle
        } else {
            high = middle
        }
    }
    0.98 * low
}

/// Whether the outline moved in by `r` is still that far from every side of the first.
fn fits(points: &[P2], r: f64) -> bool {
    let (moved, n) = (inset(points, r), points.len());
    let side = |all: &[P2], i: usize| {
        let (a, b) = (all[i], all[(i + 1) % n]);
        [b[0] - a[0], b[1] - a[1]]
    };
    (0..n).all(|i| {
        let (a, b) = (side(points, i), side(&moved, i));
        a[0] * b[0] + a[1] * b[1] >= 0.0
            && [0.0, 0.25, 0.5, 0.75].iter().all(|s| {
                let q = [moved[i][0] + s * b[0], moved[i][1] + s * b[1]];
                (0..n).all(|k| {
                    let (from, a) = (points[k], side(points, k));
                    let to = [q[0] - from[0], q[1] - from[1]];
                    let t = ((to[0] * a[0] + to[1] * a[1]) / (a[0] * a[0] + a[1] * a[1])).clamp(0.0, 1.0);
                    libm::hypot(to[0] - t * a[0], to[1] - t * a[1]) > 0.999 * r
                })
            })
    })
}

/// Every outside corner cut flat, this far back along each side. What is new is called after the point it replaces.
pub(super) fn cut_corners(points: &[P2], names: [&[Arc<str>]; 2], size: f64) -> (Vec<P2>, [Vec<Arc<str>>; 2]) {
    let size = size.min(corner_limit(points, false));
    let (mut cut, mut called) = (vec![], [vec![], vec![]]);
    for (i, [before, p, after]) in around(points).enumerate() {
        let ((a, _), (b, _)) = (way(p, before), way(p, after));
        let (cross, along) = (a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1]);
        if cross < -f64::sin(0.1) || along > 0.0 && cross < 0.0 {
            cut.extend([a, b].map(|to| [p[0] + size * to[0], p[1] + size * to[1]]));
            for (called, names) in called.iter_mut().zip(names) {
                called.extend(names.get(i).map(|name| format!("{name}, corner").into()));
            }
        } else {
            cut.push(p);
        }
        for (called, names) in called.iter_mut().zip(names) {
            called.extend(names.get(i).cloned());
        }
    }
    (cut, called)
}

/// The outline with every side moved in.
pub(super) fn inset(points: &[P2], by: f64) -> Vec<P2> {
    around(points)
        .map(|[before, p, after]| {
            let ((a, _), (b, _)) = (way(before, p), way(p, after));
            let (a, b) = ([-a[1], a[0]], [-b[1], b[0]]); // into the shape
            let share = by / (1.0 + a[0] * b[0] + a[1] * b[1]).max(1e-3);
            [p[0] + share * (a[0] + b[0]), p[1] + share * (a[1] + b[1])]
        })
        .collect()
}

/// Where each copy goes on the plane, how many degrees it is turned, and whether it is mirrored.
fn places(call: &Call, turn: f64) -> Vec<(P3, f64, bool)> {
    let many = call.number("count").clamp(1.0, 64.0) as u32;
    let mut all = vec![(ZERO, turn, false)];
    match call.word("copies") {
        "line" => {
            let step: P3 = call.numbers("step");
            all = (0..many)
                .map(|i| (step.map(|x| x * f64::from(i)), turn, false))
                .collect();
        }
        "ring" => {
            let center: P3 = call.numbers("ring_at");
            all.extend((1..many).map(|i| {
                let by = 360.0 * f64::from(i) / f64::from(many);
                (super::about(center, [0.0, 0.0, by], 1.0, ZERO), turn + by, false)
            }));
        }
        _ => {}
    }
    let at: P3 = call.numbers("mirror_at");
    for (axis, name) in ["x", "y"].into_iter().enumerate() {
        if call.word("mirror") != "none" && call.word("mirror").contains(name) {
            let more: Vec<_> = all
                .iter()
                .map(|(to, turn, mirrored)| {
                    let mut to = *to;
                    to[axis] = 2.0 * at[axis] - to[axis];
                    (to, if axis == 0 { -turn } else { 180.0 - turn }, !mirrored)
                })
                .collect();
            all.extend(more);
        }
    }
    all
}
