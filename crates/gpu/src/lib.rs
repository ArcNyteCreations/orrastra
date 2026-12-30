// SPDX-License-Identifier: GPL-3.0-or-later
//! The graphics card. One Vulkan device draws the window and pictures without a window.
//!
//! Nothing here knows which window toolkit is in use. A [`Screen`] takes the raw handles of a window that leaves the
//! drawing to us (docs/DECISIONS.md says what that means for the choice of toolkit).

mod card;
mod drawing;
mod picture;
mod screen;

pub use card::Card;
pub use drawing::{Box2, Drawing};
pub use picture::Picture;
pub use screen::Screen;
