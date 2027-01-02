// SPDX-License-Identifier: GPL-3.0-or-later
//! Glowing screens that stand in the scene, with what is written on them.

use std::sync::LazyLock;

use anyhow::{Result, ensure};
use orrastra_scene::{Name, Object, Value};

use super::nodes::STEP;
use super::{Args, Command, Run, maybe, new, one_of, plain, text};
use crate::Edit;

/// The ready ones: of each its parts, by type and settings, with those that stand in them.
static READY: LazyLock<Vec<Ready>> = LazyLock::new(|| {
    let all = Value::read(include_str!("windows.json")).expect("it comes with the app");
    let ready = |one: &Value| {
        let one = one.map()?;
        Some(Ready {
            id: one.text("id")?.clone(),
            label: one.text("label")?.clone(),
            title: one.text("title")?.clone(),
            width: one.get("width")?.number()?,
            look: one.text("look")?.clone(),
            items: one.get("items")?.clone(),
        })
    };
    let all = all.list().expect("a list").iter();
    all.map(|one| ready(one).expect("each says all of it")).collect()
});

struct Ready {
    id: Name,
    label: Name,
    title: Name,
    width: f64,
    look: Name,
    items: Value,
}

/// The looks of the node, each with the scan lines and the flicker that go with it.
const LOOKS: [(&str, f64, f64); 6] = [
    ("modern", 0.0, 0.0),
    ("system", 0.0, 0.0),
    ("fantasy", 0.0, 0.0),
    ("sci-fi", 0.35, 0.04),
    ("amber", 0.1, 0.0),
    ("warning", 0.2, 0.1),
];

/// The layers of a window from back to front, how bright each is beside the frame, and how much it hides.
const LAYERS: [(&str, f64, f64); 5] = [
    ("panel", 0.35, 0.8),
    ("glow", 0.3, 0.0),
    ("frame", 1.0, 0.9),
    ("bars", 0.8, 0.95),
    ("text", 1.0, 1.0),
];

/// How bright the frame is at first.
const BRIGHT: f64 = 3.0;

/// From one card to the one under it.
const ROW: f64 = 62.0;

pub(super) fn list() -> Vec<Command> {
    let kinds: Vec<&str> = READY.iter().map(|r| &*r.id).collect();
    let looks: Vec<&str> = ["usual"].into_iter().chain(LOOKS.map(|l| l.0)).collect();
    let own = vec![
        one_of("kind", "Type", "What is in it at first", &kinds),
        one_of("look", "Look", "Colors, fonts and shapes that go together", &looks),
        maybe(text("title", "Title", "Empty: the usual one")),
        new(),
    ];
    vec![Command {
        words: "screen display hologram hud interface monitor panel text graph status",
        inputs: [own, super::planes::standing()].concat(),
        ..plain(
            "create_window",
            "Glowing Window",
            ("Add", 3),
            "Add a screen of light with text, bars and graphs. Its parts are nodes: wire more of them into Items",
            Run::Change(create),
        )
    }]
}

fn create(edit: &mut Edit, args: &Args) -> Result<()> {
    let ready = READY.iter().find(|r| *r.id == *args.text("kind")).unwrap_or(&READY[0]);
    let look = LOOKS.iter().find(|l| l.0 == args.text("look"));
    let look = look
        .or_else(|| LOOKS.iter().find(|l| l.0 == &*ready.look))
        .unwrap_or(&LOOKS[0]);
    let title = match args.text("title") {
        "" => &*ready.title,
        title => title,
    };
    let object = edit.id()?;
    let below = edit.state.scene.nodes().len() as f64 * ROW; // a free spot in the node editor, without looking at all
    let window = edit.add_node("window", [0.0, below])?;
    for (id, value) in [
        ("title", title.into()),
        ("look", look.0.into()),
        ("width", ready.width.into()),
        ("scan_lines", look.1.into()),
        ("flicker", look.2.into()),
    ] {
        edit.set(&window, id, value)?;
    }
    fill(edit, &window, &ready.items, [-STEP, below])?;
    let all = edit.add_node("merge_geometry", [3.0 * STEP, below])?;
    let mut lights = vec![];
    for (i, (layer, bright, hides)) in LAYERS.into_iter().enumerate() {
        let y = below + 2.0 * ROW * i as f64;
        let light = edit.add_node("energy_surface", [STEP, y])?;
        for (id, value) in [
            ("colour", [1.0; 3].into()),
            ("colour2", [1.0; 3].into()),
            ("pattern", "even".into()),
            ("rim", 0.0.into()),
            ("brightness", (BRIGHT * bright).into()),
            ("opacity", hides.into()),
            ("tinted", true.into()),
        ] {
            edit.set(&light, id, value)?;
        }
        let out = edit.add_node("look_output", [2.0 * STEP, y])?;
        edit.connect(&window, layer, &out, "geometry")?;
        edit.connect(&light, "shader", &out, "shader")?;
        edit.connect(&out, "geometry", &all, "geometry")?;
        lights.push((layer, light, bright));
    }
    edit.connect(&window, "shapes", &all, "geometry")?;
    // one number makes all of it brighter
    let frame = lights.iter().find(|l| l.0 == "frame").expect("it is a layer").1.clone();
    for (_, light, bright) in lights.iter().filter(|l| l.1 != frame) {
        let follows = format!("ch(\"{frame}.brightness\") * {bright}");
        super::expressions::put(edit, true, light, "brightness", &follows)?;
    }
    let label = match &*ready.id {
        "empty" => "Window",
        _ => &*ready.label,
    };
    let mut record = Object::new(&edit.state.scene.free_label(label), Some(&all));
    super::planes::stand_new(&edit.state.scene, &mut record, 0.0, args);
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    edit.state.nodes = [window].into();
    Ok(())
}

/// Adds these parts to the left of what they stand in. Gives the height that is free under them.
fn fill(edit: &mut Edit, into: &Name, items: &Value, [x, mut y]: [f64; 2]) -> Result<f64> {
    for item in items.list().into_iter().flatten() {
        let item = item.list().unwrap_or_default();
        ensure!(item.len() > 1, "A part says its type and its settings");
        let id = edit.add_node(item[0].text().map_or("", |t| t), [x, y])?;
        for (setting, value) in item[1].map().into_iter().flat_map(|all| all.iter()) {
            edit.set(&id, setting, value.clone())?;
        }
        edit.connect(&id, "geometry", into, "items")?;
        y += 2.0 * ROW;
        if let Some(own) = item.get(2) {
            y = f64::max(y, fill(edit, &id, own, [x - STEP, y - 2.0 * ROW])?);
        }
    }
    Ok(y)
}
