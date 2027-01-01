// SPDX-License-Identifier: GPL-3.0-or-later
//! What sculpting, painting and hair have in common: a brush, the hand that leads it, and the dabs that come of it. Knows no
//! window, no card and no shape: whoever uses it says what lies under a place of the view ([`Surface`]) and what a dab does.
//!
//! A hand goes into [`Laying`], a [`Stroke`] comes out, and [`Stroke::dabs`] says where each dab lies, how big and how strong.
//! A stroke holds all of its brush, so nothing that happens to the brush later changes it.

mod brush;
mod dabs;
mod laying;
mod stroke;

pub use brush::{Brush, CURVES, Curve, brush_settings};
pub use dabs::Dab;
pub use laying::{Laying, Sample, Surface, Touch};
pub use stroke::{Eye, Point, Stroke, Symmetry, has_size};
