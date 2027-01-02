// SPDX-License-Identifier: GPL-3.0-or-later
//! Fog, which has no end and needs no bricks (shaders/fog.slang says how it is gone through).

use orrastra_field::V3;

use crate::paths::FogOnCard;

/// As thick everywhere up to a level, and thinner above that.
#[derive(Clone, Debug, PartialEq)]
pub struct Fog {
    /// How much of the light a meter of it meets, up to its level.
    pub thick: f32,
    /// How much of that goes on.
    pub color: V3,
    /// Where that goes, as of [`crate::Smoke`].
    pub leans: f32,
    /// As high as it lies.
    pub level: f64,
    /// So many meters above that it is as thick as 1 / e of what it is there. Endless: it never gets thinner.
    pub fades: f64,
}

impl Fog {
    pub(crate) fn on_card(&self, middle: [f64; 3]) -> Option<FogOnCard> {
        let share = |x: f32| if x > 0.0 { x.min(1.0) } else { 0.0 };
        (self.thick > 0.0 && self.thick.is_finite()).then(|| FogOnCard {
            color: self.color.map(share),
            thick: self.thick,
            level: (self.level - middle[2]) as f32,
            fades: self.fades.max(1e-4).recip() as f32,
            leans: if self.leans.is_nan() {
                0.0
            } else {
                self.leans.clamp(-0.99, 0.99)
            },
            spare: 0,
        })
    }
}
