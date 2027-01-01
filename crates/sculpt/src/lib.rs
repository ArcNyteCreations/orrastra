// SPDX-License-Identifier: GPL-3.0-or-later
//! What a brush does to a shape. The shape below stays a recipe; what strokes left on it ([`Clay`]) are tiles of distances near
//! the surface, as fine as each brush needed, and the shape goes on from there with [`Clay::change`]. No meshes anywhere.
//!
//! [`Sculpting`] is one stroke while it is laid, [`play`] a whole one. The same stroke on the same shape leaves the same.

mod apart;
mod below;
mod blocks;
mod carry;
mod clay;
mod distances;
mod grain;
mod kept;
mod mask;
mod old;
mod onto;
mod reach;
mod rules;
mod saved;
mod sculpting;
mod settle;

pub use below::Below;
pub use carry::{Carry, Middles, carries};
pub use clay::Clay;
pub use kept::{Strokes, clay, finished, keep, went_onto};
pub use mask::{Coated, Mask, clears, inverts, masks, whole};
pub use onto::{Onto, project_all, projects};
pub use rules::{brushes, pulls, sculpt_settings};
pub use sculpting::{Sculpting, play};
