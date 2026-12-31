// SPDX-License-Identifier: GPL-3.0-or-later
//! Compares pictures: with numbers that see what eyes see (`flip`), by their light, by how a clip flickers, and by
//! asking a person who doesn't know which is which (`blind`).

pub mod blind;
mod flicker;
mod flip;
mod light;
mod old;
mod picture;

pub use flicker::{Flicker, flicker};
pub use flip::{Limits, Map, Score, flip};
pub use light::{LightError, Stray, light_error};
pub use old::{OldPicture, old_pictures};
pub use picture::{Picture, frame_pairs, write_moving, write_png};
