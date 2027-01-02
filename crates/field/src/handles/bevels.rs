// SPDX-License-Identifier: GPL-3.0-or-later
//! From an edge that a person picked to the solids that bevel it.
//!
//! An edge is where two walls meet. It is followed over its whole length, so that a cut through its middle leaves a bevel on both halves.
//! Each half ends at a third wall, and how the three stand to each other says how the bevels there come together. How large a round may
//! be is asked at places along the edge: a ball that touches both walls must not touch another face across from the edge, and where it
//! touches them they must still be there.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use super::net::box_around;
use super::{Finder, Handle, LEVEL, Reached, Side, Standing, Twin, meet};
use crate::bevel::{Bevel, BevelEnd, BevelStop, Corner, Wall, on_around, triangle};
use crate::gauge::{Face, Gauge, Gone, Probe, Which};
use crate::shape::{Bend, SeamKind, Shape, ShapeKind};
use crate::vec3::{add, cross, dot, long, scale, sub, unit};

type P3 = [f64; 3];

/// It goes back along the walls no farther than this many sizes, also where they meet in a blade.
const FARTHEST: f64 = 2.0;
/// A face that crosses the edge at a larger angle than this one doesn't hold a bevel back: the sine of 45 degrees.
const ACROSS: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// A bevel grows no faster than this along its edge.
const STEEP: f64 = 0.25;
/// Places along one edge at most.
const PLACES: usize = 1024;
const STOPS: usize = 64;
/// An edge shorter than this many sizes of its bevel has the same size all along.
const SHORT: f64 = 5.0;
/// Where there is no room at an end, this part of the size is left: nobody sees it.
const NOTHING: f64 = 0.02;
/// How often the end of a bevel gets smaller before there is none.
const SHRINKS: usize = 4;
/// Walls farther from an edge than this, in parts of how far its bevel goes, have no say in it.
const WIDE: f64 = 2.0;
/// A wall of a bevel that stands this much in the open, in parts of its size, is not let through.
const MUCH: f64 = 0.08;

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
    /// Where the corner at its end is round already, it goes around that and along the next edge.
    pub follow: bool,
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
    /// Its solid or its step has a bevel there that is as large, so nothing would be left to cut off or fill in.
    Already,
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

/// The edges of a step, found on the shape. What is left depends on the size.
#[derive(Clone, Debug)]
struct Begun {
    many: usize,
    pieces: Vec<Piece>,
    without: Vec<(usize, Unbeveled)>,
}

type Names = Vec<(Handle, usize, P3)>;
/// Who asks second for a size that is being worked out waits for the first.
type Sized = (Bevels, Arc<OnceLock<Arc<Made>>>);

/// The bevels that a shape was asked for last, see [`Shape::bevels`].
#[derive(Debug, Default)]
pub(crate) struct Asked {
    edges: Names,
    follow: bool,
    begun: OnceLock<Begun>,
    made: Mutex<Vec<Sized>>,
}

impl Shape {
    /// As [`Twin::bevels`]. While a size is dragged, the view, the scene and the panel ask the same edges for each picture, so the last
    /// answers are kept.
    pub fn bevels(self: &Arc<Shape>, edges: &[(&Handle, usize, P3)], want: Bevels) -> Arc<Made> {
        const KEPT: usize = 4;
        fn lock<T>(all: &Mutex<T>) -> MutexGuard<'_, T> {
            all.lock().unwrap_or_else(PoisonError::into_inner)
        }
        let asked = {
            let mut all = lock(&self.bevels);
            let is = |(a, b): (&(Handle, usize, P3), &(&Handle, usize, P3))| a.0 == *b.0 && (a.1, a.2) == (b.1, b.2);
            let same = |o: &&Arc<Asked>| {
                o.follow == want.follow && o.edges.len() == edges.len() && o.edges.iter().zip(edges).all(is)
            };
            match all.iter().find(same) {
                Some(asked) => asked.clone(),
                None => {
                    let edges = edges.iter().map(|(handle, on, rest)| ((*handle).clone(), *on, *rest));
                    let asked = Arc::new(Asked {
                        edges: edges.collect(),
                        follow: want.follow,
                        ..Asked::default()
                    });
                    if all.len() == KEPT {
                        all.remove(0);
                    }
                    all.push(asked.clone());
                    asked
                }
            }
        };
        let made = {
            let mut all = lock(&asked.made);
            match all.iter().find(|(size, _)| *size == want) {
                Some((_, made)) => made.clone(),
                None => {
                    if all.len() == KEPT {
                        all.remove(0);
                    }
                    let made = Arc::default();
                    all.push((want, Arc::clone(&made)));
                    made
                }
            }
        };
        let work = || {
            let twin = Twin::new(self);
            Arc::new(twin.fit(asked.begun.get_or_init(|| twin.begin(edges, want.follow)), want))
        };
        made.get_or_init(work).clone()
    }
}

/// A piece of an edge from one end to the other, with its walls as seen from what is taken off or filled in.
#[derive(Clone, Debug)]
struct Piece {
    edge: usize,
    sides: [Side; 2],
    /// Those its walls go on in, where other solids lie flush with the two.
    more: Vec<Side>,
    walls: [Wall; 2],
    outside: bool,
    line: Vec<P3>,
    closed: bool,
    /// At the first place of the line, and at the last.
    third: [Third; 2],
    /// How far the other bevels go that end there, those of this step as large as they are wanted.
    beside: [[[f64; 2]; 2]; 2],
    /// How far the bevel goes that the shape has there of itself.
    own: [f64; 2],
    /// How fast its size changes along the edge, at most.
    steep: f64,
    stops: Vec<BevelStop>,
    /// How far it is around the box of the shape.
    far: f64,
}

/// What an edge ends at.
#[derive(Clone, Debug)]
enum Third {
    /// As seen from what is taken off or filled in, and how the three stand to each other.
    Wall(Side, Wall, Corner),
    /// Nothing plain. The edge itself goes on from there, or not.
    None { goes_on: bool },
}

/// A bevel that ends in a corner: which way its two walls face there, and how far it goes on each.
#[derive(Clone)]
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

/// A bevel on another edge, which takes a part of the wall between the two.
struct Beside {
    line: Vec<P3>,
    closed: bool,
    walls: [Wall; 2],
    /// At each place of the line. None: one of this step, as large as the one that asks.
    sizes: Option<Vec<f64>>,
}

fn is_held(size: f64, asked: f64) -> bool {
    size < 0.999 * asked
}

impl Bevel {
    /// The smallest it is anywhere, when that is less than was asked for, and 0 where it goes down to nothing.
    pub fn held_to(&self) -> Option<f64> {
        let least = self.stops.iter().map(|s| s.size).fold(f64::INFINITY, f64::min);
        let least = if least <= 1.01 * NOTHING * self.asked {
            0.0
        } else {
            least
        };
        is_held(least, self.asked).then_some(least)
    }
}

impl Twin {
    /// The bevels for edges, each given by its name and a place on it as [`Twin::stands`] takes them.
    pub fn bevels(&self, edges: &[(&Handle, usize, P3)], want: Bevels) -> Made {
        self.fit(&self.begin(edges, want.follow), want)
    }

