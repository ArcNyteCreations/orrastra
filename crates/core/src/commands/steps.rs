// SPDX-License-Identifier: GPL-3.0-or-later
//! Adding nodes from outside the node editor: a step goes between an object and its shape, a shape becomes an object.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow, ensure};
use orrastra_nodes::{Reads, codes};
use orrastra_scene::{Matrix, Name, Object, Scene, Setting, Socket, Value, Wire, neat, stem};

use super::groups::first_output;
use super::nodes::{STEP, insert};
use super::{Args, Command, Run, maybe, new, one_of, plain, text};
use crate::edit::between;
use crate::{Edit, State, Steps, graph};

/// What becomes of a new node of a type, outside the node editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adding {
    /// It goes between the active object and its shape.
    Step,
    /// It is the shape of a new object.
    Object,
    /// Nothing shows it: it gives no shape, or takes one and no object with a shape is picked.
    Loose,
}

pub(super) fn list() -> Vec<Command> {
    let kind = || text("type", "Type", "Which node");
    vec![
        Command {
            menu: None,
            inputs: vec![
                kind(),
                maybe(text("object", "Object", "The active one when left out")),
                new(),
            ],
            ..plain(
                "add_step",
                "Add a Step",
                ("", 0),
                "Add a node between an object and its shape, so the object shows what the node makes of it",
                Run::Change(add_step),
            )
        },
        Command {
            menu: None,
            inputs: [vec![kind()], shaped(), super::planes::standing(), vec![new()]].concat(),
            ..plain(
                "add_object",
                "Add an Object",
                ("", 0),
                "Add an object that shows what a new node makes, at the 3D cursor",
                Run::Change(add_object),
            )
        },
    ]
}

/// What is fitting for this type, with what is picked now.
pub fn adding(state: &State, of: &str) -> Adding {
    let Some(kind) = state.scene.kind_of(of) else {
        return Adding::Loose;
    };
    let on = state.active.as_ref().filter(|a| state.picked.contains(a));
    let on = on.and_then(|a| state.scene.objects().get(a)?.node());
    let gives = kind.outputs.first().is_some_and(is_shape);
    match (gives, kind.inputs.iter().any(is_shape), on) {
        (true, true, Some(_)) => Adding::Step,
        (true, false, _) => Adding::Object,
        _ => Adding::Loose,
    }
}

pub(crate) fn is_shape(socket: &Socket) -> bool {
    matches!(&*socket.carries, "geometry" | "field" | "objects")
}

/// The object that is meant, and the node that makes its shape.
pub(super) fn shape_of(edit: &Edit, args: &Args) -> Result<(Name, Name)> {
    let given = args.given("object")?.and_then(|o| o.first().cloned());
    let object = given.or(edit.state.active.clone());
    let object = object.ok_or_else(|| anyhow!("No object is active"))?;
    let shape = edit.object(&object)?.node().cloned();
    let shape = shape.ok_or_else(|| anyhow!("{} has no shape", edit.label(&object)))?;
    Ok((object, shape))
}

fn add_step(edit: &mut Edit, args: &Args) -> Result<()> {
    let of = args.text("type");
    let (object, shape) = shape_of(edit, args)?;
    let [x, y] = edit.place(&shape);
    let node = edit.add_node(of, [x + STEP, y])?;
    let moves = |r: &Reads| matches!(r, Reads::Step | Reads::World);
    if codes().any(|c| c.of == of && c.reads.iter().any(moves)) {
        let title = edit.state.scene.title(&node);
        let wire = into_simulation(&edit.state.scene, &shape);
        let wire = wire.ok_or_else(|| {
            let label = edit.label(&object);
            anyhow!("{title} works inside a simulation, and {label} has none. Add one first: Add > Zone, Simulation")
        })?;
        let group = graph::group_of(&edit.state.scene, &wire.to);
        edit.put_into(&node, group.as_ref())?;
        let ([x, y], [to, _]) = (edit.place(&wire.from), edit.place(&wire.to));
        edit.shift(
            &node,
            [(x + STEP).min(to) - edit.place(&node)[0], y - edit.place(&node)[1]],
        )?;
        insert(edit, &node, &wire)?;
    } else {
        put_on(edit, &object, &node, &node)?;
    }
    if of == "field_array" {
        stand_apart(edit, &node, &shape)?;
    }
    edit.state.nodes = [node].into();
    Ok(())
}

