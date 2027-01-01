// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the face of a solid is now, for a cut that hangs on it and for an object that goes along with it. A part can have hundreds of cuts, and each asks again whenever
//! a step before it changes: so only the steps that the solid went through are looked at, and never the surface.

use std::collections::HashMap;
use std::sync::Arc;

use crate::gauge::{Face, Gauge, Gone};
use crate::handles::{Finder, Handle, HandleKind, Reached, Standing, Twin};
use crate::shape::{Operation, Seam, Shape, ShapeKind};
use crate::vec3::{long, sub};

type P3 = [f64; 3];

/// A place on a face, whether the shape still shows it there or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    pub at: P3,
    /// Out of the shape.
    pub out: P3,
    /// Where the own X, Y and Z of the solid point there, through copies, mirrors and bends.
    pub axes: [P3; 3],
    /// The face is a plane, here and everywhere.
    pub flat: bool,
    /// Of a round wall, as it is here.
    pub radius: Option<f64>,
}

/// Where a face is, at the place that its solid has at `rest`. When the name fits more than once, the one nearest to `near`.
pub fn stand(shape: &Arc<Shape>, face: &Face, rest: P3, near: P3) -> Result<Stand, Gone> {
    let less = only(shape, &[mark(&face.by)]).ok_or_else(|| Gone::Solid(face.by.clone()))?;
    stand_in(&Gauge::new(&less), face, rest, near, |at| long(sub(at, near)))
}

/// When the name fits more than once, the one that is the least `far`.
fn stand_in(of: &Gauge, face: &Face, rest: P3, near: P3, far: impl Fn(P3) -> f64) -> Result<Stand, Gone> {
    let (routes, sides) = of.find(face)?;
    let find = Finder::new(of, 1e-6);
    let mut best: Option<(f64, Stand)> = None;
    for route in routes.into_iter().map(Arc::new) {
        for side in &sides {
            if let Some(found) = find.stand(&route, *side, rest, near) {
                let far = far(found.at);
                if best.as_ref().is_none_or(|(least, _)| far < *least) {
                    best = Some((far, found));
                }
            }
        }
    }
    best.map(|(_, found)| found).ok_or(Gone::Apart)
}

/// What of a shape a point, an edge or a face hangs on: only the steps that its name speaks of. Many that name the same steps share one.
#[derive(Debug)]
pub struct Ground {
    /// None when nothing of those steps is in the shape.
    twin: Option<Twin>,
}

impl Ground {
    /// Two handles with the same one have the same ground.
    pub fn steps(handle: &Handle) -> Vec<u64> {
        let mut all: Vec<u64> = handle.of.iter().map(|face| mark(&face.by)).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    pub fn of(shape: &Arc<Shape>, steps: &[u64]) -> Ground {
        Ground {
            twin: only(shape, steps).map(|less| Twin::new(&less)),
        }
    }

    /// Where the handle is: `rest` is measured in the solid of the side `on`, whose axes and way out it has. With `center` it is the
    /// middle of the hole that one of its sides is the wall of, as high as the place on the wall.
    pub fn stand(&self, handle: &Handle, on: usize, rest: P3, near: P3, center: bool) -> Result<Stand, Gone> {
        let twin = self
            .twin
            .as_ref()
            .ok_or_else(|| Gone::Solid(handle.of[on].by.clone()))?;
        // what stands in the middle of a hole is near that middle, not near its wall
        let far = |at: P3| match center {
            true => middle_of_hole(twin.gauge(), handle, at).map_or(f64::INFINITY, |middle| long(sub(middle, near))),
            false => long(sub(at, near)),
        };
        let mut now = stand_in(twin.gauge(), &handle.of[on], rest, near, far)?;
        if handle.kind != HandleKind::Face {
            let nearest = |all: Vec<Reached>| {
                all.into_iter()
                    .min_by(|a, b| far(a.at).total_cmp(&far(b.at)))
                    .map(|r| r.at)
            };
            now.at = match twin.stands(handle, on, rest) {
                Standing::Here(reached) => reached.at,
                Standing::Covered(at) => at,
                Standing::Several(all) => nearest(all).unwrap_or(now.at),
                Standing::Gone(gone) => return Err(gone),
            };
        }
        if center {
            now.at = middle_of_hole(twin.gauge(), handle, now.at).ok_or(Gone::Apart)?;
        }
        Ok(now)
    }
}

/// The place in the middle of the round wall that a side of this belongs to.
fn middle_of_hole(of: &Gauge, handle: &Handle, at: P3) -> Option<P3> {
    let find = Finder::new(of, 1e-6);
    let walls = handle.of.iter().filter_map(|face| of.find(face).ok());
    let walls = walls.flat_map(|(routes, sides)| {
        let all = routes.into_iter().map(Arc::new);
        all.flat_map(move |route| sides.clone().into_iter().map(move |side| (route.clone(), side)))
    });
    let all = walls.filter_map(|(route, side)| find.middle(&route, side, at));
    all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, middle)| middle)
}

