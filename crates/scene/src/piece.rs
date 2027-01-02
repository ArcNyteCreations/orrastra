// SPDX-License-Identifier: GPL-3.0-or-later
//! A piece of a scene: some objects with all they are made of, as a small scene of its own. Copy and paste, bringing something in
//! from another scene and the library all use it.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::assets::DEEPEST;
use crate::materials::{free_label, is_slots};
use crate::{Action, Collection, Map, Material, Name, Node, Object, Scene, Value};

/// Lists of the graph with what lies on the canvas beside the nodes: frames and notes.
pub const ON_CANVAS: [&str; 2] = ["boxes", "notes"];

/// Entries whose text is the id of something, also ids of the old app, which look like any word.
const POINTS: [&str; 6] = ["node", "paint", "parent", "net", "collections", "action"];

/// Settings of nodes that say what faces are made of, by the type of the node. An attribute does when it is the one of that name.
const NAME_MATERIALS: [(&str, &str); 5] = [
    ("attribute_create", "text"),
    ("material_change", "old"),
    ("material_change", "new"),
    ("material_info", "material"),
    ("change_copy", "material"),
];

/// Where a piece says what could not come with it.
const LEFT_OUT: &str = "left_out";

impl Scene {
    /// These objects with their shapes, these nodes with the wires among them, and these collections, with whatever of the scene
    /// they need. Groups, frames and notes are named among the nodes; a frame also comes with all its nodes. What they only point at, such as an object that is followed, stays behind.
    pub fn piece(&self, objects: &[Name], nodes: &[Name], collections: &[Name]) -> Scene {
        let mut piece = Scene::default();
        let kept: HashSet<&Name> = collections.iter().collect();
        for (id, collection) in self.collections().in_order() {
            if kept.contains(id) {
                piece.set_collection(id, Some(Collection::clone(collection)));
            }
        }
        let chosen: HashSet<&Name> = objects.iter().collect();
        let mut next: Vec<Name> = vec![];
        // many are quicker to find among all; a few are not
        let some: Vec<(&Name, &Object)> = if objects.len() > 64 {
            let all = self.objects().in_order().into_iter();
            all.filter(|(id, _)| chosen.contains(id))
                .map(|(id, o)| (id, &**o))
                .collect()
        } else {
            objects.iter().filter_map(|id| self.objects().full(id)).collect()
        };
        for (id, object) in some {
            let mut object = object.clone();
            next.extend(object.node().into_iter().chain(object.paint()).cloned());
            object.set("label", Value::Text(self.label(id).clone()));
            let sets: Vec<Value> = object
                .collections()
                .map(Name::from)
                .filter(|c| kept.contains(c))
                .map(Value::Text)
                .collect();
            object.set(
                "collections",
                if sets.is_empty() {
                    Value::Null
                } else {
                    Value::List(sets.into())
                },
            );
            piece.set_object(id, object);
        }
        // a shape with everything it is made of
        let mut wanted: BTreeSet<Name> = nodes.iter().cloned().collect();
        let mut seen = HashSet::new();
        while let Some(node) = next.pop() {
            if seen.insert(node.clone()) {
                next.extend(self.wires_in(&node).map(|w| w.from.clone()));
                wanted.insert(node);
            }
        }
        // what they are made of, with what lies on that
        let mut next: Vec<Name> = piece
            .objects()
            .iter()
            .filter_map(|(_, o)| o.material().cloned())
            .collect();
        if let Some((id, _)) = self.default_material().filter(|_| !piece.objects().is_empty()) {
            next.push(id.clone());
            piece.set_default_material(Some(id));
        }
        // faces can be made of what the nodes name
        next.extend(self.materials_in(wanted.iter().filter_map(|id| self.nodes().get(id).map(|n| &**n))));
        let mut made_of = BTreeSet::new();
        while let Some(id) = next.pop() {
            if let Some((id, material)) = self.materials().full(&id)
                && made_of.insert(id.clone())
            {
                next.extend(material.layers_of().cloned());
                piece.set_material(id, Some(material.clone()));
            }
        }
        wanted.extend(self.nodes_of_materials(piece.materials().iter().map(|(_, m)| &**m)));
        for id in &wanted {
            if let Some(node) = self.nodes().get(id) {
                piece.set_node(id, Node::clone(node));
                for wire in self.wires_in(id).filter(|w| wanted.contains(&w.from)) {
                    piece.add_wire(wire.as_ref().clone());
                }
            }
        }
        // the keys of all that comes
        let objects = piece.objects().iter().filter_map(|(_, o)| o.action());
        let acting = objects.chain(piece.nodes().iter().filter_map(|(_, n)| n.action()));
        let acting: BTreeSet<Name> = acting.cloned().collect();
        for (id, action) in acting.iter().filter_map(|id| self.actions().full(id)) {
            piece.set_action(id, Some(Action::clone(action)));
        }
        let nets = self.graph_part("nets").cloned().unwrap_or_default();
        let of = |node: &std::sync::Arc<Node>| node.all().text("net").cloned();
        let mut used: HashSet<Name> = piece.nodes().iter().filter_map(|(_, n)| of(n)).collect();
        used.extend(nodes.iter().filter(|id| nets.get(id).is_some()).cloned());
        let mut inner: Vec<Name> = used.iter().cloned().collect();
        while let Some(net) = inner.pop() {
            let around = nets.map(&net).and_then(|n| n.text("net")).cloned();
            inner.extend(around.filter(|a| used.insert(a.clone())));
        }
        piece.set_graph_part(
            "nets",
            nets.iter().filter(|(id, _)| used.contains(*id)).map(copied).collect(),
        );
        let named: HashSet<&Name> = nodes.iter().collect();
        for list in ON_CANVAS {
            let comes = |one: &&Value| {
                let Some(one) = one.map() else { return false };
                let inside = one.get("nodes").and_then(Value::list).unwrap_or_default();
                let whole = inside.iter().all(|n| n.text().is_some_and(|n| wanted.contains(n)));
                one.text("id").is_some_and(|id| named.contains(id)) || !inside.is_empty() && whole
            };
            let all = self.graph(list).and_then(Value::list).unwrap_or_default();
            let all: Vec<Value> = all.iter().filter(comes).cloned().collect();
            if !all.is_empty() {
                piece.set_graph(list, Value::List(all.into()));
            }
        }
        piece.set_graph_part("assets", self.assets_of(&piece));
        if let Some(Value::Map(files)) = self.top("files") {
            let used = piece.outside();
            let files: Map = files
                .iter()
                .filter(|(path, _)| used.contains_key(*path))
                .map(copied)
                .collect();
            if !files.is_empty() {
                piece.set_top("files", Value::Map(files));
            }
        }
        let left = self.sculpted(&piece);
        if !left.is_empty() {
            piece.set_top(LEFT_OUT, Value::List(left.into_iter().map(Value::Text).collect()));
        }
        piece
    }

