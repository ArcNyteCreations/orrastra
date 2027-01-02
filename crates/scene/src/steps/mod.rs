// SPDX-License-Identifier: GPL-3.0-or-later
//! One file for each time the form of a scene file changed. Each makes the form after it from the one before, on plain data, and
//! never changes again: the scenes that were saved don't either.

mod cables;
mod curves;
mod energy;
mod keys;
mod looks;
mod old_app;

pub(crate) use old_app::from_old_app;

use crate::{FORMAT, Map, Name, Value};

/// From each form to the one after it, the first from 1 to 2. For each there is a scene in `tests/scenes`.
const STEPS: [fn(Map) -> Map; FORMAT as usize - 1] = [
    keys::from_1, // big texts beside the file (`data`) and the table of outside files (`outside`) came with 2 too, and only add
    looks::from_2,
    energy::from_3,
    cables::from_4,
    curves::from_5,
];

/// Makes the newest form from an older one. One that is newer than ours stays as it is.
pub(crate) fn up_from(version: i64, scene: Map) -> Map {
    let done = usize::try_from(version - 1).unwrap_or(0).min(STEPS.len());
    STEPS[done..].iter().fold(scene, |scene, step| step(scene))
}

/// Does a step in every asset of a scene first: each version of one is written like a scene, with a graph of its own.
fn in_assets(mut top: Map, step: fn(Map) -> Map) -> Map {
    let Some(mut graph) = top.map("graph").cloned() else {
        return top;
    };
    let Some(assets) = graph.map("assets") else { return top };
    let one = |(version, asset): (&Name, &Value)| match asset {
        Value::Map(asset) => (version.clone(), Value::Map(step(asset.clone()))),
        other => (version.clone(), other.clone()),
    };
    let assets = assets.iter().map(|(id, versions)| match versions {
        Value::Map(versions) => (id.clone(), Value::Map(versions.iter().map(one).collect())),
        other => (id.clone(), other.clone()),
    });
    let assets = Value::Map(assets.collect());
    graph.set("assets", assets);
    top.set("graph", Value::Map(graph));
    top
}
