// SPDX-License-Identifier: GPL-3.0-or-later
//! A scene and its files. Knows no window, no graphics card and no threads.

mod files;
mod kinds;
mod scene;
mod table;
mod value;

pub use files::{open, save};
pub use kinds::{Kind, NodeKind, Range, Setting, Socket, kind, kinds};
pub use scene::{FORMAT, Node, OLDEST, Scene, Wire};
pub use table::Table;
pub use value::{Map, Name, Value};
