// SPDX-License-Identifier: GPL-3.0-or-later
//! From light to the colors of a screen. A [`Grade`] is what a scene says about it, an [`Output`] is the screen or file it is for, and
//! [`Colors`] is both worked out: a few numbers and a table, which a program for the card reads and [`Colors::of`] goes by as well. So a
//! picture on the screen, a saved one and a number that is read off are all the same.
//!
//! Light is linear, with the red, green and blue of sRGB (Rec.709). Knows no card, no scene and no window.

mod balance;
mod colors;
mod table;
mod views;
mod zones;

pub use balance::balance;
pub use colors::{Check, Colors, Told};
pub use table::{DARK, MOST, SIDE, Table};
pub use views::{Look, View, looks, view, views};
pub use zones::{ZONES, Zone, stops};

/// How a scene wants its light shown. [`Grade::default`] is what a scene means that says nothing, and never changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Grade {
    /// One of [`views`]. An improved one gets a name of its own, so a scene keeps the one it names.
    pub view: &'static View,
    /// One of [`looks`].
    pub look: &'static Look,
    /// In stops: 1 is twice as bright.
    pub exposure: f32,
    pub gamma: f32,
    /// The light that looks white, in kelvin, and how far it is off toward green. `None` leaves colors alone.
    pub white: Option<[f32; 2]>,
    /// Of the grain that hides the steps of 8 bits: 1 is one step, 0 is none.
    pub dither: f32,
}

impl Default for Grade {
    fn default() -> Grade {
        Grade {
            view: &views()[0],
            look: &looks()[0],
            exposure: 0.0,
            gamma: 1.0,
            white: None,
            dither: 1.0,
        }
    }
}

/// What takes the colors.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Output {
    /// Nearly every screen and every picture file.
    #[default]
    Srgb,
    DisplayP3,
    /// An HDR screen: numbers go on past 1, which is the white of everything else on it, up to so many times that.
    Bright(f32),
}

impl Output {
    /// The most it can show.
    pub fn peak(self) -> f32 {
        match self {
            Output::Bright(peak) => peak.max(1.0),
            _ => 1.0,
        }
    }
}

/// How bright a color looks to the eye.
pub(crate) fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.212_639 * r + 0.715_168_7 * g + 0.072_192_32 * b
}

/// Light as a screen takes it, and back. Below 0 it is the same mirrored, above 1 it goes on.
pub(crate) fn encoded(x: f32) -> f32 {
    let a = x.abs();
    let y = if a <= 0.003_130_8 {
        12.92 * a
    } else {
        1.055 * a.powf(1.0 / 2.4) - 0.055
    };
    y.copysign(x)
}

pub(crate) fn decoded(y: f32) -> f32 {
    let a = y.abs();
    let x = if a <= 0.040_45 {
        a / 12.92
    } else {
        ((a + 0.055) / 1.055).powf(2.4)
    };
    x.copysign(y)
}

pub(crate) fn times(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}
