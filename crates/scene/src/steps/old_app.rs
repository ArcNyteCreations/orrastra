// SPDX-License-Identifier: GPL-3.0-or-later
//! From the old app's scenes (formats 67 to 69) to our first form.
//!
//! There an object is the last node of a chain, and where it stands is what the last node does. Here it has a place and an
//! origin of its own. So a last node that only places the object becomes its place, everything else stays as it is, and nothing
//! moves in the world. What the file said about a node that goes stays with the object, under `from`.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use crate::collections::nearest_color;
use crate::matrix::{
    Matrix, Order, Rotation, STILL, Turn, V3, across, after, flipped, lengths, minus, neat, sized, turned, volume,
};
use crate::places::{keep, on_a_part, taken};
use crate::recipes::{LOOKS, PLACES, Recipes};
use crate::{Map, Name, Object, Transform, Value, kind};

/// What becomes part of an object, and what it is called there.
const CHANNELS: [(&str, &str); 3] = [("translate", "location"), ("rotate", "rotation"), ("scale", "scale")];

pub(crate) fn from_old_app(top: Map) -> Map {
    let top = with_colors(top);
    let Some(graph) = top.map("graph").filter(|g| g.get("nodes").is_some()) else {
        return top;
    };
    let graph = Old::read(&top, graph).write(graph);
    top.iter()
        .map(|(name, value)| match &**name {
            "graph" => (name.clone(), Value::Map(graph.clone())),
            _ => (name.clone(), value.clone()),
        })
        .collect()
}

/// What the old app kept beside the size of the render is a setting of the scene here.
fn with_colors(mut top: Map) -> Map {
    let render = top.map("render").cloned().unwrap_or_default();
    let options = render.map("options").cloned().unwrap_or_default();
    let mut settings = top.map("settings").cloned().unwrap_or_default();
    settings.set("view_transform", render.get("view").cloned().unwrap_or("AgX".into()));
    if let Some(old) = options.text("look") {
        let new = orrastra_color::looks()
            .iter()
            .find(|l| l.name.eq_ignore_ascii_case(old));
        let gray = (**old == *"greyscale").then_some("Grayscale");
        if let Some(name) = new.map(|l| l.name).or(gray) {
            settings.set("look", name.into());
        }
    }
    for id in ["gamma", "white_balance", "temperature", "tint"] {
        if let Some(said) = options.get(id) {
            settings.set(id, said.clone());
        }
    }
    top.set("settings", Value::Map(settings));
    top
}

fn entries(map: Option<&Map>) -> Vec<(Name, Map)> {
    let one = |(n, v): (&Name, &Value)| match v {
        Value::Map(m) => Some((n.clone(), m.clone())),
        _ => None,
    };
    map.iter().flat_map(|m| m.iter()).filter_map(one).collect()
}

struct Old<'a> {
    top: &'a Map,
    nodes: HashMap<Name, Map>,
    /// The wires into and out of each node, by their number in the file.
    into: HashMap<Name, Vec<usize>>,
    out: HashMap<Name, Vec<usize>>,
    wires: Vec<Value>,
    objects: Vec<(Name, Map)>,
    props: HashMap<Name, Map>,
    display: Option<Name>,
}

/// What became of an object: where its axes and middle were, and where its place is now.
struct Done {
    old: Matrix,
    new: Matrix,
}

impl Recipes for Old<'_> {
    fn node(&self, node: &str) -> Option<&Map> {
        self.nodes.get(node)
    }

    fn wires_to<'a>(&'a self, node: &str) -> impl Iterator<Item = (&'a Name, &'a Name)> {
        self.wires_into(node).filter_map(|w| w.text("from").zip(w.text("in")))
    }

    fn general(&self) -> Option<&Map> {
        self.top.map("settings")
    }
}

