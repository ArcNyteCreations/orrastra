// SPDX-License-Identifier: GPL-3.0-or-later
use anyhow::{Result, anyhow, ensure};
use orrastra_scene::{Kind, Map, Name, Node, Scene, Value, Wire, kind};

use crate::State;

/// A change being made by a command: a copy of the state, which takes its place when the command succeeds. It gives a
/// command nothing but the state, so the same command on the same state always does the same.
pub struct Edit {
    pub state: State,
    pub(crate) changed: bool,
    /// The names of new nodes, in the order they came.
    pub(crate) made: Vec<Name>,
}

impl Edit {
    pub fn new(state: State) -> Edit {
        Edit {
            state,
            changed: false,
            made: vec![],
        }
    }

    /// The scene, to change it. Makes this an undo step.
    pub fn scene(&mut self) -> &mut Scene {
        self.changed = true;
        &mut self.state.scene
    }

    pub fn pick(&mut self, names: Vec<Name>) {
        self.state.picked = names.into();
    }

    pub fn node(&self, name: &str) -> Result<Node> {
        let node = self.state.scene.nodes().get(name);
        let node = node.ok_or_else(|| anyhow!("There is no node {name}"))?;
        Ok(Node::clone(node))
    }

    /// A free name for a new node.
    pub(crate) fn name(&mut self, like: &str) -> Name {
        let name = Name::from(self.state.scene.free_name(like));
        self.made.push(name.clone());
        name
    }

    /// What the scene says about an object, to change and [`Scene::set_object`] again.
    pub fn object(&self, name: &str) -> Map {
        let object = self.state.scene.objects().get(name);
        object.map(|o| Map::clone(o)).unwrap_or_default()
    }

    /// Changes one setting of a node, after checking it against the node's description.
    pub fn set(&mut self, name: &str, setting: &str, value: Value) -> Result<()> {
        let mut node = self.node(name)?;
        let kind = kind(&node.kind).ok_or_else(|| anyhow!("{name} is of a type Orrastra doesn't have"))?;
        let known = kind
            .setting(setting)
            .ok_or_else(|| anyhow!("{} has no setting {setting}", kind.name))?;
        // Files tell 1 from 1.0, and the old app insists on it.
        let value = match (&known.kind, value) {
            (Kind::Number(r), v) => fit(v, r.whole),
            (Kind::Numbers(r), Value::List(l)) => Value::List(l.iter().map(|v| fit(v.clone(), r.whole)).collect()),
            (_, v) => v,
        };
        if let Some(why) = known.refuses(&value) {
            return Err(anyhow!(why));
        }
        node.set(setting, value);
        self.scene().set_node(name, node);
        Ok(())
    }

    /// Adds a node with its default settings and picks it.
    pub fn add(&mut self, id: &str, at: [f64; 2]) -> Result<Name> {
        let kind = kind(id).ok_or_else(|| anyhow!("There is no node type {id}"))?;
        let settings = kind.settings.iter().map(|s| (s.id.clone(), s.default.clone()));
        let name = self.name(id);
        self.scene().set_node(&name, Node::new(id, settings.collect(), at));
        self.pick(vec![name.clone()]);
        Ok(name)
    }

    /// Wires two nodes. An input that takes one wire loses its old one.
    pub fn connect(&mut self, from: &str, out: &str, to: &str, into: &str) -> Result<()> {
        let (a, b) = (self.node(from)?, self.node(to)?);
        let start = kind(&a.kind).and_then(|k| k.outputs.iter().find(|s| *s.id == *out));
        let end = kind(&b.kind).and_then(|k| k.inputs.iter().find(|s| *s.id == *into));
        let start = start.ok_or_else(|| anyhow!("{from} has no output {out}"))?;
        let end = end.ok_or_else(|| anyhow!("{to} has no input {into}"))?;
        ensure!(
            start.carries == end.carries,
            "{out} gives {}, and {into} takes {}",
            start.carries,
            end.carries
        );
        ensure!(!self.leads_to(to, from), "This wire would make a loop");
        if !end.many {
            self.scene().unplug(to, into);
        }
        self.scene().add_wire(Wire::new(from, out, to, into));
        Ok(())
    }

    /// Whether something runs from one node to another. Looks only at what comes after the first.
    fn leads_to(&self, from: &str, to: &str) -> bool {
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

/// A number as this kind of setting is written: `2` for whole ones, `2.0` for others.
fn fit(value: Value, whole: bool) -> Value {
    match value {
        Value::Real(x) if whole && x.fract() == 0.0 && x.abs() < 9e15 => Value::Int(x as i64),
        Value::Int(i) if !whole => Value::Real(i as f64),
        v => v,
    }
}
