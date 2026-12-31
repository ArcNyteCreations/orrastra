// SPDX-License-Identifier: GPL-3.0-or-later
//! What each type of node does, and the [`Engine`] that works out what is wanted and nothing else. `scene` describes the types;
//! a type with a [`NodeCode`] here is worked out, the others are "not here yet".

mod call;
mod center;
mod channels;
mod engine;
mod expressions;
mod kept;
mod key;
mod language;
mod moves;
mod plan;
mod points;
mod shapes;
mod upstream;
mod values;

use orrastra_field::Shape;
use orrastra_geometry::{Formula, Geometry};
use std::sync::Arc;

pub use call::{Call, NodeCode, Reads, Sort};
pub use center::Center;
pub use channels::{at, places, setting_at};
pub use engine::{Engine, Outcome, Results, Want, Wrong};
pub use expressions::{Thing, in_circle, looked_at, try_at};
pub use kept::Big;
pub use key::Key;
pub use language::Expression;
pub use orrastra_scene::Time;
pub use upstream::{Given, Upstream};

/// What runs through a wire.
#[derive(Clone)]
pub enum Data {
    /// As if no wire were there.
    Nothing,
    Value(Formula),
    Field(Arc<Shape>),
    /// How to turn and move something: the rows of a matrix, each number a formula.
    Matrix(Box<Matrix>),
    Geometry(Arc<Geometry>),
    Text(Arc<str>),
    Bundle(Arc<Bundle>),
    /// Things for the solvers, one for each point: its attributes say what it is.
    Objects(Arc<Geometry>),
    Facts(Facts),
    /// What should be here is gone or can't be worked out. It was called so.
    Lost(Arc<str>),
}

/// Four rows of four numbers.
pub type Matrix = [[Formula; 4]; 4];

/// Things by name, in the order they were put in.
pub type Bundle = Vec<(Arc<str>, Data)>;

impl From<Geometry> for Data {
    fn from(geometry: Geometry) -> Data {
        Data::Geometry(Arc::new(geometry))
    }
}

/// What is told about a geometry without loading it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    pub points: u64,
    /// So many of the points stand for a copy of something.
    pub copies: u64,
    pub corners: u64,
    pub faces: u64,
    pub bounds: Option<[[f32; 3]; 2]>,
}

/// Every type that is worked out, sorted.
pub fn codes() -> impl Iterator<Item = &'static NodeCode> {
    let all = points::CODES.iter().chain(values::CODES).copied();
    all.chain([moves::CODES, shapes::CODES]).flatten()
}
