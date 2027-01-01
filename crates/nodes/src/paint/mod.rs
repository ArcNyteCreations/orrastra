// SPDX-License-Identifier: GPL-3.0-or-later
//! Paint: layers over the look of an object, where each of them shows, and what it is made of. All of it is formulas, so it is worked out
//! where it is seen, and any layer can be changed later.
//!
//! Everything goes by the object's own axes with real lengths (`ground`): paint moves and turns with the object, and a spot of 2 cm
//! stays one when the object is made larger.

mod ground;
mod hangs;
mod layers;
mod marks;
mod masks;
mod textures;

use orrastra_geometry::{Compare, Formula, MathTwo, RowMath, ValueKind};

use crate::values::{clamped, each};
use crate::{Call, NodeCode};

pub use hangs::{hang, hangs_on};
pub use layers::{CHANNELS, Layers};
pub use textures::Texture;

pub(crate) const CODES: &[NodeCode] = &[
    layers::FILL,
    layers::FILTER,
    layers::FOLDER,
    layers::PATH,
    layers::STROKES,
    masks::AO,
    masks::CAVITY,
    masks::CAVITY_GRIME,
    masks::CONSTANT,
    masks::CURVATURE,
    masks::DIRT,
    masks::DRIPS,
    masks::DUST,
    masks::EDGE_WEAR,
    masks::FACING,
    masks::FACING_SOFT,
    masks::FILTER,
    masks::GRADIENT,
    masks::HEIGHT,
    masks::NOISE,
    masks::PAINTED,
    masks::REGION,
    masks::TEXTURE,
    masks::THICKNESS,
    masks::THIN,
    textures::BLEND,
    textures::BUMP,
    textures::CELLS,
    textures::DIRECTION,
    textures::GROOVES,
    textures::HUE,
    textures::IMAGE,
    textures::LEVELS,
    textures::MASK,
    textures::MATH,
    textures::NOISE,
    textures::POSITION,
    textures::RAMP,
    textures::VALUE,
    textures::WARP,
];

/// Smooth chance in layers, finer and finer. The old app's.
#[derive(Clone, Copy)]
struct Noise {
    /// How large the largest is, in meters.
    size: f64,
    octaves: u32,
    /// How strong each finer one is, of the one before.
    rough: f64,
    seed: u32,
}

impl Noise {
    fn of(call: &Call) -> Noise {
        Noise {
            size: call.number("scale"),
            octaves: call.number("octaves") as u32,
            rough: 0.5,
            seed: seed(call),
        }
    }

    /// 0 to 1, at a place in meters.
    fn at(&self, place: &Formula) -> Formula {
        self.at_steps(&(place / self.size.max(1e-9)))
    }

    /// The same where one step is as long as the largest is wide.
    fn at_steps(&self, q: &Formula) -> Formula {
        let (mut sum, mut much, mut all, mut fine) = (Formula::number(0.0), 1.0, 0.0, 1.0);
        for o in 0..self.octaves {
            let seed = self.seed.wrapping_add(101 * o);
            sum = sum + grain(&(q * fine + 17.31 * f64::from(o)), seed) * much;
            all += much;
            much *= self.rough;
            fine *= 2.0;
        }
        // layers of chance lie close around the middle: stretched so that all from 0 to 1 is used
        let wide = 1.6 + 0.4 * f64::from(self.octaves.min(4));
        clamped(&((sum / all - 0.5) * wide + 0.5))
    }

    /// How far it pushes each way, -1 to 1.
    fn push(&self) -> Formula {
        let place = ground::place();
        let one = |k| {
            let seed = self.seed.wrapping_add(13 * k);
            Noise { seed, ..*self }.at(&place) * 2.0 - 1.0
        };
        Formula::join([0u32, 1, 2].map(one))
    }
}

fn seed(call: &Call) -> u32 {
    call.number("seed") as u32
}

fn grain(q: &Formula, seed: u32) -> Formula {
    Formula::rows(RowMath::Grain(seed), &[q], ValueKind::Number)
}

/// Stretches what lies between two numbers to 0 to 1.
fn stretched(v: &Formula, low: f64, high: f64) -> Formula {
    let wide = if (high - low).abs() > 1e-9 { high - low } else { 1e-9 };
    clamped(&((v - low) / wide))
}

/// The same, its middle bent, and then brought to another range: the filter Levels.
fn levels(call: &Call, v: &Formula) -> Formula {
    let mut x = stretched(v, call.number("in_low"), call.number("in_high"));
    let gamma = call.number("gamma");
    if gamma != 1.0 {
        x = to_power(&x, 1.0 / gamma);
    }
    let low = call.number("out_low");
    x * (call.number("out_high") - low) + low
}

/// Of numbers from 0 on. 0 stays 0.
fn to_power(x: &Formula, power: f64) -> Formula {
    let one = |x: &Formula| {
        let made = x.with(MathTwo::Power, power);
        x.is(Compare::Greater, 0.0).choose(&made, &0.0.into())
    };
    match x.size() {
        1 => one(x),
        _ => each([x], |[x]| one(&x)),
    }
}
