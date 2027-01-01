// SPDX-License-Identifier: GPL-3.0-or-later
//! From form 3 to 4: the lamps of the old app become lights, objects that show a node each.
//!
//! Before, they stood in a list of their own, `lighting.lights`, and what they hang on among the small settings of no object. The
//! whole entry stays with its object, under `from`: some of what it says has no setting here yet, and groups of lamps go by its name.

use std::collections::{HashMap, HashSet};

use super::keys::{leave, with_constraints};
use super::old_app::{entries, facing, with_props};
use crate::matrix::{Matrix, Order, Rotation, STILL, neat, turned};
use crate::{Map, Name, Object, V3, Value};

pub(super) fn from_3(mut top: Map) -> Map {
    let Some(lighting) = top.map("lighting").filter(|l| l.get("lights").is_some()) else {
        return top;
    };
    let mut lighting = lighting.clone();
    let rows = match lighting.take("lights") {
        Some(Value::List(rows)) => rows.to_vec(),
        Some(other) => vec![other],
        None => vec![],
    };
    let mut graph = top.map("graph").cloned().unwrap_or_default();
    let mut nodes = graph.map("nodes").cloned().unwrap_or_default();
    let objects = graph.map("objects").cloned().unwrap_or_default();
    let mut props = entries(graph.map("props"));
    let mut actions = graph.map("actions").cloned().unwrap_or_default();
    let mut scene_keys = top.map("anim").cloned();
    let touched = [top.get("graph"), top.get("anim")]
        .into_iter()
        .flatten()
        .any(names_usual);
    let is_usual = rows.len() == 1 && is_usual(&rows[0]) && !touched;
    let mut taken: HashSet<Name> = nodes.iter().chain(objects.iter()).map(|(id, _)| id.clone()).collect();

    let (mut made, mut left) = (vec![], vec![]);
    let mut ids: HashMap<Name, Name> = HashMap::new();
    let mut rolled: HashMap<Name, f64> = HashMap::new();
    for row in rows.into_iter().filter(|_| !is_usual) {
        let Some((lamp, kind)) = row.map().and_then(|l| Some((l, kind_of(l)?))) else {
            left.push(row); // nobody knows what it is, so it stays where it is
            continue;
        };
        let name = lamp.text("name").map_or("", |n| n);
        let was: Name = format!("light:{name}").into();
        let id = free(&was, &taken);
        taken.insert(id.clone());
        let hangs = props.iter().position(|(n, _)| *n == was).map(|i| props.remove(i).1);
        let mut record = Map::default();
        record.set("node", Value::Text(id.clone()));
        let label = if name.is_empty() { "Light" } else { name };
        record.set("label", label.into());
        let mut object = with_props(&id, record, &hangs.unwrap_or_default());
        // the step to form 2 gave these to objects only, and a lamp was none
        if let Some(keys) = scene_keys.as_mut().filter(|_| !ids.contains_key(&was)) {
            let (channels, layers) = with_constraints(keys, &was, vec![]);
            if !channels.is_empty() {
                let mut action = Map::default();
                action.set("label", label.into());
                action.set("channels", Value::Map(channels.into_iter().collect()));
                if !layers.is_empty() {
                    action.set("layers", Value::List(layers.into()));
                }
                let mut name = id.to_string();
                while actions.get(&name).is_some() {
                    name.push('_');
                }
                object.set("action", (*name).into());
                actions.set(&name, Value::Map(action));
            }
        }
        let roll = number(lamp, "roll", 0.0);
        place(&mut object, lamp, roll);
        let gives_none = is(lamp, "portal", false) && kind == "area"; // the old app used it only to find the sky
        if !is(lamp, "enabled", true) || gives_none {
            object.set("view", false.into());
            object.set("render", false.into());
        }
        object.set(
            "from",
            Value::Map([("light".into(), row.clone())].into_iter().collect()),
        );
        nodes.set(&id, node(lamp, kind));
        if roll != 0.0 {
            rolled.insert(id.clone(), roll);
        }
        ids.entry(was).or_insert_with(|| id.clone());
        made.push((id, object));
    }

    if !made.is_empty() {
        let made = made.into_iter().map(|(id, o)| (id, Value::Map(o.all().clone())));
        let all = objects.iter().map(|(id, o)| (id.clone(), o.clone())).chain(made);
        let all: Map = all.map(|(id, o)| (id, hung(&o, &ids, &rolled))).collect();
        let nodes = nodes.iter().map(|(id, node)| (id.clone(), told(node, &ids)));
        graph.set("nodes", Value::Map(nodes.collect()));
        if !actions.is_empty() {
            graph.set("actions", Value::Map(actions));
        }
        graph.set("objects", Value::Map(all));
        let props: Map = props
            .into_iter()
            .map(|(id, p)| (id, hung(&Value::Map(p), &ids, &rolled)))
            .collect();
        if props.is_empty() {
            graph.take("props");
        } else {
            graph.set("props", Value::Map(props));
        }
        top.set("graph", Value::Map(graph));
        if let Some(keys) = scene_keys {
            leave(&mut top, keys);
        }
    }
    if !left.is_empty() {
        lighting.set("lights", Value::List(left.into()));
    }
    top.set("lighting", Value::Map(lighting));
    top
}

