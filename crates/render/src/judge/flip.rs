// SPDX-License-Identifier: GPL-3.0-or-later
//! FLIP: how different two pictures look to someone who flips between them, 0 to 1 for each pixel. After Andersson and
//! others, "FLIP: A Difference Evaluator for Alternating Images" (2020); `tests/judge.rs` holds it to NVIDIA's own program.

use std::f32::consts::PI;
use std::thread;

use anyhow::Result;

use super::Picture;

/// Pixels in one degree of what the eye sees: a 4K screen 70 cm wide, from 70 cm away.
const PIXELS_PER_DEGREE: f32 = 67.020_64;
/// The side of a tile, in pixels.
const TILE: usize = 16;

/// How different two pictures look, pixel by pixel.
pub struct Map {
    pub size: [usize; 2],
    pub values: Vec<f32>,
}

/// A map in three numbers. The mean says how the whole looks; a lost scratch hardly moves it, but does move the others.
#[derive(Clone, Copy, Debug)]
pub struct Score {
    pub mean: f32,
    /// 99 of 100 pixels are at most this different.
    pub p99: f32,
    /// The mean of the worst square of 16 x 16 pixels, and its top left corner.
    pub worst_tile: f32,
    pub at: [usize; 2],
}

/// The most that two pictures may differ and still count as the same.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub mean: f32,
    pub p99: f32,
    pub worst_tile: f32,
}

impl Limits {
    /// What a shortcut may differ by from a long reference. A person who looks for it may still tell them apart, so blind pairs come after.
    pub const SHORTCUT: Limits = Limits {
        mean: 0.02,
        p99: 0.08,
        worst_tile: 0.04,
    };

    /// All of them so many times as large.
    pub fn times(self, by: f32) -> Limits {
        Limits {
            mean: self.mean * by,
            p99: self.p99 * by,
            worst_tile: self.worst_tile * by,
        }
    }

    /// What of a score is over, in words. Empty: the same.
    pub fn broken_by(&self, score: &Score) -> Vec<String> {
        let place = format!("the worst tile, at {}, {},", score.at[0], score.at[1]);
        [
            ("the mean", score.mean, self.mean),
            ("the 99th of 100", score.p99, self.p99),
            (&place, score.worst_tile, self.worst_tile),
        ]
        .into_iter()
        .filter(|(_, is, most)| is > most)
        .map(|(what, is, most)| format!("{what} is {is:.4}, over {most:.4}"))
        .collect()
    }
}

impl Map {
    pub fn score(&self) -> Score {
        let mut sorted = self.values.clone();
        let nth = (sorted.len() * 99).div_ceil(100) - 1;
        let p99 = *sorted.select_nth_unstable_by(nth, f32::total_cmp).1;
        let (worst_tile, at) = self.worst([TILE; 2], TILE / 2, &[]).expect("a picture has a tile");
        Score {
            mean: mean(self.values.iter().copied()),
            p99,
            worst_tile,
            at,
        }
    }

    /// The window of `size` with the highest mean, and its corner, trying a place every `step` pixels, and the edges.
    /// Leaves out windows that touch one of `taken`.
    pub(super) fn worst(&self, size: [usize; 2], step: usize, taken: &[[usize; 2]]) -> Option<(f32, [usize; 2])> {
        let size = [size[0].min(self.size[0]), size[1].min(self.size[1])];
        let last = [self.size[0] - size[0], self.size[1] - size[1]];
        let starts = |axis: usize| (0..last[axis]).step_by(step).chain([last[axis]]);
        let is_free = |x: usize, y: usize| {
            taken
                .iter()
                .all(|t| x.abs_diff(t[0]) >= size[0] || y.abs_diff(t[1]) >= size[1])
        };
        let mut worst: Option<(f32, [usize; 2])> = None;
        // sums over everything above and left of a pixel, so that a large window costs no more than a small one
        let width = self.size[0] + 1;
        let mut sums = vec![0.0f64; width * (self.size[1] + 1)];
        for (y, row) in self.values.chunks_exact(self.size[0]).enumerate() {
            let mut along = 0.0;
            for (x, v) in row.iter().enumerate() {
                along += f64::from(*v);
                sums[(y + 1) * width + x + 1] = sums[y * width + x + 1] + along;
            }
        }
        for y in starts(1) {
            for x in starts(0).filter(|x| is_free(*x, y)) {
                let sum = |x: usize, y: usize| sums[y * width + x];
                let [x1, y1] = [x + size[0], y + size[1]];
                let mean = ((sum(x1, y1) - sum(x, y1) - sum(x1, y) + sum(x, y)) / (size[0] * size[1]) as f64) as f32;
                if worst.is_none_or(|w| mean > w.0) {
                    worst = Some((mean, [x, y]));
                }
            }
        }
        worst
    }
}

