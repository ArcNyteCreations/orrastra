// SPDX-License-Identifier: GPL-3.0-or-later
//! Sculpting: the tool, which brush it holds, and a stroke as a command.

use anyhow::{Result, anyhow, ensure};
use orrastra_scene::{Map, Name, Node, STILL, Scene, Setting, Turn, Value, axis_of, lengths, turned, way};
use orrastra_sculpt::{Carry, clears, inverts, masks, whole};
use orrastra_strokes::Stroke;

use super::nodes::STEP;
use super::places::{self, factor};
use super::steps::{put_on, shape_of};
use super::{Args, Command, Run, Where, maybe, new, one_of, plain, switch, text, three};
use crate::tools::SCULPT;
use crate::{Edit, Kit};

pub(super) fn list() -> Vec<Command> {
    let mirrors: [(&str, &str, Run); 3] = [
        (
            "sculpt_mirror_x",
            "Mirror Brushes Across X",
            Run::Window(|l, _| l.brushes_mut().mirror[0] ^= true),
        ),
        (
            "sculpt_mirror_y",
            "Mirror Brushes Across Y",
            Run::Window(|l, _| l.brushes_mut().mirror[1] ^= true),
        ),
        (
            "sculpt_mirror_z",
            "Mirror Brushes Across Z",
            Run::Window(|l, _| l.brushes_mut().mirror[2] ^= true),
        ),
    ];
    let mirrors = mirrors.map(|(id, name, run)| Command {
        words: "symmetry brush both sides",
        ..plain(
            id,
            name,
            ("Tools", 7),
            "What a brush does on one side of the object it does on the other too",
            run,
        )
    });
    let tool = Command {
        words: "sculpt mode brush clay smooth grab active tool",
        icon: Some("sculpt"),
        at: Where::View,
        ..plain(
            "tool_sculpt",
            "Sculpt Tool",
            ("Tools", 0),
            "Shape the active object with brushes. Ctrl turns a brush round, Shift smooths, F and Shift+F set size and strength",
            Run::Window(|l, _| l.tool = Some(SCULPT)),
        )
    };
    let names = Kit::Sculpt.names();
    let names: Vec<&str> = names.iter().map(|name| &**name).collect();
    let brush = Command {
        menu: None,
        inputs: vec![one_of("name", "Brush", "Which brush", &names)],
        ..plain(
            "sculpt_brush",
            "Sculpt With",
            ("", 0),
            "Take this brush in the hand, with the Sculpt tool",
            Run::Window(|l, args| {
                l.tool = Some(SCULPT);
                l.sculpts.take(args.text("name"));
            }),
        )
    };
    let stroke = Command {
        menu: None,
        // what is there already is read, and its strokes are written again
        long: true,
        inputs: vec![
            maybe(text("object", "Object", "The active one when left out")),
            text(
                "stroke",
                "Stroke",
                "The brush and the places it came by, as the Sculpt step has them",
            ),
            maybe(text("id", "Id", "What the step calls it. One of that name is replaced")),
            new(),
        ],
        ..plain(
            "sculpt_stroke",
            "Sculpt",
            ("", 0),
            "Lay a stroke of a brush on an object. It goes into its last step when that is a Sculpt, or into a new one",
            Run::Change(lay),
        )
    };
    let off = Command {
        words: "extract separate sculpt as its own object difference",
        inputs: vec![maybe(text("object", "Object", "The active one when left out")), new()],
        ..plain(
            "sculpt_take_off",
            "Take the Sculpt Off",
            ("Object", 7),
            "What brushes put on the object becomes an object of its own, and the object is as it was before. Hollows go with it",
            Run::Change(take_off),
        )
    };
    let masks: [(&str, &str, &str, &[&str], Run); 2] = [
        (
            "sculpt_mask_invert",
            "Invert Mask",
            "What is masked on the object is free for brushes, and the rest is masked",
            &[],
            Run::Change(|edit, args| mask(edit, args, inverts())),
        ),
        (
            "sculpt_mask_clear",
            "Clear Mask",
            "All of the object is free for brushes again",
            &["Alt+M"],
            Run::Change(|edit, args| mask(edit, args, clears())),
        ),
    ];
    let masks = masks.map(|(id, name, help, keys, run)| Command {
        words: "sculpt protect freeze",
        keys,
        inputs: vec![maybe(text("object", "Object", "The active one when left out")), new()],
        ..plain(id, name, ("Tools", 7), help, run)
    });
    let goes = |id, name, help, by, about: bool, run| {
        let mut inputs = vec![
            maybe(text("object", "Object", "The active one when left out")),
            by,
            places::orientation(&["GLOBAL", "LOCAL", "AXES"]),
            places::axes(),
        ];
        if about {
            inputs.push(Setting {
                help: "The point it goes about; the object's origin when left out".into(),
                ..places::about()
            });
        }
        inputs.extend([
            switch("rough", "Rough", "Quick and less fine, while a hand still moves it"),
            maybe(text("id", "Id", "What the step calls it. One of that name is replaced")),
            new(),
        ]);
        Command {
            words: "sculpt mask transpose part limb pose",
            long: true,
            inputs,
            ..plain(id, name, ("Tools", 7), help, run)
        }
    };
    let goes = [
        goes(
            "sculpt_move",
            "Move Unmasked Part",
            "Move what is not masked on the object. What is masked by half goes half the way",
            three("by", "By", "m", 2.0),
            false,
            Run::Change(|edit, args| carry(edit, args, Goes::Moves)),
        ),
        goes(
            "sculpt_rotate",
            "Rotate Unmasked Part",
            "Turn what is not masked on the object. What is masked by half turns half as far",
            three("by", "By", "°", 180.0),
            true,
            Run::Change(|edit, args| carry(edit, args, Goes::Turns)),
        ),
        goes(
            "sculpt_scale",
            "Scale Unmasked Part",
            "Size what is not masked on the object, along the object's own axes or those that are given",
            factor("by", "By"),
            true,
            Run::Change(|edit, args| carry(edit, args, Goes::Sizes)),
        ),
    ];
    let mut all = vec![tool, off];
    all.extend(masks);
    all.extend(goes);
    all.extend(mirrors);
    all.extend([brush, stroke]);
    all
}

