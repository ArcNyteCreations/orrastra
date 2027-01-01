// SPDX-License-Identifier: GPL-3.0-or-later
//! One solid that becomes several objects. Each keeps the place, the origin and a copy of all steps that work on it, so nothing looks
//! different.

use std::collections::HashMap;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::{Data, Loose, Pieces, Room, loose};
use orrastra_scene::{Name, V3, Value};

use super::objects::{copy_shape, delete_unused, paint_goes_along, solid};
use super::origins::shown;
use super::{Args, Command, PICKED, Run, Where, new, objects, plain, text};
use crate::{Ask, Desk, Edit, State, Urgency};

pub(super) fn list() -> Vec<Command> {
    let command = |id, name, menu, help, run| Command {
        at: Where::View,
        words: "split loose parts pieces unjoin apart",
        inputs: vec![objects(), new()],
        refuses: PICKED,
        long: true,
        ..plain(id, name, menu, help, run)
    };
    vec![
        command(
            "separate_joined",
            "Separate What Was Joined",
            ("Object", 4),
            "Make each shape that was joined an object again. Cuts and moves that came after the join stay on each of them",
            Run::Change(|edit, args| {
                let mut made = vec![];
                for id in args.objects(&edit.state)? {
                    made.extend(joined(edit, &id)?);
                }
                edit.pick(made);
                Ok(())
            }),
        ),
        command(
            "separate_loose",
            "Separate Loose Pieces",
            ("Object", 4),
            "Make each piece that hangs together an object, as after a cut right through",
            Run::Outside(find_loose),
        ),
        Command {
            menu: None,
            inputs: vec![
                objects(),
                text(
                    "pieces",
                    "Pieces",
                    "For each object a list of pieces, each a list of boxes with nine numbers: middle, size, rotation. The first box holds the \
                     piece, the others what doesn't belong to it. What is in no piece stays with the object",
                ),
                new(),
            ],
            ..command(
                "separate_boxes",
                "Separate",
                ("", 0),
                "Make objects of what of a solid lies in these boxes",
                Run::Change(by_boxes),
            )
        },
    ]
}

/// The solids that were joined last, each as an object. The object itself keeps the first one.
fn joined(edit: &mut Edit, id: &Name) -> Result<Vec<Name>> {
    let label = edit.label(id);
    let (top, _) = solid(edit, id)?;
    // down to the join, through steps that do the same to all of it whether it is one or several
    let mut at = top.clone();
    let parts = loop {
        let node = edit.node(&at)?;
        let title = edit.state.scene.title(&at);
        let scene = &edit.state.scene;
        let into = |what: &str| -> Vec<(Name, Name)> {
            let wires = scene.wires_in(&at).filter(|w| *w.into == *what);
            wires.map(|w| (w.from.clone(), w.out.clone())).collect()
        };
        let word = |what: &str| node.setting(what).and_then(Value::text).map_or("", |t| t).to_owned();
        let below = match &*node.kind {
            "field_boolean" if ["", "union"].contains(&&*word("mode")) => {
                let parts: Vec<_> = into("a").into_iter().chain(into("b")).collect();
                if parts.len() > 1 {
                    break parts;
                }
                into("a")
            }
            "field_boolean" => into("a"),
            "field_transform" | "field_stretch" => into("field"),
            _ if scene.wires_in(&at).next().is_none() => {
                bail!("{label} was not joined from several. To part what a cut left, use Separate Loose Pieces")
            }
            _ => bail!(
                "{title} works on all of {label} together, so what was joined below it can't be parted. Take that step away first"
            ),
        };
        at = below
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("{label} was not joined from several"))?
            .0;
    };
    let node = edit.node(&at)?;
    if node.setting("radius").and_then(Value::number).unwrap_or_default() > 0.0 {
        edit.say("What rounded the seam between them is gone".into());
    }
    let mut shapes = vec![];
    for (part, _) in &parts {
        let mut copies = HashMap::new();
        let part = copy_shape(edit, part, &mut copies)?;
        // what stood on the join now stands on this one part
        copies.insert(at.clone(), part.clone());
        let shape = match top == at {
            true => part,
            false => copy_shape(edit, &top, &mut copies)?,
        };
        shapes.push((shape, copies));
    }
    each_an_object(edit, id, shapes)
}

