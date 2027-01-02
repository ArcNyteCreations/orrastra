// SPDX-License-Identifier: GPL-3.0-or-later
//! Cutting, joining and slicing with objects that stay objects: the shape follows when one of them moves or changes. A step says
//! which object it reads, and from where it is seen.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::Followed;
use orrastra_scene::{Matrix, Name, Node, OF_OBJECTS, Scene, Value, Wire};

use super::nodes::STEP;
use super::objects::{copy_shape, delete_unused, hung_on, paint_goes_along, solid};
use super::sculpts::is_onto;
use super::{
    Args, Command, PICKED, Run, Unseen, Where, collection, find_object, maybe, new, objects, one_of, places, plain,
    text,
};
use crate::{Edit, State};

pub(super) fn list() -> Vec<Command> {
    let all = [
        (
            "cut_with",
            "Cut with Objects",
            "subtract",
            "boolean difference subtract live cutter collection",
            "Cut the others out of the active one, picked last. They stay objects: move one, and the cut follows",
        ),
        (
            "join_with",
            "Join with Objects",
            "union",
            "boolean union add live collection",
            "Join the others to the active one, picked last. They stay objects: move one, and the shape follows",
        ),
        (
            "keep_inside",
            "Keep What Is Inside Objects",
            "intersect",
            "boolean intersect common live cutter collection",
            "Keep of the active one, picked last, what lies inside the others. They stay objects: move one, and the shape follows",
        ),
        (
            "slice_with",
            "Slice with Objects",
            "slice",
            "boolean split divide apart live cutter collection",
            "Cut the others out of the active one, picked last, and make what was cut out an object. Move a cutter, and both follow",
        ),
    ];
    let one = |(id, name, mode, words, help): (_, _, &'static str, _, _)| {
        let mut how = one_of(
            "mode",
            "Operation",
            "What is done with them",
            &["subtract", "union", "intersect", "slice"],
        );
        how.default = mode.into();
        Command {
            at: Where::View,
            words,
            inputs: vec![
                objects(),
                maybe(text(
                    "collection",
                    "Collection",
                    "All solids in it, also what is put into it later. With one object picked: the collection picked in the scene list",
                )),
                one_of(
                    "cutters",
                    "Show Them",
                    "Bounds: as boxes, and not in renders. Hidden: not at all. Solid: as they are",
                    &["bounds", "hidden", "solid"],
                ),
                how,
                new(),
            ],
            refuses: |s| match (s.picked.len(), s.collections.is_empty()) {
                (0, _) => PICKED(s),
                (1, true) => Some(
                    "Pick the others first, and last the one to work on. Or that one alone, and a collection in the scene list",
                ),
                _ => None,
            },
            unseen: Unseen::NotActive,
            ..plain(id, name, ("Object", 4), help, Run::Change(tie))
        }
    };
    let more = [
        Command {
            words: "boolean swap turn around switch roles",
            inputs: vec![objects(), new()],
            refuses: PICKED,
            ..plain(
                "swap_cutter",
                "Swap with Its Cutter",
                ("Object", 4),
                "What the active one is cut with is cut with it instead, where that is its last step",
                Run::Change(swap),
            )
        },
        Command {
            words: "boolean apply bake make permanent loose independent",
            inputs: vec![objects(), new()],
            refuses: PICKED,
            long: true,
            ..plain(
                "untie",
                "Stop Following Cutters",
                ("Object", 4),
                "Keep the shape as it is, and go on apart from the objects it was cut or joined with",
                Run::Change(|e, a| {
                    let many = untie(e, &a.objects(&e.state)?)?;
                    ensure!(many > 0, "Nothing of this follows other objects");
                    Ok(())
                }),
            )
        },
    ];
    all.into_iter().map(one).chain(more).collect()
}

/// Keeps these as they are now, apart from the objects they were cut or joined with. Gives how many of those steps there were.
pub(super) fn untie(edit: &mut Edit, objects: &[Name]) -> Result<usize> {
    let mut many = 0;
    for id in objects {
        let node = edit.object(id)?.node().cloned();
        let steps = node.map(|n| edit.state.scene.steps(&n, usize::MAX)).unwrap_or_default();
        for step in steps {
            if is_reader(&edit.state.scene, &step) {
                loosen(edit, &step)?;
                many += 1;
            }
        }
    }
    Ok(many)
}

