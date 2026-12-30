// SPDX-License-Identifier: GPL-3.0-or-later
//! What the panels show of the whole scene, worked out beside the window for each version. Only what is new since the last one
//! is looked at closely.

use std::sync::Arc;

use anyhow::Result;
use orrastra_scene::{Map, Name, Value};

use crate::{Job, State};

#[derive(Clone, Default)]
pub struct Reading {
    pub version: u64,
    /// The object list, as far as the query lets it through.
    pub rows: Arc<[Row]>,
    /// How many there are without the query.
    pub objects: usize,
}

/// One line of the object list.
#[derive(Clone, Debug)]
pub struct Row {
    pub kind: RowKind,
    /// Its id; for a light its name.
    pub name: Name,
    pub label: Name,
    pub view: bool,
    pub render: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Object,
    /// An object without a shape.
    Empty,
    Light,
}

pub(crate) fn read(state: &State, old: &Reading, query: &str, job: &Job) -> Result<Reading> {
    let scene = &state.scene;
    let mut new = Reading {
        version: state.version,
        objects: scene.objects().len(),
        ..old.clone()
    };
    // the object list
    let wanted = query.to_lowercase();
    let mut rows = vec![];
    let fits = |row: &Row| wanted.is_empty() || row.label.to_lowercase().contains(&wanted);
    let mut add = |row: Row| {
        if fits(&row) {
            rows.push(row);
        }
    };
    for (i, (id, object)) in scene.objects().iter().enumerate() {
        if i % 4096 == 0 {
            job.check()?;
        }
        add(Row {
            kind: if object.node().is_some() {
                RowKind::Object
            } else {
                RowKind::Empty
            },
            name: id.clone(),
            label: scene.label(id).clone(),
            view: object.is("view"),
            render: object.is("render"),
        });
    }
    job.check()?;
    rows.sort_by_cached_key(|r| natural(&r.label));
    let mut add = |row: Row| {
        if fits(&row) {
            rows.push(row);
        }
    };
    let on = |m: &Map, name| m.get(name) != Some(&Value::Bool(false));
    let lights = scene.top("lighting").and_then(|l| match l {
        Value::Map(l) => l.get("lights")?.list(),
        _ => None,
    });
    for light in lights.unwrap_or_default() {
        let Value::Map(light) = light else { continue };
        let name = light.text("name").cloned().unwrap_or_default();
        add(Row {
            kind: RowKind::Light,
            label: name.clone(),
            name,
            view: on(light, "enabled"),
            render: on(light, "enabled"),
        });
    }
    new.rows = rows.into();
    Ok(new)
}

/// Sorts `bolt2` before `bolt10`, and `Leg` beside `leg`.
fn natural(name: &str) -> Vec<(u64, String)> {
    let mut all = vec![];
    let mut rest = name;
    while !rest.is_empty() {
        let words = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        let digits = rest[words..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(rest.len(), |n| words + n);
        let number = rest[words..digits].parse().unwrap_or(u64::MAX);
        all.push((0, rest[..words].to_lowercase()));
        all.push((number, String::new()));
        rest = &rest[digits..];
    }
    all.push((0, name.to_owned())); // so the order is always the same
    all
}
