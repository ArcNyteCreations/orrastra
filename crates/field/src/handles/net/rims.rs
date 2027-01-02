// SPDX-License-Identifier: GPL-3.0-or-later
//! What a flat face is bounded by: the lines around it and around each hole in it, for what is made out of the face.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::{Lies, NetPiece, Run, lies};
use crate::gauge::{Face, Gone};
use crate::handles::{Finder, LEVEL, Side, Twin, center_of};
use crate::hang::Stand;
use crate::leaf::HIGH;
use crate::outline;
use crate::shape::{Bend, Spot};
use crate::vec3::{add, cross, dot, long, scale, sub, unit};

type P3 = [f64; 3];
type P2 = [f64; 2];

/// More solids than these are not looked at.
const MOST: usize = 20_000;
/// So many times as far as two ends that are one place a bit of a line can be missing.
const MISSED: f64 = 1000.0;
/// A round line is drawn with so little turn from piece to piece that no edge shows between what stands on them.
const TURN: f64 = 0.9 * LEVEL;
/// One that lies on a circle with so much: who makes something of it knows the circle from a few places.
pub const ARC: f64 = 0.03;

/// A flat face with all that lies flush with it and touches it, as its solids have it without their bevels.
#[derive(Clone, Debug)]
pub struct Rims {
    /// Its plane: X and Y lie in it, Z points out of the shape. It goes along with the solid that made the face.
    pub at: Spot,
    /// First each line around it, and behind that the holes in there.
    pub all: Vec<Rim>,
    /// How far its lines went the last time that they crossed, and how far they didn't. A drag asks the same again and again.
    pub(crate) stops: Arc<Mutex<[f64; 2]>>,
    /// The last ways its lines were moved, and what came of it.
    pub(crate) moves: Arc<Mutex<Vec<Move>>>,
    pub(crate) told: Arc<Mutex<HashMap<[u64; 4], Told>>>,
}

/// What was found out about the lines, or that there is nothing.
type Told = Option<Arc<[f64]>>;

/// How far each side went, and the lines then with the share of the way.
type Move = (Vec<Vec<f64>>, (Arc<Vec<Option<Rim>>>, f64));

/// One closed line, with its inside on the left. Also of a hole: the inside is the hole then.
#[derive(Clone, Debug)]
pub struct Rim {
    pub is_hole: bool,
    pub points: Vec<P2>,
    /// For each point, the side that begins there.
    pub sides: Vec<RimSide>,
    /// It is a circle, with this middle and radius. Its points lie on it.
    pub circle: Option<(P2, f64)>,
    /// All its outside corners are this round. The points are those of the sharp one.
    pub corner: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RimSide {
    /// Lasts: it says which side of which solid is beside the face here, without the ids of nodes.
    pub name: Arc<str>,
    /// The face beside it. A round wall has it for hundreds of points.
    pub beside: Arc<Face>,
    /// How much that one faces the same way: 1 would be flush, 0 is square, below 0 it hangs over.
    pub leans: f64,
    /// It stands up from the face.
    pub rises: bool,
}

/// The axes of what is made out of a face: Z out of it, and X as its solid has it. `axes` are those of the solid, where they point there.
pub fn face_axes(axes: [P3; 3], out: P3) -> Option<[P3; 3]> {
    let (out, ways) = (unit(out), axes.map(unit));
    let least = |most: f64| ways.iter().find(move |a| dot(**a, out).abs() < most);
    let x = least(0.5).or_else(|| least(0.95))?;
    let x = unit(sub(*x, scale(out, dot(*x, out))));
    Some([x, cross(out, x), out])
}

/// A piece of the line, the face on its left.
struct Piece {
    line: Vec<P2>,
    beside: Side,
    side: RimSide,
    own: bool,
    closed: bool,
}

/// A closed line with its places.
type Closed = (Vec<P2>, Vec<Piece>);

/// How a corner is taken off.
type Corner = Option<Bend>;

fn area(line: &[P2]) -> f64 {
    outline::area(&outline::straight_line(line.iter().copied()))
}

impl Twin {
    /// The lines around a flat face. `rest` is a place on it as its solid has it, and of several faces of this name the one that is
    /// nearest to `near` counts, with all that are one plane with it. Faces of the same free shape in its plane are faces of their own,
    /// unless they are in `with`: what is made out of several of them is made as of one. None when it isn't flat, or its line doesn't
    /// close.
    pub fn rims(&self, face: &Face, rest: P3, near: P3, with: &[Face]) -> Result<Option<Rims>, Gone> {
        self.lines_around(face, rest, near, Some(with))
    }

