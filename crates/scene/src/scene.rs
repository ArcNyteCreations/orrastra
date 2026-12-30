// SPDX-License-Identifier: GPL-3.0-or-later
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

use anyhow::{Context, Result, bail, ensure};
use immutable_chunkmap::map::Map as Shared;

use crate::value::{group, quoted};
use crate::{Map, Name, Table, Value};

/// The newest format of the old app, which files are written in (its docs/SCENE_FORMAT.md).
pub const FORMAT: i64 = 69;
/// The first format whose scenes keep opening.
pub const OLDEST: i64 = 67;
/// Who wrote a file: this program and the newest format it knows, so a later one never takes our name for its own.
pub(crate) static WRITER: LazyLock<String> =
    LazyLock::new(|| format!("orrastra {} (format {FORMAT})", env!("CARGO_PKG_VERSION")));

/// Everything a scene file holds. It never changes in place: copy it, change the copy, and both share the rest.
///
/// What is not known here stays as it was read, at every level, and is written back.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    top: Map,   // the file's own entries in their order; "graph" only marks its place
    graph: Map, // the same for the graph; "nodes", "links" and "objects" mark theirs
    nodes: Table<Node>,
    objects: Table<Map>,
    owners: Shared<(Name, Name), (), 64>, // each object's node, and the object: finds it from its node
    wires: Wires,
    loose: Arc<[Value]>, // wires without one of their ends: of no use, but the file had them
}

/// One step of a shape's recipe, or of anything else that is worked out.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: Name,
    all: Map,
}

/// From one node's output to another's input.
#[derive(Clone, Debug, PartialEq)]
pub struct Wire {
    pub from: Name,
    pub out: Name,
    pub to: Name,
    pub into: Name,
    all: Map,
}

/// Found from either end, by node and place in the file.
#[derive(Clone, Default)]
struct Wires {
    into: Shared<(Name, u64), Arc<Wire>, 64>,
    from: Shared<(Name, u64), Arc<Wire>, 64>,
    next: u64,
}

impl std::fmt::Debug for Wires {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} wires", self.into.len())
    }
}

impl Wires {
    fn add(&mut self, wire: Wire) {
        self.next += 1;
        let wire = Arc::new(wire);
        self.from.insert_cow((wire.from.clone(), self.next), wire.clone());
        self.into.insert_cow((wire.to.clone(), self.next), wire);
    }

    fn of<'a>(all: &'a Shared<(Name, u64), Arc<Wire>, 64>, node: &str) -> impl Iterator<Item = (u64, &'a Arc<Wire>)> {
        let node = Name::from(node);
        all.range((node.clone(), 0)..=(node, u64::MAX))
            .map(|((_, place), w)| (*place, w))
    }

    fn remove(&mut self, place: u64, wire: &Wire) {
        self.from.remove_cow(&(wire.from.clone(), place));
        self.into.remove_cow(&(wire.to.clone(), place));
    }
}

impl Node {
    pub fn new(kind: &str, settings: Map, at: [f64; 2]) -> Node {
        let mut all = Map::default();
        all.set("type", kind.into());
        all.set("version", 1.into());
        all.set("params", Value::Map(settings));
        all.set("pos", at.into());
        Node { kind: kind.into(), all }
    }

    fn read(value: Value) -> Result<Node> {
        let Value::Map(all) = value else {
            bail!("it is not a group of settings");
        };
        // A layer's change to a node of another file has no type of its own.
        let kind = all.text("type").cloned().unwrap_or_default();
        Ok(Node { kind, all })
    }

    /// What the file says about it, all of it.
    pub fn all(&self) -> &Map {
        &self.all
    }

    /// The value of a setting, when it was ever written down. Otherwise its type's default counts.
    pub fn setting(&self, name: &str) -> Option<&Value> {
        self.all.map("params")?.get(name)
    }

    pub fn set(&mut self, name: &str, value: Value) {
        let mut settings = self.all.map("params").cloned().unwrap_or_default();
        settings.set(name, value);
        self.all.set("params", Value::Map(settings));
    }

