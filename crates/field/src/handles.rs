// SPDX-License-Identifier: GPL-3.0-or-later
//! The points, edges and faces of a shape, for a hand to grab. None are stored: they are where the sides of its solids meet and
//! show. They are looked for on a sharp twin, the same shape with every seam and bevel at 0, so a bevel hides no edge.
//!
//! A side is followed as if it had no end ([`crate::gauge`]'s routes), so where two or three meet is worked out exactly. What
//! is found that way counts only if there is surface on each of them right beside it.

mod bevels;
mod drawn;
mod net;
mod sizes;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use crate::gauge::{Face, Gauge, Gone, Probe, Route};
use crate::hang::Stand;
use crate::leaf::{HIGH, Leaf};
use crate::outline::{area, moved};
use crate::shape::{Bend, Contour, Ends, Lean, Pulled, Seam, SeamKind, Shape, ShapeKind};
use crate::vec3::{add, cross, dot, long, scale, sub, unit};

pub use net::{FaceOutline, Net, NetEdge, NetFace, NetMaker, NetPiece, NetPoint, Rim, RimSide, Rims, face_axes};
pub use sizes::Bearing;

type P3 = [f64; 3];
type P2 = [f64; 2];

pub(crate) use bevels::Asked as AskedBevels;
pub use bevels::{Bevels, Made, Unbeveled};
pub(crate) use drawn::drawn_lines;

/// How many rays go out beside the pointer, on two rings.
const RINGS: [(f64, u32); 2] = [(0.55, 6), (1.0, 12)];
/// As long as this in a row, a walk along an edge has lost its way.
const LONGEST: usize = 4096;
/// Two sides that meet at a smaller angle make no edge: about half a degree.
const LEVEL: f64 = 0.01;
/// More sides than these in one place are not all tried with each other: of those in one plane one, and then the nearest.
const MOST_SIDES: usize = 14;
/// How often a look asks how far a place is from a side, before it stops looking for more points and edges.
const MOST_ASKED: usize = 12_000;
/// More ways to put a name's parts together are not tried.
const MOST_WAYS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HandleKind {
    Point,
    Edge,
    Face,
}

/// A point, an edge or a face, named for good by the sides that make it: one for a face, two for an edge, three for a point.
/// Where two sides of a drawn outline follow each other, the outline's point stands for both.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Handle {
    pub kind: HandleKind,
    /// Sorted, so the same handle always has the same name.
    pub of: Vec<Face>,
}

/// Which kinds are looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kinds {
    pub points: bool,
    pub edges: bool,
    pub faces: bool,
}

impl Kinds {
    pub const ALL: Kinds = Kinds {
        points: true,
        edges: true,
        faces: true,
    };
}

/// Where a person looks from, in the shape's space: a place `p` with `d = p - from` is seen at `[right . d, up . d]`,
/// divided by `ahead . d` unless it is `flat`. In pixels, so an object that is sized unevenly is seen as it is.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub from: P3,
    pub right: P3,
    pub up: P3,
    pub ahead: P3,
    pub flat: bool,
}

/// A handle and where it is.
#[derive(Clone, Debug)]
pub struct Reached {
    pub handle: Handle,
    /// On the sharp shape. Of an edge or a face the place nearest to what was asked.
    pub at: P3,
    /// The part of the handle whose solid says where on it this is: the one that came last. An edge that a cut made goes along
    /// with the cut.
    pub on: usize,
    /// `at` as that solid has it, told from its own axes.
    pub rest: P3,
    /// Which way each side faces there.
    pub out: Vec<P3>,
    /// Where one meter along the own X, Y and Z of that solid goes there, through copies, mirrors, bends and sizes.
    pub axes: [P3; 3],
    /// Of a round wall. The solid's own, before anything sized it.
    pub radius: Option<f64>,
    /// Each side there is a plane, all of it.
    pub flat: bool,
    sides: Vec<Side>,
}

impl Reached {
    /// Which of the sides that meet here belong to the solid it goes along with, as [`Reached::out`] has them. The others were
    /// there before.
    pub fn own(&self) -> Vec<bool> {
        let last = self.sides.iter().map(|s| s.route.leaf).max();
        self.sides.iter().map(|s| Some(s.route.leaf) == last).collect()
    }
}

fn is_plane(of: &Gauge, side: &Side) -> bool {
    of.is_straight(&side.route) && of.leaf(&side.route).is_flat(side.side)
}

/// An edge as a whole, with the places on it and beside it that mean something.
#[derive(Clone, Debug, Default)]
pub struct Course {
    /// From one end to the other. Closed, the last is the first.
    pub line: Vec<P3>,
    /// None when it goes round.
    pub ends: Option<[P3; 2]>,
    /// Halfway along it. None when it goes round.
    pub middle: Option<P3>,
    /// Of an edge that is a circle or a part of one.
    pub center: Option<P3>,
}

impl Course {
    pub fn is_straight(&self) -> bool {
        self.ends.is_some() && self.center.is_none() && self.line.len() == 2
    }

    /// Of a circle, or a part of one: two ways from its center to places on it, not along each other.
    pub fn arms(&self) -> Option<[P3; 2]> {
        let center = self.center?;
        Some([0, self.line.len() / 3].map(|i| sub(self.line[i], center)))
    }
}

/// What a name comes to in a shape.
#[derive(Clone, Debug)]
pub enum Standing {
    /// It shows, and here.
    Here(Box<Reached>),
    /// Its sides are there and meet, but at this place the shape was cut away or something was joined on.
    Covered(P3),
    /// It is there more than once, and none is clearly the nearest.
    Several(Vec<Reached>),
    Gone(Gone),
}

/// A shape made ready to find its handles.
#[derive(Debug)]
pub struct Twin {
    real: Gauge,
    /// None when the shape is sharp itself.
    sharp: Option<Gauge>,
}

/// A side of a solid, on one way through the shape.
#[derive(Clone, Debug, PartialEq)]
struct Side {
    route: Arc<Route>,
    side: u32,
}

/// Asks the sharp shape for one answer.
pub(crate) struct Finder<'a> {
    of: &'a Gauge,
    probe: Probe<'a>,
    /// What counts as here and what as beside it.
    fine: f64,
    /// How often it was asked how far a place is from a side.
    asked: Cell<usize>,
    /// Of sides that lie in one plane, the one of the earlier solid comes first, not the one whose node's id comes first.
    by_step: bool,
    /// Faces of a cage that are one plane count as one, as for what runs along an edge of both.
    whole: bool,
    /// Whether faces were drawn on the shape.
    drawn: bool,
    /// The line around a drawn face is an edge of the face it was drawn on, not of its own.
    beyond: bool,
}

impl Eye {
    fn deep(&self, p: P3) -> f64 {
        if self.flat {
            1.0
        } else {
            dot(self.ahead, sub(p, self.from))
        }
    }

    /// Where a place is seen, in pixels.
    pub fn sees(&self, p: P3) -> P2 {
        let (d, deep) = (sub(p, self.from), self.deep(p));
        [dot(self.right, d) / deep, dot(self.up, d) / deep]
    }

    /// How wide a pixel is at a place, across the wider way.
    pub fn pixel(&self, p: P3) -> f64 {
        self.deep(p).abs() / long(self.right).min(long(self.up))
    }

    /// The ray through a pixel. Its way has length 1.
    pub fn ray(&self, [x, y]: P2) -> [P3; 2] {
        let across = |v: P3, by: f64| if self.flat { v } else { sub(v, scale(self.ahead, by)) };
        let way = unit(cross(across(self.right, x), across(self.up, y)));
        let way = scale(way, if dot(way, self.ahead) < 0.0 { -1.0 } else { 1.0 });
        if !self.flat {
            return [self.from, way];
        }
        // the place in the plane of the eye that is seen there
        let off = [(self.right, x), (self.up, y), (self.ahead, 0.0)];
        [add(self.from, meet(off).unwrap_or([0.0; 3])), way]
    }
}

/// Where three planes meet, each given by which way it faces and how far it is from the middle. None when it is nowhere.
fn meet([(a, x), (b, y), (c, z)]: [(P3, f64); 3]) -> Option<P3> {
    let all = dot(a, cross(b, c));
    let size = long(a) * long(b) * long(c);
    if all.abs() <= 1e-4 * size {
        return None;
    }
    let to = add(add(scale(cross(b, c), x), scale(cross(c, a), y)), scale(cross(a, b), z));
    Some(scale(to, 1.0 / all))
}

/// One for each thread, see [`Twin::sight`].
pub struct Sight<'a> {
    twin: &'a Twin,
    real: Probe<'a>,
    sharp: Probe<'a>,
}

