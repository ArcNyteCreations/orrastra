// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing the steps of a shape as a list: their order, copies of them here and in other objects, and taking them out. What a step
//! hangs on is asked before anything moves, so nothing loses its place unsaid.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::{Anchor, Followed, footing};
use orrastra_scene::{Name, Node, Rotation, Scene, Setting, Turn, V3, Value, Wire, kind, neat, turned};

use super::groups::{first_output, put_in};
use super::patterns::repeated;
use super::steps::{in_words, name_apart, put_on};
use super::{Args, Command, Run, maybe, new, nodes, plain, text};
use crate::steps::{Steps, each_face, lost_parts, main_wire};
use crate::{Edit, State, graph};

pub(super) const PICKED: fn(&State) -> Option<&'static str> = |s| s.nodes.is_empty().then_some("No step is picked");

pub(super) fn list() -> Vec<Command> {
    let object = || {
        let help = "Whose steps they are; the active one when left out";
        maybe(text("object", "Object", help))
    };
    vec![
        Command {
            words: "copy again modifier operation cut",
            inputs: vec![nodes(), object(), new()],
            refuses: PICKED,
            long: true,
            ..plain(
                "duplicate_steps",
                "Duplicate Step",
                ("Steps", 0),
                "The same step once more, right after it, with settings of its own",
                Run::Change(duplicate),
            )
        },
        Command {
            words: "transfer selected modifier operation cut",
            inputs: vec![
                nodes(),
                object(),
                maybe(text(
                    "objects",
                    "Objects",
                    "Those that get them; all that are picked when left out",
                )),
                new(),
            ],
            refuses: |s| match s.picked.len() {
                0 | 1 => Some("Pick the objects that are to get it too"),
                _ => PICKED(s),
            },
            long: true,
            ..plain(
                "copy_steps",
                "Copy Step to Picked Objects",
                ("Steps", 0),
                "The same step for the other picked objects, after their own. It goes on the same face there, else to the same place from \
                 the origin",
                Run::Change(copy),
            )
        },
        Command {
            words: "order reorder up down before modifier stack",
            inputs: vec![
                nodes(),
                text("after", "After", "The step they are to come after"),
                object(),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "move_steps",
                "Move Step...",
                ("Steps", 1),
                "Do a step earlier or later. What a step hangs on always comes before it",
                Run::Change(|e, a| {
                    let (_, steps) = home(e, a)?;
                    let nodes = a.nodes(&e.state)?;
                    let (at, order) = moved(&e.state.scene, &steps, &nodes, a.text("after"))?;
                    move_to(e, &steps, at, &nodes, &order)
                }),
            )
        },
        Command {
            words: "reattach lost face edge hangs on move cut",
            inputs: vec![
                maybe(text("node", "Step", "The step; the picked one when left out")),
                maybe(Setting {
                    name: "On".into(),
                    help: "The face or edge it is to hang on; what is picked with the Shape tool when left out".into(),
                    ..kind("cut")
                        .and_then(|k| k.setting("on"))
                        .expect("a cut has one")
                        .clone()
                }),
            ],
            refuses: |s| match (s.nodes.is_empty(), s.parts.is_empty()) {
                (true, _) => Some("No step is picked"),
                (_, true) => Some("Pick a face with the Shape tool first"),
                _ => None,
            },
            long: true,
            ..plain(
                "attach_step",
                "Attach Again",
                ("Steps", 2),
                "Hang a step on the face or edge that is picked, in place of one that is gone. A cut moves onto that face",
                Run::Change(attach),
            )
        },
        Command {
            words: "remove erase modifier operation cut",
            inputs: vec![nodes(), object()],
            refuses: PICKED,
            long: true,
            ..plain(
                "delete_steps",
                "Delete Step",
                ("Steps", 9),
                "Take a step out, with what only it used. The other steps stay as they are",
                Run::Change(delete),
            )
        },
    ]
}

