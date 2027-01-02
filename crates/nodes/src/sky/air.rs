// SPDX-License-Identifier: GPL-3.0-or-later
//! The light of a clear sky, from what the sun's light does on its way through the air.
//!
//! Light is followed in four narrow colors (630, 560, 490 and 430 nm), which are enough for all others, and light that was scattered more
//! than once comes from a formula: Fernando García Liñán's model, with its numbers (fgarlin.com, "A Simple and Accurate Spectral Sky", and
//! his shader, MIT). Blender's sky is made by the same one. The air is bent around a round earth, so there is dusk.
//!
//! Strengths are those of the real sky: in watts as all light here counts them, where 683 lumens are one.

use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::{Bench, Dots, Picture, height_of};
use orrastra_scene::V3;

/// What is in the air. 1 is as on a clear day, 0 is none.
#[derive(Clone, Copy, Debug)]
pub struct Air {
    /// Of who looks, over the sea, in meters.
    pub altitude: f64,
    pub air: f64,
    pub dust: f64,
    pub ozone: f64,
}

/// One number for each of the four colors.
type Four = [f64; 4];

fn four(f: impl FnMut(usize) -> f64) -> Four {
    std::array::from_fn(f)
}

/// In kilometers.
const EARTH: f64 = 6371.0;
const TOP: f64 = EARTH + 100.0;

/// The sun's light over the air.
const SUN: Four = [1.679, 1.828, 1.986, 1.307];
/// From the four colors to X, Y and Z.
const SEEN: [V3; 4] = [
    [53.386_917_738_564_67, 22.981_337_506_691_025, 0.0],
    [43.904_844_466_369_36, 71.347_795_700_053_4, 0.102_506_867_965_741_3],
    [1.613_727_825_160_896_2, 18.422_960_591_455_485, 31.742_921_188_390_806],
    [20.762_668_673_810_577, 2.361_421_352_331_437, 110.480_096_432_521_4],
];

/// What a kilometer of air does at one height: what of the light it scatters, by air itself and by dust, and what it takes out in all.
#[derive(Clone, Copy, Default)]
struct Does {
    by_air: Four,
    by_dust: Four,
    all: Four,
}

/// What dust sends on ahead.
const AHEAD: f64 = 0.8;

impl Air {
    fn does(&self, high: f64) -> Does {
        const AIR: Four = [6.605e-3, 1.067e-2, 1.842e-2, 3.156e-2];
        const OZONE: Four = [3.472e-25, 3.914e-25, 1.349e-25, 11.03e-27];
        const DUST_TAKES: Four = [2.8722e-24, 4.6168e-24, 7.9706e-24, 1.3578e-23];
        const DUST_SENDS: Four = [1.5908e-22, 1.7711e-22, 2.0942e-22, 2.4033e-22];
        let air = (-0.07771971 * high.powf(1.16364243)).exp() * self.air;
        let log = high.max(1e-4).ln();
        let ozone = 334.5 * 3.78547397e20 * (-(log - 3.22261).powi(2) * 5.55555555 - log).exp() * self.ozone;
        let dust = 1.3681e20 * ((-high / 0.73).exp() + 2e6 / 1.3681e20) * self.dust;
        let (by_air, by_dust) = (four(|k| AIR[k] * air), four(|k| DUST_SENDS[k] * dust));
        Does {
            by_air,
            by_dust,
            all: four(|k| by_air[k] + by_dust[k] + OZONE[k] * ozone + DUST_TAKES[k] * dust),
        }
    }

