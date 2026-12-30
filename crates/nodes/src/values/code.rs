// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that run what a person typed.

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_geometry::{ColumnKind, Domain, Formula, Math, ValueKind};

use super::{quick, values};
use crate::language::{Given, PointCode};
use crate::{Call, Data, NodeCode, Reads, Sort};

pub(super) const CODES: &[NodeCode] = &[
    NodeCode {
        of: "point_code",
        version: 1,
        reads: &[Reads::Time],
        sort: Sort::Rows,
        work: on_points,
    },
    quick("value_code", expression),
];

const INPUTS: [&str; 4] = ["a", "b", "c", "d"];

fn on_points(call: &Call) -> Result<Vec<Data>> {
    let from = call.with_copies("geometry")?;
    let code = PointCode::read(call.word("code"))?;
    let chosen = from.chosen(call.bench, Domain::Point, call.word("group"))?;
    let rows = &from.points;
    let there = |name: &str| rows.get(name).map(|column| read(name, column.size(), [0.0; 3]));
    let time = call.time();
    let made = code.formulas(&Given {
        there: &there,
        inputs: &INPUTS.map(|id| (id, Formula::number(call.number(id)))),
        time: Some([time.seconds(), time.frame, 1.0 / time.fps.max(1e-6)]),
        only: chosen
            .is_some()
            .then(|| Formula::attribute(CHOSEN, ValueKind::Yes, [0.0; 3])),
    });
    let made = match made {
        Ok(made) => made,
        // no points yet, so not their attributes either: a source before its first particle
        Err(_) if rows.many() == 0 => return Ok(vec![from.clone().into()]),
        Err(why) => return Err(why),
    };
    let mut all = vec![];
    for (name, formula) in &made.attributes {
        let had = rows.get(name).map(|column| column.kind);
        ensure!(
            had != Some(ColumnKind::Text),
            "@{name} holds text, and this code works with numbers"
        );
        let whole = matches!(had, Some(ColumnKind::Whole | ColumnKind::Yes));
        all.push((
            &**name,
            match whole {
                true => formula.math(Math::Round).named(ValueKind::Whole),
                false => formula.clone(),
            },
        ));
    }
    let mut on = from.clone();
    if let Some(chosen) = chosen {
        on.points.set(CHOSEN, chosen);
    }
    let mut new = on.set(call.bench, Domain::Point, &all, None)?;
    new.points.remove(CHOSEN);
    Ok(vec![new.into()])
}

/// Stands beside the attributes while the code runs. No attribute has such a name.
const CHOSEN: &str = "chosen rows";

/// An attribute of so many numbers, and what counts where there is none.
fn read(name: &str, size: usize, without: [f32; 3]) -> Formula {
    let kind = match size {
        1 => ValueKind::Number,
        3 => ValueKind::Vector,
        many => ValueKind::Several(many),
    };
    Formula::attribute(name, kind, without)
}

fn expression(call: &Call) -> Result<Vec<Data>> {
    let code = PointCode::read(&call.text("code"))?;
    let given = INPUTS.map(|id| {
        let wired = call.any(id);
        (id, wired.unwrap_or_else(|| Formula::number(call.number(id))))
    });
    // it can't look at a geometry, so it goes by what these always have; any other has one number
    let there = |name: &str| {
        Some(match name {
            "N" => read(name, 3, [0.0, 0.0, 1.0]),
            "Cd" => read(name, 3, [1.0; 3]),
            "P" | "v" | "glow" | "uv" => read(name, 3, [0.0; 3]),
            "orient" => read(name, 4, [0.0; 3]),
            _ => read(name, 1, [0.0; 3]),
        })
    };
    let made = code.formulas(&Given {
        there: &there,
        inputs: &given,
        time: None,
        only: None,
    })?;
    if let Some((name, _)) = made.attributes.first() {
        bail!("a value can't change @{name}; write out = ... and wire it to Store Named Attribute");
    }
    let out = made.names.get("out");
    let out = out.ok_or_else(|| anyhow!("the code has to set out, like out = noise(@P * 5)"))?;
    let more = |name| made.names.get(name).cloned().unwrap_or_else(|| 0.0.into());
    values([out.clone(), more("out2"), more("out3")])
}
