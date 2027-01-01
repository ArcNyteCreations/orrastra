// SPDX-License-Identifier: GPL-3.0-or-later
//! What is picked: objects, in the order they were picked, and the active one among them.

use std::collections::HashSet;
use std::hash::Hash;
use std::sync::Arc;

use anyhow::{Result, anyhow, ensure};
use orrastra_field::Handle;
use orrastra_nodes::Anchor;
use orrastra_scene::{Name, Object, Scene, Setting, Value};

use super::objects::tidy;
use super::{Args, Command, PICKED, Run, Unseen, Where, find_object, maybe, objects, one_of, plain, switch, text};
use crate::picks::same;
use crate::{Edit, PickParts, State};

pub(super) fn list() -> Vec<Command> {
    let (change, answer) = (Run::Change, Run::Answer);
    let rule = |id, name, line, help, inputs: Vec<Setting>, run| Command {
        inputs: [inputs, vec![among()]].concat(),
        long: true,
        ..plain(id, name, ("Select", line), help, change(run))
    };
    let family = |id, name, keys, help, run| Command {
        keys,
        words: "hierarchy grouped",
        refuses: PICKED,
        ..rule(id, name, 2, help, vec![], run)
    };
    vec![
        Command {
            keys: &["A"],
            at: Where::View,
            words: "everything",
            ..rule(
                "select_all",
                "All",
                0,
                "Pick every object that is shown and can be picked",
                vec![],
                |e, a| {
                    let (all, active) = (candidates(e, a)?, e.state.active.clone());
                    let stays = active.filter(|active| all.contains(active));
                    super::loading::say_unloaded(e, &all);
                    e.pick(all);
                    if stays.is_some() {
                        make_active(e, stays);
                    }
                    say_picked(e);
                    Ok(())
                },
            )
        },
        Command {
            keys: &["Alt+A"],
            at: Where::View,
            words: "deselect nothing",
            ..plain(
                "select_none",
                "None",
                ("Select", 0),
                "Pick nothing",
                change(|e, _| {
                    e.pick(vec![]);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+I"],
            at: Where::View,
            words: "inverse opposite others",
            ..rule(
                "select_invert",
                "Invert",
                0,
                "Pick what is not picked, and leave out what is",
                vec![],
                |e, a| {
                    let picked: HashSet<Name> = e.state.picked.iter().cloned().collect();
                    let mut all = candidates(e, a)?;
                    all.retain(|id| !picked.contains(id));
                    e.pick(all);
                    say_picked(e);
                    Ok(())
                },
            )
        },
        Command {
            words: "pick",
            inputs: vec![
                objects(),
                how(),
                maybe(text(
                    "active",
                    "Active",
                    "The one other tools go by; the last when left out",
                )),
            ],
            unseen: Unseen::Changed,
            ..plain(
                "select",
                "By Name...",
                ("Select", 1),
                "Pick objects by name",
                change(select),
            )
        },
        Command {
            menu: None,
            words: "vertex vertices edges faces points handles sub",
            inputs: vec![
                Setting {
                    default: Value::Null,
                    ..text(
                        "parts",
                        "Parts",
                        "A list of points, edges and faces, as app.get_parts() gives it. With an empty one only objects stay picked",
                    )
                },
                how(),
                switch(
                    "stay",
                    "Objects Stay",
                    "The objects that are picked stay picked, also those without a part",
                ),
            ],
            unseen: Unseen::Changed,
            ..plain(
                "select_parts",
                "Points, Edges, Faces",
                ("", 0),
                "Pick points, edges and faces, and the objects they are on",
                change(select_parts),
            )
        },
        Command {
            words: "wildcard search find name part",
            ..rule(
                "select_pattern",
                "By Pattern...",
                1,
                "Pick all whose name has this in it. * stands for anything, ? for one letter",
                vec![text("pattern", "Pattern", "Bolt, or leg_*_L, or Cube.00?"), how()],
                |e, a| {
                    let pattern = a.text("pattern").trim().to_lowercase();
                    ensure!(!pattern.is_empty(), "Write a part of a name");
                    let mut all = candidates(e, a)?;
                    all.retain(|id| fits(&e.state.scene, id, &pattern));
                    ensure!(!all.is_empty(), "Nothing here is called {}", a.text("pattern"));
                    pick(e, all, a.text("how"));
                    Ok(())
                },
            )
        },
        Command {
            words: "kind solids empties cameras lights lamps",
            ..rule(
                "select_type",
                "By Type...",
                1,
                "Pick everything of one kind",
                vec![one_of("type", "Type", "Which kind", &TYPES), how()],
                |e, a| {
                    let mut all = candidates(e, a)?;
                    all.retain(|id| type_of(&e.state.scene, id) == a.text("type"));
                    let what = a.text("type").to_lowercase();
                    ensure!(!all.is_empty(), "There is nothing of the type {what} here");
                    pick(e, all, a.text("how"));
                    Ok(())
                },
            )
        },
        Command {
            keys: &["Shift+G"],
            at: Where::View,
            words: "kind similar grouped",
            refuses: ACTIVE,
            ..rule(
                "select_same_type",
                "Same Type",
                1,
                "Pick everything of the same kind as the active object too",
                vec![],
                |e, a| {
                    let active = active(e)?;
                    let what = type_of(&e.state.scene, &active);
                    let mut all = candidates(e, a)?;
                    all.retain(|id| type_of(&e.state.scene, id) == what);
                    pick(e, all, "more");
                    make_active(e, Some(active));
                    Ok(())
                },
            )
        },
        Command {
            keys: &["Shift+L"],
            at: Where::View,
            words: "instance shares same shape collection",
            refuses: ACTIVE,
            ..rule(
                "select_linked",
                "Linked...",
                1,
                "Pick everything that shares something with the active object",
                vec![one_of(
                    "shares",
                    "Shares",
                    "What they share",
                    &["SHAPE", "COLLECTION", "MATERIAL"],
                )],
                linked,
            )
        },
        family(
            "select_parent",
            "Parent",
            &["["],
            "Pick what this goes along with instead",
            |e, a| walk(e, a, true, "new"),
        ),
        family(
            "select_children",
            "Children",
            &["]"],
            "Pick what goes along with this instead",
            |e, a| walk(e, a, false, "new"),
        ),
        family(
            "extend_to_parent",
            "Add Parent",
            &["Shift+["],
            "Pick what this goes along with too",
            |e, a| walk(e, a, true, "more"),
        ),
        family(
            "extend_to_children",
            "Add Children",
            &["Shift+]"],
            "Pick what goes along with this too",
            |e, a| walk(e, a, false, "more"),
        ),
        family(
            "select_all_children",
            "Add All Children",
            &[],
            "Pick all that goes along with this too, and what goes along with that",
            |e, a| {
                let mut all: Vec<Name> = vec![];
                let mut next = e.state.picked.to_vec();
                let mut seen = HashSet::new();
                while let Some(id) = next.pop() {
                    let children = e.state.scene.children(&id).filter(|c| seen.insert(Name::clone(c)));
                    let children: Vec<Name> = children.cloned().collect();
                    all.extend(children.iter().cloned());
                    next.extend(children);
                }
                relatives(e, a, all, "child", "more")
            },
        ),
        family(
            "select_siblings",
            "Siblings",
            &[],
            "Pick all with the same parent too",
            |e, a| {
                let scene = &e.state.scene;
                let parents = e.state.picked.iter().filter_map(|id| scene.objects().get(id)?.parent());
                let mut seen = HashSet::new();
                let parents = parents.filter(|p| seen.insert(Name::clone(p)));
                let all = parents.flat_map(|p| scene.children(p)).cloned().collect();
                relatives(e, a, all, "sibling", "more")
            },
        ),
        Command {
            words: "set store group remember",
            inputs: vec![objects(), text("name", "Name", "One that is there already is replaced")],
            refuses: PICKED,
            long: true,
            ..plain(
                "save_selection",
                "Save Selection...",
                ("Select", 4),
                "Keep what is picked under a name, with the scene: objects, and the points, edges and faces on them",
                change(|e, a| {
                    let name = tidy(a.text("name")).ok_or_else(|| anyhow!("A saved selection needs a name"))?;
                    let ids = a.objects(&e.state)?;
                    ensure!(!ids.is_empty(), "Nothing is picked, so there is nothing to save");
                    let on = |p: &&Anchor| p.object.as_ref().is_some_and(|o| ids.contains(o));
                    let parts = e.state.parts.iter().filter(on).cloned().collect();
                    let mut all = saved(&e.state.scene);
                    match all.iter_mut().find(|s| *s.0 == *name) {
                        Some(known) => (known.1, known.2) = (ids, parts),
                        None => all.push((name.as_str().into(), ids, parts)),
                    }
                    save(e, all);
                    Ok(())
                }),
            )
        },
        Command {
            words: "set recall restore",
            inputs: vec![text("name", "Name", "What it was saved as"), how()],
            refuses: SAVED,
            long: true,
            ..plain(
                "select_saved",
                "Select Saved...",
                ("Select", 4),
                "Pick what was saved under a name",
                change(recall),
            )
        },
        Command {
            words: "set name",
            inputs: vec![
                text("name", "Name", "What it was saved as"),
                text("label", "New Name", "What it is called from now on"),
            ],
            refuses: SAVED,
            long: true,
            ..plain(
                "rename_selection",
                "Rename Saved Selection...",
                ("Select", 4),
                "Give a saved selection another name",
                change(|e, a| {
                    let (mut all, i) = find(&e.state.scene, a.text("name"))?;
                    let name = tidy(a.text("label")).ok_or_else(|| anyhow!("A saved selection needs a name"))?;
                    ensure!(
                        !all.iter().enumerate().any(|(k, s)| k != i && *s.0 == *name),
                        "{name} is there already"
                    );
                    all[i].0 = name.as_str().into();
                    save(e, all);
                    Ok(())
                }),
            )
        },
        Command {
            words: "set remove forget",
            inputs: vec![text("name", "Name", "What it was saved as")],
            refuses: SAVED,
            long: true,
            ..plain(
                "delete_selection",
                "Delete Saved Selection...",
                ("Select", 4),
                "Forget a saved selection. The objects stay",
                change(|e, a| {
                    let (mut all, i) = find(&e.state.scene, a.text("name"))?;
                    all.remove(i);
                    save(e, all);
                    Ok(())
                }),
            )
        },
        Command {
            words: "locked free selectable",
            long: true,
            ..plain(
                "unlock_all",
                "Unlock All",
                ("Object", 5),
                "Let every object be picked, moved, turned and scaled again",
                change(unlock_all),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_picked",
                "Picked",
                ("", 0),
                "The ids of the objects that are picked",
                answer(|s, _| Ok(Value::List(s.picked.iter().map(|n| Value::Text(n.clone())).collect()))),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_parts",
                "Picked Points, Edges, Faces",
                ("", 0),
                "The points, edges and faces that are picked, each with its object and the names of the sides that make it",
                answer(|s, _| Ok(Value::List(s.parts.iter().map(Anchor::write).collect()))),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_active",
                "Active",
                ("", 0),
                "The id of the active object",
                answer(|s, _| Ok(s.active.clone().map_or(Value::Null, Value::Text))),
            )
        },
    ]
}

const TYPES: [&str; 10] = [
    "SOLID",
    "MESH",
    "EMPTY",
    "CAMERA",
    "LIGHT",
    "HAIR",
    "PLANT",
    "TERRAIN",
    "SIMULATION",
    "TEXT",
];

const ACTIVE: fn(&State) -> Option<&'static str> = |s| s.active.is_none().then_some("No object is active");
const SAVED: fn(&State) -> Option<&'static str> = |s| {
    let none = s.scene.top(TOP).and_then(Value::list).is_none_or(<[_]>::is_empty);
    none.then_some("No selection was saved in this scene")
};

/// How the given objects go together with what is picked.
fn how() -> Setting {
    let help = "New: only these. More: these too. Less: without these. Both: only those of them that are picked already. \
                Toggle: turn each one around. Click: as a click with Shift does";
    let all = ["new", "more", "less", "both", "toggle", "click"];
    one_of("how", "How", help, &all)
}

/// What kind of thing an object is to a person, by the node that makes it.
pub(super) fn type_of(scene: &Scene, id: &str) -> &'static str {
    let node = scene.objects().get(id).and_then(|o| o.node());
    let Some(node) = node.and_then(|n| scene.nodes().get(n)) else {
        return "EMPTY";
    };
    let Some(kind) = scene.kind(node) else { return "MESH" };
    match &*kind.group {
        "hair" => "HAIR",
        "plants" => "PLANT",
        "terrain" => "TERRAIN",
        "gas" | "particles" | "solver" | "simulation" => "SIMULATION",
        "camera" => "CAMERA",
        "light" => "LIGHT",
        "text" => "TEXT",
        _ if kind.outputs.first().is_some_and(|o| *o.carries == *"field") => "SOLID",
        _ => "MESH",
    }
}

fn among() -> Setting {
    maybe(text(
        "among",
        "Among",
        "Only of these; of all that are shown and can be picked when left out",
    ))
}

/// The objects a rule looks at: all that are shown and can be picked, or those of the view it was asked in.
fn candidates(edit: &Edit, args: &Args) -> Result<Vec<Name>> {
    let scene = &edit.state.scene;
    let shown = |o: &Object| scene.shows(o, "view") && scene.shows(o, "selectable");
    Ok(match args.given("among")? {
        Some(mut all) => {
            all.retain(|id| scene.objects().get(id).is_some_and(|o| shown(o)));
            all
        }
        None => {
            let all = scene.objects().iter().filter(|(_, o)| shown(o));
            all.map(|(id, _)| id.clone()).collect()
        }
    })
}

/// Whether the name of an object, or the type of its node, has this in it. Small letters.
fn fits(scene: &Scene, id: &Name, pattern: &str) -> bool {
    let has = |name: &str| {
        let name = name.to_lowercase();
        if !pattern.contains(['*', '?']) {
            return name.contains(pattern);
        }
        // goes on from the last star when the letters after it don't fit
        let (name, wild): (Vec<char>, Vec<char>) = (name.chars().collect(), pattern.chars().collect());
        let (mut n, mut w, mut star) = (0, 0, None);
        while n < name.len() {
            match wild.get(w) {
                Some('*') => {
                    star = Some((w, n));
                    w += 1;
                }
                Some(c) if *c == '?' || *c == name[n] => (n, w) = (n + 1, w + 1),
                _ => {
                    let Some((at, from)) = star else { return false };
                    star = Some((at, from + 1));
                    (w, n) = (at + 1, from + 1);
                }
            }
        }
        wild[w..].iter().all(|c| *c == '*')
    };
    let node = || scene.nodes().get(scene.objects().get(id)?.node()?);
    has(scene.label(id)) || node().and_then(|n| scene.kind(n)).is_some_and(|k| has(&k.name))
}

/// How many of the objects that count [`fits`] finds, for a person who is still typing.
pub fn count_pattern(state: &State, pattern: &str, counts: impl Fn(&Name) -> bool) -> usize {
    let (scene, pattern) = (&state.scene, pattern.trim().to_lowercase());
    if pattern.is_empty() {
        return 0;
    }
    let shown = |o: &Object| scene.shows(o, "view") && scene.shows(o, "selectable");
    let all = scene.objects().iter().filter(|(_, o)| shown(o));
    all.filter(|(id, _)| counts(id) && fits(scene, id, &pattern)).count()
}

fn pick(edit: &mut Edit, given: Vec<Name>, how: &str) {
    let all = picked(&edit.state.picked, &given, how, |n| n);
    pick_objects(edit, all, how);
    say_picked(edit);
}

/// Objects picked anew leave no parts picked.
fn pick_objects(edit: &mut Edit, all: Vec<Name>, how: &str) {
    if how == "new" {
        edit.state.parts = [].into();
    }
    edit.pick(all);
}

fn say_picked(edit: &mut Edit) {
    let said = match edit.state.picked.len() {
        0 => "Nothing is picked".into(),
        1 => format!("{} is picked", edit.label(&edit.state.picked[0])),
        many => format!("{many} objects are picked"),
    };
    edit.say(said);
}

fn active(edit: &Edit) -> Result<Name> {
    edit.state.active.clone().ok_or_else(|| anyhow!("No object is active"))
}

/// One step up or down among parents and children.
fn walk(edit: &mut Edit, args: &Args, up: bool, how: &str) -> Result<()> {
    let scene = &edit.state.scene;
    let mut seen = HashSet::new();
    let mut all = vec![];
    for id in edit.state.picked.iter() {
        if up {
            let parent = scene.objects().get(id).and_then(|o| o.parent());
            // one that is gone is no parent
            all.extend(parent.filter(|p| scene.objects().get(p).is_some()).cloned());
        } else {
            all.extend(scene.children(id).cloned());
        }
    }
    all.retain(|id| seen.insert(id.clone()));
    relatives(edit, args, all, if up { "parent" } else { "child" }, how)
}

/// Picks these, as far as they are seen. Says whose they are when there are none.
fn relatives(edit: &mut Edit, args: &Args, all: Vec<Name>, what: &str, how: &str) -> Result<()> {
    let whose = match &edit.state.picked[..] {
        [one] => edit.label(one).to_string(),
        _ => "Nothing that is picked".into(),
    };
    let none = if edit.state.picked.len() == 1 {
        "has no"
    } else {
        "has a"
    };
    ensure!(!all.is_empty(), "{whose} {none} {what}");
    let seen: HashSet<Name> = candidates(edit, args)?.into_iter().collect();
    let all: Vec<Name> = all.into_iter().filter(|id| seen.contains(id)).collect();
    ensure!(!all.is_empty(), "The {what} is hidden, or can't be picked");
    pick(edit, all, how);
    Ok(())
}

fn linked(edit: &mut Edit, args: &Args) -> Result<()> {
    let active = active(edit)?;
    let object = edit.object(&active)?;
    let label = edit.label(&active);
    let mut all = candidates(edit, args)?;
    let scene = &edit.state.scene;
    if args.text("shares") == "SHAPE" {
        let node = object.node().ok_or_else(|| anyhow!("{label} has no shape"))?;
        let same: HashSet<&Name> = scene.objects_of(node).collect();
        all.retain(|id| same.contains(id));
        ensure!(
            all.iter().any(|id| *id != active),
            "Nothing shares the shape of {label}"
        );
    } else if args.text("shares") == "MATERIAL" {
        // also where neither names one: they share the usual one
        let mine = scene.material_of(&object).0;
        all.retain(|id| scene.objects().get(id).is_some_and(|o| scene.material_of(o).0 == mine));
        ensure!(
            all.iter().any(|id| *id != active),
            "Nothing else has the material of {label}"
        );
    } else {
        let mine: HashSet<&str> = object.collections().collect();
        ensure!(!mine.is_empty(), "{label} is in no collection");
        let shares = |id: &Name| {
            let object = scene.objects().get(id);
            object.is_some_and(|o| o.collections().any(|c| mine.contains(c)))
        };
        all.retain(shares);
        ensure!(all.iter().any(|id| *id != active), "{label} is alone in its collection");
    }
    pick(edit, all, "more");
    make_active(edit, Some(active));
    Ok(())
}

/// Where a scene keeps its saved selections: a list of names, each with ids, which stay the same whatever is renamed.
const TOP: &str = "selections";

/// The saved selections of a scene, with those of their objects that are gone: the name, the objects, and the points, edges and
/// faces on them.
pub fn saved(scene: &Scene) -> Vec<Saved> {
    let all = scene.top(TOP).and_then(Value::list).unwrap_or_default();
    all.iter().filter_map(read_saved).collect()
}

fn read_saved(v: &Value) -> Option<Saved> {
    let all = v.map()?;
    let ids = all.get("objects")?.list()?.iter();
    let id = |v: &Value| match v {
        Value::Text(id) => Some(id.clone()),
        _ => None,
    };
    let parts = all.get("parts").and_then(Value::list).unwrap_or_default();
    let parts = parts.iter().filter_map(|p| Anchor::read(p).ok()).collect();
    Some((all.text("name")?.clone(), ids.filter_map(id).collect(), parts))
}

/// Writes only what is another now: a newer version may have written more than this one can read.
fn save(edit: &mut Edit, all: Vec<Saved>) {
    let old = edit.state.scene.top(TOP).and_then(Value::list).unwrap_or_default();
    let mut old: Vec<(Option<Saved>, Value)> = old.iter().map(|v| (read_saved(v), v.clone())).collect();
    let mut new = vec![];
    for (name, ids, parts) in all {
        let is = |same: &dyn Fn(&Saved) -> bool| old.iter().position(|(s, _)| s.as_ref().is_some_and(same));
        let at = is(&|s| s.0 == name).or_else(|| is(&|s| s.1 == ids && s.2 == parts)); // the last was renamed
        let (was, value) = at.map(|i| old.remove(i)).unzip();
        let was: Option<Saved> = was.flatten();
        let mut map = value.as_ref().and_then(Value::map).cloned().unwrap_or_default();
        if was.as_ref().is_none_or(|w| w.0 != name) {
            map.set("name", Value::Text(name));
        }
        if was.as_ref().is_none_or(|w| w.1 != ids || w.2 != parts) {
            map.set("objects", Value::List(ids.into_iter().map(Value::Text).collect()));
            map.take("parts");
            if !parts.is_empty() {
                map.set("parts", Value::List(parts.iter().map(Anchor::write).collect()));
            }
        }
        new.push(Value::Map(map));
    }
    new.extend(old.into_iter().filter(|(s, _)| s.is_none()).map(|(_, v)| v));
    let all = Value::List(new.into());
    if edit.state.scene.top(TOP) != Some(&all) {
        edit.bytes += 64 * all.list().map_or(0, <[_]>::len);
        edit.scene().set_top(TOP, all);
    }
}

pub type Saved = (Name, Vec<Name>, Vec<Anchor>);

fn find(scene: &Scene, name: &str) -> Result<(Vec<Saved>, usize)> {
    let all = saved(scene);
    let i = all.iter().position(|s| *s.0 == *name.trim());
    let i = i.ok_or_else(|| {
        let names: Vec<&str> = all.iter().take(8).map(|s| &*s.0).collect();
        anyhow!("No selection is saved as {name}. There is: {}", names.join(", "))
    })?;
    Ok((all, i))
}

fn recall(edit: &mut Edit, args: &Args) -> Result<()> {
    let (mut all, i) = find(&edit.state.scene, args.text("name"))?;
    let (name, mut ids, mut parts) = all.swap_remove(i);
    let scene = &edit.state.scene;
    let was = ids.len();
    ids.retain(|id| scene.objects().get(id).is_some());
    let gone = was - ids.len();
    ensure!(!ids.is_empty(), "All objects of {name} are gone");
    let hides = |id: &&Name| scene.objects().get(id).is_some_and(|o| !scene.shows(o, "view"));
    let hidden = ids.iter().filter(hides).count();
    let many = ids.len();
    parts.retain(|p| p.object.as_ref().is_some_and(|o| ids.contains(o)));
    let how = args.text("how");
    let about_parts = !parts.is_empty();
    let parts = picked(&edit.state.parts, &parts, how, exact);
    // with parts it is about them: their objects stay
    let how = if how == "less" && about_parts { "more" } else { how };
    pick(edit, ids, how);
    edit.state.parts = parts.into();
    edit.leave_parts();
    let more = [(hidden, "hidden"), (gone, "gone")].into_iter().filter(|m| m.0 > 0);
    let more: String = more.map(|(n, what)| format!(", {n} {what}")).collect();
    let parts = match edit.state.parts.len() {
        0 => String::new(),
        parts => format!(", {parts} points, edges and faces on them"),
    };
    edit.say(format!("{name}: {many} objects{more}{parts}"));
    Ok(())
}

fn unlock_all(edit: &mut Edit, _: &Args) -> Result<()> {
    const LOCKS: [&str; 3] = ["lock_location", "lock_rotation", "lock_scale"];
    let is_on = |v: &Value| v.list().is_some_and(|l| l.contains(&Value::Bool(true)));
    let locked = |o: &Object| !o.is("selectable") || LOCKS.iter().any(|l| o.setting(l).is_some_and(is_on));
    let all = edit.state.scene.objects().iter();
    let all: Vec<Name> = all.filter(|(_, o)| locked(o)).map(|(id, _)| id.clone()).collect();
    for id in &all {
        let mut object = edit.object(id)?;
        for lock in LOCKS {
            object.take(lock);
        }
        object.set("selectable", true.into());
        edit.put_object(id, object);
    }
    let sets = edit.state.scene.collections().iter();
    let sets: Vec<Name> = sets
        .filter(|(_, c)| !c.is("selectable"))
        .map(|(id, _)| id.clone())
        .collect();
    for id in &sets {
        let mut one = edit.collection(id)?;
        one.switch("selectable", true);
        edit.put_collection(id, one);
    }
    edit.say(match (all.len(), sets.len()) {
        (0, 0) => "Nothing is locked".into(),
        (1, 0) => format!("{} is unlocked", edit.label(&all[0])),
        (many, 0) => format!("{many} objects are unlocked"),
        (many, sets) => format!("Unlocked: {many} objects, {sets} collections"),
    });
    Ok(())
}

/// What is picked after these are picked too, alone, or in one of the other ways of [`how`].
/// By `name` it knows which are the same.
pub(super) fn picked<'a, T: Clone, N: Eq + Hash>(
    before: &'a [T],
    given: &'a [T],
    how: &str,
    name: impl Fn(&'a T) -> N,
) -> Vec<T> {
    let before = if how == "new" { &[][..] } else { before };
    let old: HashSet<N> = before.iter().map(&name).collect();
    let new: HashSet<N> = given.iter().map(&name).collect();
    let stay = before.iter().filter(|n| new.contains(&name(n)) == (how == "both"));
    let come = given.iter().filter(|n| match how {
        "less" | "both" => false,
        "toggle" => !old.contains(&name(n)),
        _ => true,
    });
    stay.chain(come).cloned().collect()
}

pub(super) fn make_active(edit: &mut Edit, object: Option<Name>) {
    let node = object
        .as_ref()
        .and_then(|o| edit.state.scene.objects().get(o)?.node().cloned());
    edit.state.nodes = node.into_iter().collect();
    edit.state.active = object;
}

fn select(edit: &mut Edit, args: &Args) -> Result<()> {
    let given = args.given("objects")?.unwrap_or_default();
    let how = args.text("how");
    if how == "click" {
        return click(edit, given);
    }
    let active = edit.state.active.clone();
    let all = picked(&edit.state.picked, &given, how, |n| n);
    pick_objects(edit, all.clone(), how);
    // what is taken out makes no other one active
    if ["less", "both"].contains(&how) {
        make_active(edit, active.filter(|a| all.contains(a)));
    }
    let active = args.text("active");
    if !active.is_empty() {
        let scene = &edit.state.scene;
        let id = scene
            .objects()
            .name(active)
            .or_else(|| scene.called(active).next())
            .cloned();
        ensure!(id.is_some(), "There is no object {active}");
        make_active(edit, id);
    }
    Ok(())
}

/// Picks points, edges and faces, and the objects they are on.
fn select_parts(edit: &mut Edit, args: &Args) -> Result<()> {
    let given = args.0.get("parts").and_then(Value::list);
    let given = given.ok_or_else(|| anyhow!("Parts are a list, as app.get_parts() gives it"))?;
    let mut parts: Vec<Anchor> = vec![];
    for part in given {
        let mut part = Anchor::read(part)?;
        let object = match &part.object {
            Some(name) => find_object(&edit.state, name)?,
            None => active(edit)?,
        };
        part.object = Some(object);
        parts.push(part);
    }
    let mut seen = HashSet::new();
    let first: Vec<bool> = parts.iter().map(|p| seen.insert(exact(p))).collect();
    let mut first = first.into_iter();
    parts.retain(|_| first.next() == Some(true)); // each once
    let (how, stay) = (args.text("how"), args.is("stay"));
    let before = edit.state.parts.clone();
    pick_as(edit, &before, &parts.into(), how, stay, None, exact);
    Ok(())
}

/// Which part it is, for whoever has it from us: the halves of an edge that was cut apart have one name, but not one place.
pub(super) fn exact(part: &Anchor) -> (Option<&Name>, &Handle, [u64; 3]) {
    (part.object.as_ref(), &part.handle, part.rest.map(f64::to_bits))
}

/// Picks what was found beside the window.
pub(crate) fn pick_these(edit: &mut Edit, what: &PickParts) {
    let before = edit.state.parts.clone();
    let name = |p| (Anchor::name(p), same(&what.on, p));
    pick_as(
        edit,
        &before,
        &what.parts,
        what.how,
        what.stay,
        what.note.as_deref(),
        name,
    );
}

/// Picks these parts, each there once. `stay`: the objects that are picked stay so. `note`: more to say about it. `name`: what makes
/// two the same.
fn pick_as<'a, N: Eq + Hash>(
    edit: &mut Edit,
    before: &'a [Anchor],
    parts: &'a Arc<[Anchor]>,
    how: &str,
    stay: bool,
    note: Option<&str>,
    name: impl Fn(&'a Anchor) -> N,
) {
    // as with objects: one that is picked becomes the active one, and the active one is taken out
    let how = match (how, &parts[..]) {
        ("click", [one]) if before.last().is_some_and(|p| name(p) == name(one)) => "less",
        ("click", _) => "more",
        _ => how,
    };
    edit.state.parts = match how {
        "new" => parts.clone(),
        _ => picked(before, parts, how, name).into(),
    };
    if !["less", "both"].contains(&how) {
        let mut seen = HashSet::new();
        let on: Vec<Name> = parts.iter().filter_map(|p| p.object.clone()).collect();
        // an object comes where its last part is, so the last part is on the active object
        let mut on: Vec<Name> = on.into_iter().rev().filter(|o| seen.insert(o.clone())).collect();
        on.reverse();
        let how = if how == "new" && !stay { "new" } else { "more" };
        let objects = picked(&edit.state.picked, &on, how, |n| n);
        if !on.is_empty() {
            edit.pick(objects);
        }
    }
    edit.leave_parts();
    let said = match &edit.state.parts[..] {
        [] => "No points, edges or faces are picked".into(),
        [one] => {
            let on = one.object.as_ref().map(|o| edit.label(o)).unwrap_or_default();
            format!(
                "{} {} of {on} is picked",
                if one.kind() == "edge" { "An" } else { "A" },
                one.kind()
            )
        }
        many => {
            let kinds: HashSet<&str> = many.iter().map(Anchor::kind).collect();
            let what = match kinds.iter().next() {
                Some(kind) if kinds.len() == 1 => format!("{kind}s"),
                _ => "points, edges and faces".into(),
            };
            format!("{} {what} are picked", many.len())
        }
    };
    edit.say(match note {
        Some(note) => format!("{said}. {note}"),
        None => said,
    });
}

/// Shift and a click, as in Blender: what is not picked is added, what is picked becomes the active one, and the active one is
/// taken out. It stays active, so its settings still show, but tools that need an active one don't take one that isn't picked.
fn click(edit: &mut Edit, given: Vec<Name>) -> Result<()> {
    for id in given {
        let is_picked = edit.state.picked.contains(&id);
        if is_picked && edit.state.active.as_ref() == Some(&id) {
            edit.state.picked = edit.state.picked.iter().filter(|p| **p != id).cloned().collect();
            edit.leave_parts();
            continue;
        }
        if !is_picked {
            edit.state.picked = edit.state.picked.iter().chain([&id]).cloned().collect();
        }
        make_active(edit, Some(id));
    }
    Ok(())
}
