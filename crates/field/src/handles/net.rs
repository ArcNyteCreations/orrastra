// SPDX-License-Identifier: GPL-3.0-or-later
//! All points, edges and faces of a shape at once, and which lie next to each other: what rules like a loop, or everything that
//! is flat with this, go by.
//!
//! Every two sides that can meet are followed all along where they do, as if they had no end. Where a third side crosses, that
//! way is cut in pieces, and a piece is an edge when there is surface on both sides of its middle.

mod rims;

use std::collections::HashMap;
use std::sync::Arc;

use super::{Finder, HandleKind, Reached, Side, Twin, slopes};
use crate::cage::off_line;
use crate::gauge::Route;
use crate::leaf::Leaf;
use crate::outline::{LinePoint, bounds, fitted, with_ways};
use crate::vec3::{add, cross, dot, long, scale, sub, unit};

pub use rims::{Rim, RimSide, Rims, face_axes};

type P3 = [f64; 3];

/// More solids than these are not looked at.
const MOST_SOLIDS: usize = 20_000;
/// An edge is drawn with no more than this turn from one piece to the next: about 9 degrees.
const TURN: f64 = 0.988;
/// So many places are kept on each face, and so many are tried.
const SPOTS: usize = 6;
const TRIES: u32 = 32;

/// The points, edges and faces of a shape. Each goes by its place in its list.
#[derive(Debug, Default)]
pub struct Net {
    pub points: Vec<NetPoint>,
    pub edges: Vec<NetEdge>,
    pub faces: Vec<NetFace>,
    /// Not all of it is here: the shape has too many solids.
    pub partly: bool,
}

#[derive(Debug)]
pub struct NetPoint {
    pub is: Reached,
    pub edges: Vec<u32>,
}

#[derive(Debug)]
pub struct NetEdge {
    /// Its place is in the middle.
    pub is: Reached,
    /// From one end to the other, or once round.
    pub line: Vec<P3>,
    /// The points it ends at. None where it just stops, as at a mirror or where a round begins.
    pub ends: [Option<u32>; 2],
    pub closed: bool,
    pub faces: [u32; 2],
    /// Its faces look at each other, as on the ground of a pocket.
    pub inside: bool,
}

#[derive(Debug)]
pub struct NetFace {
    pub is: Reached,
    pub edges: Vec<u32>,
    /// Others that go on in the same plane without an edge between them.
    pub flush: Vec<u32>,
    pub flat: bool,
    /// In square meters. Only of flat faces and round walls.
    pub area: Option<f64>,
    /// Some places on it, and which way it faces there.
    pub spots: Vec<[P3; 2]>,
    /// A round took all of it away, as on a ball, which is a round cylinder. Its place is on the round then.
    pub covered: bool,
}

impl NetEdge {
    pub fn long(&self) -> f64 {
        self.line.windows(2).map(|w| long(sub(w[1], w[0]))).sum()
    }

    /// How far it is bent there, in degrees: 90 between the sides of a box.
    pub fn angle(&self) -> f64 {
        dot(self.is.out[0], self.is.out[1]).clamp(-1.0, 1.0).acos().to_degrees()
    }

    /// Which way it goes at one of its ends, outward.
    pub fn way(&self, end: usize) -> P3 {
        let n = self.line.len();
        let [a, b] = if end == 0 { [1, 0] } else { [n - 2, n - 1] };
        unit(sub(self.line[b], self.line[a]))
    }

    /// The face on its other side.
    pub fn across(&self, face: u32) -> u32 {
        self.faces[usize::from(self.faces[0] == face)]
    }
}

/// The line around a flat face and those around its holes, on its own plane.
#[derive(Debug)]
pub struct FaceOutline {
    /// Its middle, and a meter to the right, up and out from there.
    pub plane: [P3; 4],
    pub lines: Vec<Vec<LinePoint>>,
}

