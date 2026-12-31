// SPDX-License-Identifier: GPL-3.0-or-later
//! The cutter in the 3D view, by a hand: a press on a face begins an outline, letting go gives the depth to the hand, a click keeps it.

mod stage;

use std::time::{Duration, Instant};

use orrastra_core::Look;
use orrastra_scene::{Node, V3, Value};
use orrastra_ui::{Rect, rect};
use stage::{Camera, Stage};

fn view(s: &Stage) -> Rect {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let is_view = |n: &&(_, orrastra_ui::accesskit::Node)| n.1.label().is_some_and(|l| l.starts_with("3D view"));
    let r = nodes.iter().find(is_view).unwrap().1.bounds().unwrap();
    rect(r.x0 as f32, r.y0 as f32, (r.x1 - r.x0) as f32, (r.y1 - r.y0) as f32)
}

/// Where a point of the scene is in the window.
fn at(s: &mut Stage, p: V3) -> [f32; 2] {
    let v = view(s);
    let [x, y, _] = s.window.look().view().camera.place(p);
    [
        v.middle()[0] + x as f32 * v.h / 2.0,
        v.middle()[1] - y as f32 * v.h / 2.0,
    ]
}

/// A cube of 1 m on the ground, as big as the view, with nothing picked.
fn cube() -> Stage {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    s.go(view(&s).middle());
    s.key("Home");
    let camera = |l: &mut Look| l.view().camera;
    let mut was = camera(s.window.look());
    loop {
        std::thread::sleep(Duration::from_millis(30));
        s.step(vec![]);
        if std::mem::replace(&mut was, camera(s.window.look())) == was {
            return s;
        }
    }
}

fn cuts(s: &Stage) -> Vec<std::sync::Arc<Node>> {
    let now = s.now();
    let all = now.scene.nodes().iter().filter(|(_, n)| *n.kind == *"cut");
    all.map(|(_, n)| n.clone()).collect()
}

#[track_caller]
fn has(node: &Node, name: &str, want: &[f64]) {
    let value = node.setting(name).unwrap();
    let is: Vec<f64> = match value.list() {
        Some(all) => all.iter().filter_map(Value::number).collect(),
        None => vec![value.number().unwrap()],
    };
    let near = is.len() == want.len() && is.iter().zip(want).all(|(a, b)| (a - b).abs() < 6e-3);
    assert!(near, "{name} is {is:?}, not {want:?}");
}

fn photo(s: &mut Stage, camera: &mut Camera, name: &str) {
    if std::env::var_os("ORRASTRA_PICTURES").is_some() {
        let picture = s.step(vec![]);
        camera.whole(&picture, s.size);
        camera.save(s, name);
    }
}

