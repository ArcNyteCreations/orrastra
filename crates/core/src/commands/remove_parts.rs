// SPDX-License-Identifier: GPL-3.0-or-later
//! Taking away what made the picked faces. A solid has no holes in its skin, so what is around them closes by itself.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::Anchor;
use orrastra_scene::{Name, Value};

use super::objects::delete_unused;
use super::{Args, Command, Run, Where, find_object, maybe, patterns, plain, step_list, text};
use crate::Edit;
use crate::steps::Steps;

pub(super) fn list() -> Vec<Command> {
    vec![Command {
        at: Where::View,
        words: "heal dissolve defeature erase close fill hole pocket fillet",
        inputs: vec![maybe(text(
            "parts",
            "Parts",
            "A list of faces, edges or points, as app.get_parts() gives it; those that are picked when left out",
        ))],
        long: true,
        ..plain(
            "remove_parts",
            "Remove and Heal",
            ("Object", 4),
            "Take away the cut, the block or the tilt that the picked faces are of, and close what is around it",
            Run::Change(remove),
        )
    }]
}

/// What is to go of one shape.
#[derive(Default)]
struct Goes {
    steps: Vec<Name>,
    /// Pieces that share the step they go into with others: the last node of each, and that step.
    pieces: Vec<(Name, Name)>,
    /// How many of the picked parts are of each step.
    parts: HashMap<Name, usize>,
}

fn remove(edit: &mut Edit, args: &Args) -> Result<()> {
    let parts: Vec<Anchor> = match args.0.get("parts").filter(|p| **p != Value::Null) {
        None => edit.state.parts.to_vec(),
        Some(all) => {
            let all = all.list();
            let all = all.ok_or_else(|| anyhow!("Parts are a list, as app.get_parts() gives it"))?;
            all.iter().map(Anchor::read).collect::<Result<_>>()?
        }
    };
    ensure!(
        !parts.is_empty(),
        "No points, edges or faces are picked. The Shape tool (Tab) picks them"
    );
    let mut done: Vec<String> = vec![];
    // a copy of a pattern goes alone, and the step that is repeated stays
    let is_copy = |part: &Anchor| !patterns::copies_of(&edit.state.scene, [part]).is_empty();
    let (copies, parts): (Vec<Anchor>, Vec<Anchor>) = parts.into_iter().partition(is_copy);
    if !copies.is_empty() {
        let copies = patterns::copies_of(&edit.state.scene, &copies);
        for (id, copies) in &copies {
            let many = if copies.len() == 1 { "copy" } else { "copies" };
            done.push(format!("{} {many} of {}", copies.len(), edit.state.scene.title(id)));
        }
        patterns::leave_out(edit, copies)?;
    }
    let mut all: BTreeMap<Name, Goes> = BTreeMap::new();
    for part in parts {
        let object = part.object.clone().or(edit.state.active.clone());
        let object = object.ok_or_else(|| anyhow!("Say which object the part is on"))?;
        let object = find_object(&edit.state, &object)?;
        let goes = all.entry(object.clone()).or_default();
        finds(edit, &object, &Name::from(&*part.handle.of[part.on].by), goes)?;
    }
    for (object, goes) in all {
        // another object may have shown the same steps
        let steps: Vec<Name> = goes
            .steps
            .iter()
            .filter(|s| edit.state.scene.nodes().get(s).is_some())
            .cloned()
            .collect();
        for step in &steps {
            let title = edit.state.scene.title(step);
            let whole = edit.node(step)?.setting("faces").and_then(|f| f.list().map(<[_]>::len));
            let picked = goes.parts.get(step).copied().unwrap_or_default();
            done.push(match whole.filter(|n| *n > picked) {
                Some(n) => format!("{title}, with all its {n} faces"),
                None => title,
            });
        }
        if !steps.is_empty() {
            let nodes = Value::List(steps.into_iter().map(Value::Text).collect());
            let all = [(Name::from("nodes"), nodes), ("object".into(), Value::Text(object))];
            step_list::delete(edit, &all.into_iter().collect())?;
        }
        for (last, into) in goes.pieces {
            done.push(edit.state.scene.title(&last));
            edit.wires_into(&into, |all| all.retain(|w| w.from != last));
            delete_unused(edit, last);
        }
    }
    edit.state.parts = Vec::new().into();
    if edit.said.is_none() {
        edit.say_done(format!("Taken away: {}", done.join(", ")));
    }
    Ok(())
}

/// Which step has to go for what this node made to go.
fn finds(edit: &Edit, object: &Name, by: &Name, goes: &mut Goes) -> Result<()> {
    let scene = &edit.state.scene;
    let label = edit.label(object);
    let last = edit.object(object)?.node().cloned();
    let last = last.ok_or_else(|| anyhow!("{label} has no shape"))?;
    let steps = Steps::of(scene, &last);
    let Some((chain, at)) = steps.place(by) else {
        bail!("This part of {label} is made inside of an asset. Open that to take it away");
    };
    let chain = &steps.chains[chain];
    let mut step = by.clone();
    if at == 0 && chain.before.is_none() {
        let row = steps.rows.iter().find(|r| r.id == *by);
        let Some(into) = row.and_then(|r| r.into.clone()) else {
            bail!(
                "This is a part of {} itself, and no step made it. Pull it, or delete the object",
                scene.title(by)
            );
        };
        // one of several that are joined with it or cut out of it goes alone
        if steps
            .rows
            .iter()
            .filter(|r| r.into.as_ref() == Some(&into) && r.first)
            .count()
            > 1
        {
            let piece = (chain.steps.last().expect("a chain has a step").clone(), into);
            if !goes.pieces.contains(&piece) {
                goes.pieces.push(piece);
            }
            return Ok(());
        }
        step = into;
    }
    *goes.parts.entry(step.clone()).or_default() += 1;
    if !goes.steps.contains(&step) {
        goes.steps.push(step);
    }
    Ok(())
}