    /// What was sculpted in the old app as a shape of its own, by name, when this is the whole scene. Its data lies in a folder
    /// beside the scene and can't come along. A node has its strokes, which do.
    fn sculpted(&self, piece: &Scene) -> Vec<Name> {
        if piece.objects().is_empty() || piece.objects().len() != self.objects().len() {
            return vec![];
        }
        let shapes = self.top("bricks").and_then(Value::list).unwrap_or_default();
        shapes.iter().filter_map(|b| b.map()?.text("name").cloned()).collect()
    }

    /// What should have come with this piece and could not.
    pub fn left_out(&self) -> Vec<Name> {
        let all = self.top(LEFT_OUT).and_then(Value::list).unwrap_or_default();
        all.iter().filter_map(Value::text).map(Name::from).collect()
    }

    /// The nodes made of nodes that these use, also those inside one another.
    fn assets_of(&self, piece: &Scene) -> Map {
        let Some(all) = self.graph_part("assets") else {
            return Map::default();
        };
        let mut next: Vec<Name> = piece.nodes().iter().map(|(_, n)| n.kind.clone()).collect();
        let mut used = HashSet::new();
        while let Some(kind) = next.pop() {
            if let Some(what) = all.get(&kind).filter(|_| !used.contains(&kind)) {
                what.changed(&[], &mut |v| {
                    next.extend(v.text().filter(|t| all.get(t).is_some()).map(Name::from));
                    None
                });
                used.insert(kind);
            }
        }
        all.iter()
            .filter(|(kind, _)| used.contains(*kind))
            .map(copied)
            .collect()
    }

    /// Every id that belongs to something in this piece, or to what was lost from it: a wire of that must not find another thing.
    pub fn ids(&self) -> BTreeSet<Name> {
        let objects = self.objects().iter().map(|(id, _)| id);
        let all = objects.chain(self.nodes().iter().map(|(id, _)| id));
        let all = all.chain(self.collections().iter().map(|(id, _)| id));
        let all = all.chain(self.actions().iter().map(|(id, _)| id));
        let all = all.chain(self.wires().filter(|w| w.lost().is_some()).map(|w| &w.from));
        let nets = self.graph_part("nets").into_iter().flat_map(Map::iter);
        let lists = ON_CANVAS.iter().filter_map(|list| self.graph(list)?.list()).flatten();
        let lists = lists.filter_map(|one| one.map()?.text("id"));
        all.chain(nets.map(|(id, _)| id)).chain(lists).cloned().collect()
    }

