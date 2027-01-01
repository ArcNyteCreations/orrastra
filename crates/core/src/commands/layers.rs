// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing layers of paint as a list: their order, what folder they are in, copies of them, their masks. What is here for a layer goes
//! for the masks on one too: both are rows of nodes, each with the one below it coming in.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_field::dot;
use orrastra_scene::{Kind, Name, Node, Scene, V3, Value, Wire, lengths};

use super::nodes::STEP;
use super::objects::{copy_shape, delete_unused};
use super::{Args, Command, Run, new, nodes, one_of, plain, text};
use crate::{Edit, State};

const PICKED: fn(&State) -> Option<&'static str> = |s| s.nodes.is_empty().then_some("No layer is picked");

/// Masks by what they are for. Each is a type of node with `mask_` before it, and `_` for the spaces.
const MASKS: [&str; 16] = [
    "edge wear",
    "painted",
    "dust",
    "dirt",
    "drips",
    "cavity",
    "cavity grime",
    "thin",
    "curvature",
    "ao",
    "noise",
    "height",
    "gradient",
    "facing soft",
    "region",
    "constant",
];

pub(super) fn list() -> Vec<Command> {
    vec![
        Command {
            words: "order reorder folder up down stack paint",
            inputs: vec![
                nodes(),
                text("at", "At", "The layer they go to"),
                one_of(
                    "where",
                    "Where",
                    "Over that layer, under it, or inside it: on top of what a folder holds, or of the masks on a layer",
                    &["over", "under", "inside"],
                ),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "move_layers",
                "Move Layer...",
                ("Layers", 1),
                "Put layers of paint, or masks, somewhere else among the others",
                Run::Change(go),
            )
        },
        Command {
            words: "copy again paint",
            inputs: vec![nodes(), new()],
            refuses: PICKED,
            long: true,
            ..plain(
                "duplicate_layers",
                "Duplicate Layer",
                ("Layers", 0),
                "The same layer once more, right over it, with all it holds",
                Run::Change(duplicate),
            )
        },
        Command {
            words: "transfer selected stack paint",
            inputs: vec![nodes(), super::objects(), new()],
            refuses: |s| match s.picked.len() {
                0 | 1 => Some("Pick the objects that are to get it too"),
                _ => PICKED(s),
            },
            long: true,
            ..plain(
                "copy_layers",
                "Copy Layer to Picked Objects",
                ("Layers", 0),
                "The same layer on top of the paint of the other picked objects. Lengths stay as they are, and strokes stay at their places \
                 from the origin",
                Run::Change(copy),
            )
        },
        Command {
            words: "rule edge wear dust dirt drips cavity noise",
            inputs: vec![
                nodes(),
                one_of("mask", "Mask", "What says where the layer shows", &MASKS),
                new(),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "add_mask",
                "Add Mask...",
                ("Layers", 2),
                "Let a layer show only in some places. More masks go together, each in its own way",
                Run::Change(mask),
            )
        },
        Command {
            words: "remove erase paint mask",
            inputs: vec![nodes()],
            refuses: PICKED,
            long: true,
            ..plain(
                "delete_layers",
                "Delete Layer",
                ("Layers", 9),
                "Take a layer out with its masks and all it holds. The others stay",
                Run::Change(delete),
            )
        },
    ]
}

/// How a node stands in a row: what comes in from the one below, and what it gives to the one above.
struct Link {
    carries: Name,
    into: Name,
    out: Name,
    /// What holds a row of its own, and of what.
    holds: Vec<(Name, Name)>,
}

/// None for what is neither a layer nor a mask.
fn link(scene: &Scene, id: &str) -> Option<Link> {
    let kind = scene.kind(scene.nodes().get(id)?)?;
    let out = kind.outputs.iter().find(|o| is_row(&o.carries))?;
    let main = kind.inputs.iter().find(|i| i.carries == out.carries)?;
    let others = kind.inputs.iter().filter(|i| i.id != main.id && is_row(&i.carries));
    Some(Link {
        carries: out.carries.clone(),
        into: main.id.clone(),
        out: out.id.clone(),
        holds: others.map(|i| (i.id.clone(), i.carries.clone())).collect(),
    })
}

fn is_row(carries: &str) -> bool {
    matches!(carries, "layers" | "mask")
}