/// Hangs a step on what is picked.
fn attach(edit: &mut Edit, args: &Args) -> Result<()> {
    let step = args.given("node")?.and_then(|n| n.first().cloned());
    let step = step.or_else(|| edit.state.nodes.last().cloned());
    let step = step.ok_or_else(|| anyhow!("No step is picked"))?;
    let scene = edit.state.scene.clone();
    let title = scene.title(&step);
    let given = args.0.get("on").and_then(Value::list).filter(|all| !all.is_empty());
    let picked: Vec<Anchor> = match given {
        Some(all) => all.iter().map(Anchor::read).collect::<Result<_>>()?,
        None => edit.state.parts.to_vec(),
    };
    let before = main_wire(&scene, &step).ok_or_else(|| anyhow!("{title} hangs on nothing"))?;
    let on = footing(&scene, &before.from, edit.time());
    // what is picked has to be there before this step is done
    let there = |kind: &str| -> Vec<Anchor> {
        let of_kind = picked.iter().filter(|p| p.kind() == kind);
        let there = of_kind.filter(|p| Followed::of(p, false, &on).is_some());
        there
            .map(|p| Anchor {
                object: None,
                ..p.clone()
            })
            .collect()
    };
    let node = scene.nodes().get(&step).ok_or_else(|| anyhow!("{title} is no step"))?;
    let mut new = Node::clone(node);
    let lost = lost_parts(&scene, &step, edit.time());
    if !lost.is_empty() && lost.iter().all(|(setting, _)| *setting == "up_to") {
        // it is where it was, and only what it goes up to is gone
        let face = there("face").pop();
        let face = face
            .ok_or_else(|| anyhow!("Pick the face that {title} is to go up to, one that is there before it is done"))?;
        new.set("up_to", Value::List([face.write()].into()));
    } else if node.setting("on").is_some() {
        let face = there("face").pop();
        let face = face.ok_or_else(|| anyhow!("Pick a face that is there before {title} is done"))?;
        let out = face.out.ok_or_else(|| anyhow!("That face has no way out of it"))?;
        // onto the face, by the shortest way, and turned to look out of it
        let was = node.setting("center").and_then(Value::numbers::<3>).unwrap_or_default();
        let off: f64 = (0..3).map(|i| (face.at[i] - was[i]) * out[i]).sum();
        new.set(
            "center",
            std::array::from_fn::<f64, 3, _>(|i| neat(was[i] + off * out[i])).into(),
        );
        let turn = node
            .setting("rotation")
            .and_then(Value::numbers::<3>)
            .unwrap_or_default();
        new.set("rotation", Rotation::of(&facing(&turned(turn), out)).into());
        new.set("on", Value::List([face.write()].into()));
        new.set("stays", false.into());
    } else {
        ensure!(!lost.is_empty(), "Nothing {title} hangs on is gone");
        for setting in ["faces", "edges"] {
            let gone: Vec<&Anchor> = lost.iter().filter(|(s, _)| *s == setting).map(|(_, a)| a).collect();
            if gone.is_empty() {
                continue;
            }
            let kind = if setting == "faces" { "face" } else { "edge" };
            let fresh = there(kind);
            ensure!(
                !fresh.is_empty(),
                "Pick the {kind} that {title} is to have, one that is there before it is done"
            );
            let old = node.setting(setting).and_then(Value::list).unwrap_or_default();
            let stays = |v: &&Value| Anchor::read(v).is_ok_and(|a| !gone.contains(&&a));
            let all = old.iter().filter(stays).cloned().chain(fresh.iter().map(Anchor::write));
            new.set(setting, Value::List(all.collect()));
        }
    }
    edit.put_node(&step, new);
    edit.state.nodes = [step].into();
    Ok(())
}

/// The same axes, turned the shortest way so that Z looks along `out`.
fn facing(axes: &Turn, out: V3) -> Turn {
    let column = |i: usize| -> V3 { std::array::from_fn(|k| axes[k][i]) };
    let unit = |v: V3| {
        let long = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        v.map(|x| if long > 0.0 { x / long } else { 0.0 })
    };
    let z = unit(out);
    // the X it had, laid flat on the face; when that looks along the way out, its Y does
    let flat = |v: V3| {
        let along: f64 = (0..3).map(|i| v[i] * z[i]).sum();
        let left: V3 = std::array::from_fn(|i| v[i] - along * z[i]);
        (left.iter().map(|x| x * x).sum::<f64>() > 1e-6).then(|| unit(left))
    };
    let x = flat(column(0)).or_else(|| flat(column(1))).unwrap_or([1.0, 0.0, 0.0]);
    let y = [
        z[1] * x[2] - z[2] * x[1],
        z[2] * x[0] - z[0] * x[2],
        z[0] * x[1] - z[1] * x[0],
    ];
    std::array::from_fn(|k| [x[k], y[k], z[k]])
}

/// The last node of the shape that has these steps, and all steps of it: of the object that is named, else of the active one, else of one
/// that has them.
pub(super) fn home(edit: &Edit, args: &Args) -> Result<(Name, Steps)> {
    let nodes = args.nodes(&edit.state)?;
    let first = nodes.first().ok_or_else(|| anyhow!("No step is picked"))?;
    let scene = &edit.state.scene;
    let shape = |object: &Name| scene.objects().get(object).and_then(|o| o.node().cloned());
    let given = args.given("object")?.and_then(|o| o.first().cloned());
    let has = |last: Name| {
        let steps = Steps::of(scene, &last);
        nodes.iter().all(|n| steps.has(n)).then_some((last, steps))
    };
    if let Some(object) = given {
        let label = edit.label(&object);
        let last = shape(&object).ok_or_else(|| anyhow!("{label} has no shape"))?;
        return has(last).ok_or_else(|| anyhow!("{} is no step of {label}", scene.title(first)));
    }
    if let Some(found) = edit.state.active.as_ref().and_then(shape).and_then(has) {
        return Ok(found);
    }
    let (mut next, mut seen) = (vec![first.clone()], HashSet::new());
    while let Some(id) = next.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let ends = scene.objects_of(&id).next().is_some() || scene.wires_out(&id).next().is_none();
        if ends && let Some(found) = has(id.clone()) {
            return Ok(found);
        }
        next.extend(scene.wires_out(&id).map(|w| w.to.clone()));
    }
    bail!("These steps are not all of one shape")
}

