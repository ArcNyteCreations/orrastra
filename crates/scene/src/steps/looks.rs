// SPDX-License-Identifier: GPL-3.0-or-later
//! From form 2 to 3: objects name a material, a record of its own.
//!
//! Before, an object from the old app could have a `look`: a base material by name, and a color as seen on screen, a roughness
//! and a metal in place of that one's. Shapes without one were drawn as clay, and geometry as plastic.

use std::collections::{HashMap, HashSet};

use crate::materials::MODELS;
use crate::matter::linear;
use crate::{Map, Material, Matter, Name, V3, Value, is_id, kind, matter};

pub(super) fn from_2(mut top: Map) -> Map {
    let Some(graph) = top.map("graph") else { return top };
    let none = Map::default();
    let (nodes, objects) = (
        graph.map("nodes").unwrap_or(&none),
        graph.map("objects").unwrap_or(&none),
    );
    // only what the old app made goes by a name that says something
    let is_old = nodes.iter().chain(objects.iter()).any(|(id, _)| !is_id(id));
    let looks = |object: &Value| object.map().is_some_and(|o| o.get("look").is_some());
    if graph.get("materials").is_some() || !is_old && !objects.iter().any(|(_, o)| looks(o)) {
        return top;
    }
    let by_id: HashMap<&Name, &Map> = nodes.iter().filter_map(|(id, n)| Some((id, n.map()?))).collect();
    let mut into: HashMap<&str, Vec<&Name>> = HashMap::new();
    for wire in graph.get("links").and_then(Value::list).unwrap_or_default() {
        if let Some(wire) = wire.map()
            && let (Some(from), Some(to)) = (wire.text("from"), wire.text("to"))
        {
            into.entry(to).or_default().push(from);
        }
    }
    let mut made = Made::default();
    let clay = matter("clay").expect("it is in the table");
    let plastic = matter("plastic").expect("it is in the table");
    let usual = is_old.then(|| made.id(Material::new(clay.name, clay), clay));
    let new: Map = objects
        .iter()
        .map(|(id, was)| {
            let same = (id.clone(), was.clone());
            let Some(object) = was.map() else { return same };
            let Some(node) = object.text("node") else { return same };
            let kind = by_id.get(node).and_then(|n| kind(n.text("type")?));
            let is_geometry = kind.is_some_and(|k| k.outputs.first().is_some_and(|o| *o.carries == *"geometry"));
            let own = if is_geometry { plastic } else { clay };
            let id_of = match object.get("look") {
                None if is_geometry && is_old => made.id(Material::new(own.name, own), own),
                None => return same,
                Some(look) => match look.map().and_then(|look| read(look, own)) {
                    Some((mut material, base)) => {
                        if let Some(what) = tagged(node, &by_id, &into) {
                            material.make_of(what);
                        }
                        made.id(material, base)
                    }
                    None => return same, // it stays as it was, and is not known
                },
            };
            let mut object = object.clone();
            object.take("look");
            object.set("material", Value::Text(id_of));
            (id.clone(), Value::Map(object))
        })
        .collect();
    let mut graph = graph.clone();
    if !new.is_empty() {
        graph.set("objects", Value::Map(new));
    }
    if !made.all.is_empty() {
        graph.set("materials", Value::Map(made.all.into_iter().collect()));
    }
    if let Some(usual) = usual {
        graph.set("default_material", Value::Text(usual));
    }
    top.set("graph", Value::Map(graph));
    top
}

/// The materials that were made: one for each that is different.
#[derive(Default)]
struct Made {
    all: Vec<(Name, Value)>,
    of: HashMap<String, Name>,
    names: HashMap<&'static str, usize>,
}

impl Made {
    fn id(&mut self, mut material: Material, base: &'static Matter) -> Name {
        let says = Value::Map(material.all().clone()).write_short();
        if let Some(id) = self.of.get(&says) {
            return id.clone();
        }
        // the same in every opening, for a scene that is linked is turned again each time, and others can name what is in it
        let plain = Value::Map(Material::new(base.name, base).all().clone()).write_short() == says;
        let sum = blake3::hash(says.as_bytes()).to_hex();
        let more = (8..=sum.len()).map(|n| Name::from(format!("material_{}_{}", base.id, &sum[..n])));
        let first = plain.then(|| Name::from(format!("material_{}", base.id)));
        let mut free = first
            .into_iter()
            .chain(more)
            .filter(|id| self.all.iter().all(|(other, _)| other != id));
        let id = free.next().expect("no two sums are the same");
        let many = self.names.entry(base.id).or_default();
        if *many > 0 {
            material.set("label", format!("{}.{many:03}", base.name).as_str().into());
        }
        *many += 1;
        self.of.insert(says, id.clone());
        self.all.push((id.clone(), Value::Map(material.all().clone())));
        id
    }
}

/// None when it says something that the old app did not know either. Numbers come over as they are, also those out of range: for
/// these the usual one is drawn.
fn read(look: &Map, own: &'static Matter) -> Option<(Material, &'static Matter)> {
    let known = ["material", "colour", "roughness", "metallic"];
    if look.iter().any(|(name, _)| !known.contains(&&**name)) {
        return None;
    }
    let base = match look.get("material") {
        Some(name) => matter(name.text()?)?,
        None => own,
    };
    let mut material = Material::new(base.name, base);
    let mut put = |name: &str, value| material.set(&format!("{}.{name}", MODELS[0]), value);
    if let Some(color) = look.get("colour") {
        let color: V3 = color.numbers()?;
        put("base_color", color.map(linear).into());
    }
    for name in ["roughness", "metallic"] {
        if let Some(number) = look.get(name) {
            put(name, number.number()?.into());
        }
    }
    Some((material, base))
}

/// What a shape says it is made of, when all of it is of one thing.
fn tagged(node: &Name, nodes: &HashMap<&Name, &Map>, into: &HashMap<&str, Vec<&Name>>) -> Option<&'static Matter> {
    let (mut next, mut seen, mut all) = (vec![node], HashSet::new(), HashSet::new());
    while let Some(id) = next.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(node) = nodes.get(id)
            && node.text("type").is_some_and(|t| **t == *"field_material")
        {
            // what was never changed isn't written
            all.insert(
                node.map("params")
                    .and_then(|p| p.text("material"))
                    .map_or("steel", |m| m),
            );
        }
        next.extend(into.get(&**id).into_iter().flatten());
    }
    let mut all = all.into_iter();
    all.next().filter(|_| all.next().is_none()).and_then(matter)
}
