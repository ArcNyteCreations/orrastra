// SPDX-License-Identifier: GPL-3.0-or-later
//! The Shape tool in the 3D view: what lights up is what a click picks, by hand and by keys.

mod stage;

use orrastra_core::{BEVEL, SHAPE, State};
use orrastra_scene::Value;
use orrastra_ui::{Event, Rect, Stroke, rect};
use stage::{Camera, Stage};

fn view(s: &Stage) -> Rect {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let is_view = |n: &&(_, orrastra_ui::accesskit::Node)| n.1.label().is_some_and(|l| l.starts_with("3D view"));
    let r = nodes.iter().find(is_view).unwrap().1.bounds().unwrap();
    rect(r.x0 as f32, r.y0 as f32, (r.x1 - r.x0) as f32, (r.y1 - r.y0) as f32)
}

/// Where a point of the scene is in the window.
fn at(s: &mut Stage, p: [f64; 3]) -> [f32; 2] {
    let v = view(s);
    let [x, y, _] = s.window.look().view().camera.place(p);
    [
        v.middle()[0] + x as f32 * v.h / 2.0,
        v.middle()[1] - y as f32 * v.h / 2.0,
    ]
}

/// A cube of 1 m on the ground with a hole of 0.5 m through it from above.
fn plate(s: &mut Stage) {
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    desk.run("add_cylinder", []);
    desk.run("scale", [("by", [0.5, 0.5, 3.0].into())]);
    desk.run("select", [("objects", "Cube".into()), ("how", "more".into())]);
    desk.run("cut", []);
    desk.run("select_none", []);
    s.until(|n| n.picked.is_empty() && n.scene.objects().len() == 1);
}

/// What the bar at the bottom says about the tool.
fn said(s: &Stage) -> String {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let mut all = nodes.iter().filter_map(|n| n.1.label());
    all.find(|l| l.contains("Arrows, Enter")).unwrap_or_default().into()
}

/// Waits for what the bar says about what is lit.
fn lit(s: &mut Stage, word: &str) -> String {
    let began = std::time::Instant::now();
    loop {
        s.step(vec![]);
        let said = said(s);
        if said.starts_with(word) {
            return said;
        }
        assert!(began.elapsed().as_secs() < 30, "it says {said}, not {word}");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn kinds(s: &Stage) -> Vec<&'static str> {
    s.now().parts.iter().map(|p| p.kind()).collect()
}

/// Shows the plate as big as the view, and the mouse is over it.
fn close(s: &mut Stage) {
    s.go(view(s).middle());
    s.key("Home");
    let still = |s: &mut Stage| s.window.look().view().camera;
    let mut was = still(s);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(30));
        s.step(vec![]);
        if std::mem::replace(&mut was, still(s)) == was {
            return;
        }
    }
}

/// A picture for the eye, once all is drawn.
fn photo(s: &mut Stage, camera: &mut Camera, name: &str) {
    if std::env::var_os("ORRASTRA_PICTURES").is_none() {
        return;
    }
    let picture = s.step(vec![]);
    camera.whole(&picture, s.size);
    camera.save(s, name);
}

#[test]
fn what_lights_up_is_what_a_click_picks() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    plate(&mut s);
    close(&mut s);
    let corner = at(&mut s, [0.5, -0.5, 1.0]);
    s.key("Tab");
    assert_eq!(s.window.look().tool, Some(SHAPE));
    s.go(corner);
    lit(
        &mut s,
        "Point on Cube: +X side of Cube, +Z side of Cube, -Y side of Cube",
    );
    s.click(corner);
    s.until(|n| n.parts.len() == 1 && n.picked.len() == 1);
    assert_eq!(kinds(&s), ["point"]);
    // the same place again: the edge behind it
    s.click(corner);
    s.until(|n| n.parts.len() == 1 && n.parts[0].kind() == "edge");
    // the rim of the hole, added
    let rim = at(&mut s, [0.125, 0.0, 1.0]);
    s.go(rim);
    lit(
        &mut s,
        "Edge on Cube: +Z side of Cube, round side of Cylinder, radius 0.125 m",
    );
    s.hold("Shift");
    s.click(rim);
    s.hold("");
    s.until(|n| n.parts.len() == 2);
    // a face
    let side = at(&mut s, [0.5, 0.0, 0.5]);
    s.go(side);
    lit(&mut s, "Face on Cube: +X side of Cube");
    s.hold("Shift");
    s.click(side);
    s.hold("");
    s.until(|n| n.parts.len() == 3);
    let top = at(&mut s, [0.35, -0.35, 1.0]);
    s.go(top);
    lit(&mut s, "Face on Cube: +Z side of Cube");
    photo(&mut s, &mut camera, "shape");
    // the rim alone: the strip has the step that made it
    s.click(rim);
    s.until(|n| n.parts.len() == 1);
    assert!(s.find("Settings of Cylinder").is_some(), "the step that made it");
    photo(&mut s, &mut camera, "edge-and-its-step");
    // beside the shape: first the parts are let go, then the object
    let v = view(&s);
    let ground = [v.x + 60.0, v.bottom() - 60.0];
    s.click(ground);
    s.until(|n| n.parts.is_empty() && n.picked.len() == 1);
    s.click(ground);
    s.until(|n| n.parts.is_empty() && n.picked.is_empty());
}

