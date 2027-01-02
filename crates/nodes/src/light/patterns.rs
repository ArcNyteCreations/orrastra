// SPDX-License-Identifier: GPL-3.0-or-later
//! Patterns for light to go through, drawn from the bottom up: 1 lets all through. Each goes on without a seam at its edges.

use orrastra_geometry::{Dots, Picture};

const SIDE: usize = 512;
/// Each dot is the mean of so many squared.
const FINE: usize = 3;

/// A number from 0 to 1 that is always the same for the same place.
fn chance(x: i64, y: i64, seed: u64) -> f64 {
    let mut h = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (x as u64) << 32 ^ y as u64;
    for _ in 0..2 {
        h = (h ^ h >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ h >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        h ^= h >> 31;
    }
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// Smooth hills from 0 to 1, `many` across.
fn hills([x, y]: [f64; 2], many: i64, seed: u64) -> f64 {
    let (x, y) = (x * many as f64, y * many as f64);
    let (i, j) = (x.floor() as i64, y.floor() as i64);
    let ease = |t: f64| t * t * (3.0 - 2.0 * t);
    let (a, b) = (ease(x - x.floor()), ease(y - y.floor()));
    let of = |i: i64, j: i64| chance(i.rem_euclid(many), j.rem_euclid(many), seed);
    (of(i, j) * (1.0 - a) + of(i + 1, j) * a) * (1.0 - b) + (of(i, j + 1) * (1.0 - a) + of(i + 1, j + 1) * a) * b
}

/// Hills on hills, `steps` times finer ones.
fn rough(at: [f64; 2], many: i64, steps: u32, seed: u64) -> f64 {
    let (sum, all) = (0..steps).fold((0.0, 0.0), |(sum, all), k| {
        let by = 0.5_f64.powi(k as i32);
        (sum + by * hills(at, many << k, seed + u64::from(k)), all + by)
    });
    sum / all
}

fn rises(from: f64, to: f64, x: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lit(is: bool) -> f64 {
    f64::from(u8::from(is))
}

/// One by name; an unknown one lets all through.
pub fn drawn(of: &str) -> Picture {
    let cell = |x: f64, many: f64| (x * many).rem_euclid(1.0);
    let of_place: &dyn Fn([f64; 2]) -> f64 = match of {
        // two by three panes in a frame
        "window" => &|[x, y]| {
            let pane = |x: f64, many: f64, bar: f64| {
                let at = (x - 0.04) / 0.92;
                (0.0..1.0).contains(&at) && (bar..1.0 - bar).contains(&cell(at, many))
            };
            lit(pane(x, 2.0, 0.035) && pane(y, 3.0, 0.05))
        },
        "blinds" => &|[_, y]| lit(cell(y, 14.0) > 0.45),
        "bars" => &|[x, _]| lit((0.12..0.88).contains(&cell(x, 7.0))),
        "grid" => &|[x, y]| lit([x, y].iter().all(|x| (0.1..0.9).contains(&cell(*x, 8.0)))),
        "dots" => &|[x, y]| {
            let row = (y * 10.0).floor();
            let [a, b] = [cell(x + (row % 2.0) * 0.05, 10.0), cell(y, 10.0)].map(|x| x - 0.5);
            lit(a.hypot(b) < 0.3)
        },
        "breakup" => &|at| rises(0.47, 0.53, rough(at, 6, 4, 11)),
        "clouds" => &|at| 1.0 - 0.85 * rises(0.42, 0.68, rough(at, 3, 6, 23)),
        // thin bright lines where hills meet valleys, as light under moving water
        "water" => &|[x, y]| {
            let bent = [
                x + 0.06 * (hills([x, y], 5, 31) - 0.5),
                y + 0.06 * (hills([x, y], 5, 37) - 0.5),
            ];
            let line = |many, seed| (1.0 - (2.0 * hills(bent, many, seed) - 1.0).abs()).powi(5);
            0.15 + 0.85 * (line(7, 41) + 0.7 * line(11, 43)).min(1.0)
        },
        "gradient" => &|[_, y]| y,
        "leaves" => return leaves(false),
        "branches" => return leaves(true),
        _ => &|_| 1.0,
    };
    let dot = |n: usize| {
        let place = |i: usize, k: usize| (i as f64 + (k as f64 + 0.5) / FINE as f64) / SIDE as f64;
        let all = (0..FINE * FINE).map(|k| of_place([place(n % SIDE, k % FINE), place(n / SIDE, k / FINE)]));
        [(all.sum::<f64>() / (FINE * FINE) as f64) as f32; 4]
    };
    Picture::new(SIDE, Dots::Reals((0..SIDE * SIDE).map(dot).collect()))
}

/// The shadow of a tree.
fn leaves(with_twigs: bool) -> Picture {
    let side = SIDE * FINE;
    let mut dark = vec![false; side * side];
    // what `is_in` of a place from the middle, no farther from it than `reach`
    let mut shade = |[x, y]: [f64; 2], reach: f64, is_in: &dyn Fn([f64; 2]) -> bool| {
        let (many, middle) = (
            (reach * side as f64).ceil() as i64,
            [x, y].map(|x| (x * side as f64).floor() as i64),
        );
        for j in -many..=many {
            for i in -many..=many {
                if is_in([i, j].map(|i| i as f64 / side as f64)) {
                    let [i, j] = [middle[0] + i, middle[1] + j].map(|i| i.rem_euclid(side as i64) as usize);
                    dark[j * side + i] = true;
                }
            }
        }
    };
    let mut leaf = |at: [f64; 2], turn: f64, long: f64| {
        let (sin, cos) = turn.sin_cos();
        shade(at, long, &|[x, y]| {
            let (u, v) = ((x * cos + y * sin) / long, (y * cos - x * sin) / long);
            // widest a little before its middle, and pointed
            u.abs() < 1.0 && v.abs() < 0.42 * (1.0 - u * u) * (1.0 - 0.35 * u)
        });
    };
    let many = if with_twigs { 9 } else { 150 };
    for n in 0..many {
        let of = |k: i64| chance(n, k, if with_twigs { 53 } else { 47 });
        if !with_twigs {
            leaf([of(0), of(1)], of(2) * std::f64::consts::TAU, 0.03 + 0.035 * of(3));
            continue;
        }
        // a twig that bends, thinner to its end, with a leaf here and there
        let (mut at, mut turn) = ([of(0), of(1)], of(2) * std::f64::consts::TAU);
        let bends = (of(3) - 0.5) * 0.06;
        for k in 0..180 {
            let thin = 0.009 * (1.0 - f64::from(k) / 230.0);
            at = [at[0] + 0.0037 * turn.cos(), at[1] + 0.0037 * turn.sin()];
            turn += bends / 3.0 + 0.15 * (chance(n, 10 + i64::from(k), 59) - 0.5);
            if k % 18 == 9 {
                let side = if k % 36 == 9 { 1.0 } else { -1.0 };
                let to = turn + side * 0.9;
                leaf([at[0] + 0.03 * to.cos(), at[1] + 0.03 * to.sin()], to, 0.032);
            }
            // a ball is a leaf as wide as it is long, drawn as a few
            (0..4).for_each(|q| leaf(at, f64::from(q) * 0.785, thin * 1.6));
        }
    }
    let dot = |n: usize| {
        let from = [n % SIDE * FINE, n / SIDE * FINE];
        let all = (0..FINE * FINE).filter(|k| !dark[(from[1] + k / FINE) * side + from[0] + k % FINE]);
        [all.count() as f32 / (FINE * FINE) as f32; 4]
    };
    Picture::new(SIDE, Dots::Reals((0..SIDE * SIDE).map(dot).collect()))
}

/// Blurred: at 1 over a quarter of its width. Where it does not repeat, the dark around it gets in.
pub fn softer(picture: &Picture, soft: f64, repeats: bool) -> Picture {
    let [wide, high] = picture.size();
    let mut all: Vec<[f32; 4]> = picture.light().collect();
    // thrice the mean of a stretch is nearly a bell
    let reach = (soft.clamp(0.0, 1.0) * 0.25 * wide as f64 / 4.0).round() as i64;
    if reach == 0 {
        return Picture::new(wide, Dots::Reals(all));
    }
    for turn in 0..6 {
        let (many, step, lines, next) = if turn % 2 == 0 {
            (wide, 1, high, wide)
        } else {
            (high, wide, wide, 1)
        };
        for line in 0..lines {
            let of: Vec<[f32; 4]> = (0..many).map(|i| all[line * next + i * step]).collect();
            let at = |i: i64| match repeats {
                true => of[i.rem_euclid(many as i64) as usize],
                false => usize::try_from(i)
                    .ok()
                    .and_then(|i| of.get(i))
                    .copied()
                    .unwrap_or([0.0; 4]),
            };
            let mut sum = [0.0f64; 4];
            (-reach..=reach).for_each(|i| (0..4).for_each(|k| sum[k] += f64::from(at(i)[k])));
            for i in 0..many {
                all[line * next + i * step] = sum.map(|x| (x / (2 * reach + 1) as f64) as f32);
                let (new, old) = (at(i as i64 + reach + 1), at(i as i64 - reach));
                (0..4).for_each(|k| sum[k] += f64::from(new[k]) - f64::from(old[k]));
            }
        }
    }
    Picture::new(wide, Dots::Reals(all))
}
