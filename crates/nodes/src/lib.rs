// SPDX-License-Identifier: GPL-3.0-or-later
//! What each type of node does, and the [`Engine`] that works out what is wanted and nothing else. `scene` describes the types;
//! a type with a [`NodeCode`] here is worked out, the others are "not here yet".

mod ahead;
mod anchors;
mod call;
pub mod camera;
mod center;
mod channels;
mod engine;
mod expressions;
pub mod fog;
mod follow;
mod kept;
mod key;
mod language;
pub mod light;
mod linked;
mod loose;
mod materials;
mod measure;
mod models;
mod moves;
mod paint;
mod plan;
mod points;
mod runs;
mod screens;
mod shapes;
mod simulations;
pub mod sky;
pub mod smoke;
mod stepper;
mod upstream;
mod values;
mod world;
mod zones;

use orrastra_field::Shape;
use orrastra_geometry::{ColumnKind, Domain, Formula, Geometry};
use orrastra_store::Sum;
use std::sync::Arc;

pub use ahead::Ahead;
pub use anchors::Anchor;
pub use call::{Call, NodeCode, Reads, Sort};
pub use center::{Center, bounds};
pub use channels::{at, places, setting_at};
pub use engine::{Engine, Outcome, Results, Want, Wrong};
pub use expressions::{Thing, in_circle, looked_at, read_by, try_at};
pub use follow::{Followed, Footing, footing, footings_before, let_go, stands_now};
pub use kept::Big;
pub use key::Key;
pub use language::Expression;
pub use light::never_a_shape;
pub use loose::{Loose, Pieces, Room, how_many_pieces, loose};
pub use materials::{FILLING, Lines, Lobe, Part, RAYS, Shader, TOGETHER, UPWARD, Unseen, along_normal, on_principled};
pub use measure::{Measure, Portion, Weight, balance, weight};
pub use orrastra_scene::Time;
pub use paint::{CHANNELS, Layers, Texture, hang, hangs_on};
pub use runs::{Bake, Frames as RunFrames, Runs};
pub use shapes::bridge::can_bridge;
pub use shapes::cage::{read_cage, write_cage};
pub use shapes::extrude::face_room;
pub use shapes::hanging::cable_length;
pub use shapes::move_faces::can_move;
pub use shapes::outline::{drawn as drawn_outline, drawn_names};
pub use shapes::pattern::ROW;
pub use shapes::sculpt::with_tiles;
pub use shapes::sections::{AddedSection, all_sections, read_sections, write_sections};
pub use shapes::spline::{
    CURVE_KINDS, ControlPoint, HANDLE_KINDS, HandleSide, MOST_POINTS, Sample, Spline, fit as fit_curve, read_points,
};
pub use stepper::simulate;
pub use upstream::{Given, Upstream};
pub use values::{Curve, CurvePoint, Handle, Ramp, RampStop, in_light, is_for_the_eye, tangents};
pub use world::{BAKED, END, Run, Step, Wish};
pub use zones::Zone;

/// What runs through a wire.
#[derive(Clone)]
pub enum Data {
    /// As if no wire were there.
    Nothing,
    Value(Formula),
    Field(Arc<Shape>),
    /// The nodes of a camera so far, at one frame.
    Camera(Arc<[camera::Stage]>),
    /// Where a camera is and what it sees over a whole shot. Camera gives it.
    CameraPath(Arc<camera::Path>),
    Light(Box<(light::Light, light::front::InFront)>),
    Sky(Arc<sky::Sky>),
    Smoke(Arc<smoke::Smoke>),
    Fog(fog::Fog),
    /// How to turn and move something: the rows of a matrix, each number a formula.
    Matrix(Box<Matrix>),
    Geometry(Arc<Geometry>),
    Text(Arc<str>),
    Shader(Arc<Shader>),
    /// What paint has at each place.
    Texture(Arc<Texture>),
    /// Layers of paint, the lowest first.
    Layers(Arc<Layers>),
    Bundle(Arc<Bundle>),
    /// Things for the solvers, one for each point: its attributes say what it is.
    Objects(Arc<Geometry>),
    Facts(Arc<Facts>),
    /// What should be here is gone or can't be worked out. It was called so.
    Lost(Arc<str>),
    /// From the start of a zone to its end.
    Zone(Zone),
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
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub points: u64,
    /// So many of the points stand for a copy of something.
    pub copies: u64,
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
    /// Which rows are in a named group.
    pub group: bool,
    /// Another one means that it holds something else.
    pub sum: Sum,
}

/// Every type that is worked out, sorted.
pub fn codes() -> impl Iterator<Item = &'static NodeCode> {
    let all = points::CODES.iter().chain(values::CODES).copied();
    all.chain([
        linked::CODES,
        camera::CODES,
        light::CODES,
        sky::CODES,
        smoke::CODES,
        fog::CODES,
        materials::CODES,
        materials::MORE[0],
        materials::MORE[1],
        materials::MORE[2],
        models::CODES,
        moves::CODES,
        paint::CODES,
        screens::CODES,
        shapes::CODES,
        zones::CODES,
        simulations::CODES,
    ])
    .flatten()
}
