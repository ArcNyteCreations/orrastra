// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashSet;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::Anchor;
use orrastra_scene::{
    Collection, Ids, Kind, Map, Material, Name, Node, NodeKind, Object, Scene, Setting, Value, Wire, kinds, setting_of,
};

use crate::desk::OnDisk;
use crate::keyed::part_of;
use crate::near::meant;
use crate::{Desk, State};

/// A change being made by a command: a copy of the state, which takes its place when the command succeeds. It gives a
/// command nothing but the state, so the same command on the same state always does the same.
pub struct Edit {
    pub state: State,
    /// Whether the scene is another one now. Writing down what is already there is no change.
    pub(crate) changed: bool,
    /// About how much memory it takes to keep the scene from before beside the new one.
    pub(crate) bytes: usize,
    ids: Option<Ids>,
    /// The frame the person is at: what the command reads is as it is then. The first of the scene when nobody says.
    pub(crate) frame: Option<f64>,
    /// Why something could not be written. The command fails with it.
    pub(crate) failed: Option<String>,
    /// Something the person would not see by themselves.
    pub(crate) said: Option<Said>,
    /// The ids that were given to new things.
    pub(crate) made: Vec<Name>,
    /// The objects that were taken away. What holds on to them goes when the command is done.
    pub(crate) gone: Vec<Name>,
    /// What goes along with a part of a shape that a command took elsewhere.
    pub(crate) carried: crate::follow::Carried,
    /// An object whose place was changed where a constraint says otherwise, so nobody sees it: with the word for it, and the constraint.
    pub(crate) overruled: Option<(Name, &'static str, &'static str)>,
    /// Where a script saved it.
    pub(crate) saved: Option<OnDisk>,
}

/// What a command has to say.
#[derive(PartialEq)]
pub(crate) struct Said {
    pub what: String,
    done: bool,
}

impl Said {
    pub fn tell(&self, desk: &Desk) {
        if self.done {
            desk.tell(&self.what, false);
        } else {
            desk.note(&self.what);
        }
    }
}

