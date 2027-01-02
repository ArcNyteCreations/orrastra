// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that make values. Each gives formulas; the numbers come when somebody uses them.

mod bundles;
mod choices;
mod code;
pub(crate) mod colors;
mod curves;
mod functions;
mod lists;
mod maths;
mod near;
pub(crate) mod pictures;
mod ramps;
mod rotations;
mod scene;
mod sounds;
mod sources;
mod surfaces;
mod texts;
mod textures;
mod volumes;
mod writing;

use anyhow::Result;
use orrastra_geometry::{Compare, Formula, ValueKind};
pub use ramps::{Curve, CurvePoint, Handle, Ramp, RampStop};
pub use surfaces::tangents;

use crate::{Call, Data, NodeCode, Reads, Sort};

pub(crate) use colors::blend;
pub(crate) use pictures::{Space as PictureSpace, file as reads_file, read as read_picture, typed as typed_file};
pub use pictures::{in_light, is_for_the_eye};
pub(crate) use rotations::{identity, taken_apart};

pub(crate) const CODES: &[&[NodeCode]] = &[
    bundles::CODES,
    choices::CODES,
    code::CODES,
    colors::CODES,
    curves::CODES,
    functions::CODES,
    lists::CODES,
    maths::CODES,
    near::CODES,
    pictures::CODES,
    rotations::CODES,
    scene::CODES,
    sounds::CODES,
    sources::CODES,
    surfaces::CODES,
    texts::CODES,
    textures::CODES,
    volumes::CODES,
];

pub(crate) use texts::typed;
pub(crate) use writing::filled;

type Work = fn(&Call) -> Result<Vec<Data>>;

/// A type that makes formulas from its settings and wires.
pub(crate) const fn quick(of: &'static str, work: Work) -> NodeCode {
    NodeCode {
        of,
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work,
    }
}

/// The same for one that also reads other things.
const fn quick_reads(of: &'static str, reads: &'static [Reads], work: Work) -> NodeCode {
    NodeCode {
        reads,
        ..quick(of, work)
    }
}

/// What comes out of a type that gives values.
pub(crate) fn values<const N: usize>(all: [Formula; N]) -> Result<Vec<Data>> {
    all.iter().try_for_each(Formula::check)?;
    Ok(all.map(Data::Value).into())
}

pub(crate) fn clamped(x: &Formula) -> Formula {
    x.max(0.0).min(1.0)
}

/// From `a` to `b` as `t` goes from 0 to 1.
pub(crate) fn mixed(a: &Formula, b: &Formula, t: &Formula) -> Formula {
    a * (1.0 - t) + b * t
}

/// Toward 0, for one number.
fn cut(x: &Formula) -> Formula {
    let up = x.math(orrastra_geometry::Math::Ceil);
    x.is(Compare::GreaterEqual, 0.0).choose(&x.floor(), &up)
}

/// The same done to each of three numbers.
pub(crate) fn each<const N: usize>(of: [&Formula; N], with: impl Fn([Formula; N]) -> Formula) -> Formula {
    let of = of.map(|f| f.sized(3));
    Formula::join(std::array::from_fn(|i| with(of.each_ref().map(|f| f.pick(i)))))
}

/// Of the kind that so many numbers usually are.
pub(crate) fn color(f: Formula) -> Formula {
    f.sized(3).named(ValueKind::Color)
}