pub(super) fn mean(values: impl ExactSizeIterator<Item = f32>) -> f32 {
    let count = values.len() as f64;
    (values.map(f64::from).sum::<f64>() / count) as f32
}

/// Light over 1 is cut off, as on a screen.
pub fn flip(reference: &Picture, test: &Picture) -> Result<Map> {
    reference.ensure_same_size(test)?;
    let (one, other) = thread::scope(|s| {
        let one = s.spawn(|| (seen(reference), features(reference)));
        (
            (seen(test), features(test)),
            one.join().expect("measuring one picture failed"),
        )
    });
    let most = largest();
    let values = (0..one.0.len())
        .map(|i| {
            let color = scaled(distance(minus(one.0[i], other.0[i])), most);
            let feature = (one.1[i][0] - other.1[i][0])
                .abs()
                .max((one.1[i][1] - other.1[i][1]).abs());
            color.powf(1.0 - (feature / 2f32.sqrt()).sqrt())
        })
        .collect();
    Ok(Map {
        size: reference.size(),
        values,
    })
}

/// A picture as the eye takes it in from its distance: fine detail smoothed away, colors finer than brightness, in a space where
/// distances are about as large as they look, and colors count less in the dark.
pub(super) fn seen(picture: &Picture) -> Vec<[f32; 3]> {
    let opponent: Vec<[f32; 3]> = picture
        .pixels()
        .iter()
        .map(|p| {
            let xyz = times(&TO_XYZ, p.map(|v| v.clamp(0.0, 1.0)));
            let [x, y, z] = [0, 1, 2].map(|i| xyz[i] / WHITE[i]);
            [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
        })
        .collect();
    // How the eye's sharpness falls off, as sums of bells: for brightness, red to green, and blue to yellow.
    let reach = (3.0 * (0.04 / (2.0 * PI * PI)).sqrt() * PIXELS_PER_DEGREE).ceil() as i32;
    let bell = |b: f32| kernel(reach, |x| falling(x, b));
    let [bright, red, blue, wide] = [0.0047, 0.0053, 0.04, 0.025].map(bell);
    let share =
        |a: f32, b: f32| a * (PI / b).sqrt() * (-reach..=reach).map(|x| falling(x as f32, b)).sum::<f32>().powi(2);
    let (blue_share, wide_share) = (share(34.1, 0.04), share(13.5, 0.025));
    let blue_share = blue_share / (blue_share + wide_share);
    let channel = |c: usize| opponent.iter().map(|p| p[c]).collect::<Vec<f32>>();
    let size = picture.size();
    let y = blurred(&channel(0), size, &bright, &bright);
    let cx = blurred(&channel(1), size, &red, &red);
    let yellow = channel(2);
    let (a, b) = (
        blurred(&yellow, size, &blue, &blue),
        blurred(&yellow, size, &wide, &wide),
    );
    (0..y.len())
        .map(|i| {
            let level = (y[i] + 16.0) / 116.0;
            let z = level - (a[i] * blue_share + b[i] * (1.0 - blue_share)) / 200.0;
            let xyz = [(level + cx[i] / 500.0) * WHITE[0], level * WHITE[1], z * WHITE[2]];
            adapted(times(&FROM_XYZ, xyz).map(|v| v.clamp(0.0, 1.0)))
        })
        .collect()
}

/// How strong the edges and the points of a picture are, pixel by pixel.
fn features(picture: &Picture) -> Vec<[f32; 2]> {
    let bright: Vec<f32> = picture
        .pixels()
        .iter()
        .map(|p| times(&TO_XYZ, p.map(|v| v.clamp(0.0, 1.0)))[1] / WHITE[1])
        .collect();
    let spread = 0.5 * 0.082 * PIXELS_PER_DEGREE;
    let reach = (3.0 * spread).ceil() as i32;
    let bell = move |x: f32| (-x * x / (2.0 * spread * spread)).exp();
    let across = kernel(reach, bell);
    let edge = kernel(reach, move |x| -x * bell(x));
    let point = kernel(reach, move |x| (x * x / (spread * spread) - 1.0) * bell(x));
    let size = picture.size();
    let strength = |k: &[f32]| {
        let (x, y) = (blurred(&bright, size, k, &across), blurred(&bright, size, &across, k));
        x.into_iter().zip(y).map(|(x, y)| x.hypot(y)).collect::<Vec<f32>>()
    };
    strength(&edge)
        .into_iter()
        .zip(strength(&point))
        .map(|(e, p)| [e, p])
        .collect()
}

/// A bell over the distance from its middle, in pixels.
fn falling(x: f32, b: f32) -> f32 {
    (-(PI * x / PIXELS_PER_DEGREE).powi(2) / b).exp()
}

/// Weights whose positive ones add up to 1, and whose negative ones, if any, to -1.
fn kernel(reach: i32, f: impl Fn(f32) -> f32) -> Vec<f32> {
    let raw: Vec<f32> = (-reach..=reach).map(|x| f(x as f32)).collect();
    let up: f32 = raw.iter().filter(|v| **v > 0.0).sum();
    let down: f32 = -raw.iter().filter(|v| **v < 0.0).sum::<f32>();
    raw.into_iter()
        .map(|v| {
            if v > 0.0 {
                v / up
            } else {
                v / down.max(f32::MIN_POSITIVE)
            }
        })
        .collect()
}

/// With the weights `along` each row and `down` each column. Beyond the edge the last pixel goes on.
fn blurred(from: &[f32], [width, height]: [usize; 2], along: &[f32], down: &[f32]) -> Vec<f32> {
    let place = |i: usize, k: usize, reach: usize, count: usize| (i + k).saturating_sub(reach).min(count - 1);
    let mut rows = vec![0.0; from.len()];
    in_rows(&mut rows, width, |y, out| {
        let row = &from[y * width..][..width];
        for (x, out) in out.iter_mut().enumerate() {
            *out = along
                .iter()
                .enumerate()
                .map(|(k, w)| w * row[place(x, k, along.len() / 2, width)])
                .sum();
        }
    });
    let mut both = vec![0.0; from.len()];
    in_rows(&mut both, width, |y, out| {
        for (k, w) in down.iter().enumerate() {
            let row = &rows[place(y, k, down.len() / 2, height) * width..][..width];
            out.iter_mut().zip(row).for_each(|(out, v)| *out += w * v);
        }
    });
    both
}

/// Fills a picture row by row, on several threads.
fn in_rows(out: &mut [f32], width: usize, fill: impl Fn(usize, &mut [f32]) + Sync) {
    let height = out.len() / width;
    let share = height
        .div_ceil(thread::available_parallelism().map_or(4, usize::from).min(16))
        .max(32);
    let fill = &fill;
    thread::scope(|s| {
        for (part, rows) in out.chunks_mut(share * width).enumerate() {
            s.spawn(move || {
                rows.chunks_exact_mut(width)
                    .enumerate()
                    .for_each(|(y, row)| fill(part * share + y, row))
            });
        }
    });
}

/// From light to the space of `seen`: CIE Lab, with less color in the dark (the Hunt effect).
fn adapted(light: [f32; 3]) -> [f32; 3] {
    let xyz = times(&TO_XYZ, light);
    let curve = |v: f32| {
        if v > 0.008_856_452 {
            v.cbrt()
        } else {
            v * 7.787_037 + 16.0 / 116.0
        }
    };
    let [x, y, z] = [0, 1, 2].map(|i| curve(xyz[i] / WHITE[i]));
    let bright = 116.0 * y - 16.0;
    [bright, 0.01 * bright * 500.0 * (x - y), 0.01 * bright * 200.0 * (y - z)]
}

pub(super) fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn distance(d: [f32; 3]) -> f32 {
    (d[0].abs() + d[1].hypot(d[2])).powf(0.7)
}

/// The largest distance there is between two colors of a screen: from green to blue.
pub(super) fn largest() -> f32 {
    distance(minus(adapted([0.0, 1.0, 0.0]), adapted([0.0, 0.0, 1.0])))
}

/// A distance as 0 to 1. The first 4 tenths take up nearly all of it: beyond them, two colors are just different.
pub(super) fn scaled(distance: f32, largest: f32) -> f32 {
    let knee = 0.4 * largest;
    if distance < knee {
        distance * 0.95 / knee
    } else {
        0.95 + (distance - knee) / (largest - knee) * 0.05
    }
}

/// From the light of an sRGB screen to XYZ, and the white of such a screen there.
const TO_XYZ: [[f32; 3]; 3] = [
    [0.412_386_56, 0.357_591_5, 0.180_450_5],
    [0.212_636_82, 0.715_183, 0.072_180_2],
    [0.019_330_62, 0.119_197_16, 0.950_372_6],
];
const FROM_XYZ: [[f32; 3]; 3] = [
    [3.241_003_2, -1.537_399, -0.498_615_9],
    [-0.969_224_3, 1.875_93, 0.041_554_23],
    [0.055_639_42, -0.204_011_21, 1.057_149],
];
const WHITE: [f32; 3] = [0.950_428_55, 1.0, 1.088_900_4];

fn times(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}