#[test]
fn the_shape_tool_goes_by_keys_alone() {
    let mut s = Stage::new();
    plate(&mut s);
    close(&mut s);
    // held, it lends the tool
    s.down = vec!["Tab".into()];
    s.key("Tab");
    assert_eq!(s.window.look().tool, Some(SHAPE));
    std::thread::sleep(std::time::Duration::from_millis(350));
    s.down.clear();
    s.step(vec![]);
    assert_eq!(s.window.look().tool, None);
    // tapped, it stays, also when the next picture takes long
    let tab = Stroke {
        key: "Tab".into(),
        ..Stroke::default()
    };
    s.step(vec![Event::Key(tab)]);
    std::thread::sleep(std::time::Duration::from_millis(350));
    s.step(vec![]);
    assert_eq!(s.window.look().tool, Some(SHAPE));
    lit(&mut s, "Face on Cube");
    s.key("2");
    lit(&mut s, "Shape: only edges. Cube ");
    s.key("Right");
    let edge = lit(&mut s, "Edge on Cube");
    s.key("Return");
    s.until(|n| n.parts.len() == 1 && n.parts[0].kind() == "edge");
    s.key("Down");
    let began = std::time::Instant::now();
    while said(&s) == edge {
        assert!(began.elapsed().as_secs() < 5, "it stays at {edge}");
        std::thread::sleep(std::time::Duration::from_millis(2));
        s.step(vec![]);
    }
    s.key("Shift+Return");
    s.until(|n| n.parts.len() == 2);
    s.key("Escape");
    assert_eq!(s.window.look().tool, None);
    assert_eq!(s.now().parts.len(), 2);
}

/// What was dragged can be made exact right after, in the same strip; and the ring gives what lies one way from the mouse.
#[test]
fn the_strip_and_the_ring_do_what_they_show() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    s.step(vec![]);
    let middle = view(&s).middle();
    s.go(middle);
    s.key("Shift+Q");
    s.step(vec![]);
    s.go([middle[0], middle[1] - 60.0]);
    s.press();
    s.release();
    s.until(|n| n.scene.objects().len() == 1 && n.picked.len() == 1);
    s.key("Shift+Q");
    s.step(vec![]);
    photo(&mut s, &mut camera, "ring");
    // below the ring: what was used last
    let below = [s.mouse[0], s.mouse[1] + 96.0 + 44.0];
    s.click(below);
    s.until(|n| n.scene.objects().len() == 2);
    s.go(middle);
    s.key("G");
    s.go([middle[0] + 90.0, middle[1]]);
    s.key("X");
    let strip = "Settings of Move";
    assert!(s.find(strip).is_some(), "it shows while the tool runs");
    photo(&mut s, &mut camera, "strip-while-dragging");
    s.key("Return");
    s.until(|n| n.last.is_some());
    s.step(vec![]);
    assert!(s.find(strip).is_some());
    let place = |n: &orrastra_core::State| {
        n.scene
            .objects()
            .get(&n.picked[0])
            .unwrap()
            .all()
            .get("location")
            .cloned()
    };
    s.click_on("Z");
    s.key("Ctrl+A");
    s.write("2");
    s.key("Return");
    let up = |n: &orrastra_core::State| place(n).and_then(|p| p.list()?[2].number()) == Some(2.5);
    s.until(up);
    photo(&mut s, &mut camera, "strip-after");
    // a place goes slowly under the hand, also in a field as narrow as this
    let left = |n: &orrastra_core::State| place(n).and_then(|p| p.list()?[0].number()).unwrap();
    let before = left(&s.now());
    let x = s.place("X");
    s.go(x);
    s.press();
    s.go([x[0] + 10.0, x[1]]);
    s.go([x[0] + 20.0, x[1]]);
    s.release();
    s.until(|n| left(n) != before);
    let went = left(&s.now()) - before;
    assert!((0.1..0.3).contains(&went), "20 pixels moved it by {went} m");
    s.click_on("Close until something else is done");
    s.step(vec![]);
    assert!(s.find(strip).is_none());
}