/// The first copies of a new row stand beside each other, a quarter of the shape's width apart, however large it is. A shape that isn't
/// worked out yet gets the usual spacing.
fn stand_apart(edit: &mut Edit, row: &Name, shape: &Name) -> Result<()> {
    let wide = edit.state.scene.bounds(shape).map(|(low, high)| high[0] - low[0]);
    let Some(wide) = wide.filter(|w| *w > 0.0 && w.is_finite()) else {
        return Ok(());
    };
    let mut node = edit.node(row)?;
    node.set("step", [neat(1.25 * wide), 0.0, 0.0].into());
    edit.put_node(row, node);
    Ok(())
}

/// The wire that ends the simulation an object shows: what is put on it is the last thing done in each moment.
fn into_simulation(scene: &Scene, shape: &Name) -> Option<Wire> {
    let (mut next, mut seen) = (vec![shape.clone()], HashSet::new());
    while let Some(at) = next.pop() {
        if !seen.insert(at.clone()) {
            continue;
        }
        // one that nothing goes through is passed by
        if scene.nodes().get(&at).is_some_and(|n| *n.kind == *"sim_end")
            && let Some(last) = scene.wires_in(&at).find(|w| *w.into == *"geometry" && !w.muted())
        {
            return Some(Wire::clone(last));
        }
        next.extend(scene.wires_in(&at).map(|w| w.from.clone()));
    }
    None
}

/// Puts nodes between an object and its shape: the shape goes into `first`, and the object shows `last`. All that share the
/// shape show it.
pub(super) fn put_on(edit: &mut Edit, object: &Name, first: &Name, last: &Name) -> Result<()> {
    let shape = edit.object(object)?.node().cloned();
    let shape = shape.ok_or_else(|| anyhow!("{} has no shape", edit.label(object)))?;
    let (label, title) = (edit.label(object), edit.state.scene.title(first));
    let out = first_output(&edit.state.scene, &shape);
    let out = out.ok_or_else(|| anyhow!("The shape of {label} is of a type Orrastra doesn't have"))?;
    let carries = edit.carries(&shape, &out)?;
    let kind = edit.state.scene.kind(&edit.node(first)?);
    let inputs = kind.map_or(&[][..], |k| &k.inputs);
    let Some(into) = inputs.iter().find(|i| i.carries == carries) else {
        let takes = inputs.iter().find(|i| is_shape(i));
        let takes = takes.ok_or_else(|| anyhow!("{title} takes no shape"))?;
        let help = between(&carries, &takes.carries).map_or(String::new(), |k| format!(". Add {} first", k.name));
        let [has, wants] = [&carries, &takes.carries].map(|c| in_words(c));
        return Err(anyhow!("{label} is {has}, and {title} takes {wants}{help}"));
    };
    let into = into.id.clone();
    let gives = edit.state.scene.kind(&edit.node(last)?);
    let gives = gives.and_then(|k| k.outputs.first()).filter(|o| is_shape(o));
    let gives = gives.ok_or_else(|| anyhow!("{} makes no shape", edit.state.scene.title(last)))?;
    // An object shows the first output. Of a zone that is points and faces, and objects would come out of another one.
    if first != last && gives.carries != carries {
        let [has, shows] = [&carries, &gives.carries].map(|c| in_words(c));
        let help = between(&carries, &gives.carries).map_or(String::new(), |k| format!(". Add {} first", k.name));
        return Err(anyhow!(
            "{label} is {has}, and what an object shows of {title} is {shows}{help}"
        ));
    }

    let group = graph::group_of(&edit.state.scene, &shape);
    for node in [first, last] {
        edit.put_into(node, group.as_ref())?;
    }
    let users: Vec<Name> = edit.state.scene.objects_of(&shape).cloned().collect();
    edit.connect(&shape, &out, first, &into)?;
    for user in &users {
        let mut one = edit.object(user)?;
        one.set("node", Value::Text(last.clone()));
        edit.put_object(user, one);
    }
    if users.len() > 1 {
        edit.say(format!(
            "{} objects share this shape, and all of them changed",
            users.len()
        ));
    }
    if first == last {
        super::step_list::under_those_kept_last(edit, first)?;
        let end = edit.object(object)?.node().cloned();
        if let Some(end) = end {
            name_apart(edit, &end, &[first.clone()].into())?;
        }
    }
    Ok(())
}