impl<'a> Old<'a> {
    fn read(top: &'a Map, graph: &Map) -> Old<'a> {
        let wires = graph.get("links").and_then(Value::list).unwrap_or_default().to_vec();
        let (mut into, mut out): (HashMap<Name, Vec<usize>>, HashMap<Name, Vec<usize>>) = Default::default();
        for (i, wire) in wires.iter().enumerate() {
            if let Value::Map(wire) = wire
                && let (Some(from), Some(to)) = (wire.text("from"), wire.text("to"))
            {
                into.entry(to.clone()).or_default().push(i);
                out.entry(from.clone()).or_default().push(i);
            }
        }
        let mut old = Old {
            top,
            nodes: entries(graph.map("nodes")).into_iter().collect(),
            into,
            out,
            wires,
            objects: entries(graph.map("objects")),
            props: entries(graph.map("props")).into_iter().collect(),
            display: graph.text("display").cloned(),
        };
        old.adopt();
        old.adopt_cameras();
        old
    }

    /// A camera was only its nodes. Here an object shows where it is, so that it can be picked, moved and hung on things.
    fn adopt_cameras(&mut self) {
        let mut ends: Vec<&Name> = self.nodes.keys().filter(|n| self.kind(n) == "camera_output").collect();
        ends.retain(|end| self.first(end).is_some());
        ends.sort();
        for end in ends.into_iter().cloned().collect::<Vec<_>>() {
            if self.objects.iter().any(|(_, o)| o.text("node") == Some(&end)) {
                continue;
            }
            // What it hung on was written down by the name of its node. When another object has that name, it is that one's.
            let mut name = end.to_string();
            while self.objects.iter().any(|(n, _)| **n == *name) {
                name.push('_');
            }
            let called = Some(self.word(&end, "name")).filter(|called| !called.is_empty());
            let label = called.map_or(end.clone(), Name::from);
            let record = [("node".into(), Value::Text(end)), ("label".into(), Value::Text(label))];
            self.objects.push((name.into(), record.into_iter().collect()));
        }
    }

    /// The one node that a scene without a list of objects shows is an object too.
    fn adopt(&mut self) {
        let Some(shown) = self.display.clone() else { return };
        let carries = |node: &Map| {
            let kind = node.text("type").and_then(|t| kind(t));
            kind.is_some_and(|k| {
                k.outputs
                    .iter()
                    .any(|o| ["field", "geometry", "objects"].contains(&&*o.carries))
            })
        };
        if !self.nodes.get(&shown).is_some_and(carries) {
            return;
        }
        let ends = self.objects.iter().filter_map(|(_, o)| o.text("node").cloned());
        if self.before(ends.collect()).contains(&shown) {
            return;
        }
        let mut name = shown.to_string();
        while self.objects.iter().any(|(n, _)| **n == *name) {
            name.push('_');
        }
        let record = [("node".into(), Value::Text(shown))].into_iter().collect();
        self.objects.push((name.into(), record));
    }

    fn wires_into(&self, node: &str) -> impl Iterator<Item = &Map> {
        let all = self.into.get(node).into_iter().flatten();
        all.filter_map(|i| match &self.wires[*i] {
            Value::Map(wire) => Some(wire),
            _ => None,
        })
    }

    /// These nodes and everything they are made of.
    fn before(&self, mut next: Vec<Name>) -> HashSet<Name> {
        let mut all = HashSet::new();
        while let Some(node) = next.pop() {
            next.extend(self.wires_into(&node).filter_map(|w| w.text("from").cloned()));
            if !all.insert(node.clone()) {
                next.retain(|n| !all.contains(n));
            }
        }
        all
    }

    fn applied(&self, node: &str) -> bool {
        self.setting(node, "applied") == Some(&Value::Bool(true))
    }

    /// All that the nodes of a chain do, the last of them first.
    fn moved_by(&self, chain: &[Name]) -> Matrix {
        chain
            .iter()
            .rev()
            .fold(Matrix::NONE, |done, node| self.moved(node).of(&done))
    }

    /// Where the old app had an object's middle and axes.
    fn own(&self, node: &Name) -> Matrix {
        let chain = self.chain(node);
        let base = &chain[chain.len() - 1];
        let is = |s: &&str| match *s {
            "position" => self.kind(base) == "camera_body",
            _ => self.setting(base, s).is_some(),
        };
        let middle = ["center", "position"].into_iter().find(is);
        let mut middle = middle.map_or([0.0; 3], |s| self.three(base, s));
        let whole = self.moved_by(&chain);
        if let Some(i) = chain
            .iter()
            .position(|n| PLACES.contains(&self.kind(n)) && !self.is_off(n) && self.applied(n))
        {
            // an origin that was set lies in the space after that node
            let back = self.moved_by(&chain[i..]).back();
            middle = back.map_or(middle, |b| b.point(self.three(&chain[i], "origin")));
        }
        whole.of(&Matrix::moved(middle))
    }

    /// Every word in the file but for labels, what names nodes and is rewritten here, and what names objects. Whoever else names
    /// a node may read its settings.
    fn words(&self, graph: &Map) -> HashSet<String> {
        fn go(value: &Value, all: &mut HashSet<String>) {
            let mut add = |text: &str| {
                all.extend(
                    text.split(|c: char| !c.is_alphanumeric() && c != '_')
                        .map(str::to_owned),
                );
                all.insert(text.to_owned());
            };
            match value {
                Value::Text(t) => add(t),
                Value::List(l) => l.iter().for_each(|v| go(v, all)),
                Value::Map(m) => {
                    for (name, value) in m.iter() {
                        all.insert(name.to_string());
                        go(value, all);
                    }
                }
                _ => {}
            }
        }
        let mut all = HashSet::new();
        self.top
            .iter()
            .filter(|(n, _)| &***n != "graph")
            .for_each(|(_, v)| go(v, &mut all));
        let mine = ["nodes", "links", "objects", "props", "display"];
        graph.iter().filter(|(n, _)| !mine.contains(&&***n)).for_each(|(n, v)| {
            all.insert(n.to_string());
            go(v, &mut all);
        });
        self.nodes
            .values()
            .for_each(|n| n.iter().for_each(|(_, v)| go(v, &mut all)));
        let labels = ["node", "label"];
        self.objects.iter().for_each(|(_, o)| {
            o.iter()
                .filter(|(n, _)| !labels.contains(&&***n))
                .for_each(|(_, v)| go(v, &mut all));
        });
        // parents and what a constraint looks at
        let mut named = HashSet::new();
        self.props
            .values()
            .for_each(|p| p.iter().for_each(|(_, v)| go(v, &mut named)));
        let objects: HashSet<&str> = self.objects.iter().map(|(n, _)| &**n).collect();
        all.extend(named.into_iter().filter(|n| !objects.contains(&**n)));
        all
    }

    /// Whether this node does nothing but say where one object is.
    fn only_places(&self, node: &str, users: &HashMap<Name, usize>, words: &HashSet<String>) -> bool {
        let Some(all) = self.nodes.get(node) else { return false };
        let driven = |setting: &str| {
            let parts = ["anim", "curves"].into_iter().filter_map(|p| all.map(p));
            parts
                .flat_map(|m| m.iter())
                .any(|(channel, _)| channel.split('.').next() == Some(setting))
        };
        let named = || words.contains(node) || node.contains(|c: char| !c.is_alphanumeric() && c != '_');
        PLACES.contains(&self.kind(node))
            && !self.applied(node)
            && !self.is_off(node)
            && self.word(node, "group").is_empty()
            && self.first(node).is_some()
            && self.out.get(node).is_none_or(Vec::is_empty)
            && users.get(node) == Some(&1)
            && all.map("expr").is_none_or(Map::is_empty)
            && !["pivot", "applied", "origin", "group"].into_iter().any(driven)
            && !self.three(node, "scale").contains(&0.0)
            && !named()
    }

    fn write(mut self, graph: &Map) -> Map {
        let words = self.words(graph);
        let mut users: HashMap<Name, usize> = HashMap::new();
        for (_, object) in &self.objects {
            *users
                .entry(object.text("node").cloned().unwrap_or_default())
                .or_default() += 1;
        }
        // Whoever takes only a part of its parent's place, or is ruled by a constraint, minds where the origin is.
        let mut minds: HashSet<Name> = HashSet::new();
        for (name, props) in &self.props {
            let part = |m: &Map| {
                m.get("parent_takes")
                    .and_then(Value::list)
                    .is_some_and(|l| l.contains(&Value::Bool(false)))
            };
            let later = props.get("parent_later").and_then(Value::list).unwrap_or_default();
            let later = later
                .iter()
                .filter_map(|v| if let Value::Map(m) = v { Some(m) } else { None });
            minds.extend(
                std::iter::once(props)
                    .chain(later)
                    .filter(|m| part(m))
                    .filter_map(|m| m.text("parent").cloned()),
            );
            let rules = props.get("constraints").and_then(Value::list).unwrap_or_default();
            if !rules.is_empty() {
                minds.insert(name.clone());
            }
            for rule in rules {
                if let Value::Map(rule) = rule {
                    minds.extend(rule.iter().filter_map(|(_, v)| v.text().map(Name::from)));
                }
            }
        }
        // An object whose end is used by another object is a part of that one, and not drawn beside it.
        let ends: HashMap<Name, Name> = self
            .objects
            .iter()
            .filter_map(|(k, o)| Some((o.text("node")?.clone(), k.clone())))
            .collect();
        let mut inside = HashSet::new();
        for (name, object) in &self.objects {
            let Some(end) = object.text("node") else { continue };
            if self.out.contains_key(end) {
                let mut next: Vec<&Name> = vec![end];
                let mut seen = HashSet::new();
                while let Some(node) = next.pop() {
                    if node != end && ends.contains_key(node) {
                        inside.insert(name.clone());
                        break;
                    }
                    if seen.insert(node) {
                        let wires = self.out.get(node).into_iter().flatten();
                        next.extend(wires.filter_map(|i| {
                            if let Value::Map(w) = &self.wires[*i] {
                                w.text("to")
                            } else {
                                None
                            }
                        }));
                    }
                }
            }
        }

        let mut gone: HashSet<Name> = HashSet::new();
        let mut done: HashMap<Name, Done> = HashMap::new();
        let mut objects = vec![];
        for (name, record) in std::mem::take(&mut self.objects) {
            let props = self.props.remove(&name).unwrap_or_default();
            let mut object = self.object(&name, record, &props);
            if inside.contains(&name) {
                object.set("view", false.into());
                object.set("render", false.into());
            }
            if let Some(node) = object.node().cloned().filter(|n| self.nodes.contains_key(n)) {
                let place = self.only_places(&node, &users, &words);
                let one = self.place(&mut object, &node, place, minds.contains(&name));
                if place {
                    let input = self.first(&node).expect("it has one").clone();
                    self.leave(&mut object, &node, Some(&input));
                    if self.display.as_ref() == Some(&node) {
                        self.display = Some(input.clone());
                    }
                    gone.insert(node.clone());
                    self.become_empty(&mut object, &input, &words, &mut gone);
                } else if users.get(&node) == Some(&1) {
                    self.become_empty(&mut object, &node, &words, &mut gone);
                }
                self.take_paint(&mut object, &users, &words, &mut gone);
                done.insert(name.clone(), one);
            }
            objects.push((name, object));
        }
        for (name, object) in &mut objects {
            if let Some(changed) = self.parented(object.all(), &done) {
                *object = Object::read(changed);
            }
            debug_assert!(!name.is_empty());
        }
        let known: HashSet<&Name> = objects.iter().map(|(n, _)| n).collect();
        let props: Vec<(Name, Value)> = entries(graph.map("props"))
            .into_iter()
            .filter(|(n, _)| !known.contains(n))
            .map(|(n, p)| (n, Value::Map(self.parented(&p, &done).unwrap_or(p))))
            .collect();

        let mut sets = entries(graph.map("sets"));
        for (_, object) in &objects {
            for set in object.collections() {
                if !sets.iter().any(|(n, _)| **n == *set) {
                    sets.push((set.into(), Map::default()));
                }
            }
        }
        for (_, set) in &mut sets {
            let color = set.get("colour").and_then(Value::numbers).and_then(nearest_color);
            if let Some(color) = color {
                set.set("color", color.into());
            }
        }
        let nodes = graph.map("nodes").into_iter().flat_map(|m| m.iter());
        let nodes = nodes
            .filter(|(n, _)| !gone.contains(*n))
            .map(|(n, v)| (n.clone(), v.clone()));
        let ends = |w: &Value| match w {
            Value::Map(w) => !["from", "to"]
                .iter()
                .any(|e| w.text(e).is_some_and(|n| gone.contains(n))),
            _ => true,
        };
        let wires = self.wires.iter().filter(|w| ends(w)).cloned().collect();
        let objects: Map = objects
            .into_iter()
            .map(|(n, o)| (n, Value::Map(o.all().clone())))
            .collect();
        let (mut objects, mut sets, mut props) = (Some(objects), Some(sets), Some(props));
        let mut new: Vec<(Name, Value)> = vec![];
        let mut put = |name: &str, new: &mut Vec<(Name, Value)>| {
            let value = match name {
                "objects" => objects.take().filter(|o| !o.is_empty()).map(Value::Map),
                "collections" => sets
                    .take()
                    .filter(|s| !s.is_empty())
                    .map(|s| Value::Map(s.into_iter().map(|(n, m)| (n, Value::Map(m))).collect())),
                _ => props
                    .take()
                    .filter(|p| !p.is_empty())
                    .map(|p| Value::Map(p.into_iter().collect())),
            };
            new.extend(value.map(|v| (name.into(), v)));
        };
        let nodes: Map = nodes.collect();
        for (name, value) in graph.iter() {
            match &**name {
                "nodes" => new.push((name.clone(), Value::Map(nodes.clone()))),
                "links" => new.push((name.clone(), Value::List(Vec::clone(&wires).into()))),
                "objects" => put("objects", &mut new),
                "props" => put("props", &mut new),
                "sets" => put("collections", &mut new),
                "display" => new.extend(self.display.clone().map(|d| (name.clone(), Value::Text(d)))),
                _ => new.push((name.clone(), value.clone())),
            }
        }
        put("objects", &mut new);
        put("collections", &mut new);
        new.into_iter().collect()
    }

    /// The old app put paint on a shape with a node. When that is the last thing done to it, it is the paint of the object here.
    fn take_paint(
        &self,
        object: &mut Object,
        users: &HashMap<Name, usize>,
        words: &HashSet<String>,
        gone: &mut HashSet<Name>,
    ) {
        let Some(node) = object
            .node()
            .filter(|n| self.kind(n) == "field_paint" && !self.is_off(n))
            .cloned()
        else {
            return;
        };
        let from = |input: &str| {
            let mut wires = self
                .wires_into(&node)
                .filter(|w| w.get("muted") != Some(&Value::Bool(true)));
            wires
                .find(|w| w.text("in").is_some_and(|i| **i == *input))?
                .text("from")
                .cloned()
        };
        let (Some(shape), Some(layers)) = (from("field"), from("layers")) else {
            return;
        };
        object.set("node", Value::Text(shape));
        object.set("paint", Value::Text(layers));
        let is_alone = users.get(&node).is_none_or(|n| *n == 1) && !self.is_wired_on(&node, gone);
        if is_alone && !words.contains(&*node) && self.display.as_ref() != Some(&node) {
            gone.insert(node);
        }
    }

    /// The record and the small settings, which had a place of their own in the file, as one.
    fn object(&self, name: &str, record: Map, props: &Map) -> Object {
        let mut object = Object::read(record);
        if object.label().is_none() {
            object.set("label", name.into());
        }
        for (key, value) in props.iter() {
            match &**key {
                // two switches for the same thing
                "show_viewport" | "show_render" => {
                    if *value == Value::Bool(false) {
                        object.set(if &**key == "show_viewport" { "view" } else { "render" }, false.into());
                    }
                }
                "sets" => {
                    let mut all: Vec<Value> = vec![];
                    for set in value
                        .text()
                        .unwrap_or_default()
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        if !all.contains(&set.into()) {
                            all.push(set.into());
                        }
                    }
                    object.set(
                        "collections",
                        if all.is_empty() {
                            Value::Null
                        } else {
                            Value::List(all.into())
                        },
                    );
                }
                _ => object.set(key, value.clone()),
            }
        }
        object
    }

