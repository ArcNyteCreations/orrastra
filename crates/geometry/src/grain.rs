// SPDX-License-Identifier: GPL-3.0-or-later
//! The chance that paint goes by: grain, spots and drips. The same numbers as in the old app, so that a rule wears off the same edges.

use std::f32::consts::TAU;

/// Which number of [`spots`] is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpotPart {
    /// How far to the middle of the nearest spot.
    Middle,
    /// How far the next one is behind it: 0 on the border between two.
    Border,
    /// A chance of its own for each spot.
    Shade,
}

/// 0 up to 1, always the same for the same whole numbers.
fn chance([x, y, z]: [i32; 3], seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x9e37_79b1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h & 0xff_ffff) as f32 / 16_777_216.0
}

/// Smooth chance, 0 to 1, with a number of its own at every whole place.
pub(crate) fn grain(p: [f32; 3], seed: u32) -> f32 {
    let low = p.map(|x| x.floor() as i32);
    let part = p.map(|x| {
        let f = x - x.floor();
        f * f * (3.0 - 2.0 * f)
    });
    let mut sum = 0.0;
    for corner in 0..8 {
        let up = [corner >> 2 & 1, corner >> 1 & 1, corner & 1];
        let much: f32 = (0..3).map(|k| [1.0 - part[k], part[k]][up[k] as usize]).product();
        sum += much * chance(std::array::from_fn(|k| low[k].wrapping_add(up[k])), seed);
    }
    sum
}

/// Spots around a place in each cell, `random` 0 to 1 away from its middle.
pub(crate) fn spots(p: [f32; 3], random: f32, seed: u32, gives: SpotPart) -> f32 {
    let cell = p.map(|x| x.floor() as i32);
    let (mut near, mut next, mut of) = (9.0_f32, 9.0_f32, cell);
    for i in 0..27 {
        let q = [i / 9, i / 3 % 3, i % 3];
        let q: [i32; 3] = std::array::from_fn(|k| cell[k].wrapping_add(q[k] - 1));
        let far = |k: usize| {
            let off = chance(q, seed.wrapping_add(7 * k as u32)) - 0.5;
            q[k] as f32 + 0.5 + random * off - p[k]
        };
        let d = (0..3).map(|k| far(k) * far(k)).sum::<f32>().sqrt();
        if d < near {
            (next, near, of) = (near, d, q);
        } else {
            next = next.min(d);
        }
    }
    match gives {
        SpotPart::Middle => near.clamp(0.0, 1.0),
        SpotPart::Border => (next - near).clamp(0.0, 1.0),
        SpotPart::Shade => chance(of, seed.wrapping_add(91)),
    }
}

/// What [`drips`] goes by.
pub(crate) struct Runs {
    /// How many of the places where one may be have one, 0 to 1.
    pub amount: f32,
    /// How far they sway, in widths.
    pub wander: f32,
    pub length: f32,
    pub width: f32,
    /// Each starts at 0, and there is none below it.
    pub from_edges: bool,
}

/// Runs down a wall, 0 to 1: strongest where each starts, thinner and weaker as it goes, with a round end. `p` is across, across
/// and down, `wall` which way the wall faces, seen from above.
///
/// What lies across is cut into cells three widths wide. Each may hold a line of runs, one under the other, that starts at a height of
/// its own, or a single one from the edge above.
pub(crate) fn drips(p: [f32; 3], wall: [f32; 2], runs: &Runs, seed: u32) -> f32 {
    let Runs {
        amount,
        wander,
        length,
        width,
        from_edges,
    } = *runs;
    let long = (wall[0] * wall[0] + wall[1] * wall[1]).sqrt().max(1e-9);
    let wall = wall.map(|x| x / long);
    let (cell, pitch, down) = (3.0 * width, 1.6 * length, p[2]);
    let first = [p[0], p[1]].map(|x| (x / cell).floor() as i32);
    let mut most = 0.0_f32;
    for i in 0..9 {
        let k = [first[0].wrapping_add(i / 3 - 1), first[1].wrapping_add(i % 3 - 1)];
        let own = |j: u32| chance([k[0], k[1], 0], seed.wrapping_add(17 * j));
        let s = down / pitch + if from_edges { 0.0 } else { own(2) };
        let run = s.floor();
        let of_run = |j: u32| chance([k[0], k[1], run as i32], seed.wrapping_add(101 + 17 * j));
        if of_run(0) >= amount || from_edges && run > 0.0 {
            continue;
        }
        let reaches = length * (0.35 + 0.65 * of_run(1));
        let x = (s - run) * pitch / reaches; // 0 where it starts, 1 where it ends
        let turned = |by: f32, j: u32| down / (by * width) + TAU * own(j);
        let sway = [libm::sinf(turned(6.0, 3)), libm::cosf(turned(7.3, 2))];
        let off: [f32; 2] = std::array::from_fn(|a| {
            let middle = (k[a] as f32 + 0.2 + 0.6 * own(a as u32)) * cell + wander * width * sway[a];
            p[a] - middle
        });
        // a line well in front of the wall or behind it isn't on it
        let away = (off[0] * wall[0] + off[1] * wall[1]).abs() / cell;
        let side = off[1] * wall[0] - off[0] * wall[1];
        let along = x.clamp(0.0, 1.0);
        let half = 0.5 * width * (0.6 + 0.8 * of_run(2)) * (1.0 - 0.45 * along);
        let past = (x - 1.0).max(0.0) * reaches;
        let edge = (half - (side * side + past * past).sqrt()) / (0.35 * width) + 0.5;
        let much = (3.0 - 4.0 * away).clamp(0.0, 1.0) * edge.clamp(0.0, 1.0) * (1.0 - 0.6 * along);
        most = most.max(much);
    }
    most
}