impl Net {
    /// The outline of a flat face, with those that go on in the same plane. What is round in it is so, no more than `fine` off. `place`
    /// says where a place of the shape is seen. None of a round face, and where an edge just stops, as at a mirror.
    pub fn outline(&self, face: u32, fine: f64, place: impl Fn(P3) -> P3) -> Option<FaceOutline> {
        let first = self.faces.get(face as usize).filter(|f| f.flat)?;
        let mut all = vec![face];
        let mut at = 0;
        while let Some(one) = all.get(at) {
            for next in &self.faces[*one as usize].flush {
                if !all.contains(next) {
                    all.push(*next);
                }
            }
            at += 1;
        }
        let out = unit(*first.is.out.first()?);
        // along that axis of its solid that lies most in it
        let along = first
            .is
            .axes
            .map(unit)
            .into_iter()
            .min_by(|a, b| dot(*a, out).abs().total_cmp(&dot(*b, out).abs()))?;
        let right = unit(sub(along, scale(out, dot(along, out))));
        let from = place(first.is.at);
        let way = |way: P3| sub(place(add(first.is.at, way)), from);
        let (right, high) = (unit(way(right)), way(cross(out, right)));
        let plane = unit(cross(right, high));
        let out = if dot(plane, way(out)) < 0.0 {
            scale(plane, -1.0)
        } else {
            plane
        }; // seen in a mirror
        let up = cross(out, right);
        let flat = |p: &P3| {
            let by = sub(place(*p), from);
            [dot(by, right), dot(by, up)]
        };
        let edges = all
            .iter()
            .flat_map(|f| &self.faces[*f as usize].edges)
            .map(|e| &self.edges[*e as usize]);
        let mut left: Vec<&NetEdge> = edges.filter(|e| !e.faces.iter().all(|f| all.contains(f))).collect();
        let far_out = left.iter().flat_map(|e| &e.line).map(|p| long(sub(place(*p), from)));
        let hair = 1e-5 * far_out.fold(0.0, f64::max);
        let mut lines = vec![];
        while let Some(edge) = left.pop() {
            if edge.closed {
                let mut round: Vec<_> = edge.line.iter().map(flat).collect();
                if edge.line.first() == edge.line.last() {
                    round.pop();
                }
                let mut curve = with_ways(&round, true);
                curve.push(*curve.first()?);
                lines.push(fitted(&curve, fine));
                continue;
            }
            let side = |edge: &NetEdge, turned: bool| {
                let mut line: Vec<_> = edge.line.iter().map(flat).collect();
                if turned {
                    line.reverse();
                }
                fitted(&with_ways(&line, false), fine)
            };
            // by place, as there is no point where a round side goes on smoothly
            let ends = |edge: &NetEdge| [flat(&edge.line[0]), flat(&edge.line[edge.line.len() - 1])];
            let far = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
            let mut line = side(edge, false);
            let [begin, mut end] = ends(edge);
            while far(begin, end) > hair {
                let next = left.iter().position(|e| ends(e).iter().any(|p| far(*p, end) <= hair))?;
                let edge = left.swap_remove(next);
                let turned = far(ends(edge)[0], end) > hair;
                line.extend(side(edge, turned));
                end = ends(edge)[usize::from(!turned)];
            }
            lines.push(line);
        }
        let box_of = lines.iter().map(|line| bounds(line));
        let [low, high] =
            box_of.reduce(|[a, b], [c, d]| [[a[0].min(c[0]), a[1].min(c[1])], [b[0].max(d[0]), b[1].max(d[1])]])?;
        let middle = [0.5 * (low[0] + high[0]), 0.5 * (low[1] + high[1])];
        for p in lines.iter_mut().flatten() {
            (p[0], p[1]) = (p[0] - middle[0], p[1] - middle[1]);
        }
        let at = add(from, add(scale(right, middle[0]), scale(up, middle[1])));
        Some(FaceOutline {
            plane: [at, right, up, out],
            lines,
        })
    }
}

/// Makes a [`Net`] in pieces, so that many threads can work on it.
pub struct NetMaker {
    twin: Arc<Twin>,
    solids: Vec<Lies>,
    partly: bool,
    /// Which solids may touch, themselves among them.
    pairs: Vec<[u32; 2]>,
}

/// A solid on one way through the shape.
#[derive(Clone)]
struct Lies {
    route: Arc<Route>,
    straight: bool,
    sides: Vec<u32>,
    /// The box around it.
    low: P3,
    high: P3,
}

/// What one piece of the work found.
#[derive(Default)]
pub struct NetPiece {
    edges: Vec<Run>,
    /// Points on the surface: the solid, its side, and the first of them ready to be named.
    faces: Vec<(Side, Reached, Vec<[P3; 2]>, bool)>,
    flush: Vec<[Side; 2]>,
}

/// An edge that is not joined to others yet.
struct Run {
    is: Reached,
    /// What lies on its two sides, and which way that faces. Around a drawn face the second is the one it was drawn on.
    faces: [(Side, P3); 2],
    line: Vec<P3>,
    closed: bool,
    ends: [Option<Reached>; 2],
    inside: bool,
    /// For each of its sides whether it lies to the left, seen from outside, and its share of the area there.
    share: [Option<f64>; 2],
}

/// Pairs of solids in one piece of the work, and solids whose faces are looked at in one.
const PAIRS: usize = 16;
const SOLIDS: usize = 8;

impl NetMaker {
    pub fn new(twin: &Arc<Twin>) -> NetMaker {
        let find = twin.finder(1e-6 * twin.real.long());
        let (routes, whole) = find.of.all_routes(MOST_SOLIDS);
        let mut solids: Vec<Lies> = routes.into_iter().filter_map(|r| lies(&find, r)).collect();
        solids.sort_by(|a, b| a.low[0].total_cmp(&b.low[0]));
        let mut pairs = vec![];
        for (i, a) in solids.iter().enumerate() {
            for (k, b) in solids.iter().enumerate().skip(i) {
                if b.low[0] > a.high[0] + find.fine {
                    break;
                }
                if (1..3).all(|n| a.low[n] <= b.high[n] + find.fine && b.low[n] <= a.high[n] + find.fine) {
                    pairs.push([i as u32, k as u32]);
                }
            }
        }
        NetMaker {
            twin: twin.clone(),
            solids,
            partly: !whole,
            pairs,
        }
    }

    /// How many pieces there are.
    pub fn many(&self) -> usize {
        self.pairs.len().div_ceil(PAIRS) + self.solids.len().div_ceil(SOLIDS)
    }

    pub fn piece(&self, i: usize) -> NetPiece {
        let mut find = self.twin.finder(1e-6 * self.twin.real.long());
        let mut piece = NetPiece::default();
        let pairs = self.pairs.len().div_ceil(PAIRS);
        if i < pairs {
            for [a, b] in self.pairs.iter().skip(i * PAIRS).take(PAIRS) {
                find.between(&self.solids[*a as usize], &self.solids[*b as usize], &mut piece);
            }
            return piece;
        }
        let mut real = self.twin.real.probe();
        for solid in self.solids.iter().skip((i - pairs) * SOLIDS).take(SOLIDS) {
            for side in &solid.sides {
                let side = Side {
                    route: solid.route.clone(),
                    side: *side,
                };
                if let Some((first, spots, covered)) = self.twin.spots(&find, &mut real, solid, &side) {
                    piece.faces.push((side, first, spots, covered));
                }
            }
        }
        piece
    }