    /// Gives an object its place and its origin. When `place`, its last node says where it is and goes away.
    fn place(&self, object: &mut Object, node: &Name, place: bool, minds: bool) -> Done {
        let mut now = Transform::default();
        let chain = self.chain(node);
        let old = self.own(node);
        let last = if place { self.moved(node) } else { Matrix::NONE };
        let shape = if place { &chain[1..] } else { &chain[..] };
        let keys = |setting: &str| {
            let parts = ["anim", "curves"]
                .into_iter()
                .filter_map(|p| self.nodes.get(node)?.map(p));
            parts
                .flat_map(|m| m.iter())
                .any(|(channel, _)| channel.split('.').next() == Some(setting))
        };
        let keyed = place && ["translate", "rotate", "scale"].into_iter().any(keys);
        let scale = if place { self.three(node, "scale") } else { [1.0; 3] };
        // How the shape was turned before: a crate that was turned and then cut is still a turned crate.
        let mut before: Turn = STILL;
        for step in shape
            .iter()
            .filter(|n| PLACES.contains(&self.kind(n)) && !self.is_off(n))
        {
            let s = self.three(step, "scale");
            if self.applied(step) || s != [s[0]; 3] || s[0] <= 0.0 {
                break;
            }
            before = after(&before, &turned(self.three(step, "rotate")));
        }
        let even = scale == [scale[0]; 3] && scale[0] > 0.0;
        if keyed || !even {
            before = STILL;
        }
        let set = shape
            .iter()
            .find(|n| PLACES.contains(&self.kind(n)) && !self.is_off(n) && self.applied(n));
        now.origin = match last.back() {
            _ if keyed => self.three(node, "pivot"), // its keys turn it about this
            Some(back) if minds || set.is_some() => back.point(old.at),
            back => match self.bounds(shape.first().unwrap_or(node), 0, &Cell::new(LOOKS)) {
                Some((low, high)) => std::array::from_fn(|i| (low[i] + high[i]) / 2.0),
                None => back.map_or([0.0; 3], |b| b.point(old.at)),
            },
        }
        .map(neat);
        let turned_before = before != STILL;
        if turned_before {
            let axes = Rotation::Euler(Order::XYZ, [0.0; 3]).with(&before);
            now.origin_rotation = axes.degrees().1;
        }
        now.location = last.point(now.origin).map(neat);
        now.scale = scale;
        if place {
            let typed = Rotation::Euler(Order::XYZ, self.three(node, "rotate"));
            now.rotation = if turned_before {
                typed.with(&after(&typed.turn(), &before))
            } else {
                typed
            };
        } else if turned_before {
            now.rotation = Rotation::Euler(Order::XYZ, now.origin_rotation);
        }
        object.set_transform(&now);
        if keyed {
            self.keys(object, node);
        }
        Done { old, new: now.frame() }
    }

