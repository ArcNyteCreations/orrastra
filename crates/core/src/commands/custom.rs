// SPDX-License-Identifier: GPL-3.0-or-later
//! Values people and add-ons add to objects, nodes and the scene. The scene keeps them whether anybody knows them or not.

use anyhow::{Result, anyhow, ensure};
use orrastra_scene::{Map, Name, Scene, Setting, Value, read_setting};

use super::{Args, Command, Run, maybe, plain, text};
use crate::Edit;
use crate::near::meant;

/// Where they are, and beside them how each is described: a name for people, a unit, the least and the most.
const VALUES: &str = "custom";
const ABOUT: &str = "custom_about";
/// Those of add-ons, by the add-on's id.
const ADDONS: &str = "addons";

pub(super) fn list() -> Vec<Command> {
    let whose = || {
        [
            maybe(text(
                "object",
                "Object",
                "The object it belongs to; the whole scene when left out",
            )),
            maybe(text("node", "Node", "Or the node")),
        ]
    };
    let owner = || {
        maybe(text(
            "owner",
            "Owner",
            "The add-on it belongs to; the person when left out",
        ))
    };
    let name = || text("name", "Name", "What it is called");
    let mut set = whose().to_vec();
    set.extend([
        name(),
        maybe(text("value", "Value", "A number, a text, or anything a scene can hold")),
        maybe(text(
            "about",
            "About",
            "How it is shown: label, help, unit, min, max, choices, as with add-ons",
        )),
        owner(),
    ]);
    let mut remove = whose().to_vec();
    remove.extend([name(), owner()]);
    let mut get = whose().to_vec();
    get.push(owner());
    vec![
        Command {
            words: "property attribute own parameter",
            inputs: set,
            ..plain(
                "set_custom",
                "Set Custom Value...",
                ("Object", 7),
                "Add a value of your own to an object, a node or the scene, or change it",
                Run::Change(set_custom),
            )
        },
        Command {
            words: "property attribute own parameter delete",
            inputs: remove,
            ..plain(
                "remove_custom",
                "Remove Custom Value...",
                ("Object", 7),
                "Take away a value of your own",
                Run::Change(remove_custom),
            )
        },
        Command {
            menu: None,
            inputs: get,
            ..plain(
                "get_custom",
                "Get Custom Values",
                ("", 0),
                "All custom values of an object, a node or the scene, by name",
                Run::Answer(|s, a| Ok(Value::Map(custom(&s.scene, a)))),
            )
        },
    ]
}

/// Everything that is kept with what `args` names.
fn all_of(scene: &Scene, args: &Args) -> Map {
    if let Some(id) = args.0.text("object") {
        return scene.objects().get(id).map(|o| o.all().clone()).unwrap_or_default();
    }
    if let Some(id) = args.0.text("node") {
        return scene.nodes().get(id).map(|n| n.all().clone()).unwrap_or_default();
    }
    let top = [VALUES, ABOUT, ADDONS].into_iter();
    top.filter_map(|n| Some((n.into(), scene.top(n)?.clone()))).collect()
}

/// The person's own values of a record, each with how it is shown.
pub fn custom_values(record: &Map) -> Vec<(Setting, Value)> {
    let about = record.map(ABOUT);
    let all = record.map(VALUES).into_iter().flat_map(Map::iter);
    let one = |(name, value): (&Name, &Value)| {
        let mut how = about.and_then(|a| a.map(name)).cloned().unwrap_or_default();
        if how.get("default").is_none() {
            how.set("default", value.clone());
        }
        if how.text("label").is_none() {
            how.set("label", Value::Text(name.clone()));
        }
        match value {
            Value::Bool(_) => how.set("toggle", true.into()),
            _ if value.number().is_none() && value.list().is_none() => how.set("text", true.into()),
            // three numbers have fields beside each other, anything else is shown as it is written
            Value::List(all) if all.len() == 3 && all.iter().all(|v| v.number().is_some()) => {
                how.set("vector", true.into())
            }
            Value::List(_) => how.set("text", true.into()),
            _ => {}
        }
        Some((read_setting(name, &how)?, value.clone()))
    };
    all.filter_map(one).collect()
}

