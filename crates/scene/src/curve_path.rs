// SPDX-License-Identifier: GPL-3.0-or-later
use crate::matrix::{Matrix, Turn, V3, minus, plus, unit};

/// A curve, asked for by how far along it one is. What follows a path goes by this.
#[derive(Clone, Debug)]
pub struct CurvePath {
    points: Vec<V3>, // a closed one ends with its first point again
    /// For each point: degrees it leans, how wide it is there.
    lean: Vec<f64>,
    radius: Vec<f64>,
    pub closed: bool,
    /// How far along each point is.
    gone: Vec<f64>,
    /// Which way it goes at each point: turning evenly, so a corner gives no jerk.
    ways: Vec<V3>,
}

/// Where a path is after some meters.
pub struct Spot {
    pub at: V3,
    pub way: V3,
    /// Degrees.
    pub lean: f64,
    pub radius: f64,
}

fn long(v: V3) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn mix<const N: usize>(a: [f64; N], b: [f64; N], t: f64) -> [f64; N] {
    std::array::from_fn(|i| a[i] * (1.0 - t) + b[i] * t)
}

impl CurvePath {
    /// Points in order, each with its lean and radius. None when they are all in one place.
    pub fn new(points: impl IntoIterator<Item = (V3, f64, f64)>, closed: bool) -> Option<CurvePath> {
        let given: Vec<_> = points.into_iter().collect();
        let size = |i: usize| {
            let all = given.iter().map(|p| p.0[i]);
            all.clone().fold(f64::MIN, f64::max) - all.fold(f64::MAX, f64::min)
        };
        let near = 1e-9 * size(0).max(size(1)).max(size(2)).max(1e-6);
        let mut all: Vec<(V3, f64, f64)> = vec![];
        for (i, p) in given.iter().enumerate() {
            if i == 0 || long(minus(p.0, given[i - 1].0)) > near {
                all.push(*p);
            }
        }
        if closed && all.len() > 1 && long(minus(all[all.len() - 1].0, all[0].0)) <= near {
            all.pop();
        }
        if all.len() < 2 || all.iter().any(|p| !p.0.iter().all(|x| x.is_finite())) {
            return None;
        }
        let closed = closed && all.len() > 2;
        if closed {
            all.push(all[0]);
        }
        let points: Vec<V3> = all.iter().map(|p| p.0).collect();
        let sides: Vec<V3> = points.windows(2).map(|two| minus(two[1], two[0])).collect();
        let lengths: Vec<f64> = sides.iter().map(|s| long(*s)).collect();
        let mut gone = vec![0.0];
        for l in &lengths {
            gone.push(gone[gone.len() - 1] + l);
        }
        let last = sides.len();
        let ways = (0..=last).map(|i| {
            let (before, after) = match i {
                0 if closed => (last - 1, 0),
                0 => (0, 0),
                i if i == last && closed => (last - 1, 0),
                i if i == last => (last - 1, last - 1),
                i => (i - 1, i),
            };
            // between its two sides, nearer the shorter one
            let (a, b) = (lengths[before], lengths[after]);
            let (before, after) = (sides[before].map(|x| x / a), sides[after].map(|x| x / b));
            let way = std::array::from_fn(|i| before[i] * b + after[i] * a);
            // straight back there: on along the next side
            let way = if long(way) < 1e-6 * (a + b) { after } else { way };
            unit(way).unwrap_or(after)
        });
        Some(CurvePath {
            ways: ways.collect(),
            lean: all.iter().map(|p| p.1).collect(),
            radius: all.iter().map(|p| p.2).collect(),
            points,
            closed,
            gone,
        })
    }

    /// The same curve somewhere else.
    pub fn placed(&self, place: &Matrix) -> Option<CurvePath> {
        let all = self.points.iter().zip(self.lean.iter().zip(&self.radius));
        let all = all.map(|(p, (lean, radius))| (place.point(*p), *lean, *radius));
        CurvePath::new(all, self.closed)
    }

    /// In meters.
    pub fn length(&self) -> f64 {
        self.gone[self.gone.len() - 1]
    }

    /// Past its ends an open one goes straight on, a closed one round again.
    pub fn at(&self, meters: f64) -> Spot {
        let length = self.length();
        let meters = if self.closed { meters.rem_euclid(length) } else { meters };
        let on = meters.clamp(0.0, length);
        let i = self.gone.partition_point(|g| *g <= on).clamp(1, self.gone.len() - 1) - 1;
        let t = ((on - self.gone[i]) / (self.gone[i + 1] - self.gone[i])).clamp(0.0, 1.0);
        let side = minus(self.points[i + 1], self.points[i]);
        let way = mix(self.ways[i], self.ways[i + 1], t);
        let way = if long(way) < 1e-6 { side } else { way };
        let way = unit(way).unwrap_or([1.0, 0.0, 0.0]);
        let between = |all: &[f64]| all[i] * (1.0 - t) + all[i + 1] * t;
        Spot {
            at: plus(
                mix(self.points[i], self.points[i + 1], t),
                way.map(|x| x * (meters - on)),
            ),
            way,
            lean: between(&self.lean),
            radius: between(&self.radius),
        }
    }
}

impl Spot {
    /// The axes of what goes along there: X the way it goes, Y to its left, Z up as far as that lets it.
    pub fn turn(&self) -> Turn {
        use crate::matrix::{across, flipped};
        let x = self.way;
        let left = |up: V3| unit(across(up, x)).filter(|_| long(across(up, x)) >= 1e-6);
        // straight up or down there is no left: any will do
        let y = left([0.0, 0.0, 1.0]).or_else(|| left([0.0, 1.0, 0.0]));
        let y = y.unwrap_or([0.0, 1.0, 0.0]);
        let (z, (sin, cos)) = (across(x, y), self.lean.to_radians().sin_cos());
        let turned = |a: V3, b: V3, s: f64| std::array::from_fn(|i| a[i] * cos + b[i] * s);
        flipped(&[x, turned(y, z, sin), turned(z, y, -sin)])
    }
}