impl Sight<'_> {
    /// Whether nothing of the shape hides a place on its sharp self.
    pub fn sees(&mut self, eye: &Eye, p: P3) -> bool {
        self.twin.seen(&mut self.real, &mut self.sharp, eye, p)
    }

    /// A place on an edge as the shape is drawn: in the middle of the bevel or the round that took the sharp edge away. `along` is which
    /// way the edge goes there. None where that can't be told, as right at its end.
    pub fn drawn(&mut self, p: P3, along: P3) -> Option<P3> {
        let size = self.twin.real.long();
        if self.twin.sharp.is_none() || self.real.value(p).abs() <= 1e-6 * size {
            return Some(p);
        }
        // Halfway between both walls. The real shape can't be asked for that: so far off a bevel its value is only a guide.
        let out = self.between_walls(p, along, 1e-5 * size)?;
        // a bevel outside lies in the sharp shape, one that fills an inside edge lies out of it
        let way = scale(out, -self.real.value(p).signum());
        let (mut on, mut far) = (p, 0.0);
        for _ in 0..64 {
            let v = self.real.value(on);
            if v.abs() <= 1e-9 * size {
                return Some(on);
            }
            far += if dot(way, out) < 0.0 { v } else { -v };
            on = add(p, scale(way, far));
        }
        None
    }

    /// The middle of the air around an edge of the sharp shape, looked at on a small ring around it. None where that isn't one piece.
    fn between_walls(&mut self, p: P3, along: P3, near: f64) -> Option<P3> {
        const PLACES: usize = 24;
        let [one, other] = sizes::across(unit(along));
        let at = |turn: f64| add(scale(one, turn.cos()), scale(other, turn.sin()));
        let mut is_air = |turn: f64| self.sharp.value(add(p, scale(at(turn), near))) > 1e-3 * near;
        let step = std::f64::consts::TAU / PLACES as f64;
        let all: Vec<bool> = (0..PLACES).map(|i| is_air((i as f64 + 0.37) * step)).collect();
        let (mut begins, mut ends) = (vec![], vec![]);
        for i in 0..PLACES {
            let next = all[(i + 1) % PLACES];
            if next == all[i] {
                continue;
            }
            let (mut before, mut after) = ((i as f64 + 0.37) * step, (i as f64 + 1.37) * step);
            for _ in 0..12 {
                let middle = 0.5 * (before + after);
                if is_air(middle) == next {
                    after = middle;
                } else {
                    before = middle;
                }
            }
            if next { &mut begins } else { &mut ends }.push(after);
        }
        let ([from], [to]) = (&begins[..], &ends[..]) else {
            return None;
        };
        let to = if to < from { to + std::f64::consts::TAU } else { *to };
        Some(at(0.5 * (from + to)))
    }

    /// The face that is seen at a pixel, and where.
    pub fn face(&mut self, eye: &Eye, at: P2) -> Option<(Face, P3)> {
        let [from, way] = eye.ray(at);
        let p = add(
            from,
            scale(way, walk(&mut self.real, eye, from, way, 0.05, f64::INFINITY)?),
        );
        Some((self.real.face(p)?, p))
    }
}

impl Twin {
    pub fn new(shape: &Arc<Shape>) -> Twin {
        let sharp = sharp(shape);
        Twin {
            real: Gauge::new(shape),
            sharp: (!Arc::ptr_eq(&sharp, shape)).then(|| Gauge::new(&sharp)),
        }
    }

    pub fn gauge(&self) -> &Gauge {
        &self.real
    }