    /// What looks along edges: pieces of a flat face that a loop cut parted are one wall there.
    fn along(&self, fine: f64) -> Finder<'_> {
        let mut find = self.finder(fine);
        find.whole = true;
        find
    }

    /// What is the same for bevels of any size.
    fn begin(&self, edges: &[(&Handle, usize, P3)], follow: bool) -> Begun {
        let (mut pieces, mut without): (Vec<Piece>, Vec<(usize, Unbeveled)>) = (vec![], vec![]);
        let fine = 1e-6 * self.real.long();
        let found = shared(edges.len(), &|| self.along(fine), &|find, i| {
            let (handle, on, rest) = edges[i];
            let all = self.edges(handle, on, rest)?;
            let each = all.iter().map(|edge| match &edge.out[..] {
                [a, b] if long(cross(*a, *b)) <= LEVEL => Some(vec![]),
                _ => self.whole(find, i, edge),
            });
            Ok(each.collect::<Vec<_>>())
        });
        for (i, found) in found.into_iter().enumerate() {
            let found = match found {
                Ok(found) => found,
                Err(why) => {
                    without.push((i, why));
                    continue;
                }
            };
            for more in found {
                let Some(more) = more else {
                    without.push((i, Unbeveled::Bent));
                    continue;
                };
                if more.is_empty() {
                    without.push((i, Unbeveled::Smooth));
                }
                for piece in more {
                    if !pieces.iter().any(|p| p.is_same(&piece, fine)) {
                        pieces.push(piece);
                    }
                }
            }
        }
        joined(&mut pieces, fine);
        if follow {
            self.follow(&mut pieces, fine);
        }
        Begun {
            many: edges.len(),
            pieces,
            without,
        }
    }

    /// Adds the edges that the others go on in, around corners that are round already.
    fn follow(&self, pieces: &mut Vec<Piece>, fine: f64) {
        let mut endings = vec![];
        before(&self.real.shape, &mut endings);
        let mut find = self.finder(fine);
        let mut at = 0;
        while at < pieces.len() && pieces.len() < PLACES {
            for which in [0, 1] {
                if !pieces[at].is_straight() {
                    continue;
                }
                let mut piece = pieces[at].clone();
                piece.third[which] = find.third(&piece, which);
                let Third::Wall(_, third, _) = piece.third[which] else {
                    continue;
                };
                // one of its walls goes around there into the third, and the other one is beside both
                let round = self
                    .beside(&find, &piece, which, &endings)
                    .map(|on| on[0] > 10.0 * fine);
                let flat = match round {
                    [true, false] => 1,
                    [false, true] => 0,
                    _ => continue,
                };
                let more = find.around(&piece, which, flat, &third).and_then(|next| {
                    let all = self.whole(&mut find, piece.edge, &next)?;
                    let end = piece.tip(which).0;
                    let begins = |p: &Piece| !p.closed && (0..2).any(|i| long(sub(p.tip(i).0, end)) <= 100.0 * fine);
                    all.into_iter().find(begins)
                });
                if let Some(more) = more.filter(|p| !pieces.iter().any(|known| known.is_same(p, fine))) {
                    pieces.push(more);
                }
            }
            at += 1;
        }
    }

    /// The pieces of an edge. One that goes on along other solids is one edge for whoever picked it. None when it has no plain walls.
    fn whole(&self, find: &mut Finder, i: usize, edge: &Reached) -> Option<Vec<Piece>> {
        let all = |find: &mut Finder, edge: &Reached| {
            let mut pieces = find.pieces(i, edge)?;
            for piece in &mut pieces {
                piece.own = bend(&self.real.shape, find, &piece.sides[0], &piece.sides[1]);
            }
            Some(pieces)
        };
        let fine = find.fine;
        let mut pieces = all(find, edge)?;
        for piece in &mut pieces {
            for which in [0, 1] {
                for _ in 0..STOPS {
                    let more = find.past(piece, which).and_then(|next| all(find, &next));
                    let was = piece.length();
                    let longer = more.iter().flatten().find_map(|next| piece.with(next, fine));
                    match longer.filter(|one| one.length() > was + 10.0 * fine) {
                        Some(one) => *piece = one,
                        None => break,
                    }
                }
            }
        }
        Some(pieces)
    }

    fn fit(&self, begun: &Begun, want: Bevels) -> Made {
        let mut made = Made {
            without: begun.without.clone(),
            ..Made::default()
        };
        if want.size <= 0.0 {
            return made;
        }
        let mut pieces = begun.pieces.clone();
        let fine = 1e-6 * self.real.long();
        let mut find = self.along(fine);
        let mut already = vec![];
        pieces.retain(|p| {
            let stop = BevelStop {
                at: p.line[0],
                size: want.size,
            };
            let adds = p.adds(&stop, want);
            if !adds {
                already.push(p.edge);
            }
            adds
        });
        already.dedup();
        already.retain(|i| !pieces.iter().any(|p| p.edge == *i));
        made.without
            .extend(already.into_iter().map(|i| (i, Unbeveled::Already)));
        let mut endings: Vec<Ending> = vec![];
        before(&self.real.shape, &mut endings);
        let mut others = made_before(&self.real.shape);
        others.extend(pieces.iter().map(|p| Beside {
            line: p.line.clone(),
            closed: p.closed,
            walls: p.walls,
            sizes: None,
        }));
        let mut wanted = endings.clone();
        for piece in pieces.iter().filter(|p| !p.closed) {
            for at in [piece.line[0], piece.line[piece.line.len() - 1]] {
                let stop = BevelStop { at, size: want.size };
                wanted.push(ending(&piece.walls, &stop, want.flat, want.ratio));
            }
        }
        let all: Vec<Mutex<&mut Piece>> = pieces.iter_mut().map(Mutex::new).collect();
        shared(all.len(), &|| self.along(fine), &|find, i| {
            let piece = &mut **all[i].lock().expect("each is done by one thread");
            if !piece.closed {
                piece.third = [0, 1].map(|i| find.third(piece, i));
                piece.beside = [0, 1].map(|i| self.beside(find, piece, i, &wanted));
                let used = [0, 1].map(|i| {
                    let [[a, _], [b, _]] = self.beside(find, piece, i, &endings);
                    a.abs().max(b.abs())
                });
                // the rounds its two ends have already meet, or would if the edge were longer: nothing of it is left to bevel
                let whole = piece.length();
                if used[0] + used[1] > 1.02 * whole {
                    return;
                }
            }
            find.stops(piece, want, &others, &self.real.shape);
        });
        let mut left: Vec<usize> = pieces.iter().map(|p| p.edge).collect();
        pieces.retain(|p| p.stops.iter().any(|s| s.size > 0.0 && p.adds(s, want)));
        made.all = self.fitting(&mut find, &mut pieces, want, &endings);
        let mut held = vec![false; begun.many];
        for bevel in &made.all {
            let least = bevel.stops.iter().min_by(|a, b| a.size.total_cmp(&b.size));
            let Some(least) = least.filter(|s| is_held(s.size, want.size)) else {
                continue;
            };
            held[bevel.edge] = true;
            if made.least.is_none_or(|(_, size)| least.size < size) {
                made.least = Some((least.at, least.size));
            }
        }
        made.limited = held.into_iter().filter(|h| *h).count();
        left.retain(|i| !made.all.iter().any(|b| b.edge == *i));
        left.dedup();
        made.without.extend(left.into_iter().map(|i| (i, Unbeveled::NoRoom)));
        made
    }

    /// The bevels, each end as large as it fits. Where the walls around a corner are not what the formulas for it know, the end of a
    /// bevel would stand in the open as a slab or a slot: there it gets smaller, down to nothing.
    fn fitting(&self, find: &mut Finder, pieces: &mut [Piece], want: Bevels, before: &[Ending]) -> Vec<Bevel> {
        let make = |find: &Finder, pieces: &[Piece]| -> Vec<Bevel> {
            let mut endings = before.to_vec();
            for piece in pieces.iter().filter(|p| !p.closed) {
                for stop in [&piece.stops[0], &piece.stops[piece.stops.len() - 1]] {
                    let mut ending = ending(&piece.walls, stop, want.flat, want.ratio);
                    if !piece.adds(stop, want) {
                        ending.on = piece.own;
                    }
                    endings.push(ending);
                }
            }
            let one = |piece: &Piece| Bevel {
                outside: piece.outside,
                edge: piece.edge,
                asked: want.size,
                held: want.held,
                walls: piece.walls,
                flat: want.flat,
                ratio: want.ratio,
                stops: piece.stops.clone(),
                ends: (!piece.closed).then(|| [0, 1].map(|i| self.end(find, piece, i, want, &endings))),
                over: 0.0,
            };
            pieces.iter().map(one).collect()
        };
        // with no size at all at an end, nothing would say how far the bevel is from the places around it
        let least = NOTHING * want.size;
        for stop in pieces.iter_mut().flat_map(|p| &mut p.stops) {
            if stop.size <= 1e-6 * want.size {
                stop.size = least;
            }
        }
        let mut all = make(find, pieces);
        if !want.held {
            return all;
        }
        let tips: Vec<(usize, usize, P3)> = (0..pieces.len())
            .filter(|i| !pieces[*i].closed)
            .flat_map(|i| [0, 1].map(|which| (i, which, pieces[i].tip(which).0)))
            .collect();
        // most corners are of the kind the formulas are made for, and looking takes time
        let mut ask: Vec<bool> = tips
            .iter()
            .map(|(i, which, _)| !find.is_plain(pieces, &all, *i, *which))
            .collect();
        let mut asked = ask.clone();
        for round in 0..SHRINKS {
            let of: Vec<Of> = (0..tips.len())
                .filter(|k| ask[*k])
                .map(|k| (tips[k].0, Some(tips[k].1)))
                .collect();
            let open = all_open(&self.real, &all, &of, 0.0, find.fine);
            let mut open = open.into_iter();
            let wrong: Vec<usize> = (0..tips.len())
                .filter(|k| ask[*k] && open.next() == Some(true))
                .collect();
            if wrong.is_empty() {
                break;
            }
            ask.fill(false);
            for k in wrong {
                let (i, which, at) = tips[k];
                let piece = &mut pieces[i];
                let now = piece.stops[if which == 0 { 0 } else { piece.stops.len() - 1 }].size;
                let small = round + 1 >= SHRINKS || now < 0.2 * want.size;
                piece.shrink(which, if small { least } else { 0.5 * now });
                if small {
                    // and it ends squarely, so that nothing of the corner is its own either
                    piece.third[which] = Third::None { goes_on: false };
                }
                for (ask, (k, _, p)) in ask.iter_mut().zip(&tips) {
                    *ask |= *k == i || long(sub(*p, at)) < 2.0 * want.size;
                }
            }
            for (asked, ask) in asked.iter_mut().zip(&ask) {
                *asked |= ask;
            }
            all = make(find, pieces);
        }
        // and where no end helps, there is none rather than a slab in the open
        let mut look: Vec<bool> = (0..pieces.len())
            .map(|i| !pieces[i].closed && !find.is_plain_along(pieces, i, &all[i]))
            .collect();
        for ((i, ..), asked) in tips.iter().zip(asked) {
            look[*i] |= asked;
        }
        let of: Vec<Of> = (0..all.len()).filter(|i| look[*i]).map(|i| (i, None)).collect();
        let open = all_open(&self.real, &all, &of, MUCH * want.size, find.fine);
        let open: Vec<usize> = of
            .iter()
            .zip(open)
            .filter(|(_, open)| *open)
            .map(|((i, _), _)| *i)
            .collect();
        let mut at = 0..;
        all.retain(|_| at.next().is_none_or(|i| !open.contains(&i)));
        all.retain(|b| b.stops.iter().any(|s| s.size > 0.0));
        all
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
    fn end(&self, find: &Finder, piece: &Piece, which: usize, want: Bevels, endings: &[Ending]) -> BevelEnd {
        let (at, ahead) = piece.tip(which);
        let size = piece.stops[if which == 0 { 0 } else { piece.stops.len() - 1 }].size;
        let (side, wall, kind) = match &piece.third[which] {
            Third::Wall(side, wall, kind) => (side, *wall, *kind),
            Third::None { goes_on } => {
                // squarely, and a hair farther, so that it runs into a bevel that goes on from here
                let more = if *goes_on { 1e-3 * want.size } else { 0.0 };
                return BevelEnd {
                    wall: Wall::plane(add(at, scale(ahead, more)), ahead),
                    corner: Corner::All,
                    beside: [[0.0; 2]; 2],
                    triangle: None,
                };
            }
        };
        let ways = piece.walls.map(|w| w.look(at).1);
        let c = wall.look(at).1;
        let others = self.beside(find, piece, which, endings);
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
            // two flat ones go around over a round one between their walls
            let all = [own, others[0], others[1]];
            let is_flat = all.map(|[x, y]| x < 0.0 && x == y);
            for (i, kind) in [Corner::Over, Corner::OverFirst, Corner::OverSecond]
                .into_iter()
                .enumerate()
            {
                if all[i][0] > 0.0 && is_flat[(i + 1) % 3] && is_flat[(i + 2) % 3] {
                    end.corner = kind;
                }
            }
            end.triangle = triangle(at, [ways[0], ways[1], c], own, others);
        }
        end
    }

    /// Of the bevels that end in the same corner: how far that between the first wall and the third goes on each, then that between the
    /// second and the third.
    fn beside(&self, find: &Finder, piece: &Piece, which: usize, endings: &[Ending]) -> [[f64; 2]; 2] {
        let Third::Wall(side, wall, _) = &piece.third[which] else {
            return [[0.0; 2]; 2];
        };
        let (at, _) = piece.tip(which);
        let c = wall.look(at).1;
        let mut level = find.near(at, 10.0 * find.fine);
        level.retain(|s| {
            let (v, g) = find.slope(s, at);
            v.abs() <= 10.0 * find.fine && dot(unit(g), c).abs() > 1.0 - 1e-6 && !piece.has(s)
        });
        [0, 1].map(|i| {
            let way = piece.walls[i].look(at).1;
            let own = |e: &Ending| {
                let is = |a: P3, b: P3| dot(a, b).abs() > 1.0 - 1e-6;
                match e.ways {
                    _ if long(sub(e.at, at)) > 100.0 * find.fine => None,
                    [x, y] if is(x, way) && is(y, c) => Some(e.on),
                    [x, y] if is(y, way) && is(x, c) => Some([e.on[1], e.on[0]]),
                    _ => None,
                }
            };
            let own = endings.iter().find_map(own);
            own.unwrap_or_else(|| {
                // a side of the same solid that lies just where the third does is the one it is rounded to
                let own = level.iter().find(|s| s.route == piece.sides[i].route);
                bend(&self.real.shape, find, &piece.sides[i], own.unwrap_or(side))
            })
        })
    }
}

