// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps a shape is made of, in the order they are done, for the step list and the commands behind it. They are the nodes of
//! the graph and nothing else: the list, the node editor and a script show the same thing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use orrastra_nodes::{Anchor, Followed, Time, footing};
use orrastra_scene::{Name, Node, Scene, Value, Wire};

use crate::commands::{is_shape, moved};

/// Steps that are done one after the other, each to what the one before it made.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Chain {
    /// First to last.
    pub steps: Vec<Name>,
    /// What the first one goes on from, when another chain has that too.
    pub before: Option<Arc<Wire>>,
}

/// One line of the step list.
#[derive(Clone, Debug, PartialEq)]
pub struct StepRow {
    pub id: Name,
    /// 0 for the steps of the shape itself, 1 for those of something that is cut into it or joined with it, and so on.
    pub depth: usize,
    /// The step this one goes into, for all but the shape's own.
    pub into: Option<Name>,
    /// Others go into it, which have rows of their own under it.
    pub holds: bool,
    /// Nothing comes before it, so it stays the first.
    pub first: bool,
}

/// All steps of a shape.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Steps {
    pub rows: Vec<StepRow>,
    pub(crate) chains: Vec<Chain>,
    /// Those that hang on a face or an edge that is gone, once [`Steps::find_lost`] has looked.
    pub lost: HashSet<Name>,
}

/// The wire that brings a step what it changes. None for one that makes a shape from nothing.
pub(crate) fn main_wire(scene: &Scene, id: &str) -> Option<Arc<Wire>> {
    let wires = || {
        let all = scene.wires_in(id).filter(|w| !w.muted());
        all.filter(|w| scene.nodes().get(&w.from).is_some())
    };
    let Some(kind) = scene.kind(scene.nodes().get(id)?) else {
        return wires().next().cloned(); // of a type we don't have it is a guess, but better than to end there
    };
    let gives = kind.outputs.first().map(|o| &o.carries);
    // a folder holds layers too, which are not those below it
    let only = gives.is_some_and(|g| matches!(&**g, "layers" | "mask"));
    let same = kind.inputs.iter().filter(|i| Some(&i.carries) == gives);
    let same = same.take(if only { 1 } else { usize::MAX });
    let shapes = kind.inputs.iter().filter(|i| is_shape(i)); // it turns one sort of shape into another
    same.chain(shapes)
        .find_map(|i| wires().find(|w| w.into == i.id))
        .cloned()
}

impl Steps {
    /// Those of what ends in `last`.
    pub fn of(scene: &Scene, last: &Name) -> Steps {
        Steps::in_order(scene, last, false)
    }

    /// Layers of paint, and what goes into each, the topmost first.
    pub fn layers(scene: &Scene, top: &Name) -> Steps {
        Steps::in_order(scene, top, true)
    }

    fn in_order(scene: &Scene, last: &Name, last_first: bool) -> Steps {
        let mut all = Steps::default();
        let mut seen: HashSet<Name> = HashSet::new();
        // what goes into which step, by the place of the chain
        let mut inside: HashMap<Name, Vec<usize>> = HashMap::new();
        let mut next: Vec<(Name, Option<Name>)> = vec![(last.clone(), None)];
        while let Some((end, into)) = next.pop() {
            if seen.contains(&end) {
                continue;
            }
            let (mut steps, mut before, mut at) = (vec![], None, end);
            while seen.insert(at.clone()) {
                steps.push(at.clone());
                let Some(wire) = main_wire(scene, &at) else { break };
                if seen.contains(&wire.from) {
                    before = Some(wire);
                    break;
                }
                at = wire.from.clone();
            }
            steps.reverse();
            for step in &steps {
                let main = main_wire(scene, step);
                let others = scene.wires_in(step).filter(|w| !w.muted() && Some(*w) != main.as_ref());
                let others = others.filter(|w| scene.nodes().get(&w.from).is_some());
                next.extend(others.map(|w| (w.from.clone(), Some(step.clone()))));
            }
            if let Some(into) = into {
                inside.entry(into).or_default().push(all.chains.len());
            }
            all.chains.push(Chain { steps, before });
        }
        // the rows, without calling itself: how deep a scene goes is up to who made it
        let mut left: Vec<(usize, usize, usize, Option<Name>)> = vec![(0, 0, 0, None)];
        while let Some((chain, at, depth, into)) = left.pop() {
            let of = &all.chains[chain];
            if at == of.steps.len() {
                continue;
            }
            let id = &of.steps[if last_first { of.steps.len() - 1 - at } else { at }];
            left.push((chain, at + 1, depth, into.clone()));
            let within = inside.get(id).map_or(&[][..], |c| c);
            // they were met last to first
            left.extend(within.iter().map(|c| (*c, 0, depth + 1, Some(id.clone()))));
            all.rows.push(StepRow {
                id: id.clone(),
                depth,
                into,
                holds: !within.is_empty(),
                first: !last_first && at == 0 && of.before.is_none(),
            });
        }
        all
    }

    /// Looks which steps have lost what they hang on. Their shapes are gone through, so not on the window's thread.
    pub fn find_lost(&mut self, scene: &Scene, time: Time) {
        let lost = self.rows.iter().filter(|r| !lost_parts(scene, &r.id, time).is_empty());
        self.lost = lost.map(|r| r.id.clone()).collect();
    }

    pub fn has(&self, id: &str) -> bool {
        self.rows.iter().any(|r| *r.id == *id)
    }

