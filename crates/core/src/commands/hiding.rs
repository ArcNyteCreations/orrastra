// SPDX-License-Identifier: GPL-3.0-or-later
//! What is seen, picked and rendered: the switches of objects and collections.

use std::collections::HashSet;

use anyhow::{Result, bail, ensure};
use orrastra_nodes::Time;
use orrastra_scene::{Collection, Kind, Name, Object, Range, Setting, Value};

use super::collections::{label_of, sub, tops};
use super::objects::with_children;
use super::{ALWAYS, Args, Command, PICKED, Run, Unseen, Where, collections, objects, one_of, plain, switch, text};
use crate::{Edit, State};

/// The switches of objects; collections have "include" too.
const SWITCHES: [&str; 5] = ["view", "viewport", "render", "selectable", "include"];

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    let number = || Setting {
        kind: Kind::Number(Range {
            min: 1.0,
            max: 10.0,
            usual: None,
            step: 1.0,
            decimals: 0,
            whole: true,
        }),
        default: 1.into(),
        ..text("number", "Number", "Which one, counted from the top of the scene list")
    };
    let some: fn(&State) -> Option<&'static str> = |s| {
        let none = s.scene.collections().is_empty();
        none.then_some("The scene has no collections")
    };
    vec![
        Command {
            keys: &["H"],
            at: Where::View,
            words: "invisible",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            ..plain(
                "hide",
                "Hide",
                ("Object", 5),
                "Hide what is picked in the view",
                change(|e, a| {
                    let all = a.objects(&e.state)?;
                    hide(e, &all)
                }),
            )
        },
        Command {
            keys: &["Shift+H"],
            at: Where::View,
            words: "invisible only isolate",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            ..plain(
                "hide_others",
                "Hide Unselected",
                ("Object", 5),
                "Hide everything but what is picked",
                change(|e, a| {
                    let stay: HashSet<Name> = a.objects(&e.state)?.into_iter().collect();
                    let all = shown(&e.state, |id, _| !stay.contains(id));
                    hide(e, &all)
                }),
            )
        },
        Command {
            keys: &["Alt+H"],
            words: "unhide visible",
            long: true,
            ..plain(
                "show_all",
                "Show All",
                ("Object", 5),
                "Show and pick everything that was hidden with H",
                change(show_all),
            )
        },
        Command {
            words: "eye visible",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            unseen: Unseen::Changed,
            ..plain(
                "toggle_view",
                "Show in View",
                ("Object", 5),
                "Show or hide in the view",
                change(|e, a| turn(e, a, "view")),
            )
        },
        Command {
            words: "camera visible",
            inputs: vec![objects()],
            refuses: PICKED,
            long: true,
            unseen: Unseen::Changed,
            ..plain(
                "toggle_render",
                "Show in Renders",
                ("Object", 5),
                "Show or hide in final renders",
                change(|e, a| turn(e, a, "render")),
            )
        },
        Command {
            words: "eye viewport render selectable lock exclude visible",
            inputs: vec![
                objects(),
                collections(),
                one_of("switch", "Switch", "What to switch", &SWITCHES),
                switch("on", "On", "On or off"),
                switch(
                    "children",
                    "With Children",
                    "Also all that is in it or goes along with it",
                ),
            ],
            refuses: |s| (s.picked.is_empty() && s.collections.is_empty()).then_some("Nothing is picked"),
            long: true,
            unseen: Unseen::Changed,
            ..plain(
                "set_switch",
                "Set a Switch...",
                ("Object", 5),
                "Show, hide, lock or leave out objects and collections",
                change(set_switch),
            )
        },
        Command {
            words: "only solo collection",
            inputs: vec![
                text("collection", "Collection", "Its name or id"),
                one_of(
                    "switch",
                    "Switch",
                    "Where the others go",
                    &["view", "viewport", "render"],
                ),
            ],
            refuses: some,
            long: true,
            ..plain(
                "isolate_collection",
                "Isolate Collection...",
                ("Collection", 2),
                "Hide all other collections. The same again brings back what was there before",
                change(isolate),
            )
        },
        Command {
            keys: &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
            at: Where::View,
            words: "layer number",
            inputs: vec![number()],
            refuses: some,
            long: true,
            ..plain(
                "show_only_collection",
                "Show Only Collection...",
                ("Collection", 2),
                "Show the first collection of the scene, the second and so on, and hide the others",
                change(|e, a| nth(e, a, false)),
            )
        },
        Command {
            keys: &[
                "Shift+1", "Shift+2", "Shift+3", "Shift+4", "Shift+5", "Shift+6", "Shift+7", "Shift+8", "Shift+9",
                "Shift+0",
            ],
            at: Where::View,
            words: "layer number add too",
            inputs: vec![number()],
            refuses: some,
            long: true,
            ..plain(
                "show_collection_too",
                "Show or Hide Collection...",
                ("Collection", 2),
                "Show or hide the first collection of the scene, the second and so on, beside the others",
                change(|e, a| nth(e, a, true)),
            )
        },
        Command {
            menu: None,
            refuses: ALWAYS,
            inputs: vec![text("object", "Object", "Its name or id")],
            ..plain(
                "why_hidden",
                "Why Hidden",
                ("", 0),
                "Why an object can't be seen in the view, in words. An empty list when nothing hides it",
                Run::Answer(|s, a| {
                    let id = super::find_object(s, &a.text("object").into())?;
                    let first = Time::first(&s.scene);
                    let time = Time {
                        frame: a.frame().unwrap_or(first.frame),
                        ..first
                    };
                    let all = crate::hidden_by(&s.scene, time, &id).into_iter();
                    Ok(Value::List(all.map(|h| h.to_string().as_str().into()).collect()))
                }),
            )
        },
    ]
}

