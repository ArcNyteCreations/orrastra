// SPDX-License-Identifier: GPL-3.0-or-later
//! From form 3 to 4: an Energy Surface is a look.
//!
//! Before, it took a geometry and gave it back with light on it. Now it says only how something looks, so a moving pattern never
//! makes the geometry anew, and our own shapes can have it too. The geometry goes through a Material Output after it.

use std::collections::{BTreeMap, HashSet};

use crate::{Map, Name, Value};

/// In the node editor, as far right of the old one.
const BESIDE: f64 = 220.0;

pub(super) fn from_3(top: Map) -> Map {
    let mut top = super::in_assets(top, from_3);
    let Some(graph) = top.map("graph") else { return top };
    let Some(nodes) = graph.map("nodes") else { return top };
    let wires = graph.get("links").and_then(Value::list).unwrap_or_default();
    let of = |wire: &Value, end: &str, slot: &str| {
        let wire = wire.map()?;
        let carries = wire.text(slot).is_some_and(|s| **s == *"geometry");
        wire.text(end).filter(|_| carries).cloned()
    };
    // `["node", "geometry"]`
    let into = |plug: &Value| match plug.list() {
        Some([node, socket]) if socket.text().is_some_and(|s| s == "geometry") => node.text().map(Name::from),
        _ => None,
    };
    let lit: HashSet<&Name> = nodes
        .iter()
        .filter(|(_, n)| {
            let kind = n.map().and_then(|n| n.text("type"));
            kind.is_some_and(|t| **t == *"energy_surface")
        })
        .map(|(id, _)| id)
        .collect();
    // one that nothing ever went through stays a look that nothing has
    let used = wires
        .iter()
        .flat_map(|w| [of(w, "from", "out"), of(w, "to", "in")])
        .flatten();
    let shown = graph.map("objects").into_iter().flat_map(|all| all.iter());
    let shown = shown.filter_map(|(_, o)| o.map()?.text("node").cloned());
    // what goes into an asset and comes out of it names nodes too
    let plugs = |what: &str| top.get(what).and_then(Value::list).unwrap_or_default().to_vec();
    let (inputs, outputs) = (plugs("inputs"), plugs("outputs"));
    let plugged = inputs
        .iter()
        .filter_map(|i| i.map()?.get("to")?.list())
        .flatten()
        .filter_map(into);
    let given = outputs.iter().filter_map(|o| of(o, "node", "socket"));
    let after: BTreeMap<Name, Name> = (used
        .chain(shown)
        .chain(plugged)
        .chain(given)
        .chain(graph.text("display").cloned()))
    .filter(|id| lit.contains(id))
    .map(|id| {
        let mut names = std::iter::once(format!("{id}_on")).chain((2..).map(|n| format!("{id}_on{n}")));
        let free = names.find(|name| nodes.get(name).is_none()).expect("they never end");
        (id, free.into())
    })
    .collect();
    if after.is_empty() {
        return top;
    }

    let mut graph = graph.clone();
    let mut all = nodes.clone();
    for (id, new) in &after {
        let was = nodes.map(id).expect("it is one of them");
        let at = was.get("pos").and_then(Value::numbers::<2>).unwrap_or_default();
        let mut node = Map::default();
        node.set("type", "look_output".into());
        node.set("version", Value::Int(1));
        node.set("params", Value::Map(Map::default()));
        node.set("pos", [at[0] + BESIDE, at[1]].into());
        // left out it gives on what comes in, as before; and it stands in the same group
        for name in ["flags", crate::GROUP] {
            if let Some(said) = was.get(name) {
                node.set(name, said.clone());
            }
        }
        all.set(new, Value::Map(node));
    }
    graph.set("nodes", Value::Map(all));

    let moved = |wire: &Value| {
        let Some(map) = wire.map() else { return wire.clone() };
        let mut map = map.clone();
        for (end, slot) in [("from", "out"), ("to", "in")] {
            if let Some(new) = of(wire, end, slot).and_then(|id| after.get(&id)) {
                map.set(end, Value::Text(new.clone()));
            }
        }
        Value::Map(map)
    };
    let looks = after.iter().map(|(id, new)| {
        let ends = [("from", &**id), ("out", "shader"), ("to", &**new), ("in", "shader")];
        Value::Map(ends.into_iter().map(|(k, v)| (k.into(), v.into())).collect())
    });
    let wires: Vec<Value> = wires.iter().map(moved).chain(looks).collect();
    graph.set("links", Value::List(wires.into()));

    if let Some(objects) = graph.map("objects") {
        let objects = objects.iter().map(|(id, object)| {
            let shows = object.map().and_then(|o| o.text("node")).and_then(|n| after.get(n));
            let Some((new, map)) = shows.zip(object.map()) else {
                return (id.clone(), object.clone());
            };
            let mut map = map.clone();
            map.set("node", Value::Text(new.clone()));
            (id.clone(), Value::Map(map))
        });
        let objects = objects.collect();
        graph.set("objects", Value::Map(objects));
    }
    if let Some(new) = graph.text("display").and_then(|id| after.get(id)) {
        graph.set("display", Value::Text(new.clone()));
    }
    top.set("graph", Value::Map(graph));
    let goes = |value: &Value, name: &str, to: Value| {
        let mut map = value.map().cloned().unwrap_or_default();
        map.set(name, to);
        Value::Map(map)
    };
    let inputs = inputs.iter().map(|input| {
        let Some(to) = input.map().and_then(|i| i.get("to")?.list()) else {
            return input.clone();
        };
        let one = |plug: &Value| match into(plug).and_then(|id| after.get(&id)) {
            Some(new) => Value::List([Value::Text(new.clone()), "geometry".into()].into()),
            None => plug.clone(),
        };
        goes(input, "to", Value::List(to.iter().map(one).collect()))
    });
    let outputs = outputs.iter().map(|output| {
        let new = of(output, "node", "socket").and_then(|id| after.get(&id));
        new.map_or_else(|| output.clone(), |new| goes(output, "node", Value::Text(new.clone())))
    });
    for (what, all) in [("inputs", inputs.collect::<Vec<_>>()), ("outputs", outputs.collect())] {
        if !all.is_empty() {
            top.set(what, Value::List(all.into()));
        }
    }
    top
}