    fn finder(&self, fine: f64) -> Finder<'_> {
        Finder::new(self.sharp.as_ref().unwrap_or(&self.real), fine)
    }

    /// What a hand can grab within `reach` pixels of a pixel, the likeliest first: points, then edges, then the face right there.
    /// It takes a millisecond or so, more for a bent shape, so not on the window's thread. Where dozens of sides meet in one place, such as
    /// in the middle of a wheel, it stops after a while: then points and edges can be missing there, those of the farther sides first.
    pub fn under(&self, eye: &Eye, at: P2, reach: f64, kinds: Kinds) -> Vec<Reached> {
        let [low, high] = self.real.size();
        if (0..3).any(|k| low[k] > high[k]) {
            return vec![]; // solids that nowhere have a place in common
        }
        let mut real = self.real.probe();
        let [from, way] = eye.ray(at);
        let middle = walk(&mut real, eye, from, way, 0.01, f64::INFINITY);
        let mut all = vec![];
        if kinds.points || kinds.edges {
            let middle = middle.map(|far| add(from, scale(way, far)));
            self.meetings(&mut real, eye, at, reach, middle, kinds, &mut all);
        }
        let off = |r: &Reached| {
            let [x, y] = eye.sees(r.at);
            (x - at[0]).hypot(y - at[1])
        };
        all.sort_by(|a, b| a.handle.kind.cmp(&b.handle.kind).then(off(a).total_cmp(&off(b))));
        if let Some(far) = middle.filter(|_| kinds.faces) {
            let p = add(from, scale(way, far));
            all.extend(self.face(&mut real, p, 0.1 * eye.pixel(p)));
        }
        all
    }

    /// The face at a place on the shape as it is drawn, or no farther than `fine` from it.
    pub fn face_at(&self, p: P3, fine: f64) -> Option<Reached> {
        self.face(&mut self.real.probe(), p, fine)
    }

    fn face(&self, real: &mut Probe, p: P3, fine: f64) -> Option<Reached> {
        // onto the surface: whose it is beside it says little where two are near
        let normal = real.normal(p, 0.1 * fine);
        let mut p = p;
        for _ in 0..3 {
            p = sub(p, scale(normal, real.value(p)));
        }
        let face = real.face(p)?;
        let mut own = face.clone();
        own.side.clear();
        let who = real.owner(p).1;
        let route = self.real.routes(p, fine + 1e-9 * self.real.long());
        let route = route.into_iter().find(|r| {
            r.leaf == who.leaf && {
                let called = self.real.called(r, String::new());
                called == own
            }
        })?;
        let side = Side {
            side: self.real.leaf(&route).side_at(who.at),
            route: Arc::new(route),
        };
        Some(Reached {
            handle: Handle {
                kind: HandleKind::Face,
                of: vec![face],
            },
            at: p,
            on: 0,
            rest: self.real.rest(&side.route, who.at),
            out: vec![normal],
            axes: axes(&self.real, &side.route, p, 0.1 * fine),
            radius: self.real.leaf(&side.route).radius(side.side),
            flat: is_plane(&self.real, &side),
            sides: vec![side],
        })
    }

    /// Points and edges near a pixel. `middle` is what is seen there on the shape as it is drawn.
    #[allow(clippy::too_many_arguments)]
    fn meetings(
        &self,
        real: &mut Probe,
        eye: &Eye,
        at: P2,
        reach: f64,
        middle: Option<P3>,
        kinds: Kinds,
        all: &mut Vec<Reached>,
    ) {
        let mut find = self.finder(0.0);
        let mut places: Vec<(P3, f64)> = vec![];
        let around = RINGS.into_iter().flat_map(|(far, many)| {
            (0..many).map(move |i| {
                let turn = f64::from(i) / f64::from(many) * std::f64::consts::TAU + far;
                [turn.cos() * far, turn.sin() * far]
            })
        });
        let hits = std::iter::once([0.0; 2]).chain(around).filter_map(|[x, y]| {
            let [from, way] = eye.ray([at[0] + x * reach, at[1] + y * reach]);
            let far = walk(&mut find.probe, eye, from, way, 0.3, f64::INFINITY)?;
            Some(add(from, scale(way, far)))
        });
        for p in hits.chain(middle) {
            // what is close together has the same sides around it
            let wide = reach * eye.pixel(p);
            if !places.iter().any(|(q, _)| long(sub(*q, p)) < 0.6 * wide) {
                places.push((p, wide));
            }
        }
        let far = |p: P3| {
            let [x, y] = eye.sees(p);
            (x - at[0]).hypot(y - at[1])
        };
        // what was looked at already, from another place or by other sides
        let mut done: Vec<P3> = vec![];
        let mut pairs: Vec<[Side; 2]> = vec![];
        for (middle, wide) in places {
            find.fine = (0.02 * wide / reach).max(1e-9 * find.of.long());
            let near = find.near(middle, 1.7 * wide);
            let some = find.likeliest(&near, middle);
            for i in 0..some.len() {
                for k in i + 1..some.len() {
                    if find.asked.get() > MOST_ASKED {
                        return;
                    }
                    if kinds.points {
                        for l in k + 1..some.len() {
                            let three = [some[i], some[k], some[l]];
                            let Some(p) = find.meet(&three, middle, 4.0 * wide) else {
                                continue;
                            };
                            if far(p) > reach || done.iter().any(|q| long(sub(*q, p)) <= find.fine) {
                                continue;
                            }
                            done.push(p);
                            all.extend(
                                find.point(p, &near)
                                    .filter(|_| self.seen(real, &mut find.probe, eye, p)),
                            );
                        }
                    }
                    if kinds.edges {
                        let two = [some[i].clone(), some[k].clone()];
                        if pairs.contains(&two) {
                            continue;
                        }
                        pairs.push(two.clone());
                        let Some(found) = find.edge_at(
                            [&two[0], &two[1]],
                            middle,
                            wide,
                            &near,
                            eye,
                            at,
                            reach,
                            &mut |probe, p| self.seen(real, probe, eye, p),
                        ) else {
                            continue;
                        };
                        // others in the same planes give the same edge
                        let same = |r: &Reached| r.handle == found.handle && long(sub(r.at, found.at)) <= wide;
                        if !all.iter().any(same) {
                            all.push(found);
                        }
                    }
                }
            }
        }
    }

    /// Says of many places whether they are seen.
    pub fn sight(&self) -> Sight<'_> {
        let sharp = self.sharp.as_ref().unwrap_or(&self.real);
        Sight {
            twin: self,
            real: self.real.probe(),
            sharp: sharp.probe(),
        }
    }

    /// Whether nothing hides a place of the sharp shape. What only fills an inside edge doesn't count.
    fn seen(&self, real: &mut Probe, sharp: &mut Probe, eye: &Eye, p: P3) -> bool {
        let [from, way] = eye.ray(eye.sees(p));
        let (px, far) = (eye.pixel(p), dot(sub(p, from), way));
        // most hidden places are so soon found to be: a few places before them are in the material
        let most = self.real.long().min(if eye.flat { f64::INFINITY } else { far });
        let steps = std::iter::successors(Some(4.0 * px), |d| Some(2.0 * d)).take_while(|d| *d < most);
        for d in steps {
            let q = add(from, scale(way, far - d));
            if sharp.value(q) < -0.1 * px && real.value(q) < -0.1 * px {
                return false;
            }
        }
        // beside a round edge more is seen than past the sharp one
        let Some(hit) = walk(real, eye, from, way, 0.001, far - 3.0 * px) else {
            return true;
        };
        [0.1, 0.5, 0.9].iter().all(|part| {
            let q = add(from, scale(way, hit + part * (far - hit)));
            real.value(q) <= 0.03 * px && sharp.value(q) >= -0.03 * px
        })
    }

    /// Every way the parts of a name can be put together, where that is, how far from the place that is meant, and the handle there
    /// if it shows.
    #[allow(clippy::type_complexity)]
    fn places(
        &self,
        find: &mut Finder,
        handle: &Handle,
        on: usize,
        rest: P3,
    ) -> Result<Vec<(f64, P3, Option<Reached>)>, Gone> {
        let mut parts = vec![];
        for face in &handle.of {
            parts.push(find.of.find(face)?);
        }
        // each way of each part with each of the others
        let mut sets: Vec<(Option<Arc<Route>>, Vec<Side>)> = vec![(None, vec![])];
        for (i, (routes, sides)) in parts.into_iter().enumerate() {
            let routes: Vec<_> = routes.into_iter().map(Arc::new).collect();
            let more = sets.iter().flat_map(|(first, set)| {
                let ways = routes.iter().flat_map(|route| {
                    let all = match handle.kind {
                        HandleKind::Face => vec![find.of.leaf(route).meant(&sides, rest)],
                        _ => sides.clone(),
                    };
                    all.into_iter().map(move |sides| (route, sides))
                });
                ways.map(|(route, sides)| {
                    let side = |side: &u32| Side {
                        route: route.clone(),
                        side: *side,
                    };
                    let first = if i == on { Some(route.clone()) } else { first.clone() };
                    (first, set.iter().cloned().chain(sides.iter().map(side)).collect())
                })
                .collect::<Vec<_>>()
            });
            sets = more.take(MOST_WAYS).collect();
        }
        // flat pieces of a cage make a point or an edge only where they have one in common
        let own = |set: &[Side], of: &Side| -> Vec<u32> {
            let same = set.iter().filter(|s| s.route == of.route);
            same.map(|s| s.side).collect()
        };
        sets.retain(|(_, set)| set.iter().all(|s| find.of.leaf(&s.route).meet(&own(set, s))));
        let mut all: Vec<(f64, P3, Option<Reached>)> = vec![];
        for (route, set) in sets {
            let start = route.and_then(|route| find.forth(&route, find.of.lies_at(&route, rest), None));
            let Some(start) = start else {
                continue;
            };
            let sides: Vec<&Side> = set.iter().collect();
            let Some(p) = find.meet(&sides, start, 4.0 * find.of.long()) else {
                continue;
            };
            let around = find.near(p, 10.0 * find.fine);
            let found = match handle.kind {
                HandleKind::Point => find.point(p, &around),
                HandleKind::Edge => find.edge(p, &around, [sides[0], sides[1]]),
                HandleKind::Face => find.side(p, sides[0]).or_else(|| find.round(start, sides[0])),
            };
            // where many meet it may go by others first: the place is what counts
            let found = found.map(|found| Reached {
                handle: handle.clone(),
                on,
                rest,
                ..found
            });
            let p = found.as_ref().map_or(p, |found| found.at);
            all.push((long(sub(p, start)), p, found));
        }
        Ok(all)
    }

    /// Where a handle is now, by its name. `rest` says which place of it is meant, as the solid of the part `on` sees it: from
    /// there the shortest way onto all of its sides. Where the name fits more than once, one has to be twice as near as the next.
    pub fn stands(&self, handle: &Handle, on: usize, rest: P3) -> Standing {
        let mut find = self.finder(1e-6 * self.real.long());
        let mut all = match self.places(&mut find, handle, on, rest) {
            Ok(all) => all,
            Err(gone) => return Standing::Gone(gone),
        };
        let Some(least) = all.iter().map(|(far, ..)| *far).min_by(f64::total_cmp) else {
            return Standing::Gone(Gone::Apart);
        };
        all.retain(|(far, ..)| *far <= 2.0 * least + find.fine);
        let place = all[0].1;
        let mut here: Vec<Reached> = vec![];
        for found in all.into_iter().filter_map(|(.., found)| found) {
            if !here.iter().any(|h| long(sub(h.at, found.at)) < 10.0 * find.fine) {
                here.push(found);
            }
        }
        match here.len() {
            0 => Standing::Covered(place),
            1 => Standing::Here(Box::new(here.remove(0))),
            _ => Standing::Several(here),
        }
    }

    /// As [`Twin::stands`], for what is shown as picked: a face or an edge that is cut away or covered at its place, but shows elsewhere,
    /// is there. An inset's new face is so, when the hand had clicked where its rim came to be, and a loop that goes across a pocket.
    pub fn shows(&self, handle: &Handle, on: usize, rest: P3) -> Standing {
        let there = self.stands(handle, on, rest);
        if handle.kind == HandleKind::Point || !matches!(there, Standing::Covered(_)) {
            return there;
        }
        // farther and farther around its place, to all sides alike
        let long = self.real.long();
        for ring in 1..=10 {
            let far = long * 0.04 * f64::from(ring);
            for i in 0..24 {
                let z = 1.0 - (f64::from(i) + 0.5) / 12.0;
                let (sin, cos) = (f64::from(i) * 2.399963).sin_cos();
                let flat = (1.0 - z * z).sqrt();
                let beside = add(rest, scale([flat * cos, flat * sin, z], far));
                if let here @ (Standing::Here(_) | Standing::Several(_)) = self.stands(handle, on, beside) {
                    return here;
                }
            }
        }
        there
    }

    /// An edge from one end to the other, or once round, no more than `fine` off. Only the place itself for anything else. A straight one
    /// goes on where others lie flush with its faces: for whoever looks at it, it is one.
    pub fn line(&self, edge: &Reached, fine: f64) -> Vec<P3> {
        let [a, b] = &edge.sides[..] else { return vec![edge.at] };
        let mut find = self.finder(1e-3 * fine);
        let along = find.along([a, b], edge.at);
        let (ahead, round) = find.follow([a, b], edge.at, along, fine);
        if round {
            return ahead;
        }
        let (mut all, _) = find.follow([a, b], edge.at, scale(along, -1.0), fine);
        all.reverse();
        all.extend(&ahead[1..]);
        // the line around a drawn face is no fold, and ends at its corners
        if edge.flat && dot(edge.out[0], edge.out[1]) < 1.0 - 1e-9 {
            for _ in 0..2 {
                all.reverse();
                self.goes_on(&mut find, edge, &mut all, fine);
            }
        }
        all
    }

    /// A place of the plane that all of a flat face lies in, and which way that faces. None for a round one, and where its name means
    /// several sides.
    pub fn plane(&self, face: &Reached) -> Option<[P3; 2]> {
        let own = &face.sides.first()?.route;
        let (ways, sides) = self.real.find(&face.handle.of[0]).ok()?;
        // it can come in more than one step of the shape, mostly at the same place
        let goes_there = |way: &Route| {
            let same =
                |p: P3| long(sub(self.real.back(way, p).at, self.real.back(own, p).at)) < 1e-9 * self.real.long();
            let beside = |k: usize| std::array::from_fn(|i| face.at[i] + if i == k { self.real.long() } else { 0.0 });
            self.real.is_straight(way) && same(face.at) && (0..3).all(|k| same(beside(k)))
        };
        let is_one = matches!(&sides[..], [one] if one.len() == 1) && ways.iter().all(goes_there);
        (is_one && face.flat).then(|| [face.at, face.out[0]])
    }

    /// Past its last place.
    fn goes_on(&self, find: &mut Finder, edge: &Reached, all: &mut [P3], fine: f64) {
        const MOST: usize = 64;
        let out = [edge.out[0], edge.out[1]];
        for _ in 0..MOST {
            let [.., before, last] = all[..] else { return };
            let way = unit(sub(last, before));
            let Some(next) = find.goes_on(out, last, way) else {
                return;
            };
            let [a, b] = &next.sides[..] else { return };
            let (more, _) = find.follow([a, b], next.at, way, fine);
            let Some(end) = more.last().filter(|p| dot(sub(**p, last), way) > 0.0) else {
                return;
            };
            // straight, so nothing between counts
            let n = all.len() - 1;
            all[n] = *end;
        }
    }

    /// Where a face is seen along a straight line over the view, looked at every `apart` pixels: places on the shape as it is
    /// drawn, piece by piece. With its plane only rays that meet the face there are followed, which saves most of the work. What is
    /// rounded off at its rim is left out then.
    pub fn stripe(&self, eye: &Eye, [a, b]: [P2; 2], apart: f64, face: &Face, plane: Option<[P3; 2]>) -> Vec<Vec<P3>> {
        const CLOSE: f64 = 0.05;
        let mut real = self.real.probe();
        let mut seen = |part: f64| {
            let [from, way] = eye.ray([a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part]);
            if let Some([at, out]) = plane {
                let far = dot(sub(at, from), out) / dot(way, out);
                let p = add(from, scale(way, far));
                let is_ahead = dot(way, out) < 0.0 && (eye.flat || far > 0.0);
                let is_on =
                    is_ahead && real.value(p).abs() < CLOSE * eye.pixel(p) && real.face(p).as_ref() == Some(face);
                if !is_on {
                    return None; // also beside it, where the numbers are no numbers
                }
                // with nothing in front of it up to the last pixel it is seen
                if walk(&mut real, eye, from, way, CLOSE, far - eye.pixel(p)).is_none() {
                    return Some(p);
                }
            }
            let p = add(from, scale(way, walk(&mut real, eye, from, way, CLOSE, f64::INFINITY)?));
            (real.face(p).as_ref() == Some(face)).then_some(p)
        };
        let many = ((b[0] - a[0]).hypot(b[1] - a[1]) / apart).ceil().max(1.0);
        let (mut all, mut piece) = (vec![], vec![]);
        let mut last = None;
        for i in 0..=many as usize {
            let part = i as f64 / many;
            let now = seen(part);
            if i > 0 && now.is_some() != last.is_some() {
                // its end lies between these two
                let (mut on, mut off) = (part, part - 1.0 / many);
                if last.is_some() {
                    std::mem::swap(&mut on, &mut off);
                }
                let mut end = now.or(last);
                for _ in 0..5 {
                    let middle = 0.5 * (on + off);
                    match seen(middle) {
                        Some(p) => (on, end) = (middle, Some(p)),
                        None => off = middle,
                    }
                }
                piece.extend(end);
            }
            piece.extend(now);
            if now.is_none() && !piece.is_empty() {
                all.push(std::mem::take(&mut piece));
            }
            last = now;
        }
        if !piece.is_empty() {
            all.push(piece);
        }
        all
    }

    /// Where an edge goes, its ends, its middle, and the center when it is round, all exactly.
    pub fn course(&self, edge: &Reached) -> Course {
        let [a, b] = &edge.sides[..] else {
            return Course::default();
        };
        let two = [a, b];
        let fine = 1e-3 * self.real.long();
        let mut line = self.line(edge, fine);
        let find = self.finder(1e-3 * fine);
        let round = line.len() > 3 && line.first() == line.last();
        if !round {
            // where it ends another side crosses it
            for i in [0, line.len() - 1] {
                let p = line[i];
                let others = find.near(p, 4.0 * find.fine);
                let ends = others.iter().filter(|s| !two.contains(s)).filter_map(|s| {
                    let end = find.meet(&[a, b, s], p, 10.0 * find.fine)?;
                    Some((long(sub(end, p)), end))
                });
                if let Some((_, end)) = ends.min_by(|a, b| a.0.total_cmp(&b.0)) {
                    line[i] = end;
                }
            }
        }
        let (first, last) = (line[0], line[line.len() - 1]);
        if line.len() < 2 {
            return Course::default();
        }
        let whole = sub(last, first);
        let is_straight = !round
            && line.iter().all(|p| {
                let off = cross(sub(*p, first), whole);
                long(off) <= 1e-7 * self.real.long() * long(whole)
            });
        if is_straight {
            return Course {
                line: vec![first, last],
                ends: Some([first, last]),
                middle: Some(scale(add(first, last), 0.5)),
                center: None,
            };
        }
        let center = center_of(&line, 1e-7 * self.real.long());
        let steps: Vec<f64> = line.windows(2).map(|w| long(sub(w[1], w[0]))).collect();
        let mut left = 0.5 * steps.iter().sum::<f64>();
        let half = steps.iter().zip(line.windows(2)).find_map(|(step, w)| {
            left -= step;
            (left <= 0.0).then(|| add(w[1], scale(sub(w[0], w[1]), (-left / step.max(1e-300)).min(1.0))))
        });
        Course {
            middle: half
                .filter(|_| !round)
                .map(|p| find.meet(&two, p, 0.1 * self.real.long()).unwrap_or(p)),
            ends: (!round).then_some([first, last]),
            center,
            line,
        }
    }

    /// Where an edge goes through a plane, exactly. `course` is where the edge goes. None of an edge that lies in it.
    pub fn crossings(&self, edge: &Reached, course: &Course, [at, out]: [P3; 2]) -> Vec<P3> {
        let [a, b] = &edge.sides[..] else { return vec![] };
        let find = self.finder(1e-6 * self.real.long());
        let off = |p: P3| dot(sub(p, at), out);
        // at a mirror an edge ends, and that is known less exactly than this
        let near = 1e-5 * self.real.long();
        let mut all: Vec<P3> = vec![];
        for two in course.line.windows(2) {
            let [from, to] = [off(two[0]), off(two[1])];
            let beside = from.abs().min(to.abs()) > near;
            if from.abs().max(to.abs()) <= near || beside && (from < 0.0) == (to < 0.0) {
                continue;
            }
            let share = (from / (from - to)).clamp(0.0, 1.0);
            let mut p = add(two[0], scale(sub(two[1], two[0]), share));
            for _ in 0..8 {
                let [(v, g), (w, h)] = [a, b].map(|side| find.slope(side, p));
                let Some(by) = meet([(g, v), (h, w), (out, off(p))]) else {
                    break;
                };
                p = sub(p, by);
                if long(by) <= 1e-15 * long(p) {
                    break;
                }
            }
            let is_near = |q: P3| long(sub(p, q)) <= near;
            let between = two.iter().any(|q| long(sub(p, *q)) <= long(sub(two[1], two[0])) + near);
            if between && off(p).abs() <= near && !all.iter().any(|q| is_near(*q)) {
                all.push(p);
            }
        }
        all
    }

    /// The middle of a flat side of a solid, as the solid has it: what is cut out of the side doesn't move it. None when the side
    /// is round, or something was joined on there.
    pub fn middle(&self, face: &Reached) -> Option<P3> {
        let side = face.sides.first().filter(|_| face.handle.kind == HandleKind::Face)?;
        let find = Finder::new(&self.real, 1e-6 * self.real.long());
        let own = self.real.leaf(&side.route).middle(side.side)?;
        // through the faces of a shell and an offset it lies beside the side itself
        let there = find.forth(&side.route, own, None)?;
        let at = find.meet(&[side], there, self.real.long())?;
        (self.real.probe().value(at) > -find.fine).then_some(at)
    }

    /// Of a round wall: the middle of what it goes round, as far as the wall is seen there, and the way that goes, of length 1. None
    /// for anything else.
    pub fn axis(&self, face: &Reached) -> Option<[P3; 2]> {
        let side = face.sides.first().filter(|_| face.handle.kind == HandleKind::Face)?;
        let find = self.finder(1e-6 * self.real.long());
        let ([low, high], line) = self
            .real
            .leaf(&side.route)
            .axis(side.side, self.real.lies_at(&side.route, face.rest))?;
        let there = |p: P3| find.forth(&side.route, p, None);
        let (a, b) = (there(low)?, there(high)?);
        let along = |[a, b]: [P3; 2], s: f64| add(a, scale(sub(b, a), s));
        // a drill sticks out of what it cut, so go by what is left of its wall
        let probe = RefCell::new(self.real.probe());
        let seen = line.and_then(|[low, high]| {
            let line = [there(low)?, there(high)?];
            let whole = sub(line[1], line[0]);
            let start = dot(sub(face.at, line[0]), whole) / dot(whole, whole);
            let on = |s: f64| (0.0..=1.0).contains(&s) && probe.borrow_mut().value(along(line, s)).abs() <= find.fine;
            let end = |way: f64| {
                let (mut far, mut step) = (start, 1.0 / 256.0);
                while step > 1e-9 {
                    if on(far + way * step) {
                        far += way * step
                    } else {
                        step *= 0.5
                    }
                }
                far
            };
            on(start).then(|| 0.5 * (end(-1.0) + end(1.0)))
        });
        Some([along([a, b], seen.unwrap_or(0.5)), unit(sub(b, a))])
    }
}