/// The chain all of these are in, by its place.
fn chain_of(scene: &Scene, steps: &Steps, nodes: &[Name]) -> Result<usize> {
    let mut all = nodes.iter().map(|n| {
        let place = steps.place(n).map(|(chain, _)| chain);
        place.ok_or_else(|| anyhow!("{} is no step of this shape", scene.title(n)))
    });
    let first = all.next().ok_or_else(|| anyhow!("No step is picked"))??;
    for one in all {
        ensure!(
            one? == first,
            "These steps don't come one after the other, so they can't be moved together"
        );
    }
    Ok(first)
}

/// The order there would be with these steps after another, or why it can't be. With the place of their chain.
pub(crate) fn moved(scene: &Scene, steps: &Steps, nodes: &[Name], after: &str) -> Result<(usize, Vec<Name>)> {
    let at = chain_of(scene, steps, nodes)?;
    let chain = &steps.chains[at];
    let old = &chain.steps;
    let title = |id: &Name| scene.title(id);
    if let Some(first) = nodes.iter().find(|n| chain.before.is_none() && **n == old[0]) {
        bail!("{} is what all others change, so it stays the first", title(first));
    }
    let goes: HashSet<&Name> = nodes.iter().collect();
    // before the first is after what all of them go on from
    let ahead = chain.before.as_ref().is_some_and(|w| *w.from == *after);
    let to = match old.iter().position(|s| **s == *after) {
        Some(to) => to + 1,
        None if ahead => 0,
        None => bail!("{} is not among the steps these stand with", scene.title(after)),
    };
    let stays = |all: &[Name]| -> Vec<Name> { all.iter().filter(|s| !goes.contains(s)).cloned().collect() };
    let mut order = stays(&old[..to]);
    order.extend(old.iter().filter(|s| goes.contains(s)).cloned());
    order.extend(stays(&old[to..]));

    let now: HashMap<&Name, usize> = order.iter().zip(0..).collect();
    for (i, on) in steps.hang(scene, at).iter().enumerate() {
        if let Some(on) = on.iter().find(|on| now[&old[**on]] > now[&old[i]]) {
            let [one, on] = [&old[i], &old[*on]].map(title);
            bail!("{one} hangs on {on}, so it has to come after it");
        }
    }
    let edges = |id: &Name| -> [bool; 2] {
        let kind = scene.nodes().get(id).and_then(|n| scene.kind(n));
        let is = |all: &[orrastra_scene::Socket]| all.iter().any(|s| *s.carries == *"zone");
        kind.map_or([false; 2], |k| [is(&k.outputs), is(&k.inputs)])
    };
    for (i, id) in old.iter().enumerate().filter(|(_, id)| goes.contains(id)) {
        ensure!(
            edges(id) == [false; 2],
            "{} is the edge of a zone, so it stays where it is",
            title(id)
        );
        let passed = |(k, other): &(usize, &Name)| (*k < i) != (now[*other] < now[id]);
        let passed = old.iter().enumerate().filter(passed).map(|(_, other)| edges(other));
        let [starts, ends] = passed.fold([0, 0], |all, one| [0, 1].map(|k| all[k] + usize::from(one[k])));
        ensure!(
            starts == ends,
            "{} can't go into a zone or out of one here. Do it in the node editor",
            title(id)
        );
    }
    // whether each takes what would come to it
    let mut from = chain.before.as_ref().map(|w| (w.from.clone(), w.out.clone()));
    let was: HashMap<&Name, usize> = old.iter().zip(0..).collect();
    for id in &order {
        if let (Some((before, out)), Some(wire)) = (&from, main_wire(scene, id)) {
            takes(scene, before, out, id, &wire.into)?;
        }
        from = given_at(scene, old, was[id]).map(|out| (id.clone(), out));
    }
    Ok((at, order))
}

/// The last step of a shape, which is new, goes under those that are to stay last, but for one it hangs on.
pub(super) fn under_those_kept_last(edit: &mut Edit, new: &Name) -> Result<()> {
    let scene = edit.state.scene.clone();
    let stays = |id: &Name| {
        let node = scene.nodes().get(id);
        node.is_some_and(|n| n.setting("keep_last") == Some(&true.into()))
    };
    if stays(new) || !scene.wires_in(new).any(|w| stays(&w.from)) {
        return Ok(());
    }
    let steps = Steps::of(&scene, new);
    let Some(chain) = steps.chains.iter().find(|c| c.steps.last() == Some(new)) else {
        return Ok(());
    };
    let many = chain.steps.len() - 1;
    let kept = chain.steps[..many].iter().rev().take_while(|id| stays(id)).count();
    for after in &chain.steps[(many - kept).saturating_sub(1)..many - 1] {
        if let Ok((at, order)) = moved(&scene, &steps, std::slice::from_ref(new), after) {
            return move_to(edit, &steps, at, std::slice::from_ref(new), &order);
        }
    }
    Ok(())
}