    pub fn join(&self, pieces: Vec<NetPiece>) -> Net {
        let mut net = Net {
            partly: self.partly,
            ..Net::default()
        };
        let find = self.twin.finder(1e-6 * self.twin.real.long());
        let mut places = Near::new(20.0 * find.fine);
        let mut known: HashMap<(Arc<Route>, u32), u32> = HashMap::new();
        let mut runs = vec![];
        let mut flush = vec![];
        for piece in pieces {
            for (side, is, spots, covered) in piece.faces {
                known.insert((side.route.clone(), side.side), net.faces.len() as u32);
                net.faces.push(NetFace {
                    is,
                    edges: vec![],
                    flush: vec![],
                    flat: find.of.leaf(&side.route).is_flat(side.side) && find.of.is_straight(&side.route),
                    area: None,
                    spots,
                    covered,
                });
            }
            runs.extend(piece.edges);
            flush.extend(piece.flush);
        }
        let mut areas: HashMap<u32, Option<f64>> = HashMap::new();
        for run in runs {
            let at = net.edges.len() as u32;
            let ends = run.ends.map(|end| {
                let end = end?;
                let (i, new) = places.at(end.at, net.points.len() as u32);
                if new {
                    net.points.push(NetPoint { is: end, edges: vec![] });
                }
                net.points[i as usize].edges.push(at);
                Some(i)
            });
            let faces = [0, 1].map(|i| {
                let (side, out) = &run.faces[i];
                let next = net.faces.len() as u32;
                // so narrow that no place was met on it: the edge itself lies on it
                let face = *known.entry((side.route.clone(), side.side)).or_insert(next);
                if face == next {
                    let on = find.reached(HandleKind::Face, run.is.at, vec![(side.clone(), *out)]);
                    net.faces.push(NetFace {
                        is: on,
                        edges: vec![],
                        flush: vec![],
                        flat: find.of.leaf(&side.route).is_flat(side.side) && find.of.is_straight(&side.route),
                        area: None,
                        spots: vec![],
                        covered: false,
                    });
                }
                let all = areas.entry(face).or_insert(Some(0.0));
                *all = all.zip(run.share[i]).map(|(a, b)| a + b);
                net.faces[face as usize].edges.push(at);
                face
            });
            net.edges.push(NetEdge {
                is: run.is,
                line: run.line,
                ends,
                closed: run.closed,
                faces,
                inside: run.inside,
            });
        }
        // on a bend a way can stop a hair before the point that others found
        for i in 0..net.edges.len() {
            let edge = &mut net.edges[i];
            for end in (0..2).filter(|_| !edge.closed) {
                let place = if end == 0 { edge.line.first() } else { edge.line.last() };
                if let (None, Some(p)) = (edge.ends[end], place)
                    && let Some(there) = places.near(*p)
                {
                    edge.ends[end] = Some(there);
                    net.points[there as usize].edges.push(i as u32);
                }
            }
        }
        for two in flush {
            let two = two.map(|s| known.get(&(s.route, s.side)).copied());
            if let [Some(a), Some(b)] = two {
                for (a, b) in [(a, b), (b, a)] {
                    let others = &mut net.faces[a as usize].flush;
                    if !others.contains(&b) {
                        others.push(b);
                    }
                }
            }
        }
        for (face, area) in areas {
            let face = &mut net.faces[face as usize];
            face.edges.dedup();
            // where it goes on in another one its edges don't go all the way round it
            face.area = area.map(f64::abs).filter(|_| face.flush.is_empty());
        }
        net
    }
}

/// Finds what is at the same place.
struct Near {
    size: f64,
    all: HashMap<[i64; 3], Vec<(P3, u32)>>,
}

impl Near {
    fn new(size: f64) -> Near {
        Near {
            size,
            all: HashMap::new(),
        }
    }

    /// What is known there, or this. True when it is new.
    fn at(&mut self, p: P3, new: u32) -> (u32, bool) {
        if let Some(i) = self.near(p) {
            return (i, false);
        }
        self.all.entry(self.cell(p)).or_default().push((p, new));
        (new, true)
    }

    fn cell(&self, p: P3) -> [i64; 3] {
        p.map(|x| (x / self.size).floor() as i64)
    }

    fn near(&self, p: P3) -> Option<u32> {
        let cell = self.cell(p);
        let cells = (0..27).map(|i| [i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1]);
        let there = cells.filter_map(|by| self.all.get(&std::array::from_fn(|k| cell[k] + by[k])));
        there
            .flatten()
            .find(|(q, _)| long(sub(*q, p)) < self.size)
            .map(|(_, i)| *i)
    }
}

/// The box around a solid.
pub(super) fn box_around(find: &Finder, route: &Route) -> Option<[P3; 2]> {
    lies(find, route.clone()).map(|l| [l.low, l.high])
}