pub(super) fn is_reader(scene: &Scene, node: &str) -> bool {
    scene.nodes().get(node).is_some_and(|n| *n.kind == *OF_OBJECTS)
}

fn word<'a>(scene: &'a Scene, node: &str, setting: &str) -> &'a str {
    let value = scene.nodes().get(node).and_then(|n| n.setting(setting));
    value.and_then(Value::text).unwrap_or_default()
}

/// The objects a step reads, but for the one it is seen from.
pub(super) fn read_by(scene: &Scene, reader: &str) -> Vec<Name> {
    let (one, from) = (word(scene, reader, "object"), word(scene, reader, "from"));
    let one = scene.objects().full(one).map(|(id, _)| id);
    let members = scene.members(word(scene, reader, "collection")).map(|(id, _)| id);
    let mut all: Vec<Name> = vec![];
    for id in one.into_iter().chain(members).filter(|id| ***id != *from) {
        if !all.contains(id) && scene.objects().get(id).is_some_and(|o| o.node().is_some()) {
            all.push(id.clone());
        }
    }
    all
}

/// Whether what a node makes goes back to itself, by wires or by the objects that are read on the way.
pub(super) fn goes_round(scene: &Scene, node: &Name) -> bool {
    let (mut next, mut seen) = (vec![node.clone()], HashSet::new());
    while let Some(at) = next.pop() {
        let mut before: Vec<Name> = scene.wires_in(&at).map(|w| w.from.clone()).collect();
        if is_reader(scene, &at) {
            let shown = read_by(scene, &at);
            before.extend(shown.iter().filter_map(|id| scene.objects().get(id)?.node().cloned()));
        }
        if before.contains(node) {
            return true;
        }
        next.extend(before.into_iter().filter(|n| seen.insert(n.clone())));
    }
    false
}

/// Names a person or a script wrote into such a step become ids.
pub(super) fn by_name(edit: &Edit, old: &Node, new: &mut Node) -> Result<()> {
    let objects = find_object as fn(&State, &Name) -> Result<Name>;
    let settings: &[_] = match &*new.kind {
        OF_OBJECTS => &[("object", objects), ("from", objects), ("collection", collection)],
        super::cables::KIND => &[("start_on", objects), ("end_on", objects), ("from", objects)],
        _ => return Ok(()),
    };
    for &(setting, find) in settings {
        let now = new
            .setting(setting)
            .and_then(Value::text)
            .map(Name::from)
            .unwrap_or_default();
        if !now.is_empty() && old.setting(setting) != new.setting(setting) {
            new.set(setting, Value::Text(find(&edit.state, &now)?));
        }
    }
    Ok(())
}

/// Refuses a step that reads what it is a part of.
pub(super) fn ends(edit: &Edit, node: &Name) -> Result<()> {
    let scene = &edit.state.scene;
    ensure!(
        !is_reader(scene, node) || !goes_round(scene, node),
        "What it would read is made with it, so it would go round in a circle"
    );
    Ok(())
}

/// Refuses what puts an object into a collection that is cut with a collection it is in. `was` is the scene before.
pub(super) fn stays_open(edit: &Edit, was: &Scene) -> Result<()> {
    let scene = &edit.state.scene;
    let reads_many = |id: &&Name| !word(scene, id, "collection").is_empty();
    let closed = scene.nodes_of_objects().filter(reads_many);
    let closed = closed.filter(|id| goes_round(scene, id) && !goes_round(was, id));
    if let Some(user) = closed.flat_map(|id| shown_by(scene, id)).next() {
        bail!(
            "{} is made with what is in this collection, so it can't be in it: it would go round in a circle",
            edit.label(&user)
        );
    }
    Ok(())
}

/// Whether one of these nodes reads other objects, which an asset can't take along.
pub(super) fn has_reader(scene: &Scene, nodes: &[Name]) -> bool {
    nodes.iter().any(|n| is_reader(scene, n))
}