/// The output that goes on along the chain.
fn given_by(scene: &Scene, chain: &[Name], id: &Name) -> Option<Name> {
    given_at(scene, chain, chain.iter().position(|s| s == id)?)
}

fn given_at(scene: &Scene, chain: &[Name], at: usize) -> Option<Name> {
    let id = &chain[at];
    let next = chain.get(at + 1).and_then(|next| main_wire(scene, next));
    let used = next.or_else(|| scene.wires_out(id).next().cloned());
    used.map(|w| w.out.clone()).or_else(|| first_output(scene, id))
}

fn takes(scene: &Scene, from: &Name, out: &str, to: &str, into: &str) -> Result<()> {
    let kind = |id: &str| {
        let node = scene.nodes().get(id);
        let kind = node.and_then(|n| scene.kind(n));
        kind.ok_or_else(|| anyhow!("{} is of a type Orrastra doesn't have", scene.title(id)))
    };
    let gives = kind(from)?.outputs.iter().find(|s| *s.id == *out);
    let wants = kind(to)?.inputs.iter().find(|s| *s.id == *into);
    let (Some(gives), Some(wants)) = (gives, wants) else {
        bail!("{} and {} don't fit together", scene.title(from), scene.title(to));
    };
    ensure!(
        gives.carries == wants.carries,
        "After {} it is {}, and {} takes {}",
        scene.title(from),
        in_words(&gives.carries),
        scene.title(to),
        in_words(&wants.carries)
    );
    Ok(())
}

/// Wires a chain anew in this order. What went on from its last step goes on from the new last one.
fn wire(edit: &mut Edit, steps: &Steps, at: usize, order: &[Name]) -> Result<()> {
    let scene = edit.state.scene.clone();
    let chain = &steps.chains[at];
    let last = chain.steps.last().expect("a chain has a step");
    let mut from = chain.before.as_ref().map(|w| (w.from.clone(), w.out.clone()));
    let went: Vec<Wire> = scene.wires_out(last).map(|w| Wire::clone(w)).collect();
    let replace = |edit: &mut Edit, old: &Wire, from: &(Name, Name)| -> Result<()> {
        if (&old.from, &old.out) == (&from.0, &from.1) {
            return Ok(());
        }
        takes(&scene, &from.0, &from.1, &old.to, &old.into)?;
        edit.wires_into(&old.to, |all| {
            if let Some(at) = all.iter().position(|w| w == old) {
                all[at] = Wire::new(&from.0, &from.1, &old.to, &old.into);
            }
        });
        Ok(())
    };
    for id in order {
        match (&from, main_wire(&scene, id)) {
            (Some(from), Some(old)) => replace(edit, &old, from)?,
            (None, None) => {}
            _ => bail!(
                "{} is what all others change, so it stays the first",
                scene.title(&chain.steps[0])
            ),
        }
        let out = given_by(&scene, &chain.steps, id);
        let out = out.ok_or_else(|| anyhow!("{} gives nothing on", scene.title(id)))?;
        from = Some((id.clone(), out));
    }
    let from = from.ok_or_else(|| anyhow!("No step would be left"))?;
    if from.0 != *last {
        went.iter().try_for_each(|w| replace(edit, w, &from))?;
        edit.show_instead(last, &from.0)?;
    }
    Ok(())
}

pub(super) fn move_to(edit: &mut Edit, steps: &Steps, at: usize, nodes: &[Name], order: &[Name]) -> Result<()> {
    let old = &steps.chains[at].steps;
    if old[..] == *order {
        return Ok(());
    }
    // who else goes on from a step in the middle sees another shape now
    let changed: Vec<&Name> = old.iter().zip(order).filter(|(a, b)| a != b).map(|(a, _)| a).collect();
    let scene = edit.state.scene.clone();
    let inside: HashSet<&Name> = old.iter().collect();
    let beside = |id: &Name| {
        let wires = scene.wires_out(id).filter(|w| !steps.has(&w.to)).count();
        let shown = scene.objects_of(id).count();
        wires + if old.last() == Some(id) { 0 } else { shown }
    };
    let others: usize = changed
        .iter()
        .filter(|id| old.last() != Some(**id))
        .map(|id| beside(id))
        .sum();
    wire(edit, steps, at, order)?;

    // the cards lie in the new order too
    let group = |id: &Name| graph::group_of(&scene, id);
    let places: Vec<[f64; 2]> = old.iter().map(|id| edit.place(id)).collect();
    for (id, [x, y]) in order.iter().zip(places) {
        let [now_x, now_y] = edit.place(id);
        edit.shift(id, [x - now_x, y - now_y])?;
    }
    for id in nodes.iter().filter(|id| inside.contains(id)) {
        let now = order.iter().position(|s| s == id).unwrap_or(0);
        let beside = now.checked_sub(1).and_then(|i| order.get(i)).or(order.get(now + 1));
        if let Some(to) = beside.map(group).filter(|to| *to != group(id)) {
            put_in(edit, std::slice::from_ref(id), to.as_ref())?;
        }
    }
    if others > 0 {
        edit.say("Something else goes on from one of these steps, and changed with it".into());
    }
    Ok(())
}