/// The step that a stroke on this object goes into, when it has one: its last, if that is a sculpt. An object that was scaled
/// unevenly since gets a new one, as the cells of the old one would be as uneven for a brush.
pub fn sculpted_by(scene: &Scene, object: &str, world: &Turn) -> Option<Name> {
    let id = scene.objects().get(object)?.node()?;
    let node = scene.nodes().get(id)?;
    let is_sculpt = *node.kind == *"sculpt_layer" && !node.muted();
    if !is_sculpt || node.setting("opacity").and_then(Value::number) == Some(0.0) {
        return None;
    }
    let strokes = match node.setting("strokes") {
        Some(Value::Map(all)) => all,
        None | Some(Value::Null) => return Some(id.clone()),
        Some(Value::Text(all)) if ["", "[]"].contains(&&**all) => return Some(id.clone()),
        // the old app's are one text, and a newer build may have others: they stay as they are
        Some(_) => return None,
    };
    let first = strokes.iter().next().and_then(|(_, text)| read(text.text()?).ok());
    let fits = first.is_none_or(|first| {
        let [was, is] = [&first.world, world].map(|w| {
            let long = lengths(w);
            let most = long.into_iter().fold(0.0, f64::max);
            long.map(|x| x / most)
        });
        was.iter().zip(is).all(|(a, b)| (a / b).ln().abs() < 0.05)
    });
    fits.then(|| id.clone())
}

/// What is left between two skins that lie on each other is no part: less than this part of the smallest brush's radius.
const SKIN: f64 = 0.01;

fn take_off(edit: &mut Edit, args: &Args) -> Result<()> {
    let (object, sculpt) = shape_of(edit, args)?;
    let label = edit.label(&object);
    let node = edit.node(&sculpt)?;
    ensure!(
        *node.kind == *"sculpt_layer",
        "The last step of {label} is no Sculpt, so there is nothing to take off"
    );
    let strokes = node
        .setting("strokes")
        .and_then(Value::map)
        .into_iter()
        .flat_map(Map::iter);
    let radius = |stroke: Stroke| {
        if masks(&stroke.brush) || whole(&stroke.brush) {
            return None;
        }
        let long = lengths(&stroke.world).into_iter().fold(0.0, f64::max);
        Some(stroke.points.first()?.radius / long)
    };
    let radii = strokes.filter_map(|(_, text)| radius(read(text.text()?).ok()?));
    let least = radii.reduce(f64::min);
    let least = least.ok_or_else(|| anyhow!("No brush has worked on {label} yet"))?;
    let below = edit.state.scene.wires_in(&sculpt).next().cloned();
    let below = below.ok_or_else(|| anyhow!("The sculpt of {label} lies on nothing"))?;

    let [x, y] = edit.place(&sculpt);
    let group = crate::graph::group_of(&edit.state.scene, &sculpt);
    let skin = edit.add_node("field_offset", [x, y + 160.0])?;
    let off = edit.add_node("field_boolean", [x + STEP, y + 160.0])?;
    for node in [&skin, &off] {
        edit.put_into(node, group.as_ref())?;
    }
    // the smallest brush leaves the smallest things
    edit.set(&skin, "amount", (SKIN * least).into())?;
    edit.set(&off, "mode", "subtract".into())?;
    edit.connect(&below.from, &below.out, &skin, "field")?;
    edit.connect(&sculpt, "field", &off, "a")?;
    edit.connect(&skin, "field", &off, "b")?;

    let users: Vec<Name> = edit.state.scene.objects_of(&sculpt).cloned().collect();
    for user in &users {
        let mut one = edit.object(user)?;
        one.set("node", Value::Text(below.from.clone()));
        edit.put_object(user, one);
    }
    let mut new = edit.object(&object)?;
    new.set(
        "label",
        edit.state.scene.free_label(&format!("{label} Sculpt")).as_str().into(),
    );
    new.set("node", Value::Text(off));
    let id = edit.id()?;
    edit.put_object(&id, new);
    edit.pick(vec![id]);
    Ok(())
}