/// What was filled in lies flush with what was there, but its faces have names of their own. Two picked edges that are one line there get one
/// bevel: each alone would end in the open, in the middle of a wall.
fn joined(pieces: &mut Vec<Piece>, fine: f64) {
    let mut i = 0;
    while i < pieces.len() {
        match (i + 1..pieces.len()).find_map(|k| Some((k, pieces[i].with(&pieces[k], fine)?))) {
            Some((k, one)) => {
                pieces[i] = one;
                pieces.remove(k);
            }
            None => i += 1,
        }
    }
}

/// How far the bevel goes that a solid has of itself between two sides, or that a step has where it meets the others.
fn bend(mut shape: &Arc<Shape>, find: &Finder, a: &Side, b: &Side) -> [f64; 2] {
    let as_far = |size: f64, flat: bool| [if flat { -size } else { size }; 2];
    let [x, y] = [a, b].map(|s| find.of.name(&s.route, s.side));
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
    /// Makes one end no larger than this, and what is beside it so that it doesn't show as a step.
    fn shrink(&mut self, which: usize, size: f64) {
        if which == 1 {
            self.stops.reverse();
        }
        let (mut gone, mut before, mut all) = (0.0, None::<(f64, BevelStop)>, vec![]);
        for stop in std::mem::take(&mut self.stops) {
            if let Some((t, last)) = before {
                let far = long(sub(stop.at, last.at));
                let (a, b) = (
                    size + self.steep * t - last.size,
                    size + self.steep * (t + far) - stop.size,
                );
                if a < 0.0 && b > 0.0 {
                    let part = a / (a - b);
                    let (at, _) = self.onto(add(last.at, scale(sub(stop.at, last.at), part)));
                    let size = last.size + (stop.size - last.size) * part;
                    all.push(BevelStop { at, size });
                }
                gone = t + far;
            }
            before = Some((gone, stop));
            all.push(BevelStop {
                size: stop.size.min(size + self.steep * gone),
                ..stop
            });
        }
        if which == 1 {
            all.reverse();
        }
        self.stops = all;
    }

    /// Whether a bevel of this size goes farther than what the shape has there of itself.
    fn adds(&self, stop: &BevelStop, want: Bevels) -> bool {
        let Ending { ways, on, .. } = ending(&self.walls, stop, want.flat, want.ratio);
        let c = dot(ways[0], ways[1]);
        let far = ((1.0 - c) / (1.0 + c).max(1e-9)).sqrt();
        let touch = |on: f64| if on < 0.0 { -on } else { on * far };
        (0..2).any(|i| touch(on[i]) > (1.0 + 1e-6) * touch(self.own[i]))
    }

    /// The one end of its line or the other, and which way that looks.
    fn tip(&self, which: usize) -> (P3, P3) {
        let n = self.line.len();
        let (at, next) = if which == 0 { (0, 1) } else { (n - 1, n - 2) };
        let at = self.line[at];
        (at, unit(sub(at, self.line[next])))
    }

    fn is_straight(&self) -> bool {
        !self.closed && self.line.len() == 2 && self.walls.iter().all(Wall::is_flat)
    }

    fn length(&self) -> f64 {
        self.line.windows(2).map(|w| long(sub(w[1], w[0]))).sum()
    }

    /// Whether a side is a part of its two walls.
    fn has(&self, side: &Side) -> bool {
        self.sides.contains(side) || self.more.contains(side)
    }

    /// The two in one, where they lie on one straight line, between the same planes.
    fn with(&self, o: &Piece, fine: f64) -> Option<Piece> {
        if !self.is_straight() || !o.is_straight() || self.outside != o.outside || self.own != o.own {
            return None;
        }
        let near = 100.0 * fine;
        let [from, to] = [self.line[0], self.line[1]];
        let (whole, along) = (long(sub(to, from)), unit(sub(to, from)));
        // they may lie over each other for a part: what was filled in goes down into the rest
        let on = [0, 1].map(|i| dot(sub(o.line[i], from), along));
        let (low, high) = (on[0].min(on[1]), on[0].max(on[1]));
        if low > whole + near || high < -near {
            return None;
        }
        let same = |a: &Wall, b: &Wall| {
            let is_on = |p: &P3| a.look(*p).0.abs() <= near;
            o.line.iter().all(is_on) && dot(a.look(from).1, b.look(from).1) > 1.0 - 1e-9
        };
        let [a, b] = &self.walls;
        let [c, d] = &o.walls;
        if !(same(a, c) && same(b, d) || same(a, d) && same(b, c)) {
            return None;
        }
        let mut one = self.clone();
        for i in 0..2 {
            if on[i] < 0.0 && on[i] == low {
                one.line[0] = o.line[i];
            } else if on[i] > whole && on[i] == high {
                one.line[1] = o.line[i];
            }
        }
        one.more.extend(o.sides.iter().chain(&o.more).cloned());
        Some(one)
    }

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

    /// Where that ball touches one of the two walls.
    fn touch(&self, i: usize, at: P3, ways: [P3; 2], size: f64) -> P3 {
        let c = self.ball(at, ways, size);
        add(c, scale(self.walls[i].look(c).1, size))
    }
}