pub(super) fn delete(edit: &mut Edit, args: &Args) -> Result<()> {
    let (last, steps) = home(edit, args)?;
    let mut nodes = args.nodes(&edit.state)?;
    // a pattern goes with the last step that it repeats
    for row in &steps.rows {
        let all = edit
            .state
            .scene
            .nodes()
            .get(&row.id)
            .map(|n| repeated(n))
            .unwrap_or_default();
        if !all.is_empty() && !nodes.contains(&row.id) && all.iter().all(|s| nodes.contains(s)) {
            nodes.push(row.id.clone());
        }
    }
    let mut gone: HashSet<&Name> = nodes.iter().collect();
    // what goes into a step that goes needs no word of its own: it goes along, unless something else uses it
    let mut along: HashSet<&Name> = HashSet::new();
    for row in &steps.rows {
        if row
            .into
            .as_ref()
            .is_some_and(|into| gone.contains(into) || along.contains(into))
        {
            along.insert(&row.id);
        }
    }
    gone.retain(|id| !along.contains(id));
    let scene = edit.state.scene.clone();
    let mut left: Vec<&Name> = vec![];
    for (at, chain) in steps.chains.iter().enumerate() {
        if !chain.steps.iter().any(|s| gone.contains(s)) {
            continue;
        }
        if chain.before.is_none() && gone.contains(&chain.steps[0]) {
            let title = scene.title(&chain.steps[0]);
            match chain.steps.last() == Some(&last) {
                true => bail!("{title} is what all others change, so it can't go alone. Delete the object instead"),
                false => bail!("{title} can't go alone. Delete the step it goes into"),
            }
        }
        for (i, on) in steps.hang(&scene, at).iter().enumerate() {
            let step = &chain.steps[i];
            let repeats = scene.nodes().get(step).is_some_and(|n| !repeated(n).is_empty());
            if !gone.contains(step) && !repeats && on.iter().any(|on| gone.contains(&chain.steps[*on])) {
                left.push(step);
            }
        }
        // whoever else goes on from one of them goes on from the one before it
        let mut before = chain.before.as_ref().map(|w| (w.from.clone(), w.out.clone()));
        for (i, id) in chain.steps.iter().enumerate() {
            if !gone.contains(id) {
                before = given_at(&scene, &chain.steps, i).map(|out| (id.clone(), out));
                continue;
            }
            let Some((from, out)) = before.as_ref().filter(|_| i + 1 < chain.steps.len()) else {
                continue; // of the last one that is done below
            };
            let next = main_wire(&scene, &chain.steps[i + 1]);
            for wire in scene.wires_out(id).filter(|w| Some(*w) != next.as_ref()) {
                let fits = takes(&scene, from, out, &wire.to, &wire.into).is_ok();
                edit.wires_into(&wire.to, |all| {
                    if let Some(at) = all.iter().position(|w| *w == **wire) {
                        match fits {
                            true => all[at] = Wire::new(from, out, &wire.to, &wire.into),
                            false => drop(all.remove(at)),
                        }
                    }
                });
            }
            edit.show_instead(id, from)?;
        }
        let order: Vec<Name> = chain.steps.iter().filter(|s| !gone.contains(s)).cloned().collect();
        wire(edit, &steps, at, &order)?;
    }
    // with them goes what only they used
    let (mut all, mut next) = (
        vec![],
        nodes.iter().filter(|id| gone.contains(id)).cloned().collect::<Vec<_>>(),
    );
    while let Some(id) = next.pop() {
        let scene = &edit.state.scene;
        let used = scene.wires_out(&id).next().is_some() || scene.objects_of(&id).next().is_some();
        if all.contains(&id) || used && !gone.contains(&id) {
            continue;
        }
        next.extend(scene.wires_in(&id).map(|w| w.from.clone()));
        edit.wires_into(&id, Vec::clear);
        all.push(id);
    }
    edit.take_out(&all);
    if let Some(first) = left.first() {
        let first = scene.title(first);
        edit.say(match left.len() {
            1 => format!("{first} hung on what is gone. It stays where it was"),
            n => format!(
                "{first} and {} more hung on what is gone. They stay where they were",
                n - 1
            ),
        });
    }
    edit.pick_what_is_left();
    if edit.state.nodes.is_empty()
        && let Some(node) = edit
            .state
            .active
            .as_ref()
            .and_then(|a| edit.state.scene.objects().get(a)?.node().cloned())
    {
        edit.state.nodes = [node].into();
    }
    Ok(())
}