    /// The keys of a last node, moved to the object: its location is where the pivot goes.
    fn keys(&self, object: &mut Object, node: &str) {
        let Some(node_all) = self.nodes.get(node) else { return };
        let pivot = self.three(node, "pivot");
        for part in ["anim", "curves"] {
            let mut all = vec![];
            for (channel, value) in node_all.map(part).into_iter().flat_map(|m| m.iter()) {
                let (setting, axis) = channel
                    .split_once('.')
                    .map_or((&**channel, None), |(s, a)| (s, Some(a)));
                let Some((_, new)) = CHANNELS.iter().find(|c| c.0 == setting) else {
                    continue;
                };
                let axes = axis.map_or(vec!["x", "y", "z"], |a| vec![a]);
                for axis in axes {
                    let place = ["x", "y", "z"].iter().position(|a| *a == axis);
                    let by = if setting == "translate" {
                        place.map_or(0.0, |i| pivot[i])
                    } else {
                        0.0
                    };
                    let value = if part == "anim" { on(value, by) } else { value.clone() };
                    all.push((format!("{new}.{axis}").into(), value));
                }
            }
            if !all.is_empty() {
                object.set(part, Value::Map(all.into_iter().collect()));
            }
        }
    }

    /// Writes down with the object what the file said about a node that goes.
    fn leave(&self, object: &mut Object, node: &Name, input: Option<&Name>) {
        let mut from = object.all().map("from").cloned().unwrap_or_default();
        let mut nodes = from.map("nodes").cloned().unwrap_or_default();
        nodes.set(node, self.nodes.get(node).cloned().map_or(Value::Null, Value::Map));
        from.set("nodes", Value::Map(nodes));
        if let Some(input) = self.into.get(node) {
            from.set(
                "links",
                Value::List(input.iter().map(|i| self.wires[*i].clone()).collect()),
            );
        }
        object.set("from", Value::Map(from));
        if let Some(input) = input {
            object.set("node", Value::Text(input.clone()));
        }
    }

