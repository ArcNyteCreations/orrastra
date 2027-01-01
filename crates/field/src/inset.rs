// SPDX-License-Identifier: GPL-3.0-or-later
//! The lines around a face, moved into it or away from it, as far as they can go before they cross.

use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::handles::{Rim, RimSide, Rims};
use crate::shape::Spot;

type P2 = [f64; 2];

/// A side that turns less than this from the one before goes on with it.
const STRAIGHT: f64 = 1e-3;
/// So exactly the farthest width is looked for.
const NEAR: f64 = 1e-6;

impl Rims {
    pub fn new(at: Spot, all: Vec<Rim>) -> Rims {
        // nothing is known yet
        let stops = Arc::new(Mutex::new([0.0, f64::INFINITY]));
        Rims {
            at,
            all,
            stops,
            moves: Arc::default(),
            told: Arc::default(),
        }
    }

    /// Something about these lines and the shape they are of, worked out only the first time: while one is dragged out of the face, it is
    /// asked for each picture.
    pub fn once(&self, what: [u64; 4], work: impl FnOnce() -> Option<Vec<f64>>) -> Option<Arc<[f64]>> {
        const KEPT: usize = 10_000;
        let known = || self.told.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(told) = known().get(&what) {
            return told.clone();
        }
        let told = work().map(Arc::<[f64]>::from);
        let mut all = known();
        if all.len() >= KEPT {
            all.clear();
        }
        all.insert(what, told.clone());
        told
    }

    /// Each side moved by what `by` says, above 0 into the face. Where lines would cross, all of them stop before that: the number is the
    /// share of the way they went. Corners are kept, so it is as wide everywhere. None for a hole that is closed then.
    pub fn moved(&self, by: &dyn Fn(&Rim, &RimSide) -> f64) -> (Arc<Vec<Option<Rim>>>, f64) {
        let by: Vec<Vec<f64>> = self
            .all
            .iter()
            .map(|rim| rim.sides.iter().map(|side| by(rim, side)).collect())
            .collect();
        const KEPT: usize = 4;
        let known = || self.moves.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, made)) = known().iter().find(|(asked, _)| *asked == by) {
            return made.clone();
        }
        let (lines, share) = self.moves_by(&by);
        let made = (Arc::new(lines), share);
        let mut all = known();
        if all.len() >= KEPT {
            all.remove(0);
        }
        all.push((by, made.clone()));
        made
    }

    fn moves_by(&self, by: &[Vec<f64>]) -> (Vec<Option<Rim>>, f64) {
        let near = OnceCell::new();
        let try_it = |share: f64| -> Option<Vec<Option<Rim>>> {
            let each = self.all.iter().zip(by).enumerate();
            each.map(|(i, (rim, by))| {
                let moved = rim.moved(by, share);
                match &moved {
                    Some(made) if self.has_room(i, made, by, share, &near) => Some(moved),
                    None if rim.is_hole && by.iter().all(|by| *by <= 0.0) => Some(None),
                    _ => None,
                }
            })
            .collect()
        };
        if let Some(all) = try_it(1.0) {
            return (all, 1.0);
        }
        let wide = by.iter().flatten().copied().fold(0.0, f64::max).max(1e-300);
        // Most often they cross where they did the last time, and that is soon seen. What comes of it must not hang on what was
        // asked before, so the way there is the same.
        let known = *self.stops.lock().unwrap_or_else(PoisonError::into_inner);
        let [fits, crosses] = known.map(|x| x / wide);
        let holds = crosses < 1.0 && try_it(fits).is_some() && try_it(crosses).is_none();
        let (mut low, mut high) = (0.0, 1.0);
        while high - low > NEAR * high && high > 1e-9 {
            let half = 0.5 * (low + high);
            let goes = match holds {
                true if half <= fits => true,
                true if half >= crosses => false,
                _ => try_it(half).is_some(),
            };
            if goes { low = half } else { high = half }
        }
        *self.stops.lock().unwrap_or_else(PoisonError::into_inner) = [low * wide, high * wide];
        let share = 0.999 * low;
        let all = try_it(share).unwrap_or_else(|| self.all.iter().cloned().map(Some).collect());
        (all, share)
    }

    /// Whether what was moved in is still as far from every line as it was moved.
    fn has_room(&self, which: usize, made: &Rim, by: &[f64], share: f64, near: &OnceCell<Near>) -> bool {
        let of = &self.all[which];
        // those that are moved apart from the rest are somebody else's care
        let wide = by.iter().copied().fold(0.0, f64::max);
        let need = 0.999 * share * wide;
        if wide <= 0.0 {
            return true;
        }
        if let Some((c, r)) = made.circle {
            return !of.is_hole
                || self
                    .all
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| *k != which)
                    .all(|(_, rim)| match rim.circle {
                        Some((d, s)) if rim.is_hole => far(c, d) >= r + s + need,
                        Some((d, s)) => s - far(c, d) >= r + need || far(c, d) >= r + s,
                        None => rim.lines().all(|(a, b)| is_past_line(c, a, b, r + need)),
                    });
        }
        // one that grows somewhere else may leave the face there
        let grows = by.iter().any(|by| *by < 0.0);
        let near = near.get_or_init(|| Near::of(&self.all));
        let n = made.points.len();
        (0..n).all(|i| {
            let (a, b) = (made.points[i], made.points[(i + 1) % n]);
            // a round hole can stand in the middle of a side
            let meets = |(c, r): &(P2, f64)| {
                let near = (0..2).all(|k| {
                    c[k] + SURELY * (r + need) > a[k].min(b[k]) && c[k] - SURELY * (r + need) < a[k].max(b[k])
                });
                near && far(*c, a) >= *r && from_line(*c, a, b) < r + need
            };
            if near.circles.iter().any(meets) {
                return false;
            }
            // the bits of a round line are so short that each of its points stands for one
            let some = if far(a, b) > near.cell {
                &[0.0, 0.25, 0.5, 0.75][..]
            } else {
                &[0.0]
            };
            some.iter().all(|s| {
                let q = [0, 1].map(|k| a[k] + s * (b[k] - a[k]));
                (grows || near.is_in(q)) && near.is_off(q, need, |rim, k| rim != which || by[k] == wide)
            })
        })
    }
}

