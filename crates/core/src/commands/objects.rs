// SPDX-License-Identifier: GPL-3.0-or-later
//! Objects: making, copying, joining, naming, hiding and removing them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_nodes::Time;
use orrastra_scene::{
    Constraint, Kind, Map, Matrix, Name, Node, Object, Rotation, Scene, Value, constraint_of, object_setting,
};

use super::bevels::BEVEL;
use super::{
    Args, Command, PICKED, Run, TWO, Unseen, Where, maybe, new, objects, one_of, parents, places, plain, text,
};
use crate::Edit;
use crate::edit::checked;

pub(super) fn list() -> Vec<Command> {
    let (change, answer) = (Run::Change, Run::Answer);
    let mut all = vec![
        Command {
            words: "unlink instance own copy",
            inputs: vec![objects(), new()],
            refuses: PICKED,
            long: true,
            ..plain(
                "make_single_user",
                "Make Single User",
                ("Object", 3),
                "Give what is picked a shape and paint of its own, apart from its linked copies",
                change(|e, a| {
                    let all = a.objects(&e.state)?;
                    let many = single(e, &all)?;
                    ensure!(many > 0, "Nothing of this shares its shape or its paint");
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["X", "Delete"],
            at: Where::View,
            words: "remove erase",
            inputs: vec![objects(), new()],
            refuses: PICKED,
            long: true,
            ..plain(
                "delete",
                "Delete",
                ("Edit", 1),
                "Remove what is picked. What it was the parent of stays in its place",
                change(|e, a| {
                    let all = a.objects(&e.state)?;
                    super::loading::say_unloaded(e, &all);
                    delete_free(e, all)
                }),
            )
        },
        Command {
            words: "remove erase children",
            inputs: vec![objects(), new()],
            refuses: PICKED,
            long: true,
            ..plain(
                "delete_hierarchy",
                "Delete Hierarchy",
                ("Edit", 1),
                "Remove what is picked with everything that goes along with it",
                change(|e, a| {
                    let picked = a.objects(&e.state)?;
                    let all = with_children(&e.state.scene, &picked);
                    let more = all.len() - picked.len();
                    if more > 0 {
                        e.say_done(format!("Deleted with {more} that went along"));
                    }
                    delete_free(e, all)
                }),
            )
        },
        Command {
            keys: &["Ctrl+Num -"],
            at: Where::View,
            words: "boolean subtract difference hole carve",
            icon: Some("cut"),
            inputs: vec![objects(), new()],
            refuses: TWO,
            unseen: Unseen::NotActive,
            ..plain(
                "cut",
                "Cut",
                ("Object", 4),
                "Cut the others out of the active one, picked last",
                change(|e, a| combine(e, a, "subtract")),
            )
        },
        Command {
            keys: &["Ctrl+J"],
            at: Where::View,
            words: "boolean union merge combine",
            icon: Some("join"),
            inputs: vec![objects(), new()],
            refuses: TWO,
            unseen: Unseen::NotActive,
            ..plain(
                "join",
                "Join",
                ("Object", 4),
                "Join the others to the active one, picked last. Its name, place and origin stay",
                change(|e, a| combine(e, a, "union")),
            )
        },
        Command {
            words: "override instance single one tree scatter linked",
            inputs: vec![
                maybe(text(
                    "object",
                    "Object",
                    "Whose copies are meant. The active object when left out",
                )),
                text(
                    "copy",
                    "Copy",
                    "The id of the copy. In copies of copies the ids of those it is in come first: 12/7",
                ),
                new(),
            ],
            refuses: PICKED,
            ..plain(
                "change_copy",
                "Change One Copy...",
                ("Object", 3),
                "Move, turn, size, hide or paint one copy of many. Point at it and right-click, and its id is filled in",
                change(change_copy),
            )
        },
        Command {
            keys: &["F2"],
            at: Where::View,
            words: "name label",
            inputs: vec![objects(), text("label", "Name", "The new name")],
            refuses: PICKED,
            ..plain(
                "rename",
                "Rename...",
                ("Object", 7),
                "Give the active object a name",
                change(rename),
            )
        },
        Command {
            words: "axes null locator helper parent",
            inputs: [
                vec![one_of(
                    "type",
                    "Display",
                    "How it is drawn",
                    &["PLAIN_AXES", "ARROWS", "CUBE", "SPHERE", "CIRCLE"],
                )],
                super::planes::standing(),
                vec![new()],
            ]
            .concat(),
            ..plain(
                "add_empty",
                "Empty",
                ("Add", 1),
                "Add a place without a shape, to parent things to. Never in renders",
                change(add_empty),
            )
        },
        Command {
            menu: None,
            ..plain(
                "list_objects",
                "Objects",
                ("", 0),
                "The ids of all objects and their names",
                answer(|s, _| {
                    let one = |(id, _): (&Name, &Arc<Object>)| (id.clone(), Value::Text(s.scene.label(id).clone()));
                    Ok(Value::Map(s.scene.objects().iter().map(one).collect()))
                }),
            )
        },
        Command {
            menu: None,
            inputs: vec![maybe(text(
                "names",
                "Names",
                "The objects to ask about; all when left out",
            ))],
            ..plain(
                "get_objects",
                "Objects in full",
                ("", 0),
                "Everything about many objects at once, and under `world` where each stands: three rows of four numbers",
                answer(|s, a| {
                    let first = Time::first(&s.scene);
                    let frame = a.frame().unwrap_or(first.frame);
                    let mut places = orrastra_nodes::places(&s.scene, Time { frame, ..first });
                    let ids: Vec<Name> = match a.given("names")? {
                        Some(names) => names.iter().map(|n| super::find_object(s, n)).collect::<Result<_>>()?,
                        None => s.scene.objects().iter().map(|(id, _)| id.clone()).collect(),
                    };
                    let mut all = vec![];
                    for id in ids {
                        let object = s
                            .scene
                            .objects()
                            .get(&id)
                            .ok_or_else(|| anyhow!("There is no object {id}"))?;
                        let mut record = object.all().clone();
                        record.set("world", places.world(&id).unwrap_or(Matrix::NONE).value());
                        all.push((id, Value::Map(record)));
                    }
                    Ok(Value::Map(all.into_iter().collect()))
                }),
            )
        },
    ];
    for (id, name, icon, of, words) in [
        (
            "add_cube",
            "Cube",
            "cube",
            "field_box",
            "shape mesh primitive object create box block brick slab wall floor plane",
        ),
        (
            "add_cylinder",
            "Cylinder",
            "cylinder",
            "field_cylinder",
            "shape mesh primitive object create pipe tube rod",
        ),
        (
            "add_sphere",
            "Sphere",
            "sphere",
            "field_sphere",
            "shape mesh primitive object create ball",
        ),
        (
            "add_cone",
            "Cone",
            "cone",
            "field_cone",
            "shape mesh primitive object create",
        ),
        (
            "add_torus",
            "Torus",
            "torus",
            "field_torus",
            "shape mesh primitive object create ring donut",
        ),
        (
            "add_capsule",
            "Capsule",
            "capsule",
            "field_capsule",
            "shape mesh primitive object create pill",
        ),
    ] {
        let mut kind = text("type", "Type", "");
        kind.default = of.into();
        all.push(Command {
            icon: Some(icon),
            words,
            inputs: [
                vec![kind],
                super::steps::shaped(),
                super::planes::standing(),
                vec![new()],
            ]
            .concat(),
            ..plain(
                id,
                name,
                ("Add", 0),
                "Add this shape on the work plane, at the 3D cursor",
                change(super::steps::add_object),
            )
        });
    }
    all
}

/// A name as it is kept: one way of writing each letter, no line breaks, nothing around it. None when nothing is left.
pub(super) fn tidy(label: &str) -> Option<String> {
    let nfc = icu_normalizer::ComposingNormalizerBorrowed::new_nfc();
    let one = |c: char| if c.is_whitespace() { ' ' } else { c };
    let clean: String = label.chars().map(one).filter(|c| !c.is_control()).collect();
    let clean = nfc.normalize(clean.trim()).into_owned();
    (!clean.is_empty()).then_some(clean)
}

fn add_empty(edit: &mut Edit, args: &Args) -> Result<()> {
    let object = edit.id()?;
    let mut record = Object::new(&edit.state.scene.free_label("Empty"), None);
    super::planes::stand_new(&edit.state.scene, &mut record, 0.0, args);
    record.set("display_type", args.text("type").into());
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    Ok(())
}

/// Copies a node with everything it is made of, but for what is in `copies` already.
pub(super) fn copy_shape(edit: &mut Edit, node: &Name, copies: &mut HashMap<Name, Name>) -> Result<Name> {
    let (mut next, mut fresh) = (vec![node.clone()], vec![]);
    while let Some(old) = next.pop() {
        if copies.contains_key(&old) {
            continue;
        }
        let mut node = edit.bare_node(&old)?;
        let [x, y] = node.at();
        node.put_at([x + 40.0, y + 40.0]);
        let new = edit.id()?;
        edit.own_action(&new, &mut node);
        edit.put_node(&new, node);
        let scene = &edit.state.scene;
        let there = scene.wires_in(&old).filter(|w| scene.nodes().get(&w.from).is_some());
        next.extend(there.map(|w| w.from.clone()));
        copies.insert(old.clone(), new);
        fresh.push(old);
    }
    for old in fresh {
        if let Some(node) = hung_on(&edit.state.scene, &copies[&old], copies) {
            edit.put_bare_node(&copies[&old], node);
        }
        let wires: Vec<_> = edit.state.scene.wires_in(&old).cloned().collect();
        for w in wires {
            let from = copies.get(&w.from).unwrap_or(&w.from); // or it is lost
            edit.scene().add_wire(w.between(from, &copies[&old]));
        }
    }
    Ok(copies[node].clone())
}

/// A node with what it hangs on faces of these steps on the same faces of their copies. None when it hangs on none of them.
pub(super) fn hung_on(scene: &Scene, id: &Name, copies: &HashMap<Name, Name>) -> Option<Node> {
    let mut node = Node::clone(scene.nodes().get(id)?);
    let settings = scene.kind(&node).into_iter().flat_map(|k| &k.settings);
    // the old app wrote its bevels down as text
    let old_bevels = *node.kind == *BEVEL;
    let parts: Vec<_> = settings
        .filter(|s| matches!(s.kind, Kind::Parts) || old_bevels && *s.id == *"edits")
        .collect();
    let renamed = (!parts.is_empty()).then(|| node.with_ids(copies))?;
    let mut any = false;
    for setting in parts {
        let new = renamed.setting(&setting.id).cloned();
        if let Some(new) = new.filter(|new| node.setting(&setting.id) != Some(new)) {
            node.set(&setting.id, new);
            any = true;
        }
    }
    any.then_some(node)
}

/// The shape of an object has copies of these steps now. Where its paint hangs on them, the object gets paint of its own that hangs
/// on the copies.
pub(super) fn paint_goes_along(edit: &mut Edit, object: &mut Object, copies: &HashMap<Name, Name>) -> Result<()> {
    let Some(paint) = object.paint().cloned() else {
        return Ok(());
    };
    let scene = &edit.state.scene;
    if scene.nodes().get(&paint).is_some() {
        let layers = scene.steps(&paint, usize::MAX);
        if layers.iter().any(|layer| hung_on(scene, layer, copies).is_some()) {
            let new = copy_shape(edit, &paint, &mut copies.clone())?;
            object.set("paint", Value::Text(new));
        }
    }
    Ok(())
}

/// What an object says that we know how to copy. The rest comes along as it is, and may still point at the original.
fn is_known(what: &str) -> bool {
    [
        "label",
        "node",
        "paint",
        "collections",
        "slant",
        "parent_inverse",
        "parent_later",
        "parent_part",
        "origin_part",
        "locked",
        "constraints",
        "action",
        "expr",
    ]
    .contains(&what)
        || object_setting(what).is_some()
}

/// Where a copy goes by what was copied with it, it goes by that copy: later parents and constraints.
fn among(object: &mut Object, copies: &HashMap<Name, Name>) {
    let other = |of: &Map, what: &str| {
        let mut of = of.clone();
        if let Some(copy) = of.text(what).and_then(|name| copies.get(name)).cloned() {
            of.set(what, Value::Text(copy));
        }
        Value::Map(of)
    };
    let all: Vec<Constraint> = object.constraints().collect();
    if !all.is_empty() {
        let all = all.iter().map(|c| other(&c.0, "target"));
        object.set("constraints", Value::List(all.collect()));
    }
    if let Some(later) = object.all().get("parent_later").and_then(Value::list) {
        let later = later.iter().map(|one| match one {
            Value::Map(one) => other(one, "parent"),
            one => one.clone(),
        });
        object.set("parent_later", Value::List(later.collect()));
    }
}

/// Copies these, once each. Which copy is whose. They stand where the originals do, and nothing is picked yet.
pub(super) fn copy_all(edit: &mut Edit, all: &[Name], linked: bool) -> Result<HashMap<Name, Name>> {
    let was = edit.state.scene.clone();
    let copies: HashMap<Name, Name> = all.iter().map(|o| Ok((o.clone(), edit.id()?))).collect::<Result<_>>()?;
    let mut nodes = HashMap::new();
    for old in all {
        let mut object = edit.bare_object(old)?;
        edit.own_action(&copies[old], &mut object);
        if let Some(node) = object.node().cloned()
            && !linked
            && edit.state.scene.nodes().get(&node).is_some()
        {
            object.set("node", Value::Text(copy_shape(edit, &node, &mut nodes)?));
        }
        if let Some(paint) = object.paint().cloned()
            && !linked
            && edit.state.scene.nodes().get(&paint).is_some()
        {
            object.set("paint", Value::Text(copy_shape(edit, &paint, &mut nodes)?));
        }
        let label = edit.state.scene.free_label(&edit.label(old));
        object.set("label", label.as_str().into());
        // among themselves the copies are parents as the originals are
        if let Some(parent) = object.parent().and_then(|p| copies.get(p)).cloned() {
            object.set("parent", Value::Text(parent));
        }
        among(&mut object, &copies);
        let goes_by_part = object.followed_part().is_some();
        if object
            .all()
            .iter()
            .any(|(what, _)| !is_known(what) && !(goes_by_part && **what == *"parent_type"))
        {
            object.set("copy_of", Value::Text(old.clone()));
        }
        edit.put_object(&copies[old], object);
    }
    // a part of a shape that was copied too has the name it has there
    for old in all {
        crate::follow::own_copy(edit, &copies[old], &nodes);
    }
    super::tied::among(edit, &copies, &nodes)?;
    super::tied::stays_open(edit, &was)?; // a part may lie in the collection it is cut with, but not two that share it
    // a layer on several of them was copied with the first, before the steps of the others
    for new in nodes.values() {
        if let Some(node) = hung_on(&edit.state.scene, new, &nodes) {
            edit.put_bare_node(new, node);
        }
    }
    Ok(copies)
}

/// Gives each of these a shape and paint no other object uses. How many got one.
pub(super) fn single(edit: &mut Edit, all: &[Name]) -> Result<usize> {
    let mut many = 0;
    for id in all {
        let mut object = edit.object(id)?;
        let scene = &edit.state.scene;
        let shape = object.node().filter(|n| scene.objects_of(n).nth(1).is_some());
        let paint = object.paint().filter(|n| scene.painted_by(n).nth(1).is_some());
        let shared = [("node", shape.cloned()), ("paint", paint.cloned())];
        let mut copies = HashMap::new(); // one for both: a node that shape and paint use is copied once
        for (name, node) in &shared {
            if let Some(node) = node.as_ref().filter(|n| edit.state.scene.nodes().get(n).is_some()) {
                object.set(name, Value::Text(copy_shape(edit, node, &mut copies)?));
            }
        }
        if !copies.is_empty() {
            let had = object.paint().cloned();
            if shared[1].1.is_none() {
                paint_goes_along(edit, &mut object, &copies)?;
            }
            edit.put_object(id, object);
            crate::rulers::own_copy(edit, id, &copies);
            had.into_iter().for_each(|paint| delete_unused(edit, paint));
            many += 1;
        }
    }
    Ok(many)
}

/// These, and all that goes along with them, each once.
pub(super) fn with_children(scene: &Scene, objects: &[Name]) -> Vec<Name> {
    let mut all = objects.to_vec();
    let mut seen: HashSet<Name> = objects.iter().cloned().collect();
    let mut at = 0;
    while at < all.len() {
        let more = scene.children(&all[at]).filter(|c| seen.insert((*c).clone()));
        let more: Vec<Name> = more.cloned().collect();
        all.extend(more);
        at += 1;
    }
    all
}

/// Removes objects, but for those that are locked against being picked in the view.
pub(super) fn delete_free(edit: &mut Edit, all: Vec<Name>) -> Result<()> {
    let scene = &edit.state.scene;
    let free = |id: &Name| scene.objects().get(id).is_none_or(|o| !scene.is_locked(o));
    let (free, locked): (Vec<Name>, Vec<Name>) = all.into_iter().partition(free);
    if let Some(first) = locked.first() {
        let name = edit.label(first);
        let what = match locked.len() {
            1 => format!("{name} is locked"),
            many => format!("{name} and {} more are locked", many - 1),
        };
        ensure!(
            !free.is_empty(),
            "{what}, so nothing was deleted. Switch Selectable on first"
        );
        edit.say(format!("{what}, and stayed. Switch Selectable on to delete them too"));
    }
    delete_all(edit, &free)
}

/// Removes objects with the nodes only they were made of. What they were the parents of stays where it is.
pub(super) fn delete_all(edit: &mut Edit, all: &[Name]) -> Result<()> {
    let gone: HashSet<&Name> = all.iter().collect();
    // all of them before the first is gone: where a child is hangs on every parent above it
    for id in all {
        let children: Vec<Name> = edit
            .state
            .scene
            .children(id)
            .filter(|c| !gone.contains(c))
            .cloned()
            .collect();
        for child in children {
            parents::let_go(edit, &child)?;
        }
    }
    say_who_followed(edit, &gone);
    super::tied::let_go(edit, |id| gone.contains(id))?;
    for id in all {
        let object = edit.object(id)?;
        edit.remove_object(id);
        let nodes = [object.node(), object.paint()].into_iter().flatten().cloned();
        nodes.for_each(|node| delete_unused(edit, node));
    }
    edit.pick_what_is_left();
    Ok(())
}

/// Names what goes by these without being their child: a camera that looks at one, say. Its constraint stays, without a target.
fn say_who_followed(edit: &mut Edit, gone: &HashSet<&Name>) {
    let scene = &edit.state.scene;
    let to_one = |c: Constraint| c.0.text("target").is_some_and(|t| gone.contains(t));
    let follows = |(id, o): &(&Name, &Arc<Object>)| {
        o.all().get("constraints").is_some() && !gone.contains(id) && o.constraints().any(to_one)
    };
    let all: Vec<&Name> = scene.objects().iter().filter(follows).map(|(id, _)| id).collect();
    let Some(first) = all.first() else { return };
    let name = scene.label(first);
    let who = match all.len() {
        1 => format!("{name} has"),
        many => format!("{name} and {} more have", many - 1),
    };
    edit.say(format!(
        "{who} a constraint that went by what is deleted. It does nothing now"
    ));
}

/// Removes a node, with those it was made of, unless something still uses it.
pub(super) fn delete_unused(edit: &mut Edit, node: Name) {
    let mut next = vec![node];
    while let Some(node) = next.pop() {
        let scene = &edit.state.scene;
        if scene.nodes().get(&node).is_none()
            || scene.objects_of(&node).next().is_some()
            || scene.painted_by(&node).next().is_some()
            || scene.wires_out(&node).next().is_some()
            || scene.materials_fed_by(&node).next().is_some()
        {
            continue;
        }
        next.extend(scene.wires_in(&node).map(|w| w.from.clone()));
        edit.remove_node(&node);
    }
}

/// The node of an object's shape, and the output that carries it as a solid.
pub(super) fn solid(edit: &Edit, object: &Name) -> Result<(Name, Name)> {
    let label = edit.label(object);
    let node = edit
        .object(object)?
        .node()
        .cloned()
        .ok_or_else(|| anyhow!("{label} has no shape"))?;
    let kind = edit.state.scene.kind(&edit.node(&node)?);
    let out = kind.and_then(|k| k.outputs.iter().find(|o| *o.carries == *"field"));
    let out = out.ok_or_else(|| anyhow!("{label} is no solid, so it can't be joined or cut"))?;
    Ok((node, out.id.clone()))
}

/// A step of its own for one copy, behind what the object shows. Its settings are then among those of the object.
fn change_copy(edit: &mut Edit, args: &Args) -> Result<()> {
    let object = match args.given("object")?.and_then(|all| all.into_iter().next()) {
        Some(name) => super::find_object(&edit.state, &name)?,
        None => edit.state.active.clone().context("Pick the object first")?,
    };
    let copy = args.text("copy").trim();
    ensure!(!copy.is_empty(), "Give the id of the copy");
    let label = edit.label(&object);
    let mut record = edit.object(&object)?;
    let last = record.node().cloned().ok_or_else(|| anyhow!("{label} has no shape"))?;
    let steps = edit.state.scene.steps(&last, usize::MAX);
    let mut steps = steps.iter().filter_map(|id| edit.state.scene.nodes().get(id));
    let is_known = steps
        .any(|n| *n.kind == *"change_copy" && n.setting("copy").and_then(Value::text).is_some_and(|c| *c == *copy));
    edit.pick(vec![object.clone()]);
    if is_known {
        edit.say(format!("Copy {copy} has its settings in the side panel"));
        return Ok(());
    }
    let node = edit.node(&last)?;
    let out = edit
        .state
        .scene
        .kind(&node)
        .and_then(|k| k.outputs.iter().find(|o| *o.carries == *"geometry"));
    let out = out
        .map(|o| o.id.clone())
        .ok_or_else(|| anyhow!("{label} has no copies"))?;
    let [x, y] = node.at();
    let step = edit.add_node("change_copy", [x + 220.0, y])?;
    edit.set(&step, "copy", copy.into())?;
    edit.connect(&last, &out, &step, "geometry")?;
    record.set("node", Value::Text(step));
    edit.put_object(&object, record);
    Ok(())
}

fn combine(edit: &mut Edit, args: &Args, mode: &str) -> Result<()> {
    let all = args.objects(&edit.state)?;
    ensure!(all.len() > 1, "This takes two or more objects");
    let active = edit.state.active.clone().filter(|a| all.contains(a));
    let main = active.unwrap_or_else(|| all[all.len() - 1].clone());
    let (shape, out) = solid(edit, &main)?;
    let world = |edit: &Edit, id: &Name| edit.world(id);
    let flat = |edit: &Edit, id: &Name| {
        anyhow!(
            "The scale of {} is zero, so there is nothing to work on",
            edit.label(id)
        )
    };
    let here = world(edit, &main).back().ok_or_else(|| flat(edit, &main))?;

    let [x, y] = edit.node(&shape)?.at();
    let both = edit.add_node("field_boolean", [x + 220.0, y])?;
    edit.set(&both, "mode", mode.into())?;
    edit.connect(&shape, &out, &both, "a")?;
    let users: Vec<Name> = edit.state.scene.objects_of(&shape).cloned().collect();
    for user in &users {
        let mut object = edit.object(user)?;
        object.set("node", Value::Text(both.clone()));
        edit.put_object(user, object);
    }
    let others: Vec<&Name> = all.iter().filter(|o| **o != main).collect();
    for other in &others {
        places::free(edit, other)?;
        let there = world(edit, other);
        there.back().ok_or_else(|| flat(edit, other))?;
        let was_shape = edit.object(other)?.node() == Some(&both);
        // a linked copy of the one that stays: it means the shape as it was before
        let (node, out) = if was_shape {
            (shape.clone(), out.clone())
        } else {
            solid(edit, other)?
        };
        for child in edit.state.scene.children(other).cloned().collect::<Vec<_>>() {
            let goes = child == main || others.contains(&&child);
            let follows = edit.object(&child)?.followed_part().is_some();
            if !goes && follows && parents::apart(edit, &child, &main, "go along with").is_ok() {
                continue; // it stays on its part, see `go_over`
            }
            if goes || parents::attach(edit, &child, &main).is_err() {
                parents::let_go(edit, &child)?;
            }
        }
        let label = edit.label(other);
        let node = if edit.state.scene.objects_of(&node).any(|o| o != *other) {
            // another object goes on using it
            let mut copies = HashMap::new();
            let new = copy_shape(edit, &node, &mut copies)?;
            crate::rulers::own_copy(edit, other, &copies);
            let mut object = edit.object(&main)?;
            paint_goes_along(edit, &mut object, &copies)?;
            edit.put_object(&main, object);
            new
        } else {
            node
        };
        crate::rulers::go_over(edit, other, &main, &here.of(&there));
        let paint = edit.object(other)?.paint().cloned();
        edit.remove_object(other);
        paint.into_iter().for_each(|paint| delete_unused(edit, paint));
        let put = places::put_shape(edit, &node, &out, &here.of(&there), &label)?;
        edit.connect(&put.0, &put.1, &both, "b")?;
    }
    let users = edit.state.scene.objects_of(&both).count();
    if users > 1 {
        edit.say(format!("{users} objects share this shape, and all of them changed"));
    }
    super::step_list::under_those_kept_last(edit, &both)?;
    edit.pick(vec![main]);
    Ok(())
}

fn rename(edit: &mut Edit, args: &Args) -> Result<()> {
    let id = match args.given("objects")? {
        Some(mut all) => all.pop(),
        None => edit.state.active.clone(),
    };
    let id = id.ok_or_else(|| anyhow!("Nothing is picked"))?;
    let Some(label) = tidy(args.text("label")) else {
        return Ok(()); // nothing was typed: the name stays
    };
    ensure!(
        label.chars().count() <= super::naming::LONGEST,
        "A name has {} letters at most",
        super::naming::LONGEST
    );
    let mut object = edit.object(&id)?;
    if *edit.label(&id) == *label {
        return Ok(());
    }
    let free = edit.state.scene.free_label(&label);
    if free != label {
        edit.say(format!("There is a {label} already, so this one is called {free}"));
    }
    object.set("label", free.as_str().into());
    edit.put_object(&id, object);
    Ok(())
}

/// Writes the rotation of an object another way. It stands as it did.
pub(super) fn set_mode(scene: &Scene, object: &mut Object, mode: Value) -> Result<()> {
    if scene.driven(object.all()).iter().any(|d| d.starts_with("rotation")) {
        bail!("It has keys on its rotation, so how it is written can't change");
    }
    let was = object.transform();
    let (mut other, turn) = (object.clone(), was.rotation.turn());
    other.set("rotation_mode", mode);
    let mut to = was;
    to.rotation = match other.transform().rotation {
        Rotation::Euler(order, _) => Rotation::Euler(order, was.rotation.degrees().1).with(&turn),
        Rotation::Quaternion(_) => Rotation::Quaternion([1.0, 0.0, 0.0, 0.0]).with(&turn),
        Rotation::AxisAngle(_) => Rotation::AxisAngle([0.0, 0.0, 0.0, 1.0]).with(&turn),
    };
    object.set_transform(&to);
    Ok(())
}

/// Gives a setting that others hang on another value: a parent, an origin, a name.
pub(super) fn set(edit: &mut Edit, id: &Name, param: &str, value: Value) -> Result<()> {
    if param == "label" {
        let args = [
            ("objects", Value::List([Value::Text(id.clone())].into())),
            ("label", value),
        ];
        return rename(edit, &args.into_iter().map(|(n, v)| (n.into(), v)).collect());
    }
    if let Some((constraint, setting)) = constraint_of(param) {
        return super::constraints::set(edit, id, constraint, setting, value);
    }
    let setting = object_setting(param).ok_or_else(|| anyhow!("Objects have no setting {param}"))?;
    let value = checked(setting, value)?;
    let mut object = edit.object(id)?;
    let was = object.transform();
    match param {
        "parent" => match value.text().filter(|t| !t.trim().is_empty()) {
            Some(parent) => {
                let parent = super::find_object(&edit.state, &parent.trim().into())?;
                return parents::attach(edit, id, &parent);
            }
            None => return parents::let_go(edit, id),
        },
        "origin" => {
            let origin = value.numbers().unwrap_or_default();
            return places::set_origin(edit, id, origin, was.origin_rotation, false);
        }
        "origin_rotation" => {
            let axes = value.numbers().unwrap_or_default();
            return places::set_origin(edit, id, was.origin, axes, false);
        }
        "parent_takes" => {
            let (before, frame) = (edit.held(id), object.parent().map(|_| edit.leads_child(&object)));
            object.set(param, value);
            if let Some(frame) = frame {
                parents::hold(&mut object, &frame, &before)
                    .ok_or_else(|| anyhow!("The scale of its parent is zero"))?;
            }
        }
        _ => bail!("{param} is set in the object alone"),
    }
    edit.put_object(id, object);
    Ok(())
}
