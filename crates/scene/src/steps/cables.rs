// SPDX-License-Identifier: GPL-3.0-or-later
//! From form 4 to 5: a Hanging Cable gives a shape.
//!
//! Before, it gave faces. A Material Output that only it goes through becomes the one for shapes. Whatever else took its faces gets a mesh
//! of the shape.

use std::collections::{BTreeMap, HashSet};

use crate::{Map, Name, Value};

pub(super) fn from_4(top: Map) -> Map {
    let mut top = super::in_assets(top, from_4);
    let Some(graph) = top.map("graph") else { return top };
    let Some(mut nodes) = graph.map("nodes").cloned() else {
        return top;
    };
    let is = |nodes: &Map, id: &Name, kind: &str| {
        let node = nodes.map(id).and_then(|n| n.text("type"));
        node.is_some_and(|t| **t == *kind)
    };
    let mut next: Vec<Name> = nodes.iter().map(|(id, _)| id.clone()).collect();
    next.retain(|id| is(&nodes, id, "hanging_cable"));
    if next.is_empty() {
        return top;
    }
    let mut wires: Vec<Value> = graph.get("links").and_then(Value::list).unwrap_or_default().to_vec();
    let end = |wire: &Value, name: &str| wire.map().and_then(|w| w.text(name)).cloned();
    let goes = |wire: &Value, name: &str, slot: &str, node: &Name, by: &str| {
        end(wire, name).as_ref() == Some(node) && end(wire, slot).is_some_and(|s| *s == *by)
    };
    let set = |wire: &mut Value, all: &[(&str, &str)]| {
        if let Some(mut map) = wire.map().cloned() {
            all.iter().for_each(|(name, to)| map.set(name, (*to).into()));
            *wire = Value::Map(map);
        }
    };
    let mut meshes: BTreeMap<Name, Name> = BTreeMap::new();
    let mut shapes: HashSet<Name> = HashSet::new();
    while let Some(id) = next.pop() {
        shapes.insert(id.clone());
        for i in 0..wires.len() {
            if !goes(&wires[i], "from", "out", &id, "geometry") {
                continue;
            }
            let Some(to) = end(&wires[i], "to") else { continue };
            set(&mut wires[i], &[("out", "field")]);
            if is(&nodes, &to, "effect_output") {
                continue; // it only says what was shown
            }
            let has = |input: &str| wires.iter().any(|w| goes(w, "to", "in", &to, input));
            if is(&nodes, &to, "look_output") && !has("where") && !has("move") {
                let mut node = nodes.map(&to).expect("it is one of them").clone();
                node.set("type", "field_look".into());
                nodes.set(&to, Value::Map(node));
                set(&mut wires[i], &[("in", "field")]);
                next.push(to);
                continue;
            }
            let mesh = mesh_of(&id, &mut nodes, &mut meshes);
            set(&mut wires[i], &[("from", &mesh), ("out", "geometry")]);
        }
    }
    // what an asset gives stays faces: others took them
    let mut outputs = top.get("outputs").and_then(Value::list).unwrap_or_default().to_vec();
    for output in &mut outputs {
        if let Some(id) = end(output, "node").filter(|id| shapes.contains(id))
            && end(output, "socket").is_some_and(|s| *s == *"geometry")
        {
            let mesh = mesh_of(&id, &mut nodes, &mut meshes);
            set(output, &[("node", &mesh)]);
        }
    }
    if !outputs.is_empty() {
        top.set("outputs", Value::List(outputs.into()));
    }
    let Some(graph) = top.map("graph") else { return top };
    wires.extend(meshes.iter().map(|(from, to)| {
        let ends = [("from", &**from), ("out", "field"), ("to", &**to), ("in", "field")];
        Value::Map(ends.into_iter().map(|(k, v)| (k.into(), v.into())).collect())
    }));
    let mut graph = graph.clone();
    graph.set("nodes", Value::Map(nodes));
    graph.set("links", Value::List(wires.into()));
    top.set("graph", Value::Map(graph));
    top
}

/// The node that makes a mesh of what this one gives, new when there is none yet.
fn mesh_of(id: &Name, nodes: &mut Map, meshes: &mut BTreeMap<Name, Name>) -> Name {
    if let Some(mesh) = meshes.get(id) {
        return mesh.clone();
    }
    let mut names = std::iter::once(format!("{id}_mesh")).chain((2..).map(|n| format!("{id}_mesh{n}")));
    let free = names.find(|name| nodes.get(name).is_none());
    let free: Name = free.expect("they never end").into();
    let was = nodes.map(id).expect("it is one of them");
    let at = was.get("pos").and_then(Value::numbers::<2>).unwrap_or_default();
    let mut node = Map::default();
    node.set("type", "field_to_mesh".into());
    node.set("version", Value::Int(1));
    node.set("params", Value::Map(Map::default()));
    node.set("pos", [at[0], at[1] + 90.0].into());
    if let Some(group) = was.get(crate::GROUP) {
        node.set(crate::GROUP, group.clone());
    }
    nodes.set(&free, Value::Map(node));
    meshes.insert(id.clone(), free.clone());
    free
}
