// SPDX-License-Identifier: GPL-3.0-or-later
//! The look: the old app's, which stays (its docs/UI_DESIGN.md). Every color and size of the window is here.
//!
//! Whatever is drawn names its colors by the constants below, which are the dark theme. The other themes are a list of what each
//! of them becomes, put in when a picture goes to the card. So no two may be the same, and nothing that is drawn has to
//! know of themes.

use crate::Color;
use crate::draw::Quad;

const fn c(rgb: u32) -> Color {
    Color::hex(rgb)
}

pub const APP: Color = c(0x1c1c1c);
pub const HEADER: Color = c(0x2e2e2e);
pub const PANEL: Color = c(0x2b2b2b);
pub const EDGE: Color = c(0x444444);
pub const CARD: Color = c(0x373737);
pub const SHADOW: Color = c(0x000000).thin(0.42);
pub const INPUT: Color = c(0x212121);
pub const BUTTON: Color = c(0x4c4c4c);
pub const BUTTON_HOVER: Color = c(0x5a5a5a);
pub const BUTTON_DOWN: Color = c(0x3a3a3a);
pub const BUTTON_EDGE: Color = c(0x5c5c5c);
pub const TEXT: Color = c(0xe4e4e4);
pub const TEXT_SOFT: Color = c(0xc4c4c4);
pub const TEXT_FAINT: Color = c(0xababab);
pub const TEXT_OFF: Color = c(0x7d7d7d);
pub const VALUE: Color = c(0xf2f2f2);
/// What is on, picked or in hand.
pub const AMBER: Color = c(0xff9f2e);
pub const LATCH: Color = c(0x4a3b28);
/// Live data only, never a control.
pub const CYAN: Color = c(0x38e0ff);
/// What an expression works out.
pub const DRIVEN: Color = c(0xc09bff);
/// The edge of a number that has keys, and of one that a constraint puts another in the place of.
pub const KEYED: Color = c(0x8fbf5a);
pub const OVERRULED: Color = c(0x3fb5c9);
pub const WARNING: Color = c(0xffd23f);
pub const ERROR: Color = c(0xff8f8f);
pub const GOOD: Color = c(0x41e29a);
pub const ROW_PICKED: Color = c(0x4d4d4d);
pub const ROW_HOVER: Color = c(0x383838);
pub const PICKED_TEXT: Color = c(0x4f6a94);
pub const FILL: Color = c(0xe8912a);
pub const CANVAS: Color = c(0x202020);

/// The parts of a script.
pub const CODE_WORD: Color = c(0xd9a0e8);
pub const CODE_TEXT: Color = c(0xa5d490);
pub const CODE_NUMBER: Color = c(0xf0b878);
pub const CODE_NOTE: Color = c(0x8d8d8d);
/// `app` and the names of tools.
pub const CODE_APP: Color = c(0x82c4f5);
/// The line where it failed.
pub const CODE_WRONG: Color = c(0x4a2a2a);

/// What collections are marked with, in the order of `orrastra_scene::COLORS`.
pub const TAGS: [Color; 8] = [
    c(0xf0746e),
    c(0xf2a254),
    c(0xf0d95b),
    c(0x7fd07a),
    c(0x74b0ea),
    c(0xa58ae6),
    c(0xe890c2),
    c(0xb58a68),
];

pub const RADIUS: f32 = 4.0;
pub const PANEL_RADIUS: f32 = 6.0;
pub const SMALL: f32 = 12.0;
pub const BODY: f32 = 13.0;
pub const TITLE: f32 = 15.0;
pub const ROW: f32 = 26.0;
pub const TARGET: f32 = 32.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    Contrast,
}

