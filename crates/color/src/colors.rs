// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use crate::table::{MOST, Table};
use crate::views::{How, exact, table_for, to_p3};
use crate::zones::{ZONES, stops};
use crate::{Grade, Output, balance, encoded, times};

/// Something to look at in place of the picture. It goes by the light, whichever view is chosen, and is never saved with a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Check {
    #[default]
    None,
    /// Each brightness as a color: [`ZONES`].
    FalseColor,
    /// Red stripes over what is brighter than white, blue ones over what is as good as black.
    Clipping,
}

/// A [`Grade`] for an [`Output`], worked out.
#[derive(Clone)]
pub struct Colors {
    grade: Grade,
    output: Output,
    check: Check,
    /// `None` for a view that needs none.
    table: Option<Arc<Table>>,
    told: Told,
}

/// The numbers a program for the card needs beside the table: `Colors` in shaders/screen.slang of `render`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Told {
    /// Exposure and white balance.
    pub red: [f32; 4],
    pub green: [f32; 4],
    pub blue: [f32; 4],
    /// Addresses of [`Colors::table`] and [`Colors::zones`], for whoever puts them on the card to fill in.
    pub table: u64,
    pub zones: u64,
    /// 0 the numbers themselves, 1 the plain curve, 2 the table.
    pub how: u32,
    pub p3: u32,
    /// The most the screen takes, as it takes it.
    pub most: f32,
    pub power: f32,
    pub dither: f32,
    pub check: u32,
}

impl Colors {
    /// Takes a few milliseconds when there is a table to make. `before` lends its table when it is the same one.
    pub fn new(grade: &Grade, output: Output, check: Check, before: Option<&Colors>) -> Colors {
        let peak = output.peak();
        let same = |c: &&Colors| (c.grade.view, c.grade.look, c.output.peak()) == (grade.view, grade.look, peak);
        let table = match before.filter(same) {
            Some(c) => c.table.clone(),
            None => table_for(grade.view, grade.look, peak).map(Arc::new),
        };
        let bright = grade.exposure.exp2();
        let white = grade.white.map(|[kelvin, tint]| balance(kelvin, tint));
        let white = white.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        let [red, green, blue] = white.map(|[r, g, b]| [r * bright, g * bright, b * bright, 0.0]);
        let told = Told {
            red,
            green,
            blue,
            table: 0,
            zones: 0,
            how: match (grade.view.how, &table) {
                (_, Some(_)) => 2,
                (How::Raw, _) => 0,
                _ => 1,
            },
            p3: u32::from(output == Output::DisplayP3),
            most: encoded(peak),
            power: 1.0 / grade.gamma.max(0.01),
            dither: if peak > 1.0 { 0.0 } else { grade.dither },
            check: check as u32,
        };
        Colors {
            grade: grade.clone(),
            output,
            check,
            table,
            told,
        }
    }

    pub fn grade(&self) -> &Grade {
        &self.grade
    }

    pub fn output(&self) -> Output {
        self.output
    }

    /// Whether the other one's [`Colors::table`] is this one's too.
    pub fn same_table(&self, other: &Colors) -> bool {
        let of = |c: &Colors| (c.grade.view, c.grade.look, c.output.peak(), c.table.is_some());
        of(self) == of(other)
    }

    pub fn check(&self) -> Check {
        self.check
    }

    pub fn table(&self) -> Option<&Table> {
        self.table.as_deref()
    }

    /// Of each zone its color, and where it begins.
    pub fn zones() -> [[f32; 4]; ZONES.len()] {
        ZONES
            .each_ref()
            .map(|z| [z.color[0], z.color[1], z.color[2], z.from.max(-1e30)])
    }

    pub fn told(&self) -> Told {
        self.told
    }

    /// Light as exposure and white balance leave it.
    fn graded(&self, light: [f32; 3]) -> [f32; 3] {
        let t = &self.told;
        let light = light.map(|x| x.clamp(-ENDLESS, ENDLESS)); // no 0 times endless further on
        times(&[t.red, t.green, t.blue].map(|[r, g, b, _]| [r, g, b]), light)
    }