/// The center of the circle that all of these lie on.
fn center_of(line: &[P3], fine: f64) -> Option<P3> {
    if line.len() < 4 {
        return None;
    }
    let (a, b, c) = (line[0], line[line.len() / 3], line[2 * line.len() / 3]);
    let (u, v) = (sub(b, a), sub(c, a));
    let out = cross(u, v);
    let much = 2.0 * dot(out, out);
    if much <= 1e-24 * dot(u, u) * dot(v, v) {
        return None;
    }
    let to = add(scale(cross(v, out), -dot(u, u)), scale(cross(u, out), dot(v, v)));
    let center = sub(a, scale(to, 1.0 / much));
    let radius = long(sub(a, center));
    let on = |p: &P3| (long(sub(*p, center)) - radius).abs() <= fine.max(1e-6 * radius);
    line.iter().all(on).then_some(center)
}

/// How far a ray goes until it is within so many pixels of the surface. None when that is not before `most`.
fn walk(probe: &mut Probe, eye: &Eye, from: P3, way: P3, close: f64, most: f64) -> Option<f64> {
    let [low, high] = probe.gauge().hold();
    let (mut far, mut end) = (if eye.flat { f64::NEG_INFINITY } else { 0.0 }, most);
    for i in 0..3 {
        let (a, b) = ((low[i] - from[i]) / way[i], (high[i] - from[i]) / way[i]);
        if a.is_nan() || b.is_nan() {
            continue; // along a side of the box
        }
        (far, end) = (far.max(a.min(b)), end.min(a.max(b)));
    }
    // a ray that goes on beside a surface comes nearer and nearer: after so many steps it is there
    for _ in 0..400 {
        if far > end {
            return None;
        }
        let p = add(from, scale(way, far));
        let d = probe.distance(p);
        if d < close * eye.pixel(p) {
            return Some(far);
        }
        far += d;
    }
    Some(far)
}

