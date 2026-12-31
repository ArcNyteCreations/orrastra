// SPDX-License-Identifier: GPL-3.0-or-later
//! What each type of node does, and the [`Engine`] that works out what is wanted and nothing else. `scene` describes the types;
//! a type with a [`NodeCode`] here is worked out, the others are "not here yet".

mod call;
mod channels;
mod engine;
mod kept;
mod key;
mod moves;
mod plan;
mod points;
mod shapes;
mod upstream;
mod values;
mod zones;

use orrastra_field::Shape;
use orrastra_geometry::{ColumnKind, Domain, Formula, Geometry};
use orrastra_store::Sum;
use std::sync::Arc;

pub use call::{Call, NodeCode, Reads, Sort};
pub use channels::{at, places, setting_at};
pub use engine::{Engine, Outcome, Results, Want, Wrong};
pub use kept::Big;
pub use key::Key;
pub use orrastra_scene::Time;
pub use upstream::{Given, Upstream};
pub use zones::Zone;

/// What runs through a wire.
#[derive(Clone)]
pub enum Data {
    /// As if no wire were there.
    Nothing,
    Value(Formula),
    Field(Arc<Shape>),
    Geometry(Arc<Geometry>),
    Facts(Arc<Facts>),
    /// From the start of a zone to its end.
    Zone(Zone),
}

impl From<Geometry> for Data {
    fn from(geometry: Geometry) -> Data {
        Data::Geometry(Arc::new(geometry))
    }
}

/// What is told about a geometry without loading it.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub points: u64,
    pub corners: u64,
    pub faces: u64,
    pub bounds: Option<[[f32; 3]; 2]>,
    pub bytes: u64,
    pub attributes: Vec<Attribute>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub name: Arc<str>,
    pub domain: Domain,
    pub kind: ColumnKind,
    /// Another one means that it holds something else.
    pub sum: Sum,
}

/// Every type that is worked out, sorted.
pub fn codes() -> impl Iterator<Item = &'static NodeCode> {
    [moves::CODES, points::CODES, shapes::CODES, values::CODES, zones::CODES]
        .into_iter()
        .flatten()
}