/// These steps of one chain, first to last.
pub(super) fn in_order(scene: &Scene, steps: &Steps, nodes: &[Name]) -> Result<Vec<Name>> {
    let chain = &steps.chains[chain_of(scene, steps, nodes)?];
    let all = chain.steps.iter().filter(|s| nodes.contains(s));
    let all: Vec<Name> = all.cloned().collect();
    if let Some(first) = all.iter().find(|s| main_wire(scene, s).is_none()) {
        bail!(
            "{} makes a shape and changes none, so it can't be a step of another",
            scene.title(first)
        );
    }
    Ok(all)
}

/// Puts copies of these steps into the scene, each with all that goes into it from beside, and nothing that comes to it along the chain.
/// Gives the new ids. `here` says that they are for the same shape.
fn again(edit: &mut Edit, steps: &Steps, nodes: &[Name], (here, at): (bool, [f64; 2])) -> Result<HashMap<Name, Name>> {
    let old = edit.state.scene.clone();
    let mut all: Vec<Name> = vec![];
    let mut next = nodes.to_vec();
    let chain = &steps.chains[chain_of(&old, steps, nodes)?].steps;
    // what another step of the chain made is used by both
    let mut shared: Vec<Wire> = vec![];
    while let Some(id) = next.pop() {
        if all.contains(&id) {
            continue;
        }
        let main = main_wire(&old, &id).filter(|_| nodes.contains(&id));
        for wire in old.wires_in(&id).filter(|w| Some(*w) != main.as_ref()) {
            match chain.contains(&wire.from) {
                true => shared.push(Wire::clone(wire)),
                false => next.push(wire.from.clone()),
            }
        }
        all.push(id);
    }
    if let Some(wire) = shared.first().filter(|_| !here) {
        bail!(
            "{} uses what {} made, so it can't go to another shape",
            old.title(&wire.to),
            old.title(&wire.from)
        );
    }
    let mut apart = Edit::new(edit.state.clone());
    for id in &all {
        apart.put_into(id, None)?;
    }
    let piece = apart.state.scene.piece(&[], &all, &[]);
    let new = super::bring::put(edit, &piece, Some(at))?;
    rename_faces(edit, new.values(), |id| new.get(id).cloned())?;
    for id in nodes {
        let main = main_wire(&old, id).map(|w| w.into.clone());
        edit.wires_into(&new[id], |all| all.retain(|w| Some(&w.into) != main.as_ref()));
    }
    for wire in shared {
        edit.wires_into(&new[&wire.to], |all| all.push(wire.between(&wire.from, &new[&wire.to])));
    }
    Ok(new)
}

fn duplicate(edit: &mut Edit, args: &Args) -> Result<()> {
    let (end, steps) = home(edit, args)?;
    let nodes = in_order(&edit.state.scene, &steps, &args.nodes(&edit.state)?)?;
    let scene = edit.state.scene.clone();
    let [x, y] = edit.place(&nodes[0]);
    let new = again(edit, &steps, &nodes, (true, [x + 15.0, y + 90.0]))?;
    let last = nodes.last().expect("in_order gives one or more");
    let (at, _) = steps.place(last).expect("it is in one");
    let chain = &steps.chains[at].steps;
    // the last one's place in the chain is taken by the last of the new ones
    let next = chain.iter().position(|s| s == last).and_then(|i| chain.get(i + 1));
    let went: Vec<Wire> = match next.and_then(|n| main_wire(&scene, n)) {
        Some(next) => vec![Wire::clone(&next)],
        None => scene.wires_out(last).map(|w| Wire::clone(w)).collect(),
    };
    let gives = |id: &Name| given_by(&scene, chain, id).ok_or_else(|| anyhow!("{} gives nothing on", scene.title(id)));
    let (mut before, mut from) = (last, last);
    let group = graph::group_of(&scene, last);
    for id in &nodes {
        let old = main_wire(&scene, id).ok_or_else(|| anyhow!("{} changes nothing", scene.title(id)))?;
        takes(&scene, before, &gives(before)?, id, &old.into)?;
        let (to, out) = (&new[id], gives(before)?);
        edit.wires_into(to, |all| all.insert(0, Wire::new(from, &out, to, &old.into)));
        put_in(edit, std::slice::from_ref(to), group.as_ref())?;
        (before, from) = (id, to);
    }
    let out = gives(before)?;
    for wire in &went {
        edit.wires_into(&wire.to, |all| {
            if let Some(at) = all.iter().position(|w| w == wire) {
                all[at] = Wire::new(from, &out, &wire.to, &wire.into);
            }
        });
    }
    if next.is_none() {
        edit.show_instead(last, from)?;
    }
    let end = if next.is_none() { from } else { &end };
    name_apart(edit, end, &new.values().cloned().collect())?;
    edit.state.nodes = nodes.iter().map(|n| new[n].clone()).collect();
    Ok(())
}