/// The object shows the first of these shapes, and new ones beside it the others. Each says what in it is a copy of what.
fn each_an_object(edit: &mut Edit, id: &Name, shapes: Vec<(Name, HashMap<Name, Name>)>) -> Result<Vec<Name>> {
    let label = edit.label(id);
    let mut made = vec![id.clone()];
    let mut object = edit.bare_object(id)?;
    let old = [object.node().cloned(), object.paint().cloned()];
    let mut shapes = shapes.into_iter();
    let (first, copies) = shapes.next().ok_or_else(|| anyhow!("There is nothing in {label}"))?;
    for (shape, copies) in shapes {
        let new = edit.id()?;
        let mut one = edit.bare_object(id)?;
        edit.own_action(&new, &mut one);
        one.set("label", edit.state.scene.free_label(&label).as_str().into());
        one.set("node", Value::Text(shape));
        paint_goes_along(edit, &mut one, &copies)?;
        edit.put_object(&new, one);
        made.push(new);
    }
    object.set("node", Value::Text(first));
    paint_goes_along(edit, &mut object, &copies)?;
    edit.put_object(id, object);
    old.into_iter().flatten().for_each(|old| delete_unused(edit, old));
    Ok(made)
}

/// Has the pieces found beside the window, then asks for the objects.
fn find_loose(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let all = shown(desk, state, args.clone().by_id(state)?.objects(state)?)?;
    let (to, engine, version) = (desk.clone(), desk.engine().clone(), state.version);
    desk.jobs().start(
        "separate",
        "Separate",
        Urgency::Hand,
        move |job| {
            let bench = engine.bench(job);
            let one = |(id, label, data): (Name, Name, std::sync::Arc<[Data]>)| {
                let Some(Data::Field(shape)) = data.first() else {
                    bail!("{label} is no solid. Only solids can be parted so far");
                };
                let pieces = loose(shape, &bench).map_err(|why| anyhow!("{label} can't be parted: {why}"))?;
                Ok((id, label, pieces))
            };
            all.into_iter().map(one).collect::<Result<Vec<_>>>()
        },
        move |made| {
            let made = match made {
                Ok(made) => made,
                Err(why) => return to.tell(&format!("{why:#}"), true),
            };
            let has_thin = made.iter().any(|m| m.2.thin > 0);
            let now = to.now();
            if now.version != version {
                return to.tell("Nothing was separated, because the scene changed meanwhile. Try again", true);
            }
            for (_, label, Pieces { caught, thin, thinnest, .. }) in &made {
                if *caught > 0 {
                    to.note(&format!(
                        "{caught} more pieces of {label} reach into others, so no straight cut parts them, and they stayed together"
                    ));
                }
                if *thin > 0 {
                    to.note(&format!(
                        "Parts of {label} are thinner than about {thinnest:.3} m, too thin for its size to tell what hangs together. \
                         They stayed with the largest piece"
                    ));
                }
            }
            let list = |all: Vec<Value>| Value::List(all.into());
            let (ids, pieces): (Vec<_>, Vec<_>) = made
                .into_iter()
                .filter(|(.., pieces)| !pieces.beside.is_empty())
                .map(|(id, _, pieces)| (Value::Text(id), list(pieces.beside.iter().map(written).collect())))
                .unzip();
            if ids.is_empty() {
                let what = match has_thin {
                    true => "Nothing else comes apart",
                    false => "It is all in one piece, so there is nothing to separate",
                };
                return to.note(what);
            }
            to.ask(Ask {
                id: "separate_boxes".into(),
                args: [("objects".into(), list(ids)), ("pieces".into(), list(pieces))]
                    .into_iter()
                    .collect(),
                drag: None,
            });
        },
    );
    Ok(())
}