fn custom(scene: &Scene, args: &Args) -> Map {
    let all = all_of(scene, args);
    let values = match args.0.text("owner") {
        Some(owner) => all.map(ADDONS).and_then(|a| a.map(owner)),
        None => all.map(VALUES),
    };
    values.cloned().unwrap_or_default()
}

/// Puts one of the three records back. An empty one goes.
fn put(edit: &mut Edit, args: &Args, record: &str, to: Map) -> Result<()> {
    if let Some(id) = args.0.text("object") {
        let mut object = edit.object(id)?;
        if to.is_empty() {
            object.take(record);
        } else {
            object.set(record, Value::Map(to));
        }
        edit.put_object(id, object);
    } else if let Some(id) = args.0.text("node") {
        let mut node = edit.node(id)?;
        node.keep(record, (!to.is_empty()).then_some(Value::Map(to)));
        edit.put_node(id, node);
    } else {
        let now = edit.state.scene.top(record).cloned();
        if now.unwrap_or(Value::Map(Map::default())) != Value::Map(to.clone()) {
            edit.bytes += Value::Map(to.clone()).added(None);
            edit.scene().set_top(record, Value::Map(to));
        }
    }
    Ok(())
}

/// The record that has the values, with these in it.
fn with(edit: &Edit, args: &Args, values: Map) -> (&'static str, Map) {
    let Some(owner) = args.0.text("owner") else {
        return (VALUES, values);
    };
    let mut addons = all_of(&edit.state.scene, args).map(ADDONS).cloned().unwrap_or_default();
    if values.is_empty() {
        addons.take(owner);
    } else {
        addons.set(owner, Value::Map(values));
    }
    (ADDONS, addons)
}

fn set_custom(edit: &mut Edit, args: &Args) -> Result<()> {
    let name: Name = args.text("name").trim().into();
    ensure!(
        !name.is_empty() && name.chars().count() <= 64,
        "Its name has 1 to 64 letters"
    );
    let mut about = all_of(&edit.state.scene, args).map(ABOUT).cloned().unwrap_or_default();
    let mut value = args.0.get("value").cloned().unwrap_or(Value::Null);
    let person = args.0.text("owner").is_none();
    if let Some(how) = args.0.get("about").filter(|v| **v != Value::Null) {
        ensure!(person, "The value of an add-on is not shown, so it has no description");
        let Value::Map(how) = how else {
            return Err(anyhow!("About is written as {{\"min\": 0, \"max\": 1}}"));
        };
        about.set(&name, Value::Map(how.clone()));
    }
    if let Some(how) = about.map(&name).filter(|_| person) {
        let mut how = how.clone();
        if how.get("default").is_none() {
            how.set("default", value.clone());
        }
        let known = read_setting(&name, &how).ok_or_else(|| anyhow!("That is no description of a value"))?;
        value = crate::edit::checked(&known, value)?;
    }
    if person {
        put(edit, args, ABOUT, about)?;
    }
    let mut values = custom(&edit.state.scene, args);
    values.set(&name, value);
    let (record, to) = with(edit, args, values);
    put(edit, args, record, to)
}

fn remove_custom(edit: &mut Edit, args: &Args) -> Result<()> {
    let name = args.text("name");
    let mut values = custom(&edit.state.scene, args);
    if values.take(name).is_none() {
        let have = meant(name, values.iter().map(|(n, _)| &**n));
        return Err(anyhow!("There is no custom value {name}{have}"));
    }
    let (record, to) = with(edit, args, values);
    put(edit, args, record, to)?;
    let mut about = all_of(&edit.state.scene, args).map(ABOUT).cloned().unwrap_or_default();
    if args.0.text("owner").is_none() && about.take(name).is_some() {
        put(edit, args, ABOUT, about)?;
    }
    Ok(())
}