    /// Whether a wire goes from it to something that stays.
    fn is_wired_on(&self, node: &Name, gone: &HashSet<Name>) -> bool {
        let mut out = self.out.get(node).into_iter().flatten();
        out.any(|i| match &self.wires[*i] {
            Value::Map(w) => w.text("to").is_none_or(|n| !gone.contains(n)),
            _ => false,
        })
    }

    /// The old app's empty was a node without a shape. Here it is an object without a node.
    fn become_empty(&self, object: &mut Object, node: &Name, words: &HashSet<String>, gone: &mut HashSet<Name>) {
        let Some(all) = self.nodes.get(node).filter(|_| self.kind(node) == "empty") else {
            return;
        };
        let driven = ["anim", "expr", "curves"]
            .iter()
            .any(|p| all.map(p).is_some_and(|m| !m.is_empty()));
        if self.is_wired_on(node, gone) || driven || words.contains(&**node) {
            return;
        }
        let mut now = object.transform();
        // it has no shape for the origin to lie in
        now.location = now
            .frame()
            .of(&now.from_shape())
            .point(self.three(node, "center"))
            .map(neat);
        now.origin = [0.0; 3];
        object.set_transform(&now);
        let looks = match self.word(node, "show") {
            "cube" => "CUBE",
            "sphere" => "SPHERE",
            "circle" => "CIRCLE",
            "arrow" => "ARROWS",
            _ => "PLAIN_AXES",
        };
        object.set("display_type", looks.into());
        object.set("display_size", self.number(node, "size").into());
        self.leave(object, node, None);
        object.take("node");
        gone.insert(node.clone());
    }