/// More than any rounding, for what is only looked at to be quick.
const SURELY: f64 = 1.0 + 1e-9;

/// All lines around a face, each found from the places near it: a round line has hundreds of bits.
struct Near {
    /// Which line of which rim, and its ends.
    lines: Vec<(usize, usize, P2, P2)>,
    circles: Vec<(P2, f64)>,
    low: P2,
    cell: f64,
    many: [usize; 2],
    /// By cell.
    cells: Vec<Vec<u32>>,
    /// Those that are as high as each row of cells.
    rows: Vec<Vec<u32>>,
}

impl Near {
    fn of(all: &[Rim]) -> Near {
        let straight = all.iter().enumerate().filter(|(_, rim)| rim.circle.is_none());
        let lines = straight.flat_map(|(i, rim)| rim.lines().enumerate().map(move |(k, (a, b))| (i, k, a, b)));
        let lines: Vec<_> = lines.collect();
        let most = |of: fn(f64, f64) -> f64, from| {
            lines.iter().fold([from; 2], |most: P2, (_, _, a, _)| {
                [of(most[0], a[0]), of(most[1], a[1])]
            })
        };
        let (low, high) = (most(f64::min, f64::MAX), most(f64::max, f64::MIN));
        let size = [0, 1].map(|k| (high[k] - low[k]).max(0.0));
        let cell = (size[0].max(size[1]) / (lines.len() as f64).sqrt().ceil().max(1.0)).max(1e-300);
        let many = size.map(|s| (s / cell) as usize + 1);
        let mut near = Near {
            circles: all.iter().filter_map(|rim| rim.circle).collect(),
            low,
            cell,
            many,
            cells: vec![vec![]; many[0] * many[1]],
            rows: vec![vec![]; many[1]],
            lines,
        };
        for i in 0..near.lines.len() {
            let (_, _, a, b) = near.lines[i];
            let [x, y] = [0, 1].map(|k| near.cells_between(k, a[k].min(b[k]), a[k].max(b[k])));
            for row in y {
                near.rows[row].push(i as u32);
                for column in x.clone() {
                    near.cells[row * many[0] + column].push(i as u32);
                }
            }
        }
        near
    }

    /// The columns or rows of cells between two places.
    fn cells_between(&self, axis: usize, low: f64, high: f64) -> std::ops::RangeInclusive<usize> {
        let at = |x: f64| (((x - self.low[axis]) / self.cell).max(0.0) as usize).min(self.many[axis] - 1);
        at(low)..=at(high)
    }

