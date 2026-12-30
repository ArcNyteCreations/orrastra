// SPDX-License-Identifier: GPL-3.0-or-later
//! The look: the old app's, which stays (its docs/UI_DESIGN.md). Every color and size of the window is here.

use crate::Color;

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
pub const WARNING: Color = c(0xffd23f);
pub const ERROR: Color = c(0xff8f8f);
pub const GOOD: Color = c(0x41e29a);
pub const ROW_PICKED: Color = c(0x4d4d4d);
pub const ROW_HOVER: Color = c(0x383838);
pub const PICKED_TEXT: Color = c(0x4f6a94);
pub const FILL: Color = c(0xe8912a);
pub const CANVAS: Color = c(0x212121);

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
