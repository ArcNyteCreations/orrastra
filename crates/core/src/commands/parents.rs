// SPDX-License-Identifier: GPL-3.0-or-later
//! Parents: what an object goes along with. Nothing jumps when one is given or taken, unless the tool says so.

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::Anchor;
use orrastra_scene::{Kind, Map, Matrix, Name, Object, Setting, Value, keep};

use super::{Args, Command, PICKED, Run, Unseen, Where, maybe, new, objects, places, plain, text};
use crate::follow::taken_hold;
use crate::{Edit, State};

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    let to = || maybe(text("to", "To", "The parent; the active object when left out"));
    let two: fn(&State) -> Option<&'static str> =
        |s| (s.picked.len() < 2).then_some("Pick the children first, then the parent");
    let has: fn(&State) -> Option<&'static str> = |s| match PICKED(s) {
        Some(why) => Some(why),
        None => {
            let parent = |id: &Name| s.scene.objects().get(id).is_some_and(|o| o.parent().is_some());
            (!s.picked.iter().any(parent)).then_some("Nothing that is picked has a parent")
        }
    };
    let clear = |id, name, keys, help, run| Command {
        keys,
        at: Where::View,
        words: "unparent detach free",
        inputs: vec![objects()],
        refuses: has,
        long: true,
        ..plain(id, name, ("Object", 2), help, change(run))
    };
    vec![
        Command {
            keys: &["Ctrl+P"],
            words: "attach child hierarchy",
            inputs: vec![objects(), to()],
            refuses: two,
            long: true,
            unseen: Unseen::NotActive,
            ..plain(
                "parent",
                "Set Parent",
                ("Object", 2),
                "Let what is picked go along with the active object. Nothing moves",
                change(|e, a| parent(e, a, true)),
            )
        },
        Command {
            words: "attach child hierarchy jump",
            inputs: vec![objects(), to()],
            refuses: two,
            long: true,
            unseen: Unseen::NotActive,
            ..plain(
                "parent_without_inverse",
                "Set Parent (Without Inverse)",
                ("Object", 2),
                "The same, but the children jump: their numbers now count from the parent's origin",
                change(|e, a| parent(e, a, false)),
            )
        },
        Command {
            words: "attach group null locator",
            inputs: vec![objects(), new()],
            refuses: PICKED,
            long: true,
            ..plain(
                "parent_to_empty",
                "Parent to New Empty",
                ("Object", 2),
                "Make an empty in the middle of what is picked, and let it all go along with that",
                change(to_empty),
            )
        },
        Command {
            words: "attach stick pin bolt constraint surface feature child parent",
            inputs: vec![objects(), parts()],
            refuses: PICKED,
            long: true,
            ..plain(
                "follow_part",
                "Follow Picked Part",
                ("Object", 2),
                "Let what is picked go along with the point, edge, face or hole that was picked last, wherever the steps of that shape take \
                 it. Nothing moves",
                change(follow_part),
            )
        },
        clear(
            "clear_parent",
            "Clear Parent",
            &["Alt+P"],
            "Let what is picked go from its parent. Nothing moves",
            |e, a| each(e, a, let_go),
        ),
        clear(
            "clear_parent_jump",
            "Clear Parent (Jump Back)",
            &[],
            "Let what is picked go from its parent, to where its own numbers put it",
            |e, a| {
                each(e, a, |e, id| {
                    let mut object = e.object(id)?;
                    forget(&mut object);
                    e.put_object(id, object);
                    Ok(())
                })
            },
        ),
        clear(
            "clear_origin",
            "Clear Parent Inverse",
            &["Alt+O"],
            "Let the numbers of what is picked count from its parent's origin. It jumps there",
            |e, a| {
                each(e, a, |e, id| {
                    let mut object = e.object(id)?;
                    object.take("parent_inverse");
                    e.put_object(id, object);
                    Ok(())
                })
            },
        ),
    ]
}

/// Parts of a shape, for a click or a script to give.
pub(super) fn parts() -> Setting {
    Setting {
        id: "parts".into(),
        name: "Parts".into(),
        help: "A point, an edge or a face in a list, as app.get_parts() gives it. Of several the last one counts"
            .into(),
        unit: "".into(),
        kind: Kind::Parts,
        default: Value::Null,
    }
}

/// The last of the parts that are given.
pub(super) fn last_part(args: &Args) -> Result<Option<Anchor>> {
    let all = args.0.get("parts").and_then(Value::list);
    all.and_then(<[Value]>::last).map(Anchor::read).transpose()
}

/// The part that is given, or the last one that is picked on an object that isn't among these. With its object.
fn given_part(edit: &Edit, args: &Args, but: &[Name]) -> Result<(Name, Anchor)> {
    let part = match last_part(args)? {
        Some(given) => given,
        None => {
            let other = |p: &&Anchor| p.object.as_ref().is_some_and(|o| !but.contains(o));
            let last = edit.state.parts.iter().rev().find(other).cloned();
            last.ok_or_else(|| anyhow!("Pick a point, an edge or a face of another object with the Shape tool first"))?
        }
    };
    let object = part
        .object
        .as_ref()
        .ok_or_else(|| anyhow!("A part says which object it is on"))?;
    Ok((super::find_object(&edit.state, object)?, part))
}

