// SPDX-License-Identifier: GPL-3.0-or-later
//! Lists: points with a value or a text each, so the nodes that sort, pick and count points work on them.

use std::sync::Arc;

use anyhow::{Result, anyhow, ensure};
use orrastra_geometry::{Bench, Column, Cuts, Domain, Formula, Geometry, ValueKind};

use super::functions::filled;
use super::{quick, values};
use crate::points::named;
use crate::{Call, Data, NodeCode, Sort};

pub(super) const CODES: &[NodeCode] = &[
    NodeCode {
        sort: Sort::Rows,
        ..quick("list_count", count)
    },
    NodeCode {
        sort: Sort::Rows,
        ..quick("list_make", make)
    },
    quick("list_of", of),
];

/// So many points, a step apart.
fn steps(bench: &Bench, many: u64) -> Result<Column> {
    Column::make(bench, &Cuts::even(many), 3, |rows| {
        Ok(rows.flat_map(|i| [i as f32, 0.0, 0.0]).collect())
    })
}

fn points(bench: &Bench, many: u64) -> Result<Geometry> {
    Ok(Geometry::points(steps(bench, many)?, Cuts::even(many)))
}

/// Texts as a list.
pub(super) fn listed(bench: &Bench, texts: Vec<Arc<str>>, name: &str) -> Result<Geometry> {
    let mut list = points(bench, texts.len() as u64)?;
    let texts = Column::texts(bench, &list.points.cuts, move |rows| {
        Ok(texts[rows.start as usize..rows.end as usize].to_vec())
    })?;
    list.points.set(name, texts);
    Ok(list)
}

pub(super) fn whole(x: u64) -> Formula {
    Formula::fixed(&[x as f64], ValueKind::Whole)
}

fn count(call: &Call) -> Result<Vec<Data>> {
    let of = call.with_copies("geometry")?;
    let copies = of.copied(call.bench)?.many();
    let faces = of.build.closed.bits(call.bench)?.many();
    values([
        whole(of.points.many() - copies),
        whole(faces),
        whole(of.faces.many() - faces),
        whole(of.corners.many()),
        whole(copies),
    ])
}

fn make(call: &Call) -> Result<Vec<Data>> {
    let name = named("Attribute", call.word("name"))?;
    let index = Formula::index();
    let value = match call.any("value") {
        Some(value) => match filled(&Data::Value(value), [("a", index.clone()), ("i", index)])? {
            Data::Value(value) => value,
            _ => unreachable!("a formula stays one"),
        },
        None => index,
    };
    let list = points(call.bench, call.number("count") as u64)?;
    let list = list.set(call.bench, Domain::Point, &[(name, value)], None)?;
    Ok(vec![list.into()])
}

fn of(call: &Call) -> Result<Vec<Data>> {
    let name = named("Attribute", call.word("name"))?;
    let mut parts: Vec<Geometry> = call.geometries("lists").map(|list| Geometry::clone(list)).collect();
    let mut items = vec![];
    let mut are_whole = true;
    for item in call.all("values") {
        let Data::Value(item) = item else {
            anyhow::bail!("A matrix can't be an item of a list; take it apart first");
        };
        item.check()?;
        are_whole &= matches!(item.kind(), ValueKind::Whole | ValueKind::Yes);
        let numbers = item.everywhere().ok_or_else(|| {
            anyhow!("An item changes from point to point; Create List works a value out for each item")
        })?;
        ensure!(
            numbers.iter().all(|x| x.is_finite()),
            "An item is infinite or no number"
        );
        items.push(numbers);
    }
    let has_values = !items.is_empty();
    if has_values {
        let mut list = points(call.bench, items.len() as u64)?;
        let cuts = list.points.cuts.clone();
        let wide = items.iter().map(Vec::len).max().unwrap_or(1);
        let column = if wide == 1 && are_whole {
            Column::from_vec(call.bench, &cuts, 1, items.iter().map(|x| x[0] as i64).collect())?
        } else {
            let rows = items.iter_mut().flat_map(|item| {
                // one number fills all, fewer get 0 behind them
                let rest = if item.len() == 1 { item[0] } else { 0.0 };
                item.resize(wide, rest);
                item.drain(..)
            });
            Column::from_vec(call.bench, &cuts, wide, rows.collect())?
        };
        list.points.set(name, column);
        parts.push(list);
    }
    let texts: Vec<Arc<str>> = call.texts("texts").cloned().collect();
    if !texts.is_empty() {
        parts.push(listed(call.bench, texts, if has_values { "text" } else { name })?);
    }
    let mut list = match parts.len() {
        0 => return Ok(vec![points(call.bench, 0)?.into()]),
        1 => parts.remove(0),
        _ => Geometry::joined(call.bench, &parts)?,
    };
    let many = list.points.many();
    let place = Column::make(call.bench, &list.points.cuts, 3, |rows| {
        Ok(rows.flat_map(|i| [i as f32, 0.0, 0.0]).collect())
    })?;
    debug_assert_eq!(many, list.points.cuts.rows());
    list.points.set("P", place);
    Ok(vec![list.into()])
}
