// SPDX-License-Identifier: GPL-3.0-or-later
//! Paint laid by hand. A layer keeps its strokes; [`Gathered`] is what they left on a surface, gathered in tiles so that it makes no
//! difference how many lie over each other. It can always be made again. Knows no window, no card and no recipe: whoever uses it says
//! where the surface is ([`Ground`]).

mod gathered;
mod laid;
mod near;
mod old;
mod strokes;

pub use gathered::{Gathered, Ground, Look};
pub use laid::{CHANNELS, Laid, MASK, Went, brushes};
pub use near::Near;
pub use old::Path;
pub use strokes::Strokes;
