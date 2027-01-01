// SPDX-License-Identifier: GPL-3.0-or-later
//! Constraints: what rules an object besides its parent. And parents that change on the way.

use std::sync::LazyLock;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::places;
use orrastra_scene::{
    Constraint, MOST_CONSTRAINTS, Map, Matrix, Name, Object, Setting, Transform, Value, constraint_kind,
    constraint_kinds, keep, setting_of,
};

use super::places::put_at;
use super::{Args, Command, PICKED, Run, maybe, objects, one_of, parents, plain, switch, text};
use crate::edit::checked;
use crate::keyed::{channels_of, listed, part_of};
use crate::{Edit, State};

/// The ids of all types, as an input wants them.
static TYPES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut all: Vec<&str> = constraint_kinds().iter().map(|k| k.id).collect();
    all.sort_by_key(|id| *id != "copy_location"); // what is wanted most is there at first
    all
});

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    let object = || maybe(text("object", "Object", "The active object when left out"));
    let one = || {
        text(
            "constraint",
            "Constraint",
            "Its id, or its place in the list: 1 is the first; the last when left out",
        )
    };
    let ruled: fn(&State) -> Option<&'static str> = |s| {
        let active = s.active.as_ref().and_then(|a| s.scene.objects().get(a));
        match active {
            None => Some("Nothing is picked"),
            Some(o) if o.constraints().next().is_none() => Some("The active object has no constraints"),
            Some(_) => None,
        }
    };
    let on_one = |id, name, words, help, more: Vec<Setting>, run| Command {
        words,
        inputs: [vec![one()], more, vec![object()]].concat(),
        refuses: ruled,
        ..plain(id, name, ("Animation", 5), help, change(run))
    };
    let every = || {
        switch(
            "bake_keys",
            "A Key on Each Frame",
            "Keep how it moves over all frames of the scene, not only where it is now",
        )
    };
    vec![
        Command {
            words: "copy limit track follow child of pivot damped locked floor spring lag joint path",
            inputs: vec![
                one_of("type", "Type", "What it does", &TYPES),
                maybe(text(
                    "to",
                    "Target",
                    "What it goes by; the other picked object when left out",
                )),
                object(),
            ],
            refuses: PICKED,
            ..plain(
                "add_constraint",
                "Add Constraint...",
                ("Animation", 4),
                "Let the active object follow, look at, copy or stay near another, or keep it within limits",
                change(add),
            )
        },
        on_one(
            "remove_constraint",
            "Remove Constraint...",
            "delete",
            "Take a constraint off the active object. It goes back to where it is without",
            vec![],
            |e, a| change_all(e, a, |all, at| drop(all.remove(at))),
        ),
        on_one(
            "mute_constraint",
            "Mute Constraint...",
            "off disable eye",
            "Turn a constraint off, or on again",
            vec![switch(
                "stay",
                "Stay",
                "When it is turned off, the object stays where the constraint had it: that place becomes its own",
            )],
            |e, a| {
                let id = whose(e, a)?;
                let was = e.frame_of(&id);
                let mut stays = a.is("stay");
                change_all(e, a, |all, at| {
                    let muted = all[at].muted();
                    stays &= !muted;
                    match muted {
                        true => drop(all[at].0.take("mute")),
                        false => all[at].0.set("mute", true.into()),
                    }
                })?;
                if stays {
                    let near = e.object(&id)?.transform();
                    let held = put_at(e, &id, &was, near)?;
                    if held || !e.frame_of(&id).same(&was, 1.0) {
                        e.say("Something else still moves it, so it could not stay just there".into());
                    }
                }
                Ok(())
            },
        ),
        on_one(
            "move_constraint",
            "Move Constraint...",
            "order up down stack",
            "Constraints work from first to last. Move one up or down",
            vec![one_of("way", "Way", "", &["up", "down"])],
            |e, a| {
                let down = a.text("way") == "down";
                change_all(e, a, |all, at| {
                    let to = if down { at + 1 } else { at.wrapping_sub(1) };
                    if to < all.len() {
                        all.swap(at, to);
                    }
                })
            },
        ),
        on_one(
            "set_inverse",
            "Set Inverse...",
            "child of offset keep",
            "Let the object of a Child Of stand where it stood without it, and go along from there",
            vec![],
            |e, a| inverse(e, a, true),
        ),
        on_one(
            "clear_inverse",
            "Clear Inverse...",
            "child of offset",
            "Let the numbers of an object with a Child Of count from its target",
            vec![],
            |e, a| inverse(e, a, false),
        ),
        Command {
            long: true,
            ..on_one(
                "apply_constraint",
                "Apply Constraint...",
                "bake visual",
                "Take a constraint off, and let the object stay where it had put it",
                vec![every()],
                |e, a| {
                    let (id, at) = which(e, a)?;
                    free_of(e, &id, a.is("bake_keys"), &|object| {
                        let mut all: Vec<Constraint> = object.constraints().collect();
                        all.remove(at);
                        object.set("constraints", listed(all));
                    })
                },
            )
        },
        Command {
            words: "bake visual transform keys simulation follow",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            ..plain(
                "bake_motion",
                "Bake Motion",
                ("Animation", 5),
                "Turn what constraints and expressions do to what is picked into a key on each frame, and take them away",
                change(|e, a| {
                    for id in a.objects(&e.state)? {
                        free_of(e, &id, true, &|object| {
                            object.set("constraints", Value::Null);
                            let on_place = |path: &str| orrastra_scene::PLACE.contains(&setting_of(path));
                            let left = object.all().map("expr").map(|e| {
                                let left = e.iter().filter(|(path, _)| !on_place(path));
                                left.map(|(p, t)| (p.clone(), t.clone())).collect::<Map>()
                            });
                            if let Some(left) = left {
                                object.set("expr", if left.is_empty() { Value::Null } else { Value::Map(left) });
                            }
                        })?;
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "remove delete constraints",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            ..plain(
                "clear_constraints",
                "Clear Constraints",
                ("Animation", 5),
                "Take all constraints off what is picked",
                change(|e, a| {
                    for id in a.objects(&e.state)? {
                        let mut object = e.object(&id)?;
                        object.set("constraints", Value::Null);
                        e.put_object(&id, object);
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "parent switch hand over pick up let go animate",
            inputs: vec![
                objects(),
                maybe(text(
                    "to",
                    "To",
                    "The parent from here on; the active object when left out",
                )),
            ],
            refuses: |s| (s.picked.len() < 2).then_some("Pick the children first, then the parent"),
            long: true,
            ..plain(
                "parent_from_here",
                "Set Parent from Here",
                ("Animation", 6),
                "Let what is picked go along with the active object from this frame on. Nothing jumps, and before it all stays",
                change(|e, a| {
                    let to = match a.text("to") {
                        "" => e.state.active.clone(),
                        to => Some(to.into()),
                    };
                    let to = to.ok_or_else(|| anyhow!("Which object is the parent?"))?;
                    let all = a.objects(&e.state)?;
                    all.iter()
                        .filter(|id| **id != to)
                        .try_for_each(|id| from_here(e, id, Some(&to)))
                }),
            )
        },
        Command {
            words: "parent drop let go animate unparent",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            ..plain(
                "clear_parent_from_here",
                "Clear Parent from Here",
                ("Animation", 6),
                "Let what is picked go from its parent from this frame on. It stays where it is then",
                change(|e, a| a.objects(&e.state)?.iter().try_for_each(|id| from_here(e, id, None))),
            )
        },
    ]
}

/// The object a command means, and the place of the constraint.
fn which(edit: &Edit, args: &Args) -> Result<(Name, usize)> {
    let id = whose(edit, args)?;
    let all: Vec<Constraint> = edit.bare_object(&id)?.constraints().collect();
    ensure!(!all.is_empty(), "{} has no constraints", edit.label(&id));
    let name = args.text("constraint").trim();
    let at = match name {
        "" => Some(all.len() - 1),
        name => all.iter().position(|c| c.id() == name).or_else(|| {
            let at = name.parse::<usize>().ok()?.checked_sub(1)?;
            (at < all.len()).then_some(at)
        }),
    };
    Ok((
        id.clone(),
        at.ok_or_else(|| anyhow!("{} has no constraint {name}", edit.label(&id)))?,
    ))
}

fn whose(edit: &Edit, args: &Args) -> Result<Name> {
    match args.text("object") {
        "" => edit.state.active.clone().ok_or_else(|| anyhow!("Nothing is picked")),
        id => Ok(id.into()),
    }
}

fn change_all(edit: &mut Edit, args: &Args, change: impl FnOnce(&mut Vec<Constraint>, usize)) -> Result<()> {
    let (id, at) = which(edit, args)?;
    let mut object = edit.object(&id)?;
    let mut all: Vec<Constraint> = object.constraints().collect();
    change(&mut all, at);
    object.set("constraints", listed(all));
    edit.put_object(&id, object);
    Ok(())
}

fn add(edit: &mut Edit, args: &Args) -> Result<()> {
    let id = whose(edit, args)?;
    let kind =
        constraint_kind(args.text("type")).ok_or_else(|| anyhow!("There is no constraint {}", args.text("type")))?;
    let mut object = edit.object(&id)?;
    let mut all: Vec<Constraint> = object.constraints().collect();
    ensure!(
        all.len() < MOST_CONSTRAINTS,
        "One object has {MOST_CONSTRAINTS} constraints at most"
    );
    let target = match args.text("to") {
        "" => edit.state.picked.iter().rev().find(|p| **p != id).cloned(),
        to => Some(super::find_object(&edit.state, &to.into())?),
    };
    let target = target.filter(|_| kind.setting("target").is_some());
    if let Some(target) = &target {
        parents::apart(edit, &id, target, "go by")?;
    }
    // a small number no other constraint of this object has: keys go by it
    let new = (1..)
        .map(|i| format!("c{i}"))
        .find(|new| all.iter().all(|c| c.id() != new))
        .expect("numbers don't end");
    let mut one = Map::default();
    one.set("id", new.as_str().into());
    one.set("type", kind.id.into());
    if let Some(target) = target {
        one.set("target", Value::Text(target));
    }
    let mut one = Constraint(one);
    if kind.id == "child_of" {
        set_inverse(edit, &mut one)?;
    }
    all.push(one);
    object.set("constraints", listed(all));
    edit.put_object(&id, object);
    Ok(())
}

fn set_inverse(edit: &Edit, c: &mut Constraint) -> Result<()> {
    if c.target().is_none() {
        return Ok(());
    }
    let kept = edit.places().inverse(c);
    let kept = kept.ok_or_else(|| anyhow!("The scale of its target is zero"))?;
    c.0.set("inverse", kept.value());
    Ok(())
}

fn inverse(edit: &mut Edit, args: &Args, set: bool) -> Result<()> {
    let (id, at) = which(edit, args)?;
    let mut object = edit.object(&id)?;
    let mut all: Vec<Constraint> = object.constraints().collect();
    ensure!(
        all[at].kind().is_some_and(|k| k.id == "child_of"),
        "Only a Child Of has an inverse"
    );
    match set {
        true => set_inverse(edit, &mut all[at])?,
        false => drop(all[at].0.take("inverse")),
    }
    object.set("constraints", listed(all));
    edit.put_object(&id, object);
    Ok(())
}

/// Changes one setting of a constraint.
pub(super) fn set(edit: &mut Edit, id: &Name, constraint: &str, setting: &str, value: Value) -> Result<()> {
    let mut object = edit.object(id)?;
    let mut all: Vec<Constraint> = object.constraints().collect();
    let one = all.iter_mut().find(|c| c.id() == constraint);
    let one = one.ok_or_else(|| anyhow!("{} has no constraint {constraint}", edit.label(id)))?;
    let kind = one
        .kind()
        .ok_or_else(|| anyhow!("Orrastra doesn't have this kind of constraint"))?;
    let known = kind
        .setting(setting)
        .ok_or_else(|| anyhow!("{} has no setting {setting}", kind.name))?;
    if setting == "target" {
        let name = value.text().unwrap_or_default().trim();
        match name {
            "" => drop(one.0.take("target")),
            name => {
                let target = super::find_object(&edit.state, &name.into())?;
                parents::apart(edit, id, &target, "go by")?;
                one.0.set("target", Value::Text(target));
                if kind.id == "child_of" {
                    set_inverse(edit, one)?; // it stays where it is, as with a new parent
                }
            }
        }
    } else {
        one.0.set(setting, checked(known, value)?);
        if let Some(why) = kind.refuses(one) {
            bail!(why);
        }
    }
    object.set("constraints", listed(all));
    edit.put_object(id, object);
    Ok(())
}

/// Takes from an object what moves it besides its own numbers, and writes where that had put it into them: now, or for each frame
/// of the scene.
fn free_of(edit: &mut Edit, id: &Name, every: bool, less: &dyn Fn(&mut Object)) -> Result<()> {
    let label = edit.label(id);
    let time = edit.time();
    let frames: Vec<f64> = match every {
        true => {
            let [first, last] = edit.state.scene.frames();
            ensure!(last - first <= 100_000.0, "The scene has too many frames for this");
            (0..=(last - first) as usize).map(|i| first + i as f64).collect()
        }
        false => vec![time.frame],
    };
    let stands = |edit: &Edit, frames: &[f64], own: bool| -> Vec<Matrix> {
        let mut places = places(&edit.state.scene, time);
        let one = |frame: &f64| {
            places.go_to(*frame);
            if own {
                places.carried(id)
            } else {
                places.frame(id).unwrap_or(Matrix::NONE)
            }
        };
        frames.iter().map(one).collect()
    };
    let goals = stands(edit, &frames, false);
    let goal_now = edit.frame_of(id);
    let now = edit.object(id)?;
    let mut bare = edit.bare_object(id)?;
    less(&mut bare);
    edit.put_bare_object(id, bare);

    let flat = || anyhow!("{label} or what holds it has a scale of zero, so this can't be done");
    let write = |edit: &Edit, frame: f64, near: &Transform, goal: &Matrix| -> Result<Transform> {
        let held = stands(edit, &[frame], true)[0];
        let to = near.at(&held.back().ok_or_else(flat)?.of(goal)).ok_or_else(flat)?;
        Ok(to)
    };
    if !every {
        let mut object = edit.object(id)?;
        let to = write(edit, time.frame, &now.transform(), &goal_now)?;
        object.set_transform(&to);
        edit.put_object(id, object);
    } else {
        let held = stands(edit, &frames, true);
        let mut near = now.transform();
        let mut all = vec![];
        for (held, goal) in held.iter().zip(&goals) {
            near = near.at(&held.back().ok_or_else(flat)?.of(goal)).ok_or_else(flat)?;
            let mut object = now.clone();
            object.set_transform(&near);
            all.push(object);
        }
        let mut bare = edit.bare_object(id)?;
        let typed = bare.clone();
        let rotation = ["rotation", "rotation_quaternion", "rotation_axis_angle"];
        edit.keys_of(id, &mut bare, &label, |action| {
            for setting in ["location", "scale"].iter().chain(&rotation) {
                let Some(usual) = now.setting(setting) else { continue };
                action.set_channel(setting, None);
                for path in channels_of(setting, usual) {
                    let value = |o: &Object| {
                        o.setting(setting)
                            .and_then(|v| part_of(&path, v))
                            .unwrap_or(Value::Null)
                    };
                    let first = value(&all[0]);
                    let still = all.iter().all(|o| value(o) == first);
                    if still && rotation.contains(setting) && first == value(&typed) {
                        action.set_channel(&path, None);
                        continue; // it shows what is typed: another way of writing the rotation, or none
                    }
                    let frames = if still { &frames[..1] } else { &frames[..] };
                    let keys = frames.iter().zip(&all);
                    let keys = keys.map(|(f, o)| Value::List([(*f).into(), value(o), "linear".into()].into()));
                    let keys = [("keys".into(), Value::List(keys.collect()))];
                    action.set_channel(&path, Some(Value::Map(keys.into_iter().collect())));
                }
            }
            Ok(())
        })?;
        edit.put_bare_object(id, bare);
    }
    if !edit.frame_of(id).same(&goal_now, 1.0) {
        edit.say(format!("{label} moved: what it still has goes by where it stands"));
    }
    Ok(())
}

/// Gives an object another parent, or none, from this frame on.
fn from_here(edit: &mut Edit, id: &Name, parent: Option<&Name>) -> Result<()> {
    let (time, held) = (edit.time(), edit.held(id));
    let mut object = edit.object(id)?;
    let mut stage = Map::default();
    stage.set("frame", time.frame.into());
    let kept = match parent {
        Some(parent) => {
            parents::apart(edit, id, parent, "go along with")?;
            stage.set("parent", Value::Text(parent.clone()));
            let name = edit.label(parent);
            let like = Object::new("", None);
            keep(&like, &edit.leads(parent), &held)
                .ok_or_else(|| anyhow!("{name} can't be a parent while its scale is zero"))?
        }
        None => held,
    };
    if !kept.same(&Matrix::NONE, 1.0) {
        stage.set("parent_inverse", kept.value());
    }
    let from = |v: &Value| match v {
        Value::Map(m) => m.get("frame").and_then(Value::number).unwrap_or_default(),
        _ => 0.0,
    };
    let old = object
        .all()
        .get("parent_later")
        .and_then(Value::list)
        .unwrap_or_default();
    let mut all: Vec<Value> = old
        .iter()
        .filter(|v| (from(v) - time.frame).abs() > 1e-6)
        .cloned()
        .collect();
    all.push(Value::Map(stage));
    all.sort_by(|a, b| from(a).total_cmp(&from(b)));
    object.set("parent_later", Value::List(all.into()));
    edit.put_object(id, object);
    Ok(())
}