impl Edit {
    pub fn new(state: State) -> Edit {
        Edit {
            state,
            changed: false,
            bytes: 0,
            ids: None,
            frame: None,
            failed: None,
            said: None,
            made: vec![],
            gone: vec![],
            carried: Default::default(),
            overruled: None,
            saved: None,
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
            || scene.collections().get(&id).is_some()
            || scene.materials().get(&id).is_some();
        ensure!(!taken, "{id} is there already");
        self.made.push(id.clone());
        Ok(id)
    }

    /// Tells the person something once it is over: what was left alone, or changed besides what they asked for.
    pub(crate) fn say(&mut self, what: String) {
        self.said = Some(Said { what, done: false });
    }

    /// Tells the person that what they asked for is done.
    pub(crate) fn say_done(&mut self, what: String) {
        self.said = Some(Said { what, done: true });
    }

    /// The scene, to change it. Makes this an undo step, so only when something does change.
    pub fn scene(&mut self) -> &mut Scene {
        self.changed = true;
        self.bytes += 64;
        &mut self.state.scene
    }

    /// Picks these objects. The last is the active one, and its node is picked in the node editor.
    /// Parts of objects that are not among them are let go.
    pub fn pick(&mut self, objects: Vec<Name>) {
        self.state.active = objects.last().cloned();
        let node = self
            .state
            .active
            .as_ref()
            .and_then(|a| self.state.scene.objects().get(a)?.node().cloned());
        self.state.nodes = node.into_iter().collect();
        self.state.picked = objects.into();
        self.leave_parts();
    }

    /// Lets go of parts whose object is not picked.
    pub(crate) fn leave_parts(&mut self) {
        let state = &mut self.state;
        if state.parts.is_empty() {
            return;
        }
        let picked: HashSet<&Name> = state.picked.iter().collect();
        let stays = |part: &&Anchor| part.object.as_ref().is_some_and(|o| picked.contains(o));
        if !state.parts.iter().all(|part| stays(&part)) {
            state.parts = state.parts.iter().filter(stays).cloned().collect();
        }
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
            state.active = None; // none by surprise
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
        self.leave_parts();
    }

    /// Whether a thing may have keys or expressions. Most have none, and are done with quicker.
    pub(crate) fn is_driven(&self, all: &Map) -> bool {
        all.get("action").is_some() || all.get("expr").is_some()
    }

    /// A node as it is now, with what its keys and expressions make of it.
    pub fn node(&self, id: &str) -> Result<Node> {
        Ok(self.node_now(id, &self.bare_node(id)?))
    }

    /// An object as it is now, with what its keys and expressions make of it.
    pub fn object(&self, id: &str) -> Result<Object> {
        let bare = self.bare_object(id)?;
        Ok(if self.is_driven(bare.all()) {
            self.object_now(id, &bare)
        } else {
            bare
        })
    }

    /// What people call this object.
    pub(crate) fn label(&self, id: &Name) -> Name {
        self.state.scene.label(id).clone()
    }

    pub(crate) fn material_label(&self, id: &str) -> String {
        let material = self.state.scene.materials().get(id);
        material.and_then(|m| m.label()).map_or("A material", |l| l).to_owned()
    }

    /// Puts in a node as it is to be now. Where a number of it has keys, one of them holds that.
    pub fn put_node(&mut self, id: &str, node: Node) {
        let known = self.state.scene.nodes().get(id);
        if known.is_none_or(|n| !self.is_driven(n.all())) {
            return self.put_bare_node(id, node);
        }
        let node = match self.bare_node(id) {
            Ok(bare) => self.set_keys_for(&bare, &self.node_now(id, &bare), node),
            Err(_) => node,
        };
        self.put_bare_node(id, node);
    }

    pub(crate) fn put_bare_node(&mut self, id: &str, node: Node) {
        let old = self.state.scene.nodes().get(id);
        if old.is_some_and(|old| **old == node) {
            return;
        }
        let old = old.map(|o| Value::Map(o.all().clone()));
        self.bytes += Value::Map(node.all().clone()).added(old.as_ref());
        self.scene().set_node(id, node);
    }

    /// The same for an object.
    pub fn put_object(&mut self, id: &str, object: Object) {
        let was = self.state.scene.objects().get(id);
        let was = was.filter(|o| o.constraints().any(|c| !c.muted())).cloned();
        let was = was.map(|o| self.object_now(id, &o));
        self.put_object_now(id, object);
        if let Some(was) = was.filter(|_| self.overruled.is_none()) {
            self.overruled = self.has_no_say(id, &was);
        }
    }

    /// Whether what was changed on an object's place is what a constraint says anyway.
    fn has_no_say(&self, id: &str, was: &Object) -> Option<(Name, &'static str, &'static str)> {
        let now = self.object(id).ok()?;
        let number = |o: &Object, channel: &str| part_of(channel, o.setting(setting_of(channel))?);
        let all = self.places().overruled(id);
        let (channel, by) = all.into_iter().find(|(c, _)| number(was, c) != number(&now, c))?;
        let what = match setting_of(&channel) {
            "location" => "where it stands",
            "scale" => "how big it is",
            _ => "how it is turned",
        };
        Some((id.into(), what, now.constraints().nth(by)?.kind()?.name))
    }

    fn put_object_now(&mut self, id: &str, object: Object) {
        let known = self.state.scene.objects().get(id);
        if known.is_none_or(|o| !self.is_driven(o.all())) {
            return self.put_bare_object(id, object);
        }
        let object = match self.bare_object(id) {
            Ok(bare) => self.set_keys_for(&bare, &self.object_now(id, &bare), object),
            Err(_) => object,
        };
        self.put_bare_object(id, object);
    }

    pub(crate) fn put_bare_object(&mut self, id: &str, object: Object) {
        let old = self.state.scene.objects().get(id);
        if old.is_some_and(|old| **old == object) {
            return;
        }
        let old = old.map(|o| Value::Map(o.all().clone()));
        self.bytes += Value::Map(object.all().clone()).added(old.as_ref());
        self.scene().set_object(id, object);
    }

    /// Whether a switch of an object is on, at the frame the person is at.
    pub(crate) fn is_on(&self, id: &Name, object: &Object, switch: &str) -> bool {
        match object.action() {
            None => object.is(switch),
            Some(_) => self.object_now(id, object).is(switch),
        }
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
        let scene = &self.state.scene;
        let keyed = |id: &&Name| scene.objects().get(id).is_some_and(|o| o.action().is_some());
        // what has keys goes the way that turns a change into keys
        let (keyed, bare): (Vec<&Name>, Vec<&Name>) = ids.iter().partition(keyed);
        let (mut any, bare): (bool, Vec<Name>) = (false, bare.into_iter().cloned().collect());
        for id in keyed {
            if let Some(new) = self.object(id).ok().and_then(|now| how(&now)) {
                self.put_object(id, new);
                any = true;
            }
        }
        let bytes = self.state.scene.change_objects(&bare, how);
        self.changed |= bytes > 0;
        self.bytes += bytes;
        any || bytes > 0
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

    pub(crate) fn put_material(&mut self, id: &str, material: Material) {
        let old = self.state.scene.materials().get(id);
        if old.is_some_and(|old| **old == material) {
            return;
        }
        let old = old.map(|m| Value::Map(m.all().clone()));
        self.bytes += Value::Map(material.all().clone()).added(old.as_ref());
        self.scene().set_material(id, Some(material));
    }

    pub(crate) fn remove_material(&mut self, id: &str) {
        if let Some(old) = self.state.scene.materials().get(id) {
            self.bytes += Value::Map(old.all().clone()).added(None);
            self.scene().set_material(id, None);
        }
    }

    pub(crate) fn remove_node(&mut self, id: &str) {
        let Some(old) = self.state.scene.nodes().get(id) else {
            return;
        };
        self.bytes += Value::Map(old.all().clone()).added(None); // undo keeps it from now on
        let action = old.action().cloned();
        self.scene().remove_node(id);
        action.inspect(|a| self.drop_action(a));
    }

    pub(crate) fn remove_object(&mut self, id: &str) {
        let Some(old) = self.state.scene.objects().get(id) else {
            return;
        };
        self.bytes += Value::Map(old.all().clone()).added(None);
        let action = old.action().cloned();
        self.scene().remove_object(id);
        self.gone.push(id.into());
        action.inspect(|a| self.drop_action(a));
    }

    /// Changes one setting of a node, after checking it against the node's description.
    pub fn set(&mut self, name: &str, setting: &str, value: Value) -> Result<()> {
        let mut node = self.node(name)?;
        let kind = self.state.scene.kind(&node);
        let kind = kind.ok_or_else(|| anyhow!("{} is of a type Orrastra doesn't have", node.kind))?;
        let known = kind.setting(setting).ok_or_else(|| {
            let have = kind.settings.iter().map(|s| &*s.id);
            anyhow!("{} has no setting {setting}{}", kind.name, meant(setting, have))
        })?;
        node.set(setting, checked(known, value)?);
        self.put_node(name, node);
        Ok(())
    }

    /// Adds a node with its default settings.
    pub fn add_node(&mut self, id: &str, at: [f64; 2]) -> Result<Name> {
        let kind = self.state.scene.kind_of(id).ok_or_else(|| {
            let all = kinds().iter().map(|k| &*k.id);
            anyhow!("There is no node type {id}{}", meant(id, all))
        })?;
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
        self.connect_at(from, out, to, into, None)
    }

    /// The same for an input that takes many. When a wire there has lost its node, the new one goes in its place; with `place`
    /// only when it is that one.
    pub fn connect_at(&mut self, from: &str, out: &str, to: &str, into: &str, place: Option<usize>) -> Result<()> {
        let scene = &self.state.scene;
        let carries = self.carries(from, out)?;
        let end = scene
            .kind(&self.node(to)?)
            .and_then(|k| k.inputs.iter().find(|s| *s.id == *into));
        let end = end.ok_or_else(|| anyhow!("{} has no input {into}", scene.title(to)))?;
        if carries != end.carries {
            let between =
                between(&carries, &end.carries).map_or(String::new(), |k| format!(". Put a {} between them", k.name));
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
        let wire = Wire::new(from, out, to, into);
        if !(end.keeps_places() && self.scene().replace_lost(wire.clone(), place)) {
            self.scene().add_wire(wire);
        }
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

/// One node that makes the one from the other, of those that are here. None that makes a solid of points and faces: what does so
/// takes only curves, which the sockets don't tell.
pub(crate) fn between(from: &str, to: &str) -> Option<&'static NodeKind> {
    if (from, to) == ("geometry", "field") {
        return None;
    }
    let turns = |k: &&NodeKind| {
        let (first, gives) = (k.inputs.first(), k.outputs.first());
        // one that takes many of them makes something of its own
        first.is_some_and(|s| *s.carries == *from && !s.many) && gives.is_some_and(|s| *s.carries == *to)
    };
    let here = |k: &&NodeKind| k.inputs.len() == 1 && orrastra_nodes::codes().any(|c| *c.of == *k.id);
    kinds().iter().filter(here).find(turns)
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
