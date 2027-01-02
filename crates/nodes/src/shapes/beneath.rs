// SPDX-License-Identifier: GPL-3.0-or-later
//! A face that moves, with bevels around it or at the rims of the cuts in it. They belong to where the face is, so it moves beneath them,
//! in the shape as it was before them, and they are put on again.

use std::sync::Arc;

use orrastra_field::{
    Bevel, Bevels, Eye, Gauge, HandleKind, Kinds, Operation, Reached, Rims, SeamKind, Shape, ShapeKind, Twin, Wall,
    add, cross, dot, long, scale, sub, unit,
};

use super::P3;
use super::edges::{put_on, solids};
use super::extrude::wide;
use super::move_faces::Moved;
use super::pattern::longer;

/// How straight up something has to stand on a face to go along with it.
const UP: f64 = 0.1;
/// Where along a bevel its edge is looked for.
const PARTS: [f64; 4] = [0.05, 0.35, 0.65, 0.95];

/// What is done again.
enum Step<'a> {
    /// Solids cut out or put on.
    Solids(&'a Arc<Shape>),
    /// Everything that one step has beveled.
    Bevels(&'a Arc<str>, Vec<&'a Bevel>),
}

pub(super) struct Beneath<'a> {
    /// The shape before all of them.
    pub base: &'a Arc<Shape>,
    /// The largest bevel at the rim of a cut among them.
    pub seam: f64,
    /// The last one first.
    steps: Vec<Step<'a>>,
}