    /// The same with what is kept from its parent, so that it stays where it is although its parent is written another way.
    fn parented(&self, all: &Map, done: &HashMap<Name, Done>) -> Option<Map> {
        if ["parent", "parent_inverse", "parent_later"]
            .iter()
            .all(|k| all.get(k).is_none())
        {
            return None;
        }
        let one = |all: &Map| {
            let mut object = Object::read(all.clone());
            let kept = all.get("parent_inverse").and_then(Value::numbers::<16>);
            let kept = kept.map_or(Matrix::NONE, |n| Matrix {
                turn: std::array::from_fn(|r| std::array::from_fn(|c| n[r * 4 + c])),
                at: std::array::from_fn(|r| n[r * 4 + 3]),
            });
            let mut kept = kept;
            if let Some(parent) = object.parent().cloned().filter(|_| !on_a_part(&object)) {
                if let Some(done) = done.get(&parent) {
                    // where it was held before, seen from where the parent is now
                    let before = old_taken(&done.old, &object).of(&kept);
                    kept = keep(&object, &done.new, &before).unwrap_or(kept);
                } else if let Some(was) = self.elsewhere(&parent) {
                    object.set("parent_was", was.value());
                }
            }
            let still = kept == Matrix::NONE;
            object.set("parent_inverse", if still { Value::Null } else { kept.value() });
            object.all().clone()
        };
        let mut new = one(all);
        if let Some(later) = all.get("parent_later").and_then(Value::list) {
            let later = later.iter().map(|v| match v {
                Value::Map(m) => Value::Map(one(m)),
                v => v.clone(),
            });
            new.set("parent_later", Value::List(later.collect()));
        }
        Some(new)
    }

