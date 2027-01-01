// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the face of a solid is now, for a cut that hangs on it. A part can have hundreds of cuts, and each asks again whenever
//! a step before it changes: so only the steps that the solid went through are looked at, and never the surface.

use std::collections::HashMap;
use std::sync::Arc;

use crate::gauge::{Face, Gauge, Gone};
use crate::handles::Finder;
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
    let less = only(shape, mark(&face.by)).ok_or_else(|| Gone::Solid(face.by.clone()))?;
    let of = Gauge::new(&less);
    let (routes, sides) = of.find(face)?;
    let find = Finder::new(&of, 1e-6);
    let mut best: Option<(f64, Stand)> = None;
    for route in routes.into_iter().map(Arc::new) {
        for side in &sides {
            if let Some(found) = find.stand(&route, *side, rest, near) {
                let far = long(sub(found.at, near));
                if best.as_ref().is_none_or(|(least, _)| far < *least) {
                    best = Some((far, found));
                }
            }
        }
    }
    best.map(|(_, found)| found).ok_or(Gone::Apart)
}

/// A bit or two that the id of a step always has. Two ids can have the same: then more is looked at than is needed.
pub(crate) fn mark(by: &str) -> u64 {
    let hash = by.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |all, b| {
        (all ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    1 << (hash >> 58) | 1 << (hash >> 52 & 63)
}

/// The same shape, without what has nothing of a step in it. None when nothing is left.
fn only(shape: &Arc<Shape>, by: u64) -> Option<Arc<Shape>> {
    let has = |s: &Arc<Shape>| s.holds & by == by;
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
