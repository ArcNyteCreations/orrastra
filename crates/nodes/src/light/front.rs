// SPDX-License-Identifier: GPL-3.0-or-later
//! What stands in front of a light: gels, a pattern, the profile of a real lamp and barn doors.

use std::sync::Arc;

use anyhow::{Context, Result};
use orrastra_geometry::{Dots, LightPicture, Picture};
use orrastra_scene::{Node, Scene, V3, Value};

use super::patterns;
use crate::Call;
use crate::key::KeyMaker;
use crate::values::colors::glowing;
use crate::values::pictures::{PROFILE, Space, candela, read, typed};

/// A pattern as it stands before a light. Its picture is in [`InFront`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    /// In meters before the light, and for a sun nothing: it stands at the object.
    pub before: f64,
    /// 1 is sharp as a lens throws it, 0 as soft as the light is large. Always 0 for an area and a sun, which have no lens.
    pub focus: f64,
    /// 0 is as wide as the light is there, see [`super::Light::slide`].
    pub(super) size: [f64; 2],
    /// How far it is moved to the right and up, in parts of its size.
    pub(super) moved: [f64; 2],
    /// In degrees.
    pub turn: f64,
    pub strength: f64,
    pub repeats: bool,
    pub inverted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Doors {
    pub long: f64,
    /// Left, right, lower and upper, in degrees: 90 is wide open, 0 straight ahead, and less folds in over the light.
    pub open: [f64; 4],
}

/// What is read or drawn for a light, and takes a job.
#[derive(Clone, Debug, Default)]
pub struct InFront {
    /// Its rows go from the bottom up.
    pub slide: Option<Arc<LightPicture>>,
    pub profile: Option<Profile>,
}

/// How much a real lamp sends each way, as its maker measured it.
#[derive(Clone, Debug)]
pub struct Profile {
    /// 1 on average over all ways, in the light's own space: -z is straight ahead.
    pub picture: Arc<LightPicture>,
    /// All it gives off, as the file says it.
    pub lumens: f64,
    /// They count in place of the light's power.
    pub counts: bool,
}

impl Slide {
    /// How wide and high it is, and where its middle is, to the right and up. For one from [`super::Light::slide`].
    pub fn lies(&self) -> ([f64; 2], [f64; 2]) {
        (self.size, std::array::from_fn(|k| self.size[k] * self.moved[k]))
    }
}

/// Whether a light has pictures in front of it, so that its node has to be worked out to know how it shines.
pub fn has_pictures(scene: &Scene, node: &Node) -> bool {
    let driven = scene.driven(node.all());
    let word = |id: &str| node.setting(id).and_then(Value::text).unwrap_or_default();
    let is_sun = word("kind") == "sun" && !driven.contains(&"kind");
    !["none", ""].contains(&word("pattern"))
        || !is_sun && !word("ies_file").trim().is_empty()
        || ["pattern", "ies_file"].iter().any(|id| driven.contains(id))
}

/// What a gel lets through of red, green and blue.
pub(super) fn gel(setting: &dyn Fn(&str) -> Value) -> V3 {
    let much = setting("gel_strength").number().unwrap_or(1.0).max(0.0);
    let of = setting("gel");
    // A filter that makes one color of glow from another moves every one by about as many mireds, a million over the kelvins. These
    // are of the full ones: daylight to studio lamps, and back.
    let glows = |kelvin: f64| {
        glowing(&kelvin.clamp(1000.0, 20000.0).into())
            .everywhere()
            .unwrap_or_default()
    };
    let moved = |from: f64, by: f64| {
        let [a, b] = [from, 1e6 / (1e6 / from + by * much).max(1.0)].map(glows);
        let share = |k: usize| {
            f64::from(b.get(k).copied().unwrap_or(1.0)) / f64::from(a.get(k).copied().unwrap_or(1.0)).max(1e-3)
        };
        let all: V3 = std::array::from_fn(share);
        let most = all.into_iter().fold(1e-9, f64::max);
        all.map(|x| x / most)
    };
    let half = 0.5_f64.powf(much);
    match of.text().unwrap_or_default() {
        "color" => {
            let color: V3 = setting("gel_color").numbers().unwrap_or([1.0; 3]);
            color.map(|x| x.max(0.0).powf(much))
        }
        "warmer" => moved(5600.0, 134.0),
        "cooler" => moved(3200.0, -137.0),
        "plus green" => [half, 1.0, half],
        "minus green" => [1.0, half, 1.0],
        _ => [1.0; 3],
    }
}

pub(super) fn slide(setting: &dyn Fn(&str) -> Value) -> Option<Slide> {
    let number = |id| setting(id).number().unwrap_or_default();
    let on = |id| setting(id) == Value::Bool(true);
    let kind = setting("kind");
    let is_sun = kind.text() == Some("sun");
    (!["none", ""].contains(&setting("pattern").text().unwrap_or_default())).then(|| Slide {
        before: if is_sun {
            0.0
        } else {
            number("pattern_distance").max(0.0)
        },
        focus: match kind.text() {
            Some("area" | "sun") => 0.0,
            _ => number("pattern_focus").clamp(0.0, 1.0),
        },
        size: [number("pattern_width"), number("pattern_height")],
        moved: [number("pattern_x"), number("pattern_y")],
        turn: number("pattern_rotation"),
        strength: number("pattern_strength"),
        repeats: on("pattern_repeat"),
        inverted: on("pattern_invert"),
    })
}

