// SPDX-License-Identifier: GPL-3.0-or-later
//! From an edge that a person picked to the solids that bevel it.
//!
//! An edge is where two walls meet. It is followed over its whole length, so that a cut through its middle leaves a bevel on both halves.
//! Each half ends at a third wall, and how the three stand to each other says how the bevels there come together. How large a round may
//! be is asked at places along the edge: a ball that touches both walls must not touch another face across from the edge.

use std::sync::Arc;

use super::{Finder, Handle, Reached, Side, Standing, Twin, meet};
use crate::bevel::{Bevel, BevelEnd, BevelStop, Corner, Wall, triangle};
use crate::gauge::{Face, Gone, Probe, Which};
use crate::shape::{Bend, SeamKind, Shape, ShapeKind};
use crate::vec3::{add, cross, dot, long, scale, sub, unit};

type P3 = [f64; 3];

/// It goes back along the walls no farther than this many sizes, also where they meet in a blade.
const FARTHEST: f64 = 2.0;
/// A face that crosses the edge at a larger angle than this one doesn't hold a bevel back: the sine of 45 degrees.
const ACROSS: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// Places along one edge at most.
const PLACES: usize = 1024;
const STOPS: usize = 64;

/// What is wanted of a bevel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bevels {
    /// The radius of a round one. Of a flat one, how far it goes back on the first wall.
    pub size: f64,
    pub flat: bool,
    /// How much farther a flat one goes back on the second wall than on the first.
    pub ratio: f64,
    /// It gets smaller where a wall is too thin for it.
    pub held: bool,
}

/// Why an edge has no bevel.
#[derive(Clone, Debug, PartialEq)]
pub enum Unbeveled {
    Gone(Gone),
    /// It lies inside other material, or was cut away.
    Covered,
    Several,
    /// One of its walls is bent, and only flat ones, cylinders and cones can have a bevel.
    Bent,
    /// No corner is left there to be cut off or filled in: its two walls only touch, or go on into each other.
    Smooth,
    /// Another wall is so near that a bevel would be held back to nothing.
    NoRoom,
}

/// What came of the bevels that were wanted.
#[derive(Clone, Debug, Default)]
pub struct Made {
    pub all: Vec<Bevel>,
    pub without: Vec<(usize, Unbeveled)>,
    /// Where a bevel is held back the most: how large it is there. And on how many edges it is.
    pub least: Option<(P3, f64)>,
    pub limited: usize,
}

/// A piece of an edge from one end to the other, with its walls as seen from what is taken off or filled in.
struct Piece {
    edge: usize,
    sides: [Side; 2],
    walls: [Wall; 2],
    outside: bool,
    line: Vec<P3>,
    closed: bool,
    stops: Vec<BevelStop>,
    /// How far it is around the box of the shape.
    far: f64,
}

/// A bevel that ends in a corner: which way its two walls face there, and how far it goes on each.
struct Ending {
    at: P3,
    ways: [P3; 2],
    on: [f64; 2],
}

/// A face that may hold a bevel back.
enum Across {
    Wall(Side, Wall),
    /// Of any form: asked itself.
    Any(Side),
}

fn is_held(size: f64, asked: f64) -> bool {
    size < 0.999 * asked
}

impl Bevel {
    /// The smallest it is anywhere, when that is less than was asked for.
    pub fn held_to(&self) -> Option<f64> {
        let least = self.stops.iter().map(|s| s.size).fold(f64::INFINITY, f64::min);
        is_held(least, self.asked).then_some(least)
    }
}

impl Twin {
    /// The bevels for edges, each given by its name and a place on it as [`Twin::stands`] takes them.
    pub fn bevels(&self, edges: &[(&Handle, usize, P3)], want: Bevels) -> Made {
        let mut made = Made::default();
        let mut pieces: Vec<Piece> = vec![];
        let mut find = self.finder(1e-6 * self.real.long());
        for (i, (handle, on, rest)) in edges.iter().enumerate() {
            let found = match self.edges(handle, *on, *rest) {
                Ok(found) => found,
                Err(why) => {
                    made.without.push((i, why));
                    continue;
                }
            };
            for edge in found {
                match find.pieces(i, &edge) {
                    Some(more) => {
                        if more.is_empty() {
                            made.without.push((i, Unbeveled::Smooth));
                        }
                        for piece in more {
                            if !pieces.iter().any(|p| p.is_same(&piece, find.fine)) {
                                pieces.push(piece);
                            }
                        }
                    }
                    None => made.without.push((i, Unbeveled::Bent)),
                }
            }
        }
        if want.size <= 0.0 {
            return made;
        }
        let mut held = vec![false; edges.len()];
        for piece in &mut pieces {
            let asked = want.size;
            find.stops(piece, want);
            let least = piece.stops.iter().min_by(|a, b| a.size.total_cmp(&b.size));
            if let Some(least) = least.filter(|s| is_held(s.size, asked)) {
                held[piece.edge] = true;
                if made.least.is_none_or(|(_, size)| least.size < size) {
                    made.least = Some((least.at, least.size));
                }
            }
        }
        let mut most = vec![None; edges.len()];
        for piece in &pieces {
            let size = piece.stops.iter().map(|s| s.size).fold(0.0, f64::max);
            most[piece.edge] = Some(size.max(most[piece.edge].unwrap_or(0.0)));
        }
        for (i, most) in most.into_iter().enumerate() {
            if most == Some(0.0) {
                held[i] = false;
                made.without.push((i, Unbeveled::NoRoom));
            }
        }
        made.limited = held.into_iter().filter(|h| *h).count();
        let mut endings: Vec<Ending> = vec![];
        for piece in pieces.iter().filter(|p| !p.closed) {
            for stop in [&piece.stops[0], &piece.stops[piece.stops.len() - 1]] {
                endings.push(ending(&piece.walls, stop, want.flat, want.ratio));
            }
        }
        before(&self.real.shape, &mut endings);
        for piece in &pieces {
            if piece.stops.iter().all(|s| s.size <= 0.0) {
                continue;
            }
            let ends = (!piece.closed).then(|| {
                let line = &piece.line;
                let n = line.len();
                let way = |a: P3, b: P3| unit(sub(a, b));
                [
                    self.end(
                        &mut find,
                        piece,
                        line[0],
                        way(line[0], line[1]),
                        &piece.stops[0],
                        want,
                        &endings,
                    ),
                    self.end(
                        &mut find,
                        piece,
                        line[n - 1],
                        way(line[n - 1], line[n - 2]),
                        &piece.stops[piece.stops.len() - 1],
                        want,
                        &endings,
                    ),
                ]
            });
            made.all.push(Bevel {
                outside: piece.outside,
                edge: piece.edge,
                asked: want.size,
                walls: piece.walls,
                flat: want.flat,
                ratio: want.ratio,
                stops: piece.stops.clone(),
                ends,
            });
        }
        made
    }