fn linked(scene: &Scene, id: &str) -> Result<Link> {
    link(scene, id).ok_or_else(|| anyhow!("{} is no layer of paint and no mask", scene.title(id)))
}

fn into(scene: &Scene, id: &str, input: &str) -> Option<Wire> {
    let wire = scene.wires_in(id).find(|w| *w.into == *input && !w.muted());
    wire.map(|w| Wire::clone(w))
}

/// All that goes into a node, without what lies below it in its row.
fn within(scene: &Scene, id: &Name) -> HashSet<Name> {
    let main = link(scene, id).map(|l| l.into);
    let others = scene.wires_in(id).filter(|w| Some(&w.into) != main.as_ref());
    let mut next: Vec<Name> = others.map(|w| w.from.clone()).collect();
    let mut all = HashSet::new();
    while let Some(id) = next.pop() {
        if all.insert(id.clone()) {
            next.extend(scene.wires_in(&id).map(|w| w.from.clone()));
        }
    }
    all
}

/// How many lie below the outermost layer it is in, in that one's row, and so on to itself: the lowest first.
fn stands(scene: &Scene, id: &Name) -> Vec<usize> {
    let most = scene.nodes().len(); // a scene by hand may have a loop
    let below = |id: &Name| {
        let down = |at: &Name| into(scene, at, &link(scene, at)?.into).map(|w| w.from);
        std::iter::successors(down(id), down).take(most).count()
    };
    let mut all = vec![below(id)];
    let mut at = id.clone();
    for _ in 0..most {
        let Some(wire) = scene.wires_out(&at).next().cloned() else {
            break;
        };
        at = wire.to.clone();
        if link(scene, &at).is_none_or(|l| l.into != wire.into) {
            all.push(below(&at));
        }
    }
    all.reverse();
    all
}

/// Those that are meant, the lowest first. What goes along inside another one isn't named again.
fn meant(edit: &Edit, args: &Args) -> Result<Vec<Name>> {
    let scene = &edit.state.scene;
    let mut all = args.nodes(&edit.state)?;
    ensure!(!all.is_empty(), "No layer is picked");
    for id in &all {
        linked(scene, id)?;
    }
    let inside: HashSet<Name> = all.iter().flat_map(|id| within(scene, id)).collect();
    all.retain(|id| !inside.contains(id));
    all.sort_by_cached_key(|id| stands(scene, id));
    Ok(all)
}

/// Takes one out of its row: who had it has what was below.
fn lift(edit: &mut Edit, id: &Name) -> Result<()> {
    let scene = edit.state.scene.clone();
    let link = linked(&scene, id)?;
    let below = into(&scene, id, &link.into);
    for old in scene.wires_out(id).filter(|w| w.out == link.out) {
        edit.wires_into(&old.to, |all| {
            let Some(at) = all.iter().position(|w| *w == **old) else {
                return;
            };
            match &below {
                Some(below) => all[at] = below.joining((&below.from, &below.out), (&old.to, &old.into)),
                None => drop(all.remove(at)),
            }
        });
    }
    edit.wear_instead(id, below.as_ref().map(|w| &w.from))?;
    edit.wires_into(id, |all| all.retain(|w| w.into != link.into));
    Ok(())
}

/// Puts these, the lowest first, where somebody has `below` now, and nothing of theirs in between.
fn lay(edit: &mut Edit, all: &[Name], mut below: Option<(Name, Name)>, above: &[Wire]) -> Result<()> {
    for id in all {
        let link = linked(&edit.state.scene, id)?;
        if let Some((from, out)) = below {
            edit.wires_into(id, |all| {
                all.retain(|w| w.into != link.into);
                all.push(Wire::new(&from, &out, id, &link.into));
            });
        }
        below = Some((id.clone(), link.out));
    }
    let Some((top, out)) = below else { return Ok(()) };
    for wire in above {
        edit.wires_into(&wire.to, |all| {
            let new = Wire::new(&top, &out, &wire.to, &wire.into);
            match all.iter().position(|w| w.into == wire.into) {
                Some(at) => all[at] = new,
                None => all.push(new),
            }
        });
    }
    Ok(())
}

