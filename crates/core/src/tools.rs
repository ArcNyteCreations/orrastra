// SPDX-License-Identifier: GPL-3.0-or-later
//! What every tool in the 3D view goes by. The tools themselves are in the crate `tools`.

/// The id of the tool that lights up points, edges and faces, among the ids of [`crate::Look::tool`]. The others are commands.
pub const SHAPE: &str = "shape";

/// The pointer and the keys that count, whatever window they come from.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    /// In the view, as [`Camera::place`] gives it: up from -1 to 1, across by the same measure.
    pub at: [f64; 2],
    /// Ctrl: in round steps.
    pub steps: bool,
    /// Shift: a tenth of the way, and of the steps.
    pub fine: bool,
}

/// The point several objects turn and scale about, in Blender's words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pivot {
    /// The middle of their origins.
    #[default]
    Median,
    Active,
    Cursor,
    /// Each its own origin.
    Individual,
}

impl Pivot {
    pub const ALL: [(Pivot, &str); 4] = [
        (Pivot::Median, "median"),
        (Pivot::Active, "active"),
        (Pivot::Cursor, "cursor"),
        (Pivot::Individual, "individual"),
    ];
}

/// What tools go by until it is set another way. Kept with the window's look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handling {
    /// Axes are the object's own, not the world's.
    pub local: bool,
    pub pivot: Pivot,
}

/// To whole steps.
pub fn round_to(x: f64, step: f64) -> f64 {
    // by what goes into one, which is whole, so that 0.3 is 0.3
    if step < 1.0 {
        let into = (1.0 / step).round();
        (x * into).round() / into
    } else {
        (x / step).round() * step
    }
}
