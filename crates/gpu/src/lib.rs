// SPDX-License-Identifier: GPL-3.0-or-later
//! The graphics card. One Vulkan device draws the window and pictures without a window.
//!
//! - A [`Card`] makes [`Buffer`]s, [`Image`]s and programs ([`Compute`], [`Paint`]).
//! - [`Turns`] hand out [`Work`] to fill with steps. Every step sees what the ones before it wrote.
//! - All drawing goes into an [`Image`]. A [`Screen`] shows one in a window, and [`Image::read`] gives its pixels, so
//!   the same drawing works with and without a window.
//! - A [`PlacedTree`] is what the card's ray hardware walks through, where it has that.
//! - A [`Painter`] does all this on a thread of its own.
//!
//! Programs are Slang files, compiled when Orrastra is built (`crates/slang`). Each is told up to 128 bytes, finds buffers
//! by address and images by number (`shaders/table.slang`), so none needs code to connect it.
//!
//! Nothing here knows which window toolkit is in use.

mod awake;
mod bright;
mod card;
mod first;
mod kept;
mod painter;
mod program;
mod rays;
mod screen;
mod table;
mod things;
mod work;

pub use bright::Bright;
pub use card::{Card, Checker};
pub use first::go_first;
pub use kept::make_for_another;
pub use painter::{News, Painter};
pub use program::{Code, Compute, How, Paint};
pub use rays::{BoxTree, Placed, PlacedTree, TriangleTree, Triangles};
pub use screen::{Place, Screen};
pub use things::{Buffer, Format, Image, Memory};
pub use work::{Painting, Turns, Work};