/// Where a solid lies. None when it is nowhere.
fn lies(find: &Finder, route: Route) -> Option<Lies> {
    let leaf = find.of.leaf(&route);
    let [low, high] = leaf.bounds()[0];
    let [least, most] = find.of.size();
    let straight = find.of.is_straight(&route);
    let endless = (0..3).any(|k| high[k] - low[k] >= 1e3);
    let (mut a, mut b) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    if !endless {
        // of what is bent also the middles between the corners
        let steps = if straight { 2 } else { 3 };
        for i in 0..steps * steps * steps {
            let on = [i % steps, i / steps % steps, i / steps / steps];
            let own = std::array::from_fn(|k| low[k] + (high[k] - low[k]) * on[k] as f64 / (steps - 1) as f64);
            let Some(p) = find.forth(&route, own, None) else {
                continue;
            };
            for k in 0..3 {
                (a[k], b[k]) = (a[k].min(p[k]), b[k].max(p[k]));
            }
        }
        if !straight {
            let more = 0.15 * long(sub(b, a));
            (a, b) = (a.map(|x| x - more), b.map(|x| x + more));
        }
    }
    if endless || a[0] > b[0] {
        (a, b) = (least, most);
    }
    // what grew by an offset, and a little room
    let back = find.of.back(&route, scale(add(a, b), 0.5));
    let more = back.plus.abs() + 100.0 * find.fine;
    let sides = leaf.sides(back.at, f64::INFINITY);
    let lies = Lies {
        straight,
        sides,
        low: std::array::from_fn(|k| (a[k] - more).max(least[k] - more)),
        high: std::array::from_fn(|k| (b[k] + more).min(most[k] + more)),
        route: Arc::new(route),
    };
    (0..3).all(|k| lies.low[k] <= lies.high[k]).then_some(lies)
}

/// A way along two sides, piece by piece.
struct Curve {
    line: Vec<P3>,
    closed: bool,
}

/// A place on a curve where something may change.
struct Knot {
    /// The piece of the curve it is on, and how far along it.
    on: (usize, f64),
    at: P3,
    crossed: bool,
}

impl Twin {
    /// Some places on a side where the shape has it as its surface, and what a hand gets there. When a round took all of it away there are
    /// none or only one, which is told too, and a hand gets it on the round. None when it isn't there at all.
    fn spots(
        &self,
        find: &Finder,
        real: &mut crate::gauge::Probe,
        solid: &Lies,
        side: &Side,
    ) -> Option<(Reached, Vec<[P3; 2]>, bool)> {
        let leaf = find.of.leaf(&side.route);
        let [low, high] = leaf.bounds()[0];
        let endless = (0..3).any(|k| high[k] - low[k] >= 1e3);
        let mut first = None;
        let mut outside = vec![];
        let mut spots = vec![];
        for i in 0..TRIES {
            // evenly spread, whatever the box: steps by the roots of x^4 = x + 1
            let part =
                [0.819_172_513, 0.671_043_607, 0.549_700_478].map(|step: f64| (0.5 + f64::from(i) * step).fract());
            let box3 = if endless { [solid.low, solid.high] } else { [low, high] };
            let p = std::array::from_fn(|k| box3[0][k] + part[k] * (box3[1][k] - box3[0][k]));
            let start = if endless {
                Some(p)
            } else {
                find.forth(&side.route, p, None)
            };
            let Some(p) = start.and_then(|p| find.meet(&[side], p, 4.0 * find.of.long())) else {
                continue;
            };
            let off = real.value(p);
            if off.abs() > find.fine {
                if off > 0.0 {
                    outside.push(p);
                }
                continue;
            }
            let Some(found) = self.face(real, p, find.fine).filter(|f| f.sides[0] == *side) else {
                continue;
            };
            // on an edge it could be the face beside it
            let clear = real.normal(p, 20.0 * find.fine);
            let own = unit(find.slope(side, p).1);
            if dot(clear, own).abs() < 0.999 || dot(clear, found.out[0]) < 0.999 {
                continue;
            }
            spots.push([found.at, found.out[0]]);
            first.get_or_insert(found);
            if spots.len() == SPOTS {
                break;
            }
        }
        // the top of a ball is a place, but there is nothing flat around it
        let wide = 3.0 * (2.0 * find.fine * find.of.long()).sqrt();
        let is_flat = spots.len() > 1
            || spots.first().is_some_and(|[at, out]: &[P3; 2]| {
                let axis = (0..3)
                    .min_by(|a, b| out[*a].abs().total_cmp(&out[*b].abs()))
                    .unwrap_or(0);
                let mut beside = [0.0; 3];
                beside[axis] = 1.0;
                let u = unit(sub(beside, scale(*out, out[axis])));
                let v = [
                    out[1] * u[2] - out[2] * u[1],
                    out[2] * u[0] - out[0] * u[2],
                    out[0] * u[1] - out[1] * u[0],
                ];
                (0..8).any(|i| {
                    let (sin, cos) = (f64::from(i) * std::f64::consts::FRAC_PI_4).sin_cos();
                    let p = add(*at, scale(add(scale(u, cos), scale(v, sin)), wide));
                    real.value(p).abs() <= find.fine
                })
            });
        let round = (!is_flat).then(|| {
            outside
                .into_iter()
                .find_map(|p| self.on_the_round(real, p, find).filter(|f| f.sides[0] == *side))
        });
        let round = round.flatten();
        let covered = round.is_some();
        Some((first.or(round)?, spots, covered))
    }

    /// What a hand gets on the surface nearest to a place outside.
    fn on_the_round(&self, real: &mut crate::gauge::Probe, p: P3, find: &Finder) -> Option<Reached> {
        let mut p = p;
        for _ in 0..32 {
            let off = real.value(p);
            if off.abs() <= find.fine {
                return self.face(real, p, find.fine);
            }
            p = sub(p, scale(real.normal(p, find.fine), off));
        }
        None
    }
}

