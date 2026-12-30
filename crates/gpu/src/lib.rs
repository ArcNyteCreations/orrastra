// SPDX-License-Identifier: GPL-3.0-or-later
//! The graphics card. One Vulkan device draws the window and pictures without a window.
//!
//! Nothing here knows which window toolkit is in use: a [`Screen`] takes any window's raw handles.

mod card;
mod drawing;
mod picture;
mod screen;

pub use card::Card;
pub use drawing::{Box2, Drawing};
pub use picture::Picture;
pub use screen::Screen;
