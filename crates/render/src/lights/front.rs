// SPDX-License-Identifier: GPL-3.0-or-later
//! What stands in front of a lamp and changes its light on the way. shaders/lamps.slang says what it does (`through`).

use super::{LampKind, SkyThere, V, single, unit};
use crate::paths::FrontOnCard;

/// Nothing of it is ever seen itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Front {
    /// The lamp's place, or for a sun where the slide stands.
    pub at: [f64; 3],
    /// Its own x, y and z: it shines along -z.
    pub axes: [[f64; 3]; 3],
    /// A picture that its light goes through. With it, or with doors, no light leaves it to the back.
    pub slide: Option<Slide>,
    /// Which of the subject's light pictures says how much it sends each way.
    pub profile: Option<u32>,
    /// Not for a sun.
    pub doors: Option<Doors>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    /// Which of the subject's light pictures. All that is beside it is dark.
    pub picture: u32,
    /// How far before the lamp it stands. Without focus, the farther from a large lamp, the sharper it falls.
    pub before: f64,
    /// 0 is a card that only stands there. 1 is thrown sharp by a lens: each place sees it from the middle of the lamp. Not for a sun.
    pub focus: f64,
    /// How wide and high it is.
    pub size: [f64; 2],
    /// Where its middle is, to the right and up for who looks along with the light.
    pub middle: [f64; 2],
    /// In degrees, to the left for who looks at the lamp, as the lamp's own turn about its z.
    pub turn: f64,
    /// 0 is none of it, 1 all.
    pub strength: f64,
    pub repeats: bool,
    /// Light where the picture is dark.
    pub inverted: bool,
}

/// Four flaps on the edges of a lamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Doors {
    pub long: f64,
    /// Left, right, lower and upper, in degrees: 90 is wide open, 0 straight ahead, and less folds in over the light.
    pub open: [f64; 4],
}

const REPEATS: u32 = 1;
const INVERTED: u32 = 2;

impl Front {
    /// None where it does nothing, but for one that `moves`: it may do something at another moment.
    pub(super) fn on_card(
        &self,
        lamp: &LampKind,
        middle: V,
        pictures: &[SkyThere],
        moves: bool,
    ) -> Option<FrontOnCard> {
        let least = 1e-4;
        let half = match *lamp {
            LampKind::Sun { .. } | LampKind::Sky { .. } => [0.0; 2],
            LampKind::Point { radius, .. } | LampKind::Spot { radius, .. } => [radius.max(least); 2],
            LampKind::Area { size, .. } => size.map(|s| s.max(least) / 2.0),
        };
        let [x, y, z] = self.axes.map(|axis| single(unit(axis)));
        let mut made = FrontOnCard {
            at: single(std::array::from_fn(|k| self.at[k] - middle[k])),
            x,
            y,
            z,
            half: half.map(|h| h as f32),
            ..Default::default()
        };
        if let Some(slide) = self.slide.filter(|s| moves || s.strength > 0.0) {
            let (_, at) = pictures.get(slide.picture as usize)?;
            let (sin, cos) = slide.turn.to_radians().sin_cos();
            let [wide, high] = slide.size.map(|s| s.max(least));
            let [a, b] = slide.middle;
            let rows = [[cos / wide, sin / wide], [-sin / high, cos / high]];
            made.slide = *at;
            made.has = if slide.repeats { REPEATS } else { 0 } | if slide.inverted { INVERTED } else { 0 };
            // a ball is not cut by it
            made.before = match lamp {
                LampKind::Point { .. } | LampKind::Spot { .. } => slide.before.max(half[0]),
                _ => slide.before.max(0.0),
            } as f32;
            if !matches!(lamp, LampKind::Sun { .. } | LampKind::Sky { .. }) {
                made.focus = slide.focus.clamp(0.0, 1.0) as f32;
            }
            made.strength = slide.strength.clamp(0.0, 1.0) as f32;
            made.on_slide = [rows[0][0], rows[0][1], rows[1][0], rows[1][1]].map(|x| x as f32);
            made.shift = rows.map(|[x, y]| (0.5 - x * a - y * b) as f32);
        }
        if half == [0.0; 2] {
            return (moves || made.slide != 0).then_some(made);
        }
        if let Some(profile) = self.profile {
            let (picture, at) = pictures.get(profile as usize)?;
            (made.profile, made.much) = (*at, picture.unit());
        }
        if let Some(doors) = self.doors.filter(|d| moves || d.long > 0.0) {
            made.long = doors.long as f32;
            let of = doors.open.map(|a| a.clamp(-90.0, 90.0).to_radians());
            (made.aside, made.ahead) = (of.map(|a| a.sin() as f32), of.map(|a| a.cos() as f32));
        }
        (moves || made.slide != 0 || made.profile != 0 || made.long > 0.0).then_some(made)
    }
}
