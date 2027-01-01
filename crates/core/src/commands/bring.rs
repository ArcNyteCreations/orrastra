// SPDX-License-Identifier: GPL-3.0-or-later
//! Copying objects to the clipboard, and putting in what comes from there or from another scene. Both are a piece of a scene
//! (`Scene::piece`).

use std::collections::HashMap;

use anyhow::{Result, bail, ensure};
use orrastra_scene::{Map, Name, ON_CANVAS, Scene, Value};

use super::collections::{free_label, into_active};
use super::{
    Args, Command, NODES_PICKED, PICKED, Run, Where, maybe, new, nodes, objects, parents, plain, switch, text, three,
};
use crate::canvas::names;
use crate::graph::nodes_of;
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
            keys: &["Ctrl+C"],
            at: Where::Nodes,
            words: "clipboard",
            inputs: vec![nodes()],
            refuses: NODES_PICKED,
            ..plain(
                "copy_nodes",
                "Copy Nodes",
                ("Node", 8),
                "Copy what is picked in the node editor, to paste it here or in another Orrastra",
                Run::Outside(|d, s, a| {
                    let all = a.nodes(s)?;
                    copy(d, s, "Copying", move |s| of_canvas(s, &all));
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Shift+D"],
            at: Where::Nodes,
            words: "copy again",
            inputs: vec![
                nodes(),
                switch("keep", "Keep Wires", "What comes into them comes into the copies too"),
                maybe(three(
                    "by",
                    "By",
                    "How far from the old ones; a little when left out",
                    100.0,
                )),
                new(),
            ],
            refuses: NODES_PICKED,
            long: true,
            ..plain(
                "duplicate_nodes",
                "Duplicate Nodes",
                ("Node", 8),
                "Copy what is picked in the node editor, with the wires between",
                Run::Change(duplicate),
            )
        },
        Command {
            keys: &["Ctrl+V"],
            at: Where::View,
            words: "clipboard insert",
            inputs: vec![
                text("piece", "Piece", "What was copied, as text"),
                maybe(text("at", "Place", "Where the cards go in the node editor")),
                super::frames::shown(),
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
                    // where a text that is no scene stops being one says nothing to a person
                    let Ok(piece) = Scene::read(a.text("piece")) else {
                        bail!("What was copied is nothing from Orrastra, so there is nothing to paste");
                    };
                    if let Some(format) = piece.newer() {
                        e.say(format!(
                            "This was copied in a newer Orrastra (format {format}). What this one doesn't know is kept, but not shown"
                        ));
                    }
                    put(e, &piece, a.0.get("at").and_then(Value::numbers))?;
                    if piece.objects().is_empty() {
                        into_group(e, super::frames::open_group(e, a).as_ref())?;
                    }
                    Ok(())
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
    // with what they are cut with, or there would be no hole
    let cutters = super::tied::cutters_of(&state.scene, objects);
    let objects = &[objects, &cutters].concat()[..];
    edit.begin(&orrastra_scene::new_id(super::chance()))?;
    super::tied::each_apart(&mut edit, |c| !collections.contains(c))?;
    let all: std::collections::HashSet<&Name> = objects.iter().collect();
    super::tied::let_go(&mut edit, |id| !all.contains(id))?;
    for id in objects {
        let object = edit.state.scene.objects().get(id);
        if object.and_then(|o| o.parent()).is_some_and(|p| !all.contains(p)) {
            parents::let_go(&mut edit, id)?;
        }
    }
    Ok(edit.state.scene.piece(objects, &[], collections))
}

/// What is picked in the node editor as a piece, without the group it is in.
fn of_canvas(state: &State, picked: &[Name]) -> Result<Scene> {
    let mut edit = Edit::new(state.clone());
    for id in picked {
        edit.put_into(id, None)?;
    }
    let scene = &edit.state.scene;
    let named = picked
        .iter()
        .chain(picked.iter().flat_map(|id| scene.groups_within(id)));
    let nodes = nodes_of(scene, picked);
    let framed = nodes
        .iter()
        .filter(|n| !picked.contains(n) && picked.iter().all(|p| !scene.nodes_within(p).contains(n)));
    let framed: Vec<Name> = framed.cloned().collect();
    let mut all: Vec<Name> = named.cloned().chain(nodes).collect();
    // what lies in a frame that is picked comes out of the group too
    for id in &framed {
        edit.put_into(id, None)?;
    }
    all.sort();
    all.dedup();
    Ok(edit.state.scene.piece(&[], &all, &[]))
}

fn into_group(edit: &mut Edit, group: Option<&Name>) -> Result<()> {
    if group.is_none() {
        return Ok(());
    }
    let picked = edit.state.nodes.to_vec();
    let mut all = nodes_of(&edit.state.scene, &picked);
    all.retain(|n| edit.state.scene.group_of(n).is_none()); // those in a frame
    all.extend(picked);
    all.iter().try_for_each(|id| edit.put_into(id, group))
}

fn duplicate(edit: &mut Edit, args: &Args) -> Result<()> {
    let picked = args.nodes(&edit.state)?;
    let old = edit.state.scene.clone();
    let piece = of_canvas(&edit.state, &picked)?;
    let around = picked.first().and_then(|p| crate::graph::group_of(&old, p));
    let low = |all: &[Name]| {
        let at = all.iter().map(|id| edit.place(id));
        at.fold([f64::MAX; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])])
    };
    let mut every = nodes_of(&old, &picked);
    every.extend(picked.iter().cloned());
    let [x, y] = low(&every);
    let [by_x, by_y] = args
        .0
        .get("by")
        .and_then(|by| by.numbers::<3>())
        .map_or([15.0, 10.0], |[x, y, _]| [x, y]);
    let new = put(edit, &piece, Some([x + by_x, y + by_y]))?;
    into_group(edit, around.as_ref())?;
    if args.is("keep") {
        for (id, _) in piece.nodes().iter() {
            for wire in old.wires_in(id).filter(|w| piece.nodes().get(&w.from).is_none()) {
                edit.wires_into(&new[id], |all| all.push(wire.between(&wire.from, &new[id])));
            }
        }
    }
    Ok(())
}

/// Puts a piece into the scene: everything gets an id of its own, and a name no other has. `at` is the place of its cards in the
/// node editor. Gives the new ids.
pub(super) fn put(edit: &mut Edit, piece: &Scene, at: Option<[f64; 2]>) -> Result<HashMap<Name, Name>> {
    if piece.ids().is_empty() {
        bail!("There is nothing in it");
    }
    let had: std::collections::HashSet<Name> = edit.state.scene.materials().iter().map(|(id, _)| id.clone()).collect();
    let piece = edit.scene().take_in(piece);
    let ids = piece.ids();
    let new: HashMap<Name, Name> = ids.into_iter().map(|id| Ok((id, edit.id()?))).collect::<Result<_>>()?;
    let piece = piece.with_ids(&new);
    let materials = edit.state.scene.materials().iter();
    let came: Vec<_> = materials
        .filter(|(id, _)| !had.contains(*id))
        .map(|(id, m)| (id.clone(), m.with_nodes(&new)))
        .collect();
    came.into_iter()
        .for_each(|(id, material)| edit.put_material(&id, material));

    for (id, action) in piece.actions().in_order() {
        edit.put_action(id, action.as_ref().clone());
    }
    // everything on the canvas of the node editor keeps its place beside the rest
    let place = |one: &Map| one.get("pos").and_then(Value::numbers::<2>);
    let rect = |one: &Map| one.get("rect").and_then(Value::numbers::<4>);
    let lists = ON_CANVAS.map(|list| (list, piece.graph(list).and_then(Value::list).unwrap_or_default()));
    let lying = lists
        .iter()
        .flat_map(|(_, all)| *all)
        .filter_map(|one| rect(one.map()?).map(|[x, y, ..]| [x, y]));
    let corner = piece
        .nodes()
        .iter()
        .map(|(_, n)| n.at())
        .chain(piece.groups().filter_map(|(_, group)| place(group)))
        .chain(lying)
        .fold([f64::MAX; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])]);
    let to = at.unwrap_or_else(|| [0.0, edit.state.scene.nodes().len() as f64 * 62.0]); // where nothing is yet
    let moved = |[x, y]: [f64; 2]| [x - corner[0] + to[0], y - corner[1] + to[1]];
    for (id, group) in piece.groups() {
        let mut group = group.clone();
        group.set("pos", moved(place(&group).unwrap_or_default()).into());
        edit.put_group(id, Some(group));
    }
    for (list, all) in lists {
        let new = all.iter().filter_map(Value::map).map(|one| {
            let mut one = one.clone();
            if let Some([x, y, w, h]) = rect(&one) {
                let [x, y] = moved([x, y]);
                one.set("rect", [x, y, w, h].into());
            }
            Value::Map(one)
        });
        let new: Vec<Value> = new.collect();
        edit.list(list, |all| all.extend(new));
    }
    for (id, node) in piece.nodes().in_order() {
        let mut node = node.as_ref().clone();
        node.put_at(moved(node.at()));
        edit.put_node(id, node);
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
        let scene = &edit.state.scene;
        // what lies in a group or a frame is picked with it
        let on_top = |id: &Name| scene.group_of(id).is_none();
        let framed: Vec<Name> = lists
            .iter()
            .flat_map(|(_, all)| *all)
            .filter_map(Value::map)
            .flat_map(|f| names(f, "nodes"))
            .collect();
        let ids = piece.ids();
        edit.state.nodes = ids
            .into_iter()
            .filter(|id| scene.nodes().get(id).is_some() || scene.actions().get(id).is_none())
            .filter(|id| on_top(id) && !framed.contains(id))
            .collect();
    } else {
        edit.pick(objects);
    }
    Ok(new)
}
