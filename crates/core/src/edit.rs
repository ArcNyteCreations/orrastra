// SPDX-License-Identifier: GPL-3.0-or-later
use anyhow::{Result, anyhow, bail, ensure};
use orrastra_scene::{Collection, Ids, Kind, Name, Node, Object, Scene, Setting, Value, Wire, kinds};

use crate::State;

/// A change being made by a command: a copy of the state, which takes its place when the command succeeds. It gives a
/// command nothing but the state, so the same command on the same state always does the same.
pub struct Edit {
    pub state: State,
    /// Whether the scene is another one now. Writing down what is already there is no change.
    pub(crate) changed: bool,
    /// About how much memory it takes to keep the scene from before beside the new one.
    pub(crate) bytes: usize,
    ids: Option<Ids>,
    /// Something the person would not see by themselves.
    pub(crate) said: Option<String>,
}

impl Edit {
    pub fn new(state: State) -> Edit {
        Edit {
            state,
            changed: false,
            bytes: 0,
            ids: None,
            said: None,
        }
    }

    /// Where the ids of what is made next begin.
    pub(crate) fn begin(&mut self, first: &str) -> Result<()> {
        self.ids =
            Some(Ids::from(first).ok_or_else(|| anyhow!("{first} is no new id. Leave it out, and one is made"))?);
        Ok(())
    }

    /// An id for something new.
    pub(crate) fn id(&mut self) -> Result<Name> {
        let id = self.ids.as_mut().and_then(Iterator::next);
        let id = id.ok_or_else(|| anyhow!("A command that makes something needs a new id"))?;
        let scene = &self.state.scene;
        let taken = scene.objects().get(&id).is_some()
            || scene.nodes().get(&id).is_some()
            || scene.collections().get(&id).is_some();
        ensure!(!taken, "{id} is there already");
        Ok(id)
    }

    /// Tells the person something once it is done.
    pub(crate) fn say(&mut self, what: String) {
        self.said = Some(what);
    }

    /// The scene, to change it. Makes this an undo step, so only when something does change.
    pub fn scene(&mut self) -> &mut Scene {
        self.changed = true;
        self.bytes += 64;
        &mut self.state.scene
    }

    /// Picks these objects. The last is the active one, and its node is picked in the node editor.
    pub fn pick(&mut self, objects: Vec<Name>) {
        self.state.active = objects.last().cloned();
        let node = self
            .state
            .active
            .as_ref()
            .and_then(|a| self.state.scene.objects().get(a)?.node().cloned());
        self.state.nodes = node.into_iter().collect();
        self.state.picked = objects.into();
    }

    /// Takes from what is picked all that is no longer there.
    pub(crate) fn pick_what_is_left(&mut self) {
        let state = &mut self.state;
        let (objects, nodes) = (state.scene.objects(), state.scene.nodes());
        if state.picked.iter().any(|o| objects.get(o).is_none()) {
            state.picked = state
                .picked
                .iter()
                .filter(|o| objects.get(o).is_some())
                .cloned()
                .collect();
        }
        if state.active.as_ref().is_some_and(|a| objects.get(a).is_none()) {
            state.active = state.picked.last().cloned();
        }
        // groups, frames and notes are picked in the node editor too
        let there = |n: &&Name| nodes.get(n).is_some() || crate::graph::item(&state.scene, n).is_some();
        if !state.nodes.iter().all(|n| there(&n)) {
            state.nodes = state.nodes.iter().filter(there).cloned().collect();
        }
        let known = state.scene.collections();
        if state.collections.iter().any(|c| known.get(c).is_none()) {
            let left = state.collections.iter().filter(|c| known.get(c).is_some());
            state.collections = left.cloned().collect();
        }
    }

    pub fn node(&self, id: &str) -> Result<Node> {
        let node = self.state.scene.nodes().get(id);
        let node = node.ok_or_else(|| anyhow!("There is no node {id}"))?;
        Ok(Node::clone(node))
    }

    pub fn object(&self, id: &str) -> Result<Object> {
        let object = self.state.scene.objects().get(id);
        let object = object.ok_or_else(|| anyhow!("There is no object {id}"))?;
        Ok(Object::clone(object))
    }

    /// What people call this object.
    pub(crate) fn label(&self, id: &Name) -> Name {
        self.state.scene.label(id).clone()
    }

    pub fn put_node(&mut self, id: &str, node: Node) {
        let old = self.state.scene.nodes().get(id);
        if old.is_some_and(|old| **old == node) {
            return;
        }
        let old = old.map(|o| Value::Map(o.all().clone()));
        self.bytes += Value::Map(node.all().clone()).added(old.as_ref());
        self.scene().set_node(id, node);
    }

    pub fn put_object(&mut self, id: &str, object: Object) {
        let old = self.state.scene.objects().get(id);
        if old.is_some_and(|old| **old == object) {
            return;
        }
        let old = old.map(|o| Value::Map(o.all().clone()));
        self.bytes += Value::Map(object.all().clone()).added(old.as_ref());
        self.scene().set_object(id, object);
    }

    /// Turns a switch of many objects on or off.
    pub(crate) fn switch_objects(&mut self, ids: &[Name], switch: &str, on: bool) {
        self.change_objects(ids, |old| {
            (old.is(switch) != on).then(|| {
                let mut new = old.clone();
                new.set(switch, on.into());
                new
            })
        });
    }

    /// Changes many objects at once, see [`Scene::change_objects`]. False when nothing changed.
    pub(crate) fn change_objects(&mut self, ids: &[Name], how: impl Fn(&Object) -> Option<Object>) -> bool {
        let bytes = self.state.scene.change_objects(ids, how);
        self.changed |= bytes > 0;
        self.bytes += bytes;
        bytes > 0
    }