    /// Whether a place is in the face, and in none of its holes.
    fn is_in(&self, p: P2) -> bool {
        let round = self
            .circles
            .iter()
            .filter(|(c, r)| !is_past(*c, p, *r) && far(*c, p) < *r)
            .count();
        let crossed = self
            .cells_between(1, p[1], p[1])
            .flat_map(|row| &self.rows[row])
            .filter(|i| {
                let (_, _, a, b) = self.lines[**i as usize];
                crosses(p, a, b)
            });
        (round + crossed.count()) % 2 == 1
    }

    /// Whether a place is this far from all lines that count.
    fn is_off(&self, q: P2, need: f64, counts: impl Fn(usize, usize) -> bool) -> bool {
        let [x, y] = [0, 1].map(|k| self.cells_between(k, q[k] - need, q[k] + need));
        let off = |(c, r): &(P2, f64)| is_past(*c, q, SURELY * (r + need)) || (far(*c, q) - r).abs() >= need;
        self.circles.iter().all(off)
            && y.flat_map(|row| {
                x.clone()
                    .flat_map(move |column| &self.cells[row * self.many[0] + column])
            })
            .map(|i| self.lines[*i as usize])
            .all(|(rim, k, a, b)| !counts(rim, k) || is_past_line(q, a, b, need))
    }
}

impl Rim {
    fn lines(&self) -> impl Iterator<Item = (P2, P2)> {
        let n = self.points.len();
        (0..n).map(move |i| (self.points[i], self.points[(i + 1) % n]))
    }

    /// Whether a place is inside the line.
    pub fn has(&self, p: P2) -> bool {
        if let Some((c, r)) = self.circle {
            return far(c, p) < r;
        }
        self.lines().filter(|(a, b)| crosses(p, *a, *b)).count() % 2 == 1
    }

    /// `by` has the way of each side into the face. None when nothing is left.
    fn moved(&self, by: &[f64], share: f64) -> Option<Rim> {
        let side = if self.is_hole { -share } else { share };
        let first = side * by.first()?;
        if let Some((center, radius)) = self.circle {
            let r = radius - first;
            let to = |p: &P2| [0, 1].map(|k| center[k] + (p[k] - center[k]) * r / radius);
            return (r > 1e-9 * radius).then(|| Rim {
                points: self.points.iter().map(to).collect(),
                circle: Some((center, r)),
                sides: self.sides.clone(),
                ..*self
            });
        }
        let same = by.iter().all(|b| *b == by[0]);
        let corner = match self.corner > 0.0 && same {
            true => (self.corner - first).max(0.0),
            false => self.corner,
        };
        let line = Line::new(self, by.iter().map(|by| side * by).collect()).go()?;
        Some(Rim {
            sides: line.iter().map(|(i, _)| self.sides[*i].clone()).collect(),
            points: line.iter().map(|(_, p)| *p).collect(),
            corner,
            is_hole: self.is_hole,
            circle: None,
        })
    }
}

/// A closed line on its way in. Each side keeps its direction, and its corners go straight until a side beside them is gone.
struct Line {
    /// Where each corner was when it last turned, when that was, and how it goes since.
    at: Vec<P2>,
    since: Vec<f64>,
    speeds: Vec<P2>,
    ways: Vec<P2>,
    by: Vec<f64>,
    /// Those that are left beside each.
    before: Vec<usize>,
    after: Vec<usize>,
    /// Goes up with each change of the side that begins there.
    turns: Vec<u32>,
    left: usize,
}

/// A side gets as short as nothing. Of several the soonest counts most, then the first.
#[derive(PartialEq)]
struct Gone {
    when: f64,
    side: usize,
    turns: u32,
}

impl Eq for Gone {}

impl PartialOrd for Gone {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Gone {
    fn cmp(&self, other: &Self) -> Ordering {
        other.when.total_cmp(&self.when).then(other.side.cmp(&self.side))
    }
}

impl Line {
    fn new(rim: &Rim, by: Vec<f64>) -> Line {
        let n = by.len();
        Line {
            at: rim.points.clone(),
            since: vec![0.0; n],
            speeds: vec![[0.0; 2]; n],
            ways: rim.lines().map(|(a, b)| way(a, b)).collect(),
            by,
            before: (0..n).map(|i| (i + n - 1) % n).collect(),
            after: (0..n).map(|i| (i + 1) % n).collect(),
            turns: vec![0; n],
            left: n,
        }
    }

