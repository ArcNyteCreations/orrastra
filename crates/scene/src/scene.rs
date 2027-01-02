// SPDX-License-Identifier: GPL-3.0-or-later
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{self, AtomicU64};
use std::sync::{Arc, LazyLock};

use std::collections::HashMap;

use anyhow::{Context, Result, bail, ensure};
use immutable_chunkmap::map::Map as Shared;

use crate::assets::{self, Assets};
use crate::groups::GROUP;
use crate::value::{group, quoted};
use crate::{Action, Collection, Map, Material, Name, Object, Table, Touched, V3, Value, actions, steps};

/// The form files are written in. Every change of it adds a step (`steps`) that makes it from the one before.
pub const FORMAT: i64 = 6;
/// The forms of the old app that open (its docs/SCENE_FORMAT.md). They only added settings, whose defaults keep an older scene
/// as it was.
pub const OLD_APP: std::ops::RangeInclusive<i64> = 67..=69;
const NAME: &str = "orrastra-scene";
pub(crate) const OLD_NAME: &str = "orrun-scene";
/// Who wrote a file: this program and the newest format it knows, so a later one never takes our name for its own.
pub(crate) static WRITER: LazyLock<String> =
    LazyLock::new(|| format!("orrastra {} (format {FORMAT})", env!("CARGO_PKG_VERSION")));

/// Everything a scene file holds. It never changes in place: copy it, change the copy, and both share the rest.
///
/// What is not known here stays as it was read, at every level, and is written back.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub(crate) top: Map,            // the file's own entries in their order; "graph" only marks its place
    pub(crate) graph: Map, // the same for the graph; "nodes", "links", "objects", "collections", "actions" and "materials" mark theirs
    pub(crate) assets: Arc<Assets>, // what the graph says of them, read
    pub(crate) nodes: Table<Node>,
    pub(crate) objects: Table<Object>,
    pub(crate) collections: Table<Collection>,
    pub(crate) actions: Table<Action>,
    pub(crate) materials: Table<Material>,
    of_group: Pairs, // finds the nodes of a group
    of_type: Pairs,  // and those of a type
    // each finds objects: from their node, their parent, their label, their material
    of_node: Pairs,
    of_parent: Pairs,
    of_label: Pairs,
    of_material: Pairs,
    of_paint: Pairs,
    of_collection: Pairs, // the objects right in it
    follows: Pairs,       // under an empty name, those that go along with a part of a shape
    // who uses an action
    acts: Pairs,
    node_acts: Pairs,
    pub(crate) wires: Wires,
    loose: Arc<[Value]>, // wires without one of their ends: of no use, but the file had them
    stamp: u64,          // see `stamp`
    home: Option<Arc<Path>>,
    pub(crate) touched: Option<Box<Touched>>, // most scenes are only read
}

/// Where in a scene something is said.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum User {
    Object(Name),
    Node(Name),
    /// A part of the file, by its name there, such as "lighting".
    Part(Name),
}

/// The type of node that gives the shape of other objects.
pub const OF_OBJECTS: &str = "object_shape";

type Pairs = Shared<(Name, Name), (), 64>;

fn second<'a>(all: &'a Pairs, first: &str) -> impl Iterator<Item = &'a Name> {
    let first = Name::from(first);
    let from = (first.clone(), Name::from(""));
    all.range(from..)
        .take_while(move |((a, _), ())| *a == first)
        .map(|((_, b), ())| b)
}

/// A name without the number that made it unlike others: `Leg` of `Leg.001`.
pub fn stem(label: &str) -> &str {
    match label.rsplit_once('.') {
        Some((head, tail)) if !head.is_empty() && tail.len() >= 3 && tail.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => label,
    }
}

/// One step of a shape's recipe, or of anything else that is worked out.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Its type. [`Node::set_kind`] changes it.
    pub kind: Name,
    pub(crate) all: Map,
}

/// From one node's output to another's input.
#[derive(Clone, Debug, PartialEq)]
pub struct Wire {
    pub from: Name,
    pub out: Name,
    pub to: Name,
    pub into: Name,
    pub(crate) all: Map,
}

/// Found from either end, by node and place in the file.
#[derive(Clone, Default)]
pub(crate) struct Wires {
    pub into: Shared<(Name, u64), Arc<Wire>, 64>,
    from: Shared<(Name, u64), Arc<Wire>, 64>,
    next: u64,
}

impl std::fmt::Debug for Wires {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} wires", self.into.len())
    }
}

impl Wires {
    pub fn add(&mut self, wire: impl Into<Arc<Wire>>) {
        self.put(self.next + 1, wire);
    }

    pub fn put(&mut self, place: u64, wire: impl Into<Arc<Wire>>) {
        self.next = self.next.max(place);
        let wire = wire.into();
        self.from.insert_cow((wire.from.clone(), place), wire.clone());
        self.into.insert_cow((wire.to.clone(), place), wire);
    }