    /// What this light looks like at this pixel, as the screen takes it: 0 to 1, or more on a [`Output::Bright`] one.
    pub fn of(&self, light: [f32; 3], [x, y]: [u32; 2]) -> [f32; 3] {
        let light = self.graded(light);
        match self.check {
            Check::FalseColor => {
                let stops = stops(light);
                let zone = ZONES.iter().rev().find(|z| stops >= z.from);
                return zone.unwrap_or(&ZONES[0]).color;
            }
            Check::Clipping if (x + y) / 4 % 2 == 0 => match light[0].max(light[1]).max(light[2]) {
                most if most > 1.0 => return [1.0, 0.0, 0.0],
                most if most < 0.000_15 => return [0.0, 0.2, 1.0],
                _ => {}
            },
            _ => {}
        }
        let seen = match self.told.how {
            0 => light,
            1 => shown(light).map(encoded),
            _ => match &self.table {
                Some(table) => table.at(shown(light)),
                None => light,
            },
        };
        let seen = seen.map(|c| c.max(0.0).powf(self.told.power));
        let seen = if self.told.p3 != 0 { to_p3(seen) } else { seen };
        seen.map(|c| c.clamp(0.0, self.told.most))
    }

    /// The same as the 8 bits of a picture file or an ordinary screen.
    pub fn bytes(&self, light: [f32; 3], at: [u32; 2]) -> [u8; 3] {
        let color = self.of(light, at);
        let strong = if self.check == Check::None {
            self.told.dither
        } else {
            0.0
        };
        std::array::from_fn(|k| grained(color[k], strong, at, k as u32) as u8)
    }

    /// Without the table: how far off it is.
    #[doc(hidden)]
    pub fn exact(&self, light: [f32; 3]) -> [f32; 3] {
        let light = shown(self.graded(light));
        exact(self.grade.view, self.grade.look, light, self.output.peak())
    }
}

/// Light is held to this before anything is done to it.
const ENDLESS: f32 = 1.0e6;

/// Light that a screen can show in some way. A color it doesn't have (below 0) becomes the strongest it has of the same kind, and light
/// beyond the table gets darker without a change of color.
fn shown(light: [f32; 3]) -> [f32; 3] {
    let most = light[0].max(light[1]).max(light[2]);
    let least = light[0].min(light[1]).min(light[2]);
    if most <= 0.0 {
        return [0.0; 3];
    }
    let part = if least < 0.0 { most / (most - least) } else { 1.0 };
    let scale = if most > MOST { MOST / most } else { 1.0 };
    light.map(|x| ((most - (most - x) * part) * scale).max(0.0))
}

/// The nearest of the 256 steps, after a grain that is as fine and as strong as one of them. Without it the eye sees where one step ends and
/// the next begins. It lies still, and pure black and white stay pure.
fn grained(color: f32, strong: f32, [x, y]: [u32; 2], k: u32) -> f32 {
    let step = color.clamp(0.0, 1.0) * 255.0;
    let two = scattered(x, y, k);
    let [one, other] = [two & 0xffff, two >> 16].map(|x| x as f32);
    let grain = if step.min(255.0 - step) < 1.0 {
        // beside pure black and white: even, and never half a step, so those two stay as they are and the average is still right
        ((one + 0.5) / 65536.0 - 0.5) * strong.min(1.0)
    } else {
        (one - other) / 65536.0 * strong // most often near 0, never beyond 1
    };
    (step + grain + 0.5).floor().clamp(0.0, 255.0)
}

/// A number for a pixel that looks like chance (PCG).
fn scattered(x: u32, y: u32, k: u32) -> u32 {
    let mix = |v: u32| {
        let s = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
        (w >> 22) ^ w
    };
    mix(x.wrapping_add(mix(y.wrapping_add(mix(k)))))
}
