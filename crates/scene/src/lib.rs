// SPDX-License-Identifier: GPL-3.0-or-later
//! A scene and its files. Knows no window, no graphics card and no threads.

mod actions;
mod assets;
mod base64;
mod changes;
mod collections;
mod colors;
mod constraints;
mod curve_path;
mod curves;
pub mod data;
mod files;
mod groups;
mod ids;
mod kinds;
mod materials;
mod matrix;
mod matter;
mod motion;
mod movers;
mod objects;
mod on_top;
pub mod one_file;
pub mod outside;
mod piece;
mod places;
mod recipes;
mod renders;
mod scene;
mod stamp;
mod steps;
mod table;
mod time;
mod units;
mod value;

pub use actions::{Action, PARTS, Says, channel_at, constraint_of, node_at, object_at, setting_of, value_at};
pub use assets::{ASSET, Asset, InnerInput, Opened};
pub use base64::{base64, from_base64};
pub use changes::Touched;
pub use collections::{COLORS, Collection};
pub use colors::color_settings;
pub use constraints::{Constraint, ConstraintKind, MOST_CONSTRAINTS, constraint_kind, constraint_kinds, share};
pub use curve_path::CurvePath;
pub use curves::{Channel, EXTRAPOLATIONS, IN_BETWEENS, Key, SAME_FRAME, each_key, tidy, with_key, without_key};
pub use files::{How, keep_theirs, next_name, older, open, save, write_whole};
pub use groups::GROUP;
pub use ids::{Ids, is_id, new_id};
pub use kinds::{DrawnAs, Kind, NodeKind, Range, Setting, Socket, hardware_reads, kind, kinds, read_setting};
pub use materials::{
    DISPLACEMENT, FROM_FILE, LAYERS_PART, MODELS, Material, NORMAL, SURFACE, material_setting, material_settings,
};
pub use matrix::{
    Matrix, Order, Rotation, STILL, Turn, V3, across, after, axis_of, back, dot, flipped, lengths, minus, nearest,
    neat, onto, plus, sized, standing, stretch_of, stretched, turned, unit, volume, way,
};
pub use matter::{MATTER, Matter, matter};
pub use motion::{curve_shape, held_frame, motion, still_frames};
pub use objects::{DIMENSIONS, Delta, Object, PLACE, Transform, object_setting, object_settings};
pub use on_top::{Finish, Grain, Layer, OnTop, READY_FINISHES, ReadyFinish, on_top_setting};
pub use piece::ON_CANVAS;
pub use piece::replace_names;
pub use places::{Moment, Places, keep};
pub use renders::render_settings;
pub use scene::{FORMAT, Node, OF_OBJECTS, OLD_APP, Scene, User, Wire, stem};
pub use stamp::Stamp;
pub use table::Table;
pub use time::{Frames, Time};
pub use units::{Units, unit_settings};
pub use value::{Map, Name, OutlinePoint, Value, write_outline};