/// What undo calls it when a switch is set.
pub(crate) fn switched(args: &Args) -> &'static str {
    match (args.text("switch"), args.is("on")) {
        ("view", true) => "Show",
        ("view", false) => "Hide",
        ("viewport", true) => "Enable in Viewports",
        ("viewport", false) => "Disable in Viewports",
        ("render", true) => "Show in Renders",
        ("render", false) => "Hide in Renders",
        ("selectable", true) => "Make Selectable",
        ("selectable", false) => "Make Unselectable",
        (_, true) => "Include",
        (_, false) => "Exclude",
    }
}

/// The objects that can be seen in the view and are so.
fn shown(state: &State, so: impl Fn(&Name, &Object) -> bool) -> Vec<Name> {
    let all = state.scene.objects().iter();
    let shows = state.scene.all_shown("view");
    let all = all.filter(|(id, o)| shows(o) && so(id, o));
    all.map(|(id, _)| id.clone()).collect()
}

/// What is hidden is no longer picked, so that no tool in the view changes it unseen.
fn hide(edit: &mut Edit, all: &[Name]) -> Result<()> {
    edit.switch_objects(all, "view", false);
    let state = &edit.state;
    let stays = |id: &&Name| state.scene.objects().get(id).is_some_and(|o| edit.is_on(id, o, "view"));
    if !state.picked.iter().chain(&state.active).all(|p| stays(&p)) {
        let left: Vec<Name> = state.picked.iter().filter(stays).cloned().collect();
        let active = state.active.clone().filter(|a| stays(&a));
        edit.pick(left);
        if active.is_some() {
            super::select::make_active(edit, active);
        }
    }
    Ok(())
}

fn show_all(edit: &mut Edit, _: &Args) -> Result<()> {
    let all = edit.state.scene.objects().iter();
    let hidden: Vec<Name> = all
        .filter(|(id, o)| !edit.is_on(id, o, "view"))
        .map(|(id, _)| id.clone())
        .collect();
    edit.switch_objects(&hidden, "view", true);
    let scene = &edit.state.scene;
    let (shows, selectable) = (scene.all_shown("view"), scene.all_shown("selectable"));
    let (mut new, mut still) = (vec![], 0);
    let mut was = hidden.iter().peekable(); // both are ordered by name
    for (id, object) in scene.objects().iter() {
        let turned = was.next_if(|w| *w == id).is_some();
        if !shows(object) {
            still += 1;
        } else if turned && selectable(object) {
            new.push(id.clone());
        }
    }
    drop((shows, selectable));
    if !new.is_empty() {
        edit.pick(new);
    }
    if still > 0 {
        let what = if still == 1 {
            "1 object stays"
        } else {
            &format!("{still} objects stay")
        };
        edit.say(format!("{what} hidden: disabled, or in a collection that is"));
    }
    Ok(())
}

/// Turns the eye of objects on or off, each the other way.
fn turn(edit: &mut Edit, args: &Args, eye: &str) -> Result<()> {
    let is_on = |id: &Name| {
        edit.state
            .scene
            .objects()
            .get(id)
            .is_some_and(|o| edit.is_on(id, o, eye))
    };
    let (on, off): (Vec<Name>, Vec<Name>) = args.objects(&edit.state)?.into_iter().partition(is_on);
    edit.switch_objects(&on, eye, false);
    edit.switch_objects(&off, eye, true);
    Ok(())
}

