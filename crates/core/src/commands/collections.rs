// SPDX-License-Identifier: GPL-3.0-or-later
//! Collections: groups of objects that can be hidden together. They can be in one another, and move nothing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_scene::{COLORS, Collection, Name, Object, Scene, Value};

use super::objects::{delete_free, delete_unused, tidy, with_children};
use super::{Args, COLLECTION, Command, PICKED, Run, Unseen, collections, maybe, new, objects, one_of, plain, text};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    let label = || text("label", "Name", "What the new collection is called");
    let to = || {
        [
            objects(),
            text(
                "collection",
                "Collection",
                "Its name or id; nothing for the scene itself",
            ),
            maybe(text(
                "label",
                "New Collection",
                "Make one of this name in that collection, and take it instead",
            )),
        ]
    };
    let from = maybe(text("from", "From", "Leave only this one; all when left out"));
    let before = maybe(text("before", "Before", "Stand before this object; last when left out"));
    let colors: Vec<&str> = std::iter::once("None").chain(COLORS).collect();
    vec![
        Command {
            words: "group folder layer make",
            inputs: vec![
                label(),
                maybe(text(
                    "inside",
                    "Inside",
                    "The collection it goes into; the active one when left out",
                )),
                new(),
            ],
            ..plain(
                "new_collection",
                "New Collection",
                ("Collection", 0),
                "Make an empty collection in the active one. New objects go into it",
                change(|e, a| {
                    let inside = match a.0.get("inside") {
                        Some(Value::Text(inside)) => inside.clone(),
                        _ => e.state.collections.last().cloned().unwrap_or_default(),
                    };
                    let id = make(e, a.text("label"), &inside)?;
                    e.state.collections = [id].into();
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+G"],
            words: "group folder together",
            inputs: vec![objects(), label(), new()],
            refuses: PICKED,
            long: true,
            ..plain(
                "group",
                "New Collection from Selected",
                ("Collection", 0),
                "Put what is picked into a new collection too",
                change(|e, a| {
                    let id = make(e, a.text("label"), "")?;
                    put_in(e, &a.objects(&e.state)?, &id, &Leave::None)
                }),
            )
        },
        Command {
            keys: &["M"],
            words: "group folder put",
            inputs: to().into_iter().chain([from, before, new()]).collect(),
            refuses: PICKED,
            long: true,
            ..plain(
                "move_to_collection",
                "Move to Collection...",
                ("Collection", 1),
                "Put what is picked into a collection, and out of the others",
                change(|e, a| {
                    let from: Name = a.text("from").into();
                    let to = target(e, a)?;
                    let all = a.objects(&e.state)?;
                    let leave = match a.0.get("from") {
                        Some(Value::Text(_)) => Leave::One(&from),
                        _ => Leave::All,
                    };
                    put_in(e, &all, &to, &leave)?;
                    match a.text("before") {
                        "" => Ok(()),
                        before => order(e, &all, before),
                    }
                }),
            )
        },
        Command {
            keys: &["Shift+M"],
            words: "group folder add also",
            inputs: to().into_iter().chain([new()]).collect(),
            refuses: PICKED,
            long: true,
            ..plain(
                "link_to_collection",
                "Link to Collection...",
                ("Collection", 1),
                "Put what is picked into a collection too. It stays in the others",
                change(|e, a| {
                    let to = target(e, a)?;
                    ensure!(!to.is_empty(), "Everything is in the scene already. Which collection?");
                    put_in(e, &a.objects(&e.state)?, &to, &Leave::None)
                }),
            )
        },
        Command {
            words: "group folder take out unlink",
            inputs: vec![objects(), collections()],
            refuses: |s| PICKED(s).or(COLLECTION(s)),
            long: true,
            ..plain(
                "remove_from_collection",
                "Remove from Collection",
                ("Collection", 1),
                "Take what is picked out of the active collection",
                change(|e, a| {
                    let from = a.collections(&e.state)?;
                    let all = a.objects(&e.state)?;
                    leave(e, &all, |c| from.iter().any(|f| **f == *c))
                }),
            )
        },
        Command {
            keys: &["Ctrl+Alt+G"],
            words: "group folder take out",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            ..plain(
                "ungroup",
                "Remove from All Collections",
                ("Collection", 1),
                "Take what is picked out of its collections",
                change(|e, a| {
                    let all = a.objects(&e.state)?;
                    leave(e, &all, |_| true)
                }),
            )
        },
        Command {
            words: "sort arrange list",
            inputs: vec![
                objects(),
                maybe(text("before", "Before", "Stand before this object; last when left out")),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "order_objects",
                "Order Objects...",
                ("Collection", 5),
                "Give what is picked another place in the scene list, where that is sorted by hand",
                change(|e, a| {
                    let all = a.objects(&e.state)?;
                    order(e, &all, a.text("before"))
                }),
            )
        },
        Command {
            words: "nest group folder sort arrange",
            inputs: vec![
                collections(),
                text(
                    "inside",
                    "Inside",
                    "The collection they go into; nothing for the scene itself",
                ),
                maybe(text(
                    "above",
                    "Before",
                    "Stand before this collection; last when left out",
                )),
            ],
            refuses: COLLECTION,
            ..plain(
                "move_collections",
                "Move Collection...",
                ("Collection", 5),
                "Put collections into another one, or before another one",
                change(move_collections),
            )
        },
        Command {
            words: "name label",
            inputs: vec![collections(), text("label", "Name", "The new name")],
            refuses: COLLECTION,
            ..plain(
                "rename_collection",
                "Rename Collection...",
                ("Collection", 3),
                "Give the active collection a name",
                change(rename),
            )
        },
        Command {
            words: "tag mark",
            inputs: vec![
                collections(),
                one_of("color", "Color", "Its color in the scene list", &colors),
            ],
            refuses: COLLECTION,
            ..plain(
                "color_collections",
                "Set Color...",
                ("Collection", 3),
                "Mark collections with a color in the scene list",
                change(|e, a| {
                    let color = match a.text("color") {
                        "None" => Value::Null,
                        color => color.into(),
                    };
                    for id in a.collections(&e.state)? {
                        let mut one = e.collection(&id)?;
                        one.set("color", color.clone());
                        e.put_collection(&id, one);
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "remove group dissolve",
            inputs: vec![collections()],
            refuses: COLLECTION,
            long: true,
            ..plain(
                "delete_collection",
                "Delete Collection",
                ("Collection", 4),
                "Remove collections. What is in them goes to the collection around them",
                change(|e, a| {
                    let all = a.collections(&e.state)?;
                    delete(e, &all)
                }),
            )
        },
        Command {
            words: "remove erase group contents",
            inputs: vec![collections()],
            refuses: COLLECTION,
            long: true,
            ..plain(
                "delete_collection_hierarchy",
                "Delete Collection Hierarchy",
                ("Collection", 4),
                "Remove collections with all that is only in them",
                change(delete_with_all),
            )
        },
        Command {
            words: "pick contents",
            inputs: vec![collections()],
            refuses: COLLECTION,
            long: true,
            ..plain(
                "select_collection",
                "Select Objects",
                ("Collection", 6),
                "Pick all that can be picked in the active collection, and in those in it",
                change(|e, a| {
                    let scene = &e.state.scene;
                    let mut all = members(scene, &sub(scene, &a.collections(&e.state)?));
                    all.retain(|id| {
                        let object = scene.objects().get(id);
                        object.is_some_and(|o| scene.shows(o, "view") && scene.shows(o, "selectable"))
                    });
                    ensure!(!all.is_empty(), "Nothing in it can be picked");
                    let all = super::select::picked(&e.state.picked, all, "more");
                    e.pick(all.to_vec());
                    Ok(())
                }),
            )
        },
        Command {
            words: "unpick contents",
            inputs: vec![collections()],
            refuses: |s| COLLECTION(s).or(PICKED(s)),
            long: true,
            ..plain(
                "deselect_collection",
                "Deselect Objects",
                ("Collection", 6),
                "Pick nothing in the active collection, nor in those in it",
                change(|e, a| {
                    let scene = &e.state.scene;
                    let all = members(scene, &sub(scene, &a.collections(&e.state)?));
                    let gone: HashSet<Name> = all.into_iter().collect();
                    let left = e.state.picked.iter().filter(|p| !gone.contains(*p));
                    e.pick(left.cloned().collect());
                    Ok(())
                }),
            )
        },
        Command {
            words: "active collection",
            inputs: vec![collections()],
            ..plain(
                "pick_collections",
                "Pick Collection...",
                ("Collection", 6),
                "Make a collection the active one: new objects go into it. None is the scene itself",
                change(|e, a| {
                    e.state.collections = a.given("collections")?.unwrap_or_default().into();
                    Ok(())
                }),
            )
        },
        Command {
            words: "hierarchy parent descendants",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            unseen: Unseen::Changed,
            ..plain(
                "select_children",
                "Children",
                ("Select", 2),
                "Pick also all that goes along with what is picked",
                change(|e, a| {
                    let given = a.objects(&e.state)?;
                    let mut all = with_children(&e.state.scene, &given);
                    ensure!(all.len() > given.len(), "Nothing goes along with it");
                    all.rotate_left(given.len()); // what was active stays so
                    e.pick(all);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+L"],
            words: "share same instance copy collections",
            inputs: vec![
                objects(),
                one_of(
                    "what",
                    "What",
                    "What to take from the active object",
                    &["Shape", "Collections"],
                ),
            ],
            refuses: super::TWO,
            long: true,
            unseen: Unseen::NotActive,
            ..plain(
                "make_links",
                "Make Links...",
                ("Object", 3),
                "Let what is picked use the shape or the collections of the active object. Each stays in its place",
                change(make_links),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_collections",
                "Collections in full",
                ("", 0),
                "Everything about all collections: names, what they are in, switches and colors",
                Run::Answer(|s, _| {
                    let all = s.scene.collections().in_order().into_iter();
                    Ok(Value::Map(
                        all.map(|(id, c)| (id.clone(), Value::Map(c.all().clone()))).collect(),
                    ))
                }),
            )
        },
    ]
}

pub(super) fn label_of(edit: &Edit, id: &Name) -> Name {
    let one = edit.state.scene.collections().get(id);
    one.and_then(|c| c.label()).unwrap_or(id).clone()
}

/// A name no other collection has: `Leg`, then `Leg.001`, as objects are named.
pub(super) fn free_label(scene: &Scene, like: &str) -> String {
    let all = scene.collections().iter();
    let taken: HashSet<&str> = all.map(|(id, c)| &**c.label().unwrap_or(id)).collect();
    if !taken.contains(like) {
        return like.to_owned();
    }
    let more = (1..).map(|i| format!("{}.{i:03}", orrastra_scene::stem(like)));
    more.into_iter()
        .find(|l| !taken.contains(&**l))
        .expect("numbers don't end")
}

fn make(edit: &mut Edit, label: &str, inside: &str) -> Result<Name> {
    let label = free_label(&edit.state.scene, &tidy(label).unwrap_or_else(|| "Collection".into()));
    ensure!(label.chars().count() <= 255, "A name has 255 letters at most");
    let id = edit.id()?;
    let mut new = Collection::new(&label);
    if !inside.is_empty() {
        new.set("parent", inside.into());
    }
    edit.put_collection(&id, new);
    Ok(id)
}

/// The collection that is meant, or the new one that was asked for.
fn target(edit: &mut Edit, args: &Args) -> Result<Name> {
    let to = args.text("collection");
    match tidy(args.text("label")) {
        Some(label) => make(edit, &label, to),
        None => Ok(to.into()),
    }
}

/// What an object leaves when it goes into another collection.
enum Leave<'a> {
    None,
    /// This one; what isn't in it leaves all.
    One(&'a Name),
    All,
}

fn write_sets(object: &mut Object, sets: Vec<Name>) {
    let sets: Arc<[Value]> = sets.into_iter().map(Value::Text).collect();
    object.set(
        "collections",
        if sets.is_empty() {
            Value::Null
        } else {
            Value::List(sets)
        },
    );
}

fn with_sets(object: &Object, sets: Vec<Name>) -> Object {
    let mut new = object.clone();
    write_sets(&mut new, sets);
    new
}

fn put_in(edit: &mut Edit, all: &[Name], to: &str, leave: &Leave) -> Result<()> {
    edit.change_objects(all, |object| {
        let one = |from: &Name| object.collections().any(|c| *c == **from);
        let stays = |c: &&str| match leave {
            Leave::None => true,
            Leave::One(from) if one(from) => **c != ***from,
            _ => false,
        };
        let mut sets: Vec<Name> = object.collections().filter(stays).map(Name::from).collect();
        // the scene itself holds what is in no collection
        if !to.is_empty() && !sets.iter().any(|s| **s == *to) {
            sets.push(to.into());
        }
        Some(with_sets(object, sets))
    });
    let hidden = edit.state.scene.collection_line(to).find(|(_, c)| !c.lets("view"));
    if let Some((id, _)) = hidden.map(|(id, c)| (id.clone(), c)) {
        edit.say(format!("{} is hidden, and what is in it too", label_of(edit, &id)));
    }
    Ok(())
}

fn leave(edit: &mut Edit, all: &[Name], gone: impl Fn(&str) -> bool) -> Result<()> {
    let left = edit.change_objects(all, |object| {
        let sets: Vec<Name> = object.collections().filter(|c| !gone(c)).map(Name::from).collect();
        (sets.len() < object.collections().count()).then(|| with_sets(object, sets))
    });
    ensure!(left, "Nothing of this is in the collection");
    Ok(())
}

/// Puts something new into the active collection, and says so when it can't be seen there.
pub(super) fn into_active(edit: &mut Edit, object: &mut Object) {
    let Some(active) = edit.state.collections.last().cloned() else {
        return;
    };
    if edit.state.scene.collection_line(&active).any(|(_, c)| !c.lets("view")) {
        edit.say(format!("It is in {}, which is hidden", label_of(edit, &active)));
    }
    write_sets(object, vec![active]);
}

/// These collections and all in them, each once.
pub(super) fn sub(scene: &Scene, collections: &[Name]) -> Vec<Name> {
    let mut inside: HashMap<&Name, Vec<&Name>> = HashMap::new();
    for (id, c) in scene.collections().in_order() {
        if let Some(parent) = c.parent() {
            inside.entry(parent).or_default().push(id);
        }
    }
    let mut all = collections.to_vec();
    let mut seen: HashSet<Name> = all.iter().cloned().collect();
    let mut at = 0;
    while at < all.len() {
        for id in inside.get(&all[at]).into_iter().flatten() {
            if seen.insert((*id).clone()) {
                all.push((*id).clone());
            }
        }
        at += 1;
    }
    all
}

/// The collections that are in no other, in their order.
pub(super) fn tops(scene: &Scene) -> Vec<Name> {
    let known = |p: &Name| scene.collections().get(p).is_some();
    let all = scene.collections().in_order().into_iter();
    let all = all.filter(|(_, c)| !c.parent().is_some_and(known));
    all.map(|(id, _)| id.clone()).collect()
}

/// The objects in any of these.
pub(super) fn members(scene: &Scene, collections: &[Name]) -> Vec<Name> {
    let these: HashSet<&str> = collections.iter().map(|c| &**c).collect();
    let all = scene.objects().iter();
    let all = all.filter(|(_, o)| o.collections().any(|c| these.contains(c)));
    all.map(|(id, _)| id.clone()).collect()
}

fn order(edit: &mut Edit, all: &[Name], before: &str) -> Result<()> {
    ensure!(
        !all.iter().any(|id| **id == *before),
        "Something can't stand before itself"
    );
    // as they stand now, whatever the order they were picked in
    let these: HashSet<&Name> = all.iter().collect();
    let now = edit.state.scene.objects().in_order().into_iter();
    let now: Vec<Name> = now.map(|(id, _)| id).filter(|id| these.contains(id)).cloned().collect();
    let all = edit.state.scene.objects().in_order();
    if stand_before(&all, |id| these.contains(id), before) {
        return Ok(());
    }
    let placed = edit.scene().order_objects(&now, Some(before).filter(|b| !b.is_empty()));
    edit.bytes += placed * 64;
    Ok(())
}

/// Whether these already stand in a row right before another one, or at the end.
fn stand_before<T>(all: &[(&Name, &Arc<T>)], these: impl Fn(&Name) -> bool, before: &str) -> bool {
    let end = all.iter().position(|(id, _)| ***id == *before).unwrap_or(all.len());
    let many = all.iter().filter(|(id, _)| these(id)).count();
    many <= end && all[end - many..end].iter().all(|(id, _)| these(id))
}

fn move_collections(edit: &mut Edit, args: &Args) -> Result<()> {
    let (all, inside, above) = (args.collections(&edit.state)?, args.text("inside"), args.text("above"));
    let around: HashSet<Name> = edit
        .state
        .scene
        .collection_line(inside)
        .map(|(id, _)| id.clone())
        .collect();
    if let Some(id) = all.iter().find(|id| around.contains(*id)) {
        let (id, inside) = (label_of(edit, id), label_of(edit, &inside.into()));
        bail!("{id} can't go into {inside}, which is in it already");
    }
    // what goes along inside another one that moves stays there
    let picked: HashSet<&Name> = all.iter().collect();
    let scene = &edit.state.scene;
    let alone = |id: &&Name| !scene.collection_line(id).skip(1).any(|(up, _)| picked.contains(up));
    let these: HashSet<&Name> = all.iter().filter(alone).collect();
    let now = scene.collections().in_order().into_iter().map(|(id, _)| id);
    let now: Vec<Name> = now.filter(|id| these.contains(id)).cloned().collect();
    for id in &now {
        let mut one = edit.collection(id)?;
        one.set("parent", if inside.is_empty() { Value::Null } else { inside.into() });
        edit.put_collection(id, one);
    }
    let there = stand_before(
        &edit.state.scene.collections().in_order(),
        |id| these.contains(id),
        above,
    );
    if !there && !now.iter().any(|id| **id == *above) {
        edit.scene()
            .order_collections(&now, Some(above).filter(|a| !a.is_empty()));
    }
    Ok(())
}

fn rename(edit: &mut Edit, args: &Args) -> Result<()> {
    let id = args.collections(&edit.state)?.pop();
    let id = id.ok_or_else(|| anyhow!("Which collection?"))?;
    let Some(label) = tidy(args.text("label")).filter(|l| **l != *label_of(edit, &id)) else {
        return Ok(());
    };
    ensure!(label.chars().count() <= 255, "A name has 255 letters at most");
    let free = free_label(&edit.state.scene, &label);
    if free != label {
        edit.say(format!("There is a {label} already, so this one is called {free}"));
    }
    let mut one = edit.collection(&id)?;
    one.set("label", free.as_str().into());
    edit.put_collection(&id, one);
    Ok(())
}

fn delete(edit: &mut Edit, all: &[Name]) -> Result<()> {
    let gone: HashSet<&Name> = all.iter().collect();
    // the nearest one around each that stays
    let around = |id: &str| -> Option<Name> {
        let mut line = edit.state.scene.collection_line(id);
        line.find(|(up, _)| !gone.contains(up)).map(|(up, _)| up.clone())
    };
    let to: HashMap<Name, Option<Name>> = all.iter().map(|id| (id.clone(), around(id))).collect();
    let inside = members(&edit.state.scene, all);
    edit.change_objects(&inside, |object| {
        let mut sets: Vec<Name> = vec![];
        for set in object.collections() {
            let set = to.get(set).cloned().unwrap_or_else(|| Some(set.into()));
            sets.extend(set.filter(|s| !sets.contains(s)));
        }
        Some(with_sets(object, sets))
    });
    let inner: Vec<(Name, Name)> = {
        let known = edit.state.scene.collections().iter();
        let inner = known.filter(|(id, _)| !gone.contains(id));
        let inner = inner.filter_map(|(id, c)| Some((id.clone(), c.parent().filter(|p| gone.contains(p))?.clone())));
        inner.collect()
    };
    for (id, parent) in inner {
        let mut one = edit.collection(&id)?;
        one.set("parent", to[&parent].clone().map_or(Value::Null, Value::Text));
        edit.put_collection(&id, one);
    }
    for id in all {
        edit.scene().set_collection(id, None);
    }
    edit.pick_what_is_left();
    Ok(())
}

fn delete_with_all(edit: &mut Edit, args: &Args) -> Result<()> {
    let sets = sub(&edit.state.scene, &args.collections(&edit.state)?);
    let these: HashSet<&str> = sets.iter().map(|s| &**s).collect();
    let mut all = members(&edit.state.scene, &sets);
    let scene = &edit.state.scene;
    // what is also in another collection stays there
    all.retain(|id| {
        let object = scene.objects().get(id);
        object.is_some_and(|o| o.collections().all(|c| these.contains(c)))
    });
    let locked = all.iter().filter(|id| {
        let object = scene.objects().get(id);
        object.is_some_and(|o| scene.is_locked(o))
    });
    let locked = locked.count();
    let many = all.len();
    if many > 0 {
        delete_free(edit, all)?;
    }
    if locked == 0 {
        edit.say(match many {
            1 => "1 object went with it".into(),
            many => format!("{many} objects went with it"),
        });
    }
    delete(edit, &sets)
}

fn make_links(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    let from = edit.state.active.clone().filter(|a| all.contains(a));
    let from = from
        .or_else(|| all.last().cloned())
        .ok_or_else(|| anyhow!("Nothing is picked"))?;
    let model = edit.object(&from)?;
    let mut left: Vec<Name> = vec![];
    for id in all.iter().filter(|id| **id != from) {
        let mut object = edit.object(id)?;
        if args.text("what") == "Collections" {
            object.set(
                "collections",
                model.all().get("collections").cloned().unwrap_or(Value::Null),
            );
            edit.put_object(id, object);
            continue;
        }
        let node = model
            .node()
            .ok_or_else(|| anyhow!("{} has no shape to share", edit.label(&from)))?;
        let Some(old) = object.node().cloned() else {
            left.push(edit.label(id)); // an empty takes no shape
            continue;
        };
        if old != *node {
            object.set("node", Value::Text(node.clone()));
            edit.put_object(id, object);
            delete_unused(edit, old);
        }
    }
    ensure!(
        left.len() + 1 < all.len(),
        "What is picked has no shapes, so none can be shared"
    );
    if !left.is_empty() {
        let names: Vec<&str> = left.iter().take(3).map(|n| &**n).collect();
        let more = if left.len() > 3 { " and others" } else { "" };
        edit.say(format!(
            "Left out, because they have no shape: {}{more}",
            names.join(", ")
        ));
    }
    edit.pick_what_is_left();
    Ok(())
}
