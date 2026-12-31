// SPDX-License-Identifier: GPL-3.0-or-later
//! Copying objects to the clipboard, and putting in what comes from there or from another scene. Both are a piece of a scene
//! (`Scene::piece`).

use std::collections::HashMap;

use anyhow::{Context, Result, bail, ensure};
use orrastra_scene::{Name, Scene, Value};

use super::collections::{free_label, into_active};
use super::{Command, PICKED, Run, Where, maybe, new, objects, parents, plain, text};
use crate::{Edit, State, Urgency};

pub(super) fn list() -> Vec<Command> {
    vec![
        Command {
            keys: &["Ctrl+C"],
            at: Where::View,
            words: "clipboard",
            inputs: vec![objects()],
            refuses: PICKED,
            ..plain(
                "copy",
                "Copy",
                ("Edit", 1),
                "Copy what is picked, to paste it here or in another Orrastra",
                Run::Outside(|d, s, a| {
                    let all = a.objects(s)?;
                    copy(d, s, "Copying", move |s| of(s, &all, &[]));
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+V"],
            at: Where::View,
            words: "clipboard insert",
            inputs: vec![
                text("piece", "Piece", "What was copied, as text"),
                maybe(text("at", "Place", "Where the cards go in the node editor")),
                new(),
            ],
            long: true,
            ..plain(
                "paste",
                "Paste",
                ("Edit", 1),
                "Put in what was copied, in the same place, into the active collection",
                Run::Change(|e, a| {
                    ensure!(!a.text("piece").is_empty(), "Nothing was copied");
                    let piece = Scene::read(a.text("piece")).context("What was copied is nothing from Orrastra")?;
                    if let Some(format) = piece.newer() {
                        e.say(format!(
                            "This was copied in a newer Orrastra (format {format}). What this one doesn't know is kept, but not shown"
                        ));
                    }
                    put(e, &piece, a.0.get("at").and_then(Value::numbers))
                }),
            )
        },
    ]
}

/// Writes a piece for the clipboard, in a job.
pub(super) fn copy(
    desk: &crate::Desk,
    state: &State,
    name: &'static str,
    piece: impl FnOnce(&State) -> Result<Scene> + Send + 'static,
) {
    let (state, desk) = (state.clone(), desk.clone());
    let work = move |_: &std::sync::Arc<crate::Job>| {
        let piece = piece(&state)?;
        let names = piece.objects().in_order().into_iter().map(|(id, _)| &**piece.label(id));
        let names = names.collect::<Vec<_>>().join("\n");
        let many = piece.objects().len();
        let what = match many {
            0 => format!("{} nodes", piece.nodes().len()),
            1 => names.clone(),
            many => format!("{many} objects"),
        };
        Ok((piece.write(), names, what))
    };
    desk.jobs().start("copy", name, Urgency::Hand, work, {
        let desk = desk.clone();
        move |done| match done {
            Ok((piece, names, what)) => {
                desk.copied(piece, names);
                desk.tell(&format!("Copied {what}"), false);
            }
            Err(e) => desk.tell(&format!("{e:#}"), true),
        }
    });
}

/// These objects as a piece. One whose parent stays behind goes from it and stays in its place.
pub(super) fn of(state: &State, objects: &[Name], collections: &[Name]) -> Result<Scene> {
    let mut edit = Edit::new(state.clone());
    let all: std::collections::HashSet<&Name> = objects.iter().collect();
    for id in objects {
        let object = edit.state.scene.objects().get(id);
        if object.and_then(|o| o.parent()).is_some_and(|p| !all.contains(p)) {
            parents::let_go(&mut edit, id)?;
        }
    }
    Ok(edit.state.scene.piece(objects, &[], collections))
}

/// Puts a piece into the scene: everything gets an id of its own, and a name no other has. `at` is the place of its cards in the
/// node editor.
pub(super) fn put(edit: &mut Edit, piece: &Scene, at: Option<[f64; 2]>) -> Result<()> {
    if piece.objects().is_empty() && piece.nodes().is_empty() && piece.collections().is_empty() {
        bail!("There is nothing in it");
    }
    let piece = edit.scene().take_in(piece);
    let ids = piece.ids();
    let new: HashMap<Name, Name> = ids.into_iter().map(|id| Ok((id, edit.id()?))).collect::<Result<_>>()?;
    let piece = piece.with_ids(&new);
    edit.scene().add_groups(&piece);

    for (id, action) in piece.actions().in_order() {
        edit.put_action(id, action.as_ref().clone());
    }
    let corner = piece
        .nodes()
        .iter()
        .map(|(_, n)| n.at())
        .fold([f64::MAX; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])]);
    let to = at.unwrap_or_else(|| [0.0, edit.state.scene.nodes().len() as f64 * 62.0]); // where nothing is yet
    let mut nodes = vec![];
    for (id, node) in piece.nodes().in_order() {
        let mut node = node.as_ref().clone();
        let [x, y] = node.at();
        node.put_at([x - corner[0] + to[0], y - corner[1] + to[1]]);
        edit.put_node(id, node);
        nodes.push(id.clone());
    }
    for (id, _) in piece.nodes().iter() {
        for wire in piece.wires_in(id) {
            edit.scene().add_wire(wire.as_ref().clone());
        }
    }
    for (id, collection) in piece.collections().in_order() {
        let mut one = collection.as_ref().clone();
        let label = free_label(&edit.state.scene, one.label().unwrap_or(id));
        one.set("label", label.as_str().into());
        if one.parent().is_none_or(|p| piece.collections().get(p).is_none()) {
            let active = edit.state.collections.last().cloned();
            one.set("parent", active.map_or(Value::Null, Value::Text));
        }
        edit.put_collection(id, one);
    }
    let mut objects = vec![];
    for (id, object) in piece.objects().in_order() {
        let mut object = object.as_ref().clone();
        let label = edit.state.scene.free_label(object.label().unwrap_or(id));
        object.set("label", label.as_str().into());
        if object.collections().next().is_none() {
            into_active(edit, &mut object);
        }
        edit.put_object(id, object);
        objects.push(id.clone());
    }
    let scene = &edit.state.scene;
    let there = |id: &Name| scene.objects().get(id).is_some() || scene.nodes().get(id).is_some();
    let lost = piece.left_behind().iter().filter(|id| !there(id)).count();
    let mut said = vec![];
    let without = piece.left_out();
    if !without.is_empty() {
        let names: Vec<&str> = without.iter().map(|n| &**n).collect();
        said.push(format!(
            "Sculpted shapes can't come along yet, so this came without: {}",
            names.join(", ")
        ));
    }
    if lost > 0 {
        let what = if lost == 1 {
            "1 thing"
        } else {
            &format!("{lost} things")
        };
        said.push(format!("It follows or looks at {what} that stayed in the other scene"));
    }
    if !said.is_empty() {
        edit.say(said.join(". "));
    }
    if objects.is_empty() {
        edit.state.nodes = nodes.into();
    } else {
        edit.pick(objects);
    }
    Ok(())
}