/// Whether an object goes along with a place that it makes itself: a bolt with the wall of the hole that it cuts. Straight, or through
/// others that go by it. It would go on by as much again each time.
pub(crate) fn rides_itself(scene: &Scene, id: &Name) -> bool {
    if scene.nodes_of_objects().next().is_none() {
        return false;
    }
    // where its own parent is doesn't count, only what moves the part in the shape of that
    let mut next = makers(scene, id);
    let mut seen: HashSet<Name> = next.iter().cloned().collect();
    while let Some(other) = next.pop() {
        if other == *id {
            return true;
        }
        let by = scene
            .objects()
            .get(&other)
            .map(|o| scene.goes_by(o))
            .unwrap_or_default();
        let by = by.into_iter().cloned().chain(makers(scene, &other));
        next.extend(by.filter(|o| seen.insert(o.clone())));
    }
    false
}

/// The other objects that the part comes from with which this one goes along.
fn makers(scene: &Scene, id: &Name) -> Vec<Name> {
    let object = scene.objects().get(id);
    let part = object.and_then(|o| Followed::read(&Value::Map(o.followed_part()?.clone())));
    let (Some(part), Some(parent)) = (part, object.and_then(|o| o.parent())) else {
        return vec![];
    };
    let named: HashSet<&str> = part
        .part
        .handle
        .of
        .iter()
        .filter_map(|face| face.by.split('/').next())
        .collect();
    let mut all = cutters_of(scene, std::slice::from_ref(parent));
    all.retain(|other| {
        let node = scene.objects().get(other).and_then(|o| o.node());
        node.is_some_and(|n| scene.steps(n, usize::MAX).iter().any(|step| named.contains(&**step)))
    });
    if all.is_empty() {
        return all;
    }
    // a piece is cut as seen from its part, so that one moves the cut as well
    for shown in cutters_of(scene, std::slice::from_ref(parent)).iter().chain([parent]) {
        let node = scene.objects().get(shown).and_then(|o| o.node());
        let steps = node.map(|n| scene.steps(n, usize::MAX)).unwrap_or_default();
        let from = steps
            .iter()
            .filter(|n| is_reader(scene, n))
            .map(|n| word(scene, n, "from"));
        all.extend(
            from.filter(|from| !from.is_empty() && *from != &**shown)
                .map(Name::from),
        );
    }
    all
}

/// What an object is cut with, in the order of the steps nearest first: objects, and what they are cut with in turn.
pub(super) fn cutters_of(scene: &Scene, objects: &[Name]) -> Vec<Name> {
    let mut seen: HashSet<Name> = objects.iter().cloned().collect();
    let (mut next, mut all) = (objects.to_vec(), vec![]);
    while let Some(id) = next.pop() {
        let Some(node) = scene.objects().get(&id).and_then(|o| o.node()) else {
            continue;
        };
        for step in scene.steps(node, usize::MAX).iter().filter(|n| is_reader(scene, n)) {
            let found = read_by(scene, step).into_iter().filter(|o| seen.insert(o.clone()));
            let found: Vec<Name> = found.collect();
            all.extend(found.iter().cloned());
            next.extend(found);
        }
    }
    all
}

fn tie(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    let active = edit.state.active.clone().filter(|a| all.contains(a));
    let main = active.or(all.last().cloned());
    let main = main.ok_or_else(|| anyhow!("Nothing is picked"))?;
    let others: Vec<Name> = all.iter().filter(|o| **o != main).cloned().collect();
    let given = Some(args.text("collection")).filter(|c| !c.is_empty()).map(Name::from);
    let group = given.or_else(|| edit.state.collections.last().filter(|_| others.is_empty()).cloned());
    if let Some(group) = &group {
        ensure!(
            edit.state.scene.members(group).all(|(id, _)| *id != main),
            "{} is in this collection itself. Take it out first, or pick another collection",
            edit.label(&main)
        );
    }
    let made = tie_to(edit, &main, &others, group.as_ref(), args.text("mode"))?;
    for id in &made.read {
        // it is looked at less from now on, whatever moves it
        let mut object = edit.bare_object(id)?;
        match args.text("cutters") {
            "bounds" => object.set("shown_as", "BOUNDS".into()),
            "hidden" => object.set("view", false.into()),
            _ => continue,
        }
        object.set("render", false.into());
        edit.put_bare_object(id, object);
    }
    // the others can be moved at once, and what was made follows
    let moves = !others.is_empty() && args.text("cutters") != "hidden";
    edit.pick(if moves { others } else { vec![main] });
    edit.state.nodes = [made.step].into();
    Ok(())
}

