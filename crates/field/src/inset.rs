// SPDX-License-Identifier: GPL-3.0-or-later
//! The lines around a face, moved into it or away from it, as far as they can go before they cross.

use crate::handles::{Rim, RimSide, Rims};

type P2 = [f64; 2];

/// A side that turns less than this from the one before goes on with it.
const STRAIGHT: f64 = 1e-3;
/// How often the farthest width is halved.
const HALVES: usize = 26;

impl Rims {
    /// Each side moved by what `by` says, above 0 into the face. Where lines would cross, all of them stop before that: the number is the
    /// share of the way they went. Corners are kept, so it is as wide everywhere. None for a hole that is closed then.
    pub fn moved(&self, by: &dyn Fn(&Rim, &RimSide) -> f64) -> (Vec<Option<Rim>>, f64) {
        let by: Vec<Vec<f64>> = self
            .all
            .iter()
            .map(|rim| rim.sides.iter().map(|side| by(rim, side)).collect())
            .collect();
        let try_it = |share: f64| -> Option<Vec<Option<Rim>>> {
            let each = self.all.iter().zip(&by).enumerate();
            each.map(|(i, (rim, by))| {
                let moved = rim.moved(by, share);
                match &moved {
                    Some(made) if self.has_room(i, made, by, share) => Some(moved),
                    None if rim.is_hole && by.iter().all(|by| *by <= 0.0) => Some(None),
                    _ => None,
                }
            })
            .collect()
        };
        if let Some(all) = try_it(1.0) {
            return (all, 1.0);
        }
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..HALVES {
            let half = 0.5 * (low + high);
            if try_it(half).is_some() {
                low = half
            } else {
                high = half
            }
        }
        let share = 0.999 * low;
        let all = try_it(share).unwrap_or_else(|| self.all.iter().cloned().map(Some).collect());
        (all, share)
    }

    /// Whether what was moved in is still as far from every line as it was moved.
    fn has_room(&self, which: usize, made: &Rim, by: &[f64], share: f64) -> bool {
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
                        None => rim.lines().all(|(a, b)| from_line(c, a, b) >= r + need),
                    });
        }
        // one that grows somewhere else may leave the face there
        let grows = by.iter().any(|by| *by < 0.0);
        let n = made.points.len();
        (0..n).all(|i| {
            let (a, b) = (made.points[i], made.points[(i + 1) % n]);
            [0.0, 0.25, 0.5, 0.75].iter().all(|s| {
                let q = [0, 1].map(|k| a[k] + s * (b[k] - a[k]));
                let inside = grows || self.all.iter().filter(|rim| rim.has(q)).count() % 2 == 1;
                inside
                    && self
                        .all
                        .iter()
                        .all(|rim| rim.is_off(q, need, |k| !std::ptr::eq(rim, of) || by[k] == wide))
            })
        })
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
        let crosses = |(a, b): &(P2, P2)| {
            (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        };
        self.lines().filter(crosses).count() % 2 == 1
    }

    /// Whether a place is this far from all those of its sides that count.
    fn is_off(&self, q: P2, need: f64, counts: impl Fn(usize) -> bool) -> bool {
        if let Some((c, r)) = self.circle {
            return (far(c, q) - r).abs() >= need;
        }
        self.lines()
            .enumerate()
            .filter(|(k, _)| counts(*k))
            .all(|(_, (a, b))| from_line(q, a, b) >= need)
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
                ..self.clone()
            });
        }
        let same = by.iter().all(|b| *b == by[0]);
        let corner = match self.corner > 0.0 && same {
            true => (self.corner - first).max(0.0),
            false => self.corner,
        };
        let mut line = Line {
            at: self.points.clone(),
            ways: self.lines().map(|(a, b)| way(a, b)).collect(),
            by: by.iter().map(|by| side * by).collect(),
            which: (0..by.len()).collect(),
        };
        line.go()?;
        Some(Rim {
            sides: line.which.iter().map(|i| self.sides[*i].clone()).collect(),
            points: line.at,
            corner,
            is_hole: self.is_hole,
            circle: None,
        })
    }
}

/// A closed line on its way in. Each side keeps its direction.
struct Line {
    at: Vec<P2>,
    ways: Vec<P2>,
    by: Vec<f64>,
    which: Vec<usize>,
}

impl Line {
    /// All the way. A side that gets as short as nothing is left out from there on. None when the whole line does.
    fn go(&mut self) -> Option<()> {
        let mut left = 1.0;
        loop {
            let n = self.at.len();
            if n < 3 {
                return None;
            }
            let speeds: Vec<P2> = (0..n).map(|i| self.speed(i)).collect::<Option<_>>()?;
            let ends = (0..n).filter_map(|i| {
                let k = (i + 1) % n;
                let on = |v: [P2; 2]| (0..2).map(|j| (v[1][j] - v[0][j]) * self.ways[i][j]).sum::<f64>();
                let grows = on([speeds[i], speeds[k]]);
                (grows < 0.0).then(|| ((on([self.at[i], self.at[k]]) / -grows).max(0.0), i))
            });
            let next = ends.min_by(|a, b| a.0.total_cmp(&b.0)).filter(|(at, _)| *at < left);
            let go = next.map_or(left, |(at, _)| at);
            for (p, v) in self.at.iter_mut().zip(&speeds) {
                *p = [0, 1].map(|k| p[k] + go * v[k]);
            }
            let Some((_, gone)) = next else { return Some(()) };
            left -= go;
            // the next side begins where this one did
            let k = (gone + 1) % n;
            self.at[k] = self.at[gone];
            self.at.remove(gone);
            self.ways.remove(gone);
            self.by.remove(gone);
            self.which.remove(gone);
        }
    }

    /// How a corner goes, so that both its sides go as far as they should. None between two that come towards each other.
    fn speed(&self, i: usize) -> Option<P2> {
        let n = self.at.len();
        let before = (i + n - 1) % n;
        let [a, b] = [before, i].map(|i| [-self.ways[i][1], self.ways[i][0]]);
        let (x, y) = (self.by[before], self.by[i]);
        let (turn, along) = (a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1]);
        if turn.abs() < STRAIGHT {
            return (along > 0.0).then(|| [0, 1].map(|k| 0.5 * (x * a[k] + y * b[k])));
        }
        Some([(x * b[1] - y * a[1]) / turn, (y * a[0] - x * b[0]) / turn])
    }
}

fn way(a: P2, b: P2) -> P2 {
    let to = [b[0] - a[0], b[1] - a[1]];
    let long = libm::hypot(to[0], to[1]);
    to.map(|x| x / long)
}

fn far(a: P2, b: P2) -> f64 {
    libm::hypot(a[0] - b[0], a[1] - b[1])
}

fn from_line(p: P2, a: P2, b: P2) -> f64 {
    let to = [b[0] - a[0], b[1] - a[1]];
    let on = ((p[0] - a[0]) * to[0] + (p[1] - a[1]) * to[1]) / (to[0] * to[0] + to[1] * to[1]).max(1e-300);
    let on = on.clamp(0.0, 1.0);
    far(p, [a[0] + on * to[0], a[1] + on * to[1]])
}
