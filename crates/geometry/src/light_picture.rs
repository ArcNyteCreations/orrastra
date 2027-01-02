// SPDX-License-Identifier: GPL-3.0-or-later
use std::f64::consts::{FRAC_PI_2, TAU};

use crate::{Dots, Picture};

/// A picture of the light from everywhere, packed for the card, with how likely each part of it is asked for. Its dots go once round and
/// from straight down to straight up, the way +X in the middle and +Y left of it, as sky pictures have it.
pub struct LightPicture {
    size: [usize; 2],
    /// Red, green and blue of 9 bits each, lowest first, over an exponent of 5 bits, row after row from the bottom.
    dots: Vec<u32>,
    unit: f32,
    fine: bool,
    cells: [usize; 2],
    chances: Vec<f32>,
    mean: [f64; 3],
}

/// So many parts are told apart at most when a way is chosen, across and up.
const CELLS: [usize; 2] = [1024, 512];
/// The most that a dot can hold.
const MOST: f32 = 65408.0;
/// Of the light in one dot. What a file says beyond that is broken.
const BRIGHTEST: f32 = 1e12;

impl std::fmt::Debug for LightPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a sky of {} by {}", self.size[0], self.size[1])
    }
}

/// How high over the level a place in the picture is, from `v` of 0 to 1. `fine`: its rows lie closer together near the level.
pub fn height_of(v: f64, fine: bool) -> f64 {
    let l = 2.0 * v - 1.0;
    FRAC_PI_2 * if fine { l * l.abs() } else { l }
}

/// Three numbers of 9 bits over an exponent of 5: `light_in` in shaders/sky.slang.
pub(crate) fn packed(light: [f32; 3]) -> u32 {
    let most = light.into_iter().fold(0.0, f32::max);
    if most < 2f32.powi(-25) {
        return 0;
    }
    // what the largest of them needs for its 9 bits
    let mut e = ((most.to_bits() >> 23) as i32 - 126).clamp(-15, 16);
    let by = |e: i32| 2f32.powi(9 - e);
    if (most * by(e)).round() > 511.0 {
        e += 1;
    }
    let [r, g, b] = light.map(|x| ((x * by(e)).round() as u32).min(511));
    r | g << 9 | b << 18 | ((e + 15) as u32).min(31) << 27
}

impl LightPicture {
    /// `saturation`: 1 leaves the colors as they are, 0 takes them out.
    pub fn new(picture: &Picture, fine: bool, saturation: f32) -> LightPicture {
        let size @ [wide, high] = picture.size();
        let kept = |x: f32| if x > 0.0 { x.min(BRIGHTEST) } else { 0.0 };
        let light = |[r, g, b, _]: [f32; 4]| {
            // as half numbers write what is too bright for them
            let [r, g, b] = [r, g, b].map(|x| if x == f32::INFINITY { MOST } else { x });
            let gray = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            [r, g, b].map(|x| kept(gray + (x - gray) * saturation))
        };
        let most = picture.light().flat_map(light).fold(0.0, f32::max);
        let unit = (most / MOST).max(1.0);

        let cells @ [across, up] = std::array::from_fn(|k| size[k].min(CELLS[k]));
        // Between two dots a picture is mixed from both, so each dot also shines a little beyond its edges, and how likely a cell is counts
        // that. Else no one would ask for the soft rim of a small sun.
        let shared = |many: usize, cells: usize| -> Vec<[(usize, f64); 3]> {
            let cell = |at: f64| (at * cells as f64 / many as f64).floor();
            let of = |i: usize| {
                let at = i as f64;
                [(at - 0.1, 0.125), (at + 0.5, 0.75), (at + 1.1, 0.125)].map(|(at, share)| (cell(at), share))
            };
            (0..many)
                .map(|i| of(i).map(|(c, s)| (c.rem_euclid(cells as f64) as usize, s)))
                .collect()
        };
        let (columns, mut rows) = (shared(wide, across), shared(high, up));
        // nothing is over the top or below the bottom
        rows[0][0].0 = 0;
        rows[high - 1][2].0 = up - 1;
        let band = |j: usize, many: usize| {
            let [low, top] = [j, j + 1].map(|j| height_of(j as f64 / many as f64, fine).sin());
            (top - low) / 2.0
        };
        let mut dots = Vec::with_capacity(wide * high);
        let (mut much, mut mean) = (vec![0.0f64; across * up], [0.0; 3]);
        let mut of_row = vec![0.0f64; across];
        let mut all = picture.light().map(light);
        for (j, shares) in rows.iter().enumerate() {
            of_row.fill(0.0);
            let part = band(j, high) / wide as f64;
            for (dot, to) in all.by_ref().take(wide).zip(&columns) {
                dots.push(packed(dot.map(|x| x / unit)));
                for (sum, x) in mean.iter_mut().zip(dot) {
                    *sum += f64::from(x) * part;
                }
                let sum = dot.iter().map(|x| f64::from(*x)).sum::<f64>() * part;
                for (cell, share) in to {
                    of_row[*cell] += sum * share;
                }
            }
            for (cell, share) in shares {
                let to = &mut much[cell * across..][..across];
                to.iter_mut().zip(&of_row).for_each(|(to, x)| *to += x * share);
            }
        }
        // sums from 0 to 1: of the rows, and then of each row along itself
        let sums = |of: &[f64], to: &mut Vec<f32>| {
            let whole: f64 = of.iter().sum();
            let whole = if whole > 0.0 { whole } else { 1.0 };
            let mut sum = 0.0;
            to.push(0.0);
            to.extend(of.iter().map(|x| {
                sum += x;
                (sum / whole) as f32
            }));
            let last = to.len() - 1;
            to[last] = to[last].max(if sum > 0.0 { 1.0 } else { 0.0 });
        };
        let mut chances = Vec::with_capacity(up + 1 + up * (across + 1));
        let of_rows: Vec<f64> = much.chunks(across).map(|row| row.iter().sum()).collect();
        sums(&of_rows, &mut chances);
        much.chunks(across).for_each(|row| sums(row, &mut chances));
        LightPicture {
            size,
            dots,
            unit,
            fine,
            cells,
            chances,
            mean,
        }
    }