    /// The same with other ids, wherever one is named. Names people gave stay.
    pub fn with_ids(&self, new: &HashMap<Name, Name>) -> Scene {
        let of = |id: &Name| new.get(id).unwrap_or(id).clone();
        let mut scene = self.clone();
        scene.graph_clear();
        scene.set_graph_part("assets", self.graph_part("assets").cloned().unwrap_or_default());
        for (id, collection) in self.collections().in_order() {
            scene.set_collection(&of(id), Some(Collection::read(renamed(collection.all(), new))));
        }
        for (id, action) in self.actions().in_order() {
            scene.set_action(&of(id), Some(action.with_ids(new)));
        }
        for (id, material) in self.materials().in_order() {
            scene.set_material(id, Some(material.with_nodes(new)));
        }
        if let Some((id, _)) = self.default_material() {
            scene.set_default_material(Some(id));
        }
        for (id, node) in self.nodes().in_order() {
            scene.set_node(&of(id), Node::of(renamed(node.all(), new)));
        }
        for wire in self.wires() {
            scene.add_wire(wire.between(&of(&wire.from), &of(&wire.to)));
        }
        for (id, object) in self.objects().in_order() {
            scene.set_object(&of(id), Object::read(renamed(object.all(), new)));
        }
        let nets = self.graph_part("nets").into_iter().flat_map(Map::iter);
        let nets = nets.map(|(id, net)| {
            (
                of(id),
                net.map().map_or_else(|| net.clone(), |n| Value::Map(renamed(n, new))),
            )
        });
        scene.set_graph_part("nets", nets.collect());
        for list in ON_CANVAS {
            let of = |one: &Value| {
                let mut one = one.map()?.clone();
                for key in ["id", "net", "nodes"] {
                    let new = one
                        .get(key)
                        .and_then(|v| v.changed(&[], &mut |v| Some(Value::Text(new.get(v.text()?)?.clone()))));
                    new.into_iter().for_each(|new| one.set(key, new));
                }
                Some(Value::Map(one))
            };
            if let Some(all) = self.graph(list).and_then(Value::list) {
                scene.set_graph(list, Value::List(all.iter().filter_map(of).collect()));
            }
        }
        scene
    }

