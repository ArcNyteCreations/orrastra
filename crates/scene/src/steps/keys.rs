// SPDX-License-Identifier: GPL-3.0-or-later
//! From form 1 to 2: keys go from the nodes and objects into actions.
//!
//! Before, a node or an object had `anim`, its keys by channel, and `curves`, what those channels do besides: before the first key
//! and after the last, and modifiers. The keys of constraints were in the scene's own `anim`, as `constraint:<object>/<id>.<setting>`,
//! with layers. An expression stays where it is, in `expr`.

use std::collections::HashSet;

use crate::{Map, Name, Value};

const CONSTRAINT: &str = "constraint:";

pub(super) fn from_1(mut top: Map) -> Map {
    let Some(mut graph) = top.map("graph").cloned() else {
        return top;
    };
    if let Some(assets) = graph.map("assets") {
        // each version is written like a scene, with a graph of its own
        let one = |(version, asset): (&Name, &Value)| match asset {
            Value::Map(asset) => (version.clone(), Value::Map(from_1(asset.clone()))),
            other => (version.clone(), other.clone()),
        };
        let assets = assets.iter().map(|(id, versions)| match versions {
            Value::Map(versions) => (id.clone(), Value::Map(versions.iter().map(one).collect())),
            other => (id.clone(), other.clone()),
        });
        let assets = Value::Map(assets.collect());
        graph.set("assets", assets);
        top.set("graph", Value::Map(graph.clone()));
    }
    let mut actions: Vec<(Name, Map)> = vec![];
    let mut taken = HashSet::new();
    let mut scene_keys = top.map("anim").cloned();
    for part in ["nodes", "objects"] {
        let Some(all) = graph.map(part) else { continue };
        let mut changed = false;
        let new = all.iter().map(|(id, thing)| {
            let same = (id.clone(), thing.clone());
            let Value::Map(all) = thing else { return same };
            let mut channels = own_channels(all);
            let mut layers = vec![];
            if part == "objects"
                && let Some(keys) = &mut scene_keys
            {
                (channels, layers) = with_constraints(keys, id, channels);
            }
            if all.get("anim").is_none() && all.get("curves").is_none() && channels.is_empty() && layers.is_empty() {
                return same;
            }
            changed = true;
            let mut all = all.clone();
            all.take("anim");
            all.take("curves");
            if !channels.is_empty() || !layers.is_empty() {
                let mut name = id.to_string();
                while !taken.insert(name.clone()) {
                    name.push('_');
                }
                let mut action = Map::default();
                action.set(
                    "label",
                    all.get("label").cloned().unwrap_or_else(|| Value::Text(id.clone())),
                );
                action.set("channels", Value::Map(channels.into_iter().collect()));
                if !layers.is_empty() {
                    action.set("layers", Value::List(layers.into()));
                }
                all.set("action", (*name).into());
                actions.push((name.into(), action));
            }
            (id.clone(), Value::Map(all))
        });
        let new: Map = new.collect();
        if changed {
            graph.set(part, Value::Map(new));
        }
    }
    if actions.is_empty() {
        return top;
    }
    if let Some(keys) = scene_keys {
        leave(&mut top, keys);
    }
    let actions = actions.into_iter().map(|(id, action)| (id, Value::Map(action)));
    graph.set("actions", Value::Map(actions.collect()));
    top.set("graph", Value::Map(graph));
    top
}

/// Puts back what is left of the scene's own keys.
pub(super) fn leave(top: &mut Map, keys: Map) {
    let empty = |keys: &Map| keys.map("channels").is_none_or(Map::is_empty);
    let layers = keys.get("layers").and_then(Value::list).unwrap_or_default();
    if empty(&keys) && layers.iter().all(|l| matches!(l, Value::Map(l) if empty(l))) {
        top.take("anim");
    } else {
        top.set("anim", Value::Map(keys));
    }
}

/// The keys of a node or an object, each with what else its channel does.
fn own_channels(all: &Map) -> Vec<(Name, Value)> {
    let mut channels: Vec<(Name, Value)> = vec![];
    let more = all.map("curves");
    for (path, keys) in all.map("anim").into_iter().flat_map(|a| a.iter()) {
        let channel = match more.and_then(|m| m.map(path)) {
            Some(more) => {
                let mut channel: Map = [("keys".into(), keys.clone())].into_iter().collect();
                more.iter().for_each(|(name, value)| channel.set(name, value.clone()));
                Value::Map(channel)
            }
            None => keys.clone(),
        };
        channels.push((path.clone(), channel));
    }
    for (path, more) in more.into_iter().flat_map(|m| m.iter()) {
        if !channels.iter().any(|(p, _)| p == path) {
            channels.push((path.clone(), more.clone())); // modifiers on what was typed, or on an expression
        }
    }
    channels
}

/// Takes the keys of an object's constraints out of the scene's.
pub(super) fn with_constraints(
    keys: &mut Map,
    id: &str,
    mut channels: Vec<(Name, Value)>,
) -> (Vec<(Name, Value)>, Vec<Value>) {
    let head = format!("{CONSTRAINT}{id}/");
    let mine = |from: &mut Map| -> Vec<(Name, Value)> {
        let Some(all) = from.map("channels").cloned() else {
            return vec![];
        };
        let (mine, rest): (Vec<_>, Vec<_>) = all
            .iter()
            .map(|(path, channel)| (path.clone(), channel.clone()))
            .partition(|(path, _)| path.starts_with(&head));
        if !mine.is_empty() {
            from.set("channels", Value::Map(rest.into_iter().collect()));
        }
        let path = |path: &Name| format!("constraints.{}", &path[head.len()..]).into();
        mine.into_iter().map(|(p, channel)| (path(&p), channel)).collect()
    };
    channels.extend(mine(keys));
    let mut layers = vec![];
    if let Some(all) = keys.get("layers").and_then(Value::list) {
        let mut all = all.to_vec();
        for layer in &mut all {
            let Value::Map(layer) = layer else { continue };
            let mine = mine(layer);
            if mine.is_empty() {
                continue;
            }
            // without keys under it a layer lay on nothing, now it lies on what was typed
            for (path, _) in &mine {
                if !channels.iter().any(|(p, _)| p == path) {
                    let none: Value = Value::List([0.into(), 0.0.into(), "constant".into()].into());
                    channels.push((path.clone(), Value::List([none].into())));
                }
            }
            let mut own = layer.clone();
            own.set("channels", Value::Map(mine.into_iter().collect()));
            if let Some(name) = own.take("name") {
                own.set("label", name);
            }
            layers.push(Value::Map(own));
        }
        if !layers.is_empty() {
            keys.set("layers", Value::List(all.into()));
        }
    }
    (channels, layers)
}
