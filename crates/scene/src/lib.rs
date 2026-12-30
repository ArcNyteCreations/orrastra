// SPDX-License-Identifier: GPL-3.0-or-later
//! A scene and its files. Knows no window, no graphics card and no threads.

mod assets;
mod files;
mod groups;
mod ids;
mod kinds;
mod matrix;
mod objects;
mod places;
mod recipes;
mod scene;
mod steps;
mod table;
mod value;

pub use assets::{ASSET, Asset, Opened};
pub use files::{open, save};
pub use groups::GROUP;
pub use ids::{Ids, new_id};
pub use kinds::{Kind, NodeKind, Range, Setting, Socket, kind, kinds};
pub use matrix::{Matrix, Order, Rotation, STILL, Turn, V3, after, flipped, lengths, neat, turned};
pub use objects::{Delta, Object, PLACE, Transform, object_setting, object_settings};
pub use places::{Places, keep};
pub use scene::{FORMAT, Node, OLD_APP, Scene, Wire};
pub use table::Table;
pub use value::{Map, Name, Value};
