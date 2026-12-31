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

/// What the seeds of the three numbers of a noise are apart.
pub const SEEDS: [f32; 3] = [0.0, 101.0, 202.0];

/// Smooth noise in place and time, -1 to 1: finer and finer on top of each other, `octaves` (1 to 8) of them, each half as big
/// and half as strong as the one before. For `N` rows side by side: the processor does several of 16 at once.
/// `S` seeds in the same places cost little more than one.
pub fn noise<const N: usize, const S: usize>(
    p: [[f32; N]; 3],
    time: [f32; N],
    octaves: [f32; N],
    seeds: [[f32; N]; S],
) -> [[f32; N]; S] {
    let octaves = octaves.map(many);
    let (mut sum, mut fine) = ([[0.0; N]; S], 1.0);
    for o in 0..octaves.into_iter().max().unwrap_or(1) {
        let place = [p[0], p[1], p[2], time].map(|x| x.map(|x| x * fine));
        let made = value(&place, &seeds.map(|s| s.map(|seed| seed + 37.0 * o as f32)));
        for (sum, made) in sum.iter_mut().zip(made) {
            for i in 0..N {
                sum[i] += if o < octaves[i] { made[i] * (1.0 / fine) } else { 0.0 };
            }
        }
        fine *= 2.0;
    }
    sum
}

/// Whirls that nothing piles up in: what the slopes of three noises turn round.
pub fn curl(p: [f32; 3], time: f32, octaves: f32, seed: f32) -> [f32; 3] {
    let (mut sum, mut fine) = ([0.0; 3], 1.0);
    for o in 0..many(octaves) {
        let seed = seed + 37.0 * o as f32;
        let [a, b, c] = SEEDS.map(|k| slope(p.map(|x| x * fine), time * fine, seed + k));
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

const TIMES: [u32; 4] = [73_856_093, 19_349_663, 83_492_791, 39_916_801];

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

/// The noise itself, for many rows. The same as going round the corners of a [`Cell`], in the same order.
fn value<const N: usize, const S: usize>(place: &[[f32; N]; 4], seeds: &[[f32; N]; S]) -> [[f32; N]; S] {
    let mut inside = [[0.0; N]; 4];
    let mut hash = [[[0u32; N]; 2]; 4]; // by axis: of the lower and the higher corners
    let mut weight = [[[0.0; N]; 2]; 4];
    for a in 0..4 {
        for i in 0..N {
            let x = place[a][i] + 0.0;
            let held = x.clamp(-2.0e9, 2.0e9);
            let near = held as i32;
            let near = near - i32::from(near as f32 > held);
            // from here on a number of 32 bits has nothing behind the point
            let low = if x.abs() < 8_388_608.0 { near as f32 } else { x };
            let f = x - low;
            let q = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
            inside[a][i] = f;
            weight[a][0][i] = 1.0 - q;
            weight[a][1][i] = q;
            hash[a][0][i] = (near as u32).wrapping_mul(TIMES[a]);
            hash[a][1][i] = hash[a][0][i].wrapping_add(TIMES[a]);
        }
    }
    let seeds = seeds.map(|s| s.map(|seed| whole(seed).wrapping_mul(0x9e37_79b9)));
    let mut sum = [[0.0; N]; S];
    // while time stands still, the 8 later corners count nothing
    let corners = if weight[3][1].iter().all(|w| *w == 0.0) { 8 } else { 16 };
    for k in 0..corners {
        let high = [k & 1, k >> 1 & 1, k >> 2 & 1, k >> 3];
        let [h0, h1, h2, h3]: [&[u32; N]; 4] = std::array::from_fn(|a| &hash[a][high[a]]);
        let [w0, w1, w2, w3]: [&[f32; N]; 4] = std::array::from_fn(|a| &weight[a][high[a]]);
        let from = high.map(|h| h as f32);
        let (mut hash, mut weight) = ([0; N], [0.0; N]);
        for i in 0..N {
            hash[i] = h0[i] ^ h1[i] ^ h2[i] ^ h3[i];
            weight[i] = w0[i] * w1[i] * w2[i] * w3[i];
        }
        for (sum, seed) in sum.iter_mut().zip(&seeds) {
            for i in 0..N {
                let hash = stirred(seed[i] ^ hash[i]);
                let way = |a: usize| (hash >> (8 * a) & 255) as i32 as f32 * (2.0 / 255.0) - 1.0;
                let rise = |a: usize| way(a) * (inside[a][i] - from[a]);
                sum[i] += weight[i] * (rise(0) + rise(1) + rise(2) + rise(3));
            }
        }
    }
    sum.map(|sum| sum.map(|x: f32| x.clamp(-1.0, 1.0)))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// One corner after the other, as it is written down in the old app.
    fn plain(p: [f32; 3], time: f32, seed: f32) -> f32 {
        let cell = Cell::new(p, time, seed);
        let part = |k| cell.weights(k).iter().product::<f32>() * cell.corner(k).1;
        (0..16).map(part).sum::<f32>().clamp(-1.0, 1.0)
    }

    #[test]
    fn many_rows_at_once_give_the_same_numbers() {
        let edges = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.5,
            -3.25,
            8_388_607.5,
            -8_388_609.0,
            3e9,
            -1e30,
            1e-30,
        ];
        for i in 0..2000 {
            let at = |k: usize| {
                std::array::from_fn(|n| {
                    edges
                        .get((i * 7 + n * k) % 40)
                        .copied()
                        .unwrap_or(rand(&[i as f32, n as f32], 1.0, k as u32) * 40.0 - 20.0)
                })
            };
            let (p, seed): ([[f32; 16]; 3], [f32; 16]) = ([at(1), at(2), at(3)], at(5));
            let time = if i % 2 == 0 { [i as f32; 16] } else { at(4) };
            let [made] = noise(p, time, [1.0; 16], [seed]);
            for n in 0..16 {
                let known = plain(p.map(|x| x[n]), time[n], seed[n]);
                assert_eq!(made[n], known, "{:?} {} {}", p.map(|x| x[n]), time[n], seed[n]);
            }
        }
    }
}