struct Made {
    step: Name,
    read: Vec<Name>,
}

/// Puts a step on an object that reads others, which stay as they are.
fn tie_to(edit: &mut Edit, main: &Name, others: &[Name], collection: Option<&Name>, mode: &str) -> Result<Made> {
    let (shape, out) = solid(edit, main)?;
    let is_flat = |edit: &Edit, id: &Name| edit.world(id).back().is_none();
    let flat = |edit: &Edit, id: &Name| {
        anyhow!(
            "The scale of {} is zero, so there is nothing to work on",
            edit.label(id)
        )
    };
    ensure!(!is_flat(edit, main), flat(edit, main));
    let [x, y] = edit.node(&shape)?.at();
    let readers = others.iter().map(|o| ("object", o));
    let readers: Vec<_> = readers.chain(collection.map(|c| ("collection", c))).collect();
    let mut made = vec![];
    for (i, (what, of)) in readers.into_iter().enumerate() {
        let reader = edit.add_node(OF_OBJECTS, [x, y + 140.0 * (i + 1) as f64])?;
        edit.set(&reader, what, Value::Text(of.clone()))?;
        edit.set(&reader, "from", Value::Text(main.clone()))?;
        made.push(reader);
    }
    let mut read = vec![];
    for reader in &made {
        for id in read_by(&edit.state.scene, reader) {
            solid(edit, &id)?;
            ensure!(!is_flat(edit, &id), flat(edit, &id));
            if !read.contains(&id) {
                read.push(id);
            }
        }
    }
    ensure!(!read.is_empty(), "There is no other solid in this collection");

    let step = edit.add_node("field_boolean", [x + STEP, y])?;
    edit.set(&step, "mode", if mode == "slice" { "subtract" } else { mode }.into())?;
    edit.connect(&shape, &out, &step, "a")?;
    let mut given: Vec<(Name, Name)> = made.iter().map(|r| (r.clone(), "field".into())).collect();
    if mode == "intersect" {
        given = as_one(edit, given)?; // what lies in any of them stays, as with a collection
    }
    for (node, out) in &given {
        edit.connect(node, out, &step, "b")?;
    }
    let users: Vec<Name> = edit.state.scene.objects_of(&shape).cloned().collect();
    for user in &users {
        let mut object = edit.bare_object(user)?;
        object.set("node", Value::Text(step.clone()));
        edit.put_bare_object(user, object);
    }
    if goes_round(&edit.state.scene, &step) {
        if let Some(same) = read.iter().find(|id| users.contains(id)) {
            bail!(
                "{} and {} share one shape. Give one a shape of its own first, with Object > Make Single User",
                edit.label(main),
                edit.label(same)
            );
        }
        bail!(
            "{} is part of what this would be made with, so it would go round in a circle",
            edit.label(main)
        );
    }
    if mode == "slice" {
        for (i, reader) in made.iter().enumerate() {
            let inside = edit.add_node("field_boolean", [x + STEP, y + 140.0 * (i + 1) as f64])?;
            edit.set(&inside, "mode", "intersect".into())?;
            edit.connect(&shape, &out, &inside, "a")?;
            edit.connect(reader, "field", &inside, "b")?;
            super::cut::piece_of(edit, main, &inside)?;
        }
    }
    if users.len() > 1 {
        edit.say(format!(
            "{} objects share this shape, and all of them changed",
            users.len()
        ));
    }
    super::step_list::under_those_kept_last(edit, &step)?;
    Ok(Made { step, read })
}

