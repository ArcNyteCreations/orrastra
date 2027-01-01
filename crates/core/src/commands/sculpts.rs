// SPDX-License-Identifier: GPL-3.0-or-later
//! Sculpting: the tool, which brush it holds, and a stroke as a command.

use anyhow::{Result, anyhow, ensure};
use orrastra_scene::{Map, Name, Node, Scene, Turn, Value, lengths};
use orrastra_strokes::Stroke;

use super::nodes::STEP;
use super::steps::{put_on, shape_of};
use super::{Args, Command, Run, Where, maybe, new, one_of, plain, text};
use crate::Edit;
use crate::tools::SCULPT;

pub(super) fn list() -> Vec<Command> {
    let mirrors: [(&str, &str, Run); 3] = [
        (
            "sculpt_mirror_x",
            "Mirror Sculpting Across X",
            Run::Window(|l, _| l.sculpts.mirror[0] ^= true),
        ),
        (
            "sculpt_mirror_y",
            "Mirror Sculpting Across Y",
            Run::Window(|l, _| l.sculpts.mirror[1] ^= true),
        ),
        (
            "sculpt_mirror_z",
            "Mirror Sculpting Across Z",
            Run::Window(|l, _| l.sculpts.mirror[2] ^= true),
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
    let names: Vec<&str> = orrastra_sculpt::brushes().iter().filter_map(name_of).collect();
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
    let mut all = vec![tool, off];
    all.extend(mirrors);
    all.extend([brush, stroke]);
    all
}

fn name_of(brush: &'static orrastra_strokes::Brush) -> Option<&'static str> {
    // a brush of ours has its own name, which lives as long as the program
    static NAMES: std::sync::LazyLock<Vec<Name>> = std::sync::LazyLock::new(|| {
        let all = orrastra_sculpt::brushes().iter();
        all.filter_map(|b| Some(b.get("name").text()?.into())).collect()
    });
    let name = brush.get("name");
    NAMES.iter().find(|n| Some(&***n) == name.text()).map(|n| &**n)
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

fn read(text: &str) -> Result<Stroke> {
    let all = Value::read(text).ok();
    let all = all.as_ref().and_then(Value::map);
    Stroke::read(all.ok_or_else(|| anyhow!("This is no stroke"))?)
}

fn lay(edit: &mut Edit, args: &Args) -> Result<()> {
    let (object, shape) = shape_of(edit, args)?;
    let text = args.text("stroke");
    let stroke = read(text)?;
    ensure!(!stroke.points.is_empty(), "This stroke comes by nowhere");
    let node = match sculpted_by(&edit.state.scene, &object, &stroke.world) {
        Some(node) => node,
        None => {
            let [x, y] = edit.place(&shape);
            let node = edit.add_node("sculpt_layer", [x + STEP, y])?;
            put_on(edit, &object, &node, &node)?;
            edit.state.nodes = [node.clone()].into();
            node
        }
    };
    let id = match args.text("id") {
        "" => edit.id()?,
        id => id.into(),
    };
    let mut layer: Node = edit.node(&node)?;
    let mut strokes = layer
        .setting("strokes")
        .and_then(Value::map)
        .cloned()
        .unwrap_or_default();
    strokes.set(&id, text.into());
    layer.set("strokes", Value::Map(strokes));
    edit.put_node(&node, layer);
    Ok(())
}
