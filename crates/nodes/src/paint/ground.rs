// SPDX-License-Identifier: GPL-3.0-or-later
//! What paint lies on: the surface in the object's own axes, with real lengths.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_geometry::{Compare, Formula, Math, Rays, RowMath, ValueKind};

use crate::materials::{Of, Space, attribute, from_object, into, normal, out_of, own};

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

/// The same in the object's own space, where it may be stretched.
pub(super) fn facing_own() -> Formula {
    vector(facing() * sizes()).unit()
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

/// 0 to 1, another one at each place.
fn chance() -> Formula {
    Formula::rows(RowMath::White, &[&(own() * 9973.0)], ValueKind::Number)
}

/// So many places say what lies around one.
const SPOTS: usize = 16;

/// The same formulas as they are around a place on average: what is this far away counts as in a bell curve of that width, in meters. Each is
/// where the surface is there; past its edge the other side counts twice. `smooth` is for what is measured from place to place: it has
/// faint steps in place of grain.
pub(super) fn blurred(all: &[Formula], size: f64, smooth: bool) -> Vec<Formula> {
    let [a, b] = across();
    let ways = if smooth {
        [a, b]
    } else {
        // turned by chance at each place: what is left of the steps is grain, and that goes with more samples
        let turn = chance() * std::f64::consts::TAU;
        let (sin, cos) = (turn.math(Math::Sine), turn.math(Math::Cosine));
        [vector(&a * &cos + &b * &sin), vector(&b * &cos - &a * &sin)]
    };
    let n = facing();
    let far = |way: &Formula| out_of(&vector(way / sizes()), Of::Way, Space::Object);
    let above = vector(Formula::place() + far(&n) * size);
    let down = vector(-facing_world());
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    let mut sum: Vec<Formula> = all.iter().map(|_| 0.0.into()).collect();
    for i in 0..SPOTS {
        let part = (i as f64 + 0.5) / SPOTS as f64;
        let (sin, cos) = (i as f64 * golden).sin_cos();
        let long = size * (-2.0 * (1.0 - part).ln()).sqrt();
        let by = vector(&ways[0] * (long * cos) + &ways[1] * (long * sin));
        let from = vector(&above + far(&by));
        let how = Rays::Ahead {
            own: true,
            asks_own: false,
        };
        let met = Formula::rows(
            RowMath::Rays(how),
            &[&from, &down, &(3.0 * size).into()],
            ValueKind::Rotation,
        );
        let deep = met.pick(3);
        let there = vector(&by + &n * (size - &deep));
        let by = deep.is(Compare::GreaterEqual, 0.0).choose(&there, &vector(-by));
        for (sum, one) in sum.iter_mut().zip(moved(all, &vector(by))) {
            *sum = &*sum + one;
        }
    }
    sum.into_iter().map(|sum| sum / SPOTS as f64).collect()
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

// What rays of the picture engine measure of the object's own surface, unless it says so itself. Elsewhere it is flat, open and thick.

/// How far is looked for something around, and for the other side, as a part of the object's longest side.
const AROUND: f64 = 0.2;
const THROUGH: f64 = 0.05;

/// How much the surface bends over this width: toward 1 at an edge, toward -1 in a corner, and tanh(width / radius) on a ball, as in the
/// old app. Four rays go to where it is half the width to each side.
fn bends(width: &Formula) -> Formula {
    let (out, half) = (facing_world(), &(width * 0.5));
    let above = vector(Formula::place() + &out * half);
    let ways = across().map(|way| into_world(&way));
    let sides = ways.iter().flat_map(|way| [way.clone(), vector(-way)]);
    let sent = sides.map(|side| {
        // somewhat farther than where a flat surface is met
        let how = Rays::Ahead {
            own: true,
            asks_own: false,
        };
        let way = vector(&side - &out);
        let far = half * (1.5 * 2f64.sqrt());
        let met = Formula::rows(RowMath::Rays(how), &[&above, &way, &far], ValueKind::Rotation);
        let faces = vector(Formula::join([0, 1, 2].map(|k| met.pick(k))));
        let there = met.pick(3).is(Compare::GreaterEqual, 0.0);
        let aside = (met.pick(3) * 0.5f64.sqrt()).max(half);
        // where the surface ends before, it has turned all the way
        let turned = there.choose(&(faces.dot(&side) * half / aside), &1.0.into());
        (turned, there.named(ValueKind::Number))
    });
    let (turned, there): (Vec<_>, Vec<_>) = sent.unzip();
    let sum = |all: &[Formula]| all.iter().skip(1).fold(all[0].clone(), |sum, one| sum + one);
    let less = (sum(&turned) * -1.0).math(Math::Exponent);
    let bent = (1.0 - &less) / (1.0 + &less);
    sum(&there).is(Compare::Greater, 0.5).choose(&bent, &0.0.into())
}

/// How far above this place the surface ends, in meters, as a ray says that goes up inside of the object: to the top of a wall, or to the
/// lower side of a hole in it. Below 0 when that is farther than `far`. `deep` is how far inside it goes.
pub(super) fn to_edge(up: [f64; 3], deep: f64, far: f64) -> Formula {
    let from = vector(Formula::place() - facing_world() * deep);
    let way = into_world(&Formula::vector(up));
    let how = Rays::Ahead {
        own: true,
        asks_own: false,
    };
    Formula::rows(RowMath::Rays(how), &[&from, &way, &far.into()], ValueKind::Rotation).pick(3)
}

/// Which way it faces in the world, without bumps.
fn facing_world() -> Formula {
    Formula::attribute_or("sh_ng", &normal())
}

/// How much is open over so large a part of the object, 0 to 1.
fn is_open(inside: bool, rays: u8, part: f64) -> Formula {
    let [x, y, z] = vector(attribute("obj_size", [1.0; 3]) * sizes()).picks();
    let far = x.max(&y).max(&z) * part;
    let how = Rays::Open {
        rays,
        inside,
        own: true,
    };
    Formula::rows(RowMath::Rays(how), &[&facing_world(), &far], ValueKind::Number)
}

pub(super) fn curvature(width: f64) -> Formula {
    Formula::attribute_or("sh_curvature", &bends(&width.into()))
}

pub(super) fn cavity(width: f64) -> Formula {
    // by chance as far or less, so it fades out from the corner
    let width = (chance() * 0.95 + 0.05) * width;
    Formula::attribute_or("sh_cavity", &(-bends(&width)).max(0.0))
}

/// How much of what is above it is open, 0 to 1.
pub(super) fn open() -> Formula {
    Formula::attribute_or("sh_open", &is_open(false, 16, AROUND))
}

pub(super) fn thick() -> Formula {
    let other_side = is_open(true, 8, THROUGH);
    Formula::attribute_or("sh_thick", &other_side)
}
