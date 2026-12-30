// SPDX-License-Identifier: GPL-3.0-or-later
// From Cycles' kernel/svm/radial_tiling_shared.h, SPDX-FileCopyrightText: 2024-2025 Blender Authors, Apache-2.0.
//! Blender's Radial Tiling: a polygon with round corners and its slices. With a fraction of a side the last slice is narrower.

use std::f32::consts::{PI, TAU};

use libm::{atan2f, atanf, cosf, sinf, tanf};

fn root(x: f32) -> f32 {
    x.max(0.0).sqrt()
}

/// 0 when divided by 0.
fn over(a: f32, b: f32) -> f32 {
    if b == 0.0 { 0.0 } else { a / b }
}

/// A corner of the polygon: what is flat beside it, and what is round.
#[derive(Clone, Copy)]
struct Corner {
    /// The angles that are flat and round.
    flat: f32,
    round: f32,
    /// How round it is, 0 to 1.
    much: f32,
}

impl Corner {
    /// The angle in which flat goes over into round.
    fn soft(self) -> f32 {
        (1.0 - self.much) * self.round
    }

    /// How far along the side its end is, `out` polygons from the middle.
    fn end(self, out: f32) -> f32 {
        out * tanf(self.flat) + self.ending(out)
    }

    fn ending(self, out: f32) -> f32 {
        self.soft() * (0.5 * out + 0.5) + self.much * self.round
    }

    /// How far along the side a place in the round part is: `long` from the middle, at the angle `near` from the corner.
    fn along(self, long: f32, near: f32) -> f32 {
        let (into, soft, straight) = (self.round - near.abs(), self.soft(), long * cosf(self.flat));
        long * sinf(self.flat)
            + if into < soft {
                straight * into + over(0.5 * (1.0 - straight) * into * into, soft)
            } else {
                soft * (0.5 * straight - 0.5) + into
            }
    }

    /// The same as a share of the whole side.
    fn share(self, out: f32, long: f32, near: f32) -> f32 {
        let last = long * sinf(self.flat) + self.ending(long * cosf(self.flat));
        let (first, t) = (self.end(out), over(self.round - near.abs(), self.round));
        first + (last - first) * t
    }
}

/// How far out in polygons, how far along the side, half the side's width, and the angle of the middle of the slice.
pub(crate) fn radial([x, y]: [f32; 2], sides: f32, much: f32, normalize: bool) -> [f32; 4] {
    let mut made = slice([x, y], sides, much, normalize);
    if x == 0.0 && y == 0.0 {
        made[1] = 0.0;
    }
    if normalize {
        made[1] = 0.5 * made[1] + 0.5;
    } else {
        made[0] -= 1.0;
    }
    made
}