/// Where a bevel changes anything, and how it is read.
type Rows = ([P3; 2], Vec<[f64; 4]>);
/// A bevel and one of its ends, or all along it.
type Of = (usize, Option<usize>);

/// Which of these stand in the open, see [`stands_open`]. It looks at thousands of places.
fn all_open(real: &Gauge, all: &[Bevel], of: &[Of], much: f64, fine: f64) -> Vec<bool> {
    let rows: Vec<Rows> = all.iter().map(|b| (b.bounds(), b.rows([0.0; 3], 1.0))).collect();
    shared(of.len(), &|| real.probe(), &|probe, i| {
        stands_open(probe, all, &rows, of[i], much, fine)
    })
}

/// Answers from 0 up to `many`, which several threads work out. Each begins with a helper of its own.
fn shared<H, T: Send>(
    many: usize,
    begin: &(dyn Fn() -> H + Sync),
    work: &(dyn Fn(&mut H, usize) -> T + Sync),
) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let some = || {
        let (mut helper, mut done) = (None, vec![]);
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= many {
                return done;
            }
            done.push((i, work(helper.get_or_insert_with(begin), i)));
        }
    };
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get().div_ceil(2)) // the others are for the window and the other workers
        .min(many)
        .min(8);
    let mut all = std::thread::scope(|scope| {
        let others: Vec<_> = (1..threads).map(|_| scope.spawn(some)).collect();
        let mut all = some();
        for other in others {
            match other.join() {
                Ok(done) => all.extend(done),
                Err(why) => std::panic::resume_unwind(why),
            }
        }
        all
    });
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, done)| done).collect()
}

/// Whether a bevel shows more than its round or flat: a wall where it was only stopped. Looks at one end of it, or all along.
/// `rows` is how all of them are read, `much` how far such a wall has to stand out.
fn stands_open(probe: &mut Probe, all: &[Bevel], rows: &[Rows], (i, which): Of, much: f64, fine: f64) -> bool {
    const LOOKS: u32 = 12_000;
    let bevel = &all[i];
    let stops = match which {
        Some(0) => &bevel.stops[..1],
        Some(_) => &bevel.stops[bevel.stops.len() - 1..],
        None => &bevel.stops[..],
    };
    let most = stops.iter().fold(0.0, |a: f64, s| a.max(s.size));
    if most <= 0.0 {
        return false;
    }
    let of = &rows[i].1;
    let wide = of[1][0] * most + of[1][1]; // as far as it changes anything
    let fine = 0.02 * most + 10.0 * fine;
    let sign = if bevel.outside { 1.0 } else { -1.0 };
    let look = |k: usize, p: P3| crate::bevel::value_and_done(&rows[k].1, p);
    let mut seen = 0;
    for n in 0..LOOKS {
        if n == LOOKS / 4 && seen == 0 {
            return false;
        }
        // evenly all around, and the same ones each time
        let by = |k: f64| ((f64::from(n) + 0.5) * k).fract();
        let along = by(0.856_674_883_854_502_9) * (stops.len() - 1) as f64;
        let (a, b) = (
            stops[along as usize].at,
            stops[(along as usize + 1).min(stops.len() - 1)].at,
        );
        let middle = add(a, scale(sub(b, a), along.fract()));
        let around = [0.733_891_856_627_126, 0.628_706_721_030_877, 0.538_597_254_204_801_7];
        let mut p: P3 = std::array::from_fn(|k| middle[k] + wide * (2.0 * by(around[k]) - 1.0));
        let (mut v, done) = look(i, p);
        if v.abs() > 0.25 * wide || done < -1.5 * v.abs() {
            continue;
        }
        // down to its surface, along the way it changes most
        if v.abs() > 0.1 * fine {
            let h = 1e-4 * most;
            let g: P3 = std::array::from_fn(|k| {
                let mut q = p;
                q[k] += h;
                (look(i, q).0 - v) / h
            });
            let mut by = scale(g, -v / dot(g, g).max(1e-6));
            for _ in 0..3 {
                p = add(p, by);
                let now = look(i, p).0;
                let slope = (v - now) / v;
                v = now;
                if v.abs() < 0.1 * fine || slope < 0.1 {
                    break;
                }
                by = scale(by, (1.0 - slope) / slope);
            }
        }
        if v.abs() > 0.2 * fine || look(i, p).1 < fine || probe.value(p) * sign > -much.max(fine) {
            continue;
        }
        // another one may go on there
        let goes_on = (0..all.len()).any(|k| {
            let [low, high] = rows[k].0;
            k != i
                && all[k].outside == bevel.outside
                && (0..3).all(|a| p[a] > low[a] && p[a] < high[a])
                && look(k, p).0 < fine
        });
        if !goes_on {
            seen += 1;
            if seen > 2 {
                return true;
            }
        }
    }
    false
}