pub(super) fn doors(setting: &dyn Fn(&str) -> Value) -> Option<Doors> {
    let number = |id| setting(id).number().unwrap_or_default();
    let has = setting("barn_doors") == Value::Bool(true) && setting("kind").text() != Some("sun");
    has.then(|| Doors {
        long: number("door_length"),
        open: ["door_left", "door_right", "door_bottom", "door_top"].map(number),
    })
}

pub(super) fn in_front(call: &Call) -> Result<InFront> {
    let mut made = InFront::default();
    let of = call.word("pattern");
    if !["none", ""].contains(&of) {
        let (soft, repeats) = (call.number("pattern_softness"), call.on("pattern_repeat"));
        let mut key = KeyMaker::new("pattern of a light, 1");
        key.text(of).number(soft.to_bits()).number(repeats.into());
        let file = if of == "picture" {
            typed(call, "pattern_image")?
        } else {
            None
        };
        if let Some(path) = &file {
            key.file(path)
                .with_context(|| format!("{} can't be read", path.display()))?;
        }
        let drawn = || {
            let picture = match &file {
                Some(path) => read(call.bench, path, Space::Screen)?,
                None => patterns::drawn(of),
            };
            call.bench.needs(16 * picture.size().iter().product::<usize>() as u64)?;
            let picture = patterns::softer(&picture, soft, repeats);
            Ok(LightPicture::new(&picture, false, 1.0))
        };
        // a picture that is not chosen yet is no pattern yet
        if of != "picture" || file.is_some() {
            made.slide = Some(crate::sky::KNOWN.once(key.done(), drawn)?);
        }
    }
    if call.word("kind") != "sun"
        && let Some(path) = typed(call, "ies_file")?
    {
        let mut key = KeyMaker::new("profile of a light, 1");
        key.file(&path)
            .with_context(|| format!("{} can't be read", path.display()))?;
        let candela = candela(call, &path)?;
        // as the sum of all it sends
        let lumens = all_around(&candela);
        anyhow::ensure!(lumens > 0.0, "{} says that its lamp gives no light", path.display());
        let drawn = || {
            Ok(LightPicture::new(
                &as_seen(&candela, 4.0 * std::f64::consts::PI / lumens),
                false,
                1.0,
            ))
        };
        made.profile = Some(Profile {
            picture: crate::sky::KNOWN.once(key.done(), drawn)?,
            lumens,
            counts: call.word("ies_strength") == "file",
        });
    }
    Ok(made)
}

/// What is between the numbers of a profile. `down`: 0 is straight down and 180 up; `round` goes from +y to +x. In degrees.
fn at(candela: &[f64], down: f64, round: f64) -> f64 {
    let [x, y] = [
        round.rem_euclid(360.0) / 360.0 * (PROFILE[0] - 1) as f64,
        down / 180.0 * (PROFILE[1] - 1) as f64,
    ];
    let (i, j) = ((x as usize).min(PROFILE[0] - 2), (y as usize).min(PROFILE[1] - 2));
    let (a, b) = (x - i as f64, y - j as f64);
    let of = |i: usize, j: usize| candela[j * PROFILE[0] + i];
    (of(i, j) * (1.0 - a) + of(i + 1, j) * a) * (1.0 - b) + (of(i, j + 1) * (1.0 - a) + of(i + 1, j + 1) * a) * b
}

const WIDE: usize = 360;
const HIGH: usize = 360;

/// Lumens.
fn all_around(candela: &[f64]) -> f64 {
    let row = |j: usize| {
        let [low, top] = [j, j + 1].map(|j| -(j as f64 / HIGH as f64 * std::f64::consts::PI).cos());
        let sum = (0..WIDE)
            .map(|i| at(candela, (j as f64 + 0.5) * 180.0 / HIGH as f64, i as f64))
            .sum::<f64>();
        sum / WIDE as f64 * (top - low)
    };
    (0..HIGH).map(row).sum::<f64>() * std::f64::consts::TAU
}

/// The profile as a picture of all ways, its rows from straight ahead on.
fn as_seen(candela: &[f64], by: f64) -> Picture {
    let dot = |n: usize| {
        let (i, j) = (n % WIDE, n / WIDE);
        // the way +X is in its middle and +Y left of it
        let round = 90.0 - (0.5 - (i as f64 + 0.5) / WIDE as f64) * 360.0;
        [(at(candela, (j as f64 + 0.5) * 180.0 / HIGH as f64, round) * by).max(0.0) as f32; 4]
    };
    Picture::new(WIDE, Dots::Reals((0..WIDE * HIGH).map(dot).collect()))
}