    /// The edges a name means: one, or where it says every copy, one on each.
    fn edges(&self, handle: &Handle, on: usize, rest: P3) -> Result<Vec<Reached>, Unbeveled> {
        let every = |face: &Face| face.copies.iter().any(|(_, which)| *which == Which::Every);
        if handle.of.iter().any(every) {
            let mut find = self.finder(1e-6 * self.real.long());
            let mut all: Vec<Reached> = vec![];
            for (far, _, found) in self.places(&mut find, handle, on, rest).map_err(Unbeveled::Gone)? {
                // the ways of one copy with those of another meet somewhere else, or nowhere
                if let Some(found) = found.filter(|_| far <= 100.0 * find.fine)
                    && !all.iter().any(|h| long(sub(h.at, found.at)) < 10.0 * find.fine)
                {
                    all.push(found);
                }
            }
            return if all.is_empty() {
                Err(Unbeveled::Covered)
            } else {
                Ok(all)
            };
        }
        match self.stands(handle, on, rest) {
            Standing::Here(found) => Ok(vec![*found]),
            Standing::Covered(_) => Err(Unbeveled::Covered),
            Standing::Several(_) => Err(Unbeveled::Several),
            Standing::Gone(gone) => Err(Unbeveled::Gone(gone)),
        }
    }

