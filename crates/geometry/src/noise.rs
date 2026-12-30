// SPDX-License-Identifier: GPL-3.0-or-later
//! The noise of points: smooth chance over place and time, with 32-bit numbers and the same answers as in the old app.

/// Of a `seed`, `x` and more of the same kind: 0 up to 1, always the same for the same numbers. `k` gives several for one seed.
pub fn rand(x: &[f32], seed: f32, k: u32) -> f32 {
    let mut h = stirred(
        whole(seed)
            .wrapping_mul(0x9e37_79b9)
            .wrapping_add(k.wrapping_mul(0x7f4a_7c15)),
    );
    for x in x {
        // -0 counts as 0
        h = stirred(h ^ (x + 0.0).to_bits()).wrapping_add(0x632b_e59b);
    }
    (stirred(h) >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// Smooth noise in place and time, -1 to 1: finer and finer on top of each other, `octaves` (1 to 8) of them, each half as big
/// and half as strong as the one before.
pub fn noise(p: [f32; 3], time: f32, octaves: f32, seed: f32) -> f32 {
    let (mut sum, mut fine) = (0.0, 1.0);
    for o in 0..many(octaves) {
        sum += value(p.map(|x| x * fine), time * fine, seed + 37.0 * o as f32) * (1.0 / fine);
        fine *= 2.0;
    }
    sum
}

/// Whirls that nothing piles up in: what the slopes of three noises turn round.
pub fn curl(p: [f32; 3], time: f32, octaves: f32, seed: f32) -> [f32; 3] {
    let (mut sum, mut fine) = ([0.0; 3], 1.0);
    for o in 0..many(octaves) {
        let seed = seed + 37.0 * o as f32;
        let [a, b, c] = [0.0, 101.0, 202.0].map(|k| slope(p.map(|x| x * fine), time * fine, seed + k));
        let turn = [c[1] - b[2], a[2] - c[0], b[0] - a[1]];
        (0..3).for_each(|k| sum[k] += turn[k] * (1.0 / fine));
        fine *= 2.0;
    }
    sum
}

fn many(octaves: f32) -> u32 {
    octaves.floor().clamp(1.0, 8.0) as u32
}

fn whole(x: f32) -> u32 {
    x.clamp(-2.0e9, 2.0e9) as i32 as u32
}

/// The end of MurmurHash3.
fn stirred(mut h: u32) -> u32 {
    h = (h ^ (h >> 16)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// The 16 corners of the cell a place and time are in: the direction of each, and where the place is from there.
struct Cell {
    /// 0 to 1 inside the cell, in x, y, z and time.
    inside: [f32; 4],
    corner: [u32; 4],
    seed: u32,
}

impl Cell {
    fn new(p: [f32; 3], time: f32, seed: f32) -> Cell {
        let x = [p[0], p[1], p[2], time];
        Cell {
            inside: x.map(|x| x - x.floor()),
            corner: x.map(|x| whole(x.floor())),
            seed: whole(seed).wrapping_mul(0x9e37_79b9),
        }
    }

    /// The direction of corner `k`, and its value at the place.
    fn corner(&self, k: usize) -> ([f32; 4], f32) {
        const TIMES: [u32; 4] = [73_856_093, 19_349_663, 83_492_791, 39_916_801];
        let high = |a: usize| (k >> a & 1) as u32;
        let hash = (0..4).fold(self.seed, |h, a| {
            h ^ self.corner[a].wrapping_add(high(a)).wrapping_mul(TIMES[a])
        });
        let hash = stirred(hash);
        let way: [f32; 4] = std::array::from_fn(|a| (hash >> (8 * a) & 255) as f32 * (2.0 / 255.0) - 1.0);
        let value = (0..4).map(|a| way[a] * (self.inside[a] - high(a) as f32)).sum();
        (way, value)
    }

    /// How much corner `k` counts along each axis.
    fn weights(&self, k: usize) -> [f32; 4] {
        std::array::from_fn(|a| {
            let f = self.inside[a];
            let q = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
            if k >> a & 1 == 1 { q } else { 1.0 - q }
        })
    }
}

fn value(p: [f32; 3], time: f32, seed: f32) -> f32 {
    let cell = Cell::new(p, time, seed);
    let part = |k| cell.weights(k).iter().product::<f32>() * cell.corner(k).1;
    (0..16).map(part).sum::<f32>().clamp(-1.0, 1.0)
}

/// How the noise rises in x, y and z.
fn slope(p: [f32; 3], time: f32, seed: f32) -> [f32; 3] {
    let cell = Cell::new(p, time, seed);
    let rise = cell.inside.map(|f| 30.0 * f * f * (f * (f - 2.0) + 1.0));
    let mut sum = [0.0; 3];
    for k in 0..16 {
        let (weights, (way, value)) = (cell.weights(k), cell.corner(k));
        for a in 0..3 {
            let others: f32 = (0..4).filter(|b| *b != a).map(|b| weights[b]).product();
            let sign = if k >> a & 1 == 1 { rise[a] } else { -rise[a] };
            sum[a] += others * (weights[a] * way[a] + sign * value);
        }
    }
    sum
}