fn written(piece: &Loose) -> Value {
    let room = |r: &Room| {
        let all = [r.center, r.size, r.rotation].concat();
        Value::List(all.into_iter().map(Value::from).collect())
    };
    Value::List(std::iter::once(&piece.within).chain(&piece.without).map(room).collect())
}

fn by_boxes(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    let was = edit.state.scene.clone();
    let wrong = || anyhow!("Pieces are lists of boxes, and a box is nine numbers");
    let pieces = args.0.get("pieces").and_then(Value::list).ok_or_else(wrong)?.to_vec();
    ensure!(pieces.len() == all.len(), "Each object needs a list of pieces");
    let mut made = vec![];
    for (id, pieces) in all.iter().zip(pieces) {
        let (top, out) = solid(edit, id)?;
        let (mut shapes, mut spaces) = (vec![], vec![]);
        for piece in pieces.list().ok_or_else(wrong)? {
            let mut rooms = vec![];
            for room in piece.list().ok_or_else(wrong)? {
                rooms.push(room.numbers::<9>().ok_or_else(wrong)?);
            }
            let (within, without) = rooms.split_first().ok_or_else(wrong)?;
            let mut copies = HashMap::new();
            let copy = copy_shape(edit, &top, &mut copies)?;
            let space = space(edit, &copy, within, without)?;
            shapes.push((cut(edit, &copy, &out, "intersect", &[space])?, copies));
            spaces.push((*within, without.to_vec()));
        }
        // the object itself keeps all that is in none of these
        let mut copies = HashMap::new();
        let copy = copy_shape(edit, &top, &mut copies)?;
        let spaces: Vec<Name> = spaces
            .iter()
            .map(|(within, without)| space(edit, &copy, within, without))
            .collect::<Result<_>>()?;
        shapes.insert(0, (cut(edit, &copy, &out, "subtract", &spaces)?, copies));
        made.extend(each_an_object(edit, id, shapes)?);
    }
    super::tied::stays_open(edit, &was)?; // two of them can't be in a collection that they are cut with
    edit.pick(made);
    Ok(())
}

/// A step after this one that keeps what is in these spaces, or takes it away.
fn cut(edit: &mut Edit, shape: &Name, out: &str, mode: &str, spaces: &[Name]) -> Result<Name> {
    let [x, y] = edit.node(shape)?.at();
    let step = edit.add_node("field_boolean", [x + 220.0, y])?;
    edit.set(&step, "mode", mode.into())?;
    edit.connect(shape, out, &step, "a")?;
    for space in spaces {
        edit.connect(space, "field", &step, "b")?;
    }
    Ok(step)
}

/// The space in one box that is in none of the others, as a shape below this one.
fn space(edit: &mut Edit, below: &Name, within: &[f64; 9], without: &[[f64; 9]]) -> Result<Name> {
    let [x, y] = edit.node(below)?.at();
    let block = |edit: &mut Edit, room: &[f64; 9], i: usize| -> Result<Name> {
        let three = |from: usize| -> V3 { std::array::from_fn(|k| room[from + k]) };
        let block = edit.add_node("field_box", [x - 220.0, y + 160.0 * (i + 1) as f64])?;
        edit.set(&block, "center", three(0).into())?;
        edit.set(&block, "size", three(3).into())?;
        edit.set(&block, "rotation", three(6).into())?;
        Ok(block)
    };
    let first = block(edit, within, 0)?;
    if without.is_empty() {
        return Ok(first);
    }
    let others: Vec<Name> = (1..)
        .zip(without)
        .map(|(i, room)| block(edit, room, i))
        .collect::<Result<_>>()?;
    cut(edit, &first, "field", "subtract", &others)
}