fn swap(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    let active = edit.state.active.clone().filter(|a| all.contains(a));
    let main = active.or(all.last().cloned());
    let main = main.ok_or_else(|| anyhow!("Nothing is picked"))?;
    let label = edit.label(&main);
    let scene = &edit.state.scene;
    let step = edit.object(&main)?.node().cloned();
    let step = step.filter(|n| scene.nodes().get(n).is_some_and(|n| *n.kind == *"field_boolean"));
    let wires = |into: &str| -> Vec<Wire> {
        let all = step.iter().flat_map(|s| scene.wires_in(s));
        all.filter(|w| *w.into == *into).map(|w| Wire::clone(w)).collect()
    };
    let (a, b) = (wires("a"), wires("b"));
    let (Some(step), [a], [b]) = (&step, &a[..], &b[..]) else {
        bail!("The last step of {label} has to be a cut with one other object");
    };
    let other = Name::from(word(scene, &b.from, "object"));
    ensure!(
        is_reader(scene, &b.from) && scene.objects().get(&other).is_some(),
        "The last step of {label} has to be a cut with one other object"
    );
    ensure!(
        scene.objects_of(step).count() == 1,
        "Other objects share the shape of {label}. Give it one of its own first, with Object > Make Single User"
    );
    let mode = word(scene, step, "mode").to_owned();
    let mut object = edit.bare_object(&main)?;
    object.set("node", Value::Text(a.from.clone()));
    let mut cutter = edit.bare_object(&other)?;
    // how each is shown goes along with what it does
    for what in ["shown_as", "render", "view"] {
        let (one, two) = (object.all().get(what).cloned(), cutter.all().get(what).cloned());
        object.set(what, two.unwrap_or(Value::Null));
        cutter.set(what, one.unwrap_or(Value::Null));
    }
    edit.put_bare_object(&main, object);
    edit.put_bare_object(&other, cutter);
    delete_unused(edit, step.clone());
    let made = tie_to(edit, &other, std::slice::from_ref(&main), None, &mode)?;
    edit.pick(vec![other]);
    edit.state.nodes = [made.step].into();
    Ok(())
}

/// Puts the shapes of the objects a step reads in its place, as they stand now.
fn loosen(edit: &mut Edit, reader: &Name) -> Result<()> {
    let scene = &edit.state.scene;
    let (read, from) = (read_by(scene, reader), Name::from(word(scene, reader, "from")));
    let here = match scene.objects().get(&from) {
        Some(_) => edit.world(&from).back(),
        None => from.is_empty().then_some(Matrix::NONE),
    };
    let (mut made, mut new, mut twice) = (vec![], HashMap::new(), HashSet::new());
    for id in here.iter().flat_map(|_| &read) {
        let (here, there) = (here.expect("looked at above"), edit.world(id));
        if there.back().is_none() {
            continue;
        }
        let (node, out) = solid(edit, id)?;
        let mut copies = HashMap::new();
        let node = copy_shape(edit, &node, &mut copies)?;
        for (old, copy) in copies {
            match new.entry(old) {
                Entry::Occupied(one) => drop(twice.insert(one.key().clone())),
                Entry::Vacant(none) => drop(none.insert(copy)),
            }
        }
        made.push(places::put_step(edit, &node, &out, &here.of(&there), &edit.label(id))?);
    }
    if made.is_empty() {
        take_out(edit, reader);
        return Ok(());
    }
    let made = as_one(edit, made)?;
    let users = shown_by(&edit.state.scene, reader);
    let goes: Vec<Wire> = edit.state.scene.wires_out(reader).map(|w| Wire::clone(w)).collect();
    for wire in &goes {
        edit.wires_into(&wire.to, |all| {
            if let Some(at) = all.iter().position(|w| w == wire) {
                let new = made
                    .iter()
                    .map(|(node, out)| Wire::new(node, out, &wire.to, &wire.into));
                all.splice(at..=at, new);
            }
        });
    }
    edit.remove_node(reader);
    // which of two copies was meant can't be told, and a step that the shape has itself too, as with its own piece, keeps its name
    let scene = &edit.state.scene;
    let nodes = users.iter().filter_map(|id| scene.objects().get(id)?.node());
    let own: HashSet<Name> = nodes.flat_map(|node| scene.steps(node, usize::MAX)).collect();
    new.retain(|old, _| !twice.contains(old) && !own.contains(old));
    let steps = goes.into_iter().map(|w| w.to).collect();
    hang_on(edit, steps, &users, &new)
}

