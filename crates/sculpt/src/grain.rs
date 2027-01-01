// SPDX-License-Identifier: GPL-3.0-or-later
//! Patterns in space that a brush can be weakened by. They are solid, so a dab on any slope reads them without stretching, and the
//! same numbers as in the old app, so that its strokes leave the same pores.

use orrastra_scene::V3;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Grain {
    Noise,
    Pores,
    Scales,
    Ridges,
}

impl Grain {
    pub fn read(name: &str) -> Option<Grain> {
        Some(match name {
            "noise" => Grain::Noise,
            "pores" => Grain::Pores,
            "scales" => Grain::Scales,
            "ridges" => Grain::Ridges,
            _ => return None,
        })
    }

    /// From 0 to 1, at a place counted in the size of the pattern.
    pub fn at(self, p: V3) -> f64 {
        match self {
            Grain::Noise => 0.5 * noise(p) + 0.5 * noise(p.map(|x| 2.1 * x + 7.3)),
            Grain::Pores => {
                let p = p.map(|x| 2.0 * x);
                let cell = p.map(|x| x.floor() as i64);
                let off = |k: usize| chance(cell.map(|x| x + [0, 11, 23][k]));
                let to: V3 = std::array::from_fn(|k| p[k] - cell[k] as f64 - off(k));
                (1.0 - 2.2 * (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt()).max(0.0)
            }
            Grain::Scales => {
                let x = 1.5 * p[0];
                let y = 1.5 * p[1] + 0.5 * x.floor();
                let from = |x: f64| x - x.round_ties_even();
                (1.0 - 1.6 * (from(x).powi(2) + from(y).powi(2)).sqrt()).max(0.0)
            }
            Grain::Ridges => 0.5 + 0.5 * (3.0 * p[0] + 1.3 * noise(p)).cos(),
        }
    }
}

/// From 0 to 1, always the same for the same whole numbers.
fn chance([x, y, z]: [i64; 3]) -> f64 {
    let h = x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ z.wrapping_mul(83_492_791);
    let h = (h ^ h >> 13).wrapping_mul(1_274_126_177);
    ((h ^ h >> 16) & 0xffff) as f64 / 65_535.0
}

/// Smooth chance from 0 to 1, with a number of its own at every whole place.
pub(crate) fn noise(p: V3) -> f64 {
    let low = p.map(|x| x.floor() as i64);
    let part: V3 = std::array::from_fn(|k| {
        let x = p[k] - low[k] as f64;
        x * x * (3.0 - 2.0 * x)
    });
    (0..8)
        .map(|i: usize| {
            let up = |k: usize| i >> k & 1;
            let much: f64 = (0..3)
                .map(|k| if up(k) == 1 { part[k] } else { 1.0 - part[k] })
                .product();
            much * chance(std::array::from_fn(|k| low[k] + up(k) as i64))
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grains_are_those_of_the_old_app() {
        let places = [[-1.76, -0.12, 3.85], [3.69, 1.8, 0.33], [-2.47, -3.35, 2.84]];
        for (name, old) in [
            ("noise", [0.27011869524984017, 0.2876718921179505, 0.5548359290347262]),
            ("pores", [0.7727833153809636, 0.6076787759282337, 0.45480274801704723]),
            ("scales", [0.22933794695729315, 0.1901012408948881, 0.5263081170212013]),
            ("ridges", [0.6511137140831843, 0.7248757033655452, 0.9775968008280433]),
        ] {
            let all = places.map(|p| Grain::read(name).unwrap().at(p));
            assert!(
                (0..3).all(|i| f64::abs(all[i] - old[i]) < 1e-12),
                "{name}: {all:?}, not {old:?}"
            );
        }
    }
}