    /// Where its card lies in the node editor.
    pub fn at(&self) -> [f64; 2] {
        self.all.get("pos").and_then(Value::numbers).unwrap_or_default()
    }

    pub fn put_at(&mut self, at: [f64; 2]) {
        self.all.set("pos", at.into());
    }
}

impl Wire {
    pub fn new(from: &str, out: &str, to: &str, into: &str) -> Wire {
        let all = [("from", from), ("out", out), ("to", to), ("in", into)]
            .map(|(k, v)| (k.into(), v.into()))
            .into_iter()
            .collect();
        Wire {
            from: from.into(),
            out: out.into(),
            to: to.into(),
            into: into.into(),
            all,
        }
    }

    /// The same wire, with all the file said about it, between other nodes.
    pub fn between(&self, from: &str, to: &str) -> Wire {
        let mut wire = self.clone();
        (wire.from, wire.to) = (from.into(), to.into());
        wire.all.set("from", from.into());
        wire.all.set("to", to.into());
        wire
    }
}

impl Scene {
    /// An empty scene.
    pub fn new() -> Scene {
        let text = include_str!("empty.orrun");
        Scene::read(text).expect("our own file")
    }

    /// Reads a scene file of any format since [`OLDEST`].
    pub fn read(text: &str) -> Result<Scene> {
        let value = Value::read(text.trim_start_matches('\u{feff}'))?;
        let Value::Map(mut top) = value else {
            bail!("it holds no scene");
        };
        // Scenes written by hand have no header, and are read as the newest format.
        if let Some(header) = top.map("format") {
            ensure!(
                header.text("name").is_some_and(|n| &**n == "orrun-scene"),
                "it is not a scene"
            );
            let version = header.get("version").and_then(Value::number).unwrap_or(0.0) as i64;
            ensure!(
                version >= OLDEST,
                "it was saved before December 29, 2026 (format {version}). Orrastra opens scenes since format {OLDEST}"
            );
            // 67 to 68 to 69 only added settings, whose defaults keep an older scene as it was.
        }
        let mut scene = Scene::default();
        if let Some(Value::Map(mut graph)) = top.get("graph").cloned() {
            if let Some(Value::Map(nodes)) = graph.get("nodes") {
                for (name, node) in nodes.iter() {
                    let node = Node::read(node.clone()).with_context(|| format!("node {name}"))?;
                    scene.nodes.set(name, node);
                }
                graph.set("nodes", Value::Null);
            }
            if let Some(Value::Map(objects)) = graph.get("objects") {
                for (name, object) in objects.iter() {
                    let Value::Map(object) = object else {
                        bail!("object {name} is not a group of settings");
                    };
                    scene.put_object(name, object.clone());
                }
                graph.set("objects", Value::Null);
            }
            if let Some(Value::List(links)) = graph.get("links") {
                let mut loose = vec![];
                for link in links.iter() {
                    let end = |name| match link {
                        Value::Map(m) => m.text(name).cloned(),
                        _ => None,
                    };
                    let (Some(from), Some(out), Some(to), Some(into), Value::Map(all)) =
                        (end("from"), end("out"), end("to"), end("in"), link)
                    else {
                        loose.push(link.clone());
                        continue;
                    };
                    scene.wires.add(Wire {
                        from,
                        out,
                        to,
                        into,
                        all: all.clone(),
                    });
                }
                scene.loose = loose.into();
                graph.set("links", Value::Null);
            }
            if !graph.is_empty() {
                top.set("graph", Value::Null);
            }
            scene.graph = graph;
        }
        scene.top = top;
        Ok(scene)
    }

    /// The format of the file it came from, when a newer Orrastra wrote it. What that one added is kept, and not shown.
    pub fn newer(&self) -> Option<i64> {
        let version = self.top.map("format")?.get("version")?.number()? as i64;
        (version > FORMAT).then_some(version)
    }

    /// The file's text. Old files come out in the newest format.
    pub fn write(&self) -> String {
        let mut header = self.top.map("format").cloned().unwrap_or_default();
        header.set("name", "orrun-scene".into());
        header.set("version", self.newer().unwrap_or(FORMAT).into());
        header.set("app", WRITER.as_str().into());
        self.write_with(Value::Map(header))
    }

