// SPDX-License-Identifier: GPL-3.0-or-later
//! A solid that goes through outlines one over the other, each with a place, a size and a turn of its own. Between two of them everything
//! changes smoothly and is worked out at each height, so there are no segments: a circle that only moves and grows is a true circle at every
//! height.

use crate::outline::{self, LinePoint, drawn, straight_line};

type P2 = [f64; 2];
type P3 = [f64; 3];

/// Flat below the first section and above the last.
#[derive(Clone, Debug, PartialEq)]
pub struct Loft {
    /// From low to high, two at least.
    pub sections: Vec<Section>,
    /// Whether the sides stand square to the first and to the last one. Else they begin as they go on, so two sections make a cone.
    pub square: [bool; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub form: SectionForm,
    /// The middle of the box around it.
    pub at: P3,
    /// Half the width and height of that box, before it is turned.
    pub half: P2,
    /// Radians round Z.
    pub turn: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SectionForm {
    Circle,
    Box,
    /// Any outline, of any size and in any place: only its form counts.
    Drawn(Vec<LinePoint>),
}

/// What goes smoothly from section to section: the middle, half the size and the turn.
const CHANNELS: usize = 5;
/// So much goes from one section to the next: the control points of a curve of the fifth degree, which meets the one after it with the same
/// slope and the same bend.
pub(crate) type Way = [f64; 6];

/// How a place in the box around an outline, and how big that is, become a distance.
#[derive(Debug)]
pub(crate) struct Around {
    pub form: SectionForm,
    /// Half of its own box, which the line has its middle in.
    pub half: P2,
    /// From the middle to the farthest point.
    far: f64,
}

#[derive(Debug)]
pub(crate) struct Floor {
    pub z: f64,
    pub tall: f64,
    pub ways: [Way; CHANNELS],
    /// From the form of this section, 0, to that of the next, 1.
    pub mix: Way,
    /// How much nearer the surface is than it looks at its height, at every fifth of the way. In between straight on.
    pub nearer: [f64; 6],
    /// The forms of both sections. One that goes on has the same number twice.
    pub forms: [usize; 2],
    /// How fast the value changes with the place in this floor, at most.
    pub slope: f64,
    /// The same for how far its outline looks at its height, without `nearer`.
    pub steep: f64,
}

/// A loft made ready to be measured.
#[derive(Debug)]
pub(crate) struct Lofted {
    pub floors: Vec<Floor>,
    pub forms: Vec<Around>,
    /// From the middle of a box of half 1 to the farthest point of any form in it.
    pub far: f64,
    /// Nearer than this, and inside, the distance is told as exactly as it can be. Beyond, by what is the least for all heights.
    pub exact: f64,
    pub least: f64,
    /// How fast it grows outside of its box with the distance to that, at least.
    pub grows: f64,
    bounds: [P3; 2],
}

/// A floor is looked at in so many pieces to find bounds, a multiple of five for `nearer`.
const PIECES: usize = 10;

impl Lofted {
    pub fn new(of: &Loft) -> Lofted {
        let mut all = of.sections.clone();
        all.sort_by(|a, b| a.at[2].total_cmp(&b.at[2]));
        all.dedup_by(|b, a| b.at[2] - a.at[2] <= 1e-12);
        if let [one] = &all[..] {
            let [x, y, z] = one.at;
            let at = [x, y, z + 1e-9];
            all.push(Section { at, ..one.clone() });
        }
        all.iter_mut().for_each(|s| s.half = s.half.map(|x| x.max(1e-9)));
        let mut forms: Vec<Around> = vec![];
        let of_section: Vec<usize> = all
            .iter()
            .map(|s| {
                let made = Around::new(&s.form);
                forms.iter().position(|f| f.form == made.form).unwrap_or_else(|| {
                    forms.push(made);
                    forms.len() - 1
                })
            })
            .collect();
        let heights: Vec<f64> = all.iter().map(|s| s.at[2]).collect();
        let ways: [Vec<Way>; CHANNELS] = std::array::from_fn(|c| {
            let values: Vec<f64> = all
                .iter()
                .map(|s| [s.at[0], s.at[1], s.half[0], s.half[1], s.turn][c])
                .collect();
            flow(&heights, &values, of.square)
        });
        let last = all.len() - 2;
        let floors = (0..=last).map(|i| {
            let forms = [of_section[i], of_section[i + 1]];
            // it has to stop changing where the next form comes in
            let free = [i == 0 && !of.square[0], i == last && !of.square[1]];
            Floor {
                z: heights[i],
                tall: heights[i + 1] - heights[i],
                ways: std::array::from_fn(|c| ways[c][i]),
                mix: match free {
                    _ if forms[0] == forms[1] => [0.0; 6],
                    [true, true] => [0.0, 0.2, 0.4, 0.6, 0.8, 1.0],
                    [true, false] => [0.0, 0.2, 0.5, 1.0, 1.0, 1.0],
                    [false, true] => [0.0, 0.0, 0.0, 0.5, 0.8, 1.0],
                    [false, false] => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                },
                nearer: [1.0; 6],
                forms,
                slope: 1.0,
                steep: 1.0,
            }
        });
        let floors: Vec<Floor> = floors.collect();
        let used = forms.iter().map(|f| f.far_in_box()).fold(0.0, f64::max);
        let mut made = Lofted {
            floors,
            forms,
            far: used,
            exact: 0.0,
            least: 1.0,
            grows: 1.0,
            bounds: [[0.0; 3]; 2],
        };
        for i in 0..made.floors.len() {
            made.floors[i].nearer = std::array::from_fn(|k| made.nearer_at(i, k as f64 / 5.0));
        }
        let nearer = made.floors.iter().flat_map(|f| f.nearer);
        made.least = nearer.fold(1.0, f64::min);
        made.exact = 0.5 * all.iter().map(|s| s.half[0].max(s.half[1])).fold(0.0, f64::max) * made.far;
        made.find_bounds();
        made
    }

    pub fn bounds(&self) -> [P3; 2] {
        self.bounds
    }

    /// The heights of the two ends.
    pub fn ends(&self) -> P2 {
        let top = &self.floors[self.floors.len() - 1];
        [self.floors[0].z, top.z + top.tall]
    }

    /// The middle of an end.
    pub fn end(&self, top: bool) -> P3 {
        let z = self.ends()[usize::from(top)];
        let floor = &self.floors[if top { self.floors.len() - 1 } else { 0 }];
        let [x, y] = [0, 1].map(|c| floor.ways[c][if top { 5 } else { 0 }]);
        [x, y, z]
    }

    /// How fast the value changes at most in what is no farther than `d` from a height. Past the ends it is no faster than the distance.
    pub fn slope(&self, z: f64, d: f64) -> f64 {
        let near = self.floors.iter().filter(|f| f.z - d <= z && z <= f.z + f.tall + d);
        near.map(|f| f.slope).fold(1.0, f64::max)
    }

    pub fn value(&self, p: P3) -> f64 {
        let [low, high] = self.ends();
        let (side, end) = (self.wall(p), (low - p[2]).max(p[2] - high));
        side.max(0.0).hypot(end.max(0.0)) + side.max(end).min(0.0)
    }

    /// How far a place is from the sides, which go straight on beyond both ends.
    pub fn wall(&self, [x, y, z]: P3) -> f64 {
        let after = self.floors.partition_point(|f| f.z <= z);
        let floor = &self.floors[after.max(1) - 1];
        let t = ((z - floor.z) / floor.tall).clamp(0.0, 1.0);
        let far = self.level(floor, [x, y], t);
        let (k, on) = ((5.0 * t).min(4.0).floor(), 5.0 * t);
        let [a, b] = [0, 1].map(|n| floor.nearer[k as usize + n]);
        far.min(self.exact) * (a + (b - a) * (on - k)) + (far - self.exact).max(0.0) * self.least
    }

    /// How far a place is from the outline at its height.
    fn level(&self, floor: &Floor, [x, y]: P2, t: f64) -> f64 {
        let [cx, cy, w, h, turn] = floor.ways.map(|way| at(&way, t));
        let (sin, cos) = libm::sincos(turn);
        let (x, y) = (x - cx, y - cy);
        let (q, half) = ([cos * x + sin * y, cos * y - sin * x], [w, h]);
        // All of it lies in this circle. Farther out it is the way to the circle, and the distance from there
        let (out, around) = (q[0].hypot(q[1]), self.far * w.max(h));
        let by = (around / out.max(1e-300)).min(1.0);
        let q = q.map(|x| x * by);
        let [a, b] = floor.forms.map(|i| &self.forms[i]);
        let mut far = a.value(q, half);
        if floor.forms[0] != floor.forms[1] {
            far += at(&floor.mix, t) * (b.value(q, half) - far);
        }
        if out > around {
            return far.max(0.0).hypot(out - around);
        }
        far
    }

    /// One over how fast that changes across the surface at this height where it does so the most, as both the place and the height change.
    fn nearer_at(&self, i: usize, t: f64) -> f64 {
        const H: f64 = 1e-5;
        let floor = &self.floors[i];
        let [cx, cy, w, h, turn] = floor.ways.map(|way| at(&way, t));
        let (sin, cos) = libm::sincos(turn);
        let small = H * w.min(h);
        let ahead = |p: P2| {
            let off = |k: usize, by: f64| {
                let mut p = p;
                p[k] += by;
                self.level(floor, p, t)
            };
            [0, 1].map(|k| 0.5 * (off(k, small) - off(k, -small)) / small)
        };
        let mut most = 1f64;
        let forms = &floor.forms[..if floor.forms[0] == floor.forms[1] { 1 } else { 2 }];
        for [x, y] in forms.iter().flat_map(|f| self.forms[*f].some()) {
            let (x, y) = (x * w, y * h);
            let mut p = [cx + cos * x - sin * y, cy + sin * x + cos * y];
            // onto the surface, which lies between both forms
            for _ in 0..3 {
                let (v, [u, v_]) = (self.level(floor, p, t), ahead(p));
                let by = v / (u * u + v_ * v_).max(0.01);
                p = [p[0] - by * u, p[1] - by * v_];
            }
            let [u, v] = ahead(p);
            let (low, high) = ((t - H).max(0.0), (t + H).min(1.0));
            let up = (self.level(floor, p, high) - self.level(floor, p, low)) / ((high - low) * floor.tall);
            most = most.max(libm::sqrt(u * u + v * v + up * up));
        }
        1.0 / most
    }

    /// The box, and how fast the value changes. No sample says that: each piece of a floor is bounded by the control points of what changes
    /// in it.
    fn find_bounds(&mut self) {
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        let (mut found, mut grows) = (vec![], 1f64);
        let round = self.forms.iter().all(|f| f.form == SectionForm::Circle);
        for floor in &self.floors {
            let (mut slope, mut steep) = (1f64, 1f64);
            let [_, _, w, h, _] = &floor.ways;
            let even_forms = floor.forms.map(|i| {
                let half = self.forms[i].half;
                (0..6).all(|k| (w[k] * half[1] - h[k] * half[0]).abs() <= 1e-12 * (w[k] * half[1]).abs())
            });
            let mixes = floor.forms[0] != floor.forms[1];
            for piece in 0..PIECES {
                let ends = [piece, piece + 1].map(|k| k as f64 / PIECES as f64);
                let tall = floor.tall / PIECES as f64;
                let parts = floor.ways.map(|way| part(&way, ends));
                let [cx, cy, w, h, turn] = parts.map(|way| range(&way));
                let [dx, dy, dw, dh, turns] = parts.map(|way| steepest(&way, tall));
                // the box
                let spread = (turn[1] - turn[0]).min(std::f64::consts::PI);
                for (k, c, [a, b]) in [(0, cx, [w[1], h[1]]), (1, cy, [h[1], w[1]])] {
                    let wide = |turn: f64| {
                        let (sin, cos) = libm::sincos(turn);
                        a * cos.abs() + b * sin.abs()
                    };
                    // at most half the square of the half more in between
                    let more = wide(turn[0]).max(wide(turn[1])) + a.hypot(b) * spread * spread / 8.0;
                    let reach = if round {
                        a.max(b).min(more)
                    } else {
                        more.min(a.hypot(b))
                    };
                    low[k] = low[k].min(c[0] - reach);
                    high[k] = high[k].max(c[1] + reach);
                }
                // how fast each form changes with the height where the place stays
                let (moves, sizes) = (dx.hypot(dy), dw.max(dh));
                let (around, widens) = (self.far * w[1].max(h[1]), self.far * sizes);
                let changes = [0, 1].map(|n| {
                    let form = &self.forms[floor.forms[n]];
                    if form.form == SectionForm::Box {
                        return [dw.hypot(dh), turns * w[1].hypot(h[1])];
                    }
                    let [a, b] = form.half;
                    let by = (dw / a).max(dh / b);
                    if even_forms[n] {
                        let goes = if form.form == SectionForm::Circle { 0.0 } else { turns };
                        return [by * form.far, goes * form.far * w[1] / a];
                    }
                    // Along the way it is squeezed most, only its size counts, as if it weren't squeezed. Along the other one the distance
                    // is told that much smaller
                    let [least, most] = [w[0] * b / (h[1] * a), w[1] * b / (h[0] * a)];
                    let told = most.min(1.0 / least).min(1.0);
                    [by * form.far + told * around * (dw / w[0] + dh / h[0]), turns * around]
                });
                let mut up = changes.map(|[size, turn]| size + turn).into_iter().fold(0.0, f64::max);
                if mixes {
                    let differ = self.differ(floor, 0.5 * (ends[0] + ends[1]), around);
                    let more = 0.5 * tall * (changes[0][0] + changes[1][0]);
                    up += steepest(&part(&floor.mix, ends), tall) * (differ + more);
                }
                let up = up + moves;
                // outside of the circle, where the way to it comes on top
                let beside = if round && even_forms == [true; 2] {
                    0.0
                } else {
                    up + widens
                };
                let out = moves + widens;
                let most = (1.0 + (up * up).max(beside * beside + out * out)).sqrt();
                let (k, on) = (piece * 5 / PIECES, piece as f64 * 5.0 / PIECES as f64);
                let [a, b] = [0, 1].map(|n| floor.nearer[k + n]);
                let nearer = [on, on + 5.0 / PIECES as f64].map(|on| a + (b - a) * (on - k as f64));
                let bends = (b - a).abs() * 5.0 / floor.tall;
                let deep = self.exact.max(w[1].min(h[1]));
                steep = steep.max(most);
                slope = slope.max(most * nearer[0].max(nearer[1]) + bends * deep);
                if !(round && even_forms == [true; 2]) {
                    // beside an outline that is squeezed less than the distance is told, and past the circle the two ways are added square
                    let squeezed = floor.forms.map(|i| match &self.forms[i] {
                        form if form.form == SectionForm::Box => 1.0,
                        form => {
                            let [a, b] = form.half;
                            (w[0] / a).min(h[0] / b) / (w[1] / a).max(h[1] / b)
                        }
                    });
                    let least = squeezed[0].min(squeezed[1]);
                    grows = grows.min(least / (1.0 + least * least).sqrt());
                }
            }
            found.push((slope, steep));
        }
        let [bottom, top] = self.ends();
        self.bounds = [[low[0], low[1], bottom], [high[0], high[1], top]];
        for (floor, found) in self.floors.iter_mut().zip(found) {
            (floor.slope, floor.steep) = found;
        }
        self.grows = grows * self.least;
    }

    /// How far the two forms of a floor are from each other at a height, at most, for places in the circle.
    fn differ(&self, floor: &Floor, t: f64, around: f64) -> f64 {
        let many = floor.forms.map(|i| self.forms[i].many());
        let fine = if many[0] + many[1] > 200 { 12 } else { 24 };
        let half = [at(&floor.ways[2], t), at(&floor.ways[3], t)];
        let step = 2.0 * around / f64::from(fine);
        let mut most = 0f64;
        for i in 0..=fine {
            for k in 0..=fine {
                let q = [i, k].map(|i| step * f64::from(i) - around);
                let [a, b] = floor.forms.map(|i| self.forms[i].value(q, half));
                most = most.max((a - b).abs());
            }
        }
        // none of the two changes faster than the place, and none of the places is farther from one of these
        most + 2.0 * step * std::f64::consts::FRAC_1_SQRT_2
    }
}

impl Around {
    fn new(form: &SectionForm) -> Around {
        let SectionForm::Drawn(points) = form else {
            let far = if *form == SectionForm::Box { 2f64.sqrt() } else { 1.0 };
            return Around {
                form: form.clone(),
                half: [1.0; 2],
                far,
            };
        };
        let [low, high] = outline::bounds(points);
        let middle = [0, 1].map(|k| 0.5 * (low[k] + high[k]));
        let points: Vec<LinePoint> = points
            .iter()
            .map(|[x, y, bend]| [x - middle[0], y - middle[1], *bend])
            .collect();
        Around {
            half: [0, 1].map(|k| (0.5 * (high[k] - low[k])).max(1e-12)),
            far: farthest(&points),
            form: SectionForm::Drawn(points),
        }
    }

    pub fn many(&self) -> usize {
        match &self.form {
            SectionForm::Drawn(points) => points.len(),
            _ => 1,
        }
    }

    /// The farthest point when its box has a half of 1.
    fn far_in_box(&self) -> f64 {
        match &self.form {
            // round sides are no circles there any more: the corners of their boxes hold them
            SectionForm::Drawn(points) => {
                let [a, b] = self.half;
                let all = outline::in_pieces(points, 0.1).into_iter();
                let far = all.map(|[x, y]| (x / a).hypot(y / b)).fold(0.0, f64::max);
                // between two of the pieces a round side lies farther out by less than that
                (far * if points.iter().any(|p| p[2] != 0.0) { 1.002 } else { 1.0 }).min(2f64.sqrt())
            }
            _ => self.far,
        }
    }

    /// Some places on it, away from its corners, in a box of half 1.
    fn some(&self) -> Vec<P2> {
        let lines = match &self.form {
            SectionForm::Circle => {
                let one = |i: u32| {
                    let (sin, cos) = libm::sincos(std::f64::consts::TAU * f64::from(i) / 16.0);
                    [cos, sin]
                };
                return (0..16).map(one).collect();
            }
            SectionForm::Box => &straight_line([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]),
            SectionForm::Drawn(points) => points,
        };
        let sides: Vec<usize> = outline::sides(lines).collect();
        let [a, b] = self.half;
        let each = sides.iter().step_by(sides.len().div_ceil(64));
        each.flat_map(|i| {
            let (ends, bend) = outline::side(lines, *i);
            [0.1, 0.5, 0.9].map(|t| {
                let [[x, y], _] = outline::along(ends, bend, t);
                [x / a, y / b]
            })
        })
        .collect()
    }

    /// How far a place is from it when its box has this half. Squeezed more one way than the other, it is said to be as near as it can be.
    fn value(&self, q: P2, half: P2) -> f64 {
        let by = [half[0] / self.half[0], half[1] / self.half[1]];
        let own = [q[0] / by[0], q[1] / by[1]];
        let far = match &self.form {
            SectionForm::Circle => own[0].hypot(own[1]) - 1.0,
            SectionForm::Box => {
                let [x, y] = [q[0].abs() - half[0], q[1].abs() - half[1]];
                return x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0);
            }
            SectionForm::Drawn(points) => drawn(own, points.iter().copied()),
        };
        far * by[0].min(by[1])
    }
}

/// How far from the middle a line goes, round sides in full.
fn farthest(points: &[LinePoint]) -> f64 {
    let mut far = points.iter().map(|p| p[0].hypot(p[1])).fold(0.0, f64::max);
    for i in outline::sides(points) {
        let (ends, bend) = outline::side(points, i);
        if let Some((c, r)) = outline::circle(ends, bend) {
            // no farther than its circle, and than what bulges over its chord
            let over = 0.5 * bend.abs() * (ends[1][0] - ends[0][0]).hypot(ends[1][1] - ends[0][1]);
            let most = ends.map(|p| p[0].hypot(p[1])).into_iter().fold(0.0, f64::max) + over;
            far = far.max(most.min(c[0].hypot(c[1]) + r));
        }
    }
    far
}

/// A smooth way through values at heights. Between two of them it never leaves the room between both: what is the same in two sections
/// stays the same.
pub(crate) fn flow(heights: &[f64], values: &[f64], square: [bool; 2]) -> Vec<Way> {
    let last = heights.len() - 1;
    let tall: Vec<f64> = heights.windows(2).map(|h| h[1] - h[0]).collect();
    let steep: Vec<f64> = (0..last).map(|i| (values[i + 1] - values[i]) / tall[i]).collect();
    // with slopes no larger than this the control points of a floor stay in their order
    const MOST: f64 = 1.25;
    let held = |m: f64, by: f64| match m * by > 0.0 {
        true => m.abs().min(MOST * by.abs()) * by.signum(),
        false => 0.0,
    };
    let mut slopes: Vec<f64> = (0..=last)
        .map(|i| match i {
            0 => 0.0,
            i if i == last => 0.0,
            i => {
                let (a, b) = (steep[i - 1], steep[i]);
                let both = if a * b > 0.0 { 2.0 * a * b / (a + b) } else { 0.0 };
                held(held(both, a), b)
            }
        })
        .collect();
    let free = |by: f64, next: f64| held(0.5 * (3.0 * by - next), by);
    let ends = match last {
        1 => [steep[0]; 2],
        _ => [free(steep[0], slopes[1]), free(steep[last - 1], slopes[last - 1])],
    };
    for (at, n) in [(0, 0), (last, 1)] {
        slopes[at] = if square[n] { 0.0 } else { ends[n] };
    }
    // how it bends at a section: between what both sides would like, as far as that leaves the control points in their order
    let bend = |i: usize| {
        if i == 0 || i == last {
            return 0.0;
        }
        let (h, g, a, b) = (tall[i - 1], tall[i], steep[i - 1], steep[i]);
        let before = (2.0 * slopes[i - 1] + 4.0 * slopes[i] - 6.0 * a) / h;
        let after = (6.0 * b - 4.0 * slopes[i] - 2.0 * slopes[i + 1]) / g;
        if before * after <= 0.0 {
            return 0.0;
        }
        let like = 2.0 * before * after / (before + after);
        // both ends of what is allowed, for a floor that goes up; for one that goes down the other way round
        let (m, of) = (slopes[i], |x: f64, y: f64| [x.min(y), x.max(y)]);
        let under = of(4.0 * m / h, 20.0 * (0.4 * m * h - 0.5 * a * h) / (h * h));
        let over = of(-4.0 * m / g, 20.0 * (0.5 * b * g - 0.4 * m * g) / (g * g));
        like.clamp(under[0], under[1]).clamp(over[0], over[1])
    };
    let bends: Vec<f64> = (0..=last).map(bend).collect();
    (0..last)
        .map(|i| {
            let (h, a, b) = (tall[i], values[i], values[i + 1]);
            let [m, n] = [slopes[i], slopes[i + 1]].map(|m| 0.2 * h * m);
            let [s, t] = [bends[i], bends[i + 1]].map(|s| 0.05 * h * h * s);
            [a, a + m, a + 2.0 * m + s, b - 2.0 * n + t, b - n, b]
        })
        .collect()
}

/// The place on a way, from its control points.
pub(crate) fn at(way: &Way, t: f64) -> f64 {
    let u = 1.0 - t;
    let (t2, u2) = (t * t, u * u);
    u2 * u2 * (u * way[0] + 5.0 * t * way[1])
        + 10.0 * t2 * u2 * (u * way[2] + t * way[3])
        + t2 * t2 * (5.0 * u * way[4] + t * way[5])
}

/// The control points of a piece of a way.
pub(crate) fn part(way: &Way, [from, to]: P2) -> Way {
    let halves = |way: &Way, t: f64| {
        let (mut row, mut left, mut right) = (*way, *way, *way);
        for k in 0..6 {
            (left[k], right[5 - k]) = (row[0], row[5 - k]);
            for i in 0..5 - k {
                row[i] += t * (row[i + 1] - row[i]);
            }
        }
        (left, right)
    };
    let (left, _) = halves(way, to);
    halves(&left, from / to).1
}

pub(crate) fn range(way: &Way) -> P2 {
    [
        way.iter().copied().fold(f64::INFINITY, f64::min),
        way.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    ]
}

/// How fast it changes with the height, at most.
pub(crate) fn steepest(way: &Way, tall: f64) -> f64 {
    way.windows(2).map(|two| (two[1] - two[0]).abs()).fold(0.0, f64::max) * 5.0 / tall
}