    /// The sky around the sun, which stands `high` degrees over the level on the way +X. Its rows lie closer together near the level.
    pub fn picture(&self, high: f64, bench: &Bench) -> Result<Picture> {
        const WIDE: usize = 512;
        const HIGH: usize = 256;
        let air = Arc::new(Table::new(*self));
        let from = EARTH + (self.altitude / 1000.0).clamp(0.001, 99.9);
        let (sun_up, sun_level) = high.to_radians().sin_cos();
        // both sides of the sun are alike
        let row = move |j: usize| {
            let (up, level) = height_of((j as f64 + 0.5) / HIGH as f64, true).sin_cos();
            let far = {
                let ground = from * from * (up * up - 1.0) + EARTH * EARTH;
                match up < 0.0 && ground >= 0.0 {
                    true => -from * up - ground.sqrt(),
                    false => -from * up + (from * from * (up * up - 1.0) + TOP * TOP).sqrt(),
                }
            };
            let half = (0..WIDE / 2).map(|i| {
                let round = (i as f64 + 0.5) / WIDE as f64 * TAU;
                let [x, y, z] = [level * round.cos(), level * round.sin(), up];
                let to_sun = x * sun_level + z * sun_up;
                // how high over a place on the way the sun stands there, as a sine
                let light = air.along(far, to_sun, &|t| {
                    let at = [x * t, y * t, z * t + from];
                    let r = at.iter().map(|x| x * x).sum::<f64>().sqrt();
                    (r, (at[0] * sun_level + at[2] * sun_up) / r)
                });
                ours(light).map(|x| x.max(0.0) as f32)
            });
            let half: Vec<[f32; 3]> = half.collect();
            // the picture has +X in its middle
            Ok((0..WIDE)
                .map(|i| {
                    let off = if i < WIDE / 2 { WIDE / 2 - 1 - i } else { i - WIDE / 2 };
                    let [r, g, b] = half[off];
                    [r, g, b, 1.0]
                })
                .collect::<Vec<_>>())
        };
        let rows = bench.job.share(HIGH, row)?;
        Ok(Picture::new(WIDE, Dots::Reals(rows.concat())))
    }
}

/// How much light comes from over the air to a place this high, by the way `up`, a sine. `does`: what the air does at a height.
fn comes_through(does: &dyn Fn(f64) -> Does, high: f64, up: f64) -> Four {
    const STEPS: usize = 64;
    let r = EARTH + high;
    let long = (r * r * (up * up - 1.0) + TOP * TOP).max(0.0).sqrt() - r * up;
    let step = long / STEPS as f64;
    let mut lost = [0.0; 4];
    for i in 0..STEPS {
        let t = (i as f64 + 0.5) * step;
        let here = (r * r + t * t + 2.0 * r * t * up).sqrt() - EARTH;
        let does = does(here.max(0.0));
        (0..4).for_each(|k| lost[k] += does.all[k] * step);
    }
    lost.map(|x| (-x).exp())
}

/// Rec. 709 from light of the four colors.
fn ours(light: Four) -> V3 {
    let xyz: V3 = std::array::from_fn(|k| (0..4).map(|i| SEEN[i][k] * light[i]).sum());
    [
        [3.240_969_941_904_523, -1.537_383_177_570_094, -0.498_610_760_293_003],
        [-0.969_243_636_280_88, 1.875_967_501_507_721, 0.041_555_057_407_176],
        [0.055_630_079_696_994, -0.203_976_958_888_977, 1.056_971_514_242_879],
    ]
    .map(|row| (0..3).map(|k| row[k] * xyz[k]).sum())
}

/// What falls of the sun itself on what faces it, in red, green and blue. Nothing once it is below the horizon, which lies lower from higher up.
/// `wide`: the angle it covers, in degrees.
pub fn sunlight(air: &Air, high: f64, wide: f64) -> V3 {
    let over = (air.altitude / 1000.0).clamp(0.001, 99.9);
    let dips = (EARTH / (EARTH + over)).acos().to_degrees();
    // how far it is out, from all below at -1 to all over at 1, and how much of its disk that is
    let out = ((high + dips) / (wide / 2.0).max(1e-3)).clamp(-1.0, 1.0);
    let share = 0.5 + (out * (1.0 - out * out).sqrt() + out.asin()) / PI;
    if share <= 0.0 {
        return [0.0; 3];
    }
    // the middle of what is out
    let middle = high.max(-dips);
    let comes = comes_through(&|high| air.does(high), over, middle.to_radians().sin());
    ours(four(|k| SUN[k] * comes[k] * share)).map(|x| x.max(0.0))
}

/// The same air, worked out ahead by height and by how high the sun stands.
struct Table {
    does: Vec<Does>,
    /// Row after row by height, along each the way up from -1 to 1.
    comes: Vec<Four>,
}

impl Table {
    const HEIGHTS: usize = 1024;
    const ACROSS: usize = 256;
    const ROWS: usize = 64;