    pub(crate) fn collection(&self, id: &str) -> Result<Collection> {
        let collection = self.state.scene.collections().get(id);
        let collection = collection.ok_or_else(|| anyhow!("There is no collection {id}"))?;
        Ok(Collection::clone(collection))
    }

    pub(crate) fn put_collection(&mut self, id: &str, collection: Collection) {
        let old = self.state.scene.collections().get(id);
        if old.is_some_and(|old| **old == collection) {
            return;
        }
        let old = old.map(|o| Value::Map(o.all().clone()));
        self.bytes += Value::Map(collection.all().clone()).added(old.as_ref());
        self.scene().set_collection(id, Some(collection));
    }

    pub(crate) fn remove_node(&mut self, id: &str) {
        let Some(old) = self.state.scene.nodes().get(id) else {
            return;
        };
        self.bytes += Value::Map(old.all().clone()).added(None); // undo keeps it from now on
        self.scene().remove_node(id);
    }

    pub(crate) fn remove_object(&mut self, id: &str) {
        let Some(old) = self.state.scene.objects().get(id) else {
            return;
        };
        self.bytes += Value::Map(old.all().clone()).added(None);
        self.scene().remove_object(id);
    }

    /// Changes one setting of a node, after checking it against the node's description.
    pub fn set(&mut self, name: &str, setting: &str, value: Value) -> Result<()> {
        let mut node = self.node(name)?;
        let kind = self.state.scene.kind(&node);
        let kind = kind.ok_or_else(|| anyhow!("{} is of a type Orrastra doesn't have", node.kind))?;
        let known = kind
            .setting(setting)
            .ok_or_else(|| anyhow!("{} has no setting {setting}", kind.name))?;
        node.set(setting, checked(known, value)?);
        self.put_node(name, node);
        Ok(())
    }

    /// Adds a node with its default settings.
    pub fn add_node(&mut self, id: &str, at: [f64; 2]) -> Result<Name> {
        let kind = self
            .state
            .scene
            .kind_of(id)
            .ok_or_else(|| anyhow!("There is no node type {id}"))?;
        let settings = kind.settings.iter().map(|s| (s.id.clone(), s.default.clone()));
        let name = self.id()?;
        let mut node = Node::new(id, settings.collect(), at);
        if let Some(asset) = self.state.scene.assets().iter().find(|a| *a.kind.id == *id) {
            node.put("version", asset.version.into());
        }
        self.put_node(&name, node);
        Ok(name)
    }

    /// Wires two nodes. An input that takes one wire loses its old one.
    pub fn connect(&mut self, from: &str, out: &str, to: &str, into: &str) -> Result<()> {
        let scene = &self.state.scene;
        let carries = self.carries(from, out)?;
        let end = scene
            .kind(&self.node(to)?)
            .and_then(|k| k.inputs.iter().find(|s| *s.id == *into));
        let end = end.ok_or_else(|| anyhow!("{} has no input {into}", scene.title(to)))?;
        if carries != end.carries {
            // one node that makes the one from the other
            let turns = |k: &&orrastra_scene::NodeKind| {
                let (first, gives) = (k.inputs.first(), k.outputs.first());
                first.is_some_and(|s| s.carries == carries) && gives.is_some_and(|s| s.carries == end.carries)
            };
            let between = kinds().iter().filter(|k| k.inputs.len() == 1).find(turns);
            let between = between.map_or(String::new(), |k| format!(". Put a {} between them", k.name));
            bail!("{out} gives {carries}, and {into} takes {}{between}", end.carries);
        }
        ensure!(!self.leads_to(to, from), "This wire would make a loop");
        let same = |w: &Wire| *w.into == *into && *w.to == *to && *w.out == *out;
        if self.state.scene.wires_out(from).any(|w| same(w)) {
            return Ok(()); // it is there
        }
        if !end.many {
            self.scene().unplug(to, into);
        }
        self.scene().add_wire(Wire::new(from, out, to, into));
        Ok(())
    }

    /// What an output gives.
    pub(crate) fn carries(&self, node: &str, out: &str) -> Result<Name> {
        let scene = &self.state.scene;
        let start = scene
            .kind(&self.node(node)?)
            .and_then(|k| k.outputs.iter().find(|s| *s.id == *out));
        let start = start.ok_or_else(|| anyhow!("{} has no output {out}", scene.title(node)))?;
        Ok(start.carries.clone())
    }

    /// Whether something runs from one node to another. Looks only at what comes after the first.
    pub(crate) fn leads_to(&self, from: &str, to: &str) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut next = vec![Name::from(from)];
        while let Some(at) = next.pop() {
            if *at == *to {
                return true;
            }
            if seen.insert(at.clone()) {
                next.extend(self.state.scene.wires_out(&at).map(|w| w.to.clone()));
            }
        }
        false
    }
}

/// The value as this setting is written, or why it can't be taken.
pub(crate) fn checked(setting: &Setting, value: Value) -> Result<Value> {
    // Files tell 1 from 1.0, and the old app insists on it.
    let value = match (&setting.kind, value) {
        (Kind::Number(r), v) => fit(v, r.whole),
        (Kind::Numbers(r), Value::List(l)) => Value::List(l.iter().map(|v| fit(v.clone(), r.whole)).collect()),
        (_, v) => v,
    };
    match setting.refuses(&value) {
        Some(why) => Err(anyhow!(why)),
        None => Ok(value),
    }
}

/// A number as this kind of setting is written: `2` for whole ones, `2.0` for others.
fn fit(value: Value, whole: bool) -> Value {
    match value {
        Value::Real(x) if whole && x.fract() == 0.0 && x.abs() < 9e15 => Value::Int(x as i64),
        Value::Int(i) if !whole => Value::Real(i as f64),
        v => v,
    }
}