impl<'a> Beneath<'a> {
    /// None when nothing at these faces has a bevel that was made after them. With `cuts` a cut in one counts as well. Where the faces go
    /// straight `into` the shape, that may go whichever way it likes.
    pub fn of(shape: &'a Arc<Shape>, faces: &[Moved], cuts: bool, into: bool) -> Option<Beneath<'a>> {
        let (mut next, mut steps, mut found) = (shape, vec![], None);
        while let ShapeKind::Joined { a, b, how, seam } = &next.kind {
            let meets = if let Some(mut all) = bevels(b) {
                let by = &next.by;
                next = a;
                // what is filled in and what is cut off are two joins of one step
                if let ShapeKind::Joined { a, b, .. } = &next.kind
                    && next.by == *by
                    && let Some(more) = bevels(b)
                {
                    all.extend(more);
                    next = a;
                }
                let meets = all.iter().any(|bevel| faces.iter().any(|face| touches(bevel, face)));
                steps.push(Step::Bevels(by, all));
                meets
            } else {
                let here: Option<Vec<bool>> = b.iter().map(|solid| goes_along(solid, *how, faces, into)).collect();
                let Some(here) = here else { break };
                steps.push(Step::Solids(next));
                next = a;
                let counts = cuts && *how == Operation::Subtract || seam.kind != SeamKind::Sharp && seam.size > 0.0;
                counts && here.contains(&true)
            };
            if meets {
                found = Some((next, steps.len()));
            }
        }
        let (base, many) = found?;
        steps.truncate(many);
        let sizes = steps.iter().map(|step| match step {
            Step::Solids(step) => match &step.kind {
                ShapeKind::Joined { seam, .. } => seam.size,
                _ => 0.0,
            },
            Step::Bevels(..) => 0.0,
        });
        let seam = sizes.fold(0.0, f64::max);
        Some(Beneath { base, seam, steps })
    }

    pub fn has_bevels(&self) -> bool {
        self.steps.iter().any(|step| matches!(step, Step::Bevels(..)))
    }

    /// The faces in the shape as it was before the steps. None when one isn't there, or was larger.
    pub fn lower(&self, of: &Arc<Shape>, faces: &[Moved]) -> Option<Vec<Moved>> {
        let lower = faces.iter().map(|face| {
            let was = face.beneath(self.base)?;
            let look = || is_apart(of, &face.rims, &was.rims).then(Vec::new);
            face.rims.once([3, 0, 0, 0], look).is_none().then_some(was)
        });
        lower.collect()
    }

    /// Whether something would be lost or left behind: a block on a face that goes up higher than that is, or one in a pocket whose floor
    /// goes.
    pub fn loses(&self, faces: &[Moved]) -> bool {
        let solids = self.steps.iter().filter_map(|step| match step {
            Step::Solids(step) => match &step.kind {
                ShapeKind::Joined { b, how, .. } if *how == Operation::Union => Some(b),
                _ => None,
            },
            Step::Bevels(..) => None,
        });
        solids.flatten().any(|solid| {
            let [low, high] = solid.hold();
            let middle = scale(add(low, high), 0.5);
            let stands: Vec<_> = beside(solid, faces).map(|(face, _)| std::ptr::from_ref(face)).collect();
            faces.iter().any(|face| {
                let (at, way) = (&face.rims.at, face.rims.at.axes[2]);
                let end = |up: f64| {
                    let p: P3 = std::array::from_fn(|k| if way[k] * up > 0.0 { high[k] } else { low[k] });
                    dot(way, sub(p, at.at))
                };
                let [floor, top] = face.under([low, high]);
                if stands.contains(&std::ptr::from_ref(face)) {
                    return end(1.0) <= top;
                }
                let [x, y, _] = at.inside(middle);
                end(-1.0) > floor && face.rims.all.iter().any(|rim| rim.is_hole && rim.has([x, y]))
            })
        })
    }

    /// The steps on a shape whose faces have moved.
    pub fn again(&self, moved: Arc<Shape>, faces: &[Moved]) -> Arc<Shape> {
        self.steps.iter().rev().fold(moved, |made, step| match step {
            Step::Bevels(by, all) => beveled(made, by, all, faces),
            Step::Solids(step) => match &step.kind {
                ShapeKind::Joined { b, how, seam, .. } => {
                    let b = b.iter().map(|solid| reaching(solid, *how, faces)).collect();
                    let (a, how, seam) = (made, *how, *seam);
                    Shape::new(ShapeKind::Joined { a, b, how, seam }, &step.by)
                }
                _ => made,
            },
        })
    }
}

/// Whether what came later has cut a face in two. Only the one that was picked goes, but beneath it they are still one.
fn is_apart(of: &Arc<Shape>, now: &Rims, was: &Rims) -> bool {
    const MANY: usize = 40;
    let fine = 1e-5 * wide(&was.all[0]);
    let gauge = Gauge::new(of);
    let mut probe = gauge.probe();
    let inside = |rims: &Rims, p: [f64; 2]| {
        let (holes, lines): (Vec<_>, Vec<_>) = rims.all.iter().partition(|rim| rim.is_hole);
        lines.iter().any(|rim| rim.has(p)) && !holes.iter().any(|rim| rim.has(p))
    };
    let [(left, wide), (low, tall)] = [0, 1].map(|k| {
        let all = was.all.iter().flat_map(|rim| &rim.points).map(|p| p[k]);
        let least = all.clone().fold(f64::MAX, f64::min);
        (least, all.fold(f64::MIN, f64::max) - least)
    });
    (0..MANY * MANY).any(|i| {
        let part = |i: usize| (i as f64 + 0.5) / MANY as f64;
        let (x, y) = (left + wide * part(i % MANY), low + tall * part(i / MANY));
        let [u, v, _] = now.at.inside(was.at.outside([x, y, 0.0]));
        if !inside(was, [x, y]) || inside(now, [u, v]) {
            return false;
        }
        let mut value = |up: f64| probe.value(was.at.outside([x, y, up]));
        value(fine) > 0.0 && value(-fine) < 0.0 && value(0.0).abs() < 0.1 * fine
    })
}

fn bevels(solids: &[Arc<Shape>]) -> Option<Vec<&Bevel>> {
    let one = solids.iter().map(|solid| match &solid.kind {
        ShapeKind::Bevel(bevel) => Some(&**bevel),
        _ => None,
    });
    one.collect()
}

/// Whether one of its walls lies in a face, or that is where it ends.
fn touches(bevel: &Bevel, face: &Moved) -> bool {
    let ends = bevel.ends.iter().flatten().map(|end| &end.wall);
    bevel.walls.iter().chain(ends).any(|wall| lies_in(wall, face))
}

fn lies_in(wall: &Wall, face: &Moved) -> bool {
    let at = &face.rims.at;
    let size = wide(&face.rims.all[0]);
    wall.is_flat() && dot(wall.way, at.axes[2]).abs() > 1.0 - 1e-9 && wall.look(at.at).0.abs() < 1e-6 * size
}

/// The faces that have a side of this solid beside them, and how straight up from each it stands.
fn beside<'f>(solid: &'f Shape, faces: &'f [Moved]) -> impl Iterator<Item = (&'f Moved, Option<f64>)> {
    let axis = match &solid.kind {
        ShapeKind::Placed(spot, of) => match &of.kind {
            ShapeKind::Pulled(pulled) => Some((spot.turn(pulled.spot().axes[2]), pulled.ends)),
            _ => None,
        },
        _ => None,
    };
    let is_beside = |face: &&Moved| face.beside.contains(&solid.by);
    let up = move |face: &Moved| {
        let (axis, ends) = axis?;
        let up = dot(axis, face.rims.at.axes[2]);
        (up > UP || up < -UP && ends.air().is_some_and(|[air, _]| air > 0.0)).then_some(up)
    };
    faces.iter().filter(is_beside).map(move |face| (face, up(face)))
}