    fn write_with(&self, header: Value) -> String {
        let mut out = String::new();
        let first = (!matches!(header, Value::Null)).then_some(("format", &header));
        let rest = self.top.iter().map(|(n, v)| (&**n, v)).filter(|(n, _)| *n != "format");
        let all: Vec<_> = first.into_iter().chain(rest).collect();
        group(
            &mut out,
            Some(0),
            ['{', '}'],
            all.into_iter(),
            |out, (name, value), level| {
                quoted(out, name);
                out.push_str(": ");
                match name {
                    "graph" if *value == Value::Null && !self.graph.is_empty() => self.write_graph(out, level),
                    _ => value.write_to(out, level),
                }
            },
        );
        out.push('\n');
        out
    }

    fn write_graph(&self, out: &mut String, level: Option<usize>) {
        group(
            out,
            level,
            ['{', '}'],
            self.graph.iter(),
            |out, (name, value), level| {
                quoted(out, name);
                out.push_str(": ");
                match (&**name, value) {
                    ("nodes", Value::Null) => {
                        let all = self.nodes.in_order();
                        group(out, level, ['{', '}'], all.into_iter(), |out, (name, node), level| {
                            quoted(out, name);
                            out.push_str(": ");
                            Value::Map(node.all.clone()).write_to(out, level);
                        });
                    }
                    ("objects", Value::Null) => {
                        let all = self.objects.in_order();
                        group(out, level, ['{', '}'], all.into_iter(), |out, (name, object), level| {
                            quoted(out, name);
                            out.push_str(": ");
                            Value::Map((**object).clone()).write_to(out, level);
                        });
                    }
                    ("links", Value::Null) => {
                        let mut all: Vec<_> = self.wires.into.into_iter().collect();
                        all.sort_unstable_by_key(|((_, place), _)| *place);
                        let known = all.into_iter().map(|(_, wire)| Value::Map(wire.all.clone()));
                        let all: Vec<_> = known.chain(self.loose.iter().cloned()).collect();
                        group(out, level, ['[', ']'], all.into_iter(), |out, wire, level| {
                            wire.write_to(out, level);
                        });
                    }
                    _ => value.write_to(out, level),
                }
            },
        );
    }

    /// The scene's own settings and everything else outside the graph, by the names of the file.
    pub fn top(&self, name: &str) -> Option<&Value> {
        self.top.get(name).filter(|_| name != "graph")
    }

    pub fn nodes(&self) -> &Table<Node> {
        &self.nodes
    }

    /// The things in the scene by name: which node each is the end of, and whether it is seen.
    pub fn objects(&self) -> &Table<Map> {
        &self.objects
    }

    /// The object that ends in this node.
    pub fn object_of(&self, node: &str) -> Option<&Name> {
        let first = (Name::from(node), Name::from(""));
        let ((of, object), ()) = self.owners.range(first..).next()?;
        (**of == *node).then_some(object)
    }

    /// The node the old editing tools worked on. A scene without objects shows this one alone.
    pub fn display(&self) -> Option<&Name> {
        self.graph.text("display")
    }

    /// The wires that end in a node, in the order they were made.
    pub fn wires_in(&self, node: &str) -> impl Iterator<Item = &Arc<Wire>> {
        Wires::of(&self.wires.into, node).map(|(_, w)| w)
    }

    /// The wires that start from a node.
    pub fn wires_out(&self, node: &str) -> impl Iterator<Item = &Arc<Wire>> {
        Wires::of(&self.wires.from, node).map(|(_, w)| w)
    }

    /// Every wire. For jobs.
    pub fn wires(&self) -> impl Iterator<Item = &Arc<Wire>> {
        self.wires.into.into_iter().map(|(_, w)| w)
    }

    /// The nodes that another version of this scene has otherwise, has with other wires, or lacks, and those it has more. Two that
    /// were made from one another are compared by address, 50,000 nodes in a few milliseconds.
    pub fn differs(&self, other: &Scene) -> BTreeSet<Name> {
        let mut all = BTreeSet::new();
        apart(self.nodes.iter(), other.nodes.iter(), |name| {
            all.insert(name.clone());
        });
        let (ours, theirs) = (&self.wires.into, &other.wires.into);
        apart(ours.into_iter(), theirs.into_iter(), |(node, _)| {
            all.insert(node.clone());
        });
        all
    }

