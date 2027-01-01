// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person does in the window with mouse and keys, and what they get.

#[path = "window/recover.rs"]
mod recover;
mod stage;

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{State, command};
use orrastra_nodes::Time;
use orrastra_scene::{How, Kind, Name, Scene, Value, Wire, kind};
use orrastra_ui::accesskit::{Action, ActionData, ActionRequest, Role, TreeId};
use orrastra_ui::{Button, Event};
use orrastra_view::Parts;
use stage::{Camera, PATIENCE, Stage};

/// The one node that is picked, and a setting of it.
fn setting(s: &Stage, name: &str) -> Value {
    let now = s.now();
    let node = now.scene.nodes().get(now.nodes.last().unwrap()).unwrap();
    node.setting(name).unwrap().clone()
}

#[test]
fn a_tool_is_found_by_name_and_its_settings_are_typed() {
    let mut s = Stage::new();
    s.size = [1440.0, 1000.0];
    s.key("F3");
    s.write("cylin");
    s.key("Return");
    s.until(|n| n.scene.objects().len() == 1);
    s.click_on("Radius");
    s.key("Ctrl+A");
    s.write("3 / 4");
    s.key("Return");
    s.until(|n| n.undo.as_deref() == Some("Set Radius"));
    assert_eq!(setting(&s, "radius"), 0.75.into());
    s.click_on("Radius");
    s.key("Ctrl+A");
    s.write(&("-".repeat(20_000) + "0.75")); // once too deep for the thread
    s.key("Return");
    s.until(|_| true);
    assert_eq!(setting(&s, "radius"), 0.75.into());
    // dragging a number is one step to undo, however many moves it takes
    let (_, r) = s.find("Height").unwrap();
    let was = setting(&s, "height");
    s.go(r.middle());
    s.press();
    for i in 1..20 {
        s.go([r.middle()[0] + i as f32 * 4.0, r.middle()[1]]);
    }
    s.release();
    let picked = s.now().nodes[0].clone();
    s.until(|n| *n.scene.nodes().get(&picked).unwrap().setting("height").unwrap() != was);
    s.key("Ctrl+Z");
    s.until(|n| *n.scene.nodes().get(&picked).unwrap().setting("height").unwrap() == was);
    assert_eq!(setting(&s, "radius"), 0.75.into());
}

/// What the object that is picked shows: the type of the node.
fn shows(s: &Stage) -> String {
    let now = s.now();
    let object = now.scene.objects().get(now.active.as_ref().unwrap()).unwrap();
    now.scene.nodes().get(object.node().unwrap()).unwrap().kind.to_string()
}

/// From the search over the 3D view.
fn searched(s: &mut Stage, text: &str) {
    s.go(s
        .find("3D view, 0 objects")
        .or(s.find("3D view, 1 object"))
        .unwrap()
        .1
        .middle());
    s.key("F3");
    s.write(text);
    s.key("Return");
    s.until(|_| true);
}

/// A bevel that was searched for lay in the node editor, wired to nothing, and no simulation could be made without scripts.
#[test]
fn steps_and_a_simulation_are_built_without_the_node_editor() {
    let mut s = Stage::new();
    s.size = [1440.0, 1000.0];
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    searched(&mut s, "bevel edges");
    assert_eq!(shows(&s), "field_edge_bevel");
    assert_eq!(s.now().scene.wires().count(), 1);

    s.window.desk().run("undo", []);
    s.window.desk().run("undo", []);
    s.until(|n| n.scene.objects().is_empty() && n.scene.nodes().is_empty());
    searched(&mut s, "add grid");
    s.until(|n| n.scene.objects().len() == 1);
    searched(&mut s, "simulation zone");
    s.click_on("simulation");
    s.click_on("Zone");
    s.until(|n| n.scene.wires().count() == 3);
    searched(&mut s, "step particles");
    s.until(|n| n.scene.wires().count() == 4);
    assert_eq!(shows(&s), "sim_end");
}

/// A node added after the one an object shows changed nothing in the view, and nothing said why.
#[test]
fn a_last_node_that_is_not_shown_yet_says_so() {
    let mut s = Stage::new();
    s.size = [1600.0, 1200.0];
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let first = s.now().nodes[0].clone();
    let on = [("type", "field_transform"), ("source", &*first), ("output", "field")];
    s.window
        .desk()
        .run("add_node", on.map(|(name, value)| (name, value.into())));
    s.until(|n| n.scene.wires().count() == 1);
    s.key("Shift+F3");
    s.click_on("Frame All");
    s.until(|_| true);
    Camera::new(&s).save(&mut s, "not-shown-yet");
    s.click_on("Show Transform Shape on Cube");
    s.until(|_| true);
    assert_eq!(shows(&s), "field_transform");
    assert!(s.find("Transform Shape is shown by Cube").is_some());
}

/// An asset of the scene could only be added in the node editor.
#[test]
fn an_asset_is_added_from_the_view() {
    let mut s = Stage::new();
    s.size = [1440.0, 1000.0];
    s.window.desk().run("add_node", [("type", "field_box".into())]);
    s.until(|n| n.scene.nodes().len() == 1);
    let first = s.now().nodes[0].clone();
    let on = [("type", "field_transform"), ("source", &*first), ("output", "field")];
    s.window
        .desk()
        .run("add_node", on.map(|(name, value)| (name, value.into())));
    s.until(|n| n.scene.wires().count() == 1);
    s.window.desk().run("group_nodes", [("nodes", (&*first).into())]);
    s.until(|n| n.scene.groups().count() == 1);
    s.window.desk().run("create_asset", [("name", "Brick".into())]);
    s.until(|n| n.scene.assets().len() == 1);
    let view = s.find("3D view, 0 objects").unwrap().1.middle();
    s.go(view);
    s.key("Shift+A");
    s.write("brick");
    s.key("Return");
    s.until(|n| n.scene.objects().len() == 1);
    assert_eq!(shows(&s), *s.now().scene.assets()[0].kind.id);
}

/// Nothing said that an object is locked but its settings, and Undo was read as usable with nothing to undo.
#[test]
fn a_lock_and_an_empty_undo_are_read_aloud() {
    let mut s = Stage::new();
    s.step(vec![]);
    assert!(s.find("Undo   Ctrl+Z").unwrap().0.is_disabled());
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    assert!(!s.find("Undo   Ctrl+Z").unwrap().0.is_disabled());
    assert!(s.find("Locked location, Cube").is_none());
    let on = Value::List([true, false, false].map(Value::Bool).into());
    let object = Value::Text(s.now().active.clone().unwrap());
    let lock = [("object", object), ("param", "lock_location".into()), ("value", on)];
    s.window.desk().run("set_object_param", lock);
    s.until(|_| true);
    assert!(s.find("Locked location, Cube").is_some());
    Camera::new(&s).save(&mut s, "locked");
}

#[test]
fn every_setting_of_every_shape_is_on_screen_with_its_name() {
    let mut s = Stage::new();
    s.size = [1440.0, 2400.0];
    for id in [
        "add_cube",
        "add_cylinder",
        "add_sphere",
        "add_cone",
        "add_torus",
        "add_capsule",
    ] {
        s.window.desk().run(id, []);
        s.until(|n| n.undo.as_deref() == command(id).map(|c| format!("Add {}", c.name)).as_deref());
        let now = s.now();
        let node = now.scene.nodes().get(&now.nodes[0]).unwrap();
        for setting in &kind(&node.kind).unwrap().settings {
            let names = match setting.kind {
                Kind::Numbers(_) => ["X", "Y", "Z"].map(|a| format!("{} {a}", setting.name)).to_vec(),
                _ => vec![setting.name.to_string()],
            };
            for name in names {
                assert!(s.find(&name).is_some(), "{id}: {name} is not there");
            }
        }
    }
}