/// Whether a solid stands on a face that moves, or is a cut in one. None when it can't be done again after that.
fn goes_along(solid: &Shape, how: Operation, faces: &[Moved], into: bool) -> Option<bool> {
    if how == Operation::Intersect || faces.iter().any(|face| face.faces.iter().any(|f| f.by == solid.by)) {
        return None;
    }
    if into && how == Operation::Subtract {
        return Some(beside(solid, faces).next().is_some());
    }
    let mut stands = false;
    for (_, up) in beside(solid, faces) {
        up?;
        stands = true;
    }
    Some(stands)
}

/// The same solid, so long that it still cuts through the face, or stands on it, where that is now.
fn reaching(solid: &Arc<Shape>, how: Operation, faces: &[Moved]) -> Arc<Shape> {
    let [mut low, mut high] = [0f64; 2];
    for (face, up) in beside(solid, faces) {
        let Some(up) = up else { continue };
        let [into, out] = [-face.goes[0], face.goes[1]].map(|far| far.max(0.0) / up.abs());
        match how {
            Operation::Union => low = low.max(into),
            _ if up > 0.0 => high = high.max(out),
            _ => low = low.max(out),
        }
    }
    match (low > 0.0, high > 0.0) {
        (false, false) => solid.clone(),
        _ => longer(&longer(solid, Operation::Union, high), Operation::Subtract, low),
    }
}

/// The bevels of one step on the same edges, wherever these are now.
fn beveled(shape: Arc<Shape>, by: &Arc<str>, all: &[&Bevel], faces: &[Moved]) -> Arc<Shape> {
    // where a face went up, the edges there go on along other solids, which have names of their own
    let mut edges: Vec<(usize, Reached)> = vec![];
    let twin = Twin::new(&shape);
    for bevel in all {
        for found in find(&twin, bevel, faces) {
            if !edges.iter().any(|(_, known)| known.handle == found.handle) {
                edges.push((bevel.edge, found));
            }
        }
    }
    let Some(first) = all.first().filter(|_| !edges.is_empty()) else {
        return shape;
    };
    let want = Bevels {
        size: first.asked,
        flat: first.flat,
        ratio: first.ratio,
        held: first.held,
        // those it went around to are here as well
        follow: false,
    };
    let places: Vec<_> = edges.iter().map(|(_, e)| (&e.handle, e.on, e.rest)).collect();
    let mut made = twin.bevels(&places, want).all;
    made.iter_mut().for_each(|bevel| bevel.edge = edges[bevel.edge].0);
    put_on(shape, by, solids(made, by))
}

