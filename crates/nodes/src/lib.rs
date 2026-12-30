// SPDX-License-Identifier: GPL-3.0-or-later
//! What each type of node does, and the [`Engine`] that works out what is wanted and nothing else. `scene` describes the types;
//! a type with a [`NodeCode`] here is worked out, the others are "not here yet".

mod call;
mod channels;
mod engine;
mod key;
mod language;
mod plan;
mod points;
mod shapes;
mod upstream;
mod values;

use orrastra_field::Shape;
use orrastra_geometry::{Formula, Geometry};
use std::sync::Arc;

pub use call::{Call, NodeCode, Reads, Sort, Time};
pub use channels::setting_at;
pub use engine::{Engine, Outcome, Results, Want, Wrong};
pub use key::Key;
pub use language::Expression;
pub use upstream::{Given, Upstream};

/// What runs through a wire.
#[derive(Clone)]
pub enum Data {
    /// As if no wire were there.
    Nothing,
    Value(Formula),
    Field(Arc<Shape>),
    Geometry(Arc<Geometry>),
    Matrix(Box<Matrix>),
    Text(Arc<str>),
    Bundle(Arc<Bundle>),
    Facts(Facts),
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
    pub corners: u64,
    pub faces: u64,
    pub bounds: Option<[[f32; 3]; 2]>,
}

/// Every type that is worked out, sorted.
pub fn codes() -> impl Iterator<Item = &'static NodeCode> {
    let values = values::CODES.iter().copied().flatten();
    [points::CODES, shapes::CODES].into_iter().flatten().chain(values)
}