    /// Dots across and up.
    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    pub fn dots(&self) -> &[u32] {
        &self.dots
    }

    /// What a dot of 1 stands for.
    pub fn unit(&self) -> f32 {
        self.unit
    }

    /// See [`height_of`].
    pub fn is_fine(&self) -> bool {
        self.fine
    }

    /// How many parts across and up [`LightPicture::chances`] tells apart.
    pub fn cells(&self) -> [usize; 2] {
        self.cells
    }

    /// How likely a way goes below each row of cells, from 0 to 1, and then the same along each row.
    pub fn chances(&self) -> &[f32] {
        &self.chances
    }

    /// Its light over all ways.
    pub fn mean(&self) -> [f64; 3] {
        self.mean
    }

    pub fn bytes(&self) -> u64 {
        4 * (self.dots.len() + self.chances.len()) as u64
    }

    /// The light from a way of length 1, as the card has it.
    pub fn at(&self, [x, y, z]: [f64; 3]) -> [f32; 3] {
        let u = 0.5 - libm::atan2(y, x) / TAU;
        let l = libm::atan2(z, x.hypot(y)) / FRAC_PI_2;
        let l = if self.fine { l.signum() * l.abs().sqrt() } else { l };
        let [wide, high] = self.size.map(|n| n as f64);
        let (x, y) = (u * wide - 0.5, (l * 0.5 + 0.5) * high - 0.5);
        let (i, j) = (x.floor(), y.floor());
        let (a, b) = ((x - i) as f32, (y - j) as f32);
        let dot = |i: f64, j: f64| {
            let at = j.clamp(0.0, high - 1.0) * wide + i.rem_euclid(wide);
            let dot = self.dots[at as usize];
            let by = 2f32.powi((dot >> 27) as i32 - 24) * self.unit;
            [dot, dot >> 9, dot >> 18].map(|x| (x & 511) as f32 * by)
        };
        let all = [dot(i, j), dot(i + 1.0, j), dot(i, j + 1.0), dot(i + 1.0, j + 1.0)];
        let mixed = |k: usize| {
            let row = |left: usize| all[left][k] * (1.0 - a) + all[left + 1][k] * a;
            row(0) * (1.0 - b) + row(2) * b
        };
        std::array::from_fn(mixed)
    }

