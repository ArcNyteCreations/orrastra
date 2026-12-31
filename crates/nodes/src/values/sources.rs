// SPDX-License-Identifier: GPL-3.0-or-later
//! Where values start: numbers, the time, and what a point or face has.

use anyhow::{Result, ensure};
use orrastra_geometry::{Formula, ValueKind};

use super::{quick, quick_reads, values};
use crate::{Call, Data, NodeCode, Reads};

pub(super) const CODES: &[NodeCode] = &[
    quick("value_attribute", attribute),
    quick("value_colour", |call| {
        values([Formula::fixed(&call.numbers::<3>("colour"), ValueKind::Color)])
    }),
    quick("value_number", |call| values([Formula::number(call.number("number"))])),
    quick("value_position", |_| {
        let normal = Formula::attribute("N", ValueKind::Vector, [0.0, 0.0, 1.0]);
        values([Formula::place(), normal, Formula::index(), Formula::random()])
    }),
    quick_reads("value_time", &[Reads::Time], |call| {
        let time = call.time();
        values([time.seconds(), time.frame].map(Formula::number))
    }),
    quick("value_vector", |call| values([Formula::vector(call.numbers("vector"))])),
];

/// The name of an attribute or of a function's input.
pub(super) fn is_name(text: &str) -> bool {
    let mut letters = text.chars();
    let first = letters.next().is_some_and(|c| c.is_alphabetic() || c == '_');
    first && letters.all(|c| c.is_alphanumeric() || c == '_')
}

fn attribute(call: &Call) -> Result<Vec<Data>> {
    let text = call.text("name");
    let name = text.trim();
    let name = name.strip_prefix('@').unwrap_or(name);
    ensure!(
        is_name(name),
        "an attribute has a name like Cd or pscale, and this is {text:?}"
    );
    let [x, y, z] = call.numbers("missing");
    let four = Formula::attribute_or(name, &Formula::fixed(&[x, y, z, 1.0], ValueKind::Several(4)));
    let three = Formula::attribute_or(name, &Formula::vector([x, y, z]));
    let one = Formula::attribute_or(name, &Formula::number(x));
    values([three.named(ValueKind::Color), three, one, four.pick(3)])
}