fn lay_over(edit: &mut Edit, all: &[Name], at: &Name) -> Result<()> {
    let scene = edit.state.scene.clone();
    let out = linked(&scene, at)?.out;
    let above: Vec<Wire> = scene
        .wires_out(at)
        .filter(|w| w.out == out)
        .map(|w| Wire::clone(w))
        .collect();
    lay(edit, all, Some((at.clone(), out)), &above)?;
    edit.wear_instead(at, all.last())
}

/// Into an input of a node, over what is there already.
fn lay_into(edit: &mut Edit, all: &[Name], at: &Name, input: &str) -> Result<()> {
    let below = into(&edit.state.scene, at, input).map(|w| (w.from, w.out));
    lay(edit, all, below, &[Wire::new("", "", at, input)])
}

/// The cards lie beside the one they went to.
fn beside(edit: &mut Edit, all: &[Name], at: &Name) -> Result<()> {
    let [x, y] = edit.place(at);
    for (i, id) in all.iter().enumerate() {
        let now = edit.place(id);
        let to = [x + STEP / 2.0 * (i + 1) as f64, y + STEP / 2.0];
        edit.shift(id, [to[0] - now[0], to[1] - now[1]])?;
    }
    Ok(())
}

/// Where layers or masks go: to this one, over or under it, or into an input of it.
enum Goes {
    Over,
    Into(Name),
}

/// How these get to a place beside or in another one, or why they can't.
fn way(scene: &Scene, all: &[Name], at: &Name, place: &str) -> Result<Goes> {
    let to = linked(scene, at)?;
    let title = |id: &Name| scene.title(id);
    if let Some(one) = all.iter().find(|id| *id == at || within(scene, id).contains(at)) {
        bail!("{} can't go into itself", title(one));
    }
    let carries: Vec<Name> = all
        .iter()
        .map(|id| Ok(linked(scene, id)?.carries))
        .collect::<Result<_>>()?;
    ensure!(
        carries.iter().all(|c| *c == carries[0]),
        "Layers and masks can't be moved together"
    );
    if place == "inside" {
        let input = to.holds.into_iter().find(|(_, c)| *c == carries[0]);
        let what = if *carries[0] == *"mask" { "masks" } else { "layers" };
        return match input {
            Some((input, _)) => Ok(Goes::Into(input)),
            None => bail!("{} holds no {what}", title(at)),
        };
    }
    ensure!(
        to.carries == carries[0],
        "{} can't stand beside {}: one is a layer, the other a mask",
        title(&all[0]),
        title(at)
    );
    Ok(if place == "under" {
        Goes::Into(to.into)
    } else {
        Goes::Over
    })
}

/// Whether a node is left out: muted, or a layer or a mask that the old app switched off by a setting of its own. Switching it on by its
/// eye clears both.
pub fn is_off(node: &Node) -> bool {
    let is_layer = node.kind.starts_with("paint_") || node.kind.starts_with("mask_");
    node.muted() || is_layer && node.setting("enabled") == Some(&false.into())
}

/// Whether layers of paint, or masks, can go over or under another one, or inside it. None when they can, else why not.
pub fn layers_stay(scene: &Scene, all: &[Name], at: &Name, place: &str) -> Option<String> {
    way(scene, all, at, place).err().map(|e| e.to_string())
}

/// Who has a layer or a mask: an object that wears it, or the one over it.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Has {
    Object(Name),
    Wire(Name, Name),
}

/// Whose paint a node is in: the objects, and what nothing else has.
fn owners(scene: &Scene, id: &Name) -> HashSet<Name> {
    let (mut next, mut seen, mut all) = (vec![id.clone()], HashSet::new(), HashSet::new());
    while let Some(id) = next.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        all.extend(scene.painted_by(&id).cloned());
        let before = next.len();
        next.extend(scene.wires_out(&id).map(|w| w.to.clone()));
        if next.len() == before {
            all.insert(id);
        }
    }
    all
}

/// Who has these beside the paint they move in, with the layer each has.
fn others(scene: &Scene, all: &[Name], at: &Name) -> Vec<(Has, Name)> {
    let here = owners(scene, at);
    let mut found = vec![];
    for id in all {
        let here_too = !owners(scene, id).is_disjoint(&here);
        let worn = scene.painted_by(id).filter(|object| !here.contains(*object));
        found.extend(worn.map(|object| (Has::Object(object.clone()), id.clone())));
        let above = scene.wires_out(id).filter(|w| here_too && !all.contains(&w.to));
        let above = above.filter(|w| owners(scene, &w.to).is_disjoint(&here));
        found.extend(above.map(|w| (Has::Wire(w.to.clone(), w.into.clone()), id.clone())));
    }
    found
}