/// Where one meter along each of the own axes of the solid on a way goes at a place.
fn axes(of: &Gauge, route: &Route, p: P3, step: f64) -> [P3; 3] {
    // without a bend they are the same everywhere, and from far apart they are exact
    let step = if of.bends(route) { step } else { of.long() };
    let rows = slopes(of, route, p, step);
    let all = dot(rows[0], cross(rows[1], rows[2]));
    let found = [(1, 2), (2, 0), (0, 1)].map(|(i, k)| scale(cross(rows[i], rows[k]), 1.0 / all));
    let mut own = found;
    let ways = of.leaf(route).ways();
    (0..3).for_each(|k| own[ways[k]] = found[k]);
    own
}

/// How each number of a place as the solid on a way sees it changes with the place.
fn slopes(of: &Gauge, route: &Route, p: P3, step: f64) -> [P3; 3] {
    let mut rows = [[0.0; 3]; 3];
    for k in 0..3 {
        let (mut a, mut b) = (p, p);
        (a[k], b[k]) = (p[k] - step, p[k] + step);
        let more = sub(of.back(route, b).at, of.back(route, a).at);
        for i in 0..3 {
            rows[i][k] = more[i] / (2.0 * step);
        }
    }
    rows
}

impl<'a> Finder<'a> {
    pub(crate) fn new(of: &'a Gauge, fine: f64) -> Finder<'a> {
        Finder {
            of,
            probe: of.probe(),
            fine: fine.max(1e-9 * of.long()),
            asked: Cell::new(0),
            by_step: false,
            whole: false,
            drawn: of.has_drawn(),
            beyond: false,
        }
    }

    /// Where a side is, at the place that its solid has at `rest`, whatever the shape shows there.
    pub(crate) fn stand(&self, route: &Arc<Route>, side: u32, rest: P3, near: P3) -> Option<Stand> {
        let route = route.clone();
        let side = Side { route, side };
        let there = self.forth(&side.route, self.of.lies_at(&side.route, rest), Some(near))?;
        let at = self.meet(&[&side], there, 1e3)?;
        let (leaf, back) = (self.of.leaf(&side.route), self.of.back(&side.route, at));
        Some(Stand {
            at,
            out: unit(self.slope(&side, at).1),
            axes: axes(self.of, &side.route, at, self.fine),
            flat: leaf.is_flat(side.side) && !self.of.bends(&side.route),
            radius: leaf.radius(side.side).map(|r| r * back.by.abs()),
        })
    }

    /// The middle of a hole beside a place on its wall, and how far that place is off the wall. None for a wall that is no hole's.
    pub(crate) fn middle(&self, route: &Arc<Route>, side: u32, at: P3) -> Option<(f64, P3)> {
        let back = self.of.back(route, at);
        let ([low, high], _) = self.of.leaf(route).axis(side, back.at)?;
        let [low, high] = [self.forth(route, low, Some(at))?, self.forth(route, high, Some(at))?];
        let along = sub(high, low);
        let middle = add(low, scale(along, dot(sub(at, low), along) / dot(along, along)));
        let wall = Side {
            route: route.clone(),
            side,
        };
        let (off, out) = self.slope(&wall, at);
        (dot(out, sub(middle, at)) > 0.0).then_some((off.abs(), middle))
    }

    /// The value of a side as if it had no end.
    fn value(&self, s: &Side, p: P3) -> f64 {
        self.asked.set(self.asked.get() + 1);
        let back = self.of.back(&s.route, p);
        back.by * self.of.leaf(&s.route).side(s.side, back.at) + back.plus
    }

    /// The same, and how it grows.
    fn slope(&self, s: &Side, p: P3) -> (f64, P3) {
        let v = self.value(s, p);
        let h = 0.1 * self.fine;
        let grows = std::array::from_fn(|k| {
            let (mut a, mut b) = (p, p);
            (a[k], b[k]) = (p[k] - h, p[k] + h);
            (self.value(s, b) - self.value(s, a)) / (2.0 * h)
        });
        (v, grows)
    }

    /// The sides that come within `d` of a place.
    fn near(&self, p: P3, d: f64) -> Vec<Side> {
        let mut all = vec![];
        for route in self.of.routes(p, d) {
            let back = self.of.back(&route, p);
            let leaf = self.of.leaf(&route);
            let route = Arc::new(route);
            let sides = leaf.sides(back.at, (d + back.plus.abs()) / back.by.abs());
            all.extend(sides.into_iter().map(|side| Side {
                route: route.clone(),
                side,
            }));
        }
        all
    }

    /// All of them, or where they are too many those to try with each other.
    fn likeliest<'s>(&self, near: &'s [Side], p: P3) -> Vec<&'s Side> {
        if near.len() <= MOST_SIDES {
            return near.iter().collect();
        }
        let mut all: Vec<(&Side, f64, P3)> = vec![];
        for s in near {
            let (v, g) = self.slope(s, p);
            let far = v / long(g).max(1e-300);
            let g = unit(g);
            let same = |(_, w, h): &(&Side, f64, P3)| {
                let facing = dot(g, *h);
                facing.abs() > 1.0 - 1e-9 && (far - w * facing.signum()).abs() <= 0.01 * self.fine
            };
            if self.is_level(s) || !all.iter().any(same) {
                all.push((s, far, g));
            }
        }
        all.sort_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
        all.into_iter().take(MOST_SIDES).map(|(s, ..)| s).collect()
    }

    /// The nearest place where one to three sides are all 0, by going straight at it again and again.
    fn meet(&self, sides: &[&Side], from: P3, most: f64) -> Option<P3> {
        let apart = self.apart(sides, from);
        let others: Vec<&Side>;
        let sides = match &apart {
            Some(all) => {
                others = all.iter().collect();
                &others[..]
            }
            None => sides,
        };
        let mut p = from;
        for _ in 0..30 {
            let all: Vec<(f64, P3)> = sides.iter().map(|s| self.slope(s, p)).collect();
            if all.iter().all(|(v, _)| v.abs() <= 1e-4 * self.fine) {
                return Some(p);
            }
            let by = match &all[..] {
                [(v, g)] => scale(*g, v / dot(*g, *g).max(1e-300)),
                [(v, g), (w, h)] => {
                    let u = cross(*g, *h);
                    if long(u) <= LEVEL * long(*g) * long(*h) {
                        return None;
                    }
                    meet([(*g, *v), (*h, *w), (u, 0.0)])?
                }
                [(v, g), (w, h), (x, i)] => meet([(*g, *v), (*h, *w), (*i, *x)])?,
                _ => return None,
            };
            p = sub(p, by);
            if long(sub(p, from)).partial_cmp(&most) != Some(std::cmp::Ordering::Less) {
                return None;
            }
        }
        None
    }

    /// Whether another face of its cage goes on in the plane of a side.
    fn is_level(&self, s: &Side) -> bool {
        !self.whole && matches!(self.of.leaf(&s.route), Leaf::Cage(cage) if cage.is_level(s.side))
    }

    /// What to ask instead of these sides for where they meet near a place, when some of them are faces of a cage in one plane.
    fn apart(&self, sides: &[&Side], near: P3) -> Option<Vec<Side>> {
        let first = *sides.iter().find(|s| self.is_level(s))?;
        let own: Vec<usize> = (0..sides.len()).filter(|i| sides[*i].route == first.route).collect();
        let (Leaf::Cage(cage), true) = (self.of.leaf(&first.route), own.len() > 1) else {
            return None;
        };
        let flats: Vec<u32> = own.iter().map(|i| sides[*i].side).collect();
        let mut all: Vec<Side> = sides.iter().map(|s| (*s).clone()).collect();
        let others = cage.apart(&flats, self.of.back(&first.route, near).at);
        own.iter().zip(others).for_each(|(i, side)| all[*i].side = side);
        Some(all)
    }

    /// Whether a side is a line around a drawn face.
    fn is_outline(&self, s: &Side) -> bool {
        self.drawn && self.of.leaf(&s.route).is_outline(s.side)
    }

    /// Whether a side is the drawn face that a line goes around. One can be made of several solids, as with the cut ends of a stripe.
    fn is_inside(&self, line: &Side, s: &Side) -> bool {
        let own = |s: &Side| {
            let face = self.of.name(&s.route, s.side);
            (face.by, face.copies)
        };
        s.side == HIGH && self.of.leaf(&s.route).is_drawn() && (s.route == line.route || own(s) == own(line))
    }

    /// Of the sides that show at a place on the line around a drawn face: that face, and the one past the line.
    fn beside_line<'s>(&self, line: &Side, all: &'s [(Side, P3)]) -> Option<[&'s (Side, P3); 2]> {
        let inside = all.iter().find(|(s, _)| self.is_inside(line, s))?;
        let is_past =
            |(s, n): &&(Side, P3)| dot(*n, inside.1) > 1.0 - 1e-9 && !self.is_outline(s) && !self.is_inside(line, s);
        Some([inside, all.iter().find(is_past)?])
    }

    /// Which way the edge of two sides goes at a place.
    fn along(&self, two: [&Side; 2], p: P3) -> P3 {
        let apart = self.apart(&two, p);
        let [a, b] = apart.as_ref().map_or(two, |all| [&all[0], &all[1]]);
        unit(cross(unit(self.slope(a, p).1), unit(self.slope(b, p).1)))
    }

    /// Which of these sides go through a place and have surface there, and which way each faces. Sorted by their names, never by
    /// their place in the list of steps, which can be dragged.
    fn showing(&mut self, p: P3, among: &[Side]) -> Vec<(Side, P3)> {
        let through: Vec<(&Side, P3)> = among
            .iter()
            .filter(|s| self.value(s, p).abs() <= 0.01 * self.fine)
            .map(|s| (s, self.slope(s, p).1))
            .filter(|(_, g)| long(*g) > 0.0)
            .map(|(s, g)| (s, unit(g)))
            .collect();
        let mut all = vec![];
        for (s, n) in &through {
            // the others cut this side into sectors: the middle of each says whether there is surface in it
            let x = unit(cross(
                *n,
                if n[0].abs() < 0.8 {
                    [1.0, 0.0, 0.0]
                } else {
                    [0.0, 1.0, 0.0]
                },
            ));
            let y = cross(*n, x);
            let mut turns: Vec<f64> = vec![];
            for (t, m) in &through {
                let apart = self.apart(&[s, t], p).filter(|_| s != t);
                let m = apart.map_or(*m, |two| unit(self.slope(&two[1], p).1));
                let line = cross(*n, m);
                if long(line) > 0.1 * LEVEL {
                    let turn = dot(line, y).atan2(dot(line, x));
                    turns.extend([turn, turn + std::f64::consts::PI * if turn > 0.0 { -1.0 } else { 1.0 }]);
                }
            }
            turns.sort_by(f64::total_cmp);
            if turns.is_empty() {
                turns.push(0.0);
            }
            let next = turns.iter().skip(1).copied().chain([turns[0] + std::f64::consts::TAU]);
            // sides in one plane leave slits between them, where the middle still lies in both borders
            let sectors = turns.iter().zip(next).filter(|(a, b)| b - **a > 1e-3);
            let fine = self.fine;
            let mut looks = sectors.flat_map(|(a, b)| {
                // farther out in a narrow one, to stay clear of its borders
                let far = fine / (5.0 * (0.5 * (b - a)).sin()).clamp(0.25, 1.0);
                // right in the middle of a mirror neither half says that it is there
                let some = if b - a > 0.1 { &[0.5, 0.25, 0.75][..] } else { &[0.5] };
                some.iter().map(move |on| (a + on * (b - a), far))
            });
            let out = looks.find_map(|(turn, far)| {
                let to = add(scale(x, turn.cos()), scale(y, turn.sin()));
                self.surface(s, *n, add(p, scale(to, far)))
            });
            if let Some(out) = out {
                all.push(((*s).clone(), out));
            }
        }
        // such a line shows where the face in it and the one around it do
        if self.drawn && !self.whole {
            let lines = through.iter().filter(|(s, _)| self.is_outline(s));
            let lines = lines.filter_map(|(s, _)| Some(((*s).clone(), self.beside_line(s, &all)?[1].1)));
            let lines: Vec<_> = lines.collect();
            all.extend(lines);
        }
        all.sort_by_cached_key(|(s, _)| (self.by_step.then_some(s.route.leaf), self.of.name(&s.route, s.side)));
        all
    }

    /// Whether a side is surface right here, and then which way it faces.
    fn surface(&mut self, s: &Side, n: P3, near: P3) -> Option<P3> {
        let mut p = near;
        for _ in 0..3 {
            p = sub(p, scale(n, self.value(s, p)));
        }
        let back = self.of.back(&s.route, p);
        // shorter than a thin wedge is thick here
        let step = 0.02 * self.fine;
        let own = back.by * self.of.leaf(&s.route).value(back.at) + back.plus;
        self.asked.set(self.asked.get() + 10); // the whole shape is asked as well
        // and nothing else in front of it, however close
        if !back.here || own.abs() > step || self.probe.value(p).abs() > 0.05 * step {
            return None;
        }
        if self.is_level(s)
            && let Leaf::Cage(cage) = self.of.leaf(&s.route)
            && cage.off(s.side, back.at) * back.by.abs() > step
        {
            return None; // that is the face beside it
        }
        if self.drawn && !self.whole {
            // what was drawn there is a face of its own
            let who = self.probe.owner(p).1.leaf;
            if who != s.route.leaf && (self.of.solid(who).is_drawn() || self.of.leaf(&s.route).is_drawn()) {
                return None;
            }
        }
        let [a, b] = [step, -step].map(|by| self.probe.value(add(p, scale(n, by))));
        match (a > 0.0, b > 0.0) {
            (true, false) => Some(n),
            (false, true) => Some(scale(n, -1.0)),
            _ => None,
        }
    }

    /// The point at a place, if three sides that show there make one.
    fn point(&mut self, p: P3, near: &[Side]) -> Option<Reached> {
        let all = self.showing(p, near);
        for i in 0..all.len() {
            for k in i + 1..all.len() {
                for l in k + 1..all.len() {
                    // a line belongs to the face in it
                    let three = [i, k, l].map(|i| &all[i].0);
                    let mut lines = three.iter().filter(|s| self.is_outline(s)).peekable();
                    if lines.peek().is_some() && !lines.any(|line| three.iter().any(|s| self.is_inside(line, s))) {
                        continue;
                    }
                    let folds = [(i, k), (k, l), (i, l)]
                        .iter()
                        .any(|(i, k)| self.is_fold(&all[*i].0, &all[*k].0));
                    let mut three = [i, k, l].map(|i| match self.is_outline(&all[i].0) {
                        true => unit(self.slope(&all[i].0, p).1),
                        false => all[i].1,
                    });
                    if let Some(apart) = self.apart(&[i, k, l].map(|i| &all[i].0), p) {
                        three = [0, 1, 2].map(|i| unit(self.slope(&apart[i], p).1));
                    }
                    if !folds && dot(three[0], cross(three[1], three[2])).abs() > 1e-3 {
                        let three = [i, k, l].map(|i| all[i].clone());
                        return Some(self.reached(HandleKind::Point, p, three.into()));
                    }
                }
            }
        }
        None
    }

    /// The edge of two sides at a place, if both show there. Another two that lie in the same planes may have come first.
    fn edge(&mut self, p: P3, near: &[Side], [a, b]: [&Side; 2]) -> Option<Reached> {
        let all = self.showing(p, near);
        if let (true, Some((line, other))) = (
            self.drawn,
            [(a, b), (b, a)].into_iter().find(|(s, _)| self.is_outline(s)),
        ) {
            let exact = |s: &Side| all.iter().find(|(t, _)| t == s).cloned();
            let line = exact(line)?;
            let [inside, past] = self.beside_line(&line.0, &all)?;
            let flat = dot(unit(self.slope(other, p).1), inside.1).abs() > 1.0 - 1e-9;
            let face = if self.beyond && *other != inside.0 {
                past
            } else {
                inside
            };
            return flat.then(|| self.reached(HandleKind::Edge, p, vec![face.clone(), line]));
        }
        let own = |s: &Side| {
            if self.is_level(s) || self.drawn && self.of.leaf(&s.route).is_drawn() {
                return all.iter().find(|(t, _)| t == s).cloned();
            }
            let n = unit(self.slope(s, p).1);
            let mut level = all.iter().filter(|(_, m)| dot(n, *m).abs() > 1.0 - 1e-9);
            let first = level.next()?;
            // a drawn face only where the one it was drawn on is not
            let is_drawn = |(s, _): &&(Side, P3)| self.of.leaf(&s.route).is_drawn();
            let mut other = || level.find(|one| !is_drawn(one)).unwrap_or(first);
            Some(if self.drawn && is_drawn(&first) { other() } else { first }.clone())
        };
        let two = vec![own(a)?, own(b)?];
        if self.is_fold(&two[0].0, &two[1].0) {
            return None;
        }
        let apart = self.apart(&[&two[0].0, &two[1].0], p);
        let parts = apart.is_some_and(|all| all[1] != two[1].0);
        (parts || long(cross(two[0].1, two[1].1)) > LEVEL).then(|| self.reached(HandleKind::Edge, p, two))
    }

    /// Whether two sides are one and the same face, folded.
    fn is_fold(&self, a: &Side, b: &Side) -> bool {
        a.route == b.route && self.of.leaf(&a.route).is_fold(a.side, b.side)
    }

    fn side(&mut self, p: P3, s: &Side) -> Option<Reached> {
        let n = unit(self.slope(s, p).1);
        let out = self.surface(s, n, p)?;
        Some(self.reached(HandleKind::Face, p, vec![(s.clone(), out)]))
    }

    /// An offset or a shell makes outside edges round, and the round belongs to the face beside it: past the end of the side itself.
    fn round(&mut self, start: P3, s: &Side) -> Option<Reached> {
        let own = |find: &Finder, p: P3| {
            let back = find.of.back(&s.route, p);
            back.by * find.of.leaf(&s.route).value(back.at) + back.plus
        };
        let most = 2.0 * own(self, start).abs() + self.fine;
        let mut p = start;
        for _ in 0..8 {
            p = sub(p, scale(self.probe.normal(p, self.fine), self.probe.value(p)));
        }
        let on = self.probe.value(p).abs() <= self.fine && own(self, p).abs() <= self.fine;
        if !on || long(sub(p, start)) > most || self.probe.face(p)? != self.of.name(&s.route, s.side) {
            return None;
        }
        let out = self.probe.normal(p, self.fine);
        Some(self.reached(HandleKind::Face, p, vec![(s.clone(), out)]))
    }

    /// The place on the line of two sides that is seen nearest to a pixel, or if it doesn't show or is hidden there, one beside it.
    #[allow(clippy::too_many_arguments)]
    fn edge_at(
        &mut self,
        two: [&Side; 2],
        middle: P3,
        wide: f64,
        near: &[Side],
        eye: &Eye,
        at: P2,
        reach: f64,
        seen: &mut dyn FnMut(&mut Probe, P3) -> bool,
    ) -> Option<Reached> {
        let mut p = self.meet(&two, middle, 4.0 * wide)?;
        let along = |find: &Finder, p: P3| find.along(two, p);
        let px = wide / reach;
        for _ in 0..8 {
            let u = along(self, p);
            // how it moves in the view when it goes along
            let (a, b) = (eye.sees(p), eye.sees(add(p, scale(u, px))));
            let go = [b[0] - a[0], b[1] - a[1]];
            let much = go[0] * go[0] + go[1] * go[1];
            if much < 1e-6 {
                break; // seen from its end
            }
            let by = ((at[0] - a[0]) * go[0] + (at[1] - a[1]) * go[1]) / much;
            p = self.meet(&two, add(p, scale(u, by.clamp(-reach, reach) * px)), 4.0 * wide)?;
            if by.abs() < 1e-3 {
                break;
            }
        }
        let far = |p: P3| {
            let [x, y] = eye.sees(p);
            (x - at[0]).hypot(y - at[1])
        };
        if far(p) > reach {
            return None;
        }
        let u = along(self, p);
        for i in 0..9 {
            // here, then on both sides farther and farther
            let by = f64::from((i + 1) / 2) * 0.25 * reach * px * if i % 2 == 0 { 1.0 } else { -1.0 };
            let Some(q) = self.meet(&two, add(p, scale(u, by)), 2.0 * wide) else {
                continue;
            };
            if far(q) <= reach
                && self.probe.value(q).abs() <= self.fine
                && let Some(found) = self.edge(q, near, two)
                && seen(&mut self.probe, q)
            {
                // a hair past its end it would not be found again by its name
                let bit = 3.0 * self.fine;
                let on = |find: &mut Finder, by: f64| {
                    let p = find.meet(&two, add(q, scale(u, by)), wide)?;
                    (find.probe.value(p).abs() <= 0.1 * find.fine).then_some(p)
                };
                for by in [0.0, bit, -bit] {
                    if let Some(p) = on(self, by)
                        && [bit, -bit].iter().all(|more| on(self, by + more).is_some())
                    {
                        return self.edge(p, near, two).or(Some(found));
                    }
                }
                return Some(found);
            }
        }
        None
    }

    fn reached(&self, kind: HandleKind, at: P3, sides: Vec<(Side, P3)>) -> Reached {
        // two sides of an outline that follow each other are its point
        let mut parts: Vec<(Face, usize)> = vec![];
        for (i, (s, _)) in sides.iter().enumerate() {
            let leaf = self.of.leaf(&s.route);
            let point = sides[..i].iter().enumerate().find_map(|(k, (other, _))| {
                let name = (other.route == s.route).then(|| leaf.point_name(other.side, s.side))?;
                Some((k, name?))
            });
            match point {
                Some((k, name)) => {
                    parts.retain(|(_, i)| *i != k);
                    parts.push((self.of.called(&s.route, name), k));
                }
                None => parts.push((self.of.name(&s.route, s.side), i)),
            }
        }
        parts.sort();
        let leaf = |i: usize| sides[parts[i].1].0.route.leaf;
        let on = (0..parts.len()).rev().max_by_key(|i| leaf(*i)).expect("it has sides");
        let route = &sides[parts[on].1].0.route;
        let radius = |s: &Side| self.of.leaf(&s.route).radius(s.side);
        Reached {
            at,
            on,
            rest: self.of.rest(route, self.of.back(route, at).at),
            axes: axes(self.of, route, at, self.fine),
            radius: sides.iter().find_map(|(s, _)| radius(s)),
            flat: sides.iter().all(|(s, _)| is_plane(self.of, s)),
            handle: Handle {
                kind,
                of: parts.into_iter().map(|(face, _)| face).collect(),
            },
            out: sides.iter().map(|(_, n)| *n).collect(),
            sides: sides.into_iter().map(|(s, _)| s).collect(),
        }
    }

    /// Where a place of the solid on a way is in the shape. Step by step, because of bends.
    /// `near` is tried first.
    fn forth(&self, route: &Route, rest: P3, near: Option<P3>) -> Option<P3> {
        let [low, high] = self.of.size();
        let middle = scale(add(low, high), 0.5);
        let corners = (0..8).map(|i| {
            let part = |k: usize| if i >> k & 1 == 0 { 0.2 } else { 0.8 };
            std::array::from_fn(|k| low[k] + part(k) * (high[k] - low[k]))
        });
        near.into_iter().chain([middle]).chain(corners).find_map(|mut p| {
            for _ in 0..40 {
                let back = self.of.back(route, p);
                let off = sub(back.at, rest);
                if long(off) * back.by.abs() <= 1e-3 * self.fine {
                    return Some(p);
                }
                let [x, y, z] = slopes(self.of, route, p, self.fine);
                p = sub(p, meet([(x, off[0]), (y, off[1]), (z, off[2])])?);
            }
            None
        })
    }

    /// Along the edge of two sides from a place on it, until it ends. True when it came round.
    fn follow(&mut self, two: [&Side; 2], from: P3, along: P3, fine: f64) -> (Vec<P3>, bool) {
        let mut all = vec![from];
        let (mut p, mut way) = (from, along);
        let mut step = 0.05 * self.of.long();
        while all.len() < LONGEST {
            let end = self.meet(&two, add(p, scale(way, step)), step);
            let Some(q) = end.filter(|q| dot(sub(*q, p), way) > 0.5 * step) else {
                step *= 0.5;
                if step < self.fine {
                    return (all, false);
                }
                continue;
            };
            let to = sub(q, p);
            let half = add(p, scale(to, 0.5));
            let middle = self.meet(&two, half, step).filter(|m| long(sub(*m, half)) <= fine);
            // a round that an offset made ends an edge, and is no side that is_clear could find
            let there = middle.is_some_and(|m| [m, q].iter().all(|p| self.probe.value(*p).abs() <= self.fine));
            if there && self.is_clear(two, p, q) {
                // round when it passes where it began
                let back = sub(from, p);
                let on = dot(back, to) / dot(to, to);
                if all.len() > 2 && on > 0.0 && on <= 1.0 && long(sub(back, scale(to, on))) <= 2.0 * fine {
                    all.push(from);
                    return (all, true);
                }
                all.push(q);
                (p, way, step) = (q, unit(to), 2.0 * step);
                continue;
            }
            if step > fine {
                step *= 0.5;
                continue;
            }
            if self.shows(two, q) {
                all.push(q);
                (p, way) = (q, unit(to));
                continue;
            }
            // it ends between here and there
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..40 {
                let middle = 0.5 * (low + high);
                match self.meet(&two, add(p, scale(to, middle)), step) {
                    Some(m) if self.shows(two, m) => low = middle,
                    _ => high = middle,
                }
            }
            all.extend(self.meet(&two, add(p, scale(to, low)), step));
            return (all, false);
        }
        (all, false)
    }

    /// The edge between two other sides that lie in the same planes, right past the end of a straight one. `out` is which way its two
    /// faces look.
    fn goes_on(&mut self, out: [P3; 2], end: P3, way: P3) -> Option<Reached> {
        // an end is known to this much
        let p = add(end, scale(way, 50.0 * self.fine));
        let near = self.near(p, 2.0 * self.fine);
        let all = self.showing(p, &near);
        let two = out.map(|out| {
            let same = |(s, o): &&(Side, P3)| dot(*o, out) > 1.0 - 1e-9 && is_plane(self.of, s);
            all.iter().find(same).cloned()
        });
        let [Some(a), Some(b)] = two else { return None };
        Some(self.reached(HandleKind::Edge, p, vec![a, b]))
    }

    fn shows(&mut self, two: [&Side; 2], p: P3) -> bool {
        let near = self.near(p, 2.0 * self.fine);
        let all = self.showing(p, &near);
        two.iter().all(|s| all.iter().any(|(t, _)| t == *s))
    }

    /// Whether no other side crosses the straight way between two places.
    fn is_clear(&self, two: [&Side; 2], p: P3, q: P3) -> bool {
        let far = 0.5 * long(sub(q, p));
        self.near(scale(add(p, q), 0.5), 1.01 * far).iter().all(|s| {
            if two.contains(&s) {
                return true;
            }
            let (a, b) = (self.value(s, p), self.value(s, q));
            let (least, most) = (a.abs().min(b.abs()), a.abs().max(b.abs()));
            // a flat one is crossed once or not at all, or it holds the whole way
            match self.of.leaf(&s.route).is_flat(s.side) {
                true => a * b > 0.0 && least > self.fine || most < 0.01 * self.fine,
                false => a * b > 0.0 && least > far,
            }
        })
    }
}

