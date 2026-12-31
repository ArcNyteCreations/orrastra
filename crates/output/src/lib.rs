// SPDX-License-Identifier: GPL-3.0-or-later
//! A scene in, picture files out. This is the inside of the processes that render ([`render_here`]); the window's side of them is
//! `finals` in `crates/core`.

mod ahead;
mod pictures;
mod process;
mod sums;
mod work;

pub use pictures::is_whole;
pub use process::{Awake, render_here};
pub use work::work;