    /// How a piece ends: the wall there, and what the bevels beside it do.
    #[allow(clippy::too_many_arguments)]
    fn end(
        &self,
        find: &mut Finder,
        piece: &Piece,
        at: P3,
        ahead: P3,
        stop: &BevelStop,
        want: Bevels,
        endings: &[Ending],
    ) -> BevelEnd {
        let size = stop.size;
        // squarely, and a hair farther, so that it runs into a bevel that goes on from here
        let square = |more: f64| BevelEnd {
            wall: Wall::plane(add(at, scale(ahead, more)), ahead),
            corner: Corner::All,
            beside: [[0.0; 2]; 2],
            triangle: None,
        };
        let sign = if piece.outside { 1.0 } else { -1.0 };
        let ways = piece.walls.map(|w| w.look(at).1);
        let mut near: Vec<(Side, P3)> = find
            .near(at, 10.0 * find.fine)
            .into_iter()
            .filter(|s| !piece.sides.contains(s) && find.value(s, at).abs() <= 10.0 * find.fine)
            .map(|s| {
                let g = unit(find.slope(&s, at).1);
                (s, g)
            })
            .filter(|(_, g)| dot(*g, ahead).abs() > 1e-3)
            .collect();
        near.sort_by(|a, b| dot(b.1, ahead).abs().total_cmp(&dot(a.1, ahead).abs()));
        // what is solid beside the corner, or for an inside edge what is air
        let fine = 30.0 * find.fine;
        let solid = |probe: &mut Probe, a: f64, b: f64, c: P3, z: f64| {
            let to = meet([(ways[0], a), (ways[1], b), (c, z)])?;
            let p = add(at, scale(to, fine / long(to).max(1e-300)));
            Some(probe.value(p) * sign < 0.0)
        };
        let mut goes_on = false;
        for (side, g) in &near {
            for turn in [1.0, -1.0] {
                let c = scale(*g, turn);
                let looks: Option<Vec<bool>> = (0..8)
                    .map(|i: i32| {
                        let s = |bit: i32| if i >> bit & 1 == 0 { -1.0 } else { 1.0 };
                        solid(&mut find.probe, s(0), s(1), c, s(2))
                    })
                    .collect();
                let Some(looks) = looks else { continue };
                let is = |rule: &dyn Fn(bool, bool, bool) -> bool| {
                    (0..8).all(|i| looks[i] == rule(i & 1 == 0, i & 2 == 0, i & 4 == 0))
                };
                let kind = match () {
                    () if is(&|a, b, c| a && b && c) => Corner::All,
                    () if is(&|a, b, c| a && b || c) => Corner::OrThird,
                    () if is(&|a, b, c| b && (a || c)) => Corner::OnSecond,
                    () if is(&|a, b, c| a && (b || c)) => Corner::OnFirst,
                    () => {
                        goes_on |= is(&|a, b, _| a && b);
                        continue;
                    }
                };
                let Some(wall) = find.wall(side, at, &[]) else { continue };
                // the wall as this piece sees it: `c` faces away from it
                let wall = if dot(wall.look(at).1, c) < 0.0 {
                    wall.flipped()
                } else {
                    wall
                };
                let others = [0, 1].map(|i| {
                    let own = |e: &Ending| {
                        let is = |a: P3, b: P3| dot(a, b).abs() > 1.0 - 1e-6;
                        match e.ways {
                            _ if long(sub(e.at, at)) > 100.0 * find.fine => None,
                            [x, y] if is(x, ways[i]) && is(y, c) => Some(e.on),
                            [x, y] if is(y, ways[i]) && is(x, c) => Some([e.on[1], e.on[0]]),
                            _ => None,
                        }
                    };
                    let own = endings.iter().find_map(own);
                    own.unwrap_or_else(|| self.bend(find, &piece.sides[i], side))
                });
                let own = match want.flat {
                    true => [-size, -size * want.ratio],
                    false => [size; 2],
                };
                let mut end = BevelEnd {
                    wall,
                    corner: kind,
                    beside: others,
                    triangle: None,
                };
                if kind == Corner::All {
                    let [ac, bc] = others.map(|o| o[0]);
                    let ab = own[0];
                    if ab > 0.0 && ac > 0.0 && bc > 0.0 {
                        // of two that are as large, the one with the first name is it
                        let name = |s: &Side| find.of.name(&s.route, s.side);
                        let [a, b, c] = [&piece.sides[0], &piece.sides[1], side].map(name);
                        let most = ab.max(ac).max(bc);
                        let pair = |x: &Face, y: &Face| {
                            if x < y {
                                (x.clone(), y.clone())
                            } else {
                                (y.clone(), x.clone())
                            }
                        };
                        let all = [
                            (ab, pair(&a, &b), Corner::Over),
                            (ac, pair(&a, &c), Corner::OverFirst),
                            (bc, pair(&b, &c), Corner::OverSecond),
                        ];
                        end.corner = if ab.min(ac).min(bc) >= (1.0 - 1e-4) * most {
                            Corner::Ball
                        } else {
                            let large = all.into_iter().filter(|(size, ..)| *size >= (1.0 - 1e-4) * most);
                            large.min_by(|x, y| x.1.cmp(&y.1)).expect("one is the largest").2
                        };
                    }
                    end.triangle = triangle(at, [ways[0], ways[1], c], own, others);
                }
                return end;
            }
        }
        square(if goes_on { 1e-3 * want.size } else { 0.0 })
    }

    /// How far the bevel goes that a solid has of itself between two sides, or that a step has where it meets the others.
    fn bend(&self, find: &Finder, a: &Side, b: &Side) -> [f64; 2] {
        let as_far = |size: f64, flat: bool| [if flat { -size } else { size }; 2];
        let [x, y] = [a, b].map(|s| find.of.name(&s.route, s.side));
        let mut shape = &self.real.shape;
        loop {
            shape = match &shape.kind {
                ShapeKind::Placed(_, of) | ShapeKind::Changed { of, .. } => of,
                ShapeKind::Joined { a, b, seam, .. } => {
                    // which of them has each
                    let of = |face: &Face| b.iter().position(|b| holds(b, &face.by));
                    match (of(&x), of(&y)) {
                        (None, None) => a,
                        (Some(i), Some(k)) if i == k => &b[i],
                        _ => {
                            return match seam.kind {
                                SeamKind::Round => as_far(seam.size, false),
                                SeamKind::Chamfer => as_far(seam.size, true),
                                _ => [0.0; 2],
                            };
                        }
                    }
                }
                ShapeKind::Pulled(p) if a.route == b.route => {
                    // the sides 0 and 1 are the two ends
                    let Bend { size, flat } = match [a.side, b.side] {
                        [0, _] | [_, 0] => p.low,
                        [1, _] | [_, 1] => p.high,
                        _ => p.corner,
                    };
                    return as_far(size, flat);
                }
                _ => return [0.0; 2],
            };
        }
    }
}

/// Whether a node made a solid of it.
fn holds(shape: &Arc<Shape>, by: &str) -> bool {
    let mut left = vec![shape];
    while let Some(next) = left.pop() {
        let from = next.from();
        if from.is_empty() && *next.by == *by {
            return true;
        }
        left.extend(from);
    }
    false
}