fn slice([x, y]: [f32; 2], sides: f32, much: f32, normalize: bool) -> [f32; 4] {
    let long = (x * x + y * y).sqrt();
    let angle = atan2f(y, x) + if y < 0.0 { TAU } else { 0.0 };
    let half = PI / sides;
    let step = 2.0 * half;
    let start = (angle / step).floor() * step;
    let a = angle - start; // in the slice
    // the way along the side is less than 0 in the first half; `end` is where it ends
    let side = |half: f32, along: f32, end: f32| {
        let along = if a < half { -along } else { along };
        if normalize { over(along, end) } else { along }
    };
    let flat = |half: f32| {
        let out = long * cosf(half - a);
        (out, out * tanf((half - a).abs()))
    };
    // the same corner, `round` of its half angle
    let corner = |half: f32, round: f32, much: f32| Corner {
        flat: half - round,
        round,
        much,
    };
    let bevel = |half: f32| half - atanf((1.0 - much) * tanf(half));
    let round = bevel(half);
    let all = corner(half, round, much);

    // at the angle `near` from a corner between two whole slices
    let at_corner = |near: f32| {
        let c = (1.0 - much) / cosf(half);
        let edge = cosf(near) * c + root((cosf(near) * c) * (cosf(near) * c) + much * much - c * c);
        let out = over(long, edge);
        let along = side(half, all.along(long, near), all.share(out, long, near));
        [out, along, all.end(1.0), start + half]
    };
    let turned = || a - if a > half { step } else { 0.0 };

    if sides.fract() == 0.0 {
        return if much == 0.0 {
            let (out, along) = flat(half);
            if sides == 2.0 {
                let along = if a < half { -along } else { along };
                return [out, along, 0.0, start + half];
            }
            [out, side(half, along, out * tanf(half)), tanf(half), start + half]
        } else if much == 1.0 {
            [long, side(half, (half - a).abs(), half), half, start + half]
        } else if a >= step - round || a < round {
            at_corner(turned())
        } else {
            let (out, along) = flat(half);
            [out, side(half, along, all.end(out)), all.end(1.0), start + half]
        };
    }

    // the last slice, which is narrower
    let last = PI - sides.floor() * half;
    let from = TAU - 2.0 * last;
    let ratio = over(cosf(half), cosf(last));
    if much == 0.0 {
        return if angle < from {
            let (out, along) = flat(half);
            [out, side(half, along, out * tanf(half)), tanf(half), start + half]
        } else {
            let (out, along) = flat(last);
            let along = side(last, ratio * along, ratio * out * tanf(last));
            [ratio * out, along, tanf(last), start + last]
        };
    }
    // the corners beside it are rounded by a circle of their own
    let inner = if much == 1.0 { last } else { bevel(last) };
    let radius = much * over(tanf(last), tanf(0.5 * (half + last)));
    let (cx, cy) = match much {
        1.0 => (cosf(last), sinf(last)),
        _ => (
            over(cosf(inner), cosf(last - inner)),
            over(sinf(inner), cosf(last - inner)),
        ),
    };
    let middle = [cx - radius * cosf(last), radius * sinf(last) - cy];
    let outer = atanf(over(
        middle[1] + radius * sinf(half),
        middle[0] + radius * cosf(half),
    ));
    let beside = corner(half, outer, 1.0 - over(tanf(half - outer), tanf(half)));
    let narrow = corner(last, inner, much);
    // the width of a side, with the parts of it that are round
    let (wide, wide_last) = match much {
        1.0 => (half, ratio * last),
        _ => {
            let soft = narrow.soft() * (over(0.5, ratio) + 0.5);
            (all.end(1.0), tanf(narrow.flat) + ratio * (soft + much * inner))
        }
    };

    if angle >= outer && angle < from - outer {
        // the whole slices; the first and the last of them have a corner beside the narrow one
        let ends = angle >= from - half || angle < half;
        let straight = match much {
            1.0 => ends,
            _ => (a >= round && a < step - round) || angle >= from - round || angle < round,
        };
        return if straight {
            let (out, along) = flat(half);
            let end = if ends { beside.end(out) } else { all.end(out) };
            [out, side(half, along, end), wide, start + half]
        } else if much == 1.0 {
            [long, side(half, (half - a).abs(), half), half, start + half]
        } else {
            at_corner(turned())
        };
    }
    if much != 1.0 && angle >= from + inner && angle < TAU - inner {
        let (out, along) = flat(last);
        let along = side(last, ratio * along, ratio * narrow.end(out));
        return [ratio * out, along, wide_last, start + last];
    }
    // the two corners of the narrow slice
    let mut near = atan2f(y, x);
    if angle >= from - outer && angle < TAU - last {
        near = -(near + 2.0 * last);
    }
    let reach = sinf(near) * middle[1] + cosf(near) * middle[0];
    let edge = reach + root(reach * reach + radius * radius - middle[0] * middle[0] - middle[1] * middle[1]);
    let out = over(long, edge);
    if near >= 0.0 {
        let along = side(
            half,
            beside.along(long, near),
            beside.share(ratio * out, long, near),
        );
        return [ratio * out, along, wide, start + half];
    }
    let along = match much {
        1.0 => side(last, ratio * (last + near), ratio * last),
        _ => side(
            last,
            ratio * narrow.along(long, near),
            ratio * narrow.share(out, long, near),
        ),
    };
    [ratio * out, along, wide_last, start + last]
}