    /// The same, smoothed over about this angle in degrees: for a backdrop out of focus. `sun`: what stands in front of it and is smeared with
    /// it, by the way to it and what falls of it on what faces it.
    pub fn blurred(&self, over: f64, sun: Option<([f64; 3], [f64; 3])>) -> LightPicture {
        let wide = ((360.0 / over * 4.0) as usize).clamp(16, 1024);
        let size = [wide, wide / 2];
        // as large dots as the blur lets one see nothing of, each the mean of all that lie in it
        let mut sums = vec![([0.0f64; 3], 0.0f64); size[0] * size[1]];
        for (i, dot) in self.dots.iter().enumerate() {
            let at = [i % self.size[0], i / self.size[0]];
            let v = (at[1] as f64 + 0.5) / self.size[1] as f64;
            let high = height_of(v, self.fine);
            let j = ((high / FRAC_PI_2 * 0.5 + 0.5) * size[1] as f64) as usize;
            let i = (at[0] as f64 + 0.5) / self.size[0] as f64 * size[0] as f64;
            let by = 2f64.powi((dot >> 27) as i32 - 24) * f64::from(self.unit) * high.cos();
            let to = &mut sums[j.min(size[1] - 1) * size[0] + i as usize];
            let light = [*dot, dot >> 9, dot >> 18].map(|x| f64::from(x & 511) * by);
            (0..3).for_each(|k| to.0[k] += light[k]);
            to.1 += high.cos();
        }
        let way = |i: usize, j: usize| {
            let (round, up) = (
                (0.5 - (i as f64 + 0.5) / size[0] as f64) * TAU,
                height_of((j as f64 + 0.5) / size[1] as f64, false),
            );
            [up.cos() * round.cos(), up.cos() * round.sin(), up.sin()]
        };
        let places = (0..size[1]).flat_map(|j| (0..size[0]).map(move |i| (i, j)));
        let empty = |i: usize, j: usize| self.at(way(i, j)).map(f64::from);
        let mut plain: Vec<[f64; 3]> = places
            .zip(&sums)
            .map(|((i, j), (sum, all))| if *all > 0.0 { sum.map(|x| x / all) } else { empty(i, j) })
            .collect();
        if let Some(([x, y, z], light)) = sun {
            let u = 0.5 - libm::atan2(y, x) / TAU;
            let v = 0.5 + libm::atan2(z, x.hypot(y)) / FRAC_PI_2 / 2.0;
            let [i, j] = [(u, size[0]), (v, size[1])].map(|(x, many)| ((x * many as f64) as usize).min(many - 1));
            let [low, top] = [j, j + 1].map(|j| height_of(j as f64 / size[1] as f64, false).sin());
            let wide = TAU / size[0] as f64 * (top - low);
            (0..3).for_each(|k| plain[j * size[0] + i][k] += light[k] / wide);
        }
        // a bell over it, up and then across, wider across where the picture is drawn wider
        let reach = over.to_radians() / 2.0;
        let bell = |steps: f64| {
            let many = (steps * 2.5).ceil() as i64;
            (-many..=many).map(move |k| (k, (-0.5 * (k as f64 / steps.max(1e-3)).powi(2)).exp()))
        };
        let step = TAU / size[0] as f64;
        let high = size[1] as i64;
        let over = |all: &[[f64; 3]], at: &mut dyn Iterator<Item = (usize, f64)>| {
            let (sum, whole) = at.fold(([0.0; 3], 0.0), |(sum, whole): ([f64; 3], f64), (at, by)| {
                (std::array::from_fn(|k| sum[k] + all[at][k] * by), whole + by)
            });
            sum.map(|x| x / whole)
        };
        let mut upright = Vec::with_capacity(plain.len());
        for j in 0..high {
            for i in 0..size[0] {
                // over a pole it goes down on the other side
                let mut at = bell(reach / step).map(|(k, by)| match j + k {
                    at if at < 0 => ((-1 - at) as usize * size[0] + (i + size[0] / 2) % size[0], by),
                    at if at >= high => ((2 * high - 1 - at) as usize * size[0] + (i + size[0] / 2) % size[0], by),
                    at => (at as usize * size[0] + i, by),
                });
                upright.push(over(&plain, &mut at));
            }
        }
        let mut made = Vec::with_capacity(plain.len());
        for j in 0..size[1] {
            let narrow = height_of((j as f64 + 0.5) / size[1] as f64, false).cos();
            let steps = (reach / step / narrow).min(size[0] as f64 / 5.0);
            for i in 0..size[0] {
                let mut at = bell(steps).map(|(k, by)| {
                    let at = (i as i64 + k).rem_euclid(size[0] as i64) as usize;
                    (j * size[0] + at, by)
                });
                let [r, g, b] = over(&upright, &mut at).map(|x| x as f32);
                made.push([r, g, b, 1.0]);
            }
        }
        // neither its larger dots nor the bell keep the light to the last bit, so all of it together is set right
        let band = |j: usize| height_of((j as f64 + 0.5) / size[1] as f64, false).cos();
        let whole = (0..size[1]).map(band).sum::<f64>() * size[0] as f64;
        let by: [f32; 3] = std::array::from_fn(|k| {
            let of = made
                .iter()
                .enumerate()
                .map(|(n, dot)| f64::from(dot[k]) * band(n / size[0]));
            let is = of.sum::<f64>() / whole;
            let wants = self.mean[k] + sun.map_or(0.0, |(_, light)| light[k] / (2.0 * TAU));
            if is > 0.0 { (wants / is) as f32 } else { 1.0 }
        });
        for dot in &mut made {
            (0..3).for_each(|k| dot[k] *= by[k]);
        }
        LightPicture::new(&Picture::new(size[0], Dots::Reals(made)), false, 1.0)
    }
}
