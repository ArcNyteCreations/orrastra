// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{V3, add, cross, dot, scale, sub, unit};

/// Where a solid stands: `out` is the way it was pulled, `x` and `y` are the directions of its outline. All of
/// length 1 and square to each other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: V3,
    pub x: V3,
    pub y: V3,
    pub out: V3,
}

impl Place {
    /// On a surface at `at` that faces `out`, with `x` as near as it can be to `along`.
    pub fn on(at: V3, out: V3, along: V3) -> Place {
        let flat = |v: V3| sub(v, scale(out, dot(v, out)));
        let mut x = flat(along);
        if dot(x, x) < 1.0e-6 {
            x = flat(if out[0].abs() < 0.9 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            });
        }
        let x = unit(x);
        Place {
            at,
            x,
            y: cross(out, x),
            out,
        }
    }

    /// Turned round `out` by an angle in radians.
    pub fn turned(self, by: f32) -> Place {
        let (s, c) = by.sin_cos();
        Place {
            x: add(scale(self.x, c), scale(self.y, s)),
            y: sub(scale(self.y, c), scale(self.x, s)),
            ..self
        }
    }

    /// `p` as seen from this place.
    pub fn inside(&self, p: V3) -> V3 {
        let d = sub(p, self.at);
        [dot(d, self.x), dot(d, self.y), dot(d, self.out)]
    }

    /// The other way round.
    pub fn outside(&self, p: V3) -> V3 {
        let flat = add(scale(self.x, p[0]), scale(self.y, p[1]));
        add(self.at, add(flat, scale(self.out, p[2])))
    }
}

/// An edge between two surfaces: sharp at size 0, else rounded by that radius, or a flat bevel that takes that much
/// off each side.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edge {
    pub size: f32,
    pub flat: bool,
}

impl Edge {
    pub const SHARP: Edge = Edge { size: 0.0, flat: false };

    /// What is inside both `a` and `b`.
    pub(crate) fn both(self, a: f32, b: f32) -> f32 {
        let r = self.size;
        if self.flat {
            a.max(b).max((a + b + r) * std::f32::consts::FRAC_1_SQRT_2)
        } else {
            let (x, y) = ((a + r).max(0.0), (b + r).max(0.0));
            a.max(b).min(-r) + (x * x + y * y).sqrt()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outline {
    Box,
    Circle,
    /// A regular shape with this many sides (3 to 64), one corner pointing along `y`.
    Sides(u32),
}

/// An outline pulled along `out`, from `low` to `high`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub place: Place,
    pub outline: Outline,
    /// Half the width and height of a box. The others use the first number, from the middle to a corner.
    pub half: [f32; 2],
    /// The outline's own corners. A regular shape only takes round ones.
    pub corner: Edge,
    pub low: f32,
    pub high: f32,
    pub low_edge: Edge,
    pub high_edge: Edge,
    /// Above 0, only a wall of this thickness along the outline.
    pub wall: f32,
    /// How many times it is repeated along `x`, each `spacing` further on.
    pub copies: u32,
    pub spacing: f32,
}

impl Solid {
    /// How far `p` is from the solid, negative inside it.
    pub(crate) fn value(&self, p: V3) -> f32 {
        let [mut x, y, z] = self.place.inside(p);
        if self.copies > 1 {
            x -= self.spacing * (x / self.spacing).round().clamp(0.0, (self.copies - 1) as f32);
        }
        let mut side = match self.outline {
            Outline::Box => self.corner.both(x.abs() - self.half[0], y.abs() - self.half[1]),
            Outline::Circle => (x * x + y * y).sqrt() - self.half[0],
            Outline::Sides(n) => regular(x, y, n.clamp(3, 64), self.half[0], self.corner.size),
        };
        if self.wall > 0.0 {
            side = side.abs() - 0.5 * self.wall;
        }
        self.high_edge
            .both(self.low_edge.both(side, self.low - z), z - self.high)
    }

    pub(crate) fn bounds(&self) -> (V3, V3) {
        let grown = 0.5 * self.wall;
        let half = match self.outline {
            Outline::Box => self.half,
            _ => [self.half[0]; 2],
        };
        let more = self.spacing * self.copies.saturating_sub(1) as f32;
        let middle = self.place.outside([0.5 * more, 0.0, 0.5 * (self.low + self.high)]);
        let reach: V3 = std::array::from_fn(|i| {
            self.place.x[i].abs() * (half[0] + grown + 0.5 * more)
                + self.place.y[i].abs() * (half[1] + grown)
                + self.place.out[i].abs() * 0.5 * (self.high - self.low)
        });
        (sub(middle, reach), add(middle, reach))
    }
}

/// A regular shape with `n` sides whose corners are `r` from the middle, rounded by `round`.
fn regular(x: f32, y: f32, n: u32, r: f32, round: f32) -> f32 {
    let slice = std::f32::consts::PI / n as f32;
    // the middle of a side, less the rounding, and half the side that is left
    let deep = r * slice.cos();
    let round = round.min(deep * 0.999);
    let (deep, side) = (deep - round, (deep - round) * slice.tan());
    // folded into one slice, so the nearest side lies ahead
    let angle = x.abs().atan2(y);
    let off = angle - (angle / (2.0 * slice)).floor() * 2.0 * slice - slice;
    let long = (x * x + y * y).sqrt();
    let (ahead, across) = (long * off.cos() - deep, (long * off.sin()).abs() - side);
    if across <= 0.0 {
        ahead - round
    } else {
        (ahead * ahead + across * across).sqrt() - round
    }
}