/// The ends of the bevels that steps before this one made.
fn before(mut shape: &Arc<Shape>, all: &mut Vec<Ending>) {
    while let ShapeKind::Joined { a, b, .. } = &shape.kind {
        for one in b {
            let ShapeKind::Bevel(bevel) = &one.kind else { continue };
            if bevel.ends.is_some() {
                for stop in [&bevel.stops[0], &bevel.stops[bevel.stops.len() - 1]] {
                    all.push(ending(&bevel.walls, stop, bevel.flat, bevel.ratio));
                }
            }
        }
        shape = a;
    }
}

fn ending(walls: &[Wall; 2], stop: &BevelStop, flat: bool, ratio: f64) -> Ending {
    Ending {
        at: stop.at,
        ways: walls.map(|w| w.look(stop.at).1),
        on: match flat {
            true => [-stop.size, -stop.size * ratio],
            false => [stop.size; 2],
        },
    }
}

impl Piece {
    fn is_same(&self, o: &Piece, fine: f64) -> bool {
        let is = |a: P3, b: P3| long(sub(a, b)) <= 100.0 * fine;
        let [a, b] = [self, o].map(|p| (p.line[0], p.line[p.line.len() - 1], p.line[p.line.len() / 2]));
        let ends = is(a.0, b.0) && is(a.1, b.1) || is(a.0, b.1) && is(a.1, b.0);
        // round ones begin anywhere
        let round = self.closed && o.closed && {
            let on = |w: &Wall| w.look(b.0).0.abs() <= 100.0 * fine;
            self.walls.iter().all(on)
        };
        self.closed == o.closed && (round || ends && (self.line.len() == 2 || is(a.2, b.2)))
    }

    /// The place on both walls that is nearest, and which way each faces there.
    fn onto(&self, mut p: P3) -> (P3, [P3; 2]) {
        loop {
            let [(v, g), (w, h)] = self.walls.map(|w| w.look(p));
            if v.abs().max(w.abs()) <= 1e-13 * self.far {
                return (p, [g, h]);
            }
            let Some(by) = meet([(g, v), (h, w), (cross(g, h), 0.0)]) else {
                return (p, [g, h]);
            };
            let next = sub(p, by);
            if long(by) <= 1e-15 * self.far {
                return (p, [g, h]);
            }
            p = next;
        }
    }

    /// The middle of the ball of a size that touches both walls beside a place on the edge.
    fn ball(&self, at: P3, ways: [P3; 2], size: f64) -> P3 {
        let c = dot(ways[0], ways[1]);
        let mut p = sub(at, scale(add(ways[0], ways[1]), size / (1.0 + c)));
        if self.walls.iter().all(Wall::is_flat) {
            return p;
        }
        for _ in 0..4 {
            let [(v, g), (w, h)] = self.walls.map(|w| w.look(p));
            let Some(by) = meet([(g, v + size), (h, w + size), (cross(g, h), 0.0)]) else {
                break;
            };
            p = sub(p, by);
        }
        p
    }
}