/// Also through a camera of the scene, whose lens is another than the view's own, and without perspective.
#[test]
fn it_lights_up_what_is_there_through_a_camera_too() {
    let mut s = Stage::new();
    plate(&mut s);
    let v = view(&s);
    s.go(v.middle());
    s.window.desk().run(
        "create_camera",
        [("object", "Cube".into()), ("shot", "portrait".into())],
    );
    s.until(|n| n.scene.objects().len() == 2);
    let own = s.window.look().view().camera;
    for (key, word) in [("Num 0", "camera"), ("Num 5", "flat")] {
        s.go(v.middle());
        s.key(key);
        for _ in 0..40 {
            s.step(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        s.until(|_| true);
        let now = s.window.look().view().camera;
        assert!(now.spread != own.spread || now.flat, "{word}");
        if s.window.look().tool.is_none() {
            s.key("Tab");
        }
        let edge = at(&mut s, [0.2, -0.5, 1.0]);
        s.go(edge);
        lit(&mut s, "Edge on Cube: +Z side of Cube, -Y side of Cube");
        let front = at(&mut s, [0.1, -0.5, 0.6]);
        s.go(front);
        lit(&mut s, "Face on Cube: -Y side of Cube");
        let mut camera = Camera::new(&s);
        photo(&mut s, &mut camera, word);
    }
}

/// The step that bevels: how many edges it has, and its size.
fn bevels(n: &State) -> Vec<(usize, f64)> {
    let all = n.scene.nodes().iter().filter(|(_, n)| *n.kind == *BEVEL);
    all.map(|(_, n)| {
        let edges = n.setting("edges").and_then(Value::list).map_or(0, <[_]>::len);
        (edges, n.setting("size").and_then(Value::number).unwrap())
    })
    .collect()
}

#[test]
fn a_picked_edge_is_beveled_by_pulling() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    plate(&mut s);
    close(&mut s);
    let edge = at(&mut s, [0.0, -0.5, 1.0]);
    s.key("Tab");
    s.go(edge);
    lit(&mut s, "Edge on Cube: +Z side of Cube, -Y side of Cube");
    s.key("Ctrl+B");
    assert!(bevels(&s.now()).is_empty(), "nothing is picked yet");
    s.click(edge);
    s.until(|n| n.parts.len() == 1);
    // the hand goes away from the edge, and the view is ahead of the scene
    s.key("Ctrl+B");
    let began = std::time::Instant::now();
    let mut by = 40.0;
    loop {
        by = if by == 40.0 { 41.0 } else { 40.0 };
        s.go([edge[0], edge[1] + by]);
        let mut is_ahead = false;
        for _ in 0..8 {
            let picture = s.step(vec![]);
            is_ahead |= picture.shown().unwrap().parts.ahead == Some(s.window.desk().asked());
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        if is_ahead && by == 40.0 {
            break;
        }
        assert!(began.elapsed().as_secs() < 5, "never ahead, {:?}", bevels(&s.now()));
    }
    let [(1, size)] = bevels(&s.now())[..] else {
        panic!("{:?}", bevels(&s.now()))
    };
    assert!((0.02..0.4).contains(&size), "{size}");
    photo(&mut s, &mut camera, "bevel-pulled");
    s.key("F");
    s.until(|n| {
        n.scene
            .nodes()
            .iter()
            .any(|(_, n)| n.setting("style").is_some_and(|v| *v == "flat".into()))
    });
    photo(&mut s, &mut camera, "bevel-flat");
    s.key("F");
    s.write("0.1");
    s.key("Return");
    s.until(|n| bevels(n) == [(1, 0.1)]);
    for _ in 0..40 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    photo(&mut s, &mut camera, "bevel-marked");
    assert!(s.find("Settings of Bevel Edges").is_some(), "the strip has it");
    // the same edge again goes on from there, and given up it stays as it was
    s.key("Ctrl+B");
    s.write("0.2");
    s.until(|n| bevels(n) == [(1, 0.2)]);
    s.key("Escape");
    s.until(|n| bevels(n) == [(1, 0.1)]);
    // a wall of the hole is 0.375 away: more than that is held back, and it says so
    s.key("Ctrl+B");
    s.write("0.6");
    s.key("Return");
    s.until(|n| bevels(n) == [(1, 0.6)]);
    let began = std::time::Instant::now();
    let says = |s: &Stage, what: &str| {
        let all = &s.tree.as_ref().unwrap().nodes;
        all.iter().any(|n| n.1.label().is_some_and(|l| l.contains(what)))
    };
    while !says(&s, "Limited on") {
        s.step(vec![]);
        assert!(began.elapsed().as_secs() < 30, "it says where it is held back");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    photo(&mut s, &mut camera, "bevel-limited");
    // one that a later build wrote in its own way costs no other its bevel, and it says so
    let now = s.now();
    let (step, node) = now.scene.nodes().iter().find(|(_, n)| *n.kind == *BEVEL).unwrap();
    let mut edges = node.setting("edges").and_then(Value::list).unwrap().to_vec();
    edges.push(Value::read(r#"{"kind": "ring"}"#).unwrap());
    let set = [
        ("node", step.as_ref().into()),
        ("param", "edges".into()),
        ("value", Value::List(edges.into())),
    ];
    s.window.desk().run("set_node_param", set);
    s.until(|n| bevels(n) == [(2, 0.6)]);
    while !says(&s, "1 edge without a bevel: it can't be read") {
        s.step(vec![]);
        assert!(began.elapsed().as_secs() < 20, "it says what it can't read");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(says(&s, "Limited on"));
}

#[test]
fn all_edges_of_a_picked_face_are_beveled_at_once() {
    let mut s = Stage::new();
    plate(&mut s);
    close(&mut s);
    let face = at(&mut s, [-0.35, -0.35, 1.0]);
    s.key("Tab");
    s.go(face);
    lit(&mut s, "Face on Cube: +Z side of Cube");
    s.click(face);
    s.until(|n| n.parts.len() == 1);
    s.key("Ctrl+B");
    s.until(|n| n.parts.len() > 1);
    s.step(vec![]);
    s.write("0.12");
    s.key("Return");
    // four sides and the rim of the hole
    s.until(|n| bevels(n) == [(5, 0.12)]);
    // a click on a bevel, beside where the edge was, and Ctrl+B changes all of them
    let round = at(&mut s, [0.0, -0.496, 0.911]);
    s.go(round);
    lit(&mut s, "Face on Cube: round side of Bevel Edges");
    s.click(round);
    s.until(|n| n.parts.len() == 1);
    s.key("Ctrl+B");
    s.write("0.1");
    s.key("Return");
    s.until(|n| bevels(n) == [(5, 0.1)]);
}

/// Drags from one place in the view to another, with a stop on the way.
fn drags(s: &mut Stage, from: [f32; 2], to: [f32; 2]) {
    s.go(from);
    s.press();
    s.go([0, 1].map(|i| 0.5 * (from[i] + to[i])));
    s.go(to);
}

/// What the first node of this type has there.
fn number(s: &mut Stage, kind: &str, setting: &str, i: usize) -> f64 {
    s.until(|_| true);
    let state = s.now();
    let node = state.scene.nodes().iter().find(|(_, n)| *n.kind == *kind).unwrap().1;
    let value = node.setting(setting).cloned();
    match value.as_ref().map(|v| v.list()) {
        Some(Some(all)) => all[i].number().unwrap(),
        Some(None) => value.unwrap().number().unwrap(),
        None => 0.0,
    }
}

/// Pressed on a face, a rim or a corner and dragged, that goes along; it is one step, and given up it never was.
#[test]
fn a_drag_pulls_what_is_lit() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    plate(&mut s);
    close(&mut s);
    s.key("Tab");
    s.until(|_| true);
    let before = s.now().scene.write();
    let size = number(&mut s, "field_box", "size", 2);

    // the top, 0.2 m up
    let (top, higher) = (at(&mut s, [0.35, -0.35, 1.0]), at(&mut s, [0.35, -0.35, 1.2]));
    s.go(top);
    lit(&mut s, "Face on Cube: +Z side of Cube");
    drags(&mut s, top, higher);
    s.until(|n| n.scene.write() != before);
    photo(&mut s, &mut camera, "pull-face");
    s.release();
    let high = number(&mut s, "field_box", "size", 2);
    let up = at(&mut s, [0.35, -0.35, 1.2]);
    assert!(high > 1.15 * size && high < 1.25 * size, "{size} became {high}");
    assert!((number(&mut s, "field_box", "off", 2) - 0.5 * (high - size)).abs() < 1e-6);
    s.key("Ctrl+Z");
    s.until(|n| n.scene.write() == before);

    // given up on the way
    drags(&mut s, top, up);
    s.until(|n| n.scene.write() != before);
    s.key("Escape");
    s.until(|n| n.scene.write() == before);
    s.release();

    // the rim of the hole gets wider, and nothing else changes
    let (rim, wider) = (at(&mut s, [0.125, 0.0, 1.0]), at(&mut s, [0.2, 0.0, 1.0]));
    s.go(rim);
    lit(&mut s, "Edge on Cube: +Z side of Cube, round side of Cylinder");
    let radius = number(&mut s, "field_cylinder", "radius", 0);
    drags(&mut s, rim, wider);
    s.release();
    s.until(|n| n.scene.write() != before);
    let now = number(&mut s, "field_cylinder", "radius", 0);
    assert!(now > 1.5 * radius && now < 1.7 * radius, "{radius} became {now}");
    s.key("Ctrl+Z");
    s.until(|n| n.scene.write() == before);

    // a corner, exact by its key and typed numbers
    let corner = at(&mut s, [0.5, -0.5, 1.0]);
    s.go(corner);
    lit(&mut s, "Point on Cube");
    s.click(corner);
    s.until(|n| n.parts.len() == 1);
    s.key("G");
    s.key("X");
    s.write("0.25");
    s.step(vec![]);
    photo(&mut s, &mut camera, "pull-corner");
    s.key("Return");
    s.until(|n| n.scene.write() != before);
    let wide = number(&mut s, "field_box", "size", 0);
    assert!((wide - 1.25 * size).abs() < 1e-6, "{wide}");
    assert_eq!(number(&mut s, "field_box", "size", 1), size);
    assert_eq!(
        s.now().scene.objects().iter().next().unwrap().1.transform().location[0],
        0.0
    );
}

/// Two picked faces and Ctrl+Shift+B: the bridge is there at once, goes higher with the hand, and a click keeps it as one step.
#[test]
fn two_faces_are_bridged_by_their_key() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    close(&mut s);
    s.key("Tab");
    let before = s.now().scene.write();
    let (top, front) = (at(&mut s, [0.1, 0.1, 1.0]), at(&mut s, [0.1, -0.5, 0.4]));
    s.go(top);
    lit(&mut s, "Face on Cube: +Z side of Cube");
    s.click(top);
    s.until(|n| n.parts.len() == 1);
    s.key("Ctrl+Shift+B");
    assert!(s.says("Pick two flat faces first") && s.now().scene.write() == before);
    s.go(front);
    lit(&mut s, "Face on Cube: -Y side of Cube");
    s.hold("Shift");
    s.click(front);
    s.hold("");
    s.until(|n| n.parts.len() == 2);
    s.key("Ctrl+Shift+B");
    s.until(|n| n.scene.write() != before);
    photo(&mut s, &mut camera, "bridge");
    s.write("0.2");
    photo(&mut s, &mut camera, "bridge-higher");
    s.key("Return");
    let node = |n: &State| {
        n.scene
            .nodes()
            .iter()
            .find(|(_, n)| *n.kind == *"bridge_faces")
            .unwrap()
            .1
            .clone()
    };
    s.until(|n| node(n).setting("height") == Some(&0.2.into()));
}

/// Two faces that no bridge can join yet: the reason in words, and the object stays as it is.
#[test]
fn a_bridge_that_cannot_be_says_why() {
    const WHY: &str = "These two faces are too close to each other, or the outline is too wide";
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    close(&mut s);
    s.key("Tab");
    // so flat that there is no room for a curve from its top to its side
    let cube = s.now().scene.objects().iter().next().unwrap().1.node().unwrap().clone();
    let size = [
        ("node", Value::Text(cube)),
        ("param", "size".into()),
        ("value", [1.0, 1.0, 0.6].into()),
    ];
    let before = s.now().scene.write();
    desk.run("set_node_param", size);
    s.until(|n| n.scene.write() != before);
    let before = s.now().scene.write();
    let (top, front) = (at(&mut s, [0.1, 0.1, 0.8]), at(&mut s, [0.1, -0.5, 0.4]));
    s.go(top);
    lit(&mut s, "Face on Cube: +Z side of Cube");
    s.click(top);
    s.until(|n| n.parts.len() == 1);
    s.go(front);
    lit(&mut s, "Face on Cube: -Y side of Cube");
    s.hold("Shift");
    s.click(front);
    s.hold("");
    s.until(|n| n.parts.len() == 2);
    s.key("Ctrl+Shift+B");
    for _ in 0..1000 {
        if s.says(WHY) {
            break;
        }
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(s.says(WHY));
    assert_eq!(s.now().scene.write(), before);
}

/// E pulls the picked face out into a step of its own and goes on from there, I leaves a rim, and given up nothing is left.
#[test]
fn faces_are_extruded_and_inset_by_their_keys() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    plate(&mut s);
    close(&mut s);
    s.key("Tab");
    let before = s.now().scene.write();
    let (top, higher) = (at(&mut s, [0.35, -0.35, 1.0]), at(&mut s, [0.35, -0.35, 1.3]));
    s.go(top);
    lit(&mut s, "Face on Cube: +Z side of Cube");
    s.click(top);
    s.until(|n| n.parts.len() == 1);
    s.key("E");
    s.go(higher);
    s.until(|n| n.scene.write() != before);
    photo(&mut s, &mut camera, "extrude");
    s.key("Escape");
    s.until(|n| n.scene.write() == before);

    // in, it stops before nothing is left, and says where
    s.key("E");
    s.write("-5");
    for _ in 0..200 {
        if s.says("It stops at") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        s.step(vec![]);
    }
    assert!(s.says("It stops at 0.999 m"));
    s.key("Escape");
    s.until(|n| n.scene.write() == before);

    s.key("E");
    s.write("0.3");
    s.key("Return");
    s.until(|n| n.scene.write() != before);
    assert!((number(&mut s, "extrude_faces", "distance", 0) - 0.3).abs() < 1e-9);
    let first = s.now().scene.write();

    // the new face is picked: a rim around it and around the hole, and the depth by its key in the same go
    // the key has nothing to take before the new face is lit
    let began = std::time::Instant::now();
    while s.find("Settings of Inset Faces").is_none() {
        assert!(began.elapsed().as_secs() < 30);
        s.key("I");
        s.step(vec![]);
    }
    let beside = at(&mut s, [0.42, -0.35, 1.3]);
    let away = at(&mut s, [3.0, -2.0, 1.3]);
    s.go(beside);
    s.until(|n| n.scene.write() != first);
    photo(&mut s, &mut camera, "inset");
    s.key("D");
    s.write("-0.15");
    s.step(vec![]);
    s.key("Return");
    let is_last = |s: &Stage| {
        let now = s.now();
        let mut all = now.scene.nodes().iter().filter(|(_, n)| *n.kind == *"extrude_faces");
        all.any(|(_, n)| n.setting("distance").and_then(|v| v.number()) == Some(-0.15))
    };
    s.until(|_| true);
    for _ in 0..200 {
        if is_last(&s) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        s.step(vec![]);
    }
    assert!(is_last(&s), "the depth is kept");
    photo(&mut s, &mut camera, "inset-deep");
    let rim = s.now().scene.write();

    // far past the stop of the rim the number at the mouse stays there, and a depth right through is not used again
    for (typed, depth) in [("-5", -0.15), ("", -0.01)] {
        s.key("I");
        s.go(beside);
        s.until(|n| n.scene.write() != rim);
        let now = s.now();
        let mut all = now.scene.nodes().iter().filter(|(_, n)| *n.kind == *"extrude_faces");
        let starts = all.any(|(_, n)| n.setting("distance").and_then(|v| v.number()) == Some(depth));
        assert!(starts, "{depth}");
        if typed.is_empty() {
            s.go(away);
            let label = |s: &Stage, start: &str| {
                let all = s.tree.iter().flat_map(|t| &t.nodes).filter_map(|(_, n)| n.label());
                let mut found = all.filter_map(|l| Some(l.split(start).nth(1)?.split(" m").next()?.to_owned()));
                found.next()
            };
            for _ in 0..200 {
                if s.says("The rim stops at") {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                s.step(vec![]);
            }
            let (stop, shown) = (label(&s, "The rim stops at "), label(&s, "Width "));
            let same = stop.iter().zip(&shown).any(|(stop, shown)| shown.starts_with(stop));
            assert!(same, "{stop:?}, but {shown:?} at the mouse");
            s.key("Return");
            let stop: f64 = stop.unwrap().parse().unwrap();
            let is_kept = |n: &orrastra_core::State| {
                let all = n.scene.nodes().iter().filter(|(_, n)| *n.kind == *"extrude_faces");
                let mut wide = all.filter_map(|(_, n)| n.setting("inset")?.number());
                wide.any(|w| (w - stop).abs() < 1e-3)
            };
            s.until(is_kept);
            s.key("Ctrl+Z");
        } else {
            s.key("D");
            s.write(typed);
            s.key("Return");
            s.until(|n| n.scene.write() != rim);
            s.key("Ctrl+Z");
        }
        s.until(|n| n.scene.write() == rim);
    }
    s.key("Ctrl+Z");
    s.until(|n| n.scene.write() == first);
    s.key("Ctrl+Z");
    s.until(|n| n.scene.write() == before);
}

/// The keys that turn objects and take back their size do it with faces: a tilt, and an offset.
#[test]
fn faces_tilt_and_move_by_their_keys() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    plate(&mut s);
    close(&mut s);
    s.key("Tab");
    let before = s.now().scene.write();
    let top = at(&mut s, [0.35, -0.35, 1.0]);
    s.go(top);
    lit(&mut s, "Face on Cube: +Z side of Cube");
    s.click(top);
    s.until(|n| n.parts.len() == 1);
    s.key("R");
    s.step(vec![]);
    assert!(s.says("Y: the other way"));
    let beside = at(&mut s, [0.35, 0.45, 1.3]);
    s.go(beside);
    s.until(|n| n.scene.write() != before);
    s.key("Escape");
    s.until(|n| n.scene.write() == before);

    s.key("R");
    s.write("12");
    s.key("Return");
    s.until(|n| n.scene.write() != before);
    photo(&mut s, &mut camera, "tilt");
    let now = s.now();
    let nodes = now.scene.nodes().iter().filter(|(_, n)| *n.kind == *"move_faces");
    let tilts: Vec<[f64; 2]> = nodes
        .map(|(_, n)| ["tilt_x", "tilt_y"].map(|id| n.setting(id).and_then(|v| v.number()).unwrap_or_default()))
        .collect();
    assert!(tilts == [[12.0, 0.0]] || tilts == [[0.0, 12.0]], "{tilts:?}");

    // the tilted face is picked and goes on
    let first = now.scene.write();
    s.key("Alt+S");
    s.write("0.2");
    s.key("Return");
    s.until(|n| n.scene.write() != first);
    let now = s.now();
    let mut nodes = now.scene.nodes().iter();
    assert!(nodes.any(|(_, n)| n.setting("distance").and_then(|v| v.number()) == Some(0.2)));
    photo(&mut s, &mut camera, "tilt-and-offset");

    // Delete takes away the step that made the picked face, never the object
    s.key("Delete");
    s.until(|n| n.scene.write() == first);
    for _ in 0..2 {
        s.key("Ctrl+Z");
    }
    s.until(|n| n.scene.write() == first);
}

/// G, held or tapped while a corner is pulled, lets it go alone: the box is a free shape then, in the same step. F turns its folds, and
/// Escape gives the box back.
#[test]
fn a_corner_goes_alone_by_its_key() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    plate(&mut s);
    close(&mut s);
    s.key("Tab");
    s.until(|_| true);
    let before = s.now().scene.write();
    let folds = |n: &State| -> Vec<bool> {
        let all = n.scene.nodes().iter().filter_map(|(_, node)| node.setting("cage"));
        all.flat_map(|cage| {
            let (points, faces) = orrastra_nodes::read_cage(cage).unwrap();
            let folds: Vec<bool> = faces.iter().filter_map(|f| f.folds_out(&points)).collect();
            folds
        })
        .collect()
    };
    let corner = at(&mut s, [0.5, -0.5, 1.0]);
    s.go(corner);
    lit(&mut s, "Point on Cube");
    s.click(corner);
    s.until(|n| n.parts.len() == 1);

    // pulled by its key, and alone by the same key once more
    s.key("G");
    s.key("G");
    s.key("Z");
    s.write("0.25");
    s.step(vec![]);
    s.until(|n| !folds(n).is_empty());
    // on a busy machine it may be off the screen again by now
    let told = |s: &Stage| {
        let all = s.window.desk().messages();
        all.iter().any(|m| m.text.contains("is now a free shape"))
    };
    assert!(told(&s));
    assert_eq!(folds(&s.now()), [true]); // the two sides stay flat
    photo(&mut s, &mut camera, "corner-alone");
    // and by the key once more it is a box again, and nothing says otherwise
    s.key("G");
    s.until(|n| folds(n).is_empty());
    assert!(!told(&s));
    s.key("Escape");
    s.until(|n| n.scene.write() == before);

    // turned over before it is let go
    s.key("G");
    s.key("G");
    s.key("F");
    s.key("Z");
    s.write("0.25");
    s.step(vec![]);
    s.key("Return");
    s.until(|n| folds(n) == [false]);
    photo(&mut s, &mut camera, "corner-alone-turned");

    // through the floor: nothing stops it, and a red line shows where it crosses itself
    s.key("G");
    for (to, next) in [("-0.6", "Tab"), ("0.3", "Tab"), ("-1.8", "Return")] {
        s.write(to);
        s.key(next);
    }
    let crosses = |n: &State| {
        let all = n.scene.nodes().iter().filter_map(|(_, node)| node.setting("cage"));
        let all = all.map(|cage| orrastra_nodes::read_cage(cage).unwrap());
        all.map(|(points, faces)| orrastra_field::Cage::new(points, faces).crossings.len())
            .sum::<usize>()
    };
    s.until(|n| crosses(n) > 0);
    photo(&mut s, &mut camera, "corner-crosses");
}

/// E and I on a folded face: it goes out as a whole and stays picked, the rim stops before its lines cross, and the steps stay as they are.
#[test]
fn a_folded_face_is_extruded_and_inset_by_its_keys() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    plate(&mut s);
    close(&mut s);
    s.key("Tab");
    s.until(|_| true);
    let corner = at(&mut s, [0.5, -0.5, 1.0]);
    s.go(corner);
    lit(&mut s, "Point on Cube");
    s.click(corner);
    s.until(|n| n.parts.len() == 1);
    s.key("G");
    s.key("G");
    s.key("Z");
    s.write("0.15");
    s.step(vec![]);
    s.key("Return");
    let points = |n: &State| -> usize {
        let all = n.scene.nodes().iter().filter_map(|(_, node)| node.setting("cage"));
        all.map(|cage| orrastra_nodes::read_cage(cage).unwrap().0.len()).sum()
    };
    s.until(|n| points(n) == 8);
    let before = s.now().scene.write();
    let many = s.now().scene.nodes().iter().count();
    let top = at(&mut s, [-0.35, -0.35, 1.0]);
    s.go(top);
    lit(&mut s, "Face on Cube: +Z side of Free Shape");
    s.click(top);
    s.until(|n| n.parts.len() == 1 && n.parts[0].handle.of.len() == 1);
    s.key("E");
    let higher = at(&mut s, [-0.35, -0.35, 1.3]);
    s.go(higher);
    s.until(|n| points(n) == 12);
    photo(&mut s, &mut camera, "folded-extrude");
    s.key("Escape");
    s.until(|n| n.scene.write() == before);
    s.key("E");
    s.write("0.2");
    s.key("Return");
    s.until(|n| points(n) == 12);

    // the key has nothing to take before the face is lit where it is now
    let began = std::time::Instant::now();
    while s.find("Settings of Inset Faces").is_none() {
        assert!(began.elapsed().as_secs() < 30);
        s.key("I");
        s.step(vec![]);
    }
    s.write("5");
    let began = std::time::Instant::now();
    while !s.says("The rim stops at") {
        assert!(began.elapsed().as_secs() < 30);
        s.step(vec![]);
    }
    s.key("Escape");
    s.until(|n| points(n) == 12);
    s.key("I");
    s.write("0.1");
    s.key("Return");
    s.until(|n| points(n) == 20);
    photo(&mut s, &mut camera, "folded-inset");
    assert_eq!(s.now().scene.nodes().iter().count(), many, "no step came on top");
}

/// Ctrl+R shows the loops across the edge near the pointer, the wheel says how many, a click cuts them, and they slide along the edge
/// with the hand or a number. Right-click leaves them in the middle, Escape takes them away.
#[test]
fn loops_are_cut_and_slide_by_hand() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    plate(&mut s);
    close(&mut s);
    let before = s.now().scene.write();
    // where the new points are along the edge at the top in front
    let cuts = |n: &State| -> Vec<f64> {
        let all = n.scene.nodes().iter().filter_map(|(_, node)| node.setting("cage"));
        let all = all.flat_map(|cage| orrastra_nodes::read_cage(cage).unwrap().0);
        let all = all.filter(|p| p.at[1] < 0.0 && p.at[2] > 0.0 && p.at[0].abs() < 0.499);
        let mut all: Vec<f64> = all.map(|p| (p.at[0] * 1000.0).round() / 1000.0).collect();
        all.sort_by(f64::total_cmp);
        all
    };
    let looks = |s: &mut Stage, word: &str| {
        let began = std::time::Instant::now();
        while !s.says(&format!("{word}   Click: cut here")) {
            s.step(vec![]);
            assert!(began.elapsed().as_secs() < 30, "it never says {word}");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    // a little beside the edge, and not in its middle
    let edge = at(&mut s, [0.2, -0.5, 0.97]);
    s.go(edge);
    s.key("Ctrl+R");
    looks(&mut s, "1 loop");
    photo(&mut s, &mut camera, "loop-cut-seen");
    assert_eq!(s.now().scene.write(), before);
    s.click(edge);
    s.until(|n| cuts(n) == [0.0]);
    let along = at(&mut s, [0.4, -0.5, 0.97]);
    s.go(along);
    s.until(|n| cuts(n).iter().all(|x| (x - 0.2).abs() < 0.03));
    photo(&mut s, &mut camera, "loop-cut-slides");
    s.right_click(along);
    s.until(|n| cuts(n) == [0.0] && n.parts.len() == 4);
    photo(&mut s, &mut camera, "loop-cut");

    // two of them by a number, and 5 cm along by another
    s.key("Ctrl+Z");
    s.until(|n| n.scene.write() == before);
    s.go(edge);
    s.key("Ctrl+R");
    s.key("2");
    looks(&mut s, "2 loops");
    s.click(edge);
    s.until(|n| cuts(n).len() == 2);
    s.write("0.05");
    s.step(vec![]);
    s.key("Return");
    s.until(|n| cuts(n) == [-0.117, 0.217]);

    // and one that is given up
    let cut = s.now().scene.write();
    s.key("Ctrl+R");
    looks(&mut s, "1 loop");
    s.click(edge);
    s.until(|n| n.scene.write() != cut);
    s.key("Escape");
    s.until(|n| n.scene.write() == cut);
}

/// Ctrl+Alt+R shows the ring round the part under the pointer. A click takes hold of it, and the hand or a number sizes, moves and turns it.
/// Near a ring that is there it changes that one, and Delete takes it away.
#[test]
fn a_section_is_added_changed_and_taken_away_by_hand() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    s.window.desk().run("add_cylinder", []);
    s.until(|n| n.picked.len() == 1);
    close(&mut s);
    close(&mut s); // the first can come before the cylinder is seen, and then the view goes on to it
    let sections = |n: &State| -> Vec<orrastra_nodes::AddedSection> {
        let all = n.scene.nodes().iter().filter_map(|(_, node)| node.setting("sections"));
        all.flat_map(|text| orrastra_nodes::read_sections(text.text().unwrap()).unwrap())
            .collect()
    };
    let looks = |s: &mut Stage, word: &str| {
        let began = std::time::Instant::now();
        while !s.says(word) {
            s.step(vec![]);
            assert!(began.elapsed().as_secs() < 30, "it never says {word}");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    let on = at(&mut s, [0.17677669, -0.17677669, 0.6]);
    s.go(on);
    s.key("Ctrl+Alt+R");
    looks(&mut s, "Click: take hold of this ring");
    photo(&mut s, &mut camera, "section-seen");
    s.click(on);
    let out = at(&mut s, [0.35355339, -0.35355339, 0.6]);
    s.go(out);
    s.step(vec![]);
    s.until(|n| sections(n).iter().any(|a| a.section.size[0] > 1.3));
    photo(&mut s, &mut camera, "section-sized");
    s.write("1.5");
    s.step(vec![]);
    s.key("Return");
    s.until(|n| matches!(&sections(n)[..], [a] if a.section.size == [1.5; 2]));
    let height = sections(&s.now())[0].section.at;

    // the same one again, moved aside by 20 cm
    let on = at(&mut s, [0.26516504, -0.26516504, 0.6]);
    s.go(on);
    s.key("Ctrl+Alt+R");
    looks(&mut s, "Delete: take it away");
    s.click(on);
    s.key("G");
    s.write("0.2");
    s.step(vec![]);
    s.key("Return");
    s.until(|n| matches!(&sections(n)[..], [a] if a.section.moved == [0.2, 0.0] && a.section.size == [1.5; 2] && a.section.at == height));
    photo(&mut s, &mut camera, "section-moved");

    let on = at(&mut s, [0.46516504, -0.26516504, 0.6]);
    s.go(on);
    s.key("Ctrl+Alt+R");
    looks(&mut s, "Delete: take it away");
    s.key("Delete");
    s.until(|n| sections(n).is_empty() && !n.picked.is_empty());
    s.key("Escape");
}

/// A second press in the same place means what lies behind only for a click. A drag holds what the first one picked, whether that was
/// long ago or a moment.
#[test]
fn a_drag_holds_what_was_just_clicked() {
    for (add, place, waits) in [
        ("add_cube", [0.5, 0.0, 0.5], true),
        ("add_cube", [0.5, 0.0, 0.5], false),
        ("add_cylinder", [0.1, 0.1, 1.0], true),
        ("add_sphere", [0.35355339, 0.0, 0.85355339], true),
    ] {
        let mut s = Stage::new();
        s.window.desk().run(add, []);
        s.until(|n| n.picked.len() == 1);
        close(&mut s);
        s.key("Tab");
        let before = s.now().scene.write();
        let from = at(&mut s, place);
        s.go(from);
        lit(&mut s, "Face on");
        s.click(from);
        if waits {
            s.until(|n| n.parts.len() == 1);
        }
        drags(&mut s, from, [from[0] + 20.0, from[1] - 40.0]);
        s.release();
        s.until(|n| n.scene.write() != before && n.parts.len() == 1);
    }
}

/// What a person is told while the Shape tool is on, when what they do means something else than they may think.
#[test]
fn the_shape_tool_says_what_stops_it() {
    let mut s = Stage::new();
    let said = |s: &Stage| s.window.desk().notice().map(|n| n.text.to_string()).unwrap_or_default();
    // its keys count as soon as it is on, with the mouse still on its button
    s.step(vec![]);
    s.click_on("Shape Tool   Tab");
    s.key("3");
    assert!(s.window.look().only.is_some(), "{}", said(&s));
    s.key("3");
    assert_eq!(s.window.look().only, None);

    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    desk.run("add_cylinder", []);
    desk.run("move", [("by", [0.0, 2.0, 0.0].into())]);
    s.until(|n| n.scene.objects().len() == 2);
    close(&mut s);
    // a drag on another object than the picked one
    let before = s.now().scene.write();
    let side = at(&mut s, [0.5, 0.0, 0.5]);
    s.go(side);
    lit(&mut s, "Face on Cube");
    let far = [side[0] - 300.0, side[1]];
    drags(&mut s, side, far);
    assert!(said(&s).starts_with("Cylinder is picked"), "{}", said(&s));
    s.key("Escape");
    s.release();
    // once it is clicked the side goes with the hand, as far as it can
    s.click(side);
    s.until(|n| n.parts.len() == 1);
    drags(&mut s, side, far);
    s.until(|n| n.scene.write() != before);
    s.go([side[0] - 600.0, side[1]]);
    s.until(|_| true);
    assert!(said(&s).contains("can't go any further"), "{}", said(&s));
    s.release();
}

/// The corner of a pocket goes along the face the pocket is in, also when the pocket's own wall is seen better than that face: it went
/// up and down then, and nothing changed.
#[test]
fn the_corner_of_a_pocket_goes_along_its_face() {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    desk.run("add_cube", []);
    desk.run("move", [("by", [0.0, 0.0, 0.7].into())]);
    desk.run("scale", [("by", [0.5, 0.5, 1.0].into())]);
    desk.run("select", [("objects", "Cube".into()), ("how", "more".into())]);
    desk.run("cut", []);
    s.until(|n| n.scene.objects().len() == 1);
    close(&mut s);
    s.key("Tab");
    let [_, _, back] = s.window.look().view().camera.axes();
    assert!(back[1].abs() > back[2], "the wall is seen better: {back:?}");
    let before = s.now().scene.clone();
    let corner = at(&mut s, [0.25, -0.25, 1.0]);
    s.go(corner);
    lit(&mut s, "Point on Cube");
    let to = at(&mut s, [0.35, -0.4, 1.0]);
    drags(&mut s, corner, to);
    s.release();
    s.until(|n| n.scene.write() != before.write());
    let now = s.now();
    let changed = now
        .scene
        .nodes()
        .iter()
        .find(|(id, n)| before.nodes().get(id) != Some(n))
        .unwrap()
        .1;
    let size = changed.setting("size").and_then(|v| v.list()).unwrap();
    let size = [0, 1].map(|i| size[i].number().unwrap());
    assert!(
        (size[0] - 0.6).abs() < 0.01 && (size[1] - 0.65).abs() < 0.01,
        "{size:?}"
    );
}

/// What lit up under the mouse was taken for what is picked, though that is another place of the same face. So a key for the picked face
/// said that it was not in the view, for as long as the mouse stayed on it.
#[test]
fn a_key_takes_the_picked_face_wherever_the_mouse_is_on_it() {
    let mut s = Stage::new();
    plate(&mut s);
    close(&mut s);
    s.key("Tab");
    let [lights, clicks] = [[0.35, -0.35, 1.0], [-0.35, -0.35, 1.0]].map(|p| at(&mut s, p));
    s.go(lights);
    lit(&mut s, "Face on Cube: +Z side of Cube");
    s.click(lights);
    s.until(|n| n.parts.len() == 1);
    // from a little farther away all that is lit is made anew
    s.go(clicks);
    lit(&mut s, "Face on Cube: +Z side of Cube");
    s.step(vec![Event::Wheel([0.0, -1.0])]);
    for _ in 0..30 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let began = std::time::Instant::now();
    while s.find("Settings of Extrude Faces").is_none() {
        assert!(began.elapsed().as_secs() < 10);
        s.key("E");
        s.step(vec![]);
    }
}
