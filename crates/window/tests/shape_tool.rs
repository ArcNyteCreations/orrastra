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
    lit(&mut s, "Cube ");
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
    while !says(&s, "Limited to") {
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
    assert!(says(&s, "Limited to"));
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