impl Finder<'_> {
    /// A side as a flat wall, a cylinder or a cone, if it is one. `at` is a place on it, and at the `others` it is checked.
    fn wall(&self, s: &Side, at: P3, others: &[P3]) -> Option<Wall> {
        let (_, g) = self.slope(s, at);
        // what makes values grow slower than distances is no plain wall
        if (long(g) - 1.0).abs() > 1e-5 {
            return None;
        }
        let g = unit(g);
        let far = 0.05 * self.of.long();
        let u = unit(cross(
            g,
            if g[0].abs() < 0.8 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            },
        ));
        let v = cross(g, u);
        let beside = [
            add(at, scale(u, far)),
            add(at, scale(v, far)),
            sub(at, scale(add(u, v), 0.7 * far)),
        ];
        let is = |wall: &Wall| {
            let mut all = beside.iter().chain(others);
            all.all(|p| (wall.look(*p).0 - self.value(s, *p)).abs() <= 1e-7 * self.of.long())
        };
        let on = sub(at, scale(g, self.value(s, at)));
        let flat = Wall::plane(on, g);
        if is(&flat) {
            return Some(flat);
        }
        let axis = unit(super::axes(self.of, &s.route, at, self.fine)[2]);
        let foot = self.forth(&s.route, [0.0; 3], None)?;
        let up = dot(sub(on, foot), axis);
        let middle = add(foot, scale(axis, up));
        let out = sub(on, middle);
        let round = dot(g, unit(out));
        let wall = Wall {
            at: middle,
            way: if dot(g, axis) < 0.0 { scale(axis, -1.0) } else { axis },
            radius: long(out),
            round,
        };
        is(&wall).then_some(wall)
    }

    /// The pieces of an edge that show, over its whole length. None when it has no plain walls.
    fn pieces(&mut self, edge: usize, found: &Reached) -> Option<Vec<Piece>> {
        let [a, b] = &found.sides[..] else { return Some(vec![]) };
        let two = [a, b];
        let ways = two.map(|s| unit(self.slope(s, found.at).1));
        let along = unit(cross(ways[0], ways[1]));
        let flat = two.map(|s| self.wall(s, found.at, &[]));
        let straight = flat.iter().all(|w| w.is_some_and(|w| w.is_flat()));
        let lines = match straight {
            true => self.straight(two, found.at, along)?,
            false => self.bent(two, found.at, along),
        };
        let mut all = vec![];
        for (line, closed) in lines {
            if line.len() < 2 || long(sub(line[1], line[0])) <= 10.0 * self.fine && line.len() == 2 {
                continue;
            }
            let middle = line[line.len() / 2 - usize::from(line.len() == 2)];
            let walls = [a, b].map(|s| self.wall(s, middle, &line));
            let [Some(a), Some(b)] = walls else { return None };
            // which way out it is there, and whether it is an outside edge: the material is in both walls or in either
            let inside = {
                let h = 0.5 * (long(sub(line[1], line[0]))).min(30.0 * self.fine);
                let p = scale(add(line[0], line[1]), 0.5);
                let p = self.meet(&two, p, 0.1 * self.of.long()).unwrap_or(p);
                let [g, k] = [a, b].map(|w| w.look(p).1);
                let mut quarter = |x: f64, y: f64| {
                    let to = meet([(g, x), (k, y), (cross(g, k), 0.0)]).unwrap_or([0.0; 3]);
                    self.probe.value(add(p, scale(unit(to), h))) < 0.0
                };
                [
                    quarter(-1.0, -1.0),
                    quarter(1.0, -1.0),
                    quarter(-1.0, 1.0),
                    quarter(1.0, 1.0),
                ]
            };
            // turned so that both face away from the one quarter that is not like the others
            let many = inside.iter().filter(|i| **i).count();
            let outside = many == 1;
            let odd = match many {
                1 => inside.iter().position(|i| *i),
                3 => inside.iter().position(|i| !*i),
                _ => None,
            };
            let Some(odd) = odd else { continue };
            let turn = |w: Wall, yes: bool| if yes { w.flipped() } else { w };
            all.push(Piece {
                edge,
                sides: two.map(Side::clone),
                walls: [turn(a, odd & 1 == 1), turn(b, odd & 2 == 2)],
                outside,
                line,
                closed,
                stops: vec![],
                far: self.of.long(),
            });
        }
        Some(all)
    }

    /// Of the line two flat sides make: every other side crosses it at places that are worked out.
    #[allow(clippy::type_complexity)]
    fn straight(&mut self, two: [&Side; 2], at: P3, along: P3) -> Option<Vec<(Vec<P3>, bool)>> {
        let [low, high] = self.of.hold();
        let (mut from, mut to) = (f64::NEG_INFINITY, f64::INFINITY);
        for k in 0..3 {
            if along[k].abs() > 1e-12 {
                let [a, b] = [low[k], high[k]].map(|x| (x - at[k]) / along[k]);
                (from, to) = (from.max(a.min(b)), to.min(a.max(b)));
            }
        }
        let far = 1.1 * self.of.long();
        let (from, to) = (from.max(-far) - 10.0 * self.fine, to.min(far) + 10.0 * self.fine);
        let on = |t: f64| add(at, scale(along, t));
        let mut cuts = vec![from, to];
        for s in self.near(on(0.5 * (from + to)), 0.5 * (to - from)) {
            if two.contains(&&s) {
                continue;
            }
            let flat = self.of.leaf(&s.route).is_flat(s.side);
            let (a, b) = (self.value(&s, on(from)), self.value(&s, on(to)));
            let middle = self.value(&s, on(0.5 * (from + to)));
            if flat && (0.5 * (a + b) - middle).abs() <= 1e-3 * self.fine {
                if (a > 0.0) != (b > 0.0) {
                    cuts.push(from + (to - from) * a / (a - b));
                }
                continue;
            }
            // a cylinder, or whatever: looked for in short steps, and then by halves
            const STEPS: usize = 64;
            let t = |i: usize| from + (to - from) * i as f64 / STEPS as f64;
            let v: Vec<f64> = (0..=STEPS).map(|i| self.value(&s, on(t(i)))).collect();
            let half = |find: &Finder, mut a: f64, mut b: f64, sign: f64| {
                for _ in 0..50 {
                    let m = 0.5 * (a + b);
                    if find.value(&s, on(m)) * sign > 0.0 {
                        a = m
                    } else {
                        b = m
                    }
                }
                0.5 * (a + b)
            };
            for i in 0..STEPS {
                if (v[i] > 0.0) != (v[i + 1] > 0.0) {
                    cuts.push(half(self, t(i), t(i + 1), v[i].signum()));
                } else if i > 0 && v[i].abs() <= v[i - 1].abs() && v[i].abs() <= v[i + 1].abs() {
                    // it may touch 0 between two steps
                    let (mut a, mut b, sign) = (t(i - 1), t(i + 1), v[i].signum());
                    for _ in 0..50 {
                        let [x, y] = [a + (b - a) / 3.0, b - (b - a) / 3.0];
                        if self.value(&s, on(x)) * sign < self.value(&s, on(y)) * sign {
                            b = y
                        } else {
                            a = x
                        }
                    }
                    let least = 0.5 * (a + b);
                    if self.value(&s, on(least)) * sign < 0.0 {
                        cuts.push(half(self, t(i - 1), least, sign));
                        cuts.push(half(self, t(i + 1), least, sign));
                    }
                }
            }
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| *a - *b <= 2.0 * self.fine);
        let mut all: Vec<[f64; 2]> = vec![];
        for (i, w) in cuts.windows(2).enumerate() {
            let p = on(0.5 * (w[0] + w[1]));
            if self.probe.value(p).abs() > self.fine || !self.shows(two, p) {
                continue;
            }
            // nothing ends at a side that is not there where it crosses
            match all.last_mut() {
                Some(last) if i > 0 && last[1] == w[0] && self.shows(two, on(w[0])) => last[1] = w[1],
                _ => all.push([w[0], w[1]]),
            }
        }
        Some(all.into_iter().map(|[a, b]| (vec![on(a), on(b)], false)).collect())
    }

    /// Of any other line: followed step by step, also where it doesn't show, until it comes round or is past the shape.
    fn bent(&mut self, two: [&Side; 2], at: P3, along: P3) -> Vec<(Vec<P3>, bool)> {
        let fine = 1e-4 * self.of.long();
        let (ahead, round) = self.follow_on(two, at, along, fine);
        // every place with whether what follows it shows
        let mut all = ahead;
        if !round {
            let (back, _) = self.follow_on(two, at, scale(along, -1.0), fine);
            let mut line: Vec<(P3, bool)> = back.windows(2).map(|w| (w[1].0, w[0].1)).collect();
            line.reverse();
            line.extend(all);
            all = line;
        } else if all.iter().all(|(_, shows)| *shows) {
            all.pop();
            return vec![(all.into_iter().map(|(p, _)| p).collect(), true)];
        } else {
            // begins where it doesn't show
            all.pop();
            let first = all.iter().position(|(_, shows)| !shows).expect("one doesn't");
            all.rotate_left(first);
        }
        // it ends exactly where a third side crosses it
        let end = |find: &Finder, p: P3| {
            let near = find.near(p, 10.0 * find.fine);
            let near = near.iter().filter(|s| !two.contains(s));
            let ends = near.filter_map(|s| find.meet(&[two[0], two[1], s], p, 20.0 * find.fine));
            ends.min_by(|a, b| long(sub(*a, p)).total_cmp(&long(sub(*b, p))))
                .unwrap_or(p)
        };
        let mut pieces: Vec<(Vec<P3>, bool)> = vec![];
        let mut now: Vec<P3> = vec![];
        for (p, shows) in &all {
            if !now.is_empty() || *shows {
                now.push(*p);
            }
            if !shows && !now.is_empty() {
                pieces.push((std::mem::take(&mut now), false));
            }
        }
        if !now.is_empty() {
            now.push(all[0].0); // it comes round to where it began
            pieces.push((now, false));
        }
        for (line, _) in &mut pieces {
            let last = line.len() - 1;
            line[0] = end(self, line[0]);
            line[last] = end(self, line[last]);
        }
        pieces
    }

    /// How large the bevel is along a piece.
    fn stops(&mut self, piece: &mut Piece, want: Bevels) {
        let sign = if piece.outside { 1.0 } else { -1.0 };
        let mut line = piece.line.clone();
        if piece.closed {
            line.push(line[0]);
        }
        let mut lengths = vec![0.0];
        for w in line.windows(2) {
            lengths.push(lengths[lengths.len() - 1] + long(sub(w[1], w[0])));
        }
        let whole = lengths[lengths.len() - 1];
        let straight = line.len() == 2;
        let there = |t: f64| {
            let i = lengths.partition_point(|l| *l <= t).clamp(1, line.len() - 1);
            let part = (t - lengths[i - 1]) / (lengths[i] - lengths[i - 1]).max(1e-300);
            let p = add(line[i - 1], scale(sub(line[i], line[i - 1]), part));
            piece.onto(p)
        };
        // How far a ball of size 1 touches from the edge, and how large the ball is that goes with the size asked for
        let along = |ways: [P3; 2]| {
            let c = dot(ways[0], ways[1]);
            ((1.0 - c) / (1.0 + c).max(1e-9)).sqrt()
        };
        let ball = |along: f64| match want.flat {
            true => want.size * want.ratio.max(1.0) / along,
            false => want.size.min(FARTHEST * want.size / along),
        };
        let full = |along: f64| match want.flat {
            true => want.size,
            false => ball(along),
        };
        // a ball in a hole or a pin is no larger than that
        let tube = piece
            .walls
            .iter()
            .filter(|w| w.round > 0.0)
            .map(|w| 0.98 * w.radius / w.round);
        let tube = tube.fold(f64::INFINITY, f64::min);
        // the parts of it that something may hold back
        let chunk = (8.0 * want.size).max(whole / 16.0);
        let chunks = (whole / chunk).ceil().max(1.0) as usize;
        let mut walls: Vec<(Side, Option<Wall>)> = vec![];
        let mut places: Vec<(f64, f64)> = vec![];
        let mut widest = 1f64;
        for i in 0..chunks {
            let [from, to] = [i, i + 1].map(|i| whole * i as f64 / chunks as f64);
            let (middle, ways) = there(0.5 * (from + to));
            let far = along(ways);
            widest = widest.max(far);
            let r = ball(far);
            let mut across: Vec<Across> = vec![];
            if want.held {
                let reach = 0.5 * (to - from) + r * (1.0 + (1.0 + far * far).sqrt());
                for s in self.near(middle, 1.01 * reach) {
                    if straight && piece.sides.contains(&s) {
                        continue;
                    }
                    let known = walls.iter().position(|(t, _)| *t == s);
                    let known = known.unwrap_or_else(|| {
                        let on = {
                            let (v, g) = self.slope(&s, middle);
                            sub(middle, scale(g, v / dot(g, g).max(1e-300)))
                        };
                        let wall = self.wall(&s, on, &[]);
                        walls.push((s.clone(), if sign < 0.0 { wall.map(Wall::flipped) } else { wall }));
                        walls.len() - 1
                    });
                    match walls[known].1 {
                        Some(wall) => {
                            // along a straight edge the room beside a flat face grows evenly: asked at both ends it is known
                            let room = |t: f64| {
                                let (p, ways) = there(t);
                                room(piece, &|p| wall.look(p), p, ways, r).is_some()
                            };
                            if !(straight && wall.is_flat()) || room(from) || room(to) {
                                across.push(Across::Wall(s, wall));
                            }
                        }
                        None => across.push(Across::Any(s)),
                    }
                }
            }
            let look = |find: &mut Finder, t: f64| {
                let (p, ways) = there(t);
                let far = along(ways);
                let r = ball(far);
                let mut least = r.min(tube);
                for one in &across {
                    let (s, found) = match one {
                        Across::Wall(s, wall) => (s, room(piece, &|p| wall.look(p), p, ways, least)),
                        Across::Any(s) => {
                            let look = |p: P3| {
                                let (v, g) = find.slope(s, p);
                                (sign * v, scale(g, sign))
                            };
                            (s, room(piece, &look, p, ways, least))
                        }
                    };
                    let Some((size, touch, out)) = found else { continue };
                    let back = find.of.back(&s.route, touch);
                    let own = back.by * find.of.leaf(&s.route).value(back.at) + back.plus;
                    let fine = 10.0 * find.fine;
                    if !back.here || own.abs() > fine || find.probe.value(touch).abs() > fine {
                        continue;
                    }
                    // and the ball is on the right side of it
                    let beside = |by: f64| add(touch, scale(out, by * fine));
                    if find.probe.value(beside(-1.0)) * sign < 0.0 && find.probe.value(beside(1.0)) * sign > 0.0 {
                        least = size;
                    }
                }
                full(far) * least / r
            };
            if i == 0 {
                places.push((0.0, look(self, 0.0)));
            }
            let mut wanted: Vec<f64> = lengths.iter().copied().filter(|t| *t > from && *t < to).collect();
            wanted.push(to);
            for next in wanted {
                let (t, size) = places[places.len() - 1];
                let many = match across.is_empty() {
                    true => 1,
                    false => ((next - t) / (0.5 * want.size))
                        .ceil()
                        .clamp(1.0, (PLACES / chunks).max(2) as f64) as usize,
                };
                let mut before = (t, size);
                for k in 1..=many {
                    let t = t + (next - t) * k as f64 / many as f64;
                    let now = (t, look(self, t));
                    if !across.is_empty() {
                        between(before, now, want.size, 0, &mut |t| look(self, t), &mut places);
                    }
                    places.push(now);
                    before = now;
                }
            }
        }
        // it grows no faster than this along the edge, or it would show as a step
        let steep = (0.4 / widest).min(0.25);
        let n = places.len();
        let rounds = if piece.closed { 2 } else { 1 };
        for _ in 0..rounds {
            for (i, k) in (1..n).map(|i| (i, i - 1)).chain((1..n).rev().map(|i| (i - 1, i))) {
                let most = places[k].1 + steep * (places[i].0 - places[k].0).abs();
                places[i].1 = places[i].1.min(most);
            }
            if piece.closed {
                let least = places[0].1.min(places[n - 1].1);
                (places[0].1, places[n - 1].1) = (least, least);
            }
        }
        let all: Vec<BevelStop> = places
            .iter()
            .map(|(t, size)| BevelStop {
                at: match *t {
                    0.0 => line[0],
                    t if t >= whole => line[line.len() - 1],
                    t => there(t).0,
                },
                size: *size,
            })
            .collect();
        let mut exact = 1e-4;
        loop {
            let mut keep = vec![0];
            if piece.closed {
                keep.extend([n / 3, 2 * n / 3]);
            }
            keep.push(n - 1);
            let mut stops = vec![0];
            for w in keep.windows(2) {
                few(&all, &places, w[0], w[1], exact * want.size, &mut stops);
            }
            if stops.len() <= STOPS || exact > 1.0 {
                piece.stops = stops.into_iter().map(|i| all[i]).collect();
                if piece.closed {
                    piece.stops.pop();
                }
                return;
            }
            exact *= 2.0;
        }
    }

    /// As [`Finder::follow`], but on where the edge is covered. Each place comes with whether the edge shows from there on.
    fn follow_on(&mut self, two: [&Side; 2], from: P3, along: P3, fine: f64) -> (Vec<(P3, bool)>, bool) {
        let ([low, high], room) = (self.of.hold(), 0.01 * self.of.long());
        let past = |p: P3, way: P3| {
            (0..3).any(|k| p[k] < low[k] - room && way[k] <= 0.0 || p[k] > high[k] + room && way[k] >= 0.0)
        };
        let mut all = vec![(from, true)];
        let (mut p, mut way, mut shows, mut gone) = (from, along, true, 0.0);
        let mut step = 0.05 * self.of.long();
        let least = 4.0 * self.fine;
        while all.len() < super::LONGEST && gone < 20.0 * self.of.long() {
            let end = self.meet(&two, add(p, scale(way, step)), step);
            let Some(q) = end.filter(|q| dot(sub(*q, p), way) > 0.5 * step) else {
                step *= 0.5;
                if step < self.fine {
                    break;
                }
                continue;
            };
            let to = sub(q, p);
            let half = add(p, scale(to, 0.5));
            let middle = self.meet(&two, half, step).filter(|m| long(sub(*m, half)) <= fine);
            let clear = middle.is_some() && self.is_clear(two, p, q);
            let there =
                !shows || middle.is_some_and(|m| [m, q].iter().all(|p| self.probe.value(*p).abs() <= self.fine));
            if !(clear && there) && step > least {
                step *= 0.5;
                continue;
            }
            let back = sub(from, p);
            let on = dot(back, to) / dot(to, to);
            if all.len() > 2 && on > 0.0 && on <= 1.0 && long(sub(back, scale(to, on))) <= 2.0 * fine {
                all.push((from, true));
                return (all, true);
            }
            if !(clear && there) {
                // something crosses it here. Past that it shows or not
                let next = self.meet(&two, add(q, scale(unit(to), step)), step).unwrap_or(q);
                let now = self.shows(two, next);
                if now != shows {
                    shows = now;
                    all.push((q, shows));
                }
                gone += long(sub(next, p));
                (p, way) = (next, unit(sub(next, p)));
                continue;
            }
            gone += long(to);
            all.push((q, shows));
            (p, way, step) = (q, unit(to), 2.0 * step);
            if !shows && past(p, way) {
                break;
            }
        }
        if let Some(last) = all.last_mut() {
            last.1 = false;
        }
        (all, false)
    }
}

