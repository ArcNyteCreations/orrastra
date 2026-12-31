// SPDX-License-Identifier: GPL-3.0-or-later
//! Rays, thin and wide, against triangles, lines and dots.

use orrastra_field::{V3, add, cross, dot, scale, sub};

/// A ray, and how far beside it a line or a dot is still met: so far where it starts, and so much more for each length along it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ray {
    pub from: V3,
    pub way: V3,
    pub near: f32,
    pub grow: f32,
}

impl Ray {
    /// Where it comes into a box. A flat box can be met too.
    pub fn enter(&self, low: V3, high: V3) -> Option<f32> {
        let mut slack = self.near;
        if self.grow > 0.0 {
            let (middle, half) = (scale(add(low, high), 0.5), scale(sub(high, low), 0.5));
            let far = dot(sub(middle, self.from), self.way) + dot(half, half).sqrt();
            slack += self.grow * far.max(0.0);
        }
        let (mut enter, mut leave) = (0f32, f32::MAX);
        for i in 0..3 {
            let step = if self.way[i].abs() < 1e-9 { 1e-9 } else { self.way[i] };
            let (a, b) = (
                (low[i] - slack - self.from[i]) / step,
                (high[i] + slack - self.from[i]) / step,
            );
            (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
        }
        (enter <= leave * (1.0 + 1e-5) + 1e-3).then_some(enter)
    }

    /// The same one, from farther on.
    pub fn after(&self, far: f32) -> Ray {
        Ray {
            from: add(self.from, scale(self.way, far)),
            near: self.near + self.grow * far,
            ..*self
        }
    }

    /// How far along it passes a line between two points, or a dot, when it is close enough.
    pub fn passes(&self, a: V3, b: V3) -> Option<f32> {
        let (along, to) = (sub(b, a), sub(a, self.from));
        // the way of the line and to it, across the ray
        let across = |v: V3| sub(v, scale(self.way, dot(v, self.way)));
        let (line, start) = (across(along), across(to));
        let long = dot(line, line);
        let share = if long > 0.0 {
            (-dot(line, start) / long).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let beside = add(start, scale(line, share));
        let far = dot(add(to, scale(along, share)), self.way);
        let most = self.near + self.grow * far;
        (far >= 0.0 && dot(beside, beside) <= most * most).then_some(far)
    }

    /// How far along it a triangle is.
    pub fn through(&self, a: V3, b: V3, c: V3) -> Option<f32> {
        let (ab, ac) = (sub(b, a), sub(c, a));
        let across = cross(self.way, ac);
        let volume = dot(ab, across);
        if volume == 0.0 {
            return None;
        }
        let to = sub(self.from, a);
        let u = dot(to, across) / volume;
        let turned = cross(to, ab);
        let v = dot(self.way, turned) / volume;
        // a hair wide, so nothing slips through between two of them
        let slack = -1e-5;
        let far = dot(ac, turned) / volume;
        (u >= slack && v >= slack && u + v <= 1.0 - slack && far >= 0.0).then_some(far)
    }
}

/// A ray with a width as it is in the world, in meters: square to it, and the same all around.
pub(crate) struct Wide {
    pub way: V3,
    /// How wide it is where it starts, and how much wider it gets each meter.
    pub wide: [f32; 2],
}

impl Wide {
    /// How far outside the ray a place is, counted from where the ray starts. Below 0 it is inside.
    pub fn outside(&self, to: V3) -> f32 {
        let ahead = dot(to, self.way);
        let off = sub(to, scale(self.way, ahead));
        dot(off, off).sqrt() - self.wide[0] - self.wide[1] * ahead
    }

    /// Whether some of a line between two places is in it.
    pub fn reaches(&self, [a, b]: [V3; 2]) -> bool {
        let left = |part: f32| self.outside(add(a, scale(sub(b, a), part)));
        // it falls and then rises, so the lowest is found by halves
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..24 {
            let [one, two] = [low + (high - low) * 0.4, low + (high - low) * 0.6];
            let [l, r] = [left(one), left(two)];
            if l <= 0.0 || r <= 0.0 {
                return true;
            }
            (low, high) = if l < r { (low, two) } else { (one, high) };
        }
        left(0.0) <= 0.0 || left(1.0) <= 0.0
    }
}
