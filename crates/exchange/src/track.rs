// SPDX-License-Identifier: GPL-3.0-or-later
//! Numbers that change over time.

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    Steps,
    Lines,
    /// Each time has three values: how it comes in, the value, and how it goes on.
    Curves,
}

pub(crate) struct Track {
    /// In seconds, never one before the last.
    pub times: Vec<f64>,
    pub values: Vec<f64>,
    /// How many numbers a value has.
    pub wide: usize,
    pub how: How,
    /// It turns something: between two values it goes the short way around.
    pub turns: bool,
}

impl Track {
    pub fn at(&self, seconds: f64) -> Vec<f64> {
        let each = if self.how == How::Curves { 3 } else { 1 };
        let part = |time: usize, which: usize| {
            let from = (time * each + which) * self.wide;
            &self.values[from..from + self.wide]
        };
        let value = |time: usize| part(time, each / 2);
        // a time has fewer digits in a file, so a step on a frame can lie a little behind it
        let late = if self.how == How::Steps { 1e-6 } else { 0.0 };
        let after = self.times.partition_point(|t| *t <= seconds + late);
        if after == 0 {
            return value(0).to_vec();
        }
        let a = after - 1;
        if after == self.times.len() || self.how == How::Steps {
            return value(a).to_vec();
        }
        let long = self.times[after] - self.times[a];
        let u = (seconds - self.times[a]) / long;
        let pairs = value(a).iter().zip(value(after));
        if self.how == How::Curves {
            let (u2, u3) = (u * u, u * u * u);
            let ways = part(a, 2).iter().zip(part(after, 0));
            let one = |((p, q), (out, into)): ((&f64, &f64), (&f64, &f64))| {
                (2.0 * u3 - 3.0 * u2 + 1.0) * p
                    + long * (u3 - 2.0 * u2 + u) * out
                    + (3.0 * u2 - 2.0 * u3) * q
                    + long * (u3 - u2) * into
            };
            return pairs.zip(ways).map(one).collect();
        }
        let mut by = [1.0 - u, u];
        if self.turns {
            let same: f64 = pairs.clone().map(|(p, q)| p * q).sum();
            let angle = same.abs().min(1.0).acos();
            if angle.sin() > 1e-6 {
                by = by.map(|x| (x * angle).sin() / angle.sin());
            }
            if same < 0.0 {
                by[1] = -by[1];
            }
        }
        pairs.map(|(p, q)| by[0] * p + by[1] * q).collect()
    }
}