impl Finder<'_> {
    /// All edges between the sides of two solids, or of one.
    fn between(&mut self, a: &Lies, b: &Lies, piece: &mut NetPiece) {
        let own = Arc::ptr_eq(&a.route, &b.route);
        let room = 10.0 * self.fine;
        let low = std::array::from_fn(|k| a.low[k].max(b.low[k]) - room);
        let high = std::array::from_fn(|k| a.high[k].min(b.high[k]) + room);
        let (middle, half) = (scale(add(low, high), 0.5), 0.5 * long(sub(high, low)));
        // a side that doesn't come into both boxes meets nothing there
        let comes = |solid: &Lies| -> Vec<Side> {
            let back = self.of.back(&solid.route, middle);
            let far = (half + back.plus.abs()) / back.by.abs() + self.fine;
            let leaf = self.of.leaf(&solid.route);
            if solid.straight && leaf.value(back.at).abs() > far {
                return vec![];
            }
            let sides = solid.sides.iter().copied();
            sides
                .filter(|s| !solid.straight || leaf.side(*s, back.at).abs() <= far)
                .map(|side| Side {
                    route: solid.route.clone(),
                    side,
                })
                .collect()
        };
        let (some, others) = (comes(a), comes(b));
        for (i, s) in some.iter().enumerate() {
            let from = if own { i + 1 } else { 0 };
            for t in others.iter().skip(from) {
                let leaf = self.of.leaf(&s.route);
                if own && !leaf.touch(s.side, t.side) {
                    if leaf.is_fold(s.side, t.side) {
                        piece.flush.push([s.clone(), t.clone()]);
                    }
                    continue;
                }
                let is_flat = |s: &Side| self.of.leaf(&s.route).is_flat(s.side);
                let straight = a.straight && b.straight && is_flat(s) && is_flat(t);
                for curve in self.curves([s, t], low, high, straight) {
                    self.cut_up([s, t], &curve, straight, piece);
                }
            }
        }
    }

    /// Where two sides meet inside a box, as if they had no end.
    fn curves(&self, two: [&Side; 2], low: P3, high: P3, straight: bool) -> Vec<Curve> {
        let size = long(sub(high, low));
        let is_in = |p: P3| (0..3).all(|k| low[k] <= p[k] && p[k] <= high[k]);
        let [a, b] = two;
        if let Leaf::Cage(cage) = self.of.leaf(&a.route)
            && a.route == b.route
            && self.is_level(a)
        {
            let there = |p: P3| self.forth(&a.route, p, None);
            let level: Vec<[P3; 2]> = cage.partings_of(a.side, b.side).collect();
            let level = level.into_iter().filter_map(|[from, to]| match straight {
                true => Some(Curve {
                    line: vec![there(from)?, there(to)?],
                    closed: false,
                }),
                false => {
                    let middle = there(scale(add(from, to), 0.5))?;
                    Some(self.trace(two, self.meet(&two, middle, size)?, &is_in, size))
                }
            });
            let level: Vec<Curve> = level.collect();
            if !level.is_empty() {
                return level;
            }
        }
        if straight {
            let middle = scale(add(low, high), 0.5);
            let Some(p) = self.meet(&two, middle, 4.0 * size) else {
                return vec![];
            };
            let way = unit(cross(self.slope(two[0], p).1, self.slope(two[1], p).1));
            let (mut from, mut to) = (f64::NEG_INFINITY, f64::INFINITY);
            for k in 0..3 {
                let (a, b) = ((low[k] - p[k]) / way[k], (high[k] - p[k]) / way[k]);
                if way[k].abs() < 1e-12 {
                    if p[k] < low[k] || p[k] > high[k] {
                        return vec![];
                    }
                    continue;
                }
                (from, to) = (from.max(a.min(b)), to.min(a.max(b)));
            }
            if to - from <= 4.0 * self.fine {
                return vec![];
            }
            let line = vec![add(p, scale(way, from)), add(p, scale(way, to))];
            return vec![Curve { line, closed: false }];
        }
        let mut all: Vec<Curve> = vec![];
        for i in 0..27 {
            let part = [i % 3, i / 3 % 3, i / 9].map(|x| f64::from(x) * 0.42 + 0.08);
            let start = std::array::from_fn(|k| low[k] + part[k] * (high[k] - low[k]));
            let Some(p) = self.meet(&two, start, 2.0 * size).filter(|p| is_in(*p)) else {
                continue;
            };
            if all.iter().any(|c| self.is_on(two, c, p)) {
                continue;
            }
            all.push(self.trace(two, p, &is_in, size));
        }
        all
    }

    /// Whether a place where both sides meet is on this way already.
    fn is_on(&self, two: [&Side; 2], curve: &Curve, p: P3) -> bool {
        curve.line.windows(2).any(|w| {
            let to = sub(w[1], w[0]);
            let on = (dot(sub(p, w[0]), to) / dot(to, to).max(1e-300)).clamp(0.0, 1.0);
            let q = add(w[0], scale(to, on));
            // no farther than the way bends off the straight line
            long(sub(p, q)) <= 0.1 * long(to) + self.fine
                && self
                    .meet(&two, q, long(to) + self.fine)
                    .is_some_and(|r| long(sub(r, p)) <= 0.5 * long(sub(r, q)) + 20.0 * self.fine)
        })
    }

    /// Follows two sides from a place both ways, until it comes round or leaves the box.
    fn trace(&self, two: [&Side; 2], from: P3, is_in: &dyn Fn(P3) -> bool, size: f64) -> Curve {
        let first = self.along(two, from);
        let half = |sign: f64| {
            let (mut line, mut p, mut way) = (vec![from], from, scale(first, sign));
            let mut step = 0.1 * size;
            while line.len() < super::LONGEST && is_in(p) {
                let next = self.meet(&two, add(p, scale(way, step)), 0.5 * step).and_then(|q| {
                    let to = scale(self.along(two, q), sign);
                    (dot(to, way) > TURN && dot(unit(sub(q, p)), way) > TURN).then_some((q, to))
                });
                let Some((q, to)) = next else {
                    step *= 0.5;
                    if step < 4.0 * self.fine {
                        break; // the sides run into each other
                    }
                    continue;
                };
                let (gone, back) = (sub(q, p), sub(from, p));
                let on = dot(back, gone) / dot(gone, gone);
                if line.len() > 2 && on > 0.0 && on <= 1.0 && long(sub(back, scale(gone, on))) < 0.1 * long(gone) {
                    line.push(from);
                    return (line, true);
                }
                line.push(q);
                (p, way, step) = (q, to, (2.0 * step).min(0.1 * size));
            }
            (line, false)
        };
        let (ahead, closed) = half(1.0);
        if closed {
            return Curve { line: ahead, closed };
        }
        let (mut line, _) = half(-1.0);
        line.reverse();
        line.extend(&ahead[1..]);
        Curve { line, closed: false }
    }

    /// Finds which pieces of a way are edges.
    fn cut_up(&mut self, two: [&Side; 2], curve: &Curve, straight: bool, piece: &mut NetPiece) {
        if curve.line.len() < 2 {
            return;
        }
        let mut knots: Vec<Knot> = vec![];
        for (i, w) in curve.line.windows(2).enumerate() {
            knots.push(Knot {
                on: (i, 0.0),
                at: w[0],
                crossed: false,
            });
            self.crossings(two, [w[0], w[1]], i, &mut knots);
        }
        knots.push(Knot {
            on: (curve.line.len() - 1, 0.0),
            at: *curve.line.last().expect("it has two"),
            crossed: false,
        });
        knots.sort_by(|a, b| a.on.0.cmp(&b.on.0).then(a.on.1.total_cmp(&b.on.1)));
        // several that cross at one place are one
        let mut some: Vec<Knot> = vec![];
        for knot in knots {
            match some.last_mut().filter(|l| long(sub(l.at, knot.at)) <= 4.0 * self.fine) {
                Some(last) if knot.crossed && !last.crossed => *last = knot,
                Some(_) => {}
                None => some.push(knot),
            }
        }
        let knots = some;
        if knots.len() < 2 {
            return;
        }
        let halfway = |find: &Finder, a: P3, b: P3| {
            let p = scale(add(a, b), 0.5);
            if straight {
                Some(p)
            } else {
                find.meet(&two, p, long(sub(b, a)))
            }
        };
        let shows: Vec<bool> = knots
            .windows(2)
            .map(|w| halfway(self, w[0].at, w[1].at).is_some_and(|p| self.is_edge(two, p, &mut piece.flush)))
            .collect();
        let n = shows.len();
        // the ways that show, each from where it begins to where it ends
        let mut starts: Vec<(usize, Option<Reached>)> = vec![];
        let mut runs: Vec<(Option<Reached>, Vec<P3>, Option<Reached>)> = vec![];
        let begins = |i: usize| -> Option<usize> {
            // the piece before, where there is one
            match i {
                0 if curve.closed => Some(n - 1),
                0 => None,
                i => Some(i - 1),
            }
        };
        let mut stops: Vec<Option<Reached>> = vec![None; n + 1];
        for (i, knot) in knots.iter().enumerate().take(n + 1) {
            let beside = (i < n && shows[i]) || begins(i).is_some_and(|i| shows[i]);
            if knot.crossed && beside {
                let near = self.near(knot.at, 10.0 * self.fine);
                stops[i] = self.point(knot.at, &near);
            }
        }
        if curve.closed && stops[0].is_none() {
            stops[0] = stops[n].clone();
        }
        for i in 0..n {
            if shows[i] && (stops[i].is_some() || begins(i).is_none_or(|b| !shows[b])) {
                starts.push((i, stops[i].clone()));
            }
        }
        let mut closed = false;
        if starts.is_empty() && shows.iter().all(|s| *s) {
            (starts, closed) = (vec![(0, None)], curve.closed);
        }
        for (first, start) in starts {
            let mut line = vec![];
            // where it begins without a point something else ends it: a mirror, or a round
            let before = begins(first).filter(|b| !shows[*b]);
            match before.filter(|_| !knots[first].crossed) {
                Some(b) => {
                    line.extend(self.end_between(two, straight, [&knots[b], &knots[b + 1]], &knots[first + 1], piece))
                }
                None => line.push(knots[first].at),
            }
            let mut i = first;
            let end = loop {
                line.push(knots[i + 1].at);
                let next = if i + 1 < n {
                    i + 1
                } else if curve.closed {
                    0
                } else {
                    n
                };
                let stop = if next == n {
                    stops[n].clone()
                } else {
                    stops[next].clone()
                };
                if stop.is_some() || next == n || next == first {
                    break stop;
                }
                if !shows[next] {
                    if !knots[i + 1].crossed {
                        let back = line[line.len() - 2];
                        let back = Knot {
                            on: (0, 0.0),
                            at: back,
                            crossed: false,
                        };
                        let ends = [&knots[next + 1], &knots[next]];
                        if let Some(p) = self.end_between(two, straight, ends, &back, piece) {
                            *line.last_mut().expect("just put there") = p;
                        }
                    }
                    break None;
                }
                i = next;
            };
            line.dedup_by(|a, b| long(sub(*a, *b)) <= self.fine);
            if line.len() > 1 {
                runs.push((start, line, end));
            }
        }
        for (start, line, end) in runs {
            let middle = middle_of(&line, |a, b| halfway(self, a, b));
            let Some(p) = middle else { continue };
            let near = self.near(p, 2.0 * self.fine);
            let Some(is) = self.edge(p, &near, two) else { continue };
            let along = {
                let along = self.along(two, p);
                let to = line
                    .windows(2)
                    .min_by(|a, b| long(sub(a[0], p)).total_cmp(&long(sub(b[0], p))));
                let to = to.map_or(along, |w| sub(w[1], w[0]));
                scale(along, dot(along, to).signum())
            };
            let Some(faces) = self.beside(&is, &near) else { continue };
            let left = [0, 1].map(|i| self.is_left(is.at, &faces[i], along));
            // the first face goes on away from what the other faces, or toward it
            let to = cross(is.out[0], along);
            let inside = left[0].is_some_and(|l| dot(to, is.out[1]) * if l { 1.0 } else { -1.0 } > 0.0);
            let share = [0, 1].map(|i| {
                let left = left[i]?;
                let swept = self.swept(&faces[i].0, faces[i].1, &line)?;
                Some(if left { swept } else { -swept })
            });
            piece.edges.push(Run {
                is,
                faces,
                closed: closed && curve.closed,
                line,
                ends: [start, end],
                inside,
                share,
            });
        }
    }

    /// Where the way from the first place to the second begins to show, or a little after it: `shown` is on the piece that does.
    fn end_between(
        &mut self,
        two: [&Side; 2],
        straight: bool,
        [hidden, edge]: [&Knot; 2],
        shown: &Knot,
        piece: &mut NetPiece,
    ) -> Option<P3> {
        // it changed somewhere between the middles of the two pieces
        let (a, b, c) = (hidden.at, edge.at, shown.at);
        let place = |find: &Finder, t: f64| {
            let p = if t < 0.5 {
                add(a, scale(sub(b, a), 0.5 + t))
            } else {
                add(b, scale(sub(c, b), t - 0.5))
            };
            if straight {
                Some(p)
            } else {
                find.meet(&two, p, long(sub(c, a)))
            }
        };
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..30 {
            let middle = 0.5 * (low + high);
            let p = place(self, middle);
            match p.is_some_and(|p| self.is_edge(two, p, &mut piece.flush)) {
                true => high = middle,
                false => low = middle,
            }
        }
        place(self, high)
    }

    /// Whether these two sides are what an edge at this place is called by. Notes what lies in one plane there.
    fn is_edge(&mut self, two: [&Side; 2], p: P3, flush: &mut Vec<[Side; 2]>) -> bool {
        let near = self.near(p, 2.0 * self.fine);
        // most ways don't show at all
        if near.len() < 2 || self.probe.value(p).abs() > self.fine {
            return false;
        }
        let Some(found) = self.edge(p, &near, two) else {
            return false;
        };
        let is = found.sides.iter().all(|s| two.contains(&s));
        if is && near.len() > 2 {
            let all = self.showing(p, &near);
            for (i, (s, n)) in all.iter().enumerate() {
                for (t, m) in &all[i + 1..] {
                    let is_drawn = |s: &Side| self.drawn && self.of.leaf(&s.route).is_drawn();
                    let apart = s.route == t.route && self.is_level(s) || is_drawn(s) || is_drawn(t);
                    if dot(*n, *m) > 1.0 - 1e-9 && s != t && !apart {
                        flush.push([s.clone(), t.clone()]);
                    }
                }
            }
        }
        is
    }

    /// Where other sides cross a piece of a way.
    fn crossings(&self, two: [&Side; 2], [p, q]: [P3; 2], i: usize, knots: &mut Vec<Knot>) {
        let far = long(sub(q, p));
        let to = scale(sub(q, p), 1.0 / far);
        // half as far again: a bend stretches
        let all = self.near(scale(add(p, q), 0.5), 0.75 * far + 10.0 * self.fine);
        let on = |at: P3| (dot(sub(at, p), to) / far).clamp(0.0, 1.0);
        for s in &all {
            // faces in one plane don't cross it: it is parted at their corners
            if self.is_level(s)
                && let Leaf::Cage(cage) = self.of.leaf(&s.route)
            {
                let corners = cage.corners(s.side).into_iter();
                let there = corners.filter_map(|p| self.forth(&s.route, p, None));
                let lie = there.filter(|at| off_line(*at, [p, q]) <= 2.0 * self.fine);
                knots.extend(lie.map(|at| Knot {
                    on: (i, on(at)),
                    at,
                    crossed: true,
                }));
            }
            if two.contains(&s) {
                continue;
            }
            // a side that goes on smoothly in the next touches it all along, so the place where they meet says it
            let own = two.iter().filter(|t| t.route == s.route);
            let joint = |z: f64| {
                own.clone()
                    .find_map(|t| self.of.leaf(&t.route).joint(t.side, s.side, z))
            };
            let past = |p: P3| {
                let own = self.of.back(&s.route, p).at;
                let [at, way] = joint(own[2]).expect("only asked where there is one");
                [
                    (own[0] - at[0]) * way[0] + (own[1] - at[1]) * way[1],
                    (own[0] - at[0]).hypot(own[1] - at[1]),
                ]
            };
            if joint(0.0).is_some() {
                let place = |t: f64| {
                    let about = add(p, scale(to, t * far));
                    self.meet(&two, about, 0.2 * far + self.fine).unwrap_or(about)
                };
                let (mut low, mut high) = (0.0, 1.0);
                let sign = past(p)[0].signum();
                if past(q)[0].signum() != sign {
                    for _ in 0..50 {
                        let middle = 0.5 * (low + high);
                        match past(place(middle))[0].signum() == sign {
                            true => low = middle,
                            false => high = middle,
                        }
                    }
                    let at = place(high);
                    if past(at)[1] <= 1e-3 * far.max(past(p)[1]) {
                        knots.push(Knot {
                            on: (i, on(at)),
                            at,
                            crossed: true,
                        });
                    }
                }
                continue;
            }
            let along = |t: f64| self.value(s, add(p, scale(to, t * far)));
            let (a, b) = (along(0.0), along(1.0));
            let mut put = |at: P3| {
                knots.push(Knot {
                    on: (i, on(at)),
                    at,
                    crossed: true,
                })
            };
            if a.abs() <= self.fine && b.abs() <= self.fine {
                continue; // it holds the whole way
            }
            if a.abs() <= self.fine {
                put(p);
            }
            if b.abs() <= self.fine {
                put(q);
            }
            let mut between = |mut low: f64, mut high: f64| {
                // the sides may be bent, so first about, then exactly
                let sign = along(low).signum();
                for _ in 0..12 {
                    let middle = 0.5 * (low + high);
                    if along(middle).signum() == sign {
                        low = middle
                    } else {
                        high = middle
                    }
                }
                let about = add(p, scale(to, 0.5 * (low + high) * far));
                if let Some(at) = self.meet(&[two[0], two[1], s], about, 0.2 * far + self.fine) {
                    put(at);
                }
            };
            if a * b < 0.0 {
                between(0.0, 1.0);
            } else if !self.of.leaf(&s.route).is_flat(s.side) || !self.of.is_straight(&s.route) {
                // a round one can come in and go out again
                let sign = (a + b).signum();
                let h = 1e-3;
                let falls = (along(h) - a) * sign < 0.0 && (along(1.0 - h) - b) * sign < 0.0;
                if falls {
                    let (mut low, mut high) = (0.0, 1.0);
                    for _ in 0..40 {
                        let third = (high - low) / 3.0;
                        if along(low + third) * sign < along(high - third) * sign {
                            high -= third;
                        } else {
                            low += third;
                        }
                    }
                    let least = 0.5 * (low + high);
                    if along(least) * sign < 0.0 {
                        between(0.0, least);
                        between(least, 1.0);
                    }
                }
            }
        }
    }

    /// What lies on the two sides of an edge, and which way that faces.
    fn beside(&mut self, edge: &Reached, near: &[Side]) -> Option<[(Side, P3); 2]> {
        let mut faces = [0, 1].map(|i| (edge.sides[i].clone(), edge.out[i]));
        if let Some(i) = (0..2).find(|i| self.is_outline(&faces[*i].0)) {
            let all = self.showing(edge.at, near);
            faces[i] = self.beside_line(&faces[i].0, &all)?[1].clone();
        }
        Some(faces)
    }

    /// Whether a side goes on to the left of the way along an edge, seen from outside.
    fn is_left(&mut self, at: P3, (side, n): &(Side, P3), along: P3) -> Option<bool> {
        let left = cross(*n, along);
        let mut shows = |by: f64| self.surface(side, *n, add(at, scale(left, by * self.fine))).is_some();
        match (shows(2.0), shows(-2.0)) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    }

    /// What a way along the edge of a side adds to the area of that side.
    fn swept(&self, side: &Side, n: P3, line: &[P3]) -> Option<f64> {
        let leaf = self.of.leaf(&side.route);
        if !self.of.is_straight(&side.route) {
            return None;
        }
        if leaf.is_flat(side.side) {
            // from one place for all edges of the side
            let from = scale(n, dot(n, line[0]));
            let all = line.windows(2).map(|w| dot(n, cross(sub(w[0], from), sub(w[1], from))));
            // and what lies between a round edge and its straight pieces
            let ways: Vec<P3> = line.windows(2).map(|w| sub(w[1], w[0])).collect();
            let turn = |a: P3, b: P3| dot(n, cross(unit(a), unit(b))).clamp(-1.0, 1.0).asin();
            let mut turns: Vec<f64> = ways.windows(2).map(|w| turn(w[0], w[1])).collect();
            let closed = long(sub(line[0], line[line.len() - 1])) <= self.fine;
            let (first, last) = match closed {
                true => [turn(ways[ways.len() - 1], ways[0]); 2].into(),
                false => (
                    turns.first().copied().unwrap_or(0.0),
                    turns.last().copied().unwrap_or(0.0),
                ),
            };
            turns.insert(0, first);
            turns.push(last);
            let round = ways.iter().zip(turns.windows(2));
            let round = round.map(|(w, t)| dot(*w, *w) * 0.5 * (t[0] + t[1]) / 12.0);
            return Some(0.5 * all.sum::<f64>() + round.sum::<f64>());
        }
        leaf.radius(side.side)?;
        let [x, y] = leaf.middle_line(side.side);
        let own: Vec<P3> = line
            .iter()
            .map(|p| sub(self.of.back(&side.route, *p).at, [x, y, 0.0]))
            .collect();
        // unrolled: how far round, by how high
        let all = own.windows(2).map(|w| {
            let turn = (w[0][0] * w[1][1] - w[0][1] * w[1][0]).atan2(w[0][0] * w[1][0] + w[0][1] * w[1][1]);
            0.5 * (w[0][2] + w[1][2]) * turn * w[0][0].hypot(w[0][1])
        });
        let by = self.of.back(&side.route, line[0]).by;
        // a mirror or a cut turns what is left and right
        let rows = slopes(self.of, &side.route, line[0], self.fine);
        let turned = dot(rows[0], cross(rows[1], rows[2])).signum();
        Some(all.sum::<f64>() / (by * by) * turned)
    }
}

/// The place in the middle of a line, by its length.
fn middle_of(line: &[P3], halfway: impl Fn(P3, P3) -> Option<P3>) -> Option<P3> {
    let all: f64 = line.windows(2).map(|w| long(sub(w[1], w[0]))).sum();
    let mut gone = 0.0;
    for w in line.windows(2) {
        let far = long(sub(w[1], w[0]));
        if gone + far >= 0.5 * all {
            return halfway(w[0], w[1]);
        }
        gone += far;
    }
    None
}
