// SPDX-License-Identifier: GPL-3.0-or-later
//! A scene in, picture files out, and videos of them. This is the inside of the processes that render ([`render_here`]); the window's side of them is
//! `finals` in `crates/core`.

mod ahead;
mod beside;
mod frames;
mod passes;
mod pictures;
mod process;
mod shown;
mod sums;
mod video;
mod words;
mod work;

pub use orrastra_core::is_whole;
pub use process::{Awake, render_here};
pub use shown::save_kept;
pub use work::work;
