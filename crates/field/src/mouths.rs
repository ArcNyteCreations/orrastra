// SPDX-License-Identifier: GPL-3.0-or-later
//! What a cut takes away begins a little over the face it is in, and the air over that is as near to its end as to the face. An offset
//! of the part, or a shell of it, would fill the gap between the two: a lid over each cut, and the old corner over each bevel. So the
//! parts that an offset is made of reach farther out first.

use std::collections::HashMap;
use std::sync::Arc;

use crate::gauge::longest;
use crate::shape::{Change, Ends, Shape, ShapeKind, Spot, Thread};
use crate::vec3::{add, cross, dot, scale};

/// How far the surface is moved, as the steps inside see it.
type Key = (*const Shape, u64);

impl Shape {
    /// The same shape, whose cuts and bevels stay open when its surface is moved out by this much. What has none is shared with it.
    pub fn with_mouths(self: &Arc<Shape>, by: f64) -> Arc<Shape> {
        let key = |(s, by): (&Arc<Shape>, f64)| -> Key { (Arc::as_ptr(s), by.to_bits()) };
        let mut done = HashMap::<Key, Arc<Shape>>::new();
        let mut stack = vec![(self, by, false)];
        while let Some((next, by, ready)) = stack.pop() {
            if done.contains_key(&key((next, by))) {
                continue;
            }
            let inner = inside(next, by);
            if !ready {
                stack.push((next, by, true));
                stack.extend(next.from().into_iter().map(|s| (s, inner, false)));
                continue;
            }
            let of = |s: &Arc<Shape>| done[&key((s, inner))].clone();
            let made = match reaching(&next.kind, by).or_else(|| next.made_of(&of)) {
                Some(kind) if next.partly => Shape::partly(kind, &next.by),
                Some(kind) => Shape::new(kind, &next.by),
                None => next.clone(),
            };
            done.insert(key((next, by)), made);
        }
        done.remove(&key((self, by))).expect("it came last")
    }
}

/// How far that is for what a step is made of.
fn inside(shape: &Shape, by: f64) -> f64 {
    let least = |all: &[f64]| all.iter().copied().fold(f64::INFINITY, f64::min);
    match &shape.kind {
        ShapeKind::Placed(spot, _) => by / spot.size,
        ShapeKind::Changed { change, .. } => match change {
            Change::Copies(spots) if !spots.is_empty() => {
                by / least(&spots.iter().map(|(_, spot)| spot.size).collect::<Vec<_>>())
            }
            Change::Matrix([x, y, z, _]) => {
                let all = dot(*x, cross(*y, *z)).abs();
                let back = [cross(*y, *z), cross(*z, *x), cross(*x, *y)];
                if all > 0.0 { by * longest(back) / all } else { by }
            }
            // beside a bend the value grows slower than the distance
            Change::Deform(_) => 2.0 * by,
            _ => by,
        },
        _ => by,
    }
}

/// What cuts, longer. Moved out by `by`, the part comes up to its end by as much, and the end comes down by as much.
fn reaching(kind: &ShapeKind, by: f64) -> Option<ShapeKind> {
    match kind {
        ShapeKind::Pulled(pulled) => {
            let Ends::Open(air) = pulled.ends else {
                return None;
            };
            // what stands past it comes nearer as well, so it never has to go farther than that is now
            let [low, high] = air.map(|air| air.min(2.0 * by));
            let left = Ends::Open([air[0] - low, air[1] - high]);
            let (tall, up) = (0.5 * (low + high), 0.5 * (high - low));
            let mut more = pulled.clone();
            more.ends = left;
            more.tall += tall;
            more.at = add(more.at, scale(pulled.spot().axes[2], up));
            more.off[pulled.ways()[2]] += up;
            // its walls lean from where they did
            more.lean.level -= up;
            Some(ShapeKind::Pulled(more))
        }
        ShapeKind::Revolved(points, air) if *air != [0.0; 2] => {
            let more = air.map(|air| air.min(2.0 * by));
            let left = [air[0] - more[0], air[1] - more[1]];
            Some(ShapeKind::Revolved(longer(points, more), left))
        }
        // a thread that is longer goes on round as it did
        ShapeKind::Placed(spot, of) => {
            let ShapeKind::Thread(thread) = &of.kind else {
                return None;
            };
            if thread.air == [0.0; 2] {
                return None;
            }
            let [low, high] = thread.air.map(|air| air.min(2.0 * by / spot.size));
            let up = 0.5 * (high - low);
            let more = Thread {
                tall: thread.tall + 0.5 * (low + high),
                air: [thread.air[0] - low, thread.air[1] - high],
                ..*thread
            };
            let goes = Spot::new([0.0, 0.0, up], [0.0, 0.0, 360.0 * (up / thread.pitch).fract()], 1.0);
            let more = Shape::new(ShapeKind::Thread(more), &of.by);
            Some(ShapeKind::Placed(spot.then(&goes), more))
        }
        ShapeKind::Bevel(bevel) if bevel.outside => {
            let mut more = bevel.clone();
            more.over += 2.0 * by;
            Some(ShapeKind::Bevel(more))
        }
        _ => None,
    }
}

/// What is turned round an axis, longer at its flat ends: the walls there go on the way they come.
fn longer(points: &[[f64; 2]], [low, high]: [f64; 2]) -> Vec<[f64; 2]> {
    let n = points.len();
    let ends = points
        .iter()
        .fold([f64::MAX, f64::MIN], |[a, b], p| [a.min(p[1]), b.max(p[1])]);
    let goes = |i: usize| {
        let at = points[i];
        let by = match at[1] {
            z if z == ends[1] => high,
            z if z == ends[0] => -low,
            _ => return at,
        };
        let mut wall = [points[(i + 1) % n], points[(i + n - 1) % n]].into_iter();
        // its place on the axis has none beside it
        let wall = wall.find(|p| p[1] != at[1] && at[0] != 0.0);
        let leans = wall.map_or(0.0, |p| (at[0] - p[0]) / (at[1] - p[1]));
        [at[0] + leans * by, at[1] + by]
    };
    (0..n).map(goes).collect()
}