/// What hung on faces of other objects hangs on those of these copies from now on: these steps and those after them,
/// and the paint and the rulers of the objects that show them.
fn hang_on(edit: &mut Edit, steps: Vec<Name>, users: &[Name], copies: &HashMap<Name, Name>) -> Result<()> {
    let (mut next, mut seen) = (steps, HashSet::new());
    while let Some(at) = next.pop() {
        if let Some(node) = hung_on(&edit.state.scene, &at, copies) {
            edit.put_bare_node(&at, node);
        }
        let on = edit.state.scene.wires_out(&at).map(|w| w.to.clone());
        next.extend(on.filter(|to| seen.insert(to.clone())));
    }
    for user in users {
        let mut object = edit.bare_object(user)?;
        let had = object.paint().cloned();
        paint_goes_along(edit, &mut object, copies)?;
        if object.paint() != had.as_ref() {
            edit.put_bare_object(user, object);
            had.into_iter().for_each(|paint| delete_unused(edit, paint));
        }
        crate::rulers::own_copy(edit, user, copies);
    }
    Ok(())
}

/// Takes a step away that has nothing to give any more. Where several were joined, the others stay joined, and when none is left that step
/// goes too: without a first one it would be an error.
fn take_out(edit: &mut Edit, step: &Name) {
    let users: HashSet<Name> = edit.state.scene.wires_out(step).map(|w| w.to.clone()).collect();
    edit.remove_node(step);
    for user in users {
        edit.wires_into(&user, |all| all.retain(|w| w.from != *step));
        let scene = &edit.state.scene;
        let joins = scene.nodes().get(&user).is_some_and(|n| *n.kind == *"field_boolean")
            && word(scene, &user, "mode") == "union";
        if !joins || scene.wires_in(&user).any(|w| *w.into == *"a") {
            continue;
        }
        if scene.wires_in(&user).next().is_some() {
            edit.wires_into(&user, |all| {
                if let Some(first) = all.iter_mut().find(|w| *w.into == *"b") {
                    *first = Wire::new(&first.from, &first.out, &user, "a");
                }
            });
        } else if scene.objects_of(&user).next().is_none() {
            take_out(edit, &user);
        }
    }
}

/// Several as the one shape a step gave, for a step that keeps what lies in all it is given.
pub(super) fn as_one(edit: &mut Edit, all: Vec<(Name, Name)>) -> Result<Vec<(Name, Name)>> {
    if all.len() < 2 {
        return Ok(all);
    }
    let one = edit.add_node("field_boolean", edit.place(&all[0].0))?;
    edit.set(&one, "mode", "union".into())?;
    for (i, (node, out)) in all.iter().enumerate() {
        edit.connect(node, out, &one, if i == 0 { "a" } else { "b" })?;
    }
    Ok(vec![(one, "field".into())])
}

/// Before some objects go, or stay behind: what was seen from one of them gets another place to be seen from, or stays as it is now. What was made
/// with one goes on without, and that is said.
pub(super) fn let_go(edit: &mut Edit, gone: impl Fn(&Name) -> bool) -> Result<()> {
    super::cables::let_go(edit, &gone)?;
    let is_gone = |id: &str| !id.is_empty() && gone(&Name::from(id));
    let (mut without, mut stays, mut seen) = (vec![], vec![], HashSet::new());
    let mut next: Vec<Name> = vec![];
    loop {
        let scene = &edit.state.scene;
        let Some(reader) = next.pop() else {
            // again after these: a shape that is copied here can have such a step in it, and then the copy has one too
            let goes = |id: &&Name| is_gone(word(scene, id, "from")) || is_gone(word(scene, id, "object"));
            let all = scene.nodes_of_objects().filter(goes);
            next = all.filter(|id| seen.insert((*id).clone())).cloned().collect();
            if next.is_empty() {
                break;
            }
            continue;
        };
        let mut users = shown_by(scene, &reader);
        users.retain(|id| !gone(id));
        let Some(user) = users.first().cloned() else {
            continue; // it goes along, or nobody sees it
        };
        let other = Name::from(word(scene, &reader, "object"));
        if is_gone(&other) && is_onto(scene, &reader) && solid(edit, &other).is_ok() {
            // strokes go on from what they did there, so that stays as it stood
            loosen(edit, &reader)?;
            continue;
        }
        if is_gone(&other) {
            without.retain(|id| *id != user); // each is named once
            without.push(user.clone());
        }
        let from = Name::from(word(scene, &reader, "from"));
        if is_gone(&from) {
            let place = edit.world(&from);
            match users.iter().find(|id| edit.world(id).same(&place, 1.0)) {
                Some(other) => edit.set(&reader, "from", Value::Text(other.clone()))?,
                None => {
                    loosen(edit, &reader)?;
                    without.retain(|id| *id != user); // it keeps what it had
                    stays.retain(|id| *id != user);
                    stays.push(user);
                }
            }
        }
    }
    let who = |edit: &Edit, all: &[Name]| match all.len() {
        1 => edit.label(&all[0]).to_string(),
        many => format!("{} and {} more", edit.label(&all[0]), many - 1),
    };
    if !without.is_empty() {
        let who = who(edit, &without);
        edit.say(format!("{who}: cut or joined with what is deleted, and now without it"));
    }
    if !stays.is_empty() {
        let who = who(edit, &stays);
        edit.say(format!(
            "{who}: no longer follows its cutters, as it went by where the deleted one stood. Its shape stays"
        ));
    }
    Ok(())
}