    fn new(air: Air) -> Table {
        // closer together near the ground, where the dust is
        let high = |i: usize| (i as f64 / (Table::HEIGHTS - 1) as f64).powi(2) * 100.0;
        let part = |i: usize, many: usize| i as f64 / (many - 1) as f64;
        let does: Vec<Does> = (0..Table::HEIGHTS).map(|i| air.does(high(i))).collect();
        let quick = Table { does, comes: vec![] };
        let comes = (0..Table::ROWS * Table::ACROSS).map(|i| {
            let (high, up) = (
                part(i / Table::ACROSS, Table::ROWS),
                part(i % Table::ACROSS, Table::ACROSS),
            );
            comes_through(&|high| quick.does(high), high * 100.0, up * 2.0 - 1.0)
        });
        let comes = comes.collect();
        Table { comes, ..quick }
    }

    fn does(&self, high: f64) -> Does {
        let at = (high / 100.0).clamp(0.0, 1.0).sqrt() * (Table::HEIGHTS - 1) as f64;
        let i = (at as usize).min(Table::HEIGHTS - 2);
        let (t, a, b) = (at - i as f64, &self.does[i], &self.does[i + 1]);
        let mixed = |a: &Four, b: &Four| four(|k| a[k] + (b[k] - a[k]) * t);
        Does {
            by_air: mixed(&a.by_air, &b.by_air),
            by_dust: mixed(&a.by_dust, &b.by_dust),
            all: mixed(&a.all, &b.all),
        }
    }

    fn known(&self, high: f64, up: f64) -> Four {
        let x = (up * 0.5 + 0.5).clamp(0.0, 1.0) * (Table::ACROSS - 1) as f64;
        let y = (high / 100.0).clamp(0.0, 1.0) * (Table::ROWS - 1) as f64;
        let (i, j) = ((x as usize).min(Table::ACROSS - 2), (y as usize).min(Table::ROWS - 2));
        let (a, b) = (x - i as f64, y - j as f64);
        let at = |i: usize, j: usize| &self.comes[j * Table::ACROSS + i];
        let [p, q, r, s] = [at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)];
        four(|k| (p[k] * (1.0 - a) + q[k] * a) * (1.0 - b) + (r[k] * (1.0 - a) + s[k] * a) * b)
    }

    /// Light that was scattered more than once, in the air and by the ground, for each bit that is scattered here. `up`: of the sun.
    fn again(&self, r: f64, up: f64) -> Four {
        const AIR: Four = [0.217, 0.347, 0.594, 1.0];
        const GROUND: f64 = 0.3;
        let high = r - EARTH;
        let sees = TAU * (1.0 - (1.0 - (EARTH / r).powi(2)).max(0.0).sqrt());
        let (to_ground, below, here) = (self.known(0.0, up), self.known(0.0, 1.0), self.known(high, 1.0));
        let of_air = 0.02 / (1.0 + 5.0 * (-17.92 * up).exp());
        four(|k| AIR[k] * of_air + sees / (4.0 * PI) * GROUND / PI * to_ground[k] * below[k] / here[k] * up)
    }

    /// What is scattered towards who looks, along a way of this length. `to_sun`: how near the way is to that to the sun, as a cosine. `at`: how
    /// far from the middle of the earth a place on the way is, and how high the sun stands there.
    fn along(&self, far: f64, to_sun: f64, at: &dyn Fn(f64) -> (f64, f64)) -> Four {
        const STEPS: usize = 64;
        let air = 3.0 / (16.0 * PI) * (1.0 + to_sun * to_sun);
        let less = 1.0 + AHEAD * AHEAD - 2.0 * AHEAD * to_sun;
        let dust = (1.0 - AHEAD * AHEAD) / (4.0 * PI * less * less.sqrt());
        let step = far / STEPS as f64;
        let (mut light, mut left) = ([0.0; 4], [1.0; 4]);
        for i in 0..STEPS {
            let (r, up) = at((i as f64 + 0.5) * step);
            let does = self.does(r - EARTH);
            let (sun, again) = (self.known(r - EARTH, up), self.again(r, up));
            for k in 0..4 {
                let sends = does.by_air[k] * (air * sun[k] + again[k]) + does.by_dust[k] * (dust * sun[k] + again[k]);
                let stays = (-step * does.all[k]).exp();
                light[k] += left[k] * SUN[k] * sends * (1.0 - stays) / does.all[k].max(1e-7);
                left[k] *= stays;
            }
        }
        light
    }
}
