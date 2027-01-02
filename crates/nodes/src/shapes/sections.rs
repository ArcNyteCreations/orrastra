// SPDX-License-Identifier: GPL-3.0-or-later
//! Sections: a shape moved, sized and turned at some heights of an axis, and smoothly so between them.

use anyhow::{Context, Result, ensure};
use orrastra_field::{Change, Deform, FlowSection, Gauge};
use orrastra_scene::{Map, Value, neat};

use super::{axis, change, list};
use crate::{Call, Data};

/// A section as a scene keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct AddedSection {
    pub section: FlowSection,
    /// How far to both sides the shape follows it: all the way to the next one or the end when this is the largest number.
    pub reach: f64,
}

pub(super) fn sections(call: &Call) -> Result<Vec<Data>> {
    let shape = call.shape("field")?;
    let added = read_sections(call.word("sections"))?;
    if added.is_empty() {
        return Ok(vec![Data::Field(shape)]);
    }
    let axis = axis(call, "axis");
    let at = call.numbers::<3>("middle");
    let [low, high] = Gauge::new(&shape).tight();
    let flow = Deform::Flow {
        axis,
        middle: [at[(axis + 1) % 3], at[(axis + 2) % 3]],
        sections: all_sections(&added, [low[axis], high[axis]]),
        square: [call.word("ends") == "square"; 2],
    };
    change(call, Change::Deform(flow))
}

/// The sections that were added, by height, as `[{at, size, move, turn, reach}]`.
pub fn read_sections(text: &str) -> Result<Vec<AddedSection>> {
    let all = list(text)?;
    let all = all.iter().enumerate();
    let mut all: Vec<AddedSection> = all
        .map(|(i, value)| read(value).with_context(|| format!("Section {} can't be used", i + 1)))
        .collect::<Result<_>>()?;
    all.sort_by(|a, b| a.section.at.total_cmp(&b.section.at));
    Ok(all)
}

fn read(value: &Value) -> Result<AddedSection> {
    let map = value
        .map()
        .context("it isn't written in curly brackets, like {\"at\": 0.5, \"size\": [1.2, 1.2]}")?;
    let number = |id: &str, without: Option<f64>| match map.get(id) {
        Some(value) => value.number().filter(|x| x.is_finite()),
        None => without,
    };
    let pair = |id: &str, without: [f64; 2]| match map.get(id) {
        Some(value) => value.numbers::<2>().filter(|p| p.iter().all(|x| x.is_finite())),
        None => Some(without),
    };
    let size = pair("size", [1.0; 2]).context("its size is two numbers")?;
    ensure!(size.iter().all(|x| *x > 0.0), "its size has to be above 0");
    let reach = number("reach", Some(f64::MAX)).context("its reach is no number")?;
    ensure!(reach > 0.0, "its reach has to be above 0");
    Ok(AddedSection {
        section: FlowSection {
            at: number("at", None).context("it needs its height, at")?,
            moved: pair("move", [0.0; 2]).context("its move is two numbers")?,
            size,
            turn: number("turn", Some(0.0)).context("its turn is no number")?.to_radians(),
        },
        reach,
    })
}

pub fn write_sections(all: &[AddedSection]) -> String {
    let one = |one: &AddedSection| {
        let of = &one.section;
        let mut map = Map::default();
        map.set("at", neat(of.at).into());
        map.set("size", of.size.map(neat).into());
        map.set("move", of.moved.map(neat).into());
        map.set("turn", neat(of.turn.to_degrees()).into());
        if one.reach < f64::MAX {
            map.set("reach", neat(one.reach).into());
        }
        Value::Map(map)
    };
    Value::List(all.iter().map(one).collect()).write_short()
}

/// With those where the shape is as it was: at both of its ends, and where a section reaches no farther.
pub fn all_sections(added: &[AddedSection], [low, high]: [f64; 2]) -> Vec<FlowSection> {
    let still = |at: f64| FlowSection {
        at,
        moved: [0.0; 2],
        size: [1.0; 2],
        turn: 0.0,
    };
    // so near to another one there is no room for one more
    let near = 1e-6 * (high - low).max(1e-6);
    let mut all: Vec<FlowSection> = vec![];
    let mut before = None::<&AddedSection>;
    for one in added {
        let (at, from) = (one.section.at, one.section.at - one.reach);
        match before {
            None if from.max(low) < at - near => all.push(still(from.max(low))),
            None => {}
            Some(before) => {
                let to = before.section.at + before.reach;
                let ends = [before.reach, one.reach].map(|reach| reach < f64::MAX);
                // two that reach each other flow into each other. Else the shape is as it was where the first ends, and where this begins
                if ends[0] && to < if ends[1] { from } else { at - near } {
                    all.push(still(to));
                }
                if ends[1] && from > if ends[0] { to + near } else { before.section.at + near } {
                    all.push(still(from));
                }
            }
        }
        all.push(one.section.clone());
        before = Some(one);
    }
    if let Some(last) = before {
        let to = (last.section.at + last.reach).min(high);
        if to > last.section.at + near {
            all.push(still(to));
        }
    }
    all
}
