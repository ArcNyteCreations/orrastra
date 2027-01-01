// SPDX-License-Identifier: GPL-3.0-or-later
//! What is different between two versions of a scene, for the list of what an AI did and for the AI itself.

use std::collections::BTreeSet;

use orrastra_scene::{Map, Name, Scene, Value};

/// So many of each are written out; how many there are is always said.
const SHOWN: usize = 50;

/// Things by id, each with what people call it.
type Things = Vec<(Name, Name)>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub made: Things,
    pub changed: Things,
    pub deleted: Things,
    /// Nodes that belong to none of these objects' own steps are counted, not named.
    pub nodes: usize,
    /// The scene's own settings.
    pub settings: Vec<Name>,
    /// Everything it touched, to see whether two changes meet.
    touched: BTreeSet<Name>,
}

impl Changes {
    pub fn between(before: &Scene, now: &Scene) -> Changes {
        let [objects, collections, tops, actions, materials] = now.differs_beside(before);
        let nodes = now.differs(before);
        let mut all = Changes {
            nodes: nodes.len(),
            settings: tops.iter().filter(|t| ***t != *"window").cloned().collect(),
            ..Changes::default()
        };
        // an object whose shape changed is what a person sees change
        let mut seen = objects.clone();
        for node in &nodes {
            seen.extend(last_of(now, node));
        }
        for id in &seen {
            match (before.objects().get(id).is_some(), now.objects().get(id).is_some()) {
                (false, true) => all.made.push((id.clone(), now.label(id).clone())),
                (true, false) => all.deleted.push((id.clone(), before.label(id).clone())),
                _ => all.changed.push((id.clone(), now.label(id).clone())),
            }
        }
        let collection = |s: &Scene, id: &Name| s.collections().get(id).map(|c| c.label().unwrap_or(id).clone());
        let material = |s: &Scene, id: &Name| s.materials().get(id).map(|m| m.label().unwrap_or(id).clone());
        let beside = collections
            .iter()
            .map(|id| (id, collection(before, id), collection(now, id)));
        for (id, was, is) in beside.chain(materials.iter().map(|id| (id, material(before, id), material(now, id)))) {
            match (was, is) {
                (None, Some(label)) => all.made.push((id.clone(), label)),
                (Some(label), None) => all.deleted.push((id.clone(), label)),
                (_, Some(label)) => all.changed.push((id.clone(), label)),
                _ => {}
            }
        }
        all.touched = nodes
            .into_iter()
            .chain(seen)
            .chain(collections)
            .chain(materials)
            .chain(tops)
            .chain(actions)
            .collect();
        all
    }

    pub fn is_empty(&self) -> bool {
        self.touched.is_empty()
    }

    /// What both touched, by the names people know.
    pub fn both(&self, other: &Changes) -> Vec<Name> {
        let meet = self.touched.intersection(&other.touched);
        let called = |id: &Name| {
            let all = [&other.changed, &other.deleted, &other.made].into_iter().flatten();
            all.filter(|(i, _)| i == id).map(|(_, l)| l.clone()).next()
        };
        meet.map(|id| called(id).unwrap_or(id.clone())).collect()
    }

    /// In a line, for people.
    pub fn line(&self) -> String {
        let one = |did: &str, all: &Things| match &all[..] {
            [] => None,
            [(_, label)] => Some(format!("{did} {label}")),
            all => Some(format!("{did} {}", all.len())),
        };
        let all = [
            ("made", &self.made),
            ("changed", &self.changed),
            ("deleted", &self.deleted),
        ];
        let all: Vec<String> = all.into_iter().filter_map(|(did, all)| one(did, all)).collect();
        match () {
            () if !all.is_empty() => all.join(", "),
            () if !self.is_empty() => "changed what no object shows".into(),
            () => "changed nothing".into(),
        }
    }

    pub fn value(&self) -> Value {
        let things = |all: &Things| {
            let shown = all
                .iter()
                .take(SHOWN)
                .map(|(id, label)| (id.clone(), Value::Text(label.clone())));
            let mut map: Map = shown.collect();
            if all.len() > SHOWN {
                map.set("and more", Value::Int((all.len() - SHOWN) as i64));
            }
            Value::Map(map)
        };
        let mut said = Map::default();
        for (name, all) in [
            ("made", &self.made),
            ("changed", &self.changed),
            ("deleted", &self.deleted),
        ] {
            if !all.is_empty() {
                said.set(name, things(all));
            }
        }
        if self.nodes > 0 {
            said.set("nodes touched", Value::Int(self.nodes as i64));
        }
        if !self.settings.is_empty() {
            let all: Vec<Value> = self.settings.iter().cloned().map(Value::Text).collect();
            said.set("scene settings", Value::List(all.into()));
        }
        Value::Map(said)
    }
}

/// The objects a node is part of.
fn last_of(scene: &Scene, node: &Name) -> BTreeSet<Name> {
    let (mut next, mut seen, mut all) = (vec![node.clone()], BTreeSet::new(), BTreeSet::new());
    while let Some(node) = next.pop() {
        if seen.len() > 1000 || !seen.insert(node.clone()) {
            continue;
        }
        all.extend(scene.objects_of(&node).chain(scene.painted_by(&node)).cloned());
        next.extend(scene.wires_out(&node).map(|w| w.to.clone()));
    }
    all
}