/// The same steps for other objects, after their own.
fn copy(edit: &mut Edit, args: &Args) -> Result<()> {
    let (last, steps) = home(edit, args)?;
    let nodes = in_order(&edit.state.scene, &steps, &args.nodes(&edit.state)?)?;
    let scene = edit.state.scene.clone();
    for id in &nodes {
        let steps = scene.nodes().get(id).map(|n| repeated(n)).unwrap_or_default();
        if let Some(step) = steps.iter().find(|step| !nodes.contains(step)) {
            bail!(
                "{} repeats {}. Pick both to copy them",
                scene.title(id),
                scene.title(step)
            );
        }
    }
    let first = scene.title(&nodes[0]);
    let mut seen: HashSet<Name> = [last.clone()].into();
    let to = args.objects(&edit.state)?;
    let (mut done, mut left): (Vec<Name>, Vec<String>) = (vec![], vec![]);
    let (mut hangs, mut stands) = (String::new(), String::new());
    let mut missed: Vec<String> = vec![];
    for object in &to {
        let shape = edit.object(object)?.node().cloned();
        let Some(shape) = shape else {
            left.push(format!("{} has no shape", edit.label(object)));
            continue;
        };
        // two that share a shape get it once
        if !seen.insert(shape.clone()) {
            continue;
        }
        if let Err(why) = fits(&scene, &shape, &nodes) {
            left.push(format!("{}: {why}", edit.label(object)));
            continue;
        }
        let there = Steps::of(&scene, &shape);
        let new = again(
            edit,
            &steps,
            &nodes,
            (false, [edit.place(&shape)[0] + 190.0, edit.place(&shape)[1]]),
        )?;
        for node in &nodes {
            put_on(edit, object, &new[node], &new[node])?;
        }
        let faces = on_the_same(edit, (&steps, &there), &new)?;
        if let Some(lost) = &faces.lost {
            let (lost, label) = (scene.title(lost), edit.label(object));
            hangs = format!(". {label} has no step like {lost}, so what hangs on it may do nothing there");
        }
        let from = scene.objects_of(&last).next().map(|o| origin(edit, o)).transpose()?;
        let by = from.map_or(Ok([0.0; 3]), |from| {
            origin(edit, object).map(|to| [0, 1, 2].map(|i| to[i] - from[i]))
        })?;
        let new: Vec<Name> = nodes.iter().map(|n| new[n].clone()).collect();
        if let Some(stays) = shift(edit, &new, &faces.found, by)? {
            stands = format!(". {stays} has no place that could be moved along with the origin");
        }
        if new.iter().all(|step| idle(edit, step)) {
            missed.push(edit.label(object).to_string());
        }
        done.push(edit.label(object));
    }
    let mut also = String::new();
    if let Some(first) = missed.first() {
        let (it, s) = if nodes.len() == 1 { ("it", "s") } else { ("they", "") };
        let more = match missed.len() - 1 {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        also = format!(". On {first}{more} {it} cut{s} nothing");
    }
    also += &(hangs + &stands);
    match (done.len(), left.first()) {
        (0, Some(why)) => bail!("{first} fits none of them. {why}"),
        (0, None) => bail!("Pick another object that is to get {first} too"),
        (_, None) => {}
        (_, Some(why)) => {
            let more = if left.len() > 1 {
                format!(", and {} more", left.len() - 1)
            } else {
                String::new()
            };
            also += &format!(". Left out: {why}{more}");
        }
    }
    let what = if nodes.len() == 1 {
        first.to_string()
    } else {
        format!("{} steps", nodes.len())
    };
    let done = match &done[..] {
        [one] => format!("Copied {what} to {one}"),
        all => format!("Copied {what} to {} objects", all.len()),
    };
    match also.is_empty() {
        true => edit.say_done(done),
        false => edit.say(done + &also),
    }
    Ok(())
}

/// A cut that reaches nothing of what it goes on from. False when that can't be told.
fn idle(edit: &Edit, step: &Name) -> bool {
    let scene = &edit.state.scene;
    let Some(node) = scene.nodes().get(step).filter(|n| *n.kind == *"cut") else {
        return false;
    };
    if !matches!(node.setting("mode").and_then(Value::text), Some("cut" | "slice")) {
        return false;
    }
    // what it takes is what the same cut would leave if it left only what is inside
    let mut node = Node::clone(node);
    node.set("mode", "intersect".into());
    let mut apart = Edit::new(edit.state.clone());
    apart.put_node(step, node);
    footing(&apart.state.scene, step, edit.time()).is_empty() == Some(true)
}

/// Whether these steps can come after this shape, one after the other.
fn fits(scene: &Scene, shape: &Name, nodes: &[Name]) -> Result<()> {
    let mut before = shape;
    for id in nodes {
        let out = first_output(scene, before).unwrap_or_default();
        let into = main_wire(scene, id).map(|w| w.into.clone()).unwrap_or_default();
        takes(scene, before, &out, id, &into)?;
        before = id;
    }
    Ok(())
}

/// What became of the faces that copied steps name.
#[derive(Default)]
struct Faces {
    /// Those of these steps are said by steps of the other shape now.
    found: HashSet<Name>,
    /// A step of the first shape that the other has no like of.
    lost: Option<Name>,
}

/// Faces said by a step of the first shape are said by the same step of the other one: as many of its kind come before it.
fn on_the_same(edit: &mut Edit, (from, to): (&Steps, &Steps), new: &HashMap<Name, Name>) -> Result<Faces> {
    let scene = edit.state.scene.clone();
    let kind = |id: &Name| scene.nodes().get(id).map(|n| n.kind.clone());
    let ours: HashSet<&Name> = new.values().collect();
    let same = |id: &Name| -> Option<Name> {
        let of = kind(id);
        let is = |r: &&crate::StepRow| kind(&r.id) == of;
        let nth = from.rows.iter().filter(is).position(|r| r.id == *id)?;
        to.rows.iter().filter(is).nth(nth).map(|r| r.id.clone())
    };
    let mut faces = Faces::default();
    for node in new.values() {
        let mut lost = None;
        let named = |id: &Name| {
            if ours.contains(id) || to.has(id) {
                return None;
            }
            let found = same(id);
            if found.is_none() {
                lost = Some(id.clone());
            }
            found
        };
        if rename_faces(edit, std::iter::once(node), named)? {
            faces.found.insert(node.clone());
        }
        faces.lost = faces.lost.or(lost);
    }
    Ok(faces)
}

/// Whether one was renamed.
fn rename_faces<'a>(
    edit: &mut Edit,
    nodes: impl Iterator<Item = &'a Name>,
    mut new: impl FnMut(&Name) -> Option<Name>,
) -> Result<bool> {
    let mut any = false;
    for id in nodes {
        let node = edit.node(id)?;
        let mut other = node.clone();
        for (name, value) in node.all().map("params").iter().flat_map(|s| s.iter()) {
            if let Some(value) = each_face(value, &mut |id| new(id)) {
                other.set(name, value);
            }
        }
        if other != node {
            edit.put_node(id, other);
            any = true;
        }
    }
    Ok(any)
}