#[test]
fn an_input_method_writes_a_name() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| !n.picked.is_empty());
    s.key("F2");
    s.key("Ctrl+A");
    s.step(vec![Event::Compose("はこ".into(), Some((6, 6)))]);
    assert!(
        s.window.ui.asks.typing.is_some(),
        "the list of words has to know its place"
    );
    s.key("Return"); // chooses a word: the form stays
    s.step(vec![Event::Compose(String::new(), None), Event::Text("箱".into())]);
    s.key("Return");
    s.until(|n| n.undo.as_deref() == Some("Rename Cube"));
    s.until(|_| true);
    assert!(s.find("箱").is_some());
}

#[test]
fn a_script_without_end_is_stopped_with_the_button() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.key("Shift+F4");
    s.click_on("Python code");
    s.key("Ctrl+A");
    s.write("while True: pass");
    s.key("Ctrl+Return");
    while s.window.desk().python().running().is_none() {
        s.step(vec![]);
    }
    // work goes on meanwhile
    s.click_on("Sphere");
    s.until(|n| n.scene.objects().len() == 2);
    s.click_on("Stop");
    let began = std::time::Instant::now();
    while s.window.desk().python().running().is_some() {
        s.step(vec![]);
        assert!(began.elapsed().as_secs() < 10);
    }
}

#[test]
fn closing_asks_about_what_is_not_saved() {
    let mut s = Stage::new();
    s.window.close();
    s.step(vec![]);
    assert!(s.window.closed(), "there was nothing to lose");

    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.changed());
    s.window.close();
    s.step(vec![]);
    s.step(vec![]);
    s.key("Escape");
    assert!(!s.window.closed());
    s.window.close();
    s.step(vec![]);
    s.step(vec![]);
    s.click_on("Save");
    let file = s.window.wants_file().expect("it has no file yet");
    let path = std::env::temp_dir().join(format!("orrastra-window-{}.orrastra", std::process::id()));
    s.step(vec![]);
    assert!(!s.window.closed(), "the file dialog is still open");
    s.window.chosen(file, Some(&path));
    s.until(|n| !n.changed());
    assert!(s.window.closed());
    assert_eq!(orrastra_scene::open(&path, |_| Ok(())).unwrap().objects().len(), 1);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn another_scene_takes_no_unsaved_work_away() {
    let mut s = Stage::new();
    s.size = [1440.0, 1000.0];
    s.window.desk().run("add_cylinder", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.key("Ctrl+N");
    s.step(vec![]);
    s.key("Delete"); // not for what lies behind the question
    s.key("Escape");
    s.until(|_| true);
    assert_eq!(s.now().scene.objects().len(), 1);

    // What is still being typed is part of the work, for saving and for closing.
    s.click_on("Radius");
    // a real keyboard tells of Ctrl and Shift going down before the A
    s.key("Ctrl+Control");
    s.key("Ctrl+Shift+Shift");
    s.key("Ctrl+CapsLock");
    s.key("Ctrl+A");
    s.write("0.3");
    s.key("Ctrl+S");
    let path = std::env::temp_dir().join(format!("orrastra-typed-{}.orrastra", std::process::id()));
    let file = s.window.wants_file().expect("it has no file yet");
    s.window.chosen(file, Some(&path));
    s.until(|n| !n.changed());
    let saved = orrastra_scene::open(&path, |_| Ok(())).unwrap();
    let (_, node) = saved.nodes().iter().next().unwrap();
    assert_eq!(*node.setting("radius").unwrap(), 0.3.into());
    s.click_on("Radius");
    s.key("Ctrl+A");
    s.write("0.4");
    s.window.close();
    s.until(|n| n.changed());
    assert!(!s.window.closed(), "the last number is not saved");
    s.key("Escape");

    // A file that is dropped on the window asks too.
    s.window.chosen(orrastra_window::File::Open, Some(&path));
    s.step(vec![]);
    s.step(vec![]);
    s.click_on("Don't Save");
    s.until(|n| n.undo.is_none() && !n.changed());
    assert_eq!(s.now().scene.nodes().len(), 1);

    // A scene of the old app is saved beside itself, so Save asks where.
    let old = path.with_extension("orrun");
    std::fs::rename(&path, &old).unwrap();
    s.window.chosen(orrastra_window::File::Open, Some(&old));
    s.until(|n| n.file.as_ref() == Some(&old));
    s.key("Ctrl+S");
    s.window.wants_file().expect("the old file stays as it is");
    std::fs::remove_file(old).unwrap();
    s.key("Ctrl+N");
    s.until(|n| n.scene.objects().is_empty());
}

/// The active object's setting as numbers.
fn own<const N: usize>(s: &Stage, name: &str) -> [f64; N] {
    let now = s.now();
    let object = now.scene.objects().get(now.active.as_ref().unwrap()).unwrap();
    object.setting(name).unwrap().numbers().unwrap()
}

fn typed(s: &mut Stage, field: &str, text: &str) {
    let steps = s.window.desk().history().done.len();
    s.click_on(field);
    s.key("Ctrl+A");
    s.write(text);
    s.key("Return");
    let desk = s.window.desk().clone();
    s.until(|_| desk.history().done.len() > steps);
}

#[test]
fn an_object_is_placed_by_hand() {
    let mut s = Stage::new();
    s.size = [1440.0, 1900.0];
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    typed(&mut s, "Location X", "1 m + 5 mm + 2,5cm");
    let [x, y, z]: [f64; 3] = own(&s, "location");
    assert!((x - 1.03).abs() < 1e-12 && y == 0.0);
    let ground = z;
    typed(&mut s, "Rotation Z", "720 + 90");
    assert_eq!(own(&s, "rotation"), [0.0, 0.0, 810.0]);
    // a field that is opened and left keeps the number behind the rounded one
    typed(&mut s, "Location Y", "1/3");
    s.click_on("Location Y");
    s.key("Return");
    typed(&mut s, "Origin X", "0.5");
    // the shape stays, its origin moved along the turned axis
    let after: [f64; 3] = own(&s, "location");
    let want = [1.03, 1.0 / 3.0 + 0.5, ground];
    assert!((0..3).all(|i| (after[i] - want[i]).abs() < 1e-11), "{after:?}");

    // Y is held: the mouse only moves the others
    s.click_on("Locks");
    s.click_on("Lock Location Y");
    s.until(|_| true);
    let (_, view) = s.find("3D view, 1 object").unwrap();
    let [mx, my] = view.middle();
    let drag = |s: &mut Stage, key: &str, end: &str| {
        s.go([mx + 60.0, my]);
        s.key(key);
        for i in 1..6 {
            s.go([mx + 60.0 + i as f32 * 20.0, my + i as f32 * 5.0]);
        }
        s.key(end);
        s.until(|_| true);
    };
    let before: [f64; 3] = own(&s, "location");
    drag(&mut s, "G", "Return");
    let moved: [f64; 3] = own(&s, "location");
    assert!(moved[0] != before[0] && moved[1] == before[1] && moved[2] != before[2]);
    s.key("Ctrl+Z");
    s.until(|_| true);
    assert_eq!(own(&s, "location"), before, "a drag is one step");
    for end in ["Escape", "Ctrl+Z"] {
        drag(&mut s, "S", end);
        assert_eq!(own(&s, "scale"), [1.0; 3]);
        assert!(s.now().redo.is_some(), "a drag that was given up takes nothing away");
    }
    drag(&mut s, "S", "Return");
    let scale: [f64; 3] = own(&s, "scale");
    assert!(scale[0] != 1.0 && scale == [scale[0]; 3]);
    assert_eq!(own(&s, "location"), before, "it scales about its origin");

    // the last thing done, with other numbers
    s.key("F3");
    s.write("adjust last");
    s.key("Return");
    s.click_on("X");
    s.key("Ctrl+A");
    s.write("3");
    s.key("Return");
    s.until(|_| true);
    assert_eq!(own(&s, "scale"), [3.0, scale[1], scale[2]]);
    s.key("Escape");

    // a copy follows the mouse at once; without moving it stays where it is
    drag(&mut s, "Shift+D", "Escape");
    assert_eq!(s.now().scene.objects().len(), 2);
    assert_eq!(own(&s, "location"), before);
    s.click_on("Relations");
    typed(&mut s, "Parent", "Cube");
    let now = s.now();
    let child = now.active.clone().unwrap();
    let parent = now.scene.objects().get(&child).unwrap().parent().unwrap();
    assert_eq!(&**now.scene.label(parent), "Cube");
    // steps to go back to
    s.key("Ctrl+Alt+Z");
    s.click_on("Start");
    s.until(|n| n.scene.objects().is_empty());
}

#[test]
fn an_empty_is_clicked_and_picks_go_by_object() {
    let mut s = Stage::new();
    s.window.desk().run("add_empty", []);
    s.window.desk().run("add_cube", []);
    s.window.desk().run("move", [("by", [0.0, 3.0, 0.0].into())]);
    s.window.desk().run("duplicate_linked", []);
    s.window.desk().run("move", [("by", [0.0, 3.0, 0.0].into())]);
    s.until(|n| n.scene.objects().len() == 3 && n.undo.as_deref().is_some_and(|u| u.starts_with("Move")));
    let look = s.window.look().clone();
    let (_, view) = s.find("3D view, 2 objects").unwrap();
    let at = |p: [f64; 3]| {
        let [x, y, _] = look.view().camera.place(p);
        let half = view.h / 2.0;
        [view.middle()[0] + x as f32 * half, view.middle()[1] - y as f32 * half]
    };
    for (spot, label) in [
        ([0.2, 0.0, 0.0], "Empty"),
        ([0.0, 3.0, 0.0], "Cube"),
        ([0.0, 6.0, 0.0], "Cube.001"),
    ] {
        s.click(at(spot));
        s.until(|n| n.picked.len() == 1 && &**n.scene.label(&n.picked[0]) == label);
        // both cubes show the same shape, and only one of them is picked
        assert_eq!(s.now().active.as_ref(), s.now().picked.first());
    }
}

/// A wire is drawn from plug to plug with the mouse, and taken out again.
#[test]
fn wires_are_pulled_by_hand() {
    let mut s = Stage::new();
    for (kind, at) in [("field_box", [0.0, 0.0]), ("field_transform", [150.0, 0.0])] {
        let at = at.map(Value::from).to_vec();
        s.window
            .desk()
            .run("add_node", [("type", kind.into()), ("at", Value::List(at.into()))]);
    }
    s.until(|n| n.scene.nodes().len() == 2);
    s.key("Shift+F3");
    s.until(|_| true);
    s.click_on("Frame All");
    s.until(|_| true);
    let (from, to) = (s.plug(0, true, 0), s.plug(1, false, 0));
    s.go(from);
    s.press();
    s.go([(from[0] + to[0]) / 2.0, from[1] + 30.0]);
    s.go(to);
    s.release();
    s.until(|n| n.scene.wires().count() == 1);
    s.go(to);
    s.press();
    s.go([to[0], to[1] + 200.0]);
    s.release();
    s.until(|n| n.scene.wires().count() == 0);
}

#[test]
fn a_node_says_why_it_has_no_result() {
    let mut s = Stage::new();
    for (i, kind) in ["field_transform", "field_transform", "grid"].into_iter().enumerate() {
        let at = [150.0 * i as f64, 0.0].map(Value::from).to_vec();
        let args = [("type", kind.into()), ("at", Value::List(at.into()))];
        s.window.desk().run("add_node", args);
    }
    s.until(|n| n.scene.nodes().len() == 3);
    let [first, second, grid] = [0, 1, 2].map(|i| s.now().scene.nodes().in_order()[i].0.clone());
    let ends = [
        ("source", &*first),
        ("output", "field"),
        ("target", &*second),
        ("input", "field"),
    ];
    let args = ends.map(|(end, name)| (end, name.into()));
    s.window.desk().run("connect", args);
    s.key("Shift+F3");
    s.until(|n| n.scene.wires().count() == 1);
    s.click_on("Frame All");
    s.click(s.head(1));
    s.until(|n| n.nodes.last() == Some(&second));
    let why = |s: &Stage, card: &Name| s.card(card).0.description().map(str::to_owned);
    assert_eq!(why(&s, &first).unwrap(), "Nothing is wired into field");
    assert_eq!(why(&s, &second).unwrap(), "Waits for Transform Shape");
    let mut camera = Camera::new(&s);
    camera.save(&mut s, "why");
    s.click(s.head(2));
    s.until(|n| n.nodes.last() == Some(&grid));
    camera.save(&mut s, "facts");
    let made = why(&s, &grid).unwrap();
    assert!(made.contains("points"), "its card says what it made: {made}");
}

/// Every part, drawn by the card. Pictures to look at go into the folder that ORRASTRA_PICTURES names.
#[test]
fn everything_is_drawn_also_in_a_tiny_window() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    s.hall();
    s.window.desk().run("select", [("objects", "box2".into())]);
    s.click_on("Shading");
    s.until(|_| true);
    camera.save(&mut s, "shading");
    s.window.look().nodes_seen = Some(orrastra_core::Seen::All);
    s.key("Shift+F4");
    s.key("Shift+F3");
    camera.save(&mut s, "all-nodes");
    s.key("F3");
    camera.save(&mut s, "search");
    s.key("Escape");
    for size in [[700.0, 450.0], [200.0, 1000.0], [3.0, 2.0]] {
        s.size = size;
        camera.save(&mut s, &format!("{}-wide", size[0]));
    }
}