/// A layer that moved stays with the others that had it, unless they would lose something of theirs by that.
fn leave(edit: &mut Edit, has: Has, id: &Name) -> Result<()> {
    let scene = edit.state.scene.clone();
    let now = match &has {
        Has::Object(object) => edit.object(object)?.paint().cloned(),
        Has::Wire(to, input) => into(&scene, to, input).map(|w| w.from),
    };
    if now.is_some_and(|now| !scene.steps(id, usize::MAX).contains(&now)) {
        return Ok(());
    }
    match has {
        Has::Object(object) => edit.paint_with(&[object], Some(id)),
        Has::Wire(to, input) => {
            let out = linked(&scene, id)?.out;
            edit.wires_into(&to, |all| {
                all.retain(|w| w.into != input);
                all.push(Wire::new(id, &out, &to, &input));
            });
            Ok(())
        }
    }
}

/// Says it when a layer that moved is gone from an object that isn't the one it moved on.
fn say_lost(edit: &mut Edit, before: &Scene, all: &[Name], at: &Name) {
    let now = edit.state.scene.clone();
    let here = owners(before, at);
    for id in all {
        let (had, has) = (owners(before, id), owners(&now, id));
        let is_object = |id: &&Name| now.objects().get(id).is_some();
        let mut lost = had.difference(&has).filter(is_object).filter(|o| !here.contains(*o));
        if let Some(one) = lost.next() {
            let more = more_than(lost.count());
            let (title, one) = (now.title(id), edit.label(one));
            return edit.say_done(format!("{title} was shared and is gone from {one}{more}"));
        }
    }
    say_changed(edit, before, all, at);
}

/// Says it when the paint of an object that isn't picked is another one now, as it has one of these layers too.
fn say_changed(edit: &mut Edit, before: &Scene, all: &[Name], at: &Name) {
    let now = edit.state.scene.clone();
    let here = owners(before, at);
    let picked = edit.state.picked.clone();
    let any = here.iter().any(|o| picked.contains(o));
    let is_meant = |o: &Name| if any { picked.contains(o) } else { here.contains(o) };
    let had: HashSet<Name> = all.iter().chain([at]).flat_map(|id| owners(before, id)).collect();
    let mut seen = HashMap::new(); // many can wear the same
    let mut is_other = |o: &Name| {
        let paint = |scene: &Scene| scene.objects().get(o)?.paint().cloned();
        let both = (paint(before), paint(&now));
        *seen.entry(both).or_insert_with_key(|(old, new)| {
            let all = |scene: &Scene, top: &Option<Name>| top.as_ref().map(|t| scene.steps(t, usize::MAX));
            all(before, old) != all(&now, new)
        })
    };
    let mut others: Vec<Name> = had.into_iter().filter(|o| now.objects().get(o).is_some()).collect();
    others.retain(|o| !is_meant(o) && is_other(o));
    others.sort();
    let Some(one) = others.first() else { return };
    let shared = all.iter().find(|id| owners(before, id).contains(one)).unwrap_or(at);
    let (title, more) = (now.title(shared), more_than(others.len() - 1));
    let one = edit.label(one);
    edit.say_done(format!("{title} is shared, so this changes {one}{more} too"));
}

/// Behind the name of one, when there are others.
fn more_than(others: usize) -> String {
    match others {
        0 => String::new(),
        _ => format!(" and {others} more"),
    }
}

fn go(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = meant(edit, args)?;
    let at = Name::from(args.text("at"));
    let way = way(&edit.state.scene, &all, &at, args.text("where"))?;
    let others = others(&edit.state.scene, &all, &at);
    let before = edit.state.scene.clone();
    for id in &all {
        lift(edit, id)?;
    }
    match way {
        Goes::Over => lay_over(edit, &all, &at)?,
        Goes::Into(input) => lay_into(edit, &all, &at, &input)?,
    }
    for (has, id) in others {
        leave(edit, has, &id)?;
    }
    say_lost(edit, &before, &all, &at);
    beside(edit, &all, &at)
}