    /// Takes in what a piece needs besides its objects and nodes: nodes made of nodes, materials, and what is known of outside files. Gives
    /// the piece as it fits now: where this scene has another thing of the same name, the one that comes gets a name of its own.
    pub fn take_in(&mut self, piece: &Scene) -> Scene {
        let mut piece = piece.clone();
        self.tell_assets_apart(&mut piece);
        // what names no material goes on being made of what it was
        let usual = |scene: &Scene| scene.default_material().map(|(id, m)| (id.clone(), m.clone()));
        let (ours, theirs) = (usual(self), usual(&piece));
        let unnamed = |scene: &Scene| -> Vec<Name> {
            let all = scene.objects().iter();
            // what its nodes name would be hidden by a material of its own
            let any = !scene.materials_in_nodes().is_empty();
            let named = |node: &Name| {
                let steps = scene.steps(node, usize::MAX);
                let steps = steps.iter().filter_map(|id| scene.nodes().get(id).map(|n| &**n));
                any && !scene.materials_in(steps).is_empty()
            };
            all.filter(|(_, o)| o.node().is_some_and(|node| !scene.has_material(o) && !named(node)))
                .map(|(id, _)| id.clone())
                .collect()
        };
        let mut named = unnamed(&piece);
        // the same words can lie on layers that are not the same
        let mut below: Vec<Name> = theirs.iter().flat_map(|(_, m)| m.layers_of()).cloned().collect();
        let mut seen = HashSet::new();
        let mut alike = ours == theirs;
        while let Some(id) = below.pop().filter(|_| alike) {
            let layer = piece.materials().get(&id);
            alike = layer == self.materials().get(&id);
            if seen.insert(id) {
                below.extend(layer.into_iter().flat_map(|m| m.layers_of()).cloned());
            }
        }
        if alike {
            named.clear();
        }
        if named.is_empty() {
            if let Some((id, _)) = theirs
                && piece.objects_made_of(&id).next().is_none()
                && !piece.materials().iter().any(|(_, m)| m.layers_of().any(|l| *l == id))
            {
                piece.set_material(&id, None);
            }
        } else {
            let (id, material) = theirs.unwrap_or_else(|| {
                let usual = Material::usual();
                let names = (2..).map(|n| Name::from(format!("material_default_{n}")));
                let mut free = std::iter::once("material_default".into())
                    .chain(names)
                    .filter(|id| piece.materials().get(id).is_none_or(|m| **m == *usual));
                (free.next().expect("numbers don't end"), usual.clone())
            });
            piece.set_material(&id, Some(material));
            for one in named {
                let mut object = piece.objects().get(&one).expect("it is there").as_ref().clone();
                object.set("material", Value::Text(id.clone()));
                piece.set_object(&one, object);
            }
        }
        // One that is here already is that one, whatever it is called. A layer names another material, so what one says can change once
        // that has a new id: then they are looked at again.
        // Nodes that say how it looks count by what they do, for they have other ids here
        let but_names = |m: &Material| {
            let mut m = m.clone();
            let feeds: Vec<Name> = m.feeds().map(|(to, ..)| to.clone()).collect();
            feeds.iter().for_each(|to| m.feed(to, None));
            let mut all = m.all().clone();
            all.take("label");
            all
        };
        let mut other: HashMap<Name, Name> = HashMap::new();
        for _ in 0..=piece.materials().len() {
            let before = other.clone();
            for (id, material) in piece.materials().iter() {
                let is = but_names(&material.with_ids(&other));
                let names = (2..).map(|n| Name::from(format!("{id}_{n}")));
                let mut free = std::iter::once(id.clone())
                    .chain(names)
                    .filter(|n| match self.materials().get(n) {
                        Some(ours) => but_names(ours) == is && self.fed_alike(ours, &piece, material),
                        None => n == id || piece.materials().get(n).is_none(),
                    });
                other.insert(id.clone(), free.next().expect("numbers don't end"));
            }
            if other == before {
                break;
            }
        }
        let mut labels = self.material_labels();
        let mut here = vec![];
        for (old, material) in piece.materials().in_order() {
            let id = other.get(old).unwrap_or(old);
            if self.materials().get(id).is_some() {
                here.push(old.clone());
            } else {
                let mut material = material.with_ids(&other);
                let label = free_label(material.label().map_or("Material", |l| l), &labels);
                labels.insert(label.as_str().into());
                material.set("label", label.as_str().into());
                self.set_material(id, Some(material));
            }
        }
        // nodes can name a material too, by its id or by its name
        let mut said: HashMap<Name, Name> = HashMap::new();
        for (old, material) in piece.materials().iter() {
            let id = other.get(old).unwrap_or(old);
            let now = self.materials().get(id).and_then(|m| m.label());
            // what is the id of one means that one, whoever else is called so
            let is_id = |label: &Name| piece.materials().get(label).is_some();
            if let Some(label) = material.label().filter(|l| Some(*l) != now && !is_id(l)) {
                said.insert(label.clone(), id.clone());
            }
        }
        said.extend(
            other
                .iter()
                .filter(|(a, b)| a != b)
                .map(|(a, b)| (a.clone(), b.clone())),
        );
        for (id, node) in piece.clone().nodes().iter() {
            if let Some(new) = piece.naming(node, &said) {
                piece.set_node(id, new);
            }
        }
        // one that names another material now is another asset than the one of that name here
        if let Some(assets) = piece.assets_naming(&said) {
            piece.set_graph_part("assets", assets);
            self.tell_assets_apart(&mut piece);
        }
        if let Some(theirs) = piece.graph_part("assets").filter(|all| !all.is_empty()) {
            let mut ours = self.graph_part("assets").cloned().unwrap_or_default();
            for (kind, what) in theirs.iter() {
                let mut all = ours.map(kind).cloned().unwrap_or_default();
                let versions = what.map().into_iter().flat_map(Map::iter);
                versions.for_each(|(v, one)| all.set(v, one.clone()));
                ours.set(kind, Value::Map(all));
            }
            self.set_graph_part("assets", ours);
        }
        piece.leave_nodes_of(&here);
        for (id, object) in piece.clone().objects().iter() {
            if let Some(new) = object.material().and_then(|m| other.get(m)) {
                let mut object = object.as_ref().clone();
                object.set("material", Value::Text(new.clone()));
                piece.set_object(id, object);
            }
        }
        if let Some(Value::Map(files)) = piece.top("files") {
            let mut ours = self.top("files").and_then(Value::map).cloned().unwrap_or_default();
            for (path, about) in files.iter().filter(|(p, _)| {
                self.top("files")
                    .and_then(Value::map)
                    .is_none_or(|o| o.get(p).is_none())
            }) {
                ours.set(path, about.clone());
            }
            self.set_top("files", Value::Map(ours));
        }
        piece
    }