/// Whether something is said of the sun of `is_usual` besides its entry, or something hangs on it.
fn names_usual(value: &Value) -> bool {
    match value {
        Value::Text(t) => &**t == "light:key",
        Value::List(l) => l.iter().any(names_usual),
        Value::Map(m) => m.iter().any(|(name, v)| {
            let said = &**name == "light:key" && v.map().is_none_or(|v| !v.is_empty());
            said || name.starts_with("constraint:light:key/") || names_usual(v)
        }),
        _ => false,
    }
}

/// The sun that every scene of the old app began with. Here a scene without a light of its own has the sun of the program.
fn is_usual(lamp: &Value) -> bool {
    const USUAL: &str = r#"{"name": "key", "kind": "sun", "color": [1, 0.9531249999999999, 0.890625], "power": 3.2,
        "position": [0, 0, 3], "direction": [-0.45, 0.55, -0.7], "size": 2, "spot_angle": 45, "spot_blend": 0.15, "size_y": 0,
        "shape": "square", "spread": 180, "temperature": 6500, "use_temperature": false, "exposure": 0, "normalize": true,
        "cast_shadow": true, "camera": true, "volume": 1, "lightgroup": "", "enabled": true}"#;
    let usual = Value::read(USUAL).expect("it is written above");
    let (Some(lamp), Some(usual)) = (lamp.map(), usual.map()) else {
        return false;
    };
    let same = |a: &Value, b: &Value| a == b || a.number().is_some() && a.number() == b.number();
    lamp.iter().len() == usual.iter().len()
        && usual.iter().all(|(name, usual)| {
            lamp.get(name).is_some_and(|said| match (said.list(), usual.list()) {
                (Some(a), Some(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
                _ => same(said, usual),
            })
        })
}

fn kind_of(lamp: &Map) -> Option<&'static str> {
    let kind = lamp.text("kind").map_or("point", |k| k);
    ["point", "sun", "spot", "area"].into_iter().find(|k| *k == kind)
}

/// An id that says the same in every opening, for a scene that is linked is turned again each time. `/` and `.` mean something in
/// one.
fn free(name: &str, taken: &HashSet<Name>) -> Name {
    let plain = name.replace(['/', '.'], "_");
    let more = (2..).map(|n| format!("{plain}_{n}"));
    let mut all = std::iter::once(plain.clone()).chain(more).map(Name::from);
    all.find(|id| !taken.contains(id)).expect("there is always another")
}

fn number(lamp: &Map, name: &str, usual: f64) -> f64 {
    let said = lamp.get(name).and_then(Value::number);
    said.filter(|n| n.is_finite()).unwrap_or(usual)
}

fn is(lamp: &Map, name: &str, usual: bool) -> bool {
    match lamp.get(name) {
        Some(Value::Bool(said)) => *said,
        _ => usual,
    }
}

fn place(object: &mut Object, lamp: &Map, roll: f64) {
    let three = |name, usual: V3| lamp.get(name).and_then(Value::numbers).unwrap_or(usual);
    let turn = facing(three("direction", [0.0, 0.0, -1.0]));
    let turn = Matrix { turn, at: [0.0; 3] }.of(&about_z(roll)).turn;
    let mut now = object.transform();
    now.location = three("position", [0.0, 0.0, 3.0]).map(neat);
    now.rotation = Rotation::Euler(Order::XYZ, [0.0; 3]).with(&turn);
    object.set_transform(&now);
}

fn about_z(degrees: f64) -> Matrix {
    let turn = if degrees == 0.0 {
        STILL
    } else {
        turned([0.0, 0.0, degrees])
    };
    Matrix { turn, at: [0.0; 3] }
}