    /// Whether these steps can come right after another one, or why not.
    pub fn goes_after(&self, scene: &Scene, steps: &[Name], after: &str) -> Result<()> {
        moved(scene, self, steps, after).map(drop)
    }

    /// The chain a step is in, by its place, and where it stands there.
    pub(crate) fn place(&self, id: &str) -> Option<(usize, usize)> {
        let mut all = self.chains.iter().enumerate();
        all.find_map(|(i, c)| Some((i, c.steps.iter().position(|s| **s == *id)?)))
    }

    /// What each step of a chain hangs on among those before it: a face of theirs, by name, or what they made.
    pub(crate) fn hang(&self, scene: &Scene, chain: usize) -> Vec<Vec<usize>> {
        let steps = &self.chains[chain].steps;
        let at: HashMap<&Name, usize> = steps.iter().zip(0..).collect();
        // what goes into a step from beside counts as part of it
        let mut beside: HashMap<Name, usize> = HashMap::new();
        let mut hang: Vec<Vec<usize>> = vec![vec![]; steps.len()];
        for (i, step) in steps.iter().enumerate() {
            let main = main_wire(scene, step);
            let others = scene.wires_in(step).filter(|w| Some(*w) != main.as_ref());
            let mut next: Vec<Name> = others.map(|w| w.from.clone()).collect();
            while let Some(id) = next.pop() {
                match at.get(&id) {
                    Some(on) => hang[i].push(*on),
                    None if !beside.contains_key(&id) => {
                        next.extend(scene.wires_in(&id).map(|w| w.from.clone()));
                        beside.insert(id, i);
                    }
                    None => {}
                }
            }
        }
        let place = |id: &Name| at.get(id).or_else(|| beside.get(id)).copied();
        let own = steps.iter().zip(0..).chain(beside.iter().map(|(id, i)| (id, *i)));
        for (id, i) in own {
            let faces = scene.nodes().get(id).map_or(vec![], |n| faces_of(n));
            hang[i].extend(faces.iter().filter_map(place));
        }
        for (i, on) in hang.iter_mut().enumerate() {
            on.retain(|on| *on < i);
            on.sort_unstable();
            on.dedup();
        }
        hang
    }
}

/// The faces and edges a step hangs on that are not there in what it goes on from, each with the setting that names it.
pub fn lost_parts(scene: &Scene, step: &Name, time: Time) -> Vec<(&'static str, Anchor)> {
    let mut all = vec![];
    let Some(node) = scene.nodes().get(step) else {
        return all;
    };
    for (setting, part) in named_parts(node) {
        let Some(before) = main_wire(scene, step) else { break };
        let on = footing(scene, &before.from, time);
        if on.is_solid() && Followed::of(&part, false, &on).is_none() {
            all.push((setting, part));
        }
    }
    all
}

/// The places by which a step hangs on those before it.
fn named_parts(node: &Node) -> impl Iterator<Item = (&'static str, Anchor)> {
    let counts = |setting: &str| match setting {
        "on" => node.setting("stays") != Some(&Value::Bool(true)),
        "up_to" => node.setting("until").and_then(Value::text) == Some("face"),
        _ => true,
    };
    let settings = ["on", "up_to", "faces", "edges"].into_iter().filter(move |s| counts(s));
    settings.flat_map(|setting| {
        let named = node.setting(setting).and_then(Value::list).unwrap_or_default();
        named.iter().filter_map(move |v| Some((setting, Anchor::read(v).ok()?)))
    })
}

/// Goes through every place in a setting where the id of a step stands because a face or a copy is said by it.
pub(crate) fn each_face(value: &Value, new: &mut dyn FnMut(&Name) -> Option<Name>) -> Option<Value> {
    match value {
        Value::Map(all) => {
            let mut changed = all.clone();
            let names = |key: &str| match key {
                "shape" => all.text("face").is_some(),
                "step" => all.iter().count() == 1, // one that another step repeats
                _ => false,
            };
            for (key, value) in all.iter() {
                let one = match value {
                    Value::Text(id) if names(key) => new(id).map(Value::Text),
                    // [["row", 3], ...]: the step that made the copies, and which it is
                    Value::List(copies) if **key == *"copies" => {
                        let mut any = false;
                        let one = |copy: &Value| match copy.list() {
                            Some([Value::Text(id), rest @ ..]) => match new(id) {
                                Some(id) => {
                                    any = true;
                                    Value::List(std::iter::once(Value::Text(id)).chain(rest.iter().cloned()).collect())
                                }
                                None => copy.clone(),
                            },
                            _ => copy.clone(),
                        };
                        let copies: Vec<Value> = copies.iter().map(one).collect();
                        any.then(|| Value::List(copies.into()))
                    }
                    _ => each_face(value, new),
                };
                if let Some(one) = one {
                    changed.set(key, one);
                }
            }
            (changed != *all).then_some(Value::Map(changed))
        }
        Value::List(all) => {
            let one: Vec<Option<Value>> = all.iter().map(|v| each_face(v, new)).collect();
            let any = one.iter().any(Option::is_some);
            let whole = one
                .into_iter()
                .zip(all.iter())
                .map(|(new, old)| new.unwrap_or_else(|| old.clone()));
            any.then(|| Value::List(whole.collect()))
        }
        _ => None,
    }
}

/// The steps whose faces a step names.
fn faces_of(node: &Node) -> Vec<Name> {
    let mut all = vec![];
    let settings = node.all().map("params");
    for (_, value) in settings.iter().flat_map(|s| s.iter()) {
        each_face(value, &mut |id| {
            all.push(id.clone());
            None
        });
    }
    all
}
