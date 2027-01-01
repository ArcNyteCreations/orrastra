// SPDX-License-Identifier: GPL-3.0-or-later
//! Paint on objects. A layer is a node, and an object names the topmost one; what is below hangs on that.

use anyhow::{Result, anyhow, ensure};
use orrastra_scene::{Kind, Name, Setting, Wire};

use super::nodes::STEP;
use super::objects::delete_unused;
use super::{Args, Command, PICKED, Run, maybe, new, objects, plain, text};
use crate::Edit;

const LAYERS: [&str; 3] = ["fill", "folder", "filter"];

pub(super) fn list() -> Vec<Command> {
    let layer = Setting {
        kind: Kind::Choice(LAYERS.map(Name::from).into()),
        default: LAYERS[0].into(),
        ..text(
            "layer",
            "Layer",
            "Fill: a color or a picture. Folder: layers that go together. Filter: changes what is below",
        )
    };
    vec![
        Command {
            words: "layers fill folder filter color",
            inputs: vec![objects(), layer, new()],
            refuses: PICKED,
            long: true,
            ..plain(
                "add_paint_layer",
                "Add Paint Layer...",
                ("Object", 6),
                "Put a new layer on top of the paint of what is picked. Objects with the same paint share the layer",
                Run::Change(add),
            )
        },
        Command {
            words: "layers use assign",
            inputs: vec![
                objects(),
                maybe(text("node", "Node", "The one picked last when left out")),
            ],
            refuses: |s| match (PICKED(s), s.nodes.is_empty()) {
                (Some(why), _) => Some(why),
                (_, true) => Some("No node is picked in the node editor"),
                _ => None,
            },
            ..plain(
                "show_paint",
                "Make It the Object's Paint",
                ("Node", 4),
                "Paint what is picked with this layer and those below it",
                Run::Change(show),
            )
        },
        Command {
            words: "layers delete strip bare",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            ..plain(
                "remove_paint",
                "Remove Paint",
                ("Object", 6),
                "Take all paint off what is picked. Its material shows again",
                Run::Change(remove),
            )
        },
    ]
}

/// One layer for each paint there is among them.
fn add(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut paints: Vec<(Option<Name>, Vec<Name>)> = vec![];
    for id in args.objects(&edit.state)? {
        let object = edit.object(&id)?;
        if object.node().is_none() {
            continue;
        }
        // one that is gone is as none
        let below = object.paint().filter(|p| edit.state.scene.nodes().get(p).is_some());
        match paints.iter_mut().find(|(paint, _)| paint.as_ref() == below) {
            Some((_, all)) => all.push(id),
            None => paints.push((below.cloned(), vec![id])),
        }
    }
    ensure!(!paints.is_empty(), "Nothing of what is picked has a shape to paint on");
    let kind = format!("paint_{}", args.text("layer"));
    let mut made = vec![];
    for (below, on) in paints {
        let under = below.clone().or_else(|| edit.object(&on[0]).ok()?.node().cloned());
        let [x, y] = under.map_or([0.0; 2], |node| edit.place(&node));
        let to = if below.is_some() { [x + STEP, y] } else { [x, y + STEP] };
        let node = edit.add_node(&kind, to)?;
        if let Some(below) = below {
            edit.wires_into(&node, |all| all.push(Wire::new(&below, "layers", &node, "layers")));
        }
        edit.paint_with(&on, Some(&node))?;
        made.push(node);
    }
    edit.state.nodes = made.into();
    Ok(())
}

fn show(edit: &mut Edit, args: &Args) -> Result<()> {
    let node = args.given("node")?.and_then(|n| n.first().cloned());
    let node = node.or_else(|| edit.state.nodes.last().cloned());
    let node = node.ok_or_else(|| anyhow!("No node is picked in the node editor"))?;
    let kind = edit.state.scene.kind(&edit.node(&node)?);
    let is_paint = kind.is_none_or(|k| k.outputs.first().is_some_and(|o| *o.carries == *"layers"));
    ensure!(is_paint, "{} is no layer of paint", edit.state.scene.title(&node));
    let on = args.objects(&edit.state)?;
    edit.paint_with(&on, Some(&node))
}

fn remove(edit: &mut Edit, args: &Args) -> Result<()> {
    let on = args.objects(&edit.state)?;
    let had: Vec<Name> = on
        .iter()
        .filter_map(|id| edit.object(id).ok()?.paint().cloned())
        .collect();
    ensure!(!had.is_empty(), "There is no paint on what is picked");
    edit.paint_with(&on, None)?;
    had.into_iter().for_each(|node| delete_unused(edit, node));
    edit.pick_what_is_left();
    Ok(())
}
