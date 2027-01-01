// SPDX-License-Identifier: GPL-3.0-or-later
use crate::outline::{bounds, drawn};
use crate::vec3::Real;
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
        both(a, b, self.size, self.flat)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outline {
    Box,
    Circle,
    /// A regular shape with this many sides (3 to 64), one corner pointing along `y`.
    Sides(u32),
    /// A drawn one: this many of the recipe's points from `first` on, the last joined to the first.
    Drawn {
        first: u32,
        many: u32,
    },
    /// Not an outline pulled along `out`, but a round tube through the recipe's points, each with its own radius.
    Tube {
        first: u32,
        many: u32,
    },
    /// Not pulled either: a bevel along one edge, as [`crate::Bevel::points`] gives it.
    Bevel {
        first: u32,
        many: u32,
    },
}

impl Outline {
    /// Which of the recipe's points it goes through: the first, and how many.
    pub fn points(self) -> [u32; 2] {
        match self {
            Outline::Drawn { first, many } | Outline::Tube { first, many } | Outline::Bevel { first, many } => {
                [first, many]
            }
            _ => [0; 2],
        }
    }
}

/// Where a drawn outline or a tube goes, as seen from the solid's place. The last number is a tube's radius there, or how
/// the side of an outline that begins there is bent ([`crate::outline::LinePoint`]).
pub type Point = [f32; 4];

/// An outline pulled along `out`, from `low` to `high`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub place: Place,
    pub outline: Outline,
    /// Half the width and height of a box. The others use the first number, from the middle to a corner.
    pub half: [f32; 2],
    /// The outline's own corners. A regular shape only takes round ones. A drawn outline is pushed out by so much all around, which
    /// rounds its corners, or in where that is below 0.
    pub corner: Edge,
    pub low: f32,
    pub high: f32,
    pub low_edge: Edge,
    pub high_edge: Edge,
    /// Above 0, only this much inside the outline is kept.
    pub wall: f32,
    /// How many times it is repeated along `x`, each `spacing` further on. A drawn outline is not: the nearest of its
    /// copies would not be the one whose middle is nearest.
    pub copies: u32,
    pub spacing: f32,
    /// For a box with flat bevels. Off: the bevel of an end follows the outline with its cut corners, as the floor of a
    /// pocket does. On: a block with every edge bevelled alike, so the bevel of an end meets the four sides as they were
    /// before their corners were cut, and three bevels meet at each corner, as on the old app's Cube. A block has no `wall`.
    pub block: bool,
}

impl Solid {
    /// How far `p` is from the solid, negative inside it.
    pub(crate) fn value(&self, points: &[Point], p: V3) -> f32 {
        let [mut x, y, z] = self.place.inside(p);
        if let Outline::Tube { .. } = self.outline {
            return tube([x, y, z], self.points(points));
        }
        if let Outline::Bevel { .. } = self.outline {
            return crate::bevel::value(&self.points(points)[2..], [x, y, z]);
        }
        if self.copies > 1 && !matches!(self.outline, Outline::Drawn { .. }) {
            x -= self.spacing * (x / self.spacing).round().clamp(0.0, (self.copies - 1) as f32);
        }
        let sides = [x.abs() - self.half[0], y.abs() - self.half[1]];
        if self.block && self.outline == Outline::Box {
            let (side, uncut) = (self.corner.both(sides[0], sides[1]), sides[0].max(sides[1]));
            let ends = self
                .low_edge
                .both(uncut, self.low - z)
                .max(self.high_edge.both(uncut, z - self.high));
            return side.max(ends);
        }
        let mut side = match self.outline {
            Outline::Box => self.corner.both(sides[0], sides[1]),
            Outline::Circle => (x * x + y * y).sqrt() - self.half[0],
            Outline::Sides(n) => regular(x, y, n.clamp(3, 64), self.half[0], self.corner.size),
            _ => drawn([x, y], self.points(points).iter().map(|&[x, y, _, bend]| [x, y, bend])) - self.corner.size,
        };
        if self.wall > 0.0 {
            side = side.max(-side - self.wall);
        }
        self.high_edge
            .both(self.low_edge.both(side, self.low - z), z - self.high)
    }