/// Copies of these, each with all that goes into it, and nothing below them.
fn twins(edit: &mut Edit, all: &[Name]) -> Result<Vec<Name>> {
    let scene = edit.state.scene.clone();
    let mut copies = HashMap::new();
    let mut made = vec![];
    for id in all {
        let input = linked(&scene, id)?.into;
        edit.wires_into(id, |all| all.retain(|w| w.into != input));
        made.push(copy_shape(edit, id, &mut copies)?);
        let old: Vec<Wire> = scene.wires_in(id).map(|w| Wire::clone(w)).collect();
        edit.wires_into(id, |all| *all = old);
    }
    Ok(made)
}

fn duplicate(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = meant(edit, args)?;
    let made = twins(edit, &all)?;
    for (id, new) in all.iter().zip(&made) {
        lay_over(edit, std::slice::from_ref(new), id)?;
    }
    edit.state.nodes = made.into();
    Ok(())
}

fn copy(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = meant(edit, args)?;
    let scene = edit.state.scene.clone();
    let carries = |id: &Name| link(&scene, id).is_some_and(|l| *l.carries == *"layers");
    if let Some(mask) = all.iter().find(|id| !carries(id)) {
        bail!("{} is a mask. Pick the layer it is on", scene.title(mask));
    }
    let has = |paint: &Option<Name>| {
        let Some(top) = paint else { return false };
        *top == all[0] || scene.steps(top, usize::MAX).contains(&all[0])
    };
    let mut to = stacks(edit, args)?;
    to.retain(|(paint, _)| !has(paint));
    ensure!(!to.is_empty(), "No other object is picked that could get it");
    for (below, on) in to {
        let made = twins(edit, &all)?;
        let below = below.map(|id| Ok::<_, anyhow::Error>((id.clone(), linked(&scene, &id)?.out)));
        lay(edit, &made, below.transpose()?, &[])?;
        edit.paint_with(&on, made.last())?;
    }
    Ok(())
}

fn delete(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = meant(edit, args)?;
    let scene = edit.state.scene.clone();
    let lowest = linked(&scene, &all[0])?.into;
    let next = into(&scene, &all[0], &lowest).map(|w| w.from);
    for id in all {
        lift(edit, &id)?;
        delete_unused(edit, id);
    }
    edit.pick_what_is_left();
    if edit.state.nodes.is_empty() {
        edit.state.nodes = next.into_iter().collect();
    }
    Ok(())
}

fn mask(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut made = vec![];
    for id in meant(edit, args)? {
        let layer = layer_of(&edit.state.scene, &id).context("That mask is on no layer")?;
        let link = linked(&edit.state.scene, &layer)?;
        let input = link.holds.iter().find(|(_, carries)| **carries == *"mask");
        let title = edit.state.scene.title(&layer);
        let (input, _) = input.ok_or_else(|| anyhow!("{title} takes no mask"))?;
        let [x, y] = edit.place(&layer);
        let many = within(&edit.state.scene, &layer).len() as f64;
        let new = edit.add_node(
            &format!("mask_{}", args.text("mask").replace(' ', "_")),
            [x - STEP / 2.0, y + STEP * (1.0 + many)],
        )?;
        lay_into(edit, std::slice::from_ref(&new), &layer, input)?;
        fit(edit, &new, args.text("mask"))?;
        made.push(new);
    }
    edit.state.nodes = made.into();
    Ok(())
}