/// A bit or two that the id of a step always has. Two ids can have the same: then more is looked at than is needed.
pub(crate) fn mark(by: &str) -> u64 {
    let hash = by.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |all, b| {
        (all ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    1 << (hash >> 58) | 1 << (hash >> 52 & 63)
}

/// The same shape, without what has nothing of these steps in it. None when nothing is left.
fn only(shape: &Arc<Shape>, by: &[u64]) -> Option<Arc<Shape>> {
    let has = |s: &Arc<Shape>| by.iter().any(|by| s.holds & by == *by);
    let mut top = shape;
    // straight down through the cuts after it, which are most of all there is
    while let ShapeKind::Joined { a, b, .. } = &top.kind
        && has(a)
        && !b.iter().any(has)
    {
        top = a;
    }
    // a shape can be made of itself again and again, and as deep as a person likes
    let key = |s: &Arc<Shape>| Arc::as_ptr(s);
    let mut done = HashMap::<_, Option<Arc<Shape>>>::new();
    let mut left = vec![(top, false)];
    while let Some((next, ready)) = left.pop() {
        if done.contains_key(&key(next)) {
            continue;
        }
        if !has(next) {
            done.insert(key(next), None);
        } else if ready {
            let made = less(next, &|s| done[&key(s)].clone());
            done.insert(key(next), made);
        } else {
            left.push((next, true));
            left.extend(next.from().into_iter().map(|s| (s, false)));
        }
    }
    done.remove(&key(top)).expect("it came last")
}

/// `of` says what is left of the shapes it is made from.
fn less(shape: &Arc<Shape>, of: &dyn Fn(&Arc<Shape>) -> Option<Arc<Shape>>) -> Option<Arc<Shape>> {
    let kind = match &shape.kind {
        ShapeKind::Joined { a, b, how, .. } => {
            let mut b: Vec<_> = b.iter().filter_map(of).collect();
            let a = match (of(a), how) {
                (Some(a), _) => a,
                (None, _) if b.is_empty() => return None,
                // what is cut out faces the other way, so it is cut out of something
                (None, Operation::Subtract) => {
                    let (normal, offset) = ([0.0, 0.0, 1.0], 1e8);
                    Shape::new(ShapeKind::HalfSpace { normal, offset }, &"".into())
                }
                (None, _) => b.remove(0),
            };
            if b.is_empty() {
                return Some(a);
            }
            let (how, seam) = (*how, Seam::SHARP);
            ShapeKind::Joined { a, b, how, seam }
        }
        ShapeKind::Placed(spot, a) => ShapeKind::Placed(*spot, of(a)?),
        ShapeKind::Changed { of: a, change } => {
            let (of, change) = (of(a)?, change.clone());
            ShapeKind::Changed { of, change }
        }
        _ => return Some(shape.clone()),
    };
    Some(Shape::new(kind, &shape.by))
}
