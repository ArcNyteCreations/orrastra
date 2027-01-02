// SPDX-License-Identifier: GPL-3.0-or-later
//! The plane of plane.py as the processor's half of the surfaces has it.

use orrastra_render::{Material, Spot};

type P = [f64; 3];

fn dot(a: P, b: P) -> f64 {
    (0..3).map(|k| a[k] * b[k]).sum()
}

fn unit(a: P) -> P {
    a.map(|x| x / dot(a, a).sqrt())
}

/// The light from everywhere: as in render.py.
fn world(way: P) -> P {
    let slope = 0.6 + dot(way, [0.4, -0.2, 0.3]);
    let above = dot(way, unit([0.3, 0.6, 0.74])).max(0.0).powi(40);
    let below = dot(way, unit([-0.2, 0.5, -0.84])).max(0.0).powi(20);
    std::array::from_fn(|k| slope * [0.4, 0.5, 0.7][k] + above * [8.0, 7.0, 5.0][k] + below * [2.0, 4.0, 5.0][k])
}

const SIZE: [usize; 2] = [12, 8];
pub const NUMBERS: usize = SIZE[0] * SIZE[1] * 3;
/// Rays of each pixel. A mixture is asked 64 times which of its surfaces it is.
const SAMPLES: [u32; 2] = [1024, 4096];
const PICKS: [u32; 2] = [1, 64];

/// The camera of render.py, seen from the side where the plane is.
fn spot(pixel: usize, front: bool) -> Spot {
    let side = if front { 1.0 } else { -1.0 };
    let at = [0.4, -1.0, 0.8 * side];
    let back = unit(std::array::from_fn(|k| at[k] - [0.3, 0.2, 0.0][k]));
    // up in the picture is the world's y, as far as it can be: Blender's to_track_quat("-Z", "Y") keeps the world's z up instead
    let right = unit([-back[1], back[0], 0.0]);
    let up = [
        back[1] * right[2] - back[2] * right[1],
        back[2] * right[0] - back[0] * right[2],
        back[0] * right[1] - back[1] * right[0],
    ];
    let half = 0.5_f64.tan();
    let x = (2.0 * ((pixel % SIZE[0]) as f64 + 0.5) / SIZE[0] as f64 - 1.0) * half;
    let y = (1.0 - 2.0 * ((pixel / SIZE[0]) as f64 + 0.5) / SIZE[1] as f64) * half * SIZE[1] as f64 / SIZE[0] as f64;
    let way = unit(std::array::from_fn(|k| x * right[k] + y * up[k] - back[k]));
    let far = -at[2] / way[2];
    Spot {
        place: std::array::from_fn(|k| at[k] + far * way[k]),
        up: [0.0, 0.0, side],
        eye: way.map(|w| -w),
        wide: 1.0e-4,
        inside: !front,
        seen: true,
        pick: 0.0,
        outside: 1.0,
    }
}

fn picture(material: &Material, front: bool) -> Vec<P> {
    let mixed = usize::from(material.mixture.is_some());
    let (samples, picks) = (SAMPLES[mixed], PICKS[mixed]);
    let one = |pixel| {
        let of = |pick| {
            material.at(&Spot {
                pick,
                ..spot(pixel, front)
            })
        };
        let all: Vec<_> = (0..picks)
            .map(|k| of((f64::from(k) + 0.5) / f64::from(picks)))
            .collect();
        let mut sum = all[0].glow;
        for (i, surface) in (0..samples).zip(all.iter().cycle()) {
            // spread evenly over all three numbers
            let u = [0.8191725133961645, 0.6710436067037893, 0.5497004779019703]
                .map(|step| (0.5 + step * f64::from(i)).fract());
            if let Some(way) = surface.goes_on([u[0], u[1]], u[2]) {
                let light = world(way.to);
                for k in 0..3 {
                    sum[k] += light[k] * way.share[k] / f64::from(samples);
                }
            }
        }
        sum
    };
    (0..SIZE[0] * SIZE[1]).map(one).collect()
}

fn half(b: &[u8; 2]) -> f64 {
    let h = u16::from_le_bytes(*b);
    let (e, m) = (i32::from(h >> 10 & 31), f64::from(h & 1023) / 1024.0);
    if e == 0 {
        m * 2f64.powi(-14)
    } else {
        (1.0 + m) * 2f64.powi(e - 15)
    }
}

/// How far a picture of this material is from theirs, in % of its light: on the mean of all numbers, and at the worst one.
pub fn apart(name: &str, material: &Material, front: bool, theirs: &[u8]) -> [f64; 2] {
    let ours = picture(material, front);
    let theirs: Vec<f64> = theirs.as_chunks::<2>().0.iter().map(half).collect();
    let light = theirs.iter().sum::<f64>() / NUMBERS as f64;
    let apart: Vec<f64> = (ours.iter().flatten().zip(&theirs))
        .map(|(a, b)| (a - b) / light)
        .collect();
    let mean = apart.iter().map(|x| x.abs()).sum::<f64>() / NUMBERS as f64;
    let more = apart.iter().sum::<f64>() / NUMBERS as f64;
    let most = apart.iter().fold(0.0, |a: f64, b| a.max(b.abs()));
    let [mean, more, most] = [mean, more, most].map(|x| x * 100.0);
    println!("{name:26} {mean:6.2} % apart, {more:6.2} % brighter, at most {most:6.2} %");
    [mean, most]
}
