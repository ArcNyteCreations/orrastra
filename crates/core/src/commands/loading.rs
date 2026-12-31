// SPDX-License-Identifier: GPL-3.0-or-later
//! Working in a part of a huge scene: the rest is not loaded into the views, and boxes with names stand for it. All of it stays in
//! the scene, and in everything made of it.

use std::collections::HashSet;

use anyhow::{Result, ensure};
use orrastra_nodes::camera::CAMERA;
use orrastra_nodes::{Data, Want, bounds};
use orrastra_scene::{Name, Object, Scene, Setting, V3, Value};

use super::collections::{members, sub};
use super::{Args, Command, Run, Unseen, collections, maybe, objects, plain, text};
use crate::{Ask, Desk, Edit, State, Urgency};

pub(super) fn list() -> Vec<Command> {
    let one = |id, name, words, help, run| Command {
        words,
        inputs: vec![objects(), collections()],
        refuses: |s| (s.picked.is_empty() && s.collections.is_empty()).then_some("Nothing is picked"),
        long: true,
        unseen: Unseen::Changed,
        ..plain(id, name, ("Object", 6), help, run)
    };
    let boxes = Setting {
        help: "The box around each shape, in its own meters: two points. Null where it is not known".into(),
        ..maybe(text("boxes", "Boxes", ""))
    };
    vec![
        one(
            "load",
            "Load",
            "payload area region memory show",
            "Bring back shapes that were unloaded",
            Run::Change(|e, a| {
                let all = those(&e.state, a)?;
                e.change_objects(&all, |object| {
                    object.unloaded()?;
                    let mut object = object.clone();
                    object.load();
                    Some(object)
                });
                Ok(())
            }),
        ),
        one(
            "unload",
            "Unload",
            "payload area region memory box proxy",
            "Leave shapes out of the views to save memory. A box with the name stands for each; nothing is deleted, and renders and \
             whatever is made of them still have them",
            Run::Outside(|d, s, a| {
                let all = those(s, a)?;
                unload(d, s, all, vec![])
            }),
        ),
        one(
            "load_only",
            "Load Only Selected",
            "payload area region memory isolate work here",
            "Load what is picked and unload all else. To load an area, pick it with a box first",
            Run::Outside(|d, s, a| {
                let stay = those(s, a)?;
                let these: HashSet<&Name> = stay.iter().collect();
                let others = s.scene.objects().iter().map(|(id, _)| id);
                let others = others.filter(|id| !these.contains(id)).cloned().collect();
                unload(d, s, others, stay)
            }),
        ),
        Command {
            menu: None,
            inputs: vec![objects(), boxes, maybe(text("among", "Load", "Those to load"))],
            long: true,
            ..plain(
                "set_unloaded",
                "Unload",
                ("", 0),
                "Unload objects whose boxes are known, and load others, in one step",
                Run::Change(set),
            )
        },
        Command {
            words: "render visibility hidden differ notice check",
            ..plain(
                "compare_with_render",
                "Compare with Render",
                ("Object", 6),
                "Say what is hidden here but in renders, and what is shown here but not in renders",
                Run::Outside(|d, s, _| {
                    d.tell(&differs(&s.scene), false);
                    Ok(())
                }),
            )
        },
    ]
}

/// The objects that are named, with all in the collections that are.
fn those(state: &State, args: &Args) -> Result<Vec<Name>> {
    let args = args.clone().by_id(state)?;
    let (all, sets) = (args.given("objects")?, args.given("collections")?);
    let nothing = all.is_none() && sets.is_none();
    let mut all = all.unwrap_or_else(|| if nothing { state.picked.to_vec() } else { vec![] });
    let sets = sets.unwrap_or_else(|| match nothing && all.is_empty() {
        true => state.collections.to_vec(),
        false => vec![],
    });
    all.extend(members(&state.scene, &sub(&state.scene, &sets)));
    let mut seen = HashSet::new();
    all.retain(|id| seen.insert(id.clone()));
    Ok(all)
}

