// SPDX-License-Identifier: GPL-3.0-or-later
//! Sums over all ways of light that a surface needs at once: how much of it a rough surface keeps, and the colors of thin films. Worked out
//! once and kept in `tables`: `kept.bin` by `write_the_tables` below; `films.bin` is the table of thin films in Cycles' shader.tables
//! (SPDX-FileCopyrightText: 2011-2022 Blender Foundation, Apache-2.0), turned from XYZ to the light of Rec. 709.

use std::sync::{Arc, LazyLock};

use crate::surface::{P, dielectric, f0_of};

/// Steps of roughness and of slant. The first is the square root of alpha, the second that of the cosine.
pub(crate) const STEPS: usize = 32;
/// Steps of the IOR, as the square root of (ior - 1) / (ior + 1), up to [`FARTHEST`].
pub(crate) const IORS: usize = 16;
pub(crate) const FARTHEST: f64 = 0.99;
/// Steps of the way light goes in a film, up to 60 micrometers.
pub(crate) const FILMS: usize = 512;

const SQUARE: usize = STEPS * STEPS;
/// Where each table begins: what a rough mirror keeps, its mean over all ways, how far a clear thing is on its way from F0 to 1, what clear
/// things keep seen from outside, and from inside, and the films.
const KEPT_MEAN: usize = SQUARE;
const SHINE: usize = KEPT_MEAN + STEPS;
const GLASS: usize = SHINE + IORS * SQUARE;
const GLASS_INSIDE: usize = GLASS + IORS * SQUARE;
const FILM: usize = GLASS_INSIDE + IORS * SQUARE;
pub(crate) const ALL: usize = FILM + 6 * FILMS;

pub(crate) struct Tables(Vec<f32>);

pub(crate) fn tables() -> &'static Arc<Tables> {
    static TABLES: LazyLock<Arc<Tables>> = LazyLock::new(|| {
        let shares = include_bytes!("../tables/kept.bin").as_chunks::<2>().0;
        let films = include_bytes!("../tables/films.bin").as_chunks::<4>().0;
        let all: Vec<f32> = (shares.iter().map(|b| f32::from(u16::from_le_bytes(*b)) / 65535.0))
            .chain(films.iter().map(|b| f32::from_le_bytes(*b)))
            .collect();
        assert_eq!(all.len(), ALL);
        Arc::new(Tables(all))
    });
    &TABLES
}

fn rough_of(alpha: [f64; 2]) -> f64 {
    (alpha[0] * alpha[1]).powf(0.25).min(1.0)
}

fn ior_step(ior: f64) -> f64 {
    (((ior - 1.0) / (ior + 1.0)).abs().sqrt() / FARTHEST).min(1.0)
}

/// Light that goes on from facet to facet is lost in the plain formula of a rough surface. This is what the lobe is brighter by, with the
/// color that light takes on between them (Kulla and Conty, Revisiting Physically Based Shading at Imageworks, 2017). `kept` is what is
/// left of white light, `mean` the same over all ways, `gives` the mean of what a facet gives back.
fn made_up(kept: f64, mean: f64, gives: P) -> P {
    gives.map(|f| 1.0 + f * mean / (1.0 - f * (1.0 - mean)).max(1.0e-6) * (1.0 - kept) / kept)
}

impl Tables {
    /// All of it, as the card reads it.
    pub(crate) fn numbers(&self) -> &[f32] {
        &self.0
    }