fn follow_part(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    let (parent, part) = given_part(edit, args, &all)?;
    let all: Vec<&Name> = all.iter().filter(|id| **id != parent).collect();
    ensure!(
        !all.is_empty(),
        "An object can't go along with its own shape. Pick another one to follow it"
    );
    let name = edit.label(&parent);
    let node = edit.object(&parent)?.node().cloned();
    let node = node.ok_or_else(|| anyhow!("{name} has no shape"))?;
    let back = edit.world(&parent).back();
    let back = back.ok_or_else(|| anyhow!("{name} can't be followed while its scale is zero"))?;
    for id in all {
        apart(edit, id, &parent, "go along with")?;
        let (before, place) = (edit.held(id), back.point(edit.frame_of(id).at));
        let found = taken_hold(&edit.state.scene, &node, &part, place, edit.time());
        let found = found.ok_or_else(|| {
            anyhow!(
                "{name} has no such point, edge or face that could be followed. Only solids and their cuts have them"
            )
        })?;
        let mut object = edit.object(id)?;
        forget(&mut object);
        object.set("parent", Value::Text(parent.clone()));
        object.set("parent_type", "PART".into());
        object.set("parent_part", found.write(Map::default()));
        let frame = edit.leads_child(&object);
        hold(&mut object, &frame, &before)
            .ok_or_else(|| anyhow!("{name} can't be followed while its scale is zero"))?;
        edit.put_object(id, object);
        ensure!(
            !super::rides_itself(&edit.state.scene, id),
            "{} makes this part of {name} itself, so going along with it would go round in a circle",
            edit.label(id)
        );
    }
    Ok(())
}

fn each(edit: &mut Edit, args: &Args, run: impl Fn(&mut Edit, &Name) -> Result<()>) -> Result<()> {
    args.objects(&edit.state)?.iter().try_for_each(|id| run(edit, id))
}

fn parent(edit: &mut Edit, args: &Args, stay: bool) -> Result<()> {
    let to = match args.text("to") {
        // one that is active but not picked is none a person would think of
        "" => {
            let active = edit.state.active.clone();
            active.filter(|a| edit.state.picked.contains(a))
        }
        to => Some(to.into()),
    };
    let to = to.ok_or_else(|| anyhow!("Which one is the parent? Pick it last"))?;
    let all = args.objects(&edit.state)?;
    let children: Vec<_> = all.iter().filter(|o| **o != to).collect();
    ensure!(!children.is_empty(), "Pick the children first, then the parent");
    for id in children {
        attach(edit, id, &to)?;
        if !stay {
            let mut object = edit.object(id)?;
            object.take("parent_inverse");
            edit.put_object(id, object);
        }
    }
    Ok(())
}

fn to_empty(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = places::tops(&edit.state.scene, args.objects(&edit.state)?);
    ensure!(!all.is_empty(), "Nothing is picked");
    let mut middle = [0.0; 3];
    for id in &all {
        let at = edit.frame_of(id).at;
        middle = std::array::from_fn(|i| middle[i] + at[i] / all.len() as f64);
    }
    let empty = edit.id()?;
    let mut record = Object::new(&edit.state.scene.free_label("Empty"), None);
    record.set("location", middle.map(orrastra_scene::neat).into());
    super::collections::into_active(edit, &mut record);
    edit.put_object(&empty, record);
    for id in &all {
        attach(edit, id, &empty)?;
    }
    edit.pick(vec![empty]);
    Ok(())
}

/// Writes down what to keep of the parent, so that the object is held as it was. None when the parent is flat.
pub(crate) fn hold(object: &mut Object, parent: &Matrix, before: &Matrix) -> Option<()> {
    let kept = keep(object, parent, before)?;
    let still = kept.same(&Matrix::NONE, 1.0);
    object.set("parent_inverse", if still { Value::Null } else { kept.value() });
    Some(())
}

/// Takes away all that is said about the parent.
fn forget(object: &mut Object) {
    let all = object.all().iter().map(|(what, _)| what.clone());
    let gone: Vec<Name> = all
        .filter(|what| **what == *"parent" || what.starts_with("parent_"))
        .collect();
    for what in gone {
        object.take(&what);
    }
}

/// Refuses an object that would go by one that goes by it already, through parents or constraints. Says through which.
pub(super) fn apart(edit: &Edit, id: &Name, other: &Name, what: &str) -> Result<()> {
    let scene = &edit.state.scene;
    let (label, name) = (scene.label(id), scene.label(other));
    ensure!(id != other, "{label} can't {what} itself");
    if let Some(way) = scene.leads(other, id) {
        let through: Vec<_> = way.iter().map(|n| &**scene.label(n)).collect();
        bail!(
            "{label} can't {what} {name}, which goes by it already: {}",
            through.join(" goes by ")
        );
    }
    Ok(())
}

/// Lets an object go along with another. It stays where it is.
pub(super) fn attach(edit: &mut Edit, id: &Name, parent: &Name) -> Result<()> {
    let (mut object, name) = (edit.object(id)?, edit.label(parent));
    if object.parent() == Some(parent) && object.followed_part().is_none() {
        return Ok(());
    }
    apart(edit, id, parent, "go along with")?;
    let (before, frame) = (edit.held(id), edit.leads(parent));
    forget(&mut object);
    object.set("parent", Value::Text(parent.clone()));
    hold(&mut object, &frame, &before).ok_or_else(|| anyhow!("{name} can't be a parent while its scale is zero"))?;
    edit.put_object(id, object);
    Ok(())
}

/// Lets an object go from its parent. It stays where it is.
pub(super) fn let_go(edit: &mut Edit, id: &Name) -> Result<()> {
    let mut object = edit.object(id)?;
    if object.parent().is_none() {
        return Ok(());
    }
    let held = edit.held(id);
    forget(&mut object);
    if !held.same(&Matrix::NONE, 1.0) {
        let was = object.transform();
        match was
            .at(&held.of(&was.frame()))
            .filter(|_| edit.driven_place(&object).is_empty())
        {
            Some(to) => object.set_transform(&to),
            // its keys count from there, or a scale of zero hides which way it was turned
            None => object.set("parent_inverse", held.value()),
        }
    }
    edit.put_object(id, object);
    Ok(())
}