    /// Without `with` no face in its plane is parted from another.
    pub(crate) fn lines_around(
        &self,
        face: &Face,
        rest: P3,
        near: P3,
        with: Option<&[Face]>,
    ) -> Result<Option<Rims>, Gone> {
        let mut find = self.finder(1e-6 * self.real.long());
        find.whole = with.is_none();
        // a copy of a node has another id, and the same lines
        find.by_step = true;
        let (routes, sides) = find.of.find(face)?;
        let mut best: Option<(f64, Stand, _, _)> = None;
        for route in routes.into_iter().map(Arc::new) {
            for side in find.of.leaf(&route).meant(&sides, rest) {
                let Some(stand) = find.stand(&route, side, rest, near) else {
                    continue;
                };
                let far = long(sub(stand.at, near));
                if best.as_ref().is_none_or(|(least, ..)| far < *least) {
                    best = Some((far, stand, route.clone(), side));
                }
            }
        }
        let Some((_, stand, route, side)) = best else {
            return Err(Gone::Apart);
        };
        if !stand.flat {
            return Ok(None);
        }
        let first = Side { route, side };
        let Some(axes) = face_axes(stand.axes, stand.out) else {
            return Ok(None);
        };
        let at = Spot {
            at: stand.at,
            size: 1.0,
            axes,
        };
        let pieces = self.around(&mut find, &first, &at, with.unwrap_or_default());
        Ok(chained(pieces, 1e-5 * self.real.long()).map(|loops| Rims::new(at, self.ordered(&find, loops))))
    }

    /// The lines around faces that were drawn on others, where they show, and which way the surface faces there.
    pub(crate) fn drawn_lines(&self) -> Vec<([P3; 2], P3)> {
        let mut find = self.finder(1e-6 * self.real.long());
        if !find.drawn {
            return vec![];
        }
        let (routes, _) = find.of.all_routes(MOST);
        let routes = routes.into_iter().filter(|route| find.of.leaf(route).is_drawn());
        let drawn: Vec<Lies> = routes.filter_map(|route| lies(&find, route)).collect();
        let mut found = NetPiece::default();
        for (i, one) in drawn.iter().enumerate() {
            let top = Lies {
                sides: vec![HIGH],
                ..one.clone()
            };
            let inside = Side {
                route: one.route.clone(),
                side: HIGH,
            };
            for (k, other) in drawn.iter().enumerate() {
                let walls = other.sides.iter().copied().filter(|side| *side > HIGH);
                let line = Side {
                    route: other.route.clone(),
                    side: HIGH + 1,
                };
                if i == k {
                    // of one solid each side meets those behind it in the list
                    let sides = std::iter::once(HIGH).chain(walls).collect();
                    find.between(&top, &Lies { sides, ..other.clone() }, &mut found);
                } else if find.is_inside(&line, &inside) {
                    let sides = walls.collect();
                    find.between(&top, &Lies { sides, ..other.clone() }, &mut found);
                }
            }
        }
        let pieces = found.edges.iter().flat_map(|run| {
            let pieces = run.line.windows(2);
            pieces.map(|two| {
                let middle = scale(add(two[0], two[1]), 0.5);
                let out = find.slope(&run.faces[0].0, middle).1;
                ([two[0], two[1]], unit(out))
            })
        });
        pieces.collect()
    }