    /// Gives nodes made of nodes another name in a piece when this scene has others by that name.
    fn tell_assets_apart(&self, piece: &mut Scene) {
        let none = Map::default();
        let ours = self.graph_part("assets").unwrap_or(&none);
        loop {
            let theirs = piece.graph_part("assets").cloned().unwrap_or_default();
            let mut new: HashMap<Name, Name> = HashMap::new();
            for (kind, what) in theirs.iter() {
                // two may each have versions the other lacks. The same one twice has to be the same
                let clash = ours
                    .map(kind)
                    .zip(what.map())
                    .is_some_and(|(a, b)| a.iter().any(|(v, x)| b.get(v).is_some_and(|y| x != y)));
                if clash {
                    let names = (2..).map(|n| Name::from(format!("{kind}_{n}")));
                    let mut free = names.filter(|n| ours.get(n).is_none() && theirs.get(n).is_none());
                    new.insert(kind.clone(), free.next().expect("numbers don't end"));
                }
            }
            if new.is_empty() {
                return;
            }
            let other = |v: &Value| new.get(v.text()?).cloned().map(Value::Text);
            let theirs = theirs.iter().map(|(kind, what)| {
                let what = what.changed(&[], &mut |v| other(v)).unwrap_or_else(|| what.clone());
                (new.get(kind).unwrap_or(kind).clone(), what)
            });
            piece.set_graph_part("assets", theirs.collect());
            for (id, node) in self::nodes_of(piece) {
                if let Some(kind) = new.get(&node.kind) {
                    let mut all = node.all().clone();
                    all.set("type", Value::Text(kind.clone()));
                    piece.set_node(&id, Node::of(all));
                }
            }
            // what holds one of them is another one now too, so once more
        }
    }

    /// Whether a setting of a node says what faces are made of, also when it stands for one of a node inside.
    fn says_material(&self, mut node: &Node, mut setting: &str) -> bool {
        for _ in 0..DEEPEST {
            let Some(asset) = self.asset(node) else { break };
            let shown = asset.kind.settings.iter().position(|s| *s.id == *setting);
            let Some((id, inner)) = shown.and_then(|i| asset.settings.get(i)) else {
                return false;
            };
            let Some((_, inside)) = asset.nodes.iter().find(|(inside, _)| inside == id) else {
                return false;
            };
            (node, setting) = (inside, inner);
        }
        let name = || node.setting("name").and_then(Value::text).map(|name| name.trim());
        NAME_MATERIALS.contains(&(&*node.kind, setting))
            && (*node.kind != *"attribute_create" || name() == Some("material"))
    }

    /// A node that names other materials, by what was said before. None: it says nothing of them.
    fn naming(&self, node: &Node, said: &HashMap<Name, Name>) -> Option<Node> {
        let mut new = node.clone();
        for (setting, text) in node.all().map("params").into_iter().flat_map(Map::iter) {
            if let Some(id) = text.text().and_then(|t| said.get(t.trim()))
                && self.says_material(node, setting)
            {
                new.set(setting, Value::Text(id.clone()));
            }
            if let Some(slots) = text.map().filter(|_| is_slots(self.kind(node), setting)) {
                let other = |id: &Value| id.text().and_then(|id| said.get(id)).cloned().map(Value::Text);
                let slots = slots
                    .iter()
                    .map(|(name, id)| (name.clone(), other(id).unwrap_or(id.clone())));
                new.set(setting, Value::Map(slots.collect()));
            }
        }
        (new != *node).then_some(new)
    }

    /// The same of all nodes in the scene's assets.
    fn assets_naming(&self, said: &HashMap<Name, Name>) -> Option<Map> {
        let all = self.graph_part("assets").filter(|_| !said.is_empty())?;
        let mut new = all.clone();
        for (kind, versions) in all.iter() {
            for (version, one) in versions.map().into_iter().flat_map(Map::iter) {
                let Some(nodes) = one.map().and_then(|one| one.map("graph")?.map("nodes")) else {
                    continue;
                };
                for (id, node) in nodes.iter() {
                    if let Some(node) = Node::read(node.clone()).ok().and_then(|node| self.naming(&node, said)) {
                        let path = [&**kind, &**version, "graph", "nodes", &**id];
                        new = with(&new, &path, Value::Map(node.all().clone()));
                    }
                }
            }
        }
        (new != *all).then_some(new)
    }