    fn line(&self, from: usize, many: usize, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0) * (many - 1) as f64;
        let k = (x as usize).min(many - 2);
        let (a, b) = (f64::from(self.0[from + k]), f64::from(self.0[from + k + 1]));
        a + (b - a) * (x - k as f64)
    }

    fn square(&self, from: usize, rough: f64, slant: f64) -> f64 {
        let y = slant.clamp(0.0, 1.0) * (STEPS - 1) as f64;
        let k = (y as usize).min(STEPS - 2);
        let (a, b) = (
            self.line(from + k * STEPS, STEPS, rough),
            self.line(from + (k + 1) * STEPS, STEPS, rough),
        );
        a + (b - a) * (y - k as f64)
    }

    fn cube(&self, from: usize, rough: f64, slant: f64, ior: f64) -> f64 {
        let z = ior_step(ior) * (IORS - 1) as f64;
        let k = (z as usize).min(IORS - 2);
        let (a, b) = (
            self.square(from + k * SQUARE, rough, slant),
            self.square(from + (k + 1) * SQUARE, rough, slant),
        );
        a + (b - a) * (z - k as f64)
    }

    /// How much of the light a rough mirror gives back at the first facet.
    pub(crate) fn kept(&self, alpha: [f64; 2], cos: f64) -> f64 {
        self.square(0, rough_of(alpha), cos.sqrt())
    }

    /// How much brighter the lobe has to be, for facets that give back `gives` on the mean over all ways.
    pub(crate) fn metal(&self, alpha: [f64; 2], cos: f64, gives: P) -> P {
        made_up(
            self.kept(alpha, cos),
            self.line(KEPT_MEAN, STEPS, rough_of(alpha)),
            gives,
        )
    }

    /// The same for the shine of a clear thing, and what all of that lobe comes to.
    pub(crate) fn shine(&self, alpha: [f64; 2], cos: f64, ior: f64, f0: P, gives: P) -> (P, P) {
        let rough = rough_of(alpha);
        if rough < 0.02 {
            let real = f0_of(ior);
            let s = ((dielectric(cos, ior).0 - real) / (1.0 - real).max(1.0e-6)).clamp(0.0, 1.0);
            return ([1.0; 3], f0.map(|f| f + (1.0 - f) * s));
        }
        let kept = self.kept(alpha, cos);
        let more = made_up(kept, self.line(KEPT_MEAN, STEPS, rough), gives);
        let s = self.cube(SHINE, rough, cos.sqrt(), ior);
        let all = std::array::from_fn(|k| more[k] * kept * (f0[k] + (1.0 - f0[k]) * s));
        (more, all)
    }

    /// The same for light off and through clear things. `ior` is that behind the surface against that before it.
    pub(crate) fn glass(&self, alpha: [f64; 2], cos: f64, ior: f64) -> f64 {
        let from = if ior < 1.0 { GLASS_INSIDE } else { GLASS };
        1.0 / self.cube(from, rough_of(alpha), cos.sqrt(), ior)
    }

    /// How the red, green or blue part of white light swings, after a way of so many nanometers.
    pub(crate) fn film(&self, color: usize, far: f64) -> [f64; 2] {
        let x = std::f64::consts::TAU * far / 60000.0;
        [0, 3].map(|part| self.line(FILM + (color + part) * FILMS, FILMS, x))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::{facet, off_facets, through_facets};

    /// What all facets do together, seen this far aslant: what a mirror keeps, what of it is Fresnel's on the way from F0 to 1, and what a clear
    /// thing keeps. Summed over even steps.
    fn over_facets(rough: f64, cos: f64, ior: f64) -> [f64; 3] {
        const AROUND: usize = 48;
        const UP: usize = 192;
        let alpha = [(rough * rough).max(1.0e-6); 2];
        let eye = [(1.0 - cos * cos).max(0.0).sqrt(), 0.0, cos];
        let real = f0_of(ior);
        let mut sum = [0.0; 3];
        for i in 0..AROUND * UP {
            let u = [
                0.5 * ((i % AROUND) as f64 + 0.5) / AROUND as f64,
                ((i / AROUND) as f64 + 0.5) / UP as f64,
            ];
            let h = facet(alpha, eye, u);
            let o = (0..3).map(|k| h[k] * eye[k]).sum::<f64>().min(1.0);
            let (f, below) = dielectric(o, ior);
            let to = std::array::from_fn(|k| 2.0 * o * h[k] - eye[k]);
            if to[2] > 0.0 {
                let (light, chance) = off_facets(alpha, eye, to);
                sum[0] += light / chance;
                sum[1] += light / chance * ((f - real) / (1.0 - real).max(1.0e-9)).clamp(0.0, 1.0);
                sum[2] += light / chance * f;
            }
            let to = std::array::from_fn(|k| h[k] * (o / ior - below) - eye[k] / ior);
            if below > 0.0
                && to[2] < 0.0
                && let Some((light, chance, _)) = through_facets(alpha, eye, to, ior)
            {
                sum[2] += light / chance * (1.0 - f);
            }
        }
        let all = sum.map(|s| s / (AROUND * UP) as f64);
        [all[0], all[1] / all[0], all[2]]
    }

    /// The roughness and the cosine of a step.
    fn step(rough: usize, slant: usize) -> (f64, f64) {
        let s = |k: usize| k as f64 / (STEPS - 1) as f64;
        (s(rough).max(0.01), s(slant).powi(2).max(1.0e-4))
    }

    fn ior_at(step: usize) -> f64 {
        let z = (step as f64 / (IORS - 1) as f64 * FARTHEST).powi(2).max(1.0e-6);
        (1.0 + z) / (1.0 - z)
    }

    /// `cargo test --release -p orrastra-render write_the_tables -- --ignored` writes `tables/kept.bin` anew.
    #[test]
    #[ignore = "writes a file of the program"]
    fn write_the_tables() {
        let square = |of: &(dyn Fn(f64, f64) -> f64 + Sync)| -> Vec<f64> {
            let row = |slant| (0..STEPS).map(move |rough| step(rough, slant)).map(|(r, c)| of(r, c));
            (0..STEPS).flat_map(row).collect()
        };
        let mut all = square(&|r, c| over_facets(r, c, 1.5)[0]);
        for rough in 0..STEPS {
            let (rough, _) = step(rough, 0);
            // over the cosine, each as often as light comes from there
            let many = 64;
            let mean = (0..many).map(|k| (f64::from(k) + 0.5) / f64::from(many));
            all.push(mean.map(|c| 2.0 * c * over_facets(rough, c, 1.5)[0]).sum::<f64>() / f64::from(many));
        }
        for (part, inside) in [(1, false), (2, false), (2, true)] {
            let squares: Vec<_> = std::thread::scope(|scope| {
                let one = |k| {
                    let ior = ior_at(k);
                    let ior = if inside { 1.0 / ior } else { ior };
                    scope.spawn(move || square(&|r, c| over_facets(r, c, ior)[part]))
                };
                let working: Vec<_> = (0..IORS).map(one).collect();
                working.into_iter().map(|w| w.join().unwrap()).collect()
            });
            all.extend(squares.into_iter().flatten());
        }
        let bytes: Vec<u8> = (all.iter())
            .flat_map(|x| ((x.clamp(0.0, 1.0) * 65535.0).round() as u16).to_le_bytes())
            .collect();
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tables/kept.bin"), bytes).unwrap();
    }

    /// A change in how facets are worked out has to change the tables too.
    #[test]
    fn the_tables_are_those_of_the_formulas() {
        let t = tables();
        for (rough, slant, ior) in [(7, 5, 5), (16, 20, 8), (31, 31, 5), (25, 3, 11)] {
            let (r, c) = step(rough, slant);
            let at = slant * STEPS + rough;
            for (from, part, i) in [
                (0, 0, 1.5),
                (SHINE + ior * SQUARE, 1, ior_at(ior)),
                (GLASS + ior * SQUARE, 2, ior_at(ior)),
                (GLASS_INSIDE + ior * SQUARE, 2, 1.0 / ior_at(ior)),
            ] {
                let (kept, now) = (f64::from(t.0[from + at]), over_facets(r, c, i)[part]);
                assert!(
                    (kept - now).abs() < 3.0e-5,
                    "{rough} {slant} {ior} {part}: {kept} in the file, {now} now"
                );
            }
        }
    }
}