/// How large the ball at a place on the edge can be, no more than `most`, before a face holds it back, and where it touches that
/// and which way that faces.
fn room(piece: &Piece, look: &dyn Fn(P3) -> (f64, P3), at: P3, ways: [P3; 2], most: f64) -> Option<(f64, P3, P3)> {
    let (v, n) = look(at);
    if v > 1e-6 * piece.far {
        return None; // beside something else
    }
    let along = unit(cross(ways[0], ways[1]));
    if v.abs() <= 1e-6 * piece.far && dot(along, n).abs() <= 1e-6 {
        return None; // the edge lies in it
    }
    let into = scale(add(ways[0], ways[1]), -1.0 / (1.0 + dot(ways[0], ways[1])));
    let slope = 1.0 + dot(into, n);
    if slope <= 1e-6 {
        return None;
    }
    let mut r = -v / slope;
    let flat = piece.walls.iter().all(Wall::is_flat);
    let (mut c, mut out) = (at, n);
    for i in 0..8 {
        // far past what is asked for nothing has to be exact
        r = r.clamp(0.0, 8.0 * most);
        c = piece.ball(at, ways, r);
        let (v, n) = look(c);
        out = n;
        let off = v + r;
        if off.abs() <= 1e-9 * piece.far {
            break;
        }
        let slope = 1.0 + dot(into, n);
        if slope <= 1e-6 || i == 7 && flat {
            return None;
        }
        r -= off / slope;
    }
    let much = 1.0 - (dot(along, out).abs() / ACROSS).min(1.0);
    if much <= 0.0 || r >= most * much {
        return None;
    }
    // the last step can end a hair below 0
    let r = r.max(0.0);
    Some((r / much, add(c, scale(out, r)), out))
}