/// Each color, and what it is in the light theme and in high contrast.
const OTHERS: [(Color, Color, Color); 26] = [
    (APP, c(0xc9c9c9), c(0x000000)),
    (HEADER, c(0xe6e6e6), c(0x010101)),
    (PANEL, c(0xededed), c(0x000000)),
    (EDGE, c(0x9a9a9a), c(0xffffff)),
    (CARD, c(0xfafafa), c(0x101010)),
    (INPUT, c(0xffffff), c(0x000000)),
    (BUTTON, c(0xd6d6d6), c(0x1c1c1c)),
    (BUTTON_HOVER, c(0xc6c6c6), c(0x3a3a3a)),
    (BUTTON_DOWN, c(0xb8b8b8), c(0x505050)),
    (BUTTON_EDGE, c(0x7c7c7c), c(0xffffff)),
    (TEXT, c(0x1a1a1a), c(0xffffff)),
    (TEXT_SOFT, c(0x303030), c(0xffffff)),
    (TEXT_FAINT, c(0x3e3e3e), c(0xe8e8e8)),
    (TEXT_OFF, c(0x757575), c(0xa8a8a8)),
    (VALUE, c(0x0c0c0c), c(0xfefefe)),
    (AMBER, c(0x9a4d00), c(0xffd000)),
    (LATCH, c(0xf6d9ae), c(0x4a3a00)),
    (CYAN, c(0x00536a), c(0x4df0ff)),
    (WARNING, c(0x664700), c(0xffff00)),
    (ERROR, c(0x961414), c(0xffa0a0)),
    (GOOD, c(0x005c33), c(0x50ffb0)),
    (ROW_PICKED, c(0xc2cede), c(0x4a4a00)),
    (ROW_HOVER, c(0xdedede), c(0x303030)),
    (PICKED_TEXT, c(0xa9c8f5), c(0x0050c8)),
    (FILL, c(0xd98a2b), c(0xffd000)),
    (CANVAS, c(0xd4d4d4), c(0x000000)),
];

impl Theme {
    /// What lies behind everything in a window: its red, green and blue.
    pub fn ground(self) -> [u8; 3] {
        let [r, g, b, _] = self.of(APP).split().0.to_le_bytes();
        [r, g, b]
    }

    pub(crate) fn color(self, quads: &[Quad]) -> Vec<Quad> {
        const PICTURE: u32 = 3;
        let mut quads = quads.to_vec();
        if self != Theme::Dark {
            for q in quads.iter_mut().filter(|q| q.fixed == 0 && q.kind != PICTURE) {
                [q.color, q.other, q.border] = [q.color, q.other, q.border].map(|c| self.of(c));
            }
        }
        quads
    }

    fn of(self, color: Color) -> Color {
        if self == Theme::Dark {
            return color;
        }
        let (name, alpha) = color.split();
        let Some((_, light, contrast)) = OTHERS.iter().find(|o| o.0.split().0 == name) else {
            return color;
        };
        let new = if self == Theme::Light { light } else { contrast };
        Color::joined((new.split().0, alpha))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How bright it is, as WCAG counts it.
    fn light(color: Color) -> f64 {
        let part = |shift: u32| {
            let x = f64::from(color.split().0 >> shift & 255) / 255.0;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(0) + 0.7152 * part(8) + 0.0722 * part(16)
    }

    fn contrast(a: Color, b: Color) -> f64 {
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Words can be read and what has the keys is seen, in every theme.
    #[test]
    fn everything_stands_out() {
        for (i, a) in OTHERS.iter().enumerate() {
            assert!(OTHERS[..i].iter().all(|b| a.0 != b.0), "{a:?} is there twice");
        }
        for theme in [Theme::Dark, Theme::Light, Theme::Contrast] {
            let of = |c| theme.of(c);
            for ground in [APP, HEADER, PANEL, CARD, INPUT, ROW_PICKED, ROW_HOVER, CANVAS] {
                for words in [TEXT, TEXT_SOFT, VALUE] {
                    let c = contrast(of(words), of(ground));
                    assert!(c >= 4.5, "{theme:?}: {words:?} on {ground:?} is {c:.1}");
                }
            }
            for ground in [HEADER, PANEL, CARD, INPUT, APP] {
                for words in [TEXT_FAINT, WARNING, ERROR, GOOD, CYAN] {
                    let c = contrast(of(words), of(ground));
                    assert!(c >= 4.5, "{theme:?}: {words:?} on {ground:?} is {c:.1}");
                }
                let c = contrast(of(AMBER), of(ground));
                assert!(c >= 3.0, "{theme:?}: the ring of the keys on {ground:?} is {c:.1}");
            }
            for ground in [BUTTON, BUTTON_HOVER, BUTTON_DOWN, LATCH] {
                let c = contrast(of(TEXT), of(ground));
                assert!(c >= 4.5, "{theme:?}: words on a button {ground:?} are {c:.1}");
            }
        }
    }
}