/// With all that its kind uses. What the old app let be larger or smaller than a light can be here goes to the nearest one.
fn node(lamp: &Map, kind: &str) -> Value {
    let mut all: Vec<(Name, Value)> = vec![("kind".into(), kind.into())];
    let mut put = |name: &str, value: Value| all.push((name.into(), value));
    let within = |name, usual, low: f64, high: f64| Value::from(number(lamp, name, usual).clamp(low, high));
    let color: V3 = lamp.get("color").and_then(Value::numbers).unwrap_or([1.0; 3]);
    put("color", color.map(|c| c.clamp(0.0, 1e6)).into());
    put("use_temperature", is(lamp, "use_temperature", false).into());
    put("temperature", within("temperature", 6500.0, 800.0, 20_000.0));
    put("exposure", within("exposure", 0.0, -64.0, 64.0));
    put("normalize", is(lamp, "normalize", true).into());
    match kind {
        "sun" => {
            put("strength", within("power", 1000.0, 0.0, 1e12));
            put("angle", within("size", 0.25, 0.0, 180.0));
        }
        "area" => {
            put("power", within("power", 1000.0, 0.0, 1e15));
            let shape = lamp.text("shape").map_or("square", |s| s);
            let shape = ["rectangle", "disk", "ellipse"].into_iter().find(|s| *s == shape);
            put("shape", shape.unwrap_or("square").into());
            put("size", within("size", 0.25, 0.0, 1e6));
            if matches!(shape, Some("rectangle" | "ellipse")) {
                // without a height of its own it is as high as it is wide
                let high = if number(lamp, "size_y", 0.0) > 0.0 {
                    "size_y"
                } else {
                    "size"
                };
                put("size_y", within(high, 0.25, 0.0, 1e6));
            }
            put("spread", within("spread", 180.0, 1.0, 180.0));
        }
        _ => {
            put("power", within("power", 1000.0, 0.0, 1e15));
            put("radius", within("size", 0.25, 0.0, 1e6));
            if kind == "spot" {
                put("spot_angle", within("spot_angle", 45.0, 1.0, 180.0));
                put("spot_blend", within("spot_blend", 0.15, 0.0, 1.0));
            }
        }
    }
    let node = [
        ("type", "light".into()),
        ("version", Value::Int(1)),
        ("params", Value::Map(all.into_iter().collect())),
    ];
    Value::Map(node.into_iter().map(|(n, v)| (n.into(), v)).collect())
}

/// A node, where the lamps its settings name are objects now.
fn told(node: &Value, ids: &HashMap<Name, Name>) -> Value {
    let (Some(all), Some(settings)) = (node.map(), node.map().and_then(|n| n.get("params"))) else {
        return node.clone();
    };
    let mut all = all.clone();
    all.set("params", renamed(settings, ids));
    Value::Map(all)
}

fn renamed(value: &Value, ids: &HashMap<Name, Name>) -> Value {
    match value {
        Value::Text(t) => ids.get(t).map_or_else(|| value.clone(), |id| Value::Text(id.clone())),
        Value::List(l) => Value::List(l.iter().map(|v| renamed(v, ids)).collect()),
        Value::Map(m) => Value::Map(m.iter().map(|(n, v)| (n.clone(), renamed(v, ids))).collect()),
        other => other.clone(),
    }
}

/// What an object says, where the lamps it names are objects now. What hangs on one stays where it is: the old app left out of it
/// how the lamp is turned about its own beam.
fn hung(object: &Value, ids: &HashMap<Name, Name>, rolled: &HashMap<Name, f64>) -> Value {
    let one = |all: &Map| {
        let mut all = all.clone();
        let Some(id) = all.text("parent").and_then(|p| ids.get(p)) else {
            return all;
        };
        all.set("parent", Value::Text(id.clone()));
        all.take("parent_was");
        let takes = all.get("parent_takes").and_then(Value::list);
        let turns_along = takes.and_then(|t| t.get(1)) != Some(&Value::Bool(false));
        if let Some(roll) = rolled.get(id).filter(|_| turns_along) {
            let kept = all.get("parent_inverse").and_then(Matrix::read).unwrap_or(Matrix::NONE);
            all.set("parent_inverse", about_z(-roll).of(&kept).value());
        }
        all
    };
    let Some(was) = object.map() else { return object.clone() };
    let mut new = one(was);
    if let Some(later) = was.get("parent_later").and_then(Value::list) {
        let later = later
            .iter()
            .map(|v| v.map().map_or_else(|| v.clone(), |m| Value::Map(one(m))));
        new.set("parent_later", Value::List(later.collect()));
    }
    if let Some(rules) = was.get("constraints") {
        new.set("constraints", renamed(rules, ids));
    }
    Value::Map(new)
}
