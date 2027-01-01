// SPDX-License-Identifier: GPL-3.0-or-later
//! What the commands of the node editor share: the things on its canvas by id, wires taken out and put back, names that follow.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Result, anyhow};
use orrastra_scene::{GROUP, Kind, Map, Name, Node, Scene, Value, Wire};

use crate::Edit;
use crate::canvas::names;
use crate::commands::forget;

/// What can be picked on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Node,
    Group,
    Frame,
    Note,
}

pub(crate) const FRAMES: &str = "boxes";
pub(crate) const NOTES: &str = "notes";

/// The entry with this id in a list of the graph.
pub(crate) fn entry<'a>(scene: &'a Scene, list: &str, id: &str) -> Option<&'a Map> {
    let all = scene.graph(list)?.list()?;
    all.iter().find_map(|one| match one {
        Value::Map(one) if one.text("id").is_some_and(|i| **i == *id) => Some(one),
        _ => None,
    })
}

pub(crate) fn item(scene: &Scene, id: &str) -> Option<Item> {
    match () {
        () if scene.nodes().get(id).is_some() => Some(Item::Node),
        () if scene.group(id).is_some() => Some(Item::Group),
        () if entry(scene, FRAMES, id).is_some() => Some(Item::Frame),
        () if entry(scene, NOTES, id).is_some() => Some(Item::Note),
        () => None,
    }
}

/// The group anything on the canvas is in.
pub(crate) fn group_of(scene: &Scene, id: &str) -> Option<Name> {
    let all = match item(scene, id)? {
        Item::Node | Item::Group => return scene.group_of(id).cloned(),
        Item::Frame => entry(scene, FRAMES, id)?,
        Item::Note => entry(scene, NOTES, id)?,
    };
    all.text(GROUP).filter(|g| scene.group(g).is_some()).cloned()
}

/// The nodes that are meant when these are picked: those in groups and frames too, each once.
pub(crate) fn nodes_of(scene: &Scene, picked: &[Name]) -> Vec<Name> {
    let mut seen = HashSet::new();
    let each = picked.iter().flat_map(|id| match item(scene, id) {
        Some(Item::Node) => vec![id.clone()],
        Some(Item::Group) => scene.nodes_within(id),
        Some(Item::Frame) => entry(scene, FRAMES, id).map_or(vec![], |f| names(f, "nodes")),
        Some(Item::Note) | None => vec![],
    });
    let there = |n: &Name| scene.nodes().get(n).is_some();
    each.filter(|n| there(n) && seen.insert(n.clone())).collect()
}

pub(crate) fn list_of(all: impl IntoIterator<Item = Name>) -> Value {
    Value::List(all.into_iter().map(Value::Text).collect())
}

pub(crate) fn map<const N: usize>(all: [(&str, Value); N]) -> Map {
    all.into_iter().map(|(n, v)| (n.into(), v)).collect()
}

impl Edit {
    /// Changes the wires that end in a node.
    pub(crate) fn wires_into(&mut self, node: &str, change: impl FnOnce(&mut Vec<Wire>)) {
        let old: Vec<Wire> = self.state.scene.wires_in(node).map(|w| Wire::clone(w)).collect();
        let mut new = old.clone();
        change(&mut new);
        if new != old {
            self.bytes += (new.len() + old.len()) * 200;
            self.scene().set_wires_in(node, new);
        }
    }

    /// Changes a list of the graph: its frames, notes or bookmarks.
    pub(crate) fn list(&mut self, name: &str, change: impl FnOnce(&mut Vec<Value>)) {
        let old = self.state.scene.graph(name).and_then(Value::list).unwrap_or_default();
        let mut new = old.to_vec();
        change(&mut new);
        if new != old {
            let new = if new.is_empty() {
                Value::Null
            } else {
                Value::List(new.into())
            };
            self.put_graph(name, new);
        }
    }

    pub(crate) fn put_graph(&mut self, name: &str, value: Value) {
        self.bytes += value.added(self.state.scene.graph(name));
        self.scene().set_graph(name, value);
    }

    /// Changes a frame, a note or a bookmark; null in place of it takes it away.
    pub(crate) fn entry(&mut self, list: &str, id: &str, change: impl FnOnce(&mut Map)) -> Result<()> {
        let mut one = entry(&self.state.scene, list, id)
            .ok_or_else(|| anyhow!("There is no {id}"))?
            .clone();
        change(&mut one);
        self.list(list, |all| {
            let old = all
                .iter_mut()
                .find(|v| matches!(v, Value::Map(m) if m.text("id").is_some_and(|i| **i == *id)));
            if let Some(old) = old {
                *old = Value::Map(one);
            }
        });
        Ok(())
    }

    pub(crate) fn drop_entry(&mut self, list: &str, id: &str) {
        self.list(list, |all| {
            all.retain(|v| !matches!(v, Value::Map(m) if m.text("id").is_some_and(|i| **i == *id)));
        });
    }

