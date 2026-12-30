// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person does in the window with mouse and keys, and what they get.

mod stage;

use std::time::{Duration, Instant};

use orrastra_core::command;
use orrastra_nodes::Time;
use orrastra_scene::{Kind, Name, Value, kind};
use orrastra_ui::Event;
use orrastra_view::Parts;
use stage::{Camera, Stage};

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
    s.until(|n| n.undo.as_deref() == Some("Set a Setting"));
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
    while !s.window.desk().python().running() {
        s.step(vec![]);
    }
    // work goes on meanwhile
    s.click_on("Sphere");
    s.until(|n| n.scene.objects().len() == 2);
    s.click_on("Stop");
    let began = std::time::Instant::now();
    while s.window.desk().python().running() {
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
    assert_eq!(orrastra_scene::open(&path).unwrap().objects().len(), 1);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn another_scene_takes_no_unsaved_work_away() {
    let mut s = Stage::new();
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
    s.key("Ctrl+A");
    s.write("0.3");
    s.key("Ctrl+S");
    let path = std::env::temp_dir().join(format!("orrastra-typed-{}.orrastra", std::process::id()));
    let file = s.window.wants_file().expect("it has no file yet");
    s.window.chosen(file, Some(&path));
    s.until(|n| !n.changed());
    let saved = orrastra_scene::open(&path).unwrap();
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
    s.size = [1440.0, 1600.0];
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
    let (_, view) = s.find("3D view, 1 objects").unwrap();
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
    s.click_on("Done");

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
        let [x, y, _] = look.camera.place(p);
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
    let reading = s.window.desk().reading();
    let names: Vec<_> = reading
        .cards
        .iter()
        .map(|c| format!("{} {}", c.title, c.name))
        .collect();
    let plug = |s: &Stage, card: usize, output| {
        let r = s.find(&names[card]).expect("cards are read aloud").1;
        let [x, y] = reading.cards[card].plug(output, 0);
        let zoom = r.w / orrastra_core::CARD_WIDTH;
        [r.x + x * zoom, r.y + y * zoom]
    };
    let (from, to) = (plug(&s, 0, true), plug(&s, 1, false));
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
    let reading = s.window.desk().reading();
    let [first, second, grid] = [0, 1, 2].map(|i| reading.cards[i].name.clone());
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
    let label = |name: &Name| format!("Transform Shape {name}");
    s.click_on(&label(&second));
    s.until(|n| n.nodes.last() == Some(&second));
    let why = |s: &Stage, card: &str| s.find(card).unwrap().0.description().map(str::to_owned);
    assert_eq!(why(&s, &label(&first)).unwrap(), "Nothing is wired into field");
    assert_eq!(why(&s, &label(&second)).unwrap(), "Waits for Transform Shape");
    let mut camera = Camera::new(&s);
    camera.save(&mut s, "why");
    s.click_on(&format!("Grid {grid}"));
    s.until(|n| n.nodes.last() == Some(&grid));
    camera.save(&mut s, "facts");
    assert_eq!(why(&s, &format!("Grid {grid}")), None);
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
    let mut camera = Camera::new(&s);
    s.hall();
    let middle = |pixels: Vec<u8>| -> Vec<u8> {
        let row = |y: usize| pixels[(y * 1440 + 500) * 4..][..400 * 4].to_vec();
        (300..600).flat_map(row).collect()
    };
    let mut rough = vec![];
    for _ in 0..4 {
        s.window.look().camera.distance *= 0.95;
        rough = middle(camera.take(&mut s));
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    // it may come in parts, 32 at most
    let rests = (0..33).map(|_| middle(camera.take(&mut s))).last().unwrap();
    assert!(rests == middle(Camera::new(&s).take(&mut s)), "it stays rough");
    println!("rough on its way: {}", rough != rests);
}

/// Letters, node cards and shapes are only sent to the card when they are new. A new card needs them all again.
#[test]
fn the_picture_is_the_same_on_a_new_card() {
    let mut s = Stage::new();
    s.hall();
    s.window.look().panel = Some(orrastra_core::Panel::Nodes);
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

/// Each of these gives an object another shape, which is not worked out yet when the scene has changed.
#[test]
fn nothing_blinks_when_objects_change_their_shape() {
    let mut s = Stage::new();
    let tools = [
        ("make_single_user", "duplicate_linked", 2),
        ("apply_rotation_scale", "duplicate", 2),
        ("cut", "duplicate", 1),
        ("join", "duplicate", 1),
    ];
    for (tool, twice, left) in tools {
        // A machine that is busy with something else may take longer than the view holds still. It is so every time only when
        // it is our mistake.
        let tries = [0; 3].map(|_| pictures_after(&mut s, tool, twice));
        assert!(tries.iter().all(|t| t.last().unwrap().0 == left), "{tool}: {tries:?}");
        assert!(tries.iter().any(|t| t.len() <= 2), "{tool}: {tries:?}");
    }
}

/// How many objects the view shows after a tool and how wide they are together, in millimeters, each time that changes.
fn pictures_after(s: &mut Stage, tool: &str, twice: &str) -> Vec<(usize, Option<i64>)> {
    s.window.desk().run("new_scene", []);
    s.until(|n| n.scene.objects().is_empty());
    s.window.desk().run("add_cube", []);
    s.window.desk().run(twice, []);
    s.window.desk().run("move", [("by", [0.5, 0.0, 0.5].into())]);
    s.window.desk().run("scale", [("by", [1.5, 1.5, 1.5].into())]);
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
        assert!(began.elapsed() < Duration::from_secs(30), "{tool}: {notice:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
    seen
}

#[test]
fn objects_move_by_keys_and_by_each_other() {
    let mut s = Stage::new();
    s.size = [1600.0, 1100.0];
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
    typed(&mut s, "Target", "Cube");
    assert_eq!(place(&mut s, &second), place(&mut s, &first));
    Camera::new(&s).save(&mut s, "constraint");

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
