// SPDX-License-Identifier: GPL-3.0-or-later
//! What paint lies on: the surface in the object's own axes, with real lengths.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_geometry::{Compare, Formula, Math, ValueKind};

use crate::materials::{Of, Space, attribute, from_object, into, normal, number, out_of, own};

/// How much longer something becomes along each of the object's axes.
fn sizes() -> Formula {
    let [x, y, z] = from_object();
    vector(&x * &x + &y * &y + &z * &z).math(Math::Root)
}

pub(super) fn vector(f: Formula) -> Formula {
    f.named(ValueKind::Vector)
}

/// Where it is.
pub(super) fn place() -> Formula {
    vector(own() * sizes())
}

/// Which way the surface faces.
pub(super) fn facing() -> Formula {
    vector(into(&normal(), Of::Way, Space::Object) * sizes()).unit()
}

/// A way that was worked out here, in the world.
pub(super) fn into_world(way: &Formula) -> Formula {
    out_of(&vector(way / sizes()), Of::Way, Space::Object).unit()
}

/// Two ways along the surface, square to each other.
pub(super) fn across() -> [Formula; 2] {
    let n = facing();
    let axis = |v: [f64; 3]| Formula::vector(v);
    let flat = n.pick(2).abs().is(Compare::Less, 0.9);
    let first = flat.choose(&axis([0.0, 0.0, 1.0]), &axis([1.0, 0.0, 0.0]));
    let first = vector(first).cross(&n).unit();
    [first.clone(), n.cross(&first)]
}

/// Without what goes into the surface or out of it.
pub(super) fn along(way: &Formula) -> Formula {
    let n = facing();
    vector(way - &n * way.dot(&n))
}

/// The same formulas as they are at another place, so many meters away. Which way the surface faces and what was measured of it stay.
pub(super) fn moved(all: &[Formula], by: &Formula) -> Vec<Formula> {
    let own_by = vector(by / sizes());
    let there = Formula::place() + out_of(&own_by, Of::Way, Space::Object);
    let given = [("P", there), ("obj_own", own() + own_by)];
    let given: HashMap<Arc<str>, Formula> = given.map(|(name, f)| (name.into(), vector(f))).into();
    Formula::filled(all, &given)
}

/// Where the object begins and ends along a way of its own.
pub(super) fn ends(way: [f64; 3]) -> [Formula; 2] {
    let low = attribute("obj_low", [0.0; 3]);
    let high = &low + attribute("obj_size", [1.0; 3]);
    let by = Formula::vector(way);
    let ([a, b], sizes) = ([low, high].map(|end| end * &by), sizes());
    [a.min(&b), a.max(&b)].map(|end| {
        let [x, y, z] = (end * &sizes).picks();
        x + y + z
    })
}

/// What was measured of the surface. Where nothing was, it is flat, open and thick.
pub(super) fn curvature() -> Formula {
    number("sh_curvature", 0.0)
}

pub(super) fn cavity() -> Formula {
    number("sh_cavity", 0.0)
}

/// How much of what is above it is open, 0 to 1.
pub(super) fn open() -> Formula {
    number("sh_open", 1.0)
}

pub(super) fn thick() -> Formula {
    number("sh_thick", 1.0)
}