/// New steps of the shape that ends in `last` get names of their own where another step of it is called the same: `Cut`,
/// `Cut.001`, as Blender names modifiers.
pub(super) fn name_apart(edit: &mut Edit, last: &Name, new: &HashSet<Name>) -> Result<()> {
    let scene = edit.state.scene.clone();
    let rows = Steps::of(&scene, last).rows;
    let others = rows.iter().filter(|r| !new.contains(&r.id));
    let mut taken: HashSet<String> = others.map(|r| scene.title(&r.id)).collect();
    // the next number to try for each name, so that many alike take no longer each
    let mut next: HashMap<String, u32> = HashMap::new();
    for row in rows.iter().filter(|r| new.contains(&r.id)) {
        let mut title = scene.title(&row.id);
        if taken.contains(&title) {
            let stem = stem(&title).to_owned();
            let number = next.entry(stem.clone()).or_insert(1);
            while taken.contains(&title) {
                title = format!("{stem}.{number:03}");
                *number += 1;
            }
            let mut node = edit.node(&row.id)?;
            node.put("label", title.as_str().into());
            edit.put_node(&row.id, node);
        }
        taken.insert(title);
    }
    Ok(())
}

/// What runs through a wire, as people call it.
pub(super) fn in_words(carries: &str) -> &'static str {
    match carries {
        "field" => "a solid",
        "geometry" => "points and faces",
        _ => "objects",
    }
}

/// The inputs of a new shape itself.
pub(super) fn shaped() -> Vec<Setting> {
    vec![
        Setting {
            help: "So many times the usual size along each axis".into(),
            ..super::places::factor("size", "Size")
        },
        one_of(
            "origin",
            "Origin",
            "In its middle, or in the middle of its bottom, for what stands on a floor",
            &["MIDDLE", "BOTTOM"],
        ),
    ]
}

/// A plain shape stands on the ground, others start where their own middle is.
pub(super) fn add_object(edit: &mut Edit, args: &Args) -> Result<()> {
    let of = args.text("type");
    let name = edit.state.scene.kind_of(of).map_or(of.into(), |k| k.name.clone());
    let object = edit.id()?;
    let below = edit.state.scene.nodes().len() as f64 * 62.0; // a free spot in the node editor, without looking at all
    let node = edit.add_node(of, [0.0, below])?;
    let gives = first_output(&edit.state.scene, &node).is_some_and(|out| {
        let kind = edit.node(&node).ok().and_then(|n| edit.state.scene.kind(&n));
        kind.is_some_and(|k| k.outputs.iter().any(|o| o.id == out && is_shape(o)))
    });
    ensure!(gives, "{name} makes no shape");
    let out = first_output(&edit.state.scene, &node).unwrap_or_default();
    let by = args.0.get("size").and_then(Value::numbers::<3>).unwrap_or([1.0; 3]);
    ensure!(by.iter().all(|x| *x > 0.0), "A size is more than zero");
    let sized = Matrix {
        turn: orrastra_scene::sized(by),
        at: [0.0; 3],
    };
    let (node, _) = super::places::put_shape(edit, &node, &out, &sized, &name)?;
    let bounds = edit.state.scene.bounds(&node);
    let low = bounds.map_or(0.0, |(low, _)| low[2]);
    let mut record = Object::new(&edit.state.scene.free_label(&name), Some(&node));
    if let Some((least, most)) = bounds.filter(|_| args.text("origin") == "BOTTOM") {
        let bottom = [(least[0] + most[0]) / 2.0, (least[1] + most[1]) / 2.0, low];
        record.set("origin", bottom.map(orrastra_scene::neat).into());
        super::planes::stand_new(&edit.state.scene, &mut record, 0.0, args);
    } else {
        super::planes::stand_new(&edit.state.scene, &mut record, low, args);
    }
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    Ok(())
}