/// The place so far along a bevel.
fn along(bevel: &Bevel, mut far: f64) -> P3 {
    for two in bevel.stops.windows(2) {
        let way = sub(two[1].at, two[0].at);
        if far <= long(way) {
            return add(two[0].at, scale(way, far / long(way).max(f64::MIN_POSITIVE)));
        }
        far -= long(way);
    }
    bevel.stops[bevel.stops.len() - 1].at
}

/// The edges where the two walls of a bevel meet now, at some of its places.
fn find(twin: &Twin, bevel: &Bevel, faces: &[Moved]) -> Vec<Reached> {
    // the plane of a wall as it is now: how far a place is from it, and which way that grows
    let look = |wall: &Wall, p: P3| {
        let Some(face) = faces.iter().find(|face| lies_in(wall, face)) else {
            return wall.look(p);
        };
        let ([high, x, y], at) = (face.plane, &face.rims.at);
        let way = scale(unit(at.turn([-x, -y, 1.0])), dot(wall.way, at.axes[2]).signum());
        (dot(way, sub(p, at.outside([0.0, 0.0, high]))), way)
    };
    let n = bevel.stops.len();
    // by its length, as stops crowd near its ends, where the edges beside it are as near
    let all: f64 = bevel.stops.windows(2).map(|two| long(sub(two[1].at, two[0].at))).sum();
    let mut places: Vec<P3> = PARTS.iter().map(|part| along(bevel, part * all)).collect();
    // and where it goes on up to a face
    for (end, [last, before]) in bevel.ends.iter().flatten().zip([[0, 1], [n - 1, n.saturating_sub(2)]]) {
        let (at, back) = (bevel.stops[last].at, bevel.stops[before].at);
        let along = unit(sub(at, back));
        let (far, way) = look(&end.wall, at);
        let more = -far / dot(along, way);
        if more.is_finite() && more > 1e-3 * bevel.asked {
            places.extend(PARTS.map(|part| add(at, scale(along, part * more))));
        }
    }
    let found = places.into_iter().filter_map(|mut p| {
        let mut out = [0.0; 3];
        for _ in 0..8 {
            let [(u, a), (v, b)] = bevel.walls.each_ref().map(|wall| look(wall, p));
            let c = dot(a, b);
            let square = (1.0 - c * c).max(1e-6);
            p = sub(p, add(scale(a, (u - v * c) / square), scale(b, (v - u * c) / square)));
            out = add(a, b);
        }
        // from the air, which is where the walls of a bevel that is cut off face
        let ahead = scale(unit(out), if bevel.outside { -1.0 } else { 1.0 });
        let other = if ahead[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let right = unit(cross(ahead, other));
        let pixels = 100.0 / bevel.asked;
        let eye = Eye {
            from: sub(p, scale(ahead, bevel.asked)),
            right: scale(right, pixels),
            up: scale(cross(right, ahead), pixels),
            ahead,
            flat: true,
        };
        let kinds = Kinds {
            points: false,
            edges: true,
            faces: false,
        };
        // where a face tilts about its middle the old one still touches the new
        let old = |r: &Reached| {
            r.handle
                .of
                .iter()
                .any(|of| faces.iter().any(|face| face.faces.contains(of)))
        };
        let far = |r: &Reached| long(sub(r.at, p));
        let all = twin.under(&eye, [0.0; 2], 4.0, kinds).into_iter();
        let all = all.filter(|r| r.handle.kind == HandleKind::Edge && !old(r) && far(r) < 0.05 * bevel.asked);
        all.min_by(|a, b| far(a).total_cmp(&far(b)))
    });
    found.collect()
}