    /// Where a parent that is no object stands when the scene begins: a lamp, a simulated box, a node without a record.
    fn elsewhere(&self, name: &Name) -> Option<Matrix> {
        let find = |all: Option<&Value>, name: &str| {
            let all = all?.list()?.iter();
            let mut all = all.filter_map(|v| if let Value::Map(m) = v { Some(m) } else { None });
            all.find(|m| m.text("name").is_some_and(|n| **n == *name)).cloned()
        };
        let three = |m: &Map, name| m.get(name).and_then(Value::numbers::<3>).unwrap_or_default();
        if let Some(lamp) = name.strip_prefix("light:") {
            let lamp = find(self.top.map("lighting")?.get("lights"), lamp)?;
            return Some(Matrix {
                turn: facing(three(&lamp, "direction")),
                at: three(&lamp, "position"),
            });
        }
        let Some(solid) = find(self.top.get("rigid_boxes"), name) else {
            return self.nodes.contains_key(name).then(|| self.own(name));
        };
        Some(Matrix {
            turn: turned(three(&solid, "rotation")),
            at: three(&solid, "position"),
        })
    }
}

/// What the old app took from a parent. For a mirrored one that gives only its rotation, it counted the smallest axis as the
/// mirrored one, and the last one for the size.
fn old_taken(parent: &Matrix, object: &Object) -> Matrix {
    let takes = object.setting("parent_takes").and_then(Value::list).unwrap_or_default();
    let takes = |i: usize| takes.get(i) != Some(&Value::Bool(false));
    if volume(&parent.turn) >= 0.0 || !takes(1) || takes(0) && takes(2) {
        return taken(parent, object);
    }
    let size = lengths(&parent.turn);
    let least = (0..3).rev().min_by(|a, b| size[*a].total_cmp(&size[*b])).unwrap_or(2);
    let flip = std::array::from_fn(|i| if i == least { -1.0 } else { 1.0 });
    let turn = after(&parent.turn, &sized(flip));
    let mut right = taken(&Matrix { turn, at: parent.at }, object);
    if takes(2) {
        right.turn = after(&right.turn, &sized([1.0, 1.0, -1.0]));
    }
    right
}

/// Keys with this much added to their value.
fn on(keys: &Value, by: f64) -> Value {
    let add = |v: &Value| v.number().map_or(v.clone(), |x| Value::from(neat(x + by)));
    let one = |key: &Value| match key {
        Value::List(l) if l.len() > 1 => {
            let mut l = l.to_vec();
            l[1] = add(&l[1]);
            Value::List(l.into())
        }
        Value::Map(m) => {
            let mut m = m.clone();
            if let Some(v) = m.get("v").map(add) {
                m.set("v", v);
            }
            Value::Map(m)
        }
        other => other.clone(),
    };
    match keys {
        Value::List(l) if by != 0.0 => Value::List(l.iter().map(one).collect()),
        other => other.clone(),
    }
}