    /// Takes out the nodes that only these materials need, and the materials.
    fn leave_nodes_of(&mut self, materials: &[Name]) {
        let all: Vec<_> = materials
            .iter()
            .filter_map(|id| self.materials().get(id).cloned())
            .collect();
        let mut gone = self.nodes_of_materials(all.iter().map(|m| &**m));
        materials.iter().for_each(|id| self.set_material(id, None));
        let kept = self.nodes_of_materials(self.materials().iter().map(|(_, m)| &**m));
        let made: Vec<Name> = self
            .objects()
            .iter()
            .flat_map(|(_, o)| o.node().into_iter().chain(o.paint()).cloned())
            .collect();
        let asked = self.nodes().iter().map(|(id, _)| id).filter(|id| !gone.contains(*id));
        let mut next: Vec<Name> = made.into_iter().chain(kept).chain(asked.cloned()).collect();
        let mut seen = HashSet::new();
        while let Some(id) = next.pop() {
            if seen.insert(id.clone()) {
                gone.remove(&id);
                next.extend(self.wires_in(&id).map(|w| w.from.clone()));
            }
        }
        gone.iter().for_each(|id| self.remove_node(id));
    }

    /// What nothing uses: nodes that no object is made of, that nothing looks at and that do nothing by themselves (`does` says
    /// so for a type), and nodes made of nodes that are in no node. What is marked with "keep" stays, with all it is made of.
    pub fn unused(&self, does: impl Fn(&str) -> bool) -> (Vec<Name>, Vec<Name>) {
        let mut next: Vec<Name> = self.display().cloned().into_iter().collect();
        for (_, object) in self.objects().iter() {
            next.extend(object.node().cloned());
            each_id(object.all(), &mut |may| {
                next.extend(may.iter().map(|id| Name::from(*id)));
                None
            });
        }
        let unused = self.unused_materials();
        let materials = self.materials().iter().filter(|(id, _)| !unused.contains(id));
        next.extend(self.nodes_of_materials(materials.map(|(_, m)| &**m)));
        for (id, node) in self.nodes().iter() {
            if does(&node.kind) || node.all().get("keep") == Some(&Value::Bool(true)) {
                next.push(id.clone());
            }
        }
        for (_, action) in self.actions().iter() {
            action.all().changed(&["label"], &mut |v| {
                next.extend(v.text().and_then(|t| self.nodes().name(t)).cloned());
                None
            });
        }
        // other parts of the file may name a node
        self.each_text(&["format", "window", "files", "info"], &mut |text| {
            next.extend(self.nodes().name(text).cloned());
        });
        let mut used = HashSet::new();
        while let Some(id) = next.pop() {
            let Some((id, node)) = self.nodes().full(&id).filter(|(id, _)| !used.contains(*id)) else {
                continue;
            };
            used.insert(id.clone());
            next.extend(self.wires_in(id).map(|w| w.from.clone()));
            each_id(node.all(), &mut |may| {
                next.extend(may.iter().map(|id| Name::from(*id)));
                None
            });
        }
        let nodes = self
            .nodes()
            .iter()
            .map(|(id, _)| id)
            .filter(|id| !used.contains(*id))
            .cloned()
            .collect();
        let known = self.assets_of(self);
        let assets = self.graph_part("assets").into_iter().flat_map(Map::iter);
        (
            nodes,
            assets
                .map(|(kind, _)| kind)
                .filter(|k| known.get(k).is_none())
                .cloned()
                .collect(),
        )
    }

    /// Takes out nodes made of nodes.
    pub fn remove_assets(&mut self, kinds: &[Name]) {
        let mut all = self.graph_part("assets").cloned().unwrap_or_default();
        kinds.iter().for_each(|kind| drop(all.take(kind)));
        self.set_graph_part("assets", all);
    }

    /// What this piece points at and doesn't hold: an object that is followed or an expression looks at.
    pub fn left_behind(&self) -> BTreeSet<Name> {
        let mut ids = self.ids();
        ids.extend(self.materials().iter().map(|(id, _)| id.clone()));
        let mut all = BTreeSet::new();
        let objects = self.objects().iter().map(|(_, o)| o.all());
        for one in objects.chain(self.nodes().iter().map(|(_, n)| n.all())) {
            each_id(one, &mut |may| {
                let known = may.iter().position(|id| ids.contains(*id));
                if known.is_none() {
                    all.extend(may.last().filter(|id| !id.is_empty()).map(|id| Name::from(*id)));
                }
                None
            });
        }
        all
    }
}