impl Finder<'_> {
    /// Whether all there is around the end of a bevel is what its formulas know: three flat walls with nothing on their edges or bevels
    /// as large as this one, or larger ones when this one has its full size, or a bevel that goes on from there.
    fn is_plain(&self, pieces: &[Piece], all: &[Bevel], i: usize, which: usize) -> bool {
        let piece = &pieces[i];
        let (at, _) = piece.tip(which);
        let third = match &piece.third[which] {
            Third::Wall(_, wall, _) => wall,
            Third::None { goes_on } => return *goes_on && self.meets(pieces, i, which).next().is_some(),
        };
        let size = piece.stops[if which == 0 { 0 } else { piece.stops.len() - 1 }].size;
        let full = !is_held(size, all[i].asked);
        let beside = all[i].ends.iter().flat_map(|ends| ends[which].beside.as_flattened());
        let near = beside
            .clone()
            .fold(WIDE * all[i].near(size), |a, on| a.max(1.2 * on.abs()));
        let walls = [&piece.walls[0], &piece.walls[1], third];
        walls.iter().all(|w| w.round == 0.0)
            && beside
                .into_iter()
                .all(|on| *on == 0.0 || (on.abs() - size).abs() < 1e-6 * size || (full && on.abs() > size))
            && self.only(&walls, at, at, near)
    }

    /// The edge that a straight piece goes on in past one of its ends, between the same planes.
    fn past(&mut self, piece: &Piece, which: usize) -> Option<Reached> {
        let (at, ahead) = piece.tip(which);
        let sign = if piece.outside { 1.0 } else { -1.0 };
        let out = piece.walls.map(|w| scale(w.way, sign));
        piece.is_straight().then(|| self.goes_on(out, at, ahead))?
    }

    /// The edge between one wall of a straight piece and the third, where it ends.
    fn around(&mut self, piece: &Piece, which: usize, flat: usize, third: &Wall) -> Option<Reached> {
        let (at, _) = piece.tip(which);
        let sign = if piece.outside { 1.0 } else { -1.0 };
        let own = scale(piece.walls[flat].way, sign);
        let along = unit(cross(own, third.way));
        let ways = [[1.0, 1.0], [1.0, -1.0], [-1.0, 1.0], [-1.0, -1.0]];
        let mut ways = ways.into_iter().filter(|_| third.is_flat());
        ways.find_map(|[out, way]| self.goes_on([own, scale(third.way, out)], at, scale(along, way)))
    }

    /// The other pieces that end where this one does.
    fn meets<'p>(&self, pieces: &'p [Piece], i: usize, which: usize) -> impl Iterator<Item = &'p Piece> {
        let (at, _) = pieces[i].tip(which);
        let near = 10.0 * self.fine;
        let others = pieces.iter().enumerate().filter(move |(k, p)| *k != i && !p.closed);
        others
            .filter(move |(_, p)| (0..2).any(|w| long(sub(p.tip(w).0, at)) < near))
            .map(|(_, p)| p)
    }

    /// The same along it, from one end to the other.
    fn is_plain_along(&self, pieces: &[Piece], i: usize, bevel: &Bevel) -> bool {
        let piece = &pieces[i];
        let mut walls = vec![&piece.walls[0], &piece.walls[1]];
        for (which, third) in piece.third.iter().enumerate() {
            match third {
                Third::Wall(_, wall, _) => walls.push(wall),
                Third::None { .. } => walls.extend(self.meets(pieces, i, which).flat_map(|p| &p.walls)),
            }
        }
        let along = |w: &[BevelStop]| self.only(&walls, w[0].at, w[1].at, WIDE * bevel.near(w[0].size.max(w[1].size)));
        bevel.stops.windows(2).all(along)
    }

    /// Whether nothing but these walls comes near a stretch of an edge.
    fn only(&self, walls: &[&Wall], a: P3, b: P3, near: f64) -> bool {
        let many = (long(sub(b, a)) / near).ceil().max(1.0);
        (0..=many as usize).all(|i| {
            let p = add(a, scale(sub(b, a), i as f64 / many));
            self.near(p, near).iter().all(|s| {
                let (v, g) = self.slope(s, p);
                let g = unit(g);
                let is = |w: &&Wall| {
                    let (x, way) = w.look(p);
                    let c = dot(g, way);
                    c.abs() > 1.0 - 1e-6 && (v - x * c.signum()).abs() < 10.0 * self.fine
                };
                walls.iter().any(is)
            })
        })
    }

    /// What stands where a piece ends.
    fn third(&mut self, piece: &Piece, which: usize) -> Third {
        let (at, ahead) = piece.tip(which);
        let sign = if piece.outside { 1.0 } else { -1.0 };
        let ways = piece.walls.map(|w| w.look(at).1);
        let mut near: Vec<(Side, P3)> = self
            .near(at, 10.0 * self.fine)
            .into_iter()
            .filter(|s| !piece.has(s) && self.value(s, at).abs() <= 10.0 * self.fine)
            .map(|s| {
                let g = unit(self.slope(&s, at).1);
                (s, g)
            })
            .filter(|(_, g)| dot(*g, ahead).abs() > 1e-3)
            .collect();
        near.sort_by(|a, b| dot(b.1, ahead).abs().total_cmp(&dot(a.1, ahead).abs()));
        // what is solid beside the corner, or for an inside edge what is air
        let fine = 30.0 * self.fine;
        let solid = |probe: &mut Probe, a: f64, b: f64, c: P3, z: f64| {
            let to = meet([(ways[0], a), (ways[1], b), (c, z)])?;
            let p = add(at, scale(to, fine / long(to).max(1e-300)));
            Some(probe.value(p) * sign < 0.0)
        };
        let mut goes_on = false;
        for (side, g) in near {
            for turn in [1.0, -1.0] {
                let c = scale(g, turn);
                let looks: Option<Vec<bool>> = (0..8)
                    .map(|i: i32| {
                        let s = |bit: i32| if i >> bit & 1 == 0 { -1.0 } else { 1.0 };
                        solid(&mut self.probe, s(0), s(1), c, s(2))
                    })
                    .collect();
                let Some(looks) = looks else { continue };
                let is = |rule: &dyn Fn(bool, bool, bool) -> bool| {
                    (0..8).all(|i| looks[i] == rule(i & 1 == 0, i & 2 == 0, i & 4 == 0))
                };
                let plain = [Corner::All, Corner::OrThird, Corner::OnSecond, Corner::OnFirst];
                let Some(kind) = plain.into_iter().find(|k| is(&|a, b, c| k.holds(a, b, c))) else {
                    goes_on |= is(&|a, b, _| a && b);
                    continue;
                };
                let Some(wall) = self.wall(&side, at, &[]) else {
                    continue;
                };
                // the wall as this piece sees it: `c` faces away from it
                let wall = if dot(wall.look(at).1, c) < 0.0 {
                    wall.flipped()
                } else {
                    wall
                };
                return Third::Wall(side, wall, kind);
            }
        }
        Third::None { goes_on }
    }

    /// How large the bevel can be where it ends at a third wall: as far as the three walls stand there as they do in the corner. Farther
    /// out it would cut into something else, or its end would stand in the open.
    fn on_third(&mut self, piece: &Piece, which: usize, most: f64, flat: bool, real: &Arc<Shape>) -> f64 {
        let Third::Wall(side, third, kind) = &piece.third[which] else {
            return most;
        };
        let (third, kind, beside) = (*third, *kind, piece.beside[which]);
        let (at, _) = piece.tip(which);
        let walls = [piece.walls[0], piece.walls[1], third];
        let ways = walls.map(|w| w.look(at).1);
        let sign = if piece.outside { 1.0 } else { -1.0 };
        let fine = 100.0 * self.fine;
        let deep = 1.0 - dot(ways[0], ways[1]);
        let place = |v: [f64; 3]| {
            let mut p = at;
            for _ in 0..6 {
                let look = [0, 1, 2].map(|i| walls[i].look(p));
                p = add(p, meet([0, 1, 2].map(|i| (look[i].1, v[i] - look[i].0)))?);
            }
            Some(p)
        };
        // on the edges the third makes with each of the two, as far from the corner as the bevel reaches
        let along = |i: usize, r: f64| match (i, kind) {
            // the edge turns here and goes on
            (0, Corner::OnFirst) | (1, Corner::OnSecond) => {
                let [turn, next] = [beside[1 - i][0], beside[i][1]];
                on_around(if flat { -r } else { r }, [turn, next])
            }
            _ => -r * deep,
        };
        let on = |i: usize, [x, y, z]: [f64; 3]| place(if i == 0 { [x, y, z] } else { [y, x, z] });
        let mut stands = |i: usize, r: f64| {
            [[-1.0, 1.0], [1.0, -1.0], [1.0, 1.0]].iter().all(|[x, z]| {
                let v = [x * fine, along(i, r), z * fine];
                let [a, b, c] = v.map(|v| v < 0.0);
                let model = if i == 0 {
                    kind.holds(a, b, c)
                } else {
                    kind.holds(b, a, c)
                };
                model || on(i, v).is_none_or(|p| self.probe.value(p) * sign > 0.0)
            })
        };
        const STEPS: usize = 16;
        let (least, most_seen) = (10.0 * fine / deep, 2.0 * most);
        if most <= least {
            return most;
        }
        let ends = [0, 1].map(|i| {
            if !stands(i, least) {
                return None;
            }
            let steps = (1..=STEPS).map(|k| most_seen * k as f64 / STEPS as f64);
            let mut good = least;
            for r in steps.filter(|r| *r > least) {
                if stands(i, r) {
                    good = r;
                    continue;
                }
                let (mut a, mut b) = (good, r);
                for _ in 0..30 {
                    let m = 0.5 * (a + b);
                    if stands(i, m) { a = m } else { b = m }
                }
                return Some(a);
            }
            None
        });
        let mut found = most;
        for (i, r) in ends.into_iter().enumerate() {
            let Some(r) = r else { continue };
            // what the walls have there takes some of them already
            let Some(p) = on(i, [0.0, along(i, r), 0.0]) else {
                continue;
            };
            let two = [&piece.sides[i], side];
            let near = self.near(p, 4.0 * fine);
            let near = near
                .iter()
                .filter(|s| !two.contains(s) && self.value(s, p).abs() <= 4.0 * fine);
            let taken = near.flat_map(|s| two.map(|t| bend(real, self, t, s)[0].abs()));
            let taken = taken.fold(0.0, f64::max);
            // it reaches so much farther along when it is larger by 1
            let grows = (along(i, r) - along(i, 0.5 * r)).abs() / (0.5 * r);
            found = found.min((r - taken / grows.max(1e-6)).max(0.0));
        }
        found
    }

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
                more: vec![],
                walls: [turn(a, odd & 1 == 1), turn(b, odd & 2 == 2)],
                outside,
                line,
                closed,
                third: [const { Third::None { goes_on: false } }; 2],
                beside: [[[0.0; 2]; 2]; 2],
                own: [0.0; 2],
                steep: 0.25,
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
    fn stops(&mut self, piece: &mut Piece, want: Bevels, others: &[Beside], real: &Arc<Shape>) {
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
        // what the edge itself runs into makes up its end
        let mut at_ends: Vec<Side> = vec![];
        // the planes it ends at: other solids can have sides in them too
        let mut planes: Vec<(P3, P3)> = vec![];
        if !piece.closed {
            for (p, third) in [line[0], line[line.len() - 1]].into_iter().zip(&piece.third) {
                if let Third::Wall(side, ..) = third {
                    at_ends.push(side.clone());
                    planes.push((p, unit(self.slope(side, p).1)));
                    continue;
                }
                let mut near = self.near(p, 10.0 * self.fine);
                near.retain(|s| self.value(s, p).abs() <= 10.0 * self.fine);
                at_ends.extend(near);
            }
        }
        // how far the rounds go on each of the two walls that it has where it ends at a side
        let mut rims: Vec<(usize, Side, f64)> = vec![];
        // what a bevel on the edge where one of its walls meets another side takes of that wall: so much, and so many times the size of
        // this one where both are to be as large
        let taken = |find: &Finder, rims: &mut Vec<(usize, Side, f64)>, i: usize, s: &Side, touch: P3| {
            let known = rims.iter().position(|(k, t, _)| *k == i && t == s);
            let known = known.unwrap_or_else(|| {
                rims.push((i, s.clone(), bend(real, find, &piece.sides[i], s)[0].abs()));
                rims.len() - 1
            });
            let p = piece.walls[i].look(touch).1;
            let mut taken = [rims[known].2, 0.0];
            for o in others {
                let Some(own) = o.size_at(touch, 100.0 * find.fine) else {
                    continue;
                };
                let w = o.walls.map(|w| w.look(touch).1);
                if w.iter().any(|w| dot(*w, p).abs() > 1.0 - 1e-6) {
                    match own {
                        None => taken[1] = taken[1].max(along(w)),
                        Some(own) => taken[0] = taken[0].max(own * along(w)),
                    }
                }
            }
            taken
        };
        // and what that leaves of a size that goes back so far
        let left = |size: f64, far: f64, [much, times]: [f64; 2]| {
            size * (1.0 - much / (size * far).max(1e-300)).max(0.0) * far / (far + times)
        };
        let mut places: Vec<(f64, f64)> = vec![];
        // where the corner of something holds it back
        let mut corners: Vec<(f64, f64)> = vec![];
        let mut widest = 1f64;
        for i in 0..chunks {
            let [from, to] = [i, i + 1].map(|i| whole * i as f64 / chunks as f64);
            let (middle, ways) = there(0.5 * (from + to));
            let far = along(ways);
            widest = widest.max(far);
            let r = ball(far);
            let mut across: Vec<Across> = vec![];
            // the walls beside it, each with the box of its solid: one corner has walls of solids that touch
            let mut beside: Vec<(usize, [P3; 2])> = vec![];
            if want.held {
                let reach = 0.5 * (to - from) + r * (1.0 + (1.0 + far * far).sqrt());
                for s in self.near(middle, 1.01 * reach) {
                    if straight && piece.has(&s) {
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
                    let is_end = |(p, n): &(P3, P3)| {
                        let (v, g) = self.slope(&s, *p);
                        v.abs() <= 10.0 * self.fine && dot(unit(g), *n).abs() > 1.0 - 1e-6
                    };
                    if !at_ends.contains(&s) && !piece.has(&s) && !planes.iter().any(is_end) {
                        let last = beside.last().filter(|(i, _)| walls[*i].0.route == s.route);
                        if let Some(around) = last.map(|(_, around)| *around).or_else(|| box_around(self, &s.route)) {
                            beside.push((known, around));
                        }
                    }
                    match walls[known].1 {
                        Some(wall) => {
                            // along a straight edge the room beside a flat face grows evenly: asked at both ends it is known
                            let room = |t: f64| {
                                let (p, ways) = there(t);
                                room(piece, &|p| wall.look(p), p, ways, r).is_some()
                            };
                            let ends = |t: f64| {
                                let (p, ways) = there(t);
                                let ends = |i| wall_ends(piece, i, &|p| wall.look(p), p, ways, 2.0 * r).is_some();
                                ends(0) || ends(1)
                            };
                            if !(straight && wall.is_flat()) || room(from) || room(to) || ends(from) || ends(to) {
                                across.push(Across::Wall(s, wall));
                            }
                        }
                        None => across.push(Across::Any(s)),
                    }
                }
            }
            for (k, (a, in_a)) in beside.iter().enumerate() {
                for (b, in_b) in &beside[..k] {
                    if (0..3).any(|k| in_a[0][k].max(in_b[0][k]) > in_a[1][k].min(in_b[1][k])) {
                        continue;
                    }
                    for i in 0..2 {
                        let two = [&walls[*a], &walls[*b]];
                        let look = |find: &Finder, k: usize, p: P3| match two[k].1 {
                            Some(wall) => wall.look(p),
                            None => find.slope(&two[k].0, p),
                        };
                        let Some(corner) = corner_of(
                            [&|p| piece.walls[i].look(p), &|p| look(self, 0, p), &|p| {
                                look(self, 1, p)
                            }],
                            middle,
                            1e-9 * piece.far,
                        ) else {
                            continue;
                        };
                        let fine = 10.0 * self.fine;
                        if self.probe.value(corner).abs() > fine {
                            continue;
                        }
                        // the place on the edge where the ball gets to it, and how large that is then
                        let t = match straight {
                            true => dot(sub(corner, line[0]), unit(sub(line[1], line[0]))),
                            false => smallest(from, to, &|t| long(sub(there(t).0, corner))),
                        };
                        if !(from..=to).contains(&t) {
                            continue;
                        }
                        let (p, ways) = there(t);
                        let most = 2.0 * ball(along(ways));
                        let size = smallest(0.0, most, &|r| long(sub(piece.touch(i, p, ways, r), corner)));
                        let touch = |r: f64| piece.touch(i, p, ways, r);
                        if long(sub(touch(size), corner)) > 1e-3 * want.size {
                            continue;
                        }
                        let on = unit(sub(touch(size + 1e-3 * most), touch(size)));
                        let past = self.probe.value(add(corner, scale(on, 10.0 * fine))) * sign;
                        let ends = past < -fine || piece.outside && past > fine;
                        if !ends || self.probe.value(sub(corner, scale(on, 10.0 * fine))).abs() > fine {
                            continue;
                        }
                        let far = along(ways);
                        // bevels on the two edges there move the corner, each by its part
                        let n = piece.walls[i].look(corner).1;
                        let [x, y] = [0, 1].map(|k| {
                            let n = unit(look(self, k, corner).1);
                            scale(n, -dot(n, on).signum())
                        });
                        let mut all = [0.0; 2];
                        for (k, by) in [[1.0, 0.0], [0.0, 1.0]].into_iter().enumerate() {
                            let Some(moved) = meet([(n, 0.0), (x, by[0]), (y, by[1])]) else {
                                continue;
                            };
                            let part = -dot(moved, on);
                            let taken = taken(self, &mut rims, i, &two[k].0, corner);
                            all = [0, 1].map(|m| all[m] + part.max(0.0) * taken[m]);
                        }
                        corners.push((t, full(far) * left(size, far, all) / ball(far)));
                    }
                }
            }
            let mut look = |find: &mut Finder, t: f64| {
                let (p, ways) = there(t);
                let far = along(ways);
                let r = ball(far);
                let mut least = r.min(tube);
                // the edge goes on through it, as through the old top of what was filled up over it: nothing of it is there. Were it a
                // wall, the edge would end there
                let crossed = |one: &Across, find: &Finder| {
                    let (v, n) = match one {
                        Across::Wall(_, wall) => wall.look(p),
                        Across::Any(s) => find.slope(s, p),
                    };
                    let way = unit(cross(ways[0], ways[1]));
                    t > 0.0 && t < whole && v.abs() <= 2e-5 * piece.far && dot(way, n).abs() > 1e-6
                };
                for one in &across {
                    if crossed(one, find) {
                        continue;
                    }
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
                // where the ball touches a wall, that wall has to go on: past a foot nothing holds it
                for one in &across {
                    let (Across::Wall(s, _) | Across::Any(s)) = one;
                    if at_ends.contains(s) || piece.has(s) {
                        continue;
                    }
                    for i in 0..2 {
                        let found = match one {
                            Across::Wall(_, wall) => wall_ends(piece, i, &|p| wall.look(p), p, ways, 2.0 * least),
                            Across::Any(s) => wall_ends(piece, i, &|p| find.slope(s, p), p, ways, 2.0 * least),
                        };
                        let Some((size, touch, on)) = found else { continue };
                        let fine = 10.0 * find.fine;
                        let past = find.probe.value(add(touch, scale(on, 10.0 * fine))) * sign;
                        // at the foot of something, or for an outside edge where the wall breaks off
                        let ends = past < -fine || piece.outside && past > fine;
                        if find.probe.value(touch).abs() > fine
                            || !ends
                            || find.probe.value(sub(touch, scale(on, 10.0 * fine))).abs() > fine
                        {
                            continue;
                        }
                        least = least.min(left(size, far, taken(find, &mut rims, i, s, touch)));
                    }
                }
                full(far) * least / r
            };
            if i == 0 {
                places.push((0.0, look(self, 0.0)));
            }
            let mut wanted: Vec<f64> = lengths.iter().copied().filter(|t| *t > from && *t < to).collect();
            // a round wall holds it back the most where it is nearest, and only a little beside that no more
            for one in &across {
                let far = |t: f64| match one {
                    Across::Wall(_, wall) => wall.look(there(t).0).0.abs(),
                    Across::Any(s) => self.value(s, there(t).0).abs(),
                };
                if straight && matches!(one, Across::Wall(_, wall) if wall.is_flat()) {
                    continue;
                }
                const PARTS: usize = 16;
                let t = |i: usize| from + (to - from) * i as f64 / PARTS as f64;
                let all: Vec<f64> = (0..=PARTS).map(|i| far(t(i))).collect();
                let least = (1..PARTS).filter(|i| all[*i] < all[i - 1] && all[*i] <= all[i + 1]);
                wanted.extend(least.map(|i| smallest(t(i - 1), t(i + 1), &far)));
            }
            wanted.sort_by(f64::total_cmp);
            wanted.dedup_by(|a, b| *a - *b <= 1e-6 * want.size);
            wanted.retain(|t| *t < to - 1e-6 * want.size);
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
        for (t, size) in corners {
            let fine = 1e-6 * want.size;
            let i = places.partition_point(|p| p.0 < t - fine);
            match places.get_mut(i).filter(|p| p.0 <= t + fine) {
                Some(place) => place.1 = place.1.min(size),
                None => places.insert(i, (t, size.min(want.size))),
            }
        }
        if want.held && !piece.closed {
            for (which, i) in [(0, 0), (1, places.len() - 1)] {
                let far = along(there(places[i].0).1);
                let by = ball(far) / full(far);
                places[i].1 = self.on_third(piece, which, places[i].1 * by, want.flat, real) / by;
            }
        }
        // it grows no faster than this along the edge, or it would show as a step
        let steep = (0.4 / widest).min(STEEP);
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
        level_out(&mut places, want.size, piece.closed);
        // on a short edge it has one size, rather than one that changes in view
        let least = places.iter().fold(f64::INFINITY, |a, p| a.min(p.1));
        if whole < SHORT * want.size && least >= 0.5 * want.size {
            places.iter_mut().for_each(|p| p.1 = least);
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
                piece.steep = steep;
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
    // what a round leaves of an outside edge is only the side of the ball between the two walls: behind that may be a hole
    let [a, b] = ways.map(|w| dot(w, out));
    let square = dot(ways[0], ways[1]);
    if piece.outside && (a - square * b).min(b - square * a) < -1e-6 {
        return None;
    }
    // the last step can end a hair below 0
    let r = r.max(0.0);
    Some((r / much, add(c, scale(out, r)), out))
}

/// How large the ball at a place on the edge can be, no more than `most`, before the place where it touches one of the two walls comes to
/// another face, and that place and which way it goes on from there.
fn wall_ends(
    piece: &Piece,
    i: usize,
    look: &dyn Fn(P3) -> (f64, P3),
    at: P3,
    ways: [P3; 2],
    most: f64,
) -> Option<(f64, P3, P3)> {
    let touch = |r: f64| piece.touch(i, at, ways, r);
    let (mut r, h) = (0.0, 1e-3 * most);
    let exact = 1e-9 * piece.far;
    for _ in 0..12 {
        let p = touch(r);
        let (v, n) = look(p);
        // which way it goes on the wall when the ball grows
        let on = scale(sub(touch(r + h), p), 1.0 / h);
        if v.abs() <= exact {
            let along = unit(cross(ways[0], ways[1]));
            // a border that leans no more than a bevel may grow is held to exactly
            let lean = dot(along, unit(n)).abs();
            let much = ((ACROSS - lean) / (ACROSS - STEEP)).clamp(0.0, 1.0);
            return (r > 0.0 && much > 0.0 && r < most * much).then(|| (r / much, p, unit(on)));
        }
        let slope = dot(on, n);
        if slope.abs() <= 1e-6 {
            return None;
        }
        r -= v / slope;
        if !(0.0..=8.0 * most).contains(&r) {
            return None;
        }
    }
    None
}

/// Where three faces meet, found from a place near that.
fn corner_of(looks: [&dyn Fn(P3) -> (f64, P3); 3], mut p: P3, exact: f64) -> Option<P3> {
    for _ in 0..12 {
        let by = meet(looks.map(|look| {
            let (v, n) = look(p);
            (n, v)
        }))?;
        p = sub(p, by);
        if long(by) <= exact {
            return Some(p);
        }
    }
    None
}

/// The bevels that steps before this one made.
fn made_before(mut shape: &Arc<Shape>) -> Vec<Beside> {
    let mut all = vec![];
    while let ShapeKind::Joined { a, b, .. } = &shape.kind {
        for one in b {
            if let ShapeKind::Bevel(bevel) = &one.kind {
                all.push(Beside {
                    line: bevel.stops.iter().map(|s| s.at).collect(),
                    closed: bevel.ends.is_none(),
                    walls: bevel.walls,
                    sizes: Some(bevel.stops.iter().map(|s| s.size).collect()),
                });
            }
        }
        shape = a;
    }
    all
}

impl Beside {
    /// How large it is at a place, if its edge goes through there.
    fn size_at(&self, p: P3, fine: f64) -> Option<Option<f64>> {
        if self.walls.iter().any(|w| w.look(p).0.abs() > fine) {
            return None;
        }
        let n = self.line.len();
        let many = if self.closed { n } else { n - 1 };
        let mut best = (f64::INFINITY, 0.0);
        for i in 0..many {
            let k = (i + 1) % n;
            let (a, e) = (self.line[i], sub(self.line[k], self.line[i]));
            let on = (dot(sub(p, a), e) / dot(e, e).max(1e-300)).clamp(0.0, 1.0);
            let off = long(sub(p, add(a, scale(e, on))));
            if off < best.0 {
                let size = self.sizes.as_ref().map_or(0.0, |s| s[i] + (s[k] - s[i]) * on);
                best = (off, size);
            }
        }
        // straight pieces lie a little beside a bent edge
        let room = if self.walls.iter().all(Wall::is_flat) {
            fine
        } else {
            100.0 * fine
        };
        (best.0 <= room).then(|| self.sizes.as_ref().map(|_| best.1))
    }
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

/// Where something is the smallest between two places.
fn smallest(mut a: f64, mut b: f64, of: &dyn Fn(f64) -> f64) -> f64 {
    for _ in 0..40 {
        let [x, y] = [a + (b - a) / 3.0, b - (b - a) / 3.0];
        if of(x) < of(y) { b = y } else { a = x }
    }
    0.5 * (a + b)
}

/// Where things that lie close to each other hold it back, as a row of holes does, it has one size along all of them: growing again after
/// each, its border would be wavy. At an end that is near it doesn't grow again either.
fn level_out(places: &mut Vec<(f64, f64)>, size: f64, closed: bool) {
    let whole = places[places.len() - 1].0;
    // a closed one begins where it is smallest, so that nothing goes on over its ends
    let first = match closed {
        true => (1..places.len()).fold(0, |a, i| if places[i].1 < places[a].1 { i } else { a }),
        false => 0,
    };
    if first > 0 {
        places.pop();
        places.rotate_left(first);
        let many = places.len() - first;
        places[many..].iter_mut().for_each(|p| p.0 += whole);
        places.push((places[0].0 + whole, places[0].1));
    }
    let n = places.len();
    let fine = 1e-6 * size;
    for _ in 0..n {
        // from where to where it is as small as nowhere beside that
        let mut lows: Vec<[usize; 2]> = vec![];
        let (mut a, mut falls) = (0, true);
        for i in 1..=n {
            let more = if i < n {
                places[i].1 - places[a].1
            } else {
                f64::INFINITY
            };
            if more.abs() > fine {
                if falls && more > 0.0 && is_held(places[a].1, size) {
                    lows.push([a, i - 1]);
                }
                (a, falls) = (i, more < 0.0);
            }
        }
        let mut pairs: Vec<[usize; 2]> = lows.windows(2).map(|w| [w[0][1], w[1][0]]).collect();
        if let (false, Some([a, _]), Some([_, b])) = (closed, lows.first(), lows.last()) {
            pairs.extend([[0, *a], [*b, n - 1]]);
        }
        let mut changes = false;
        for [a, b] in pairs {
            let (from, to) = (places[a], places[b]);
            let between = &mut places[a..=b];
            let most = between.iter().fold(0.0, |m: f64, p| m.max(p.1));
            let least = from.1.min(to.1);
            if to.0 - from.0 > SHORT * size || least < 0.5 * most {
                continue;
            }
            // an end is no low place itself
            let is_low = |i: usize| lows.iter().any(|l| l.contains(&i));
            let [x, y] = [
                if is_low(a) { from.1 } else { least },
                if is_low(b) { to.1 } else { least },
            ];
            for p in between {
                let even = x + (y - x) * (p.0 - from.0) / (to.0 - from.0).max(1e-300);
                if p.1 > even + fine {
                    (p.1, changes) = (even, true);
                }
            }
        }
        if !changes {
            break;
        }
    }
    if first > 0 {
        places.pop();
        let many = places.len() - first;
        places[many..].iter_mut().for_each(|p| p.0 -= whole);
        places.rotate_right(first);
        places.push((whole, places[0].1));
    }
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
