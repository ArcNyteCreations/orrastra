// SPDX-License-Identifier: GPL-3.0-or-later
//! The middle line of what is carried along a curve, in parts of circles that run into each other.

use libm::sqrt;

use super::P3;

/// So far from its true line a wire may lie, in its radius. It goes along parts of circles, each running on from the one before as it does.
pub(super) const OFF: f64 = 0.015;

pub(super) fn plus(a: P3, b: P3, by: f64) -> P3 {
    std::array::from_fn(|k| a[k] + by * b[k])
}

pub(super) fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn long(a: P3) -> f64 {
    sqrt(dot(a, a))
}

pub(super) fn unit(a: P3) -> P3 {
    let by = long(a).max(1e-12);
    a.map(|x| x / by)
}

/// A line of straight parts and parts of circles.
pub(super) struct Wire {
    pub places: Vec<P3>,
    /// On the way to the next place.
    pub middles: Vec<P3>,
}

impl Wire {
    pub fn from(place: P3) -> Wire {
        Wire {
            places: vec![place],
            middles: vec![],
        }
    }

    pub fn straight(&mut self, to: P3) {
        let from = self.places[self.places.len() - 1];
        self.middles.push(plus(from, plus(to, from, -1.0), 0.5));
        self.places.push(to);
    }

    /// On in a part of a circle that starts toward `corner`, which is as far from both its ends.
    pub fn bend(&mut self, corner: P3, to: P3) {
        let from = self.places[self.places.len() - 1];
        let half = plus(from, plus(to, from, -1.0), 0.5);
        let cos = 0.5 * long(plus(to, from, -1.0)) / long(plus(corner, from, -1.0)).max(1e-300);
        self.middles
            .push(plus(half, plus(corner, half, -1.0), cos / (1.0 + cos)));
        self.places.push(to);
    }

    /// Along a curve, in as many parts as it takes to lie this near. `at` gives the place at a share of it, and which way it runs there.
    /// It begins with `first` even pieces, of two parts each. None when that takes more than `most`.
    pub fn along(at: impl Fn(f64) -> (P3, P3), first: usize, off: f64, most: usize) -> Option<Wire> {
        let mut made = Wire::from(at(0.0).0);
        // what is still to do, the next one last
        let mut todo: Vec<[f64; 2]> = (0..first)
            .rev()
            .map(|i| [i, i + 1].map(|i| i as f64 / first as f64))
            .collect();
        while let Some([from, to]) = todo.pop() {
            let middle = 0.5 * (from + to);
            let ([a, way], [b, next], [half, _]) = (
                <[P3; 2]>::from(at(from)),
                <[P3; 2]>::from(at(to)),
                <[P3; 2]>::from(at(middle)),
            );
            let chord = plus(b, a, -1.0);
            let fits = || {
                let (corners, joint) = bends([a, b], [way, next])?;
                let mut two = Wire::from(a);
                two.bend(corners[0], joint);
                two.bend(corners[1], b);
                // it is farthest off at the quarters and, where it leans to one side, in the middle
                let all = [0.25, 0.5, 0.75].map(|s| if s == 0.5 { half } else { at(from + s * (to - from)).0 });
                let near = all.iter().all(|p| two.misses(*p) < off);
                near.then_some(two)
            };
            let last = to - from < 1e-9 || long(chord) < 1e-3 * off;
            match if dot(way, next) > 0.3 || last { fits() } else { None } {
                Some(two) => {
                    made.middles.extend(&two.middles);
                    made.places.extend(&two.places[1..]);
                }
                None if last => made.straight(b),
                None => todo.extend([[middle, to], [from, middle]]),
            }
            if made.middles.len() + todo.len() > most {
                return None;
            }
        }
        Some(made)
    }

    /// How long each of its parts is.
    pub fn longs(&self) -> impl Iterator<Item = f64> {
        self.places.windows(2).zip(&self.middles).map(|(two, middle)| {
            let half = plus(two[0], plus(two[1], two[0], -1.0), 0.5);
            let chord = long(plus(two[1], two[0], -1.0));
            let turn = 2.0 * libm::atan2(2.0 * long(plus(*middle, half, -1.0)), chord);
            if turn > 1e-6 {
                chord * turn / libm::sin(turn)
            } else {
                chord
            }
        })
    }

    /// The same, but straight from place to place wherever it bends round a circle smaller than this. An outline that goes this far to
    /// the side would reach past the middle of it, and what lies there would be missing.
    pub fn with_room(self, goes: f64) -> Wire {
        const STEP: f64 = 0.15;
        let mut made = Wire::from(self.places[0]);
        for (two, middle) in self.places.windows(2).zip(&self.middles) {
            let along = plus(two[1], two[0], -1.0);
            let out = plus(*middle, plus(two[0], along, 0.5), -1.0);
            let (half, high) = (0.5 * long(along), long(out));
            let radius = 0.5 * (half * half + high * high) / high.max(1e-300);
            if radius >= goes || high < 1e-9 * half || half < 1e-300 {
                made.middles.push(*middle);
                made.places.push(two[1]);
                continue;
            }
            let (x, y) = (unit(out), unit(along));
            let (center, turn) = (plus(*middle, x, -radius), 2.0 * libm::atan2(high, half));
            let many = (2.0 * turn / STEP).ceil().max(1.0);
            for i in 1..many as usize {
                let (sin, cos) = libm::sincos(turn * (2.0 * i as f64 / many - 1.0));
                made.straight(plus(plus(center, x, radius * cos), y, radius * sin));
            }
            made.straight(two[1]);
        }
        made
    }

    /// How far a place is from the nearest of its circles, which it is beside.
    fn misses(&self, p: P3) -> f64 {
        let each = self.places.windows(2).zip(&self.middles).map(|(two, middle)| {
            let half = plus(two[0], plus(two[1], two[0], -1.0), 0.5);
            let (out, chord) = (plus(*middle, half, -1.0), 0.5 * long(plus(two[1], two[0], -1.0)));
            let high = long(out);
            let to = plus(p, *middle, -1.0);
            let y = dot(to, unit(plus(two[1], two[0], -1.0)));
            let x = if high > 1e-12 * chord { dot(to, unit(out)) } else { 0.0 };
            let z2 = (dot(to, to) - y * y - x * x).max(0.0);
            let round = 2.0 * high / (chord * chord + high * high);
            let (a, b) = (1.0 + round * x, round * y);
            if y.abs() > chord * 1.01 {
                return f64::INFINITY;
            }
            let off = match high > 1e-12 * chord {
                true => (2.0 * x + round * (x * x + y * y)) / (sqrt(a * a + b * b) + 1.0),
                false => 0.0,
            };
            sqrt(off * off + z2)
        });
        each.fold(f64::INFINITY, f64::min)
    }
}

/// Two parts of circles from one place to another that start and end this way and run into each other: the corner of each, and where they meet.
pub(super) fn bends([from, to]: [P3; 2], [way, next]: [P3; 2]) -> Option<([P3; 2], P3)> {
    let (chord, both) = (plus(to, from, -1.0), plus(way, next, 1.0));
    // corners as far from each other as both are from their ends
    let (square, on, far) = (2.0 * (1.0 - dot(way, next)), dot(chord, both), dot(chord, chord));
    let long = far / (on + sqrt(on * on + square * far));
    let corners = [plus(from, way, long), plus(to, next, -long)];
    (long > 0.0 && long.is_finite()).then(|| (corners, plus(corners[0], plus(corners[1], corners[0], -1.0), 0.5)))
}
