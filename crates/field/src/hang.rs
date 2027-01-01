// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the face of a solid is now, for a cut that hangs on it and for an object that goes along with it. A part can have hundreds of cuts, and each asks again whenever
//! a step before it changes: so only the steps that the solid went through are looked at, and never the surface.

use std::collections::HashMap;
use std::sync::Arc;

use crate::gauge::{Face, Gauge, Gone, Route};
use crate::handles::{Finder, Handle, HandleKind, Reached, Standing, Twin};
use crate::leaf::Leaf;
use crate::shape::{Operation, Seam, Shape, ShapeKind, Spot};
use crate::vec3::{add, cross, dot, long, scale, sub, unit};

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

/// Which way goes around a round wall from where it stands, and its radius: below 0 where the middle line lies out of it, as in a hole.
pub fn goes_round(shape: &Arc<Shape>, face: &Stand) -> Option<(P3, f64)> {
    let radius = face.radius?;
    let round = unit(cross(unit(face.axes[2]), face.out));
    let gauge = Gauge::new(shape);
    let mut probe = gauge.probe();
    // a little further round the wall has gone to the side where its middle is
    let (beside, sinks) = (0.1 * radius, radius * (1.0 - 0.99f64.sqrt()));
    let mut off = |by: f64| {
        let mut at = |x: f64| {
            probe
                .value(add(add(face.at, scale(round, x)), scale(face.out, by)))
                .abs()
        };
        at(beside).min(at(-beside))
    };
    Some((round, if off(sinks) < off(-sinks) { -radius } else { radius }))
}

/// Where a face is, at the place that its solid has at `rest`. When the name fits more than once, the one nearest to `near`.
pub fn stand(shape: &Arc<Shape>, face: &Face, rest: P3, near: P3) -> Result<Stand, Gone> {
    Stands::new(shape).find(face, rest, near)
}

/// The same for many that hang on the faces of one shape.
pub struct Stands<'a> {
    shape: &'a Arc<Shape>,
    /// By the step that made a face: the shape with nothing but what has to do with it.
    steps: HashMap<Arc<str>, Option<Arc<Gauge>>>,
    faces: HashMap<Face, Result<Arc<Ways>, Gone>>,
}

/// The ways to a face, and which of its solid's sides it is.
struct Ways {
    of: Arc<Gauge>,
    routes: Vec<Arc<Route>>,
    sides: Vec<Vec<u32>>,
}

impl Stands<'_> {
    pub fn new(shape: &Arc<Shape>) -> Stands<'_> {
        Stands {
            shape,
            steps: HashMap::new(),
            faces: HashMap::new(),
        }
    }

    /// See [`stand`].
    pub fn find(&mut self, face: &Face, rest: P3, near: P3) -> Result<Stand, Gone> {
        let ways = match self.faces.get(face) {
            Some(known) => known.clone()?,
            None => {
                let ways = self.ways(face);
                self.faces.insert(face.clone(), ways.clone());
                ways?
            }
        };
        nearest(&ways.of, &ways.routes, &ways.sides, rest, near, |at| {
            long(sub(at, near))
        })
    }

    fn ways(&mut self, face: &Face) -> Result<Arc<Ways>, Gone> {
        let less = || only(self.shape, &[mark(&face.by)]).map(|less| Arc::new(Gauge::new(&less)));
        let of = self.steps.entry(face.by.clone()).or_insert_with(less).clone();
        let of = of.ok_or_else(|| Gone::Solid(face.by.clone()))?;
        let (routes, sides) = of.find(face)?;
        let routes = routes.into_iter().map(Arc::new).collect();
        Ok(Arc::new(Ways { of, routes, sides }))
    }
}

/// How far a face that is folded or tilts stands out over a plane on it, beside the middle of that no farther than `wide`. 0 for one of
/// another solid than a free shape: that is flat there, or round.
pub fn rises(shape: &Arc<Shape>, face: &Face, now: &Stand, plane: Spot, wide: f64) -> f64 {
    let Some(of) = only(shape, &[mark(&face.by)]).map(|less| Gauge::new(&less)) else {
        return 0.0;
    };
    let Ok((routes, sides)) = of.find(face) else { return 0.0 };
    let mut most = 0f64;
    for route in &routes {
        let Leaf::Cage(cage) = of.leaf(route) else { continue };
        let sides = sides.concat();
        let on = of.back(route, now.at).at;
        // a copy of it elsewhere
        if sides.iter().all(|side| cage.side(*side, on).abs() > 1e-3 * wide) {
            continue;
        }
        // the plane as the solid sees it
        let at = of.back(route, plane.at).at;
        let axes = plane
            .axes
            .map(|a| scale(sub(of.back(route, add(plane.at, scale(a, wide))).at, at), 1.0 / wide));
        let by = dot(axes[0], cross(axes[1], axes[2]));
        if by == 0.0 {
            continue;
        }
        let seen = |p: P3| -> P3 {
            let p = sub(p, at);
            std::array::from_fn(|k| dot(p, cross(axes[(k + 1) % 3], axes[(k + 2) % 3])) / by)
        };
        for side in sides {
            let mut piece: Vec<P3> = cage.corners(side).into_iter().map(seen).collect();
            for (k, sign) in [(0, 1.0), (0, -1.0), (1, 1.0), (1, -1.0)] {
                piece = cut_off(&piece, |p| wide - sign * p[k]);
            }
            most = piece.iter().map(|p| p[2]).fold(most, f64::max);
        }
    }
    most
}

/// What of a flat piece lies where this is not below 0.
fn cut_off(piece: &[P3], inside: impl Fn(P3) -> f64) -> Vec<P3> {
    let mut all = vec![];
    for (i, a) in piece.iter().enumerate() {
        let b = piece[(i + 1) % piece.len()];
        let (x, y) = (inside(*a), inside(b));
        if x >= 0.0 {
            all.push(*a);
        }
        if (x < 0.0) != (y < 0.0) {
            all.push(add(*a, scale(sub(b, *a), x / (x - y))));
        }
    }
    all
}

/// When the name fits more than once, the one that is the least `far`.
fn nearest(
    of: &Gauge,
    routes: &[Arc<Route>],
    sides: &[Vec<u32>],
    rest: P3,
    near: P3,
    far: impl Fn(P3) -> f64,
) -> Result<Stand, Gone> {
    let find = Finder::new(of, 1e-6);
    let mut best: Option<(f64, Stand)> = None;
    for route in routes {
        for side in of.leaf(route).meant(sides, rest) {
            if let Some(found) = find.stand(route, side, rest, near) {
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
        let (routes, sides) = twin.gauge().find(&handle.of[on])?;
        let routes: Vec<_> = routes.into_iter().map(Arc::new).collect();
        let mut now = nearest(twin.gauge(), &routes, &sides, rest, near, far)?;
        if handle.kind != HandleKind::Face {
            let closest = |all: Vec<Reached>| {
                all.into_iter()
                    .min_by(|a, b| far(a.at).total_cmp(&far(b.at)))
                    .map(|r| r.at)
            };
            now.at = match twin.stands(handle, on, rest) {
                Standing::Here(reached) => reached.at,
                Standing::Covered(at) => at,
                Standing::Several(all) => closest(all).unwrap_or(now.at),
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
        all.flat_map(move |route| sides.concat().into_iter().map(move |side| (route.clone(), side)))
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