/// The same shape with every seam and bevel at 0. What has none is shared with the first.
fn sharp(shape: &Arc<Shape>) -> Arc<Shape> {
    let key = |s: &Arc<Shape>| Arc::as_ptr(s);
    let mut done = HashMap::<_, Arc<Shape>>::new();
    let mut stack = vec![(shape, false)];
    while let Some((next, ready)) = stack.pop() {
        if done.contains_key(&key(next)) {
            continue;
        }
        if !ready {
            stack.push((next, true));
            stack.extend(next.from().into_iter().map(|s| (s, false)));
            continue;
        }
        let of = |s: &Arc<Shape>| done[&key(s)].clone();
        let made = without_bevels(next, &of).unwrap_or_else(|| next.clone());
        done.insert(key(next), made);
    }
    done.remove(&key(shape)).expect("it came last")
}

/// None when it is the same.
fn without_bevels(shape: &Arc<Shape>, of: &dyn Fn(&Arc<Shape>) -> Arc<Shape>) -> Option<Arc<Shape>> {
    let same = shape.from().into_iter().all(|s| Arc::ptr_eq(&of(s), s));
    let kind = match &shape.kind {
        ShapeKind::Pulled(p) => ShapeKind::Pulled(without_bends(p)?),
        ShapeKind::Joined { a, b, how, seam } => {
            // bevels of single edges are solids that their node joins on or cuts off
            let is_bevel = |b: &&Arc<Shape>| b.by == shape.by && is_edge(b);
            // these need no edge, or only mark a line
            let stays = matches!(seam.kind, SeamKind::Sharp | SeamKind::Smooth) || seam.kind.marks();
            if same && stays && !b.iter().any(|b| is_bevel(&b)) {
                return None;
            }
            let b: Vec<_> = b.iter().filter(|b| !is_bevel(b)).map(of).collect();
            if b.is_empty() {
                return Some(of(a));
            }
            ShapeKind::Joined {
                a: of(a),
                b,
                how: *how,
                seam: if stays { *seam } else { Seam::SHARP },
            }
        }
        _ => shape.made_of(of)?,
    };
    Some(match shape.partly {
        true => Shape::partly(kind, &shape.by),
        false => Shape::new(kind, &shape.by),
    })
}

fn is_edge(shape: &Arc<Shape>) -> bool {
    let mut left = vec![shape];
    while let Some(next) = left.pop() {
        if matches!(
            next.kind,
            ShapeKind::Edge { .. } | ShapeKind::Rim { .. } | ShapeKind::Bevel(_)
        ) {
            return true;
        }
        left.extend(next.from());
    }
    false
}

fn without_bends(p: &Pulled) -> Option<Pulled> {
    if [p.corner, p.low, p.high].iter().all(|b| b.size <= 0.0) {
        return None;
    }
    let outline = match &p.outline {
        // its round corners were put on outside of it
        Contour::Drawn(points) if p.corner.size > 0.0 => {
            Contour::Drawn(moved(points, -p.corner.size * area(points).signum()))
        }
        other => other.clone(),
    };
    let none = Bend::default();
    Some(Pulled {
        outline,
        // below 0 it is where the sides are, and no bend
        corner: if p.corner.size < 0.0 { p.corner } else { none },
        low: none,
        high: none,
        lean: Lean::default(),
        // these say what the ends are called
        ends: match p.ends {
            Ends::Drawn | Ends::Pushed(_) => p.ends,
            _ => Ends::Edged,
        },
        ..p.clone()
    })
}