#[test]
fn a_cut_is_drawn_on_a_face_and_stays_changeable() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    let before = s.now().scene.write();
    // the ring of outlines at the pointer
    s.key("K");
    s.click_on("Cut a Box");
    assert_eq!(s.window.look().tool, Some("cut_box"));
    let [from, to] = [[-0.3, -0.35, 1.0], [0.1, -0.05, 1.0]].map(|p| at(&mut s, p));
    s.go(from);
    s.until(|_| true);
    photo(&mut s, &mut camera, "cut-before-the-press");
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    photo(&mut s, &mut camera, "cut-box-drawn");
    // the depth goes with the hand, and the view shows it before the scene has it
    let began = Instant::now();
    let deep = at(&mut s, [0.1, -0.05, 0.9]);
    let mut by = 0.0;
    loop {
        by = if by == 0.0 { 3.0 } else { 0.0 };
        s.go([deep[0], deep[1] + by]);
        let newest = s.window.desk().asked();
        let ahead = (0..8).any(|_| {
            std::thread::sleep(Duration::from_millis(3));
            s.step(vec![]).shown().unwrap().parts.ahead == Some(newest)
        });
        if ahead && by == 0.0 {
            break;
        }
        assert!(began.elapsed().as_secs() < 10, "the view never was ahead");
    }
    // its edge by a key, and back to the depth
    s.key("B");
    s.go([deep[0] + 12.0, deep[1]]);
    s.key("B");
    s.until(|_| true);
    photo(&mut s, &mut camera, "cut-box-depth");
    s.click([deep[0] + 12.0, deep[1]]);
    s.until(|n| n.nodes.len() == 1);
    let all = cuts(&s);
    let [cut] = &all[..] else { panic!("{}", all.len()) };
    has(cut, "size", &[0.4, 0.3]);
    has(cut, "center", &[-0.1, -0.2, 0.5]);
    let depth = cut.setting("depth").unwrap().number().unwrap();
    assert!((0.08..0.2).contains(&depth), "{depth}");
    assert!(cut.setting("bevel").unwrap().number().unwrap() > 0.0);
    // its settings are at hand, and it is one step to undo
    assert!(s.find("Settings of Cut").is_some());
    photo(&mut s, &mut camera, "cut-box-kept");
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().len() == 1);
    assert_eq!(s.now().scene.write(), before);

    // on another side it goes into that one, along its edges
    run(&mut s, "tool_cut_box");
    let [from, to] = [[0.5, -0.2, 0.3], [0.5, 0.2, 0.6]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    photo(&mut s, &mut camera, "cut-side-face");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    let all = cuts(&s);
    has(&all[0], "size", &[0.4, 0.3]);
    has(&all[0], "center", &[0.5, 0.0, -0.05]);
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().len() == 1);

    // a circle, begun and let go of before anyone knew what is there, with a typed depth
    s.window.desk().run("undo", []);
    s.window.desk().run("redo", []);
    s.until(|n| n.scene.nodes().len() == 1);
    run(&mut s, "tool_cut_circle");
    let [from, to] = [[0.0, 0.0, 1.0], [0.2, 0.0, 1.0]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    s.write("250mm");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1 && n.scene.nodes().len() == 2);
    let all = cuts(&s);
    has(&all[0], "size", &[0.4, 0.4]);
    has(&all[0], "depth", &[0.25]);
    assert_eq!(
        all[0].setting("bevel").unwrap().number(),
        Some(0.0),
        "it waits for its key"
    );
}

fn run(s: &mut Stage, id: &str) {
    let orrastra_core::Run::Window(run) = orrastra_core::command(id).unwrap().run else {
        panic!()
    };
    run(s.window.look(), &Default::default());
    s.step(vec![]);
}

#[test]
fn an_outline_by_clicks_and_one_given_up() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    let before = s.now().scene.write();
    run(&mut s, "tool_cut_line");
    let corners = [
        [-0.3, -0.3, 1.0],
        [0.3, -0.3, 1.0],
        [0.3, 0.1, 1.0],
        [0.0, 0.1, 1.0],
        [0.0, 0.3, 1.0],
        [-0.3, 0.3, 1.0],
    ];
    let draw = |s: &mut Stage| {
        for p in corners {
            let p = at(s, p);
            s.go(p);
            s.until(|_| true);
            s.click(p);
        }
    };
    draw(&mut s);
    photo(&mut s, &mut camera, "cut-line-drawn");
    s.key("Escape");
    s.until(|n| n.scene.nodes().len() == 1);
    assert_eq!(s.now().scene.write(), before);
    assert_eq!(
        s.window.look().tool,
        Some("cut_line"),
        "the next one can be drawn at once"
    );
    draw(&mut s);
    s.key("Return");
    let deep = at(&mut s, [-0.3, 0.3, 0.8]);
    s.go(deep);
    s.until(|_| true);
    photo(&mut s, &mut camera, "cut-line-depth");
    s.click(deep);
    s.until(|n| n.nodes.len() == 1);
    let all = cuts(&s);
    let points = all[0].setting("points").unwrap().text().unwrap().to_owned();
    assert_eq!(Value::read(&points).unwrap().list().unwrap().len(), 6);
    // a click on its wall picks it
    run(&mut s, "tool_cut_box");
    s.window.desk().run("select_nodes", []);
    s.until(|n| n.nodes.is_empty());
    let wall = at(&mut s, [-0.3, 0.0, 0.92]);
    s.go(wall);
    s.until(|_| true);
    s.click(wall);
    s.until(|n| n.nodes.len() == 1);
    assert!(s.find("Settings of Cut").is_some());
}