/// While it moves, a view that is slow to draw may be rough. Once it rests it must not stay so.
#[test]
fn a_view_that_rests_is_sharp() {
    let mut s = Stage::new();
    s.hall();
    rests_sharp(s);
    // many copies, of which a view that moves shows fewer and larger ones
    let file = std::env::temp_dir().join(format!("orrastra-crowd-{}.orrastra", std::process::id()));
    std::fs::write(
        &file,
        r#"{"graph": {
            "nodes": {"box": {"type": "box_mesh", "params": {"size": [0.05, 0.05, 0.05]}},
                "places": {"type": "grid", "params": {"size": [30, 30, 0], "rows": 90, "columns": 90}},
                "crowd": {"type": "instance_on_points", "params": {"random_size": 0.5}}},
            "links": [{"from": "places", "out": "geometry", "to": "crowd", "in": "points"},
                {"from": "box", "out": "geometry", "to": "crowd", "in": "things"}],
            "objects": {"crowd": {"node": "crowd"}}}}"#,
    )
    .unwrap();
    let mut s = Stage::new();
    s.window
        .desk()
        .run("load_scene", [("path", file.to_str().unwrap().into())]);
    s.until(|n| n.scene.objects().len() == 1);
    s.window.look().view_mut().camera.distance = 70.0;
    s.until(|_| true);
    std::fs::remove_file(file).unwrap();
    rests_sharp(s);
}