    /// Writes down what a group is, or takes it away. What is in it stays where it is.
    pub(crate) fn put_group(&mut self, id: &str, group: Option<Map>) {
        let mut all = match self.state.scene.graph("nets") {
            Some(Value::Map(all)) => all.clone(),
            _ => Map::default(),
        };
        all.put(id, group.map_or(Value::Null, Value::Map));
        self.put_graph("nets", if all.is_empty() { Value::Null } else { Value::Map(all) });
    }

    pub(crate) fn group(&self, id: &str) -> Result<Map> {
        let group = self.state.scene.group(id);
        group.cloned().ok_or_else(|| anyhow!("There is no group {id}"))
    }

    /// Changes what is written down about anything on the canvas.
    pub(crate) fn note_down(&mut self, id: &str, name: &str, value: Value) -> Result<()> {
        match item(&self.state.scene, id) {
            Some(Item::Group) => {
                let mut group = self.group(id)?;
                group.put(name, value);
                if self.state.scene.group(id) != Some(&group) {
                    self.put_group(id, Some(group));
                }
            }
            Some(Item::Frame) => self.entry(FRAMES, id, |f| f.put(name, value))?,
            Some(Item::Note) => self.entry(NOTES, id, |n| n.put(name, value))?,
            _ => {
                let mut node = self.node(id)?;
                node.put(name, value);
                self.put_node(id, node);
            }
        }
        Ok(())
    }

    /// Puts something on the canvas into another group, or at the top.
    pub(crate) fn put_into(&mut self, id: &str, group: Option<&Name>) -> Result<()> {
        self.note_down(id, GROUP, group.map_or(Value::Null, |g| Value::Text(g.clone())))
    }

    /// Where something lies, as the file has it.
    pub(crate) fn place(&self, id: &str) -> [f64; 2] {
        let scene = &self.state.scene;
        let at = match item(scene, id) {
            Some(Item::Node) => return scene.nodes().get(id).map(|n| n.at()).unwrap_or_default(),
            Some(Item::Group) => scene.group(id).and_then(|g| g.get("pos")).and_then(Value::numbers),
            Some(Item::Frame) => entry(scene, FRAMES, id).and_then(corner),
            Some(Item::Note) => entry(scene, NOTES, id).and_then(corner),
            None => None,
        };
        at.unwrap_or_default()
    }

    /// Moves something on the canvas. A frame takes along what is in it.
    pub(crate) fn shift(&mut self, id: &str, by: [f64; 2]) -> Result<()> {
        let [x, y] = self.place(id);
        let to = [x + by[0], y + by[1]];
        match item(&self.state.scene, id) {
            Some(Item::Group) => self.note_down(id, "pos", to.into()),
            Some(kind @ (Item::Frame | Item::Note)) => {
                let list = if kind == Item::Frame { FRAMES } else { NOTES };
                self.entry(list, id, |one| {
                    if let Some([_, _, w, h]) = one.get("rect").and_then(Value::numbers) {
                        one.set("rect", [to[0], to[1], w, h].into());
                    }
                })
            }
            _ => {
                let mut node = self.node(id)?;
                node.put_at(to);
                self.put_node(id, node);
                Ok(())
            }
        }
    }

    /// Says whose expressions read from these nodes, which are about to go.
    pub(crate) fn say_who_reads(&mut self, nodes: &[Name]) {
        let gone: HashMap<Name, Name> = nodes.iter().map(|n| (n.clone(), "gone".into())).collect();
        let scene = &self.state.scene;
        let miss = scene
            .nodes()
            .iter()
            .filter(|(id, n)| !gone.contains_key(*id) && n.with_ids(&gone) != ***n);
        // a cut only lies on a face of it: it stays where it is
        let lies = |n: &Node| {
            let faces = scene.kind(n).into_iter().flat_map(|k| &k.settings);
            let mut faces = faces.filter(|s| matches!(s.kind, Kind::Parts));
            faces.any(|s| {
                let on = n.setting(&s.id).map(Value::write_short).unwrap_or_default();
                gone.keys().any(|id| on.contains(&**id))
            })
        };
        let (lie, read): (Vec<_>, Vec<_>) = miss.partition(|(_, n)| lies(n));
        let names = |all: &[(&Name, &Arc<Node>)], one: &str, more: &str| {
            let first = scene.title(all.first()?.0);
            Some(match all.len() {
                1 => format!("{first} {one}"),
                n => format!("{first} and {} more {more}", n - 1),
            })
        };
        let said = [
            names(
                &read,
                "has an expression that reads from what was deleted",
                "have expressions that read from what was deleted",
            ),
            names(
                &lie,
                "lay on a face of what was deleted, and stays where it is now",
                "lay on faces of what was deleted, and stay where they are now",
            ),
        ];
        let said: Vec<String> = said.into_iter().flatten().collect();
        if !said.is_empty() {
            self.say(said.join(". "));
        }
    }

