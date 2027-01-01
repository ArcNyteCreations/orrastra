// SPDX-License-Identifier: GPL-3.0-or-later
//! Ropes, cables and chains that hang.

use std::collections::HashMap;

use anyhow::{Result, ensure};
use orrastra_scene::{Material, Matrix, Name, Object, Value, matter};

use super::{Args, Command, Run, new, objects, one_of, plain};
use crate::Edit;

/// The type of node that gives one.
pub(super) const KIND: &str = "hanging_cable";

/// How thick each is at first, and what it is made of.
const KINDS: [(&str, &str, f64, &str); 3] = [
    ("rope", "Rope", 0.02, "wood"),
    ("cable", "Cable", 0.012, "rubber"),
    ("chain", "Chain", 0.008, "steel"),
];

pub(super) fn list() -> Vec<Command> {
    vec![Command {
        words: "rope cable chain wire hang catenary curve",
        inputs: vec![
            one_of(
                "kind",
                "Type",
                "Three strands laid round each other, a smooth one, or links",
                &KINDS.map(|k| k.0),
            ),
            objects(),
            new(),
        ],
        ..plain(
            "hang_cable",
            "Hanging Cable",
            ("Add", 3),
            "Hang a rope, cable or chain. With two objects picked it hangs from one to the other and follows them. Else it hangs at the 3D cursor",
            Run::Change(hang),
        )
    }]
}

fn hang(edit: &mut Edit, args: &Args) -> Result<()> {
    let of = KINDS.iter().find(|k| k.0 == args.text("kind")).unwrap_or(&KINDS[0]);
    let held = args.objects(&edit.state)?;
    let object = edit.id()?;
    let below = edit.state.scene.nodes().len() as f64 * 62.0; // a free spot in the node editor, without looking at all
    let node = edit.add_node(KIND, [0.0, below])?;
    edit.set(&node, "kind", of.0.into())?;
    edit.set(&node, "thickness", of.2.into())?;
    edit.set(&node, "from", Value::Text(object.clone()))?;
    let mut record = Object::new(&edit.state.scene.free_label(of.1), Some(&node));
    match &held[..] {
        [one, other] => hold(edit, &node, [one, other])?,
        _ => {
            edit.set(&node, "start", [-1.0, 0.0, 2.0].into())?;
            edit.set(&node, "end", [1.0, 0.0, 2.0].into())?;
            edit.set(&node, "sag", 0.2.into())?;
            super::planes::stand_new(&edit.state.scene, &mut record, 0.0, args);
        }
    }
    let id = edit.id()?;
    let stuff = matter(of.3).expect("it is in the table");
    let mut material = Material::new(&edit.state.scene.free_material_label(of.1), stuff);
    if of.0 == "rope" {
        material.set("principled.roughness", 0.95.into());
    }
    edit.put_material(&id, material);
    record.set("material", Value::Text(id));
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    Ok(())
}

/// It keeps its length when one of them moves, as a real one does.
fn hold(edit: &mut Edit, node: &Name, ends: [&Name; 2]) -> Result<()> {
    let mut places = edit.places();
    let at = ends.map(|id| places.world_and_origin(id).map(|(_, at)| at));
    drop(places);
    let [Some(from), Some(to)] = at else {
        anyhow::bail!("Where they stand isn't known, so nothing can hang between them")
    };
    let way: [f64; 3] = std::array::from_fn(|k| to[k] - from[k]);
    let far = way.iter().map(|x| x * x).sum::<f64>().sqrt();
    ensure!(far > 1e-6, "Both stand at the same place");
    for (id, at, holder) in [("start", from, ends[0]), ("end", to, ends[1])] {
        edit.set(node, id, at.into())?;
        edit.set(node, &format!("{id}_on"), Value::Text(holder.clone()))?;
    }
    edit.set(node, "by", "length".into())?;
    edit.set(node, "sag", (0.1 * far).into())?;
    edit.set(node, "length", orrastra_nodes::cable_length(way, 0.1 * far).into())
}

/// Each end, and the setting that names what holds it.
const ENDS: [(&str, &str); 2] = [("start", "start_on"), ("end", "end_on")];

fn named(edit: &Edit, node: &Name, setting: &str) -> Name {
    let node = edit.state.scene.nodes().get(node);
    let value = node.and_then(|n| n.setting(setting)).and_then(Value::text);
    value.unwrap_or_default().into()
}

/// A copy that was made together with what holds it hangs from those copies. One made alone stays as the original is, beside it.
pub(super) fn among(edit: &mut Edit, node: &Name, copies: &HashMap<Name, Name>) -> Result<()> {
    if !edit.state.scene.nodes().get(node).is_some_and(|n| *n.kind == *KIND) {
        return Ok(());
    }
    let held = ENDS.map(|(_, on)| (on, copies.get(&named(edit, node, on)).cloned()));
    if held.iter().all(|(_, copy)| copy.is_none()) {
        return Ok(());
    }
    let from = ("from", copies.get(&named(edit, node, "from")).cloned());
    for (setting, copy) in held.into_iter().chain([from]) {
        if let Some(copy) = copy {
            edit.set(node, setting, Value::Text(copy))?;
        }
    }
    Ok(())
}

/// Before some objects go: an end that one of them held stays where it is now. When the one goes that it is seen from, both do.
pub(super) fn let_go(edit: &mut Edit, gone: impl Fn(&Name) -> bool) -> Result<()> {
    let all: Vec<Name> = edit.state.scene.nodes_typed(KIND).cloned().collect();
    for node in all {
        let from = named(edit, &node, "from");
        let here = match &*from {
            "" => Some(Matrix::NONE),
            _ => edit.world(&from).back(),
        };
        let Some(here) = here else { continue };
        for (end, on) in ENDS {
            let holder = named(edit, &node, on);
            if holder.is_empty() || !(gone(&holder) || gone(&from)) {
                continue;
            }
            let at = edit.places().world_and_origin(&holder).map(|(_, at)| at);
            if let Some(at) = at {
                edit.set(&node, end, here.of(&Matrix { at, ..Matrix::NONE }).at.into())?;
                edit.set(&node, on, "".into())?;
            }
        }
    }
    Ok(())
}