    /// Every piece of an edge that ends this side, or one that goes on in its plane.
    fn around(&self, find: &mut Finder, first: &Side, at: &Spot, with: &[Face]) -> Vec<Piece> {
        let out = at.axes[2];
        let is_drawn = |find: &Finder, s: &Side| find.of.leaf(&s.route).is_drawn();
        find.beyond = !is_drawn(find, first);
        let mut goes_with: Vec<Side> = vec![first.clone()];
        for face in with.iter().filter(|_| find.is_level(first)) {
            let Ok((routes, sides)) = find.of.find(face) else {
                continue;
            };
            for route in routes.into_iter().filter(|route| *route == *first.route) {
                let route = Arc::new(route);
                goes_with.extend(sides.iter().flatten().map(|side| Side {
                    route: route.clone(),
                    side: *side,
                }));
            }
        }
        let (routes, _) = find.of.all_routes(MOST);
        let solids = routes.into_iter().filter_map(|route| lies(find, route));
        // only what comes to the plane
        let solids: Vec<Lies> = solids
            .filter(|s| {
                let middle = scale(add(s.low, s.high), 0.5);
                let half = scale(sub(s.high, s.low), 0.5);
                let reach: f64 = (0..3).map(|k| half[k] * out[k].abs()).sum();
                dot(sub(middle, at.at), out).abs() <= reach + 100.0 * find.fine
            })
            .collect();
        let mut pieces = vec![];
        for solid in solids.iter().filter(|s| s.straight) {
            for side in &solid.sides {
                let flush = Side {
                    route: solid.route.clone(),
                    side: *side,
                };
                if !find.of.leaf(&flush.route).is_flat(*side) {
                    continue;
                }
                let (v, grows) = find.slope(&flush, at.at);
                if v.abs() > find.fine || dot(unit(grows), out).abs() < 1.0 - 1e-9 {
                    continue;
                }
                let own = flush == *first;
                let is_with = goes_with.contains(&flush);
                // another face of the same cage in this plane is a face of its own, and so is one that was drawn
                let is_level = find.is_level(&flush) && flush.route == first.route;
                let is_apart = match find.whole {
                    true => is_drawn(find, &flush),
                    false => !is_with && (is_level || is_drawn(find, &flush) || is_drawn(find, first)),
                };
                if is_apart {
                    continue;
                }
                let alone = Lies {
                    sides: vec![*side],
                    ..solid.clone()
                };
                for other in &solids {
                    let mut found = NetPiece::default();
                    if Arc::ptr_eq(&other.route, &solid.route) {
                        // of one solid each side meets those behind it in the list
                        let rest = other.sides.iter().copied().filter(|s| s != side);
                        let sides = std::iter::once(*side).chain(rest).collect();
                        find.between(&alone, &Lies { sides, ..other.clone() }, &mut found);
                    } else {
                        find.between(&alone, other, &mut found);
                    }
                    let found = found
                        .edges
                        .into_iter()
                        .filter_map(|run| piece(find, run, at, own, &flush));
                    // no line between two that go as one
                    pieces.extend(
                        found.filter(|p| !(is_with && p.side.leans > 1.0 - 1e-9 && goes_with.contains(&p.beside))),
                    );
                }
            }
        }
        pieces
    }

