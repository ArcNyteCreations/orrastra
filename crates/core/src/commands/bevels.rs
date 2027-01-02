// SPDX-License-Identifier: GPL-3.0-or-later
//! Bevels on edges that a person picked. Each pick is one step of its object, and an edge is in one of them only.

use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, anyhow, ensure};
use orrastra_field::{Handle, HandleKind, Which};
use orrastra_nodes::Anchor;
use orrastra_scene::{Kind, Name, Range, Scene, Setting, Value, kind};

use super::mirrored::{Under, is_mirror, one_side};
use super::nodes::STEP;
use super::steps::put_on;
use super::{Args, Command, Run, Where, find_object, maybe, new, plain, switch, text};
use crate::Edit;

/// The type of node that has them.
pub const BEVEL: &str = "field_edge_bevel";
/// What it is told of how they look.
const LOOKS: [&str; 5] = ["size", "style", "ratio", "held", "follow"];

pub(super) fn list() -> Vec<Command> {
    let of_step = |id: &str| -> Setting {
        let all = kind(BEVEL).expect("it is in our own list");
        all.setting(id).expect("it is one of its settings").clone()
    };
    let size = |size: Setting| match size.kind {
        // it begins with nothing, and the hand pulls it out
        Kind::Number(range) => Setting {
            kind: Kind::Number(Range { decimals: 4, ..range }),
            default: 0.0.into(),
            ..size
        },
        _ => size,
    };
    vec![Command {
        words: "round chamfer fillet edge corner width soften",
        at: Where::View,
        inputs: vec![
            maybe(text(
                "parts",
                "Edges",
                "A list of edges, as app.get_parts() gives it; those that are picked when left out. One that a bevel made \
                 stands for all edges of that bevel",
            )),
            size(of_step("size")),
            of_step("style"),
            of_step("ratio"),
            of_step("held"),
            // a step from before there was this stays as it was
            Setting {
                default: true.into(),
                ..of_step("follow")
            },
            Setting {
                default: true.into(),
                ..switch(
                    "copies",
                    "All Copies",
                    "An edge of a copy is beveled on every copy, those to come too",
                )
            },
            one_side(),
            new(),
        ],
        ..plain(
            "bevel",
            "Bevel",
            ("Object", 3),
            "Round or flatten the picked edges. Move the mouse away from them to pull it larger, or type a size. Edges that have a \
             bevel already get this one in its place",
            Run::Change(bevel),
        )
    }]
}

/// The steps that bevel picked edges, among all that an object is made of. The first is the nearest to what it shows.
fn steps(scene: &Scene, object: &Name) -> Vec<Name> {
    let shows = scene.objects().get(object).and_then(|o| o.node().cloned());
    let (mut next, mut seen, mut all) = (Vec::from_iter(shows), HashSet::new(), vec![]);
    while let Some(at) = next.pop() {
        if !seen.insert(at.clone()) {
            continue;
        }
        if scene.nodes().get(&at).is_some_and(|n| *n.kind == *BEVEL) {
            all.push(at.clone());
        }
        next.extend(scene.wires_in(&at).map(|w| w.from.clone()));
    }
    all
}

/// The edges a step has. What can't be read is left alone.
fn edges_of(scene: &Scene, step: &Name) -> Vec<Value> {
    let node = scene.nodes().get(step);
    let edges = node.and_then(|n| n.setting("edges")).and_then(Value::list);
    edges.unwrap_or_default().to_vec()
}

/// Whether a setting only keeps what the old app wrote down, and there is nothing in it.
pub fn is_left_over(setting: &Setting, value: Option<&Value>) -> bool {
    *setting.id == *"edits" && value.is_none_or(|v| *v == setting.default)
}

/// The step that made this part, when it is one that bevels.
pub fn bevel_of(scene: &Scene, part: &Anchor) -> Option<Name> {
    let made = part.handle.of.iter().map(|face| Name::from(&*face.by));
    let is_one = |step: &Name| scene.nodes().get(step).is_some_and(|n| *n.kind == *BEVEL);
    made.into_iter().find(is_one)
}

/// The step that this edge has its bevel from, or that made this part.
pub fn beveled_by(scene: &Scene, part: &Anchor) -> Option<Name> {
    let object = part.object.as_ref()?;
    let has = |step: &Name| {
        let edges = edges_of(scene, step);
        edges
            .iter()
            .filter_map(|e| Anchor::read(e).ok())
            .any(|e| covers(&e.handle, &part.handle))
    };
    bevel_of(scene, part).or_else(|| steps(scene, object).into_iter().find(has))
}

/// Whether the first name means the second as well: the same one, or it says every copy.
fn covers(all: &Handle, one: &Handle) -> bool {
    all == one || *all == on_every_copy(one.clone())
}

fn on_every_copy(handle: Handle) -> Handle {
    every_copy_by(handle, |_| true)
}

/// On every copy that these steps made.
fn every_copy_by(mut handle: Handle, made: impl Fn(&str) -> bool) -> Handle {
    let copies = handle.of.iter_mut().flat_map(|face| &mut face.copies);
    for (_, which) in copies.filter(|(by, _)| made(by)) {
        *which = Which::Every;
    }
    handle.of.sort();
    handle
}

/// The same place on the edge, which is now one of every copy that these steps made.
fn on_all(mut edge: Anchor, made: impl Fn(&str) -> bool) -> Anchor {
    let on = edge.handle.of[edge.on].clone();
    edge.handle = every_copy_by(edge.handle, made);
    let same = |f: &orrastra_field::Face| (&f.by, f.solid, &f.side) == (&on.by, on.solid, &on.side);
    edge.on = edge.handle.of.iter().position(same).unwrap_or(0);
    edge
}

