// SPDX-License-Identifier: GPL-3.0-or-later
//! Orrastra's own toolkit: text, fields, buttons, lists and menus, drawn by our own programs on the card. It knows the card,
//! but neither the scene nor the program that opens the window.
//!
//! [`Ui`] works on the window's thread and makes a [`Frame`]; a [`Brush`] draws it on the thread that draws.

mod code;
mod color;
mod draw;
mod drawn;
mod eyedropper;
mod icons;
mod number;
mod pie;
mod reckon;
mod text;
mod text_field;
pub mod theme;
mod ui;
mod widgets;

pub use accesskit;
pub use code::{Code, CodeDid, CodeLook, Place};
pub use color::{Rgb, linear};
pub use draw::{Brush, Color, Draw, Frame, Letters, Quad, Rect, Sheet, rect};
pub use drawn::{CurvePoint, Drawing, Drawn, RampStop};
pub use eyedropper::Under;
pub use number::{Change, Numeric, Says, Tried, What};
pub use reckon::{Entry, Unit, half_width, reckon, reckon_all};
pub use text::{Face, Text};
pub use text_field::{TextField, Typed};
pub use theme::Theme;
pub use ui::{Asks, Button, Cursor, Event, Id, Input, Kept, Passed, Pen, Stroke, Touch, Ui};
pub use widgets::Item;