impl Node {
    /// The same with other ids, wherever it names one, also in its expressions.
    pub fn with_ids(&self, new: &HashMap<Name, Name>) -> Node {
        Node::of(renamed(self.all(), new))
    }

    /// The same where what made the faces that it names goes by other ids. None when it names none of those.
    pub fn with_makers(&self, new: impl Fn(&str) -> Option<Name>) -> Option<Node> {
        let mut how = |may: &[&str]| new(may[0]).map(|id| (0, id));
        let all = self.all().changed(&["label", "note"], &mut |v| match v {
            Value::Map(one) => face(one, &mut how).map(Value::Map),
            Value::Text(text) => faces_in(text, &mut how),
            _ => None,
        })?;
        Some(Node::of(all))
    }

    /// What made the faces that a setting names.
    pub fn makers(&self, setting: &str) -> Vec<Name> {
        let mut all = vec![];
        if let Some(value) = self.setting(setting) {
            value.changed(&[], &mut |v| {
                face(v.map()?, &mut |may| {
                    all.push(may[0].into());
                    None
                });
                None
            });
        }
        all
    }
}

impl Action {
    pub fn with_ids(&self, new: &HashMap<Name, Name>) -> Action {
        Action::read(renamed(self.all(), new))
    }
}

fn copied((name, value): (&Name, &Value)) -> (Name, Value) {
    (name.clone(), value.clone())
}

/// The same with another value at the end of a path of maps.
fn with(all: &Map, path: &[&str], value: Value) -> Map {
    let (mut all, (first, rest)) = (all.clone(), path.split_first().expect("a path leads somewhere"));
    let value = match rest {
        [] => value,
        _ => Value::Map(with(all.map(first).unwrap_or(&Map::default()), rest, value)),
    };
    all.set(first, value);
    all
}

fn nodes_of(scene: &Scene) -> Vec<(Name, std::sync::Arc<Node>)> {
    scene.nodes().iter().map(|(id, n)| (id.clone(), n.clone())).collect()
}

fn renamed(all: &Map, new: &HashMap<Name, Name>) -> Map {
    each_id(all, &mut |may| {
        may.iter()
            .enumerate()
            .find_map(|(i, id)| Some((i, new.get(*id)?.clone())))
    })
}

/// Is given what may be an id, the likeliest first, and says which it was and what comes in its place.
type How<'a> = &'a mut dyn FnMut(&[&str]) -> Option<(usize, Name)>;

/// Asks about every id that an object or a node names, and puts in what `how` gives for it.
fn each_id(all: &Map, how: How) -> Map {
    // one of ours is one wherever it stands. One of the old app only where nothing but ids can be
    let ours = |t: &str| crate::Ids::from(t).is_some();
    let mut changed = all.clone();
    for (name, value) in all.iter() {
        let new = match &**name {
            "label" | "note" | "type" => None,
            key if POINTS.contains(&key) => value.changed(&[], &mut |v| one_id(v, how)),
            "constraints" => value.list().map(|all| {
                let one = |v: &Value| match v {
                    Value::Map(m) => Value::Map(target(m, how)),
                    other => other.clone(),
                };
                Value::List(all.iter().map(one).collect())
            }),
            "expr" => value.changed(&[], &mut |v| Some(Value::Text(looked_at(v.text()?, how)?.into()))),
            // what a net shows of the nodes in it
            "params" if value.list().is_some() => value.changed(&[], &mut |v| {
                let mut one = v.map()?.clone();
                one.set("target", setting(one.text("target")?, how)?.as_str().into());
                Some(Value::Map(one))
            }),
            "params" if all.text("type").is_some_and(|t| **t == *crate::OF_OBJECTS) => value.map().map(|settings| {
                let mut new = settings.clone();
                for name in ["object", "collection", "from"] {
                    if let Some(id) = settings.get(name).and_then(|v| one_id(v, how)) {
                        new.set(name, id);
                    }
                }
                Value::Map(new)
            }),
            _ => value.changed(&[], &mut |v| match v {
                Value::Text(t) if ours(t) => one_id(v, how),
                Value::Text(t) => faces_in(t, how),
                Value::Map(m) => face(m, how).map(Value::Map),
                _ => None,
            }),
        };
        if let Some(new) = new {
            changed.set(name, new);
        }
    }
    changed
}

fn one_id(value: &Value, how: How) -> Option<Value> {
    how(&[value.text()?]).map(|(_, id)| Value::Text(id))
}

