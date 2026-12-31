// SPDX-License-Identifier: GPL-3.0-or-later
//! A scene and its files. Knows no window, no graphics card and no threads.

mod assets;
mod collections;
pub mod data;
mod files;
mod groups;
mod ids;
mod kinds;
mod matrix;
mod objects;
pub mod one_file;
pub mod outside;
mod piece;
mod places;
mod recipes;
mod scene;
mod steps;
mod table;
mod units;
mod value;

pub use assets::{ASSET, Asset, InnerInput, Opened};
pub use collections::{COLORS, Collection};
pub use files::{How, next_name, older, open, save, write_whole};
pub use groups::GROUP;
pub use ids::{Ids, new_id};
pub use kinds::{Kind, NodeKind, Range, Setting, Socket, kind, kinds};
pub use matrix::{Matrix, Order, Rotation, STILL, Turn, V3, after, flipped, lengths, neat, turned};
pub use objects::{DIMENSIONS, Delta, Object, PLACE, Transform, object_setting, object_settings};
pub use piece::ON_CANVAS;
pub use places::{Places, keep};
pub use scene::{FORMAT, Node, OLD_APP, Scene, User, Wire, stem};
pub use table::Table;
pub use units::{Units, unit_settings};
pub use value::{Map, Name, Value};