/// A mask begins with lengths that show something on an object of this size: 1 cm of wear is nothing on a house.
fn fit(edit: &mut Edit, id: &Name, mask: &str) -> Result<()> {
    let scene = edit.state.scene.clone();
    let on = owners(&scene, id);
    let active = edit.state.active.as_ref().filter(|o| on.contains(*o));
    let object = active.or_else(|| on.iter().filter(|o| scene.objects().get(o).is_some()).min());
    let bounds = object.and_then(|o| Some((o, scene.bounds(scene.objects().get(o)?.node()?)?)));
    let Some((object, (low, high))) = bounds else {
        return Ok(()); // not worked out yet
    };
    let long = lengths(&edit.world(object).turn);
    let size: V3 = std::array::from_fn(|k| (high[k] - low[k]) * long[k]);
    let longest = size.into_iter().fold(0.0, f64::max);
    if !longest.is_finite() || longest <= 0.0 {
        return Ok(());
    }
    // two digits are enough to read
    let plain = |x: f64| format!("{x:.1e}").parse().unwrap_or(x);
    let part = |share: f64| Value::from(plain(share * longest));
    let middle = |k: usize| 0.5 * (low[k] + high[k]) * long[k];
    let three = |v: V3| Value::from(v.map(plain));
    let settings = match mask {
        "edge wear" => vec![("width", part(0.08)), ("scale", part(0.05))],
        "curvature" => vec![("width", part(0.08))],
        "cavity" => vec![("width", part(0.15)), ("hi", 0.5.into())],
        "cavity grime" => vec![("width", part(0.25))],
        "dirt" => vec![("width", part(0.1)), ("scale", part(0.05))],
        "dust" | "noise" => vec![("scale", part(0.05))],
        "drips" => vec![("from", "edges".into()), ("length", part(0.4)), ("width", part(0.02))],
        "region" => vec![
            // around the middle of the top, so some of any shape is inside and some is not
            ("center", three([middle(0), middle(1), high[2] * long[2]])),
            ("radius", plain(0.35 * dot(size, size).sqrt()).into()),
            ("half", three([0.51 * size[0], 0.51 * size[1], 0.3 * size[2]])),
        ],
        _ => vec![],
    };
    let node = edit.node(id)?;
    let kind = scene.kind(&node);
    for (setting, value) in settings {
        // on what is very small or large it is as far as the setting goes
        let known = kind.and_then(|k| k.setting(setting));
        let value = match (value.number(), known.map(|k| &k.kind)) {
            (Some(x), Some(Kind::Number(r))) => x.clamp(r.min, r.max).into(),
            _ => value,
        };
        edit.set(id, setting, value)?;
    }
    Ok(())
}

/// The layer that a mask is on, and a layer itself.
fn layer_of(scene: &Scene, id: &Name) -> Option<Name> {
    let (mut at, mut seen) = (id.clone(), HashSet::new());
    while seen.insert(at.clone()) {
        if link(scene, &at).is_some_and(|l| *l.carries == *"layers") {
            return Some(at);
        }
        let above = scene.wires_out(&at).next().map(|w| w.to.clone());
        at = above?;
    }
    None
}

/// The topmost layer of each paint there is among these objects, and those that wear it. What has no shape is left out.
pub(super) fn stacks(edit: &Edit, args: &Args) -> Result<Vec<(Option<Name>, Vec<Name>)>> {
    let mut all: Vec<(Option<Name>, Vec<Name>)> = vec![];
    for id in args.objects(&edit.state)? {
        let object = edit.object(&id)?;
        if object.node().is_none() {
            continue;
        }
        // one that is gone is as none
        let top = object.paint().filter(|p| edit.state.scene.nodes().get(p).is_some());
        match all.iter_mut().find(|(paint, _)| paint.as_ref() == top) {
            Some((_, on)) => on.push(id),
            None => all.push((top.cloned(), vec![id])),
        }
    }
    Ok(all)
}

/// Puts a new layer on the paint that ends in `top`, for these objects: right over the layer that is picked, when that is one of it,
/// else on top of all.
pub(super) fn put_new(edit: &mut Edit, new: &Name, top: Option<&Name>, on: &[Name]) -> Result<()> {
    let Some(top) = top else {
        return edit.paint_with(on, Some(new));
    };
    let scene = edit.state.scene.clone();
    let picked = edit.state.nodes.last().and_then(|id| layer_of(&scene, id));
    let picked = picked.filter(|id| id != top && scene.steps(top, usize::MAX).contains(id));
    if let Some(at) = picked {
        let more = owners(&scene, &at);
        let mut more = more
            .iter()
            .filter(|id| scene.objects().get(id).is_some() && !on.contains(id));
        if let Some(one) = more.next() {
            let more = more_than(more.count());
            let (title, one) = (scene.title(&at), edit.label(one));
            edit.say_done(format!("{title} is shared, so this goes on {one}{more} too"));
        }
        return lay_over(edit, std::slice::from_ref(new), &at);
    }
    let out = linked(&scene, top)?.out;
    // others that wear the same are not meant
    lay(edit, std::slice::from_ref(new), Some((top.clone(), out)), &[])?;
    edit.paint_with(on, Some(new))
}