fn bevel(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut parts: Vec<Anchor> = vec![];
    match args.0.get("parts").filter(|p| **p != Value::Null) {
        None => parts.extend(edit.state.parts.iter().cloned()),
        Some(given) => {
            let given = given.list();
            for part in given.ok_or_else(|| anyhow!("Edges are a list, as app.get_parts() gives it"))? {
                let mut part = Anchor::read(part)?;
                let object = part.object.take().or(edit.state.active.clone());
                let object = object.ok_or_else(|| anyhow!("No object is active"))?;
                part.object = Some(find_object(&edit.state, &object)?);
                parts.push(part);
            }
        }
    }
    ensure!(
        !parts.is_empty(),
        "Pick an edge first: with the Shape tool (Tab), edges light up and a click picks them"
    );
    let mut on: BTreeMap<Name, Vec<Anchor>> = BTreeMap::new();
    // what a bevel made stands for the edges that it has
    for part in parts {
        let object = part.object.clone().expect("each has one by now");
        let all = on.entry(object).or_default();
        let made = bevel_of(&edit.state.scene, &part);
        let more = match made {
            Some(step) => {
                let edges = edges_of(&edit.state.scene, &step);
                edges.iter().filter_map(|e| Anchor::read(e).ok()).collect()
            }
            None => vec![part],
        };
        for mut one in more.into_iter().filter(|p| p.handle.kind == HandleKind::Edge) {
            if args.is("copies") {
                // whether a mirror counts is known only once it is known where the step goes
                one = on_all(one, |step| !is_mirror(&edit.state.scene, step));
            }
            if !all.iter().any(|p| p.handle == one.handle) {
                all.push(one);
            }
        }
    }
    on.retain(|_, edges| !edges.is_empty());
    ensure!(
        !on.is_empty(),
        "Only edges can be beveled. Pick one: with the Shape tool, 2 lights up only edges"
    );
    // objects that share a shape have its steps together
    let mut done = HashSet::new();
    let mut nodes = vec![];
    for (object, edges) in on {
        let shape = edit.object(&object)?.node().cloned();
        if let Some(shape) = shape.filter(|s| !done.insert(s.clone())) {
            let label = edit.label(&object);
            edit.say(format!(
                "{label} shares its shape with another picked object, so only that one's edges got a bevel"
            ));
            done.insert(shape);
            continue;
        }
        // one where both halves of a mirrored part meet is there only after the mirror, and the others go before it
        let mut groups: Vec<(usize, Vec<Anchor>)> = vec![];
        for edge in edges {
            let passes = match args.is("one_side") {
                true => 0,
                false => mirrors_passed(edit, &object, &edge)?,
            };
            match groups.iter_mut().find(|(many, _)| *many == passes) {
                Some((_, group)) => group.push(edge),
                None => groups.push((passes, vec![edge])),
            }
        }
        for (_, edges) in groups {
            nodes.push(on_object(edit, args, &object, edges)?);
        }
    }
    edit.state.nodes = nodes.into();
    Ok(())
}

fn mirrors_passed(edit: &Edit, object: &Name, edge: &Anchor) -> Result<usize> {
    let shape = edit.object(object)?.node().cloned();
    Ok(shape.map_or(0, |shape| Under::of(edit, &shape, std::slice::from_ref(edge)).many()))
}

/// Puts one step with these edges on an object, or uses the one that has no others. Every other step lets go of them.
fn on_object(edit: &mut Edit, args: &Args, object: &Name, mut edges: Vec<Anchor>) -> Result<Name> {
    let shape = edit.object(object)?.node().cloned();
    let shape = shape.ok_or_else(|| anyhow!("{} has no shape", edit.label(object)))?;
    // those that one side of a mirrored part has for itself stay so
    let has = |step: &Name, edge: &Anchor| {
        let old = edges_of(&edit.state.scene, step);
        let mut old = old.iter().filter_map(|e| Anchor::read(e).ok());
        old.any(|old| covers(&edge.handle, &old.handle))
    };
    let known = steps(&edit.state.scene, object);
    let known = known.iter().any(|step| edges.iter().all(|edge| has(step, edge)));
    let under = match known || args.is("one_side") {
        true => Under::default(),
        false => Under::of(edit, &shape, &edges),
    };
    let mut own: Vec<Anchor> = vec![];
    for edge in edges {
        let (mut edge, _) = under.source(&edge);
        if args.is("copies") && !args.is("one_side") && !known {
            edge = on_all(edge, |_| true);
        }
        if !own.iter().any(|e| e.handle == edge.handle) {
            own.push(edge);
        }
    }
    edges = own;
    let mut kept = None;
    for step in steps(&edit.state.scene, object) {
        let old = edges_of(&edit.state.scene, &step);
        let taken = |e: &Value| {
            let known = Anchor::read(e).ok();
            known.is_some_and(|k| edges.iter().any(|new| covers(&new.handle, &k.handle)))
        };
        let left: Vec<Value> = old.iter().filter(|e| !taken(e)).cloned().collect();
        if left.len() == old.len() {
            continue;
        }
        if left.is_empty() && kept.is_none() {
            kept = Some(step);
        } else {
            edit.set(&step, "edges", Value::List(left.into()))?;
        }
    }
    let step = match kept {
        Some(step) => step,
        None => {
            let [x, y] = edit.place(&shape);
            let node = edit.add_node(BEVEL, [x + STEP, y])?;
            put_on(edit, object, &node, &node)?;
            under.put(edit, &node, object)?;
            node
        }
    };
    let edges = edges.into_iter().map(|edge| Anchor { object: None, ..edge }.write());
    edit.set(&step, "edges", Value::List(edges.collect()))?;
    for id in LOOKS {
        if let Some(value) = args.0.get(id) {
            edit.set(&step, id, value.clone())?;
        }
    }
    Ok(step)
}