    fn points<'a>(&self, all: &'a [Point]) -> &'a [Point] {
        let [first, many] = self.outline.points();
        &all[first as usize..][..many as usize]
    }

    /// How fast its value grows with the distance, at most.
    pub(crate) fn slope(&self, points: &[Point]) -> f32 {
        match self.outline {
            Outline::Bevel { .. } => self.points(points)[0][3],
            _ => 1.0,
        }
    }

    pub(crate) fn bounds(&self, points: &[Point]) -> (V3, V3) {
        if let (Outline::Bevel { .. }, [low, high, ..]) = (self.outline, self.points(points)) {
            let middle = self.place.outside(std::array::from_fn(|i| 0.5 * (low[i] + high[i])));
            let [x, y, out] = [self.place.x, self.place.y, self.place.out].map(|v| v.map(f32::abs));
            let half: V3 = std::array::from_fn(|i| 0.5 * (high[i] - low[i]));
            let reach = add(add(scale(x, half[0]), scale(y, half[1])), scale(out, half[2]));
            return (sub(middle, reach), add(middle, reach));
        }
        if let Outline::Drawn { .. } = self.outline {
            let line: Vec<_> = self
                .points(points)
                .iter()
                .map(|&[x, y, _, b]| [x, y, b].map(f64::from))
                .collect();
            let [low, high] = bounds(&line).map(|p| p.map(|x| x as f32));
            let half = [0, 1].map(|k| 0.5 * (high[k] - low[k]) + self.corner.size);
            let tall = 0.5 * (self.high - self.low);
            let middle = [
                0.5 * (low[0] + high[0]),
                0.5 * (low[1] + high[1]),
                0.5 * (self.low + self.high),
            ];
            let middle = self.place.outside(middle);
            let [x, y, out] = [self.place.x, self.place.y, self.place.out].map(|v| v.map(f32::abs));
            let reach = add(add(scale(x, half[0]), scale(y, half[1])), scale(out, tall));
            return (sub(middle, reach), add(middle, reach));
        }
        let around = self.points(points).iter().flat_map(|&[x, y, z, r]| {
            let more = self.corner.size;
            match self.outline {
                Outline::Tube { .. } => [([x, y, z], [r; 3]); 2],
                _ => [self.low, self.high].map(|z| {
                    let [a, b] = [self.place.x, self.place.y].map(|v| v.map(f32::abs));
                    ([x, y, z], scale(add(a, b), more))
                }),
            }
        });
        let around = around.map(|(p, r)| (self.place.outside(p), r));
        if let Some(all) = around.map(|(p, r)| (sub(p, r), add(p, r))).reduce(|(a, b), (c, d)| {
            (
                std::array::from_fn(|i| a[i].min(c[i])),
                std::array::from_fn(|i| b[i].max(d[i])),
            )
        }) {
            return all;
        }
        let half = match self.outline {
            Outline::Box => self.half,
            _ => [self.half[0]; 2],
        };
        let more = self.spacing * self.copies.saturating_sub(1) as f32;
        let middle = self.place.outside([0.5 * more, 0.0, 0.5 * (self.low + self.high)]);
        let reach: V3 = std::array::from_fn(|i| {
            self.place.x[i].abs() * (half[0] + 0.5 * more)
                + self.place.y[i].abs() * half[1]
                + self.place.out[i].abs() * 0.5 * (self.high - self.low)
        });
        (sub(middle, reach), add(middle, reach))
    }
}

/// What is inside both `a` and `b`, with an edge of this size where they meet.
pub(crate) fn both<T: Real>(a: T, b: T, r: T, flat: bool) -> T {
    let none = T::of(0.0);
    if flat {
        a.max(b).max((a + b + r) * T::of(std::f64::consts::FRAC_1_SQRT_2))
    } else {
        let (x, y) = ((a + r).max(none), (b + r).max(none));
        a.max(b).min(none - r) + (x * x + y * y).sqrt()
    }
}

fn tube(p: V3, points: &[Point]) -> f32 {
    let xyz = |p: Point| [p[0], p[1], p[2]];
    let mut near = f32::MAX;
    for two in points.windows(2) {
        let (e, w) = (sub(xyz(two[1]), xyz(two[0])), sub(p, xyz(two[0])));
        let (long, wider) = (dot(e, e).max(1.0e-12), two[1][3] - two[0][3]);
        let on = (dot(w, e) / long).clamp(0.0, 1.0);
        let off = sub(w, scale(e, on));
        // where it gets wider the value would grow faster than the distance
        near = near.min((dot(off, off).sqrt() - two[0][3] - wider * on) / (1.0 + wider * wider / long).sqrt());
    }
    near
}

/// A regular shape with `n` sides whose corners are `r` from the middle, rounded by `round`.
pub(crate) fn regular<T: Real>(x: T, y: T, n: u32, r: T, round: T) -> T {
    let slice = T::of(std::f64::consts::PI / f64::from(n));
    // the middle of a side, less the rounding, and half the side that is left
    let deep = r * slice.cos();
    let round = round.min(deep * T::of(0.999));
    let (deep, side) = (deep - round, (deep - round) * slice.sin() / slice.cos());
    // folded into one slice, so the nearest side lies ahead
    let (angle, two) = (x.abs().atan2(y), slice + slice);
    let off = angle - (angle / two).floor() * two - slice;
    let long = (x * x + y * y).sqrt();
    let (ahead, across) = (long * off.cos() - deep, (long * off.sin()).abs() - side);
    if across <= T::of(0.0) {
        ahead - round
    } else {
        (ahead * ahead + across * across).sqrt() - round
    }
}