    /// All the way: its corners, each with the side that begins there. A side that gets as short as nothing is left out from there on.
    /// None when the whole line does.
    fn go(mut self) -> Option<Vec<(usize, P2)>> {
        for i in 0..self.at.len() {
            self.speeds[i] = self.speed(i)?;
        }
        let mut soon: BinaryHeap<Gone> = (0..self.at.len()).filter_map(|i| self.ends(i, 0.0)).collect();
        while let Some(Gone { when, side, turns }) = soon.pop() {
            if turns != self.turns[side] {
                continue;
            }
            self.left -= 1;
            if self.left < 3 {
                return None;
            }
            // the next side begins where this one did
            let (before, after) = (self.before[side], self.after[side]);
            (self.at[after], self.since[after]) = (self.place(side, when), when);
            (self.after[before], self.before[after]) = (after, before);
            self.turns[side] += 1;
            self.speeds[after] = self.speed(after)?;
            for side in [before, after] {
                self.turns[side] += 1;
                soon.extend(self.ends(side, when));
            }
        }
        let first =
            (0..self.at.len()).find(|i| self.after[self.before[*i]] == *i && self.before[self.after[*i]] == *i)?;
        let all = std::iter::successors(Some(first), |i| Some(self.after[*i]).filter(|i| *i != first));
        Some(all.map(|i| (i, self.place(i, 1.0))).collect())
    }

    fn place(&self, i: usize, when: f64) -> P2 {
        [0, 1].map(|k| self.at[i][k] + (when - self.since[i]) * self.speeds[i][k])
    }

    /// When a side will be gone, if that is before the end of the way.
    fn ends(&self, i: usize, now: f64) -> Option<Gone> {
        let k = self.after[i];
        let on = |a: P2, b: P2| (0..2).map(|j| (b[j] - a[j]) * self.ways[i][j]).sum::<f64>();
        let grows = on(self.speeds[i], self.speeds[k]);
        let long = on(self.place(i, now), self.place(k, now));
        let when = now + (long / -grows).max(0.0);
        (grows < 0.0 && when < 1.0).then(|| Gone {
            when,
            side: i,
            turns: self.turns[i],
        })
    }

    /// How a corner goes, so that both its sides go as far as they should. None between two that come towards each other.
    fn speed(&self, i: usize) -> Option<P2> {
        let before = self.before[i];
        let [a, b] = [before, i].map(|i| [-self.ways[i][1], self.ways[i][0]]);
        let (x, y) = (self.by[before], self.by[i]);
        let (turn, along) = (a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1]);
        if turn.abs() < STRAIGHT {
            return (along > 0.0).then(|| [0, 1].map(|k| 0.5 * (x * a[k] + y * b[k])));
        }
        Some([(x * b[1] - y * a[1]) / turn, (y * a[0] - x * b[0]) / turn])
    }
}

/// Whether a line goes by on the right of a place, at its height.
fn crosses(p: P2, a: P2, b: P2) -> bool {
    (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
}

fn way(a: P2, b: P2) -> P2 {
    let to = [b[0] - a[0], b[1] - a[1]];
    let long = libm::hypot(to[0], to[1]);
    to.map(|x| x / long)
}

fn far(a: P2, b: P2) -> f64 {
    libm::hypot(a[0] - b[0], a[1] - b[1])
}

/// Whether two places are farther apart than this along X or Y alone. Quick, for the many that are.
fn is_past(a: P2, b: P2, by: f64) -> bool {
    (a[0] - b[0]).abs() > by || (a[1] - b[1]).abs() > by
}

/// Whether a place is this far from a line, without a root: it is asked for thousands of lines around each of thousands of places.
fn is_past_line(p: P2, a: P2, b: P2, by: f64) -> bool {
    let (to, from) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let long = to[0] * to[0] + to[1] * to[1];
    let on = from[0] * to[0] + from[1] * to[1];
    let square = match on {
        _ if on <= 0.0 => from[0] * from[0] + from[1] * from[1],
        _ if on >= long => (p[0] - b[0]).powi(2) + (p[1] - b[1]).powi(2),
        _ => (from[0] * to[1] - from[1] * to[0]).powi(2) / long,
    };
    square >= by * by
}

fn from_line(p: P2, a: P2, b: P2) -> f64 {
    let to = [b[0] - a[0], b[1] - a[1]];
    let on = ((p[0] - a[0]) * to[0] + (p[1] - a[1]) * to[1]) / (to[0] * to[0] + to[1] * to[1]).max(1e-300);
    let on = on.clamp(0.0, 1.0);
    far(p, [a[0] + on * to[0], a[1] + on * to[1]])
}