fn set_switch(edit: &mut Edit, args: &Args) -> Result<()> {
    let (name, on) = (args.text("switch"), args.is("on"));
    let mut sets = args.given("collections")?.unwrap_or_default();
    let mut all = match args.given("objects")? {
        Some(all) => all,
        None if args.given("collections")?.is_none() => edit.state.picked.to_vec(),
        None => vec![],
    };
    if args.is("children") {
        sets = sub(&edit.state.scene, &sets);
        all.extend(super::collections::members(&edit.state.scene, &sets));
        all = with_children(&edit.state.scene, &all);
        let mut seen = HashSet::new();
        all.retain(|id| seen.insert(id.clone()));
    }
    if name == "include" {
        ensure!(!sets.is_empty(), "Only collections can be excluded");
        all.clear();
    }
    for id in &sets {
        let mut one = edit.collection(id)?;
        one.switch(name, on);
        edit.put_collection(id, one);
    }
    edit.switch_objects(&all, name, on);
    Ok(())
}

/// Which collections have to be off for one to stand alone: all but those it is in and those in it.
fn others(edit: &Edit, id: &Name) -> Vec<(Name, bool)> {
    let scene = &edit.state.scene;
    let within: HashSet<Name> = sub(scene, std::slice::from_ref(id)).into_iter().skip(1).collect();
    let line: HashSet<&Name> = scene.collection_line(id).map(|(id, _)| id).collect();
    let all = scene.collections().iter().filter(|(c, _)| !within.contains(*c));
    all.map(|(c, _)| (c.clone(), line.contains(c))).collect()
}

/// What it switched is written down with the collection that stands alone, so the way back works after saving too.
fn isolate(edit: &mut Edit, args: &Args) -> Result<()> {
    let (id, switch) = (Name::from(args.text("collection")), args.text("switch"));
    ensure!(!id.is_empty(), "Which collection?");
    let mut one = edit.collection(&id)?;
    let all = others(edit, &id);
    let is_right = |(c, on): &&(Name, bool)| edit.collection(c).is_ok_and(|c| c.is(switch) == *on);
    let wrong: HashSet<Name> = all.iter().filter(|c| !is_right(c)).map(|(c, _)| c.clone()).collect();
    let note = format!("isolated_{switch}");
    let noted = one.all().get(&note).and_then(Value::list).unwrap_or_default();
    let noted: HashSet<Name> = noted.iter().filter_map(|c| Some(c.text()?.into())).collect();
    // still as it was left then: what is on beside it came later
    let goes_on = !noted.is_empty() && !wrong.iter().any(|c| noted.contains(c));
    if wrong.is_empty() && !goes_on {
        edit.say(format!("Nothing else is on beside {}", label_of(edit, &id)));
        return Ok(());
    }
    let back = wrong.is_empty();
    let switched = |c: &Name| wrong.contains(c) || goes_on && noted.contains(c);
    let switched: Vec<_> = all.iter().filter(|(c, _)| switched(c)).cloned().collect();
    let list = switched.iter().map(|(c, _)| Value::Text(c.clone())).collect();
    one.set(&note, if back { Value::Null } else { Value::List(list) });
    edit.put_collection(&id, one);
    for (c, on) in &switched {
        flip(edit, c, |one| one.switch(switch, *on != back))?;
    }
    Ok(())
}

fn flip(edit: &mut Edit, id: &Name, how: impl Fn(&mut Collection)) -> Result<()> {
    let mut one = edit.collection(id)?;
    how(&mut one);
    edit.put_collection(id, one);
    Ok(())
}

fn nth(edit: &mut Edit, args: &Args, too: bool) -> Result<()> {
    let number = args.0.get("number").and_then(Value::number).unwrap_or(1.0) as usize;
    let all = tops(&edit.state.scene);
    let Some(id) = all.get(number.wrapping_sub(1)).cloned() else {
        return Ok(()); // there are fewer
    };
    if too {
        let on = edit.collection(&id)?.is("view");
        flip(edit, &id, |one| one.switch("view", !on))?;
        edit.say(format!(
            "{} is {}",
            label_of(edit, &id),
            if on { "hidden" } else { "shown" }
        ));
        return Ok(());
    }
    for c in &all {
        flip(edit, c, |one| one.switch("view", *c == id))?;
    }
    if edit.collection(&id).is_ok_and(|c| !c.lets("view")) {
        bail!("{} is disabled or excluded, so it can't be shown", label_of(edit, &id));
    }
    edit.say(format!("Only {} is shown", label_of(edit, &id)));
    Ok(())
}