    /// The lines that go round the face that was asked for, with the holes in them, named and with their corners.
    fn ordered(&self, find: &Finder, loops: Vec<Vec<Piece>>) -> Vec<Rim> {
        let line =
            |all: &[Piece]| -> Vec<P2> { all.iter().flat_map(|p| &p.line[..p.line.len() - 1]).copied().collect() };
        let (around, holes): (Vec<_>, Vec<_>) = loops
            .into_iter()
            .map(|all| (line(&all), all))
            .filter(|(line, _)| line.len() > 2)
            .partition(|(line, _)| area(line) > 0.0);
        let is_in = |p: P2, line: &[P2]| {
            let n = line.len();
            let crosses = |i: &usize| {
                let (a, b) = (line[*i], line[(i + 1) % n]);
                (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
            };
            (0..n).filter(crosses).count() % 2 == 1
        };
        // a hole belongs to the smallest line around it
        let mut groups: Vec<_> = around.into_iter().map(|one| (one, vec![])).collect();
        for hole in holes {
            let inside = groups.iter_mut().filter(|((line, _), _)| is_in(hole.0[0], line));
            let least = inside.min_by(|a, b| area(&a.0.0).total_cmp(&area(&b.0.0)));
            if let Some((_, holes)) = least {
                holes.push(hole);
            }
        }
        let own = |all: &[Piece]| all.iter().any(|p| p.own);
        let is_asked = |((line, all), holes): &(Closed, Vec<Closed>)| {
            own(all) || holes.iter().any(|(_, all)| own(all)) || is_in([0.0; 2], line)
        };
        groups.retain(is_asked);
        // the largest first, so a name that counts them stays with it
        groups.sort_by(|a, b| area(&b.0.0).total_cmp(&area(&a.0.0)));
        // solids in the order they were made say which of them a side belongs to
        let every = groups.iter().flat_map(|((_, all), holes)| {
            let holes = holes.iter().flat_map(|(_, all)| all);
            all.iter().chain(holes).map(|p| p.beside.route.clone())
        });
        let mut solids: Vec<_> = every.collect();
        solids.sort_by_cached_key(|r| (r.leaf, find.of.name(r, 0).copies));
        solids.dedup();
        let mut made = vec![];
        for ((_, mut all), mut holes) in groups {
            holes.sort_by(|a, b| area(&a.0).total_cmp(&area(&b.0)));
            let named = |all: &mut Vec<Piece>| {
                for piece in all {
                    let which = solids.iter().position(|r| *r == piece.beside.route).unwrap_or(0);
                    let side = &piece.side.beside.side;
                    // what is made out of a face calls its own ends -z and +z
                    let is_end = matches!(side.as_str(), "-z" | "+z");
                    piece.side.name = if which == 0 && !is_end {
                        side.as_str().into()
                    } else {
                        format!("{side}.{which}").into()
                    };
                }
            };
            named(&mut all);
            made.push(self.rim(find, all, false));
            for (_, mut all) in holes {
                named(&mut all);
                // seen from the hole
                all.reverse();
                all.iter_mut().for_each(|p| p.line.reverse());
                made.push(self.rim(find, all, true));
            }
        }
        made
    }

    fn rim(&self, find: &Finder, all: Vec<Piece>, is_hole: bool) -> Rim {
        if let [
            Piece {
                line,
                closed: true,
                side,
                ..
            },
        ] = &all[..]
            && let Some((center, radius)) = circle(line)
        {
            let points = line[..line.len() - 1].to_vec();
            return Rim {
                is_hole,
                sides: vec![side.clone(); points.len()],
                points,
                circle: Some((center, radius)),
                corner: 0.0,
            };
        }
        let n = all.len();
        let corners: Vec<Corner> = (0..n)
            .map(|i| self.corner(find, &all[(i + n - 1) % n].beside, &all[i].beside))
            .collect();
        let (mut points, mut sides, mut bends) = (vec![], vec![], vec![]);
        for (piece, corner) in all.iter().zip(corners) {
            for (i, p) in piece.line[..piece.line.len() - 1].iter().enumerate() {
                points.push(*p);
                sides.push(piece.side.clone());
                bends.push(corner.filter(|_| i == 0));
            }
        }
        let rim = Rim {
            is_hole,
            points,
            sides,
            circle: None,
            corner: 0.0,
        };
        settled(with_corners(rim, &bends))
    }

    /// What the solid makes of the corner between two of its sides, as it really is.
    fn corner(&self, find: &Finder, a: &Side, b: &Side) -> Corner {
        let is_end = |s: &Side| find.of.leaf(&s.route).side_name(s.side).ends_with('z');
        if a.route != b.route || a.side == b.side || is_end(a) || is_end(b) {
            return None;
        }
        let (routes, _) = self.real.find(&find.of.name(&a.route, a.side)).ok()?;
        let route = routes.first()?;
        let bend = self.real.leaf(route).corner().filter(|b| b.size > 0.0)?;
        let by = self.real.back(route, [0.0; 3]).by.abs();
        Some(Bend {
            size: bend.size * by,
            ..bend
        })
    }
}

/// A run as it lies in the plane, the face on its left.
fn piece(find: &mut Finder, run: Run, at: &Spot, own: bool, face: &Side) -> Option<Piece> {
    let out = at.axes[2];
    let lies = |i: &usize| dot(run.is.out[*i], out) > 1.0 - 1e-9;
    let i = (0..2).find(|i| lies(i) && run.is.sides[*i] == *face);
    let i = i.or_else(|| (0..2).find(lies))?;
    let along = find.along([&run.is.sides[0], &run.is.sides[1]], run.is.at);
    let near = run.line.windows(2).min_by(|a, b| {
        let far = |w: &[P3]| {
            let to = sub(w[1], w[0]);
            let on = (dot(sub(run.is.at, w[0]), to) / dot(to, to).max(1e-300)).clamp(0.0, 1.0);
            long(sub(add(w[0], scale(to, on)), run.is.at))
        };
        far(a).total_cmp(&far(b))
    })?;
    let along = scale(unit(along), dot(along, sub(near[1], near[0])).signum());
    let is_left = find.is_left(run.is.at, &(run.is.sides[i].clone(), run.is.out[i]), along)?;
    let beside = run.is.sides[1 - i].clone();
    let two = [&run.is.sides[0], &run.is.sides[1]];
    let flat = |p: P3| {
        let [x, y, _] = at.inside(p);
        [x, y]
    };
    let mut line: Vec<P2> = match is_straight(&run.line) {
        true => vec![flat(run.line[0]), flat(run.line[run.line.len() - 1])],
        false => {
            let with = |turn: f64| -> Vec<P3> {
                let mut all = vec![run.line[0]];
                for w in run.line.windows(2) {
                    finer(find, two, [w[0], w[1]], turn, 8, &mut all);
                }
                all
            };
            let all = Some(with(ARC)).filter(|all| !run.closed && center_of(all, 0.0).is_some());
            all.unwrap_or_else(|| with(TURN)).into_iter().map(flat).collect()
        }
    };
    if !is_left {
        line.reverse();
    }
    let face = find.of.name(&beside.route, beside.side);
    Some(Piece {
        line,
        side: RimSide {
            name: "".into(),
            beside: Arc::new(face),
            leans: dot(run.is.out[1 - i], out),
            rises: run.inside,
        },
        beside,
        own,
        closed: run.closed,
    })
}

/// Puts more places on a round line, until it turns only so much from one to the next.
fn finer(find: &Finder, two: [&Side; 2], [a, b]: [P3; 2], turn: f64, deep: u32, all: &mut Vec<P3>) {
    let half = scale(add(a, b), 0.5);
    let far = long(sub(b, a));
    let middle = find.meet(&two, half, 0.5 * far).filter(|_| deep > 0);
    match middle {
        // the turn from the first half to the second is four times that
        Some(m) if 4.0 * long(sub(m, half)) > turn * 0.5 * far => {
            finer(find, two, [a, m], turn, deep - 1, all);
            finer(find, two, [m, b], turn, deep - 1, all);
        }
        _ => all.push(b),
    }
}

fn is_straight(line: &[P3]) -> bool {
    let (a, b) = (line[0], line[line.len() - 1]);
    let whole = long(sub(b, a));
    whole > 0.0
        && line
            .iter()
            .all(|p| long(cross(sub(*p, a), sub(b, a))) <= 1e-7 * whole * whole)
}

/// The middle and the radius, when all of it lies on a circle.
fn circle(line: &[P2]) -> Option<(P2, f64)> {
    let up: Vec<P3> = line.iter().map(|p| [p[0], p[1], 0.0]).collect();
    let [x, y, _] = center_of(&up, 0.0)?;
    Some(([x, y], libm::hypot(line[0][0] - x, line[0][1] - y)))
}

/// Puts pieces behind each other until each line is closed. None when one doesn't close.
fn chained(mut left: Vec<Piece>, near: f64) -> Option<Vec<Vec<Piece>>> {
    let far = |a: P2, b: P2| libm::hypot(a[0] - b[0], a[1] - b[1]);
    let ends = |p: &Piece| (p.line[0], p.line[p.line.len() - 1]);
    // where two faces lie in one plane and end in one line, both have it
    let mut single: Vec<Piece> = vec![];
    for piece in left.drain(..) {
        let same = |p: &Piece| {
            let ((a, b), (c, d)) = (ends(p), ends(&piece));
            let half = |p: &Piece| p.line[p.line.len() / 2];
            far(a, c) <= near && far(b, d) <= near && (p.line.len() == 2 || far(half(p), half(&piece)) <= 100.0 * near)
        };
        match single.iter_mut().find(|p| same(p)) {
            Some(known) => known.own |= piece.own,
            None => single.push(piece),
        }
    }
    let (round, mut left): (Vec<_>, Vec<_>) = single.into_iter().partition(|p| p.closed);
    let mut loops: Vec<Vec<Piece>> = round.into_iter().map(|p| vec![p]).collect();
    while let Some(first) = left.pop() {
        let (start, mut end) = ends(&first);
        let mut one = vec![first];
        while far(start, end) > near {
            let line = &one[one.len() - 1].line;
            let back = less(line[line.len() - 2], end);
            // where several begin, the one that stays on this side of the others
            let begins = |i: &usize| far(left[*i].line[0], end);
            let next = (0..left.len()).filter(|i| begins(i) <= near);
            let next = next.min_by(|a, b| {
                let turn = |i: &usize| {
                    let to = less(left[*i].line[1], left[*i].line[0]);
                    let on = libm::atan2(back[0] * to[1] - back[1] * to[0], back[0] * to[0] + back[1] * to[1]);
                    (-on).rem_euclid(std::f64::consts::TAU)
                };
                turn(a).total_cmp(&turn(b))
            });
            // a bit of a round wall that only just comes through a side can be missing, and nearly lies in that side
            let next = next.or_else(|| {
                let least = (0..left.len()).min_by(|a, b| begins(a).total_cmp(&begins(b)));
                least.filter(|i| begins(i) <= MISSED * near && begins(i) < far(start, end))
            });
            let Some(next) = next else {
                if far(start, end) <= MISSED * near {
                    break;
                }
                return None;
            };
            let next = left.swap_remove(next);
            end = ends(&next).1;
            one.push(next);
        }
        loops.push(joined(one));
    }
    Some(loops)
}

/// One after the other without gaps, and two that go on beside the same side as one.
fn joined(all: Vec<Piece>) -> Vec<Piece> {
    let mut made: Vec<Piece> = vec![];
    for piece in all {
        match made.last_mut().filter(|last| goes_on(last, &piece)) {
            Some(last) => {
                last.goes_on(&piece.line);
                last.own |= piece.own;
            }
            None => made.push(piece),
        }
    }
    let n = made.len();
    if (n > 2 || n == 2 && made[0].line.len() > 2) && goes_on(&made[n - 1], &made[0]) {
        let mut last = made.pop().expect("there are two at the least");
        last.goes_on(&made[0].line);
        last.own |= made[0].own;
        made[0] = last;
    }
    if let [one] = &mut made[..] {
        one.closed = true;
    }
    let n = made.len();
    for i in 0..n {
        let [end, start] = [made[(i + n - 1) % n].line.last(), made[i].line.first()].map(|p| *p.expect("it has two"));
        // straight ones meet where their lines do
        let (a, b) = (&made[(i + n - 1) % n].line, &made[i].line);
        let meets = (a.len() == 2 && b.len() == 2)
            .then(|| crossing([a[0], a[1]], [b[0], b[1]]))
            .flatten();
        let at = meets.unwrap_or([0, 1].map(|k| 0.5 * (end[k] + start[k])));
        *made[(i + n - 1) % n].line.last_mut().expect("it has two") = at;
        made[i].line[0] = at;
    }
    made
}

impl Piece {
    fn goes_on(&mut self, line: &[P2]) {
        match line.len() {
            2 => self.line[1] = line[1],
            _ => self.line.extend(&line[1..]),
        }
    }
}

/// Both are straight and no corner is between them, or both are round.
fn goes_on(a: &Piece, b: &Piece) -> bool {
    if a.beside != b.beside || (a.line.len() > 2) != (b.line.len() > 2) {
        return false;
    }
    let [p, q, r] = [a.line[a.line.len() - 2], a.line[a.line.len() - 1], b.line[1]];
    let most = if a.line.len() > 2 { 2.0 * ARC } else { 1e-7 };
    let (to, on) = (less(q, p), less(r, q));
    let (turn, same) = (to[0] * on[1] - to[1] * on[0], to[0] * on[0] + to[1] * on[1]);
    same > 0.0 && turn.abs() <= most * libm::hypot(to[0], to[1]) * libm::hypot(on[0], on[1])
}

fn less(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

/// Where two lines meet. None when they go nearly the same way.
fn crossing([a, b]: [P2; 2], [c, d]: [P2; 2]) -> Option<P2> {
    let (u, v, w) = (less(b, a), less(d, c), less(c, a));
    let all = u[0] * v[1] - u[1] * v[0];
    if all.abs() <= 1e-3 * libm::hypot(u[0], u[1]) * libm::hypot(v[0], v[1]) {
        return None;
    }
    let on = (w[0] * v[1] - w[1] * v[0]) / all;
    Some([a[0] + on * u[0], a[1] + on * u[1]])
}

/// Takes the corners off. Where all outside corners are equally round, and no inside one is, that is said and stays exact.
fn with_corners(rim: Rim, bends: &[Corner]) -> Rim {
    // more than between two bits of a round line
    const EDGE: f64 = 1.1 * ARC;
    let n = rim.points.len();
    let ways = |i: usize| {
        let to = |a: usize, b: usize| {
            let by = less(rim.points[b], rim.points[a]);
            let long = libm::hypot(by[0], by[1]);
            (by.map(|x| x / long), long)
        };
        (to((i + n - 1) % n, i), to(i, (i + 1) % n))
    };
    let turn = |i: usize| {
        let ((a, _), (b, _)) = ways(i);
        libm::atan2(a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1])
    };
    let outside: Vec<usize> = (0..n).filter(|i| turn(*i) > EDGE).collect();
    let others = (0..n).any(|i| bends[i].is_some() && turn(i) <= EDGE);
    if let Some(Bend { size, flat: false }) = outside.first().and_then(|i| bends[*i])
        && !others
        && outside
            .iter()
            .all(|i| bends[*i].is_some_and(|b| !b.flat && (b.size - size).abs() < 1e-9 * size))
    {
        return Rim { corner: size, ..rim };
    }
    let (mut points, mut sides) = (vec![], vec![]);
    for i in 0..n {
        let Some(bend) = bends[i].filter(|_| turn(i).abs() > EDGE) else {
            points.push(rim.points[i]);
            sides.push(rim.sides[i].clone());
            continue;
        };
        let (((a, before), (b, after)), by) = (ways(i), turn(i));
        // how far it goes back along both sides
        let back = match bend.flat {
            true => bend.size,
            false => bend.size * libm::tan(0.5 * by.abs()),
        };
        let back = back.min(0.499 * before.min(after));
        let p = rim.points[i];
        let start = [p[0] - back * a[0], p[1] - back * a[1]];
        let taken = RimSide {
            name: format!("{}, corner", rim.sides[i].name).into(),
            ..rim.sides[i].clone()
        };
        if bend.flat {
            points.push(start);
        } else {
            let radius = back / libm::tan(0.5 * by.abs());
            let side = by.signum();
            let middle = [start[0] - side * radius * a[1], start[1] + side * radius * a[0]];
            let many = (by.abs() / TURN).ceil().max(1.0) as usize;
            for k in 0..many {
                let (sin, cos) = libm::sincos(by * k as f64 / many as f64);
                let from = less(start, middle);
                points.push([
                    middle[0] + from[0] * cos - from[1] * sin,
                    middle[1] + from[0] * sin + from[1] * cos,
                ]);
            }
        }
        sides.resize(points.len(), taken);
        points.push([p[0] + back * b[0], p[1] + back * b[1]]);
        sides.push(rim.sides[i].clone());
    }
    Rim { points, sides, ..rim }
}

/// It begins at the same corner each time, and no two sides have the same name: where one goes on in pieces they are counted.
fn settled(mut rim: Rim) -> Rim {
    let n = rim.sides.len();
    let pair = |i: &usize| (rim.sides[(i + n - 1) % n].name.clone(), rim.sides[*i].name.clone());
    let first = (0..n).filter(|i| pair(i).0 != pair(i).1).min_by_key(pair).unwrap_or(0);
    rim.points.rotate_left(first);
    rim.sides.rotate_left(first);
    let mut counts = HashMap::<Arc<str>, usize>::new();
    for side in &mut rim.sides {
        let many = counts.entry(side.name.clone()).or_default();
        if *many > 0 {
            side.name = format!("{}:{many}", side.name).into();
        }
        *many += 1;
    }
    rim
}