/// The objects whose shape has this node in it.
fn shown_by(scene: &Scene, node: &Name) -> Vec<Name> {
    let (mut next, mut seen, mut all) = (vec![node.clone()], HashSet::new(), vec![]);
    while let Some(at) = next.pop() {
        all.extend(scene.objects_of(&at).cloned());
        let on = scene.wires_out(&at).map(|w| w.to.clone());
        next.extend(on.filter(|n| seen.insert(n.clone())));
    }
    all
}

/// Copies that were made together with what they are cut with are cut with that copy. One made alone keeps the shape of the original,
/// and goes on with it.
pub(super) fn among(edit: &mut Edit, objects: &HashMap<Name, Name>, nodes: &HashMap<Name, Name>) -> Result<()> {
    for reader in nodes.values() {
        super::cables::among(edit, reader, objects)?;
        let scene = &edit.state.scene;
        if !is_reader(scene, reader) {
            continue;
        }
        let Some(other) = objects.get(word(scene, reader, "object")).cloned() else {
            continue;
        };
        let from = objects.get(word(scene, reader, "from")).cloned();
        edit.set(reader, "object", Value::Text(other))?;
        if let Some(from) = from {
            edit.set(reader, "from", Value::Text(from))?;
        }
    }
    Ok(())
}

/// Before some collections go, or stay behind: what reads all in one reads each object of it instead.
pub(super) fn each_apart(edit: &mut Edit, goes: impl Fn(&Name) -> bool) -> Result<()> {
    let scene = &edit.state.scene;
    let readers = scene.nodes_of_objects().cloned();
    let of = |id: &Name| Name::from(word(scene, id, "collection"));
    let readers: Vec<Name> = readers.filter(|id| !of(id).is_empty() && goes(&of(id))).collect();
    for reader in readers {
        let scene = &edit.state.scene;
        let (read, from) = (read_by(scene, &reader), Name::from(word(scene, &reader, "from")));
        let to: Vec<Wire> = scene.wires_out(&reader).map(|w| Wire::clone(w)).collect();
        let at = edit.place(&reader);
        edit.set(&reader, "collection", "".into())?;
        edit.set(&reader, "object", "".into())?;
        let mut made = vec![];
        for (i, other) in read.into_iter().enumerate() {
            let mut one = reader.clone();
            if i > 0 {
                one = edit.add_node(OF_OBJECTS, [at[0], at[1] + 140.0 * i as f64])?;
                edit.set(&one, "from", Value::Text(from.clone()))?;
            }
            edit.set(&one, "object", Value::Text(other))?;
            made.push((one, Name::from("field")));
        }
        if made.len() > 1 {
            let (one, out) = as_one(edit, made)?.remove(0);
            for wire in &to {
                edit.wires_into(&wire.to, |all| {
                    let here = all.iter_mut().filter(|w| *w == wire);
                    here.for_each(|w| *w = Wire::new(&one, &out, &wire.to, &wire.into));
                });
            }
        }
    }
    Ok(())
}