fn origin(edit: &Edit, object: &Name) -> Result<V3> {
    Ok(edit.object(object)?.transform().origin)
}

/// Moves these steps along with the origin, and what goes into them from beside. Those on a face go where that is. Gives the name of
/// something that has no place to move.
fn shift(edit: &mut Edit, steps: &[Name], on_faces: &HashSet<Name>, by: V3) -> Result<Option<String>> {
    if by == [0.0; 3] {
        return Ok(None);
    }
    let scene = edit.state.scene.clone();
    let has = |id: &Name, place: &str| {
        let kind = scene.nodes().get(id).and_then(|n| scene.kind(n));
        kind.is_some_and(|k| k.setting(place).is_some())
    };
    let (mut next, mut stays): (Vec<Name>, _) = (vec![], None);
    for id in steps {
        // what comes along the chain is the other shape, which stands right already
        let main = main_wire(&scene, id);
        next.extend(
            scene
                .wires_in(id)
                .filter(|w| Some(*w) != main.as_ref())
                .map(|w| w.from.clone()),
        );
        if has(id, "translate") && !has(id, "pivot") {
            stays = Some(scene.title(id));
        }
        for place in ["center", "pivot"]
            .into_iter()
            .filter(|p| has(id, p) && !on_faces.contains(id))
        {
            add(edit, id, place, by)?;
        }
    }
    // Of these what comes out in the end has to move. A turn or a scale on the way there would change how far.
    let mut seen: HashSet<Name> = steps.iter().cloned().collect();
    while let Some(id) = next.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if has(&id, "translate") {
            add(edit, &id, "translate", by)?;
            continue;
        }
        let is_there = has(&id, "center");
        if is_there {
            add(edit, &id, "center", by)?;
        }
        let before = next.len();
        next.extend(scene.wires_in(&id).map(|w| w.from.clone()));
        if !is_there && next.len() == before {
            stays = Some(scene.title(&id));
        }
    }
    Ok(stays)
}

/// Adds to three numbers of a node.
fn add(edit: &mut Edit, id: &Name, setting: &str, by: V3) -> Result<()> {
    let node = edit.node(id)?;
    let kind = edit.state.scene.kind(&node);
    let usual = kind.and_then(|k| k.setting(setting)).map(|s| &s.default);
    let now = node.setting(setting).or(usual).and_then(|v| v.numbers::<3>());
    now.map_or(Ok(()), |now| {
        edit.set(id, setting, [0, 1, 2].map(|i| now[i] + by[i]).into())
    })
}