/// What made a face: a node, or one inside an asset, `shelf/board`. That one goes along with the node of the asset.
fn maker(value: &Value, how: How) -> Option<Value> {
    let id = value.text()?;
    let Some((asset, _)) = id.split_once('/') else {
        return one_id(value, how);
    };
    let (which, new) = how(&[id, asset])?;
    Some(Value::Text(match which {
        0 => new,
        _ => format!("{new}{}", &id[asset.len()..]).into(),
    }))
}

/// The face of a part, `{"shape": "plate", "face": "+z", "copies": [["row", 3]]}`: only ids stand in `shape` and at the start of
/// each of `copies`. Or `{"step": "cut"}`, a step that another one repeats. None when it is something else or all stays.
fn face(all: &Map, how: How) -> Option<Map> {
    if let Some(step) = all.get("step").filter(|_| all.iter().count() == 1) {
        let mut new = all.clone();
        new.set("step", maker(step, how)?);
        return Some(new);
    }
    let (shape, _) = all.get("shape").zip(all.text("face"))?;
    let mut new = None;
    if let Some(shape) = maker(shape, how) {
        new.get_or_insert_with(|| all.clone()).set("shape", shape);
    }
    let copies = all.get("copies").and_then(Value::list).unwrap_or_default();
    let mut other = copies.to_vec();
    for copy in &mut other {
        if let Value::List(one) = copy
            && let Some(step) = one.first().and_then(|step| maker(step, how))
        {
            *copy = Value::List(std::iter::once(step).chain(one[1..].iter().cloned()).collect());
        }
    }
    if other != copies {
        new.get_or_insert_with(|| all.clone())
            .set("copies", Value::List(other.into()));
    }
    new
}

/// The bevels of the old app are a list written as text, with such faces in it.
fn faces_in(text: &str, how: How) -> Option<Value> {
    if !text.starts_with('[') || !text.contains("\"face\"") {
        return None;
    }
    let all = Value::read(text).ok()?;
    let new = all.changed(&[], &mut |v| face(v.map()?, how).map(Value::Map))?;
    Some(new.write_short().as_str().into())
}

/// A constraint names what it goes by in `target`, or in entries of its own kind that end like that.
fn target(all: &Map, how: How) -> Map {
    let one = |(name, value): (&Name, &Value)| {
        let points = name.ends_with("target") || name.ends_with("targets");
        let new = points.then(|| value.changed(&[], &mut |v| one_id(v, how))).flatten();
        (name.clone(), new.unwrap_or_else(|| value.clone()))
    };
    all.iter().map(one).collect()
}

/// A setting of something, `table.size.x`.
fn setting(channel: &str, how: How) -> Option<String> {
    // an old id can have dots in it, so the longest that is known counts
    let cuts: Vec<usize> = channel.rmatch_indices('.').map(|(i, _)| i).collect();
    let may: Vec<&str> = cuts.iter().map(|cut| &channel[..*cut]).collect();
    let (which, id) = how(&may)?;
    Some(format!("{id}{}", &channel[cuts[which]..]))
}

/// An expression where `ch("table.size.x")` looks at something else. None when all stays.
fn looked_at(text: &str, how: How) -> Option<String> {
    replace_names(text, &mut |channel| setting(channel, how))
}

/// An expression with other names in its `ch("...")`: what `how` gives for each. None when all stay.
pub fn replace_names(text: &str, how: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let (mut new, mut rest, mut any) = (String::new(), text, false);
    while let Some(at) = rest.find("ch(") {
        let (before, after) = rest.split_at(at + 3);
        new.push_str(before);
        rest = after;
        let open = rest.trim_start();
        let Some(quote) = open.chars().next().filter(|c| "\"'".contains(*c)) else {
            continue;
        };
        let skipped = rest.len() - open.len() + 1;
        let Some(end) = rest[skipped..].find(quote) else {
            continue;
        };
        let channel = &rest[skipped..skipped + end];
        if let Some(other) = how(channel) {
            any = true;
            new.push_str(&rest[..skipped]);
            new.push_str(&other);
            rest = &rest[skipped + end..];
        }
    }
    new.push_str(rest);
    any.then_some(new)
}

#[test]
fn expressions_look_at_the_copies() {
    let mut how = |may: &[&str]| {
        let which = may.iter().position(|id| ["a.b", "box"].contains(id))?;
        Some((which, Name::from("~new")))
    };
    for (old, new) in [
        (
            r#"ch("box.size.x") * 2 + ch( 'a.b.at')"#,
            Some(r#"ch("~new.size.x") * 2 + ch( '~new.at')"#),
        ),
        (r#"ch("other.box") + sin(F)"#, None),
        (r#"ch("box.x"#, None),
    ] {
        assert_eq!(looked_at(old, &mut how).as_deref(), new);
    }
}