/// How the old app turned a lamp: -Z along the way it shines, Y as far up as it can be.
fn facing(way: V3) -> Turn {
    let long = |a: V3| a.iter().map(|x| x * x).sum::<f64>().sqrt();
    let n = long(way);
    let z = if n > 1e-12 {
        minus([0.0; 3], way).map(|x| x / n)
    } else {
        [0.0, 0.0, 1.0]
    };
    let mut x = across([0.0, 0.0, 1.0], z);
    if long(x) < 1e-6 {
        x = across(
            if z[1].abs() < 0.99 {
                [0.0, 1.0, 0.0]
            } else {
                [1.0, 0.0, 0.0]
            },
            z,
        );
    }
    let n = long(x);
    let x = x.map(|a| a / n);
    flipped(&[x, across(z, x), z])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Moment, Places, Scene, Time, node_at, object_at};

    /// Takes only the rotation of a parent mirrored along X at full size. Which axis the old app then took for the mirrored one
    /// hung on the last digits of its numbers, so there is nothing to go by.
    const LEFT_TO_CHANCE: [&str; 1] = ["c14"];

    /// Every object of every old scene stands where the old app had it, at frames 0, 1 and 24: its axes and middle there, of what is
    /// left of its shape here. And its numbers are the ones the old app showed.
    #[test]
    fn nothing_moves() {
        let old = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/old-app");
        let folder = std::env::temp_dir().join(format!("orrastra-old-app-{}", std::process::id()));
        for zip in ["67", "69"] {
            std::fs::create_dir_all(&folder).unwrap();
            let zip = format!("{old}/scenes/{zip}.zip");
            let (tool, how) = if cfg!(windows) {
                ("tar", "-xf")
            } else {
                ("unzip", "-oq")
            };
            let tool = std::process::Command::new(tool)
                .args([how, &zip])
                .current_dir(&folder)
                .status();
            assert!(tool.unwrap().success());
        }
        let (mut seen, mut ruled, mut wrong) = (0, 0, vec![]);
        for file in std::fs::read_dir(format!("{old}/answers/objects")).unwrap() {
            let file = file.unwrap().path();
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(folder.join(format!("{name}.orrun"))).unwrap();
            let Value::Map(top) = Value::read(&text).unwrap() else {
                panic!()
            };
            let scene = Scene::read(&text).unwrap();
            let before = Old::read(&top, top.map("graph").unwrap());
            for frame in [0, 1, 24] {
                let time = Time {
                    frame: frame as f64,
                    fps: 24.0,
                };
                let moment = Moment {
                    time,
                    object: |scene, _, object, time| object_at(scene, object, time.frame, &mut |_, _, _| None),
                    part: |_, _, _, _| None,
                    node: |scene, _, node, time| node_at(scene, node, time.frame, &mut |_, _, _| None),
                };
                let written = Value::read(&scene.write()).unwrap();
                let Value::Map(written) = written else { panic!() };
                let after = Old::read(&written, written.map("graph").unwrap());
                let mut places = Places::new(&scene, moment);
                for line in std::fs::read_to_string(&file).unwrap().lines().skip(1) {
                    let Value::Map(line) = Value::read(line).unwrap() else {
                        panic!()
                    };
                    let id = line.text("object").unwrap();
                    let at = |m: &str| Matrix::read(line.get(m)?);
                    if line.get("frame") != Some(&Value::Int(frame)) || LEFT_TO_CHANCE.contains(&&**id) {
                        continue;
                    }
                    let Some(object) = places.object(id) else { continue };
                    // expressions come with a later piece, on the object or on what it hangs from
                    let formula = |id: &Name| {
                        let mut all = before.objects.iter();
                        let node = all.find(|(n, _)| n == id).and_then(|(_, o)| o.text("node"));
                        let chain = before.chain(node.unwrap_or(id));
                        chain
                            .iter()
                            .any(|n| before.nodes.get(n).is_some_and(|n| n.get("expr").is_some()))
                    };
                    if scene.line(id).iter().any(|(n, _)| formula(n)) {
                        continue;
                    }
                    let (Some(own), Some(there)) = (at("own"), at("place").or_else(|| at("carried"))) else {
                        continue;
                    };
                    let world = places.world(id).unwrap();
                    let here = match object.node() {
                        Some(node) => world.of(&moment.carries(&scene, node)).of(&after.own(node)),
                        None => world,
                    };
                    let far = |p: V3| {
                        let (a, b) = (there.point(p), here.point(p));
                        (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max)
                    };
                    let ends = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
                    let far = ends.map(far).into_iter().fold(0.0, f64::max);
                    if far > 1e-5 {
                        wrong.push(format!(
                            "{name}: {id} is {far} m off at {frame}\n{there:?}\n{here:?}\nown {own:?}"
                        ));
                    }
                    let now = object.transform();
                    if let Some(says) = line.map("says") {
                        let near = |what: &str, is: V3| {
                            let was: V3 = says.get(what).unwrap().numbers().unwrap();
                            let same = (0..3).all(|i| (was[i] - is[i]).abs() < 1e-3);
                            assert!(same, "{name}: {id} {what}: {was:?} is now {is:?}\n{object:?}");
                        };
                        let applied = before.setting(line.text("node").unwrap(), "applied").is_some();
                        if applied && frame == 0 && object.constraints().next().is_none() {
                            near("rotation", now.rotation.degrees().1);
                            near("scale", now.scale);
                        }
                    }
                    seen += 1;
                    ruled += usize::from(object.constraints().next().is_some());
                }
            }
        }
        assert!(wrong.is_empty(), "{} of {seen}\n{}", wrong.len(), wrong.join("\n"));
        assert!(seen > 270 && ruled > 120, "{seen}, {ruled}");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