/// Has the boxes measured beside the window, then asks for the change.
fn unload(desk: &Desk, state: &State, all: Vec<Name>, load: Vec<Name>) -> Result<()> {
    let results = desk.engine().results("view");
    let objects = state.scene.objects();
    let is_camera = |node: &Name| state.scene.nodes().get(node).is_some_and(|n| *n.kind == *CAMERA);
    let has_shape = |o: &Object| o.node().is_some_and(|node| !is_camera(node));
    let goes = |id: &Name| objects.get(id).filter(|o| has_shape(o) && o.unloaded().is_none());
    let one = |id: Name| {
        let node = goes(&id)?.node()?.clone();
        let known = results.all.get(&Want { node, facts: false });
        Some((id, known.and_then(|known| known.data.clone())))
    };
    let all: Vec<_> = all.into_iter().filter_map(one).collect();
    let comes = load
        .iter()
        .any(|id| objects.get(id).is_some_and(|o| o.unloaded().is_some()));
    ensure!(!all.is_empty() || comes, "It is so already");
    let (to, engine) = (desk.clone(), desk.engine().clone());
    let work = move |job: &std::sync::Arc<crate::Job>| {
        let bench = engine.bench(job);
        let around = |data: &std::sync::Arc<[Data]>| -> Result<Option<[V3; 2]>> {
            // what the view shows of it
            let mut shapes = data.iter().filter(|d| matches!(d, Data::Field(_) | Data::Geometry(_)));
            match shapes.next() {
                Some(first) => bounds(first, &bench),
                None => Ok(None),
            }
        };
        let one = |(id, data): (Name, Option<std::sync::Arc<[Data]>>)| {
            let around = data.as_ref().map(around).transpose()?.flatten();
            let around = around.map(|ends| Value::List(ends.map(Value::from).to_vec().into()));
            Ok((Value::Text(id), around.unwrap_or(Value::Null)))
        };
        all.into_iter().map(one).collect::<Result<(Vec<Value>, Vec<Value>)>>()
    };
    let list = |all: Vec<Value>| Value::List(all.into());
    let load = list(load.into_iter().map(Value::Text).collect());
    desk.jobs()
        .start("unload", "Unloading", Urgency::Hand, work, move |made| match made {
            Ok((ids, boxes)) => to.ask(Ask {
                id: "set_unloaded".into(),
                args: [("objects", list(ids)), ("boxes", list(boxes)), ("among", load)]
                    .map(|(name, value)| (name.into(), value))
                    .into_iter()
                    .collect(),
                drag: None,
            }),
            Err(why) => to.tell(&format!("{why:#}"), true),
        });
    Ok(())
}

fn set(edit: &mut Edit, args: &Args) -> Result<()> {
    let (all, load) = (args.objects(&edit.state)?, args.given("among")?.unwrap_or_default());
    let boxes = args.0.get("boxes").and_then(Value::list).unwrap_or_default().to_vec();
    ensure!(
        boxes.is_empty() || boxes.len() == all.len(),
        "Each object takes one box"
    );
    for (i, id) in all.iter().enumerate() {
        let mut object: Object = edit.object(id)?;
        let ends = boxes.get(i).and_then(Value::list);
        let ends: Option<Vec<V3>> = ends.and_then(|ends| ends.iter().map(Value::numbers).collect());
        object.unload(ends.and_then(|ends| ends.try_into().ok()));
        edit.put_object(id, object);
    }
    edit.change_objects(&load, |object| {
        object.unloaded()?;
        let mut object = object.clone();
        object.load();
        Some(object)
    });
    if !all.is_empty() {
        let many = match all.len() {
            1 => edit.label(&all[0]).to_string(),
            many => format!("{many} objects"),
        };
        edit.say(format!(
            "Unloaded: {many}. All of it stays in the scene. Load brings it back"
        ));
    }
    Ok(())
}

/// Says that some of these are not loaded, for what works on them all the same.
pub(super) fn say_unloaded(edit: &mut Edit, all: &[Name]) {
    let objects = edit.state.scene.objects();
    let is = |id: &&Name| objects.get(id).is_some_and(|o| o.unloaded().is_some());
    match all.iter().filter(is).count() {
        0 => {}
        1 => edit.say("1 of them is not loaded".into()),
        many => edit.say(format!("{many} of them are not loaded")),
    }
}

/// What a render shows and the view doesn't, and the other way round, in words.
pub fn differs(scene: &Scene) -> String {
    let (seen, rendered) = (scene.all_shown("view"), scene.all_shown("render"));
    let shapes = || scene.objects().iter().filter(|(_, o)| o.node().is_some());
    let some = |all: Vec<&Name>| {
        let names: Vec<&str> = all.iter().take(3).map(|id| &**scene.label(id)).collect();
        let more = match all.len().saturating_sub(3) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        names.join(", ") + &more
    };
    let differ = |hidden: bool| {
        let these = shapes().filter(|(_, o)| {
            let sees = seen(o) && o.unloaded().is_none();
            sees != rendered(o) && sees != hidden
        });
        these.map(|(id, _)| id).collect::<Vec<_>>()
    };
    let (only_render, only_view) = (differ(true), differ(false));
    let mut said = vec![];
    if !only_render.is_empty() {
        said.push(format!("In renders but not seen here: {}", some(only_render)));
    }
    if !only_view.is_empty() {
        said.push(format!("Seen here but not in renders: {}", some(only_view)));
    }
    match said.is_empty() {
        true => "Renders show the same objects as the view".into(),
        false => said.join(". "),
    }
}