pub(super) fn read(text: &str) -> Result<Stroke> {
    let all = Value::read(text).ok();
    let all = all.as_ref().and_then(Value::map);
    Stroke::read(all.ok_or_else(|| anyhow!("This is no stroke"))?)
}

fn lay(edit: &mut Edit, args: &Args) -> Result<()> {
    let (object, shape) = shape_of(edit, args)?;
    let text = args.text("stroke");
    let stroke = read(text)?;
    ensure!(
        !stroke.points.is_empty() || whole(&stroke.brush),
        "This stroke comes by nowhere"
    );
    let id = match args.text("id") {
        "" => edit.id()?,
        id => id.into(),
    };
    put_in(edit, [&object, &shape], &id, (text, &stroke.world))
}

fn put_in(edit: &mut Edit, [object, shape]: [&Name; 2], id: &Name, (text, world): (&str, &Turn)) -> Result<()> {
    let node = match sculpted_by(&edit.state.scene, object, world) {
        Some(node) => node,
        None => {
            let [x, y] = edit.place(shape);
            let node = edit.add_node("sculpt_layer", [x + STEP, y])?;
            put_on(edit, object, &node, &node)?;
            edit.state.nodes = [node.clone()].into();
            node
        }
    };
    let mut layer: Node = edit.node(&node)?;
    let mut strokes = layer
        .setting("strokes")
        .and_then(Value::map)
        .cloned()
        .unwrap_or_default();
    strokes.set(id, text.into());
    layer.set("strokes", Value::Map(strokes));
    edit.put_node(&node, layer);
    Ok(())
}

/// A stroke that changes the mask of all of an object.
fn mask(edit: &mut Edit, args: &Args, stroke: Stroke) -> Result<()> {
    let (object, shape) = shape_of(edit, args)?;
    let world = edit.world(&object).turn;
    let stroke = Stroke { world, ..stroke };
    let is_needed = stroke.brush != clears().brush || is_masked(&edit.state.scene, &object, &world);
    ensure!(is_needed, "Nothing of {} is masked", edit.label(&object));
    let text = Value::Map(stroke.write()).write_short();
    let id = edit.id()?;
    put_in(edit, [&object, &shape], &id, (&text, &world))
}

enum Goes {
    Moves,
    Turns,
    Sizes,
}

/// Moves, turns or sizes what is not masked.
fn carry(edit: &mut Edit, args: &Args, how: Goes) -> Result<()> {
    let (object, shape) = shape_of(edit, args)?;
    let world = edit.world(&object);
    ensure!(
        is_masked(&edit.state.scene, &object, &world.turn),
        "Nothing of {} is masked. Mask with the Mask brush what is to stay, and the rest can be moved",
        edit.label(&object)
    );
    let (by, own) = (args.three("by"), places::own_axes(edit, &object));
    let axes = places::axes_of(args).unwrap_or(own);
    let about = args.0.get("about").and_then(Value::numbers).unwrap_or(world.at);
    let back = world.back();
    let back = back.ok_or_else(|| anyhow!("{} is flat, so no part of it can go", edit.label(&object)))?;
    let mut carry = Carry {
        pivot: back.point(about),
        shift: [0.0; 3],
        turn: [0.0; 3],
        size: STILL,
        rough: args.is("rough"),
    };
    match how {
        Goes::Moves => carry.shift = way(&axes, by),
        // about one axis it may go round more than once
        Goes::Turns if by.iter().filter(|x| **x != 0.0).count() == 1 => carry.turn = way(&axes, by),
        Goes::Turns => carry.turn = way(&axes, axis_of(&turned(by))),
        Goes::Sizes => {
            ensure!(by.iter().all(|x| *x > 0.0), "A part is sized by more than 0");
            let axes = if args.text("orientation") == "AXES" { axes } else { own };
            carry.size = Carry::sized(&axes, by);
        }
    }
    let text = Value::Map(carry.stroke(&world.turn).write()).write_short();
    let id = match args.text("id") {
        "" => edit.id()?,
        id => id.into(),
    };
    put_in(edit, [&object, &shape], &id, (&text, &world.turn))
}

/// Whether a stroke has masked something since the mask was cleared last.
pub fn is_masked(scene: &Scene, object: &str, world: &Turn) -> bool {
    let node = sculpted_by(scene, object, world).and_then(|node| scene.nodes().get(&node));
    let strokes = node.and_then(|node| node.setting("strokes")?.map());
    let brushes = strokes
        .into_iter()
        .flat_map(Map::iter)
        .filter_map(|(_, text)| Some(read(text.text()?).ok()?.brush));
    let last = brushes.filter(masks).last();
    last.is_some_and(|brush| brush != clears().brush)
}
