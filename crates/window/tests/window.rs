// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person does in the window with mouse and keys, and what they get.

mod stage;

use orrastra_core::command;
use orrastra_scene::{Kind, Name, Value, kind};
use orrastra_ui::Event;
use stage::{Camera, Stage};

/// The one node that is picked, and a setting of it.
fn setting(s: &Stage, name: &str) -> Value {
    let now = s.now();
    let node = now.scene.nodes().get(now.picked.last().unwrap()).unwrap();
    node.setting(name).unwrap().clone()
}

#[test]
fn a_tool_is_found_by_name_and_its_settings_are_typed() {
    let mut s = Stage::new();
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
    let picked = s.now().picked[0].clone();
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
        s.until(|n| n.undo.as_deref() == command(id).map(|c| c.name));
        let now = s.now();
        let node = now.scene.nodes().get(&now.picked[0]).unwrap();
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
    s.until(|n| n.undo.as_deref() == Some("Rename"));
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
    let path = std::env::temp_dir().join(format!("orrastra-window-{}.orrun", std::process::id()));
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
    let path = std::env::temp_dir().join(format!("orrastra-typed-{}.orrun", std::process::id()));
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
    s.until(|n| n.undo.as_deref() == Some("Open"));
    assert_eq!(s.now().scene.nodes().len(), 1);
    std::fs::remove_file(path).unwrap();
    s.key("Ctrl+N");
    s.until(|n| n.scene.objects().is_empty());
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
    s.until(|_| true);
    let why = |s: &Stage, card: &str| s.find(card).unwrap().0.description().map(str::to_owned);
    assert_eq!(why(&s, &label(&first)).unwrap(), "Nothing is wired into field");
    assert_eq!(why(&s, &label(&second)).unwrap(), format!("Waits for {first}"));
    let mut camera = Camera::new(&s);
    camera.save(&mut s, "why");
    s.click_on(&format!("Grid {grid}"));
    s.until(|_| true);
    camera.save(&mut s, "facts");
    assert_eq!(why(&s, &format!("Grid {grid}")), None);
}

/// Every part, drawn by the card. Pictures to look at go into the folder that ORRASTRA_PICTURES names.
#[test]
fn everything_is_drawn_also_in_a_tiny_window() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    s.hall();
    s.window.desk().run("select", [("nodes", "box2".into())]);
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