    /// Takes nodes out, with everything that names them. Says what will miss them.
    pub(crate) fn take_out(&mut self, nodes: &[Name]) {
        let gone: HashSet<&Name> = nodes.iter().collect();
        let less = forget(self, &gone);
        self.say_who_reads(nodes);
        if let Some(pattern) = less {
            let title = self.state.scene.title(&pattern);
            self.say(format!("{title} repeated what was deleted, so its copies are gone too"));
        }
        for node in nodes {
            self.remove_node(node);
        }
        self.list(FRAMES, |all| {
            for frame in all {
                let Value::Map(frame) = frame else { continue };
                let old = names(frame, "nodes");
                if old.iter().any(|n| gone.contains(n)) {
                    frame.set("nodes", list_of(old.into_iter().filter(|n| !gone.contains(n))));
                }
            }
        });
        let of = |one: &Value| match one {
            Value::Map(one) => one.text("target").and_then(|t| Some(Name::from(t.split_once('.')?.0))),
            _ => None,
        };
        let groups: Vec<(Name, Map)> = self
            .state
            .scene
            .groups()
            .map(|(id, g)| (id.clone(), g.clone()))
            .collect();
        for (id, mut group) in groups {
            let mut changed = false;
            for list in ["params", "sockets"] {
                let all = group.get(list).and_then(Value::list).unwrap_or_default();
                let left = all.iter().filter(|one| of(one).is_none_or(|n| !gone.contains(&n)));
                let left: Vec<Value> = left.cloned().collect();
                if left.len() != all.len() {
                    group.set(list, Value::List(left.into()));
                    changed = true;
                }
            }
            if changed {
                self.put_group(&id, Some(group));
            }
        }
    }

    /// Joins what goes into a node with what comes out of it, where they fit, so that it can go.
    pub(crate) fn bridge(&mut self, id: &str) -> Result<()> {
        let scene = &self.state.scene;
        let node = self.node(id)?;
        let Some(kind) = scene.kind(&node) else { return Ok(()) };
        let came: Vec<Wire> = scene.wires_in(id).map(|w| Wire::clone(w)).collect();
        let went: Vec<Wire> = scene.wires_out(id).map(|w| Wire::clone(w)).collect();
        for wire in went {
            let carries = kind.outputs.iter().find(|o| o.id == wire.out).map(|o| &o.carries);
            let first = kind.inputs.iter().filter(|i| Some(&i.carries) == carries);
            let source = first
                .filter_map(|i| came.iter().find(|w| w.into == i.id && !w.muted()))
                .next();
            self.wires_into(&wire.to, |all| {
                let Some(at) = all.iter().position(|w| *w == wire) else {
                    return;
                };
                match source {
                    Some(source) => all[at] = Wire::new(&source.from, &source.out, &wire.to, &wire.into),
                    None => drop(all.remove(at)),
                }
            });
        }
        for (material, to, out) in self.fed_by(id) {
            let carries = kind.outputs.iter().find(|o| *o.id == *out).map(|o| &o.carries);
            let mut fits = kind.inputs.iter().filter(|i| Some(&i.carries) == carries);
            let source = fits.find_map(|i| came.iter().find(|w| w.into == i.id && !w.muted()));
            self.feed(&material, &to, source.map(|w| (&*w.from, &*w.out)));
        }
        self.wires_into(id, Vec::clear);
        Ok(())
    }

    /// The materials that this node feeds: each with what of it, and by which output.
    pub(crate) fn fed_by(&self, node: &str) -> Vec<(Name, Name, Name)> {
        let materials = self.state.scene.materials().iter();
        let feeds = materials.flat_map(|(id, m)| m.feeds().map(move |(to, from, out)| (id, to, from, out)));
        let ours = feeds.filter(|(.., from, _)| *from == node);
        ours.map(|(id, to, _, out)| (id.clone(), to.clone(), out.into()))
            .collect()
    }

    /// Feeds a part of a material, or nothing any more.
    pub(crate) fn feed(&mut self, material: &str, to: &str, from: Option<(&str, &str)>) {
        let Some(old) = self.state.scene.materials().get(material) else {
            return;
        };
        let mut material_now = orrastra_scene::Material::clone(old);
        material_now.feed(to, from);
        self.put_material(material, material_now);
    }

    /// Gives objects the paint whose topmost layer this node is, or none.
    pub(crate) fn paint_with(&mut self, objects: &[Name], top: Option<&Name>) -> Result<()> {
        for id in objects {
            let mut object = self.object(id)?;
            object.set("paint", top.cloned().map_or(Value::Null, Value::Text));
            self.put_object(id, object);
        }
        Ok(())
    }

    /// Lets the objects that wear one node as their paint wear another, or none.
    pub(crate) fn wear_instead(&mut self, old: &str, new: Option<&Name>) -> Result<()> {
        let all: Vec<Name> = self.state.scene.painted_by(old).cloned().collect();
        self.paint_with(&all, new)
    }

    /// Lets the objects that show one node show another.
    pub(crate) fn show_instead(&mut self, old: &str, new: &str) -> Result<()> {
        let all: Vec<Name> = self.state.scene.objects_of(old).cloned().collect();
        for id in all {
            let mut object = self.object(&id)?;
            object.set("node", new.into());
            self.put_object(&id, object);
        }
        Ok(())
    }
}

fn corner(of: &Map) -> Option<[f64; 2]> {
    let [x, y, _, _] = of.get("rect")?.numbers()?;
    Some([x, y])
}