fn rests_sharp(mut s: Stage) {
    s.size = [800.0, 450.0]; // small, as it is drawn many times
    let mut camera = Camera::new(&s);
    let middle = |pixels: Vec<u8>| -> Vec<u8> {
        let row = |y: usize| pixels[(y * 800 + 100) * 4..][..300 * 4].to_vec();
        (150..300).flat_map(row).collect()
    };
    let mut rough = vec![];
    for _ in 0..4 {
        s.window.look().view_mut().camera.distance *= 0.95;
        rough = middle(camera.take(&mut s));
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    // it comes in parts, and then more pictures make its edges smooth
    let picture = s.step(vec![]);
    let rests = middle(camera.whole(&picture, s.size));
    let whole = middle(Camera::new(&s).whole(&picture, s.size));
    assert!(rests == whole, "it stays rough");
    println!("rough on its way: {}", rough != rests);
}

/// Letters, node cards and shapes are only sent to the card when they are new. A new card needs them all again.
#[test]
fn the_picture_is_the_same_on_a_new_card() {
    let mut s = Stage::new();
    s.size = [800.0, 700.0];
    s.hall();
    s.window.show(orrastra_core::Editor::Nodes, true);
    s.until(|_| true);
    let (picture, size) = (s.step(vec![]), s.size);
    let mut camera = Camera::new(&s);
    let before = camera.whole(&picture, size);
    camera.lose(&s, &picture, size);
    camera.lose(&s, &picture, size); // while it still sorts the shapes
    let after = camera.whole(&picture, size);
    let other = before.chunks(4).zip(after.chunks(4)).filter(|(a, b)| a != b).count();
    assert_eq!(other, 0, "so many pixels are not the same");
}

/// Moves the mouse over what has this name, to use keys there.
fn point_at(s: &mut Stage, label: &str) {
    let (_, r) = s.find(label).unwrap_or_else(|| panic!("there is no {label}"));
    s.go(r.middle());
}

/// What a field shows.
fn shown(s: &Stage, label: &str) -> String {
    let (node, _) = s.find(label).unwrap_or_else(|| panic!("there is no {label}"));
    node.value().unwrap_or_default().to_owned()
}

/// Opens the menu of what has this name and takes a line of it.
fn from_menu(s: &mut Stage, label: &str, line: &str) {
    point_at(s, label);
    s.step(vec![Event::Press(Button::Right, 1)]);
    s.step(vec![Event::Release(Button::Right)]);
    s.step(vec![]);
    s.click_on(line);
}

/// What is in the clipboard after this line of a menu.
fn copy_part(s: &mut Stage, part: &str, line: &str) -> String {
    point_at(s, part);
    s.step(vec![Event::Press(Button::Right, 1)]);
    s.step(vec![Event::Release(Button::Right)]);
    s.step(vec![]);
    let (_, line) = s.find(line).unwrap();
    s.go(line.middle());
    s.press();
    s.step(vec![Event::Release(Button::Left)]);
    s.window.ui.asks.copy.take().unwrap()
}

/// Two boxes and a cylinder, all picked; the cylinder is the active one.
fn three() -> Stage {
    let mut s = Stage::new();
    s.size = [1440.0, 2000.0];
    for (i, id) in ["add_cube", "add_cube", "add_cylinder"].into_iter().enumerate() {
        s.window.desk().run(id, []);
        s.window.desk().run("move", [("by", [i as f64, 0.0, 0.0].into())]);
    }
    s.window.desk().run("select_all", []);
    s.until(|n| n.picked.len() == 3);
    s
}

fn all_of(s: &Stage, name: &str) -> Vec<[f64; 3]> {
    let now = s.now();
    let read = |id| {
        now.scene
            .objects()
            .get(id)
            .unwrap()
            .setting(name)
            .unwrap()
            .numbers()
            .unwrap()
    };
    let mut all: Vec<_> = now
        .picked
        .iter()
        .map(|id| (now.scene.label(id).clone(), read(id)))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all.into_iter().map(|a| a.1).collect()
}

#[test]
fn a_number_is_dragged_stepped_copied_and_put_back() {
    let mut s = Stage::new();
    s.size = [1440.0, 1600.0];
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    typed(&mut s, "Location X", "1/3");
    let steps = |s: &Stage| s.window.desk().history().done.len();
    let before = steps(&s);
    // opened and left in every way, the digits behind the rounded ones stay
    for end in ["Return", "Escape", "Tab"] {
        s.click_on("Location X");
        s.key(end);
        s.key("Escape");
    }
    s.click_on("Location X");
    s.click_on("Rotation X");
    s.key("Escape");
    s.until(|_| true);
    assert_eq!(
        (own(&s, "location"), steps(&s)),
        ([1.0 / 3.0, 0.0, own::<3>(&s, "location")[2]], before)
    );

    // what can't be read is kept to be mended, and a click elsewhere leaves the number as it was
    s.click_on("Location X");
    s.key("Ctrl+A");
    s.write("5 kg");
    s.key("Return");
    assert!(s.window.ui.is_typing());
    s.click_on("Rotation X");
    s.key("Escape");
    s.until(|_| true);
    assert_eq!((own::<3>(&s, "location")[0], steps(&s)), (1.0 / 3.0, before));

    // Escape and the right button give a drag up, and letting go then is no click
    let (_, r) = s.find("Location Y").unwrap();
    let drag = |s: &mut Stage, by: f32| {
        s.go(r.middle());
        s.press();
        for i in 1..=10 {
            s.go([r.middle()[0] + by * i as f32 / 10.0, r.middle()[1]]);
        }
    };
    for event in [
        Event::Key(orrastra_ui::Stroke {
            key: "Escape".into(),
            ..Default::default()
        }),
        Event::Press(Button::Right, 1),
    ] {
        drag(&mut s, 50.0);
        s.until(|_| true);
        assert!(own::<3>(&s, "location")[1] > 0.0);
        s.step(vec![event]);
        s.release();
        s.step(vec![Event::Release(Button::Right)]);
        s.until(|_| true);
        assert_eq!((own::<3>(&s, "location")[1], steps(&s)), (0.0, before));
        assert!(!s.window.ui.is_typing() && !s.window.ui.something_open());
    }

    // copied under the mouse with every digit, and pasted
    point_at(&mut s, "Location X");
    s.key("Ctrl+C");
    s.step(vec![Event::Key(orrastra_ui::Stroke {
        key: "C".into(),
        ctrl: true,
        ..Default::default()
    })]);
    let copied = s.window.ui.asks.copy.take().unwrap();
    point_at(&mut s, "Location Y");
    s.key("Ctrl+V");
    s.step(vec![Event::Paste(copied)]);
    s.until(|_| true);
    assert_eq!(own::<3>(&s, "location")[1], 1.0 / 3.0);
    // a row of numbers fills the row
    s.key("Ctrl+V");
    s.step(vec![Event::Paste("(1, 2, 3)".into())]);
    s.until(|_| true);
    assert_eq!(own(&s, "location"), [1.0, 2.0, 3.0]);
    s.key("-");
    s.until(|_| true);
    assert_eq!(own(&s, "location"), [1.0, -2.0, 3.0]);
    s.key("Backspace");
    s.until(|_| true);
    assert_eq!(own(&s, "location"), [1.0, 0.0, 3.0]);

    // steps in quick order are one to undo
    let before = steps(&s);
    s.click_on("Location Y");
    s.key("Escape");
    s.key("Up");
    s.key("Up");
    s.until(|_| true);
    assert_eq!((own(&s, "location"), steps(&s)), ([1.0, 0.02, 3.0], before + 1));
    // the digit at the cursor
    s.click_on("Location Y");
    s.key("Home");
    s.key("Up");
    s.key("Return");
    s.until(|_| true);
    assert_eq!(own(&s, "location"), [1.0, 1.02, 3.0]);
}

#[test]
fn many_picked_objects_change_together() {
    let mut s = three();
    assert_eq!(shown(&s, "Location X"), "differs");
    // looked into and left, every one stays where it was
    let steps = s.window.desk().history().done.len();
    let was = all_of(&s, "location");
    for end in ["Return", "Tab"] {
        s.click_on("Location X");
        s.key(end);
        s.key("Escape");
    }
    s.click_on("Location X");
    s.click_on("Rotation X");
    s.key("Escape");
    s.until(|_| true);
    assert_eq!(
        (all_of(&s, "location"), s.window.desk().history().done.len()),
        (was, steps)
    );
    assert_ne!(shown(&s, "Location Y"), "differs");
    // one that can't be seen changes too, and the panel says so
    s.window.desk().run("toggle_view", [("objects", "Cube".into())]);
    s.until(|_| true);
    assert!(s.find("3 objects change together, 1 hidden").is_some());
    typed(&mut s, "Location Y", "2");
    assert!(all_of(&s, "location").iter().all(|l| l[1] == 2.0));
    typed(&mut s, "Location X", "+=50cm");
    let x = |s: &Stage| all_of(s, "location").iter().map(|l| l[0]).collect::<Vec<_>>();
    assert_eq!(x(&s), [0.5, 1.5, 2.5]);
    // a drag keeps their distances
    let steps = s.window.desk().history().done.len();
    let (_, r) = s.find("Location X").unwrap();
    s.go(r.middle());
    s.press();
    s.go([r.middle()[0] + 20.0, r.middle()[1]]);
    s.go([r.middle()[0] + 30.0, r.middle()[1]]);
    s.release();
    s.until(|_| true);
    let after = x(&s);
    assert!(after[0] > 0.5 && (after[1] - after[0] - 1.0).abs() < 1e-9 && (after[2] - after[1] - 1.0).abs() < 1e-9);
    assert_eq!(s.window.desk().history().done.len(), steps + 1);
    // typed the same for all, they no longer differ
    typed(&mut s, "Location X", "4");
    assert_eq!(x(&s), [4.0; 3]);
    assert_eq!(shown(&s, "Location X"), "4.000 m");

    // a locked setting takes nothing, until it is unlocked
    from_menu(&mut s, "Scale X", "Lock");
    s.until(|_| true);
    s.click_on("Scale X");
    assert!(!s.window.ui.is_typing());
    from_menu(&mut s, "Scale X", "Unlock");
    s.until(|_| true);
    typed(&mut s, "Scale X", "2");
    assert!(all_of(&s, "scale").iter().all(|l| l[0] == 2.0));
    from_menu(&mut s, "Scale X", "Reset X");
    s.until(|_| true);
    assert_eq!(all_of(&s, "scale"), [[1.0; 3]; 3]);
}

#[test]
fn lengths_show_in_the_units_of_the_scene() {
    let mut s = Stage::new();
    s.size = [1440.0, 1600.0];
    s.step(vec![]);
    s.click_on("Separate Units");
    s.until(|n| n.scene.units().separate);
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    typed(&mut s, "Location X", "1m 20cm");
    assert_eq!(own::<3>(&s, "location")[0], 1.2);
    assert_eq!(shown(&s, "Location X"), "1 m 20 cm");
    s.window.desk().run(
        "set_units",
        [("length_unit", "in".into()), ("separate_units", false.into())],
    );
    s.until(|n| &*n.scene.units().length == "in");
    assert_eq!(own::<3>(&s, "location")[0], 1.2, "other units move nothing");
    typed(&mut s, "Location X", "10");
    assert_eq!(own::<3>(&s, "location")[0], 0.254);
    typed(&mut s, "Dimensions Z", "5'6\"");
    let now = s.now();
    let object = now.scene.objects().get(now.active.as_ref().unwrap()).unwrap();
    let size = now.scene.dimensions(object).unwrap();
    assert!((size[2] - 1.6764).abs() < 1e-12, "{size:?}");
}

#[test]
fn a_parent_is_clicked_and_a_color_is_picked() {
    let mut s = Stage::new();
    s.size = [1440.0, 1600.0];
    for id in ["add_cube", "add_sphere"] {
        s.window.desk().run(id, []);
    }
    s.window.desk().run("move", [("by", [0.0, 5.0, 0.0].into())]);
    s.until(|n| n.scene.objects().len() == 2 && n.undo.as_deref().is_some_and(|u| u.starts_with("Move")));
    let sphere = s.now().active.clone().unwrap();
    s.click_on("Relations");
    s.click_on("Pick by Clicking");
    let camera = s.window.look().view().camera;
    let (_, view) = s.find("3D view, 2 objects").unwrap();
    let [x, y, _] = camera.place([0.0, 0.0, 0.5]);
    let half = view.h / 2.0;
    s.click([view.middle()[0] + x as f32 * half, view.middle()[1] - y as f32 * half]);
    s.until(|_| true);
    let now = s.now();
    let parent = now.scene.objects().get(&sphere).unwrap().parent().unwrap();
    assert_eq!(&**now.scene.label(parent), "Cube");
    assert_eq!(now.active.as_ref(), Some(&sphere), "what is picked stays");
    s.click_on("Clear");
    s.until(|_| true);
    assert!(s.now().scene.objects().get(&sphere).unwrap().parent().is_none());

    s.window.desk().run("add_node", [("type", "value_colour".into())]);
    s.until(|n| n.nodes.len() == 1 && n.scene.nodes().len() == 3);
    let name = &kind("value_colour").unwrap().setting("colour").unwrap().name;
    let before = s.window.desk().history().done.len();
    let tree = s.tree.as_ref().unwrap();
    let well = tree.nodes.iter().find(|(_, n)| n.role() == Role::ColorWell).unwrap();
    assert_eq!(well.1.label(), Some(&**name));
    let b = well.1.bounds().unwrap();
    s.click([(b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0]);
    typed(&mut s, "Hex", "#FF0000");
    assert_eq!(setting(&s, "colour"), [1.0, 0.0, 0.0].into());
    let (_, r) = s.find("Green").unwrap();
    s.click(r.middle());
    s.key("Ctrl+A");
    s.write("0.5");
    s.key("Return");
    s.until(|_| true);
    assert_eq!(setting(&s, "colour"), [1.0, 0.5, 0.0].into());
    assert_eq!(
        s.window.desk().history().done.len(),
        before + 1,
        "one visit is one step"
    );
    s.key("Escape");
    s.until(|_| true);
    assert_eq!(
        setting(&s, "colour"),
        kind("value_colour").unwrap().setting("colour").unwrap().default
    );
}

#[test]
fn several_numbers_are_changed_in_one_go() {
    let mut s = Stage::new();
    s.size = [1440.0, 1600.0];
    s.window.desk().run("add_cylinder", []);
    s.until(|n| n.scene.objects().len() == 1);
    let steps = |s: &Stage| s.window.desk().history().done.len();
    let before = steps(&s);
    s.click_on("Close until something else is done"); // the strip shows the same settings
    // down over the next one, let go, and type for both
    let (_, from) = s.find("Radius").unwrap();
    let (_, to) = s.find("Height").unwrap();
    s.go(from.middle());
    s.press();
    s.go([from.middle()[0], from.middle()[1] + 14.0]);
    s.go(to.middle());
    s.release();
    s.key("Ctrl+A");
    s.write("0.4");
    s.key("Return");
    s.until(|_| true);
    assert_eq!([setting(&s, "radius"), setting(&s, "height")], [0.4.into(), 0.4.into()]);
    assert_eq!(steps(&s), before + 1);

    // Tab goes from number to number, each open to be typed in
    s.click_on("Location X");
    for text in ["1", "2", "3"] {
        s.key("Ctrl+A");
        s.write(text);
        s.key("Tab");
    }
    s.key("Escape");
    s.until(|_| true);
    assert_eq!(own(&s, "location"), [1.0, 2.0, 3.0]);
    typed(&mut s, "Rotation Z", "30");

    // a part of the settings goes to another object, mirrored
    let copied = copy_part(&mut s, "Transform", "Copy All of These");
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 2);
    let before = steps(&s);
    from_menu(&mut s, "Transform", "Paste Mirrored");
    s.step(vec![Event::Paste(copied)]);
    s.until(|_| true);
    assert_eq!(own(&s, "location"), [-1.0, 2.0, 3.0]);
    assert_eq!(own(&s, "rotation"), [0.0, 0.0, -30.0]);
    assert_eq!(steps(&s), before + 1);

    // back to the defaults, and still as big as it was made
    from_menu(&mut s, "Transform", "Reset All of These");
    s.until(|_| true);
    assert_eq!(own(&s, "location"), [0.0; 3]);
    assert_eq!(own(&s, "scale"), [1.0; 3]);
}

#[test]
fn a_whole_transform_goes_to_another_object() {
    for mode in ["XYZ", "ZYX", "QUATERNION", "AXIS_ANGLE"] {
        let mut s = Stage::new();
        s.size = [1440.0, 1600.0];
        s.window.desk().run("add_cylinder", []);
        s.window.desk().run("rotate", [("by", [5.0, 0.0, 70.0].into())]);
        s.window.desk().run("scale", [("by", [3.0, 1.0, 1.0].into())]);
        s.window.desk().run("add_cube", []);
        let of = |param: &str, value: Value| [("object", "Cube".into()), ("param", param.into()), ("value", value)];
        s.window.desk().run("rotate", [("by", [10.0, 20.0, 30.0].into())]);
        s.window.desk().run("scale", [("by", [2.0, 2.0, 2.0].into())]);
        s.window
            .desk()
            .run("set_object_param", of("rotation_mode", mode.into()));
        s.window.desk().run("select", [("objects", "Cylinder,Cube".into())]);
        s.until(|n| n.picked.len() == 2);
        from_menu(&mut s, "Transform", "Copy to Selected");
        s.until(|_| true);
        let now = s.now();
        let turns = now
            .scene
            .objects()
            .iter()
            .map(|(id, _)| {
                orrastra_nodes::places(&now.scene, Time::default())
                    .world(id)
                    .unwrap()
                    .turn
            })
            .collect::<Vec<_>>();
        let far = turns[0].iter().flatten().zip(turns[1].iter().flatten());
        assert!(far.into_iter().all(|(a, b)| (a - b).abs() < 1e-9), "{mode}: {turns:?}");
        // as text too, onto one that is written another way
        let copied = copy_part(&mut s, "Transform", "Copy All of These");
        s.window.desk().run("add_cone", []);
        s.until(|n| n.picked.len() == 1);
        let other = if mode == "XYZ" { "QUATERNION" } else { "XYZ" };
        let cone = s.now().active.clone().unwrap();
        let of = [
            ("object", Value::Text(cone.clone())),
            ("param", "rotation_mode".into()),
            ("value", other.into()),
        ];
        s.window.desk().run("set_object_param", of);
        s.until(|_| true);
        from_menu(&mut s, "Transform", "Paste");
        s.step(vec![Event::Paste(copied)]);
        s.until(|_| true);
        let turn = orrastra_nodes::places(&s.now().scene, Time::default())
            .world(&cone)
            .unwrap()
            .turn;
        let far = turns[0].iter().flatten().zip(turn.iter().flatten());
        assert!(far.into_iter().all(|(a, b)| (a - b).abs() < 1e-9), "{mode}: {turn:?}");
        s.window.desk().run("select_all", []);
        s.until(|n| n.picked.len() == 3);
        // and all the way back, whatever way it is written
        from_menu(&mut s, "Transform", "Reset All of These");
        s.until(|_| true);
        let now = s.now();
        for (id, _) in now.scene.objects().iter() {
            let still = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            assert_eq!(
                orrastra_nodes::places(&now.scene, Time::default())
                    .world(id)
                    .unwrap()
                    .turn,
                still,
                "{mode}"
            );
        }
    }
}

/// Each of these gives an object another shape, which is not worked out yet when the scene has changed.
#[test]
fn nothing_blinks_when_objects_change_their_shape() {
    let mut s = Stage::new();
    let tools = [
        ("cube", "make_single_user", "duplicate_linked", 2),
        ("cube", "apply_rotation_scale", "duplicate", 2),
        ("cube", "cut", "duplicate", 1),
        ("cube", "join", "duplicate", 1),
        ("sphere", "apply_rotation_scale", "duplicate", 2), // which gets a mesh by it
    ];
    for (shape, tool, twice, left) in tools {
        // A machine that is busy with something else may take longer than the view holds still. It is so every time only when
        // it is our mistake.
        let tries = [0; 3].map(|_| pictures_after(&mut s, shape, tool, twice));
        assert!(tries.iter().all(|t| t.last().unwrap().0 == left), "{tool}: {tries:?}");
        assert!(tries.iter().any(|t| t.len() <= 2), "{tool}: {tries:?}");
    }
}

/// How many objects the view shows after a tool and how wide they are together, in millimeters, each time that changes.
fn pictures_after(s: &mut Stage, shape: &str, tool: &str, twice: &str) -> Vec<(usize, Option<i64>)> {
    s.window.desk().run("new_scene", []);
    s.until(|n| n.scene.objects().is_empty());
    s.window.desk().run(&format!("add_{shape}"), []);
    s.window.desk().run(twice, []);
    s.window.desk().run("move", [("by", [0.5, 0.0, 0.5].into())]);
    let uneven = if shape == "cube" { 1.5 } else { 0.8 };
    s.window.desk().run("scale", [("by", [1.5, 1.5, uneven].into())]);
    s.window.desk().run("select_all", []);
    s.until(|n| n.picked.len() == 2);
    let before = s.now().version;
    s.window.desk().run(tool, []);
    let (mut seen, mut quiet, began) = (vec![], 0, Instant::now());
    while quiet < 10 {
        let parts = s.step(vec![]).shown().expect("the view shows").parts.clone();
        let wide = Parts::bounds(parts.all.iter()).map(|(low, high)| ((high[0] - low[0]) * 1000.0).round() as i64);
        seen.push((parts.all.len(), wide));
        seen.dedup();
        let is_done = s.window.desk().jobs().now().is_empty() && s.now().version != before;
        quiet = if is_done { quiet + 1 } else { 0 };
        let notice = s.window.desk().notice();
        assert!(began.elapsed() < PATIENCE, "{tool}: {notice:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
    seen
}

#[test]
fn objects_move_by_keys_and_by_each_other() {
    let mut s = Stage::new();
    s.size = [1600.0, 1440.0];
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let first = s.now().active.clone().unwrap();
    let place = |s: &mut Stage, id: &Name| {
        let frame = s.window.look().time.unwrap_or(0.0);
        let scene = s.now().scene.clone();
        let time = Time {
            frame,
            ..Time::first(&scene)
        };
        orrastra_nodes::places(&scene, time).world(id).unwrap().at
    };

    // a key by hand: the mouse over the setting, I, another frame, another number
    let (_, r) = s.find("Location X").unwrap();
    s.go(r.middle());
    s.key("I");
    s.until(|n| n.scene.actions().len() == 1);
    typed_at(&mut s, "Frame", "10");
    typed(&mut s, "Location X", "2");
    assert_eq!(place(&mut s, &first)[0], 2.0, "a keyed number that is typed is a key");
    typed_at(&mut s, "Frame", "5");
    assert!((place(&mut s, &first)[0] - 1.0).abs() < 1e-9);
    assert!(s.find("Key Location").is_some());
    s.go([600.0, 500.0]); // over a number, the arrows change that
    s.key("Up");
    assert_eq!(s.window.look().time, Some(10.0), "the next key");
    assert!(s.find("Delete the key of Location").is_some());
    Camera::new(&s).save(&mut s, "keys");

    // a second one looks at it and keeps its distance
    desk.run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 2);
    let second = s.now().active.clone().unwrap();
    s.click_on("Add Constraint");
    s.click_on("Copy Location");
    s.until(|n| n.undo.as_deref() == Some("Add Constraint"));
    s.click_on("Target");
    s.write("Cube");
    s.key("Return");
    s.until(|n| n.undo.as_deref() == Some("Set Target"));
    assert_eq!(place(&mut s, &second), place(&mut s, &first));
    Camera::new(&s).save(&mut s, "constraint");
    // the row of an object is dropped on it just as well
    let target = |n: &State| {
        let of = n.scene.objects().get(&second).unwrap();
        of.constraints().next().unwrap().target().cloned()
    };
    let field = s.find("Target").unwrap().1;
    s.click([field.right() + 12.0, field.middle()[1]]); // the x beside it
    s.until(|n| target(n).is_none());
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let row = nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Cube") && n.role() == Role::TreeItem);
    let row = row.and_then(|(_, n)| n.bounds()).unwrap();
    s.drag(
        [row.x0 as f32 + 60.0, (row.y0 + row.y1) as f32 / 2.0],
        s.place("Target"),
    );
    s.until(|n| target(n).as_ref() == Some(&first));
    assert_eq!(
        s.now().active.as_ref(),
        Some(&second),
        "what shows its settings stays picked"
    );

    // a view that looks through it goes where it goes
    s.go([600.0, 500.0]);
    s.key("F3");
    s.write("look through");
    s.key("Return");
    s.step(vec![]);
    for frame in ["0", "5"] {
        typed_at(&mut s, "Frame", frame);
        let (eye, at) = (s.window.look().view().camera.eye(), place(&mut s, &second));
        assert!((0..3).all(|i| (eye[i] - at[i]).abs() < 1e-6), "{eye:?} {at:?}");
    }

    // playing goes on by itself, over the end to the start, and stops where it is
    s.key("Space");
    let began = Instant::now();
    let mut seen = vec![];
    while began.elapsed() < Duration::from_millis(600) {
        s.step(vec![]);
        seen.extend(s.window.look().time);
    }
    s.key("Space");
    seen.dedup();
    let stopped = s.window.look().time;
    s.until(|_| true);
    assert!(seen.len() > 3 && s.window.look().time == stopped, "{seen:?}");
    Camera::new(&s).save(&mut s, "time");
}

fn typed_at(s: &mut Stage, field: &str, text: &str) {
    s.click_on(field);
    s.key("Ctrl+A");
    s.write(text);
    s.key("Return");
    s.until(|_| true);
}

/// Typed after a =, what names time or other settings is kept, shown again to be changed, and marked when it can't be used.
#[test]
fn an_expression_is_typed_into_a_number() {
    let mut s = Stage::new();
    s.size = [1440.0, 1600.0];
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let expression = |s: &Stage, channel: &str| {
        let now = s.now();
        let object = now.scene.objects().get(now.active.as_ref().unwrap()).unwrap().clone();
        object
            .all()
            .map("expr")
            .and_then(|e| e.text(channel))
            .map(|t| t.to_string())
    };
    let number = |s: &Stage, field: &str| s.find(field).unwrap().0.numeric_value().unwrap();
    // a sum with units is a number, done at once
    typed(&mut s, "Location Y", "=2 m + 50 cm");
    assert_eq!([expression(&s, "location.y"), None], [None, None]);
    // a link from one number to another, by the menu and the clipboard
    let link = copy_part(&mut s, "Location Y", "Copy Link");
    typed(&mut s, "Location X", &format!("{link} * 2"));
    s.until(|_| true);
    assert_eq!(number(&s, "Location X"), 5.0);
    typed(&mut s, "Location Y", "3");
    s.until(|_| true);
    assert_eq!(number(&s, "Location X"), 6.0);
    // clicked again, it is there to be changed
    let steps = s.window.desk().history().done.len();
    s.click_on("Location X");
    s.key("End");
    s.write(" + 1");
    s.key("Return");
    let desk = s.window.desk().clone();
    s.until(|_| desk.history().done.len() > steps);
    assert_eq!(number(&s, "Location X"), 7.0);
    // what can't be read is not taken
    let was = expression(&s, "location.x");
    s.click_on("Location X");
    s.key("Ctrl+A");
    s.write("=ch(\"Nobody.radius\")");
    s.key("Return");
    s.key("Escape");
    s.until(|_| true);
    assert_eq!(expression(&s, "location.x"), was);
    // one that fails keeps the number that was typed, and the field says so
    typed(&mut s, "Location Z", "4");
    typed(&mut s, "Location Z", "=1 / F");
    s.until(|_| true);
    assert_eq!(number(&s, "Location Z"), 4.0);
    // a number in its place takes it away
    typed(&mut s, "Location X", "1.5");
    assert_eq!(expression(&s, "location.x"), None);
    assert_eq!(own::<3>(&s, "location"), [1.5, 3.0, 4.0]);
    // on the radius of a step, for as long as time goes
    typed(&mut s, "Size X", "=1 + T");
    s.until(|_| true);
    assert_eq!(number(&s, "Size X"), 1.0);
}

/// A cone balances a quarter of the way up, and nothing moves when its origin goes there.
#[test]
fn an_origin_goes_to_the_center_of_mass() {
    let mut s = Stage::new();
    s.window.desk().run("add_cone", []);
    s.until(|n| n.picked.len() == 1);
    let cone = s.now().picked[0].clone();
    let began = Instant::now();
    while s.step(vec![]).shown().is_none_or(|shown| shown.parts.all.is_empty()) {
        assert!(began.elapsed() < PATIENCE, "it doesn't show");
    }
    let place = |s: &Stage| {
        let scene = &s.now().scene;
        orrastra_nodes::places(scene, Time::first(scene)).world(&cone).unwrap()
    };
    let before = place(&s);
    s.window.desk().run("origin_to_volume", []);
    s.until(|n| n.scene.objects().get(&cone).unwrap().transform().origin[2] < -0.1);
    assert!(place(&s).same(&before, 1.0));
}

/// The mesh of such a shape is made after the shape. The next frame must not take its turn, or it would stand still.
#[test]
fn a_shape_drawn_as_a_mesh_changes_while_it_plays() {
    // so many that their meshes take longer than a frame
    let many = 0..4;
    let node = |i| format!(r#""leans{i}": {{"type": "field_stretch", "action": "lean"}}"#);
    let object = |i| format!(r#""leaner{i}": {{"node": "leans{i}", "action": "walk"}}"#);
    let all = |one: &dyn Fn(i32) -> String| many.clone().map(one).collect::<Vec<_>>().join(", ");
    let text = r#"{"format": {"name": "orrastra-scene", "version": 2}, "graph": {
        "nodes": {"box": {"type": "field_box"}, NODES},
        "objects": {OBJECTS},
        "actions": {
            "walk": {"channels": {"location.x": [[0, 0], [240, 1]]}},
            "lean": {"channels": {"shear.x": [[0, 0.1], [240, 1]]}}}}}"#;
    let mut scene = Scene::read(&text.replace("NODES", &all(&node)).replace("OBJECTS", &all(&object))).unwrap();
    for i in many.clone() {
        scene.add_wire(Wire::new("box", "field", &format!("leans{i}"), "field"));
    }
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("leans.orrastra");
    orrastra_scene::save(&scene, &path, How::default()).unwrap();
    let mut s = Stage::new();
    s.window.desk().open_now(&path).unwrap();
    s.until(|n| n.scene.objects().len() == 4);
    s.window.look().plays = true;
    let (began, mut seen) = (Instant::now(), vec![]);
    while seen.len() < 3 {
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "it stands still after {} shapes",
            seen.len()
        );
        let shape = s
            .step(vec![])
            .shown()
            .and_then(|shown| Some(shown.parts.all.first()?.shape.clone()));
        if let Some(shape) = shape.filter(|shape| seen.last().is_none_or(|last| !Arc::ptr_eq(last, shape))) {
            seen.push(shape);
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// It went on from where it would be, had it played so from the start.
#[test]
fn playing_goes_on_from_where_it_is_when_the_pace_changes() {
    let mut s = Stage::new();
    s.until(|_| true);
    for (what, value) in [("end", Value::from(100)), ("fps", 30.0.into()), ("end", 90.into())] {
        s.window.look().plays = true;
        for _ in 0..10 {
            s.step(vec![]);
        }
        s.began -= Duration::from_millis(13_750); // some rounds later
        s.step(vec![]);
        let was = s.window.look().time.unwrap();
        let (version, began) = (s.now().version, Instant::now());
        s.window.desk().run("set_frames", [(what, value)]);
        while s.now().version == version {
            assert!(began.elapsed() < Duration::from_secs(20), "{what} never came");
            s.step(vec![]);
            std::thread::sleep(Duration::from_millis(1));
        }
        s.step(vec![]);
        s.step(vec![]);
        let now = s.window.look().time.unwrap();
        // a slow machine plays on meanwhile, maybe past the end
        let scene = &s.now().scene;
        let ([first, last], most) = (scene.frames(), began.elapsed().as_secs_f64() * 30.0 + 2.0);
        assert!(
            (now - was).rem_euclid(last - first + 1.0) <= most,
            "{what}: from {was} to {now}"
        );
    }
}

/// No hand moves after a screen reader set something, so nothing else would have the view drawn anew.
#[test]
fn a_frame_set_by_a_screen_reader_is_shown() {
    let mut s = Stage::new();
    s.until(|_| true);
    let all = s.tree.iter().flat_map(|tree| &tree.nodes);
    let field = all.filter(|(_, n)| n.label() == Some("Frame") && n.supports_action(Action::SetValue));
    let target_node = field.map(|(id, _)| *id).next().unwrap();
    s.step(vec![Event::Access(ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node,
        data: Some(ActionData::NumericValue(12.0)),
    })]);
    assert_eq!(s.window.look().time, Some(12.0));
    assert_eq!(s.window.ui_of(0).asks.again, Some(0.0));
}

/// The mouse stays on the number while it is typed in: a letter that is a shortcut there is a letter all the same.
#[test]
fn letters_go_to_the_field_that_is_typed_in() {
    let mut s = Stage::new();
    s.size = [1440.0, 1600.0];
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.click_on("Location Y");
    s.key("Ctrl+A");
    s.write("=s");
    s.key("I");
    s.write("n(1)");
    assert_eq!(shown(&s, "Location Y"), "=sin(1)");
    s.until(|_| true);
    assert_eq!(s.now().scene.actions().iter().count(), 0, "no key was set");
}

/// A key from the menu of a setting, and the line of a script that gives it the same again.
#[test]
fn the_menu_of_a_setting_sets_a_key_and_gives_a_script() {
    let mut s = Stage::new();
    s.size = [1440.0, 1600.0];
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    typed(&mut s, "Location Y", "3");
    s.right_click(s.place("Location Y"));
    s.click_on("Set Key Here");
    s.until(|n| n.scene.actions().iter().count() == 1);
    s.right_click(s.place("Location Y"));
    s.click_on("Delete Key Here");
    s.until(|n| n.scene.actions().iter().count() == 0);
    let line = copy_part(&mut s, "Location Y", "Copy as Script");
    typed(&mut s, "Location Y", "7");
    s.window.desk().run("run_script", [("code", line.as_str().into())]);
    s.until(|n| {
        let object = n.scene.objects().get(n.active.as_ref().unwrap()).unwrap();
        object.setting("location").unwrap().numbers::<3>().unwrap()[1] == 3.0
    });
    s.right_click(s.place("Location Y"));
    s.click_on("Help on This");
    s.step(vec![]);
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let help: Vec<_> = nodes
        .iter()
        .filter_map(|(_, n)| n.label()?.strip_prefix("Help: "))
        .collect();
    assert_eq!(help, ["Location"]);
}

/// A material is made, set, shared and taken away with the hands, and the weight that shows goes along.
#[test]
fn a_material_is_given_and_weighed_by_hand() {
    let mut s = Stage::new();
    s.size = [1440.0, 2300.0];
    let materials = |s: &Stage| s.now().scene.materials().len();
    let says = |s: &Stage, what: &str| {
        let mut all = s.tree.iter().flat_map(|t| &t.nodes);
        all.any(|(_, n)| n.label().or(n.value()).is_some_and(|l| l.contains(what)))
    };
    for _ in 0..2 {
        s.window.desk().run("add_cube", []);
    }
    s.until(|n| n.scene.objects().len() == 2);
    picture(&mut s, "material-none");
    assert!(says(&s, "Weighs 1,050 kg"), "plastic, while it has none");
    s.click_on("New Material");
    s.until(|n| n.scene.materials().len() == 1);
    assert!(says(&s, "Weighs 7,850 kg"));
    typed(&mut s, "Density", "1000");
    s.until(|_| true);
    picture(&mut s, "material-own");
    assert!(says(&s, "Weighs 1,000 kg"));
    typed(&mut s, "Roughness", "0.75");
    s.until(|n| n.undo.as_deref() == Some("Set Roughness"));
    let number = |s: &Stage| {
        let now = s.now();
        let (_, material) = now.scene.materials().iter().next().unwrap();
        material.setting("principled.roughness").cloned()
    };
    assert_eq!(number(&s), Some(0.75.into()));

    // a node says how it looks from here on, and its settings stand where those of the material did
    s.click_on("No node");
    s.click_on("New Principled BSDF");
    s.until(|n| n.scene.nodes().len() == 3);
    picture(&mut s, "material-node");
    typed(&mut s, "Metallic", "0.25");
    s.until(|n| n.undo.as_deref() == Some("Set Metallic"));
    let of_node = |s: &Stage| {
        let now = s.now();
        let node = now
            .scene
            .nodes()
            .iter()
            .find(|(_, n)| *n.kind == *"look_surface")
            .unwrap()
            .1;
        ["roughness", "metallic"].map(|id| node.setting(id).cloned())
    };
    assert_eq!(of_node(&s), [Some(0.75.into()), Some(0.25.into())]);

    // the other cube gets it too, then one of its own
    s.window.desk().run("select_all", []);
    s.until(|n| n.picked.len() == 2);
    picture(&mut s, "material-two");
    s.click_on("More for this material");
    s.click_on("Give It to Selected");
    s.until(|n| n.scene.objects().iter().all(|(_, o)| o.material().is_some()));
    assert_eq!(materials(&s), 1);
    picture(&mut s, "material-shared");
    s.click_on("More for this material");
    s.click_on("Remove");
    s.until(|n| n.scene.materials().is_empty());
    assert!(s.now().scene.objects().iter().all(|(_, o)| o.material().is_none()));
    s.key("Ctrl+Z");
    s.until(|n| n.scene.materials().len() == 1 && n.scene.objects().iter().all(|(_, o)| o.material().is_some()));
}

fn picture(s: &mut Stage, name: &str) {
    if std::env::var_os("ORRASTRA_PICTURES").is_some() {
        stage::Camera::new(s).save(s, name);
    }
}