    fn of<'a>(all: &'a Shared<(Name, u64), Arc<Wire>, 64>, node: &str) -> impl Iterator<Item = (u64, &'a Arc<Wire>)> {
        let node = Name::from(node);
        all.range((node.clone(), 0)..=(node, u64::MAX))
            .map(|((_, place), w)| (*place, w))
    }

    pub fn remove(&mut self, place: u64, wire: &Wire) {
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

    pub(crate) fn read(value: Value) -> Result<Node> {
        match value {
            Value::Map(all) => Ok(Node::of(all)),
            _ => bail!("it is not a group of settings"),
        }
    }

    pub(crate) fn of(all: Map) -> Node {
        // A layer's change to a node of another file has no type of its own.
        let kind = all.text("type").cloned().unwrap_or_default();
        Node { kind, all }
    }

    /// What the file says about it, all of it.
    pub fn all(&self) -> &Map {
        &self.all
    }

    /// Makes it a node of another type, in the file too. Its settings stay as they are.
    pub fn set_kind(&mut self, kind: &str) {
        self.kind = kind.into();
        self.all.set("type", kind.into());
    }

    /// The version of its type, which counts for an asset.
    pub fn version(&self) -> i64 {
        self.all.get("version").and_then(Value::number).unwrap_or(1.0) as i64
    }

    /// Writes something down beside its settings; null takes it away.
    pub fn put(&mut self, name: &str, value: Value) {
        self.all.put(name, value);
    }

    /// Whether it is left out: what comes in goes on as it is.
    pub fn muted(&self) -> bool {
        self.all.map("flags").and_then(|f| f.get("bypass")) == Some(&Value::Bool(true))
    }

    /// The value of a setting, when it was ever written down. Otherwise its type's default counts.
    pub fn setting(&self, name: &str) -> Option<&Value> {
        self.all.map("params")?.get(name)
    }

    /// The keys it uses.
    pub fn action(&self) -> Option<&Name> {
        self.all.text("action")
    }

    /// Changes anything the file says about it, but for its type.
    pub fn set_all(&mut self, name: &str, value: Value) {
        debug_assert!(name != "type");
        match value {
            Value::Null => drop(self.all.take(name)),
            value => self.all.set(name, value),
        }
    }

    pub fn has_expression(&self, setting: &str) -> bool {
        crate::objects::has_expression(&self.all, setting)
    }

    pub fn locked(&self, setting: &str) -> bool {
        crate::objects::locked(&self.all, setting)
    }

    pub fn lock(&mut self, setting: &str, on: bool) {
        crate::objects::lock(&mut self.all, setting, on);
    }

    pub fn set(&mut self, name: &str, value: Value) {
        let mut settings = self.all.map("params").cloned().unwrap_or_default();
        settings.set(name, value);
        self.all.set("params", Value::Map(settings));
    }

    /// Takes a setting away, so that its type's default counts.
    pub fn unset(&mut self, name: &str) {
        let mut settings = self.all.map("params").cloned().unwrap_or_default();
        settings.take(name);
        self.all.set("params", Value::Map(settings));
    }

    /// Writes something beside its settings, or takes it away.
    pub fn keep(&mut self, name: &str, value: Option<Value>) {
        match value {
            Some(value) => self.all.set(name, value),
            None => drop(self.all.take(name)),
        }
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

    /// None when one of its ends is missing.
    pub(crate) fn read(all: Map) -> Option<Wire> {
        let end = |name| all.text(name).cloned();
        Some(Wire {
            from: end("from")?,
            out: end("out")?,
            to: end("to")?,
            into: end("in")?,
            all,
        })
    }

    /// What the file says about it, all of it.
    pub fn all(&self) -> &Map {
        &self.all
    }

    /// Writes something down about it; null takes it away.
    pub fn put(&mut self, name: &str, value: Value) {
        self.all.put(name, value);
    }

    /// Whether it counts as not there.
    pub fn muted(&self) -> bool {
        self.all.get("muted") == Some(&Value::Bool(true))
    }

    /// What the node was called that it came from, when that was deleted.
    pub fn lost(&self) -> Option<&Name> {
        self.all.text("lost")
    }

    /// The same wire, with all the file said about it, between other nodes.
    pub fn between(&self, from: &str, to: &str) -> Wire {
        self.joining((from, &self.out), (to, &self.into))
    }

    /// The same from this node's output to that one's input.
    pub fn joining(&self, from: (&str, &str), to: (&str, &str)) -> Wire {
        let mut wire = Wire {
            all: self.all.clone(),
            ..Wire::new(from.0, from.1, to.0, to.1)
        };
        for (end, name) in [("from", from.0), ("out", from.1), ("to", to.0), ("in", to.1)] {
            wire.all.set(end, name.into());
        }
        wire
    }
}

impl Scene {
    /// An empty scene.
    pub fn new() -> Scene {
        let text = include_str!("empty.orrastra");
        Scene::read(text).expect("our own file")
    }

    /// Reads a scene file: our own, or one of the old app since format 67.
    pub fn read(text: &str) -> Result<Scene> {
        let value = Value::read(text.trim_start_matches('\u{feff}'))?;
        let Value::Map(mut top) = value else {
            bail!("it holds no scene");
        };
        // Scenes written by hand have no header, and are read as the newest format.
        if let Some(header) = top.map("format").cloned() {
            let version = header.get("version").and_then(Value::number).unwrap_or(0.0) as i64;
            match header.text("name").map(|n| &**n) {
                Some(NAME) => top = steps::up_from(version, top),
                Some(OLD_NAME) => {
                    ensure!(
                        version >= *OLD_APP.start(),
                        "it was saved before December 29, 2026 (format {version}). Orrastra opens scenes since format {}",
                        OLD_APP.start()
                    );
                    ensure!(
                        version <= *OLD_APP.end(),
                        "it was saved by a later version of the old app (format {version}) than Orrastra knows"
                    );
                    top = steps::from_old_app(top);
                    top.set("format", Value::Null); // what the old app said about itself is over; its place in the file stays
                    top = steps::up_from(1, top);
                }
                _ => bail!("it is not a scene"),
            }
        }
        Scene::of(top)
    }

    /// Reads a scene that this Orrastra or an earlier one wrote into a journal: in the format it has, so that changes in that format fit.
    /// [`Scene::brought_up`] comes after them.
    pub fn read_as_it_is(text: &str) -> Result<Scene> {
        match Value::read(text)? {
            Value::Map(top) => Scene::of(top),
            _ => bail!("it holds no scene"),
        }
    }

    /// The same scene in the newest format.
    pub fn brought_up(self) -> Result<Scene> {
        match self.top.map("format") {
            Some(header) if self.format() < FORMAT => Scene::read(&self.write_with(Value::Map(header.clone()))),
            _ => Ok(self),
        }
    }

    fn format(&self) -> i64 {
        let version = self.top.map("format").and_then(|f| f.get("version"));
        version.and_then(Value::number).map_or(FORMAT, |v| v as i64)
    }

    fn of(mut top: Map) -> Result<Scene> {
        let mut scene = Scene::default();
        if let Some(Value::Map(mut graph)) = top.get("graph").cloned() {
            if let Some(Value::Map(nodes)) = graph.get("nodes") {
                for (name, node) in nodes.iter() {
                    let node = Node::read(node.clone()).with_context(|| format!("node {name}"))?;
                    scene.put_node(name, node);
                }
                graph.set("nodes", Value::Null);
            }
            if let Some(Value::Map(objects)) = graph.get("objects") {
                for (name, object) in objects.iter() {
                    let Value::Map(object) = object else {
                        bail!("object {name} is not a group of settings");
                    };
                    scene.put_object(name, Object::read(object.clone()));
                }
                graph.set("objects", Value::Null);
            }
            if let Some(Value::Map(actions)) = graph.get("actions") {
                for (name, action) in actions.iter() {
                    let Value::Map(action) = action else {
                        bail!("action {name} is not a group of settings");
                    };
                    scene.actions.set(name, Action::read(action.clone()));
                }
                graph.set("actions", Value::Null);
            }
            if let Some(Value::Map(materials)) = graph.get("materials") {
                for (name, material) in materials.iter() {
                    let Value::Map(material) = material else {
                        bail!("material {name} is not a group of settings");
                    };
                    scene.materials.set(name, Material::read(material.clone()));
                }
                graph.set("materials", Value::Null);
            }
            if let Some(collections) = graph.get("collections") {
                let Value::Map(collections) = collections else {
                    bail!("its collections are not a group of settings");
                };
                for (name, collection) in collections.iter() {
                    let Value::Map(collection) = collection else {
                        bail!("collection {name} is not a group of settings");
                    };
                    scene.collections.set(name, Collection::read(collection.clone()));
                }
                graph.set("collections", Value::Null);
            }
            if let Some(Value::List(links)) = graph.get("links") {
                let mut loose = vec![];
                for link in links.iter() {
                    let wire = match link {
                        Value::Map(all) => Wire::read(all.clone()),
                        _ => None,
                    };
                    match wire {
                        Some(wire) => scene.wires.add(wire),
                        None => loose.push(link.clone()),
                    }
                }
                scene.loose = loose.into();
                graph.set("links", Value::Null);
            }
            if !graph.is_empty() {
                top.set("graph", Value::Null);
            }
            scene.assets = assets::read(graph.map("assets")).into();
            scene.graph = graph;
        }
        scene.top = top;
        Ok(scene)
    }

    /// The format of the file it came from, when a newer Orrastra wrote it. What that one added is kept, and not shown.
    pub fn newer(&self) -> Option<i64> {
        Some(self.format()).filter(|version| *version > FORMAT)
    }

    /// The file's text, always in the newest format.
    pub fn write(&self) -> String {
        let mut header = self.top.map("format").cloned().unwrap_or_default();
        header.set("name", NAME.into());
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
                            Value::Map(object.all().clone()).write_to(out, level);
                        });
                    }
                    ("actions", Value::Null) => {
                        let all = self.actions.in_order();
                        group(out, level, ['{', '}'], all.into_iter(), |out, (name, action), level| {
                            quoted(out, name);
                            out.push_str(": ");
                            Value::Map(action.all().clone()).write_to(out, level);
                        });
                    }
                    ("materials", Value::Null) => {
                        let all = self.materials.in_order();
                        group(out, level, ['{', '}'], all.into_iter(), |out, (name, one), level| {
                            quoted(out, name);
                            out.push_str(": ");
                            Value::Map(one.all().clone()).write_to(out, level);
                        });
                    }
                    ("collections", Value::Null) => {
                        let all = self.collections.in_order();
                        group(out, level, ['{', '}'], all.into_iter(), |out, (name, one), level| {
                            quoted(out, name);
                            out.push_str(": ");
                            Value::Map(one.all().clone()).write_to(out, level);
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

    /// What the graph has besides nodes, wires, objects and collections: "assets", nodes that are made of nodes, and "nets", the
    /// frames around nodes.
    pub fn graph_part(&self, name: &str) -> Option<&Map> {
        self.graph.map(name)
    }

    pub(crate) fn set_graph_part(&mut self, name: &str, what: Map) {
        if !what.is_empty() || self.graph.get(name).is_some() {
            self.set_graph(name, Value::Map(what));
        }
    }

    /// Takes everything out of the graph.
    pub(crate) fn graph_clear(&mut self) {
        let empty = Scene::default();
        let top = std::mem::take(&mut self.top);
        *self = Scene { top, ..empty };
    }

    /// The 3D cursor: where it is, and how it is turned, in degrees. None while nobody has set it.
    pub fn cursor(&self) -> Option<(V3, V3)> {
        self.stands("cursor")
    }

    /// The work plane, in the same way: Z points out of it. None while it is the floor.
    pub fn plane(&self) -> Option<(V3, V3)> {
        self.stands("plane")
    }

    fn stands(&self, name: &str) -> Option<(V3, V3)> {
        let Value::Map(all) = self.top(name)? else {
            return None;
        };
        let get = |name| all.get(name).and_then(Value::numbers).unwrap_or_default();
        Some((get("location"), get("rotation")))
    }

    /// Two scenes with the same stamp have the same nodes, wires, objects and actions, so what was worked out from them still holds.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The folder that its file is in. Nothing of it is written down.
    pub fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    pub fn set_home(&mut self, folder: Option<&Path>) {
        self.home = folder.map(Into::into);
    }

    /// For a scene that is made anew and has the same nodes, wires, objects and actions as another.
    pub(crate) fn take_stamp(&mut self, same: &Scene) {
        self.stamp = same.stamp;
    }

    pub(crate) fn new_stamp(&mut self) {
        static LAST: AtomicU64 = AtomicU64::new(0); // 0 is the empty scene
        self.stamp = LAST.fetch_add(1, atomic::Ordering::Relaxed) + 1;
    }

    pub fn nodes(&self) -> &Table<Node> {
        &self.nodes
    }

    /// The things in the scene, by id.
    pub fn objects(&self) -> &Table<Object> {
        &self.objects
    }

    /// The keys of everything, by id.
    pub fn actions(&self) -> &Table<Action> {
        &self.actions
    }

    /// What objects are made of, by id.
    pub fn materials(&self) -> &Table<Material> {
        &self.materials
    }

    /// The objects that name a material.
    pub fn objects_made_of(&self, material: &str) -> impl Iterator<Item = &Name> {
        second(&self.of_material, material)
    }

    /// The objects that use an action.
    pub fn objects_acting(&self, action: &str) -> impl Iterator<Item = &Name> {
        second(&self.acts, action)
    }

    /// The nodes that use an action.
    pub fn nodes_acting(&self, action: &str) -> impl Iterator<Item = &Name> {
        second(&self.node_acts, action)
    }

    /// The nodes that read other objects by their ids.
    pub fn nodes_of_objects(&self) -> impl Iterator<Item = &Name> {
        self.nodes_typed(OF_OBJECTS)
    }

    /// Which settings of a node or an object change by themselves: with keys, or by an expression. `all` is what the file says
    /// about it.
    pub fn driven<'a>(&'a self, all: &'a Map) -> Vec<&'a str> {
        let action = all.text("action").and_then(|a| self.actions.full(a)).map(|(_, a)| a);
        let mut driven: Vec<&str> = action.map(Action::settings).unwrap_or_default();
        for (path, _) in all.map("expr").into_iter().flat_map(|e| e.iter()) {
            let setting = actions::setting_of(path);
            if !driven.contains(&setting) {
                driven.push(setting);
            }
        }
        driven.sort_unstable();
        driven
    }

    /// The objects that show what this node makes.
    pub fn objects_of(&self, node: &str) -> impl Iterator<Item = &Name> {
        second(&self.of_node, node)
    }

    /// The objects whose topmost layer of paint this node is.
    pub fn painted_by(&self, node: &str) -> impl Iterator<Item = &Name> {
        second(&self.of_paint, node)
    }

    /// Whether any object has paint.
    pub fn has_paint(&self) -> bool {
        self.of_paint.len() > 0
    }

    /// The objects that go along with this one, without theirs.
    pub fn children(&self, object: &str) -> impl Iterator<Item = &Name> {
        second(&self.of_parent, object)
    }

    /// The objects that go along with a face, an edge, a point or a hole of their parent, and those whose origin does with one of
    /// their own shape.
    pub fn followers(&self) -> impl Iterator<Item = &Name> {
        second(&self.follows, "")
    }

    /// The objects people call this.
    pub fn called(&self, label: &str) -> impl Iterator<Item = &Name> {
        second(&self.of_label, label)
    }

    /// What people call an object, or a node by its id.
    pub fn label<'a>(&'a self, id: &'a Name) -> &'a Name {
        self.objects.get(id).and_then(|o| o.label()).unwrap_or(id)
    }

    /// The groups objects are in, by id. They move nothing. Their order is the one the person gave them.
    pub fn collections(&self) -> &Table<Collection> {
        &self.collections
    }

    /// A collection, the one it is in, and so on. Ends also where a broken file goes round in a circle.
    pub fn collection_line<'a>(&'a self, collection: &str) -> impl Iterator<Item = (&'a Name, &'a Collection)> {
        let mut next = self.collections.full(collection);
        let up = std::iter::from_fn(move || {
            let now = next?;
            next = now.1.parent().and_then(|p| self.collections.full(p));
            Some(now)
        });
        up.take(self.collections.len())
    }

    /// The objects in a collection and in those inside it, hidden ones too, in the order of their ids. Goes through all collections.
    pub fn members(&self, collection: &str) -> impl Iterator<Item = (&Name, &Arc<Object>)> {
        let is_in = |id: &&Name| self.collection_line(id).any(|(id, _)| **id == *collection);
        let all = self.collections.iter().map(|(id, _)| id);
        let all = all.filter(|_| !collection.is_empty()).filter(is_in);
        let all: BTreeSet<&Name> = all.flat_map(|id| second(&self.of_collection, id)).collect();
        all.into_iter().filter_map(|id| Some((id, self.objects.get(id)?)))
    }

    /// Whether an object is seen in the "view" or a "render", or "selectable": its own switches, and one of its collections at
    /// least has to let it.
    pub fn shows(&self, object: &Object, what: &str) -> bool {
        if !object.is(what) || what == "view" && !object.is("viewport") {
            return false;
        }
        let mut known = object.collections().filter(|c| self.collections.get(c).is_some());
        let lets = |id: &str| self.collection_line(id).all(|(_, c)| c.lets(what));
        known.next().is_none_or(|first| lets(first) || known.any(lets))
    }

    /// The same for many objects: every collection is looked at once, however many are in it.
    pub fn all_shown(&self, what: &str) -> impl Fn(&Object) -> bool {
        let all = self.collections.iter();
        let lets = |id: &str| self.collection_line(id).all(|(_, c)| c.lets(what));
        let lets: HashMap<&str, bool> = all.map(|(id, _)| (&**id, lets(id))).collect();
        move |object| {
            if !object.is(what) || what == "view" && !object.is("viewport") {
                return false;
            }
            let mut known = object.collections().filter_map(|c| lets.get(c));
            known.next().is_none_or(|first| *first || known.any(|c| *c))
        }
    }

    /// Whether an object can't be picked in the view because somebody said so: not because it is hidden or excluded.
    pub fn is_locked(&self, object: &Object) -> bool {
        let mut known = object.collections().filter(|c| self.collections.get(c).is_some());
        let lets = |id: &str| self.collection_line(id).all(|(_, c)| c.is("selectable"));
        !object.is("selectable") || known.next().is_some_and(|first| !lets(first) && !known.any(lets))
    }

    /// A label no object has yet: `Leg`, then `Leg.001`. Copying `Leg.001` goes on from `Leg`. Looks at few, however many there are.
    pub fn free_label(&self, like: &str) -> String {
        let taken = |label: &str| self.called(label).next().is_some();
        if !taken(like) {
            return like.to_owned();
        }
        let stem = stem(like);
        let name = |i: u64| format!("{stem}.{i:03}");
        let (mut last_taken, mut free) = (0, 1);
        while taken(&name(free)) {
            (last_taken, free) = (free, free * 2);
        }
        while free - last_taken > 1 {
            let half = last_taken + (free - last_taken) / 2;
            if taken(&name(half)) {
                last_taken = half
            } else {
                free = half
            }
        }
        name(free)
    }

    /// The node the old editing tools worked on. A scene without objects shows this one alone.
    pub fn display(&self) -> Option<&Name> {
        self.graph.text("display")
    }

    /// What else the graph says, by the names of the file: "nets", "boxes", "notes", "assets" and more. Not its nodes, wires
    /// and objects, which are read.
    pub fn graph(&self, name: &str) -> Option<&Value> {
        self.graph.get(name).filter(|v| **v != Value::Null)
    }

    /// The wires that end in a node, in the order they were made.
    pub fn wires_in(&self, node: &str) -> impl Iterator<Item = &Arc<Wire>> {
        Wires::of(&self.wires.into, node).map(|(_, w)| w)
    }

    /// The wires that start from a node.
    pub fn wires_out(&self, node: &str) -> impl Iterator<Item = &Arc<Wire>> {
        Wires::of(&self.wires.from, node).map(|(_, w)| w)
    }

    /// The node and what it is made from, nearest first. No more than `most`. Where assets are opened up, those inside instead of
    /// the assets.
    pub fn steps(&self, node: &Name, most: usize) -> Vec<Name> {
        let mut all = vec![self.giver(node, None).0.clone()];
        let mut at = 0;
        while at < all.len() && all.len() < most {
            let node = all[at].clone();
            for wire in self.wires_in(&node) {
                let (from, _) = self.giver(&wire.from, Some(&wire.out));
                if all.len() < most && !all.contains(from) {
                    all.push(from.clone());
                }
            }
            at += 1;
        }
        all
    }

    /// How big an object is along its own axes, its parents left out. None where that takes working the shape out, as with keys on
    /// it.
    pub fn dimensions(&self, object: &Object) -> Option<V3> {
        let node = object.node()?;
        let ((low, high), opened) = match self.bounds_here(node) {
            Some(bounds) => (bounds, None),
            None => {
                let opened = self.with_assets_opened()?;
                (opened.bounds_here(node)?, Some(opened))
            }
        };
        let scene = opened.as_ref().unwrap_or(self);
        let mut steps = scene.steps(node, 100).into_iter().filter_map(|n| scene.nodes.get(&n));
        if steps.any(|n| !scene.driven(n.all()).is_empty()) {
            return None;
        }
        Some(object.size_of((low, high)))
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
        apart(self.actions.iter(), other.actions.iter(), |action| {
            all.extend(self.nodes_acting(action).cloned());
        });
        let (ours, theirs) = (&self.wires.into, &other.wires.into);
        apart(ours.into_iter(), theirs.into_iter(), |(node, _)| {
            all.insert(node.clone());
        });
        all
    }

    /// The same by what was noted since [`Scene::take_touched`]: at least what differs from any version since then, found without
    /// looking through the scene.
    pub fn touched_nodes(&self) -> Vec<Name> {
        let Some(touched) = &self.touched else { return vec![] };
        let wired = touched.wires.iter().map(|(node, _)| node);
        let acting = touched.actions.iter().flat_map(|action| self.nodes_acting(action));
        let all: BTreeSet<&Name> = touched.nodes.iter().chain(wired).chain(acting).collect();
        all.into_iter().cloned().collect()
    }

    /// The same for objects, collections, the scene's own settings by the names of the file, with the parts of its graph beside the
    /// nodes, actions, and materials. An object whose keys are others is another one too.
    pub fn differs_beside(&self, other: &Scene) -> [BTreeSet<Name>; 5] {
        let mut all = [const { BTreeSet::new() }; 5];
        apart(self.objects.iter(), other.objects.iter(), |id| {
            all[0].insert(id.clone());
        });
        apart(self.collections.iter(), other.collections.iter(), |id| {
            all[1].insert(id.clone());
        });
        apart(self.actions.iter(), other.actions.iter(), |action| {
            all[0].extend(self.objects_acting(action).cloned());
            all[3].insert(action.clone());
        });
        apart(self.materials.iter(), other.materials.iter(), |id| {
            all[4].insert(id.clone());
        });
        let names = self.top.iter().chain(other.top.iter()).map(|(name, _)| name);
        all[2].extend(
            names
                .filter(|n| ***n != *"graph" && self.top(n) != other.top(n))
                .cloned(),
        );
        let parts = ["assets", "nets"].into_iter();
        all[2].extend(
            parts
                .filter(|n| self.graph_part(n) != other.graph_part(n))
                .map(Name::from),
        );
        all
    }

    /// The scene with other things in place of some that it says, anywhere: `how` is asked about every value, and gives them.
    pub(crate) fn changed(&self, but: &[&str], how: &mut dyn FnMut(&User, &Value) -> Option<Value>) -> Scene {
        let mut new = self.clone();
        new.new_stamp();
        for (id, node) in self.nodes.iter() {
            let user = User::Node(id.clone());
            if let Some(all) = node.all.changed(but, &mut |v| how(&user, v)) {
                let kind = node.kind.clone();
                new.put_node(id, Node { kind, all });
            }
        }
        for (id, object) in self.objects.iter() {
            let user = User::Object(id.clone());
            if let Some(all) = object.all().changed(but, &mut |v| how(&user, v)) {
                new.put_object(id, Object::read(all));
            }
        }
        let user = User::Part("collections".into());
        for (id, collection) in self.collections.iter() {
            if let Some(all) = collection.all().changed(but, &mut |v| how(&user, v)) {
                new.collections.set(id, Collection::read(all));
            }
        }
        let user = User::Part("actions".into());
        for (id, action) in self.actions.iter() {
            if let Some(all) = action.all().changed(but, &mut |v| how(&user, v)) {
                new.actions.set(id, Action::read(all));
            }
        }
        let user = User::Part("materials".into());
        for (id, material) in self.materials.iter() {
            if let Some(all) = material.all().changed(but, &mut |v| how(&user, v)) {
                new.materials.set(id, Material::read(all));
            }
        }
        for (own, all) in [(&mut new.top, &self.top), (&mut new.graph, &self.graph)] {
            for (name, value) in all.iter().filter(|(name, _)| !but.contains(&&***name)) {
                let user = User::Part(name.clone());
                if let Some(value) = value.changed(but, &mut |v| how(&user, v)) {
                    own.set(name, value);
                }
            }
        }
        if new.graph.get("assets") != self.graph.get("assets") {
            new.read_assets();
        }
        new
    }

    /// Every text outside nodes, objects and collections.
    pub(crate) fn each_text(&self, but: &[&str], how: &mut dyn FnMut(&str)) {
        for (_, value) in self
            .top
            .iter()
            .chain(self.graph.iter())
            .filter(|(name, _)| !but.contains(&&***name))
        {
            value.changed(but, &mut |v| {
                v.text().into_iter().for_each(&mut *how);
                None
            });
        }
    }

    // What follows changes this copy.

    pub fn set_node(&mut self, name: &str, node: Node) {
        self.has("nodes");
        self.touched.get_or_insert_default().nodes.push(name.into());
        self.put_node(name, node);
    }

    pub(crate) fn put_node(&mut self, id: &str, node: impl Into<Arc<Node>>) {
        let node = node.into();
        self.new_stamp();
        self.ends_for(id, Some(&node));
        self.nodes.set(id, node);
    }

    /// The same at a place in the order, or gone.
    pub(crate) fn put_node_at(&mut self, id: &str, what: Option<(u64, Node)>) {
        self.ends_for(id, what.as_ref().map(|(_, node)| node));
        self.nodes.put(id, what);
    }

    /// Writes down which type and group a node is about to have and which action it is about to use, in place of those it has.
    fn ends_for(&mut self, id: &str, new: Option<&Node>) {
        let of = |n: &Node| [Some(n.kind.clone()), n.all.text(GROUP).cloned(), n.action().cloned()];
        let old = self.nodes.get(id).map(|n| of(n)).unwrap_or_default();
        let new = new.map(of).unwrap_or_default();
        if old == new {
            return;
        }
        let id = self.nodes.name(id).cloned().unwrap_or_else(|| id.into());
        let all = [&mut self.of_type, &mut self.of_group, &mut self.node_acts];
        for ((all, old), new) in all.into_iter().zip(old).zip(new) {
            if old != new {
                old.map(|old| all.remove_cow(&(old, id.clone())));
                new.map(|new| all.insert_cow((new, id.clone()), ()));
            }
        }
    }

    /// The nodes that are in a group themselves, not in one inside it.
    pub fn nodes_of(&self, group: &str) -> impl Iterator<Item = &Name> {
        second(&self.of_group, group)
    }

    /// The nodes of this type.
    pub fn nodes_typed(&self, kind: &str) -> impl Iterator<Item = &Name> {
        second(&self.of_type, kind)
    }

    /// Writes keys down, or takes them away.
    pub fn set_action(&mut self, id: &str, action: Option<Action>) {
        self.new_stamp();
        self.touched.get_or_insert_default().actions.push(id.into());
        match action {
            Some(action) => {
                self.has("actions");
                self.actions.set(id, action);
            }
            None => drop(self.actions.remove(id)),
        }
    }

    pub fn set_object(&mut self, id: &str, object: Object) {
        self.has("objects");
        self.touched.get_or_insert_default().objects.push(id.into());
        self.put_object(id, object);
    }

    /// Changes many objects at once, which is far quicker than one after the other. Not their node, parent, label, material or
    /// paint, by which they are found. `how` says None for one that stays as it is. Gives about how many bytes keeping both scenes costs; 0
    /// when nothing changed.
    pub fn change_objects(&mut self, ids: &[Name], how: impl Fn(&Object) -> Option<Object>) -> usize {
        let (mut bytes, mut regroups) = (0, false);
        self.new_stamp();
        self.touched.get_or_insert_default().objects.extend_from_slice(ids);
        let before = self.objects.clone();
        self.objects.change(ids, |old| {
            let new = how(old).filter(|new| new != old)?;
            let found_by =
                |o: &Object| [o.node(), o.parent(), o.label(), o.material(), o.paint()].map(Option::<&Name>::cloned);
            debug_assert!(found_by(old) == found_by(&new));
            regroups |= !old.collections().eq(new.collections());
            bytes += 128 + 2 * size_of::<Value>() * new.all().len(); // nearly all names and values are shared
            Some(new)
        });
        let regrouped = if regroups { ids } else { &[] };
        for (id, old) in regrouped.iter().filter_map(|id| Some((id, before.get(id)?))) {
            let new = self.objects.get(id).expect("it was only changed").clone();
            for collection in old.collections() {
                self.of_collection.remove_cow(&(collection.into(), id.clone()));
            }
            for collection in new.collections() {
                self.of_collection.insert_cow((collection.into(), id.clone()), ());
            }
        }
        bytes
    }

    fn put_object(&mut self, id: &str, object: Object) {
        self.forget(id, Some(&object));
        self.new_stamp();
        self.objects.set(id, object);
        self.find(id);
    }

    /// The same at a place in the order, or gone.
    pub(crate) fn put_object_at(&mut self, id: &str, what: Option<(u64, Object)>) {
        self.forget(id, what.as_ref().map(|(_, object)| object));
        self.objects.put(id, what);
        self.find(id);
    }

    /// Writes down what finds an object.
    fn find(&mut self, id: &str) {
        let Some((id, object)) = self.objects.full(id) else {
            return;
        };
        let id = id.clone();
        let new = [
            object.node().cloned(),
            object.parent().cloned(),
            object.label().cloned(),
            object.action().cloned(),
            object.material().cloned(),
            object.paint().cloned(),
            object.follows_part().then(Name::default),
        ];
        let all = [
            &mut self.of_node,
            &mut self.of_parent,
            &mut self.of_label,
            &mut self.acts,
            &mut self.of_material,
            &mut self.of_paint,
            &mut self.follows,
        ];
        for (all, first) in all.into_iter().zip(new) {
            if let Some(key) = first.map(|f| (f, id.clone()))
                && all.get(&key).is_none()
            {
                all.insert_cow(key, ());
            }
        }
        for collection in object.collections() {
            let key = (collection.into(), id.clone());
            if self.of_collection.get(&key).is_none() {
                self.of_collection.insert_cow(key, ());
            }
        }
    }

    pub fn remove_object(&mut self, id: &str) {
        self.touched.get_or_insert_default().objects.push(id.into());
        self.forget(id, None);
        self.new_stamp();
        self.objects.remove(id);
    }

    /// Takes out what finds the object as it was, but for what still holds for the new one.
    fn forget(&mut self, id: &str, new: Option<&Object>) {
        let Some((id, old)) = self.objects.full(id) else { return };
        let id = id.clone();
        let ends = |o: &Object| {
            [
                o.node().cloned(),
                o.parent().cloned(),
                o.label().cloned(),
                o.action().cloned(),
                o.material().cloned(),
                o.paint().cloned(),
                o.follows_part().then(Name::default),
            ]
        };
        let stays = |c: &&str| new.is_some_and(|new| new.collections().any(|n| n == *c));
        for collection in old.collections().filter(|c| !stays(c)) {
            self.of_collection.remove_cow(&(collection.into(), id.clone()));
        }
        let (old, new) = (ends(old), new.map(ends).unwrap_or_default());
        let all = [
            &mut self.of_node,
            &mut self.of_parent,
            &mut self.of_label,
            &mut self.acts,
            &mut self.of_material,
            &mut self.of_paint,
            &mut self.follows,
        ];
        for ((all, old), new) in all.into_iter().zip(old).zip(new) {
            if old != new
                && let Some(old) = old
            {
                all.remove_cow(&(old, id.clone()));
            }
        }
    }

    /// Writes down what a collection is, or takes it away.
    pub fn set_collection(&mut self, id: &str, what: Option<Collection>) {
        self.has("collections");
        self.touched.get_or_insert_default().collections.push(id.into());
        match what {
            Some(what) => self.collections.set(id, what),
            None => drop(self.collections.remove(id)),
        }
    }

    /// Writes down what a material is, or takes it away. Nothing that is worked out hangs on it.
    pub fn set_material(&mut self, id: &str, what: Option<Material>) {
        self.has("materials");
        self.touched.get_or_insert_default().materials.push(id.into());
        match what {
            Some(what) => self.materials.set(id, what),
            None => drop(self.materials.remove(id)),
        }
    }

    /// Changes the order of objects by hand: these come just before that one, or last.
    pub fn order_objects(&mut self, objects: &[Name], before: Option<&str>) -> usize {
        let placed = self.objects.put_before(objects, before);
        let all = placed > objects.len(); // there was no room, and everything got a new place
        let touched = &mut self.touched.get_or_insert_default().objects;
        match all {
            true => touched.extend(self.objects.iter().map(|(id, _)| id.clone())),
            false => touched.extend_from_slice(objects),
        }
        placed
    }

    /// The same for collections.
    pub fn order_collections(&mut self, collections: &[Name], before: Option<&str>) -> usize {
        let touched = &mut self.touched.get_or_insert_default().collections;
        touched.extend(self.collections.iter().map(|(id, _)| id.clone())); // there are never many
        self.collections.put_before(collections, before)
    }

    /// Changes one of the scene's own settings: its units, the 3D cursor.
    pub fn set_top(&mut self, name: &str, value: Value) {
        debug_assert!(name != "graph" && name != "format");
        self.top.set(name, value);
    }

    pub fn take_top(&mut self, name: &str) -> Option<Value> {
        self.top.take(name)
    }

    /// Removes a node with its wires. Only one to an input that [`Socket::keeps_places`] stays, with the name of what was lost.
    pub fn remove_node(&mut self, name: &str) {
        let title = self.title(name);
        self.new_stamp();
        self.touched.get_or_insert_default().nodes.push(name.into());
        self.ends_for(name, None);
        self.nodes.remove(name);
        let gone: Vec<_> = Wires::of(&self.wires.into, name)
            .chain(Wires::of(&self.wires.from, name))
            .map(|(place, w)| (place, w.clone()))
            .collect();
        for (place, wire) in gone {
            self.touched
                .get_or_insert_default()
                .wires
                .push((wire.to.clone(), place));
            self.wires.remove(place, &wire);
            if self.keeps_places(&wire) {
                let mut lost = (*wire).clone();
                lost.all.set("lost", title.as_str().into());
                self.wires.put(place, lost);
            }
        }
        if self.display().is_some_and(|d| &**d == name) {
            self.graph.take("display");
        }
    }

    pub fn add_wire(&mut self, wire: Wire) {
        self.has("links");
        self.new_stamp();
        self.touched
            .get_or_insert_default()
            .wires
            .push((wire.to.clone(), self.wires.next + 1));
        self.wires.add(wire);
    }

    /// Whether a wire goes to something that keeps the places of what comes in there when it is lost.
    fn keeps_places(&self, wire: &Wire) -> bool {
        let to = self.nodes.get(&wire.to).and_then(|to| self.kind(to));
        to.is_some_and(|to| to.inputs.iter().any(|i| i.id == wire.into && i.keeps_places()))
    }

    /// Puts a wire in the place of one into the same input whose start is lost: the first one, or none but the one at `place`.
    /// Says whether there was one.
    pub fn replace_lost(&mut self, wire: Wire, place: Option<usize>) -> bool {
        let lost = Wires::of(&self.wires.into, &wire.to)
            .filter(|(_, w)| w.into == wire.into)
            .enumerate()
            .filter(|(i, _)| place.is_none_or(|place| place == *i))
            .map(|(_, one)| one)
            .find(|(_, w)| self.nodes.get(&w.from).is_none())
            .map(|(place, w)| (place, w.clone()));
        let Some((place, lost)) = lost else { return false };
        self.touched
            .get_or_insert_default()
            .wires
            .push((wire.to.clone(), place));
        self.new_stamp();
        self.wires.remove(place, &lost);
        self.wires.put(place, wire);
        true
    }

    /// Removes every wire into this input.
    pub fn unplug(&mut self, node: &str, into: &str) {
        self.new_stamp();
        let gone: Vec<_> = Wires::of(&self.wires.into, node)
            .filter(|(_, w)| &*w.into == into)
            .map(|(place, w)| (place, w.clone()))
            .collect();
        for (place, wire) in gone {
            self.touched
                .get_or_insert_default()
                .wires
                .push((wire.to.clone(), place));
            self.wires.remove(place, &wire);
        }
    }

    /// The wires that end in a node, anew: in another order, or with something else written down about them.
    pub fn set_wires_in(&mut self, node: &str, new: Vec<Wire>) {
        debug_assert!(new.iter().all(|w| *w.to == *node));
        self.replace_wires_in(node, new.into_iter().map(Arc::new).collect());
    }

    fn replace_wires_in(&mut self, node: &str, new: Vec<Arc<Wire>>) {
        self.new_stamp();
        let old: Vec<_> = Wires::of(&self.wires.into, node).map(|(p, w)| (p, w.clone())).collect();
        let touched = &mut self.touched.get_or_insert_default().wires;
        touched.extend(old.iter().map(|(place, wire)| (wire.to.clone(), *place)));
        touched.extend((1..).zip(&new).map(|(i, wire)| (wire.to.clone(), self.wires.next + i)));
        for (place, wire) in old {
            self.wires.remove(place, &wire);
        }
        if !new.is_empty() {
            self.has("links");
        }
        new.into_iter().for_each(|wire| self.wires.add(wire));
    }

    /// Makes a node, and the wires that end in it, as another version of the scene has them.
    pub(crate) fn take_node(&mut self, from: &Scene, id: &str) {
        match from.nodes.get(id) {
            Some(node) => self.nodes.set(id, node.clone()), // opened up, nothing asks for its groups
            None => drop(self.nodes.remove(id)),
        }
        self.replace_wires_in(id, from.wires_in(id).cloned().collect());
    }

    /// Writes down something [`Scene::graph`] gives; null takes it away.
    pub fn set_graph(&mut self, name: &str, value: Value) {
        debug_assert!(!["nodes", "links", "objects", "collections", "materials"].contains(&name));
        self.has("nodes");
        self.graph.put(name, value);
        if name == "assets" {
            self.read_assets();
        }
    }

    pub(crate) fn read_assets(&mut self) {
        self.new_stamp();
        self.assets = assets::read(self.graph.map("assets")).into();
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
}

/// Goes through two sorted lists together, and gives what is in one of them only or is not the same in both.
pub(crate) fn apart<'a, K: Ord + 'a, T: 'a>(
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