/// Places between two, where the size doesn't change evenly from one to the other.
fn between(
    a: (f64, f64),
    b: (f64, f64),
    size: f64,
    deep: u32,
    look: &mut dyn FnMut(f64) -> f64,
    all: &mut Vec<(f64, f64)>,
) {
    if deep >= 8 || b.0 - a.0 <= 0.02 * size {
        return;
    }
    let t = 0.5 * (a.0 + b.0);
    let middle = (t, look(t));
    if (middle.1 - 0.5 * (a.1 + b.1)).abs() <= 1e-4 * size {
        return;
    }
    between(a, middle, size, deep + 1, look, all);
    all.push(middle);
    between(middle, b, size, deep + 1, look, all);
}

/// Which places are enough, from the one after `a` up to `b`: the others lie between them, and so does their size.
fn few(all: &[BevelStop], places: &[(f64, f64)], a: usize, b: usize, exact: f64, keep: &mut Vec<usize>) {
    let mut worst = (1.0, a);
    for i in a + 1..b {
        let part = (places[i].0 - places[a].0) / (places[b].0 - places[a].0).max(1e-300);
        let size = all[a].size + (all[b].size - all[a].size) * part;
        let on = add(all[a].at, scale(sub(all[b].at, all[a].at), part));
        let off =
            ((all[i].size - size).abs() / exact).max(long(sub(all[i].at, on)) / (0.5 * all[i].size + 50.0 * exact));
        if off > worst.0 {
            worst = (off, i);
        }
    }
    if worst.1 != a {
        few(all, places, a, worst.1, exact, keep);
        few(all, places, worst.1, b, exact, keep);
    } else {
        keep.push(b);
    }
}
