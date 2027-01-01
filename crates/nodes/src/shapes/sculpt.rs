// SPDX-License-Identifier: GPL-3.0-or-later
//! What brushes did to a shape, as a step of it.

use anyhow::Result;
use orrastra_scene::{Map, Name, Node, Scene, Value};
use orrastra_sculpt::{Onto, Strokes};

use crate::{Call, Data};

/// Bytes that a stroke holds while it is played: some thousand tiles at most, however large the brush is.
const PLAYING: u64 = 100 << 20;

pub(super) fn needs(call: &Call) -> Result<u64> {
    let any = !Strokes::read(call.setting("strokes"))?.is_empty();
    Ok(if any { PLAYING } else { 0 })
}

pub(super) fn layer(call: &Call) -> Result<Vec<Data>> {
    let below = call.shape("field")?;
    let strokes = Strokes::read(call.setting("strokes"))?;
    let opacity = call.number("opacity");
    if strokes.is_empty() || opacity == 0.0 {
        return Ok(vec![Data::Field(below)]);
    }
    let mut onto = Onto::default();
    if strokes.project() {
        for other in call.all("onto") {
            if let Data::Field(shape) = other {
                onto.add(orrastra_scene::Matrix::NONE, shape);
            }
        }
        if onto.is_empty() {
            // what was done stays when all of them are gone
            onto = orrastra_sculpt::went_onto(call.node).unwrap_or_default();
        }
    }
    let job = &call.bench.job;
    let (seen, clay) = orrastra_sculpt::clay(job, call.node, &below, &onto, &strokes, call.setting("tiles"))?;
    if clay.is_empty() {
        return Ok(vec![Data::Field(below)]);
    }
    Ok(vec![Data::Field(clay.shape(&seen, opacity, call.node))])
}

/// The scene as its file is to have it: with what the strokes left, as far as it was worked out. The scene itself does without, so
/// no change of it has to carry them along; one that came from a file keeps those it came with.
pub fn with_tiles(scene: &Scene) -> Scene {
    let mut with = scene.clone();
    let all = scene.nodes().in_order().into_iter();
    let all: Vec<(&Name, _)> = all.filter(|(_, node)| *node.kind == *"sculpt_layer").collect();
    let none = Value::Null;
    let each: Vec<_> = all
        .iter()
        .map(|(id, node)| {
            let strokes = node.setting("strokes").and_then(|all| Strokes::read(all).ok());
            (*id, strokes.unwrap_or_default(), node.setting("tiles").unwrap_or(&none))
        })
        .collect();
    for ((id, node), tiles) in all.iter().zip(orrastra_sculpt::finished(&each)) {
        let tiles = tiles.unwrap_or_else(|| Value::Map(Map::default()));
        if node.setting("tiles") != Some(&tiles) {
            let mut node = Node::clone(node);
            node.set("tiles", tiles);
            with.set_node(id, node);
        }
    }
    with
}