    // What follows changes this copy.

    pub fn set_node(&mut self, name: &str, node: Node) {
        self.has("nodes");
        self.nodes.set(name, node);
    }

    pub fn set_object(&mut self, name: &str, object: Map) {
        self.has("objects");
        self.put_object(name, object);
    }

    fn put_object(&mut self, name: &str, object: Map) {
        self.disown(name);
        let node = object.text("node").cloned();
        self.objects.set(name, object);
        if let (Some(node), Some(name)) = (node, self.objects.name(name)) {
            self.owners.insert_cow((node, name.clone()), ());
        }
    }

    pub fn remove_object(&mut self, name: &str) {
        self.disown(name);
        self.objects.remove(name);
    }

    fn disown(&mut self, name: &str) {
        if let Some(node) = self.objects.get(name).and_then(|o| o.text("node")) {
            self.owners.remove_cow(&(node.clone(), Name::from(name)));
        }
    }

    /// Removes a node with its wires.
    pub fn remove_node(&mut self, name: &str) {
        self.nodes.remove(name);
        let gone: Vec<_> = Wires::of(&self.wires.into, name)
            .chain(Wires::of(&self.wires.from, name))
            .map(|(place, w)| (place, w.clone()))
            .collect();
        for (place, wire) in gone {
            self.wires.remove(place, &wire);
        }
        if self.display().is_some_and(|d| &**d == name) {
            self.graph.take("display");
        }
    }

    pub fn add_wire(&mut self, wire: Wire) {
        self.has("links");
        self.wires.add(wire);
    }

    /// Removes every wire into this input.
    pub fn unplug(&mut self, node: &str, into: &str) {
        let gone: Vec<_> = Wires::of(&self.wires.into, node)
            .filter(|(_, w)| &*w.into == into)
            .map(|(place, w)| (place, w.clone()))
            .collect();
        for (place, wire) in gone {
            self.wires.remove(place, &wire);
        }
    }

    /// Sees to it that the file gets this part of the graph.
    fn has(&mut self, part: &str) {
        if self.graph.get(part).is_none() {
            self.graph.set(part, Value::Null);
        }
        if self.top.get("graph") != Some(&Value::Null) {
            self.top.set("graph", Value::Null);
        }
    }

    /// A name that starts with `like` and is not taken by a node or an object. Looks at few, however many there are.
    pub fn free_name(&self, like: &str) -> String {
        let name = |i: u64| format!("{like}{i}");
        let taken = |i| self.nodes.get(&name(i)).is_some() || self.objects.get(&name(i)).is_some();
        let (mut last_taken, mut free) = (0, 1);
        while taken(free) {
            (last_taken, free) = (free, free * 2);
        }
        while free - last_taken > 1 {
            let half = last_taken + (free - last_taken) / 2;
            if taken(half) { last_taken = half } else { free = half }
        }
        name(free)
    }
}

/// Goes through two sorted lists together, and gives what is in one of them only or is not the same in both.
fn apart<'a, K: Ord + 'a, T: 'a>(
    a: impl Iterator<Item = (&'a K, &'a Arc<T>)>,
    b: impl Iterator<Item = (&'a K, &'a Arc<T>)>,
    mut other: impl FnMut(&K),
) {
    let (mut a, mut b) = (a.peekable(), b.peekable());
    loop {
        let order = match (a.peek(), b.peek()) {
            (Some(x), Some(y)) if std::ptr::eq(x.0, y.0) => Ordering::Equal,
            (Some(x), Some(y)) => x.0.cmp(y.0),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => return,
        };
        let one = if order.is_le() { a.next() } else { None };
        let two = if order.is_ge() { b.next() } else { None };
        match (one, two) {
            (Some(x), Some(y)) if Arc::ptr_eq(x.1, y.1) => {}
            (Some((name, _)), _) | (None, Some((name, _))) => other(name),
            (None, None) => return,
        }
    }
}
