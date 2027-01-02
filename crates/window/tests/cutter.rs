// SPDX-License-Identifier: GPL-3.0-or-later
//! The cutter in the 3D view, by a hand: a press on a face begins an outline, letting go gives the depth to the hand, a click keeps it.

mod stage;

use std::time::{Duration, Instant};

use orrastra_core::{Desk, Folders, Look, Preferences, Start};
use orrastra_scene::{Node, V3, Value};
use orrastra_ui::{Event, Rect, rect};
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
    alone("add_cube")
}

fn alone(solid: &str) -> Stage {
    framed(Stage::new(), solid)
}

/// A solid alone in this window, filling its view.
fn framed(mut s: Stage, solid: &str) -> Stage {
    s.window.desk().run(solid, []);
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

/// Taking off a side, a cut like the one before with one click, one up to another face, and one begun beside the part.
#[test]
fn the_other_ways_to_cut() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    // a line across: what lies on its left goes, and with E the other side
    run(&mut s, "tool_cut_side");
    let [from, to] = [[-0.1, -0.4, 1.0], [-0.1, 0.4, 1.0]].map(|p| at(&mut s, p));
    let middle = |s: &Stage| cuts(s)[0].setting("center").unwrap().numbers::<3>().unwrap()[0];
    s.go(from);
    s.until(|_| true);
    s.press();
    s.go(to);
    s.until(|n| n.scene.nodes().len() == 2);
    assert!(middle(&s) < -0.6);
    s.key("E");
    s.until(|_| true);
    assert!(middle(&s) > 0.6);
    s.key("E");
    s.until(|_| true);
    photo(&mut s, &mut camera, "cut-side");
    s.release();
    s.until(|n| n.nodes.len() == 1);
    assert_eq!(cuts(&s)[0].setting("until").unwrap().text(), Some("through"));
    let cutters = s.window.desk().preferences().last_cutters();
    assert!(cutters.is_empty(), "nothing to cut with again: {cutters:?}");
    // as large as it is, it would take away all it meets elsewhere
    s.window.desk().run("keep_cut_shape", [("name", "Side".into())]);
    s.until(|_| true);
    assert!(s.says("took off a whole side"));
    assert_eq!(s.window.desk().preferences().cutters().count(), 0);
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().len() == 1);

    // a circle with a bevel and a band; then the same again with one click
    run(&mut s, "tool_cut_circle");
    let [from, to] = [[-0.25, -0.25, 1.0], [-0.1, -0.25, 1.0]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    s.write("120mm");
    for (key, number) in [("I", "30mm"), ("B", "10mm")] {
        s.key(key);
        s.write(number);
    }
    s.until(|_| true);
    photo(&mut s, &mut camera, "cut-band");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1 && n.scene.nodes().len() == 2);
    run(&mut s, "tool_cut_again");
    let to = at(&mut s, [0.25, 0.2, 1.0]);
    s.go(to);
    s.until(|_| true);
    photo(&mut s, &mut camera, "cut-again-before-the-click");
    s.click(to);
    s.until(|n| n.scene.nodes().len() == 3);
    let all = cuts(&s);
    for name in ["shape", "size", "depth", "band", "bevel"] {
        let [a, b] = [0, 1].map(|i| all[i].setting(name).unwrap());
        assert_eq!(a, b, "{name}");
    }
    photo(&mut s, &mut camera, "cut-again");
    // and like any other that is there
    s.key("Escape");
    s.window.desk().run("cut_like", []);
    s.until(|_| true);
    s.step(vec![]);
    assert_eq!(s.window.look().tool, Some("cut_again"));
    let like = s.window.desk().preferences().last_cutters()[0].clone();
    assert_eq!(like.get("band"), all[1].setting("band"));

    // it can be kept, and is in the menu of shapes
    s.window.desk().run("keep_cut_shape", [("name", "Ring hole".into())]);
    s.until(|_| true);
    run(&mut s, "cut_shapes");
    photo(&mut s, &mut camera, "cut-shapes");
    s.click_on("Ring hole");
    assert_eq!(s.window.look().tool, Some("cut_again"));
    assert!(s.window.look().cutter.is_some());

    // up to a face that is pointed at: one beside it, so as deep as the middle of that
    run(&mut s, "tool_cut_box");
    let [from, to] = [[0.05, -0.4, 1.0], [0.4, -0.2, 1.0]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 4);
    let side = at(&mut s, [0.5, 0.1, 0.4]);
    s.go(side);
    s.key("U");
    s.until(|n| {
        let mut nodes = n.scene.nodes().iter();
        nodes.any(|(_, n)| n.setting("until").and_then(Value::text) == Some("face"))
    });
    photo(&mut s, &mut camera, "cut-up-to-a-face");
    s.key("Escape");
    s.until(|n| n.scene.nodes().len() == 3);

    // sides by the wheel, two notches at once, and told
    run(&mut s, "tool_cut_sides");
    let [from, to] = [[0.05, -0.3, 1.0], [0.2, -0.3, 1.0]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 4);
    s.step(vec![Event::Wheel([0.0, 2.0])]);
    s.until(|_| true);
    assert!(s.says("Sides 8"));
    photo(&mut s, &mut camera, "cut-sides");
    s.key("Escape");
    s.until(|n| n.scene.nodes().len() == 3);
    run(&mut s, "tool_cut_box");

    // beside the part, on the plane of the face it was over last
    let [on, from, to] = [[0.3, -0.3, 1.0], [-0.7, -0.1, 1.0], [-0.3, 0.1, 1.0]].map(|p| at(&mut s, p));
    s.go(on);
    s.until(|_| true);
    s.go(from);
    s.until(|_| true);
    photo(&mut s, &mut camera, "cut-beside");
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 4);
    photo(&mut s, &mut camera, "cut-from-beside");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    let node = s.now().nodes[0].clone();
    let node = s.now().scene.nodes().get(&node).unwrap().clone();
    has(&node, "size", &[0.4, 0.2]);
    has(&node, "center", &[-0.5, 0.0, 0.5]);

    // sliced off with a gap: the piece is an object of its own
    let [from, to] = [[0.5, 0.1, 0.25], [0.5, 0.35, 0.5]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 5);
    s.write("300mm");
    for key in ["S", "G"] {
        s.key(key);
    }
    s.write("20mm");
    let objects = s.now().scene.objects().len();
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    photo(&mut s, &mut camera, "cut-slice");
    let now = s.now();
    assert_eq!(now.scene.objects().len(), objects);
    assert!(now.scene.label(&now.picked[0]).ends_with("Piece"));
}

/// Cutting with a piece that stays goes the short way too, also when it became one under the hand: the view shows it before the scene has it,
/// and as it will be.
#[test]
fn a_slice_follows_the_hand_as_a_cut_does() {
    // A smaller window than most: the software driver works out each pixel of nine whole pictures.
    let mut s = Stage::new();
    s.size = [960.0, 600.0];
    let mut s = framed(s, "add_cube");
    let mut camera = Camera::new(&s);
    run(&mut s, "tool_cut_box");
    let [from, to] = [[-0.3, -0.35, 1.0], [0.1, -0.05, 1.0]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    let deep = at(&mut s, [0.1, -0.05, 0.8]);
    // the camera's own engine says that it gets ready, over the view
    let first = s.step(vec![]);
    camera.whole(&first, s.size);
    s.step(vec![]);
    while s.says("The picture engine gets ready") {
        std::thread::sleep(Duration::from_millis(50));
        s.step(vec![]);
    }
    for (key, pieces) in [("", 0), ("S", 1), ("S", 0), ("S", 1)] {
        if !key.is_empty() {
            s.key(key);
            // what is picked is another thing then, and its outline comes with the scene
            s.until(|n| n.scene.objects().len() == 1 + pieces);
        }
        let (began, mut by) = (Instant::now(), 0.0);
        let sooner = loop {
            by = if by == 0.0 { 3.0 } else { 0.0 };
            s.go([deep[0], deep[1] + by]);
            let newest = s.window.desk().asked();
            let ahead = (0..8).find_map(|_| {
                std::thread::sleep(Duration::from_millis(3));
                let picture = s.step(vec![]);
                (picture.shown().unwrap().parts.ahead == Some(newest)).then_some(picture)
            });
            if let Some(picture) = ahead.filter(|_| by == 0.0) {
                break picture;
            }
            assert!(
                began.elapsed().as_secs() < 10,
                "the view never was ahead with {pieces} pieces"
            );
        };
        let sooner = camera.whole(&sooner, s.size);
        s.until(|_| true);
        let settled = s.step(vec![]);
        let settled = camera.whole(&settled, s.size);
        photo(&mut s, &mut camera, &format!("slice-{pieces}"));
        // the bar and the lists may say something else by then, and the dot of the piece's origin follows with the scene
        let (mut v, wide) = (view(&s), s.size[0] as usize);
        v.h -= 60.0; // where a note may stand in one of them: that the engine gets ready, on a machine that is slow with that
        let other = (sooner
            .as_chunks::<4>()
            .0
            .iter()
            .zip(settled.as_chunks::<4>().0)
            .enumerate())
        .filter(|(i, _)| v.has([(i % wide) as f32, (i / wide) as f32]))
        .filter(|(_, (a, b))| a.iter().zip(b.iter()).any(|(a, b)| a.abs_diff(*b) > 24))
        .count();
        assert!(other < 180, "{other} pixels are others with {pieces} pieces");
    }
}

/// A letter that only begins a unit is a key of the tool, until the next letter shows that it was the unit.
#[test]
fn a_key_after_a_number_is_a_key() {
    let mut s = cube();
    run(&mut s, "tool_cut_box");
    let [from, to] = [[-0.3, -0.35, 1.0], [0.1, -0.05, 1.0]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    s.write("0.2");
    s.key("I");
    s.write("0.03");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    has(&cuts(&s)[0], "depth", &[0.2]);
    has(&cuts(&s)[0], "band", &[0.03]);
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().len() == 1);

    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    s.write("4");
    s.key("I");
    s.key("N");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    has(&cuts(&s)[0], "depth", &[0.1016]);
    has(&cuts(&s)[0], "band", &[0.0]);
}

/// Walls that lean and a floor that slopes come by their keys, and the lines of the cutter stand where the shape then is.
#[test]
fn a_cut_leans_and_goes_around_a_wall() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    run(&mut s, "tool_cut_box");
    let [from, to] = [[-0.3, -0.35, 1.0], [0.3, 0.1, 1.0]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    for (number, key) in [("0.2", "P"), ("20", "W"), ("0.15", "Shift+W")] {
        s.write(number);
        s.key(key);
    }
    s.until(|n| {
        n.scene
            .nodes()
            .iter()
            .any(|(_, n)| n.setting("wedge").is_some_and(|w| *w == 0.15.into()))
    });
    photo(&mut s, &mut camera, "leaning");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    for (name, is) in [("depth", 0.2), ("taper", 20.0), ("wedge", 0.15)] {
        has(&cuts(&s)[0], name, &[is]);
    }
    assert_eq!(cuts(&s)[0].setting("wedge_side").unwrap().text(), Some("+y"));
    photo(&mut s, &mut camera, "leaning-kept");

    let mut s = alone("add_cylinder");
    let mut camera = Camera::new(&s);
    run(&mut s, "tool_cut_box");
    let on = |turn: f64, z: f64| {
        let (sin, cos) = (turn - 45.0).to_radians().sin_cos();
        [0.25 * cos, 0.25 * sin, z]
    };
    let [from, to] = [on(-50.0, 0.3), on(20.0, 0.7)].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    s.write("0.05");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    photo(&mut s, &mut camera, "straight-in");
    let step = s.now().nodes[0].clone();
    let set = |s: &mut Stage, name: &'static str, value: Value| {
        s.window.desk().run(
            "set_node_param",
            [("node", (&*step).into()), ("param", name.into()), ("value", value)],
        );
    };
    set(&mut s, "wrap", true.into());
    s.until(|n| n.scene.nodes().get(&step).unwrap().setting("wrap") == Some(&true.into()));
    photo(&mut s, &mut camera, "around");
    set(&mut s, "mode", "mark".into());
    s.until(|n| {
        n.scene
            .nodes()
            .get(&step)
            .unwrap()
            .setting("mode")
            .and_then(Value::text)
            == Some("mark")
    });
    photo(&mut s, &mut camera, "marked");
}

/// Arcs while an outline is clicked, the outline of a face that has a hole, and one out of a file: each is cut with the next click.
#[test]
fn round_outlines_and_what_has_holes() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    run(&mut s, "tool_cut_line");
    for (key, p) in [
        ("", [-0.2, -0.3, 1.0]),
        ("", [0.2, -0.3, 1.0]),
        ("A", [0.2, -0.1, 1.0]),
        ("A", [-0.2, -0.1, 1.0]),
        ("A", [-0.2, -0.3, 1.0]),
    ] {
        if !key.is_empty() {
            s.key(key);
        }
        let p = at(&mut s, p);
        s.go(p);
        s.until(|_| true);
        if p[1] > 0.0 && key == "A" {
            photo(&mut s, &mut camera, "arc-drawn");
        }
        s.click(p);
    }
    let deep = at(&mut s, [-0.2, -0.1, 0.8]);
    s.go(deep);
    s.until(|_| true);
    photo(&mut s, &mut camera, "slot-drawn");
    s.click(deep);
    s.until(|n| n.nodes.len() == 1);
    let lines = |settings: &Value| Value::read(settings.text().unwrap()).unwrap().outline().unwrap();
    let slot = lines(cuts(&s)[0].setting("points").unwrap());
    let bends: Vec<f64> = slot[0].iter().map(|p| p.bend.abs()).collect();
    assert!(
        bends
            .iter()
            .zip([0.0, 1.0, 0.0, 1.0])
            .all(|(a, b)| (a - b).abs() < 0.05),
        "{bends:?}"
    );
    s.key("Escape");

    // the top of the cube, which has the slot in it now
    let object = s.now().picked[0].clone();
    let step = s
        .now()
        .scene
        .nodes()
        .iter()
        .find(|(_, n)| *n.kind != *"cut")
        .unwrap()
        .0
        .clone();
    let face = format!(
        r#"[{{"object": "{object}", "kind": "face", "of": [{{"shape": "{step}", "face": "+z"}}], "rest": [0.3, 0.3, 0.5]}}]"#
    );
    s.window
        .desk()
        .run("select_parts", [("parts", Value::read(&face).unwrap())]);
    s.until(|n| n.parts.len() == 1);
    s.window.desk().run("cut_like_face", []);
    let last = |s: &Stage| lines(s.window.desk().preferences().last_cutters()[0].get("points").unwrap());
    let began = Instant::now();
    // it is kept first, and then taken in hand
    while last(&s).len() != 2 || s.window.look().tool != Some("cut_again") {
        assert!(began.elapsed().as_secs() < 20, "{:?}", s.window.desk().notice());
        std::thread::sleep(Duration::from_millis(10));
        s.step(vec![]);
    }
    let sides: Vec<usize> = last(&s).iter().map(Vec::len).collect();
    assert!(
        sides.contains(&4) && sides.iter().all(|n| (4..=6).contains(n)),
        "{sides:?}"
    );

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("ring.svg");
    let ring = r#"<svg xmlns="http://www.w3.org/2000/svg" width="0.4m" height="400mm" viewBox="0 0 40 40">
        <path fill-rule="evenodd" d="M4 4 H36 A4 4 0 0 1 40 8 V36 H4 Z M12 20 a8 8 0 1 0 16 0 a8 8 0 1 0 -16 0 Z"/></svg>"#;
    std::fs::write(&path, ring.replace("0.4m", "400mm")).unwrap();
    s.window
        .desk()
        .run("cut_like_file", [("path", path.to_str().unwrap().into())]);
    let began = Instant::now();
    while last(&s).iter().map(Vec::len).max() != Some(5) {
        assert!(
            began.elapsed().as_secs() < 20,
            "{:?} {:?}",
            s.window.desk().notice(),
            last(&s)
        );
        std::thread::sleep(Duration::from_millis(10));
        s.step(vec![]);
    }
    let to = at(&mut s, [0.1, 0.25, 1.0]);
    s.go(to);
    s.until(|_| true);
    photo(&mut s, &mut camera, "ring-from-a-file");
    s.click(to);
    s.until(|n| n.scene.nodes().len() == 3);
    photo(&mut s, &mut camera, "ring-cut");
    assert!(
        cuts(&s)
            .iter()
            .any(|cut| lines(cut.setting("points").unwrap()).len() == 2)
    );
}

/// Begun beside the part with nothing that says where, a cut lies across the view. It goes through, or nothing of it would be seen.
#[test]
fn a_cut_across_the_view_goes_through() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    run(&mut s, "tool_cut_box");
    let v = view(&s);
    let [from, to] = [[0.08, 0.3], [0.5, 0.6]].map(|[x, y]| [v.x + x * v.w, v.y + y * v.h]);
    s.go(from);
    s.until(|_| true);
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    photo(&mut s, &mut camera, "cut-across-the-view");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    assert_eq!(cuts(&s)[0].setting("until").unwrap().text(), Some("through"));
    // the next one on a face is as deep as the hand says again
    let [from, to] = [[0.1, -0.4, 1.0], [0.3, -0.2, 1.0]].map(|p| at(&mut s, p));
    s.go(from);
    s.until(|_| true);
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 3);
    let until = |n: &Node| n.setting("until").and_then(Value::text).unwrap_or("depth").to_string();
    let mut all: Vec<String> = cuts(&s).iter().map(|n| until(n)).collect();
    all.sort();
    assert_eq!(all, ["depth", "through"]);
}

fn pattern(s: &Stage) -> Option<std::sync::Arc<Node>> {
    let now = s.now();
    let mut all = now.scene.nodes().iter().filter(|(_, n)| *n.kind == *"pattern");
    all.next().map(|(_, n)| n.clone())
}

/// V keeps the cut and gives its copies to the hand, V again makes a ring of them.
#[test]
fn a_cut_is_repeated_by_hand() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    let hole = |s: &mut Stage| {
        run(s, "tool_cut_circle");
        let [from, to] = [[-0.3, 0.0, 1.0], [-0.25, 0.0, 1.0]].map(|p| at(s, p));
        s.drag(from, to);
        s.until(|n| n.scene.nodes().len() == 2);
        s.write("100mm");
    };
    // the hand goes back and forth until the tool has it and the picture is ahead of the scene
    let follow = |s: &mut Stage, to: V3| {
        let (began, to) = (Instant::now(), at(s, to));
        let mut by = 0.0;
        loop {
            by = if by == 0.0 { 3.0 } else { 0.0 };
            s.go([to[0] + by, to[1]]);
            let newest = s.window.desk().asked();
            let ahead = (0..8).any(|_| {
                std::thread::sleep(Duration::from_millis(3));
                s.step(vec![]).shown().unwrap().parts.ahead == Some(newest)
            });
            if ahead && by == 0.0 && pattern(s).is_some() {
                return;
            }
            assert!(began.elapsed().as_secs() < 10, "the view never was ahead");
        }
    };
    let kept = |s: &mut Stage| {
        let is = |n: &orrastra_core::State| n.scene.nodes().get(&n.nodes[0]).is_some_and(|n| *n.kind == *"pattern");
        s.until(|n| n.nodes.len() == 1 && is(n));
        s.until(|_| true);
    };
    hole(&mut s);
    s.key("V");
    follow(&mut s, [-0.15, 0.0, 1.0]);
    s.step(vec![Event::Wheel([0.0, 2.0])]);
    s.until(|_| true);
    photo(&mut s, &mut camera, "pattern-row");
    s.key("X");
    s.write("150mm");
    s.key("Return");
    kept(&mut s);
    let row = pattern(&s).unwrap();
    has(&row, "spacing", &[0.15]);
    has(&row, "count", &[5.0]);
    has(&row, "turn", &[0.0]);
    has(&cuts(&s)[0], "depth", &[0.1]);
    // one step to undo, and another for the cut
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().len() == 2);
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().len() == 1);

    hole(&mut s);
    s.key("V");
    follow(&mut s, [-0.15, 0.0, 1.0]);
    s.key("V");
    s.key("X");
    s.write("300mm");
    s.until(|_| true);
    photo(&mut s, &mut camera, "pattern-ring");
    s.key("Return");
    kept(&mut s);
    let ring = pattern(&s).unwrap();
    assert_eq!(ring.setting("layout").and_then(Value::text), Some("ring"));
    has(&ring, "center", &[0.0, 0.0, 0.5]);
}

/// On the side of a mirrored part that is the image, a cut and its copies go as the hand does, and the plane goes with its arrow.
#[test]
fn a_mirrored_part_is_cut_and_repeated_on_either_side() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    s.window.desk().run("mirror_part", []);
    s.until(|n| n.scene.nodes().len() == 2);
    let mirror = s.now().nodes[0].clone();

    run(&mut s, "tool_cut_circle");
    let [from, to] = [[-0.3, 0.1, 1.0], [-0.25, 0.1, 1.0]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 3);
    s.write("100mm");
    s.key("V");
    for _ in 0..3 {
        let to = at(&mut s, [-0.15, 0.1, 1.0]);
        s.go([to[0] + 3.0, to[1]]);
        s.go(to);
        s.until(|_| true);
    }
    s.key("X");
    s.write("150mm");
    // a click on a button over the view is for the button
    let magnet = s.place("Snap   Shift+Tab");
    let was = s.window.look().handling.snapping.on;
    s.click(magnet);
    assert_ne!(s.window.look().handling.snapping.on, was);
    let to = at(&mut s, [-0.15, 0.1, 1.0]);
    s.click(to);
    s.until(|n| n.scene.nodes().len() == 4 && n.nodes.len() == 1);
    photo(&mut s, &mut camera, "pattern-on-mirrored");
    let row = pattern(&s).unwrap();
    has(&row, "spacing", &[0.15]);
    has(&cuts(&s)[0], "center", &[0.3, 0.1, 0.5]); // on the half that is there
    let top = |s: &Stage| s.now().scene.objects().iter().next().unwrap().1.node().cloned();
    assert_eq!(top(&s), Some(mirror.clone()));

    run(&mut s, "tool_select");
    let nodes = [("nodes", Value::List([Value::Text(mirror.clone())].into()))];
    s.window.desk().run("select_nodes", nodes);
    s.until(|n| n.nodes.first() == Some(&mirror));
    photo(&mut s, &mut camera, "mirror-plane");
    let [from, to] = [[0.04, 0.0, 0.5], [0.14, 0.0, 0.5]].map(|p| at(&mut s, p));
    s.go(from);
    s.press();
    s.go([(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0]);
    s.go(to);
    s.step(vec![]);
    photo(&mut s, &mut camera, "mirror-plane-moved");
    s.release();
    let center = |n: &orrastra_core::State| {
        let at = n
            .scene
            .nodes()
            .get(&mirror)
            .unwrap()
            .setting("center")
            .and_then(Value::numbers::<3>);
        at.unwrap_or_default()[0]
    };
    s.until(|n| (center(n) - 0.1).abs() < 0.01);
}

/// While the hand repeats a cut, E puts it along the edges of its face and F over all of it, as far apart as the hand said, also where
/// the part is mirrored.
#[test]
fn a_cut_is_repeated_along_edges_and_over_a_face() {
    for (key, layout, next) in [("E", "along", -0.28), ("F", "area", -0.26)] {
        let mut s = cube();
        let mut camera = Camera::new(&s);
        s.window.desk().run("mirror_part", []);
        s.until(|n| n.scene.nodes().len() == 2);
        run(&mut s, "tool_cut_circle");
        let [from, to] = [[-0.4, 0.0, 1.0], [-0.37, 0.0, 1.0]].map(|p| at(&mut s, p));
        s.drag(from, to);
        s.until(|n| n.scene.nodes().len() == 3);
        s.write("100mm");
        s.key("V");
        for by in [3.0, 0.0] {
            s.until(|_| true);
            let to = at(&mut s, [next, 0.0, 1.0]);
            s.go([to[0] + by, to[1]]);
        }
        s.until(|n| n.scene.nodes().len() == 4);
        s.key(key);
        let is = |n: &Node| n.setting("layout").and_then(Value::text) == Some(layout);
        s.until(|n| n.scene.nodes().iter().any(|(_, n)| is(n)));
        photo(&mut s, &mut camera, &format!("pattern-{layout}"));
        assert_eq!(s.now().scene.nodes().len(), 4);
        has(&pattern(&s).unwrap(), "spacing", &[next + 0.4]);
        // the cut and its copies are two steps to undo
        s.key("Ctrl+Z");
        s.until(|n| n.scene.nodes().len() == 3);
    }
}

/// M while cutting mirrors the cut across the part's own planes, which are drawn then. The next cut is not mirrored.
#[test]
fn a_cut_is_mirrored_while_it_is_made() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    let draws = |s: &mut Stage, many: usize| {
        run(s, "tool_cut_box");
        let [from, to] = [[-0.4, -0.4, 1.0], [-0.15, -0.25, 1.0]].map(|p| at(s, p));
        s.drag(from, to);
        s.until(|n| n.scene.nodes().len() == many);
        s.write("100mm");
    };
    draws(&mut s, 2);
    s.key("M");
    s.key("M");
    s.until(|_| true);
    photo(&mut s, &mut camera, "mirrored-cut");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    let word = |s: &Stage, i: usize| cuts(s)[i].setting("mirror").and_then(Value::text).map(str::to_owned);
    assert_eq!(word(&s, 0).as_deref(), Some("y"));
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().len() == 1);
    draws(&mut s, 2);
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    assert_eq!(word(&s, 0).as_deref(), Some("none"));
}

/// A shape of more than 128 cuts has a mesh for the old way of drawing. The hand waited for that at each move.
#[test]
fn many_copies_go_with_the_hand() {
    let mut s = cube();
    let desk = s.window.desk().clone();
    let cut = [
        ("location", [-0.45, -0.45, 1.0].into()),
        ("shape", "circle".into()),
        ("size", [0.01, 0.01].into()),
        ("depth", 0.1.into()),
    ];
    desk.run("draw_cut", cut);
    s.until(|n| n.scene.nodes().len() == 2);
    let grid = [
        ("count", 30.into()),
        ("spacing", 0.03.into()),
        ("rows", 10.into()),
        ("row_spacing", 0.09.into()),
    ];
    desk.run("pattern", grid);
    s.until(|n| n.scene.nodes().len() == 3);
    let node = s.now().nodes[0].clone();
    let mut ahead = 0;
    for i in 0..200 {
        let spacing = 0.025 + 0.00002 * f64::from(i);
        let args = [
            ("node", Value::Text(node.clone())),
            ("param", "spacing".into()),
            ("value", spacing.into()),
        ];
        let args = args.into_iter().map(|(name, value)| (name.into(), value)).collect();
        desk.ask(orrastra_core::Ask {
            id: "set_node_param".into(),
            args: orrastra_core::Args(args),
            drag: Some(77),
        });
        let newest = desk.asked();
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(3));
            if s.step(vec![]).shown().unwrap().parts.ahead == Some(newest) {
                ahead += 1;
                break;
            }
        }
        if ahead == 5 {
            return;
        }
    }
    panic!("the view was ahead {ahead} times");
}

/// Who prefers it has the cut when they let go, as deep as the last one.
#[test]
fn a_cut_is_done_on_letting_go() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    let prefer = |s: &mut Stage, on: bool| s.window.desk().prefer([Preferences::set("cut_at_once", on.into())]);
    let ends = |s: &mut Stage, x: f64| [[x, -0.35, 1.0], [x + 0.3, -0.05, 1.0]].map(|p| at(s, p));
    run(&mut s, "tool_cut_box");
    let [from, to] = ends(&mut s, -0.4);
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2);
    s.write("150mm");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    let kept = cuts(&s)[0].setting("depth").cloned();

    prefer(&mut s, true);
    run(&mut s, "tool_cut_box");
    let [from, to] = ends(&mut s, 0.1);
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 3);
    s.go([to[0], to[1] + 90.0]);
    s.until(|_| true);
    photo(&mut s, &mut camera, "cut-at-once");
    let all = cuts(&s);
    assert!(all.iter().all(|c| c.setting("depth") == kept.as_ref()), "{all:?}");
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().len() == 2);
}

/// X slices though it locks a side in our own keys, and Space goes all the way through, but only this once.
#[test]
fn a_hand_that_knows_boxcutter_cuts_as_there() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    s.window
        .desk()
        .prefer([Preferences::set("cut_keys", "BoxCutter".into())]);
    let ends = |s: &mut Stage, x: f64| [[x, -0.35, 1.0], [x + 0.3, -0.05, 1.0]].map(|p| at(s, p));
    run(&mut s, "tool_cut_box");
    let [from, to] = ends(&mut s, -0.4);
    s.go(from);
    s.until(|_| true);
    s.press();
    s.go(to);
    s.until(|n| n.scene.nodes().len() == 2);
    s.key("Space");
    s.release();
    let through = |n: &orrastra_core::State| {
        n.scene
            .nodes()
            .iter()
            .any(|(_, n)| n.setting("until").and_then(Value::text) == Some("through"))
    };
    s.until(through);
    assert!(!s.says("Click: keep"));

    run(&mut s, "tool_cut_box");
    let [from, to] = ends(&mut s, 0.1);
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 3);
    s.key("X");
    s.until(|n| n.scene.objects().len() == 2);
    photo(&mut s, &mut camera, "keys-of-boxcutter");
    s.key("Return");
    s.until(|_| true);
    let all = cuts(&s);
    let word = |of: &str| {
        all.iter()
            .map(|c| c.setting(of).and_then(Value::text))
            .collect::<Vec<_>>()
    };
    let many = |of: &str, is: &str| word(of).iter().filter(|w| **w == Some(is)).count();
    assert_eq!([many("until", "through"), many("mode", "slice")], [1, 1], "{all:?}");
}

/// From where the person looks it may not show, so they are told.
#[test]
fn a_cut_that_parts_a_cube_or_eats_it_is_said() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    for (half, says) in [
        (0.1, "Cube is in 2 pieces now"),
        (0.8, "Next to nothing is left of Cube"),
    ] {
        run(&mut s, "tool_cut_box");
        // from beside the cube to its other side, on the plane of its top
        let [on, from, to] = [[0.0, 0.0, 1.0], [-half, 0.8, 1.0], [half, -0.8, 1.0]].map(|p| at(&mut s, p));
        s.go(on);
        s.until(|_| true);
        s.drag(from, to);
        s.until(|n| n.scene.nodes().len() == 2);
        s.write("2");
        s.key("Return");
        s.until(|n| n.nodes.len() == 1);
        let began = Instant::now();
        while !s.window.desk().notice().is_some_and(|n| n.text.starts_with(says)) {
            assert!(began.elapsed().as_secs() < 30, "{:?}", s.window.desk().messages());
            std::thread::sleep(Duration::from_millis(5));
            s.step(vec![]);
        }
        photo(&mut s, &mut camera, &format!("what-a-cut-left-{half}"));
        s.key("Ctrl+Z");
        s.until(|n| n.scene.nodes().len() == 1);
    }
}

/// A cutter that stays an object is a box of lines: it is picked by those, and what it cuts follows the hand.
#[test]
fn another_object_cuts_and_is_moved_by_its_box() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    let size = [0.5; 3].into();
    s.window
        .desk()
        .run("add_sphere", [("size", size), ("location", [0.5, -0.5, 0.75].into())]);
    s.until(|n| n.scene.objects().len() == 2);
    s.window.desk().run("select", [("objects", "Sphere,Cube".into())]);
    s.until(|n| n.picked.len() == 2);
    photo(&mut s, &mut camera, "tied-before");
    s.window.desk().run("cut_with", []);
    s.until(|n| n.scene.nodes().len() == 4);
    photo(&mut s, &mut camera, "tied-cut");
    s.window.desk().run("select_none", []);
    s.until(|n| n.picked.is_empty());
    let now = s.now();
    let ball = now.scene.called("Sphere").next().unwrap();
    let place = now.scene.objects().get(ball).unwrap().transform().location;
    // on a corner of its box, where the ball itself is not
    let corner = at(&mut s, [place[0] + 0.25, place[1] - 0.25, place[2] + 0.25]);
    s.click(corner);
    s.until(|n| n.picked.len() == 1);
    assert_eq!(s.now().active.as_deref(), Some(&**ball));
    let shape = |s: &mut Stage| {
        let parts = s.step(vec![]).shown().unwrap().parts.clone();
        assert!(
            parts.all.len() == 1 && parts.empties.len() == 1,
            "one part, and one box"
        );
        parts.all[0].shape.shape().unwrap().clone()
    };
    let before = shape(&mut s);
    s.key("G");
    s.go([corner[0] - 60.0, corner[1]]);
    let began = Instant::now();
    while std::sync::Arc::ptr_eq(&shape(&mut s), &before) {
        assert!(began.elapsed().as_secs() < 10, "the hole stays behind the hand");
        std::thread::sleep(Duration::from_millis(3));
    }
    photo(&mut s, &mut camera, "tied-moving");
    s.click([corner[0] - 60.0, corner[1]]);
    s.until(|n| n.scene.objects().get(ball).unwrap().transform().location != place);
}

/// A panel line is clicked over the edge of a part, a slot has two clicks, and a line goes along the edges of a picked face.
#[test]
fn lines_and_slots_are_drawn() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    s.key("Shift+K");
    s.click_on("Panel Line");
    assert_eq!(s.window.look().tool, Some("cut_path"));
    for p in [[-0.3, 0.3, 1.0], [-0.3, -0.1, 1.0], [0.2, -0.1, 1.0]] {
        let p = at(&mut s, p);
        s.go(p);
        s.until(|_| true);
        s.click(p);
    }
    photo(&mut s, &mut camera, "line-drawn");
    s.key("Return");
    s.until(|n| n.nodes.len() == 1);
    let line = cuts(&s).remove(0);
    assert_eq!(
        line.setting("depth").and_then(Value::number),
        Some(0.002),
        "the hand doesn't change it"
    );
    assert_eq!(line.setting("shape").and_then(Value::text), Some("line"));
    assert_eq!(line.setting("follow"), Some(&true.into()));
    photo(&mut s, &mut camera, "line-cut");

    run(&mut s, "tool_cut_slot");
    for p in [[-0.1, 0.1, 1.0], [0.3, 0.1, 1.0]] {
        let p = at(&mut s, p);
        s.go(p);
        s.until(|_| true);
        s.click(p);
    }
    s.until(|n| n.scene.nodes().len() == 3 && n.nodes.len() == 1);
    photo(&mut s, &mut camera, "slot-of-two-clicks");
    s.key("Escape");

    // two lines that cross cut the face up, and a line along its edges goes round it all the same
    for (across, follow) in [(0.3, true), (-0.3, true), (0.2, false)] {
        let points = format!("[[-0.3, {across}], [0.3, {}]]", -across);
        let line = [
            ("shape", Value::from("line")),
            ("points", points.as_str().into()),
            ("location", [0.5, 0.0, 0.0].into()),
            ("rotation", [90.0, 0.0, 90.0].into()),
            ("band", 0.01.into()),
            ("depth", 0.01.into()),
            ("follow", follow.into()),
        ];
        s.window.desk().run("draw_cut", line);
    }
    s.until(|n| n.scene.nodes().len() == 6);

    let now = s.now();
    let (object, box_) = (
        &now.picked[0],
        now.scene.nodes().iter().find(|(_, n)| *n.kind != *"cut").unwrap().0,
    );
    let face = format!(
        r#"[{{"object": "{object}", "kind": "face", "of": [{{"shape": "{box_}", "face": "+x"}}], "rest": [0.5, 0, 0]}}]"#
    );
    let parts = Value::read(&face).unwrap();
    s.window.desk().run("select_parts", [("parts", parts)]);
    s.until(|n| n.parts.len() == 1);
    s.window
        .desk()
        .run("line_inside_face", [("inset", 0.1.into()), ("width", 0.02.into())]);
    s.until(|n| n.scene.nodes().len() == 7);
    photo(&mut s, &mut camera, "line-inside-a-face");
    let all = cuts(&s);
    let text = |n: &Node| n.setting("points").and_then(Value::text).unwrap_or_default().to_owned();
    let round = all.iter().filter_map(|n| Value::read(&text(n)).ok()?.outline());
    let round = round.filter(|lines| lines[0].len() == 5).collect::<Vec<_>>();
    assert!(
        round.len() == 1
            && round[0][0]
                .iter()
                .all(|p| p.at.iter().all(|x| (x.abs() - 0.4).abs() < 1e-6))
    );
}

/// One click puts a screw in with its hole, the wheel changes its size while the button is held, and a face gets a row of them.
#[test]
fn screws_are_dropped_on_a_face() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    run(&mut s, "tool_cut_screw");
    let on = at(&mut s, [0.2, 0.1, 1.0]);
    s.go(on);
    s.until(|_| true);
    s.click(on);
    s.until(|n| n.scene.nodes().len() == 2 && n.nodes.len() == 1);
    let now = s.now();
    let screw = now.scene.nodes().get(&now.nodes[0]).unwrap();
    assert_eq!(&*screw.kind, "hardware");
    assert_eq!(screw.setting("what").and_then(Value::text), Some("screw"));
    let on = screw.setting("on").and_then(Value::list).unwrap();
    assert_eq!(on.len(), 1, "it hangs on the face");

    // a click on it puts no other there but picks it, and G takes it along
    s.key("Escape");
    s.window.desk().run("select_nodes", [("nodes", Value::List([].into()))]);
    s.until(|n| n.nodes.is_empty());
    run(&mut s, "tool_cut_screw");
    let there = at(&mut s, [0.2, 0.1, 1.0]);
    s.go([there[0] + 1.0, there[1]]);
    s.until(|_| true);
    s.click([there[0] + 1.0, there[1]]);
    s.until(|n| n.nodes == now.nodes);
    assert_eq!(s.now().scene.nodes().len(), 2);
    let center = |s: &Stage| -> [f64; 3] {
        let now = s.now();
        let screw = now.scene.nodes().get(&now.nodes[0]).unwrap();
        screw.setting("center").and_then(Value::numbers).unwrap()
    };
    let (was, object) = (center(&s), now.scene.objects().get(&now.picked[0]).unwrap().transform());
    s.key("G");
    let to = at(&mut s, [-0.1, -0.2, 1.0]);
    s.go([to[0] + 1.0, to[1]]);
    s.until(|n| n.scene.write() != now.scene.write());
    s.click([to[0] + 1.0, to[1]]);
    s.until(|_| true);
    let went: [f64; 3] = std::array::from_fn(|i| center(&s)[i] - was[i]);
    let near = went.iter().zip([-0.3, -0.3, 0.0]).all(|(a, b)| (a - b).abs() < 0.02);
    assert!(near, "{went:?}");
    assert_eq!(s.now().scene.objects().get(&now.picked[0]).unwrap().transform(), object);
    photo(&mut s, &mut camera, "screw-moved");
    s.key("Ctrl+Z");
    s.until(|_| true);
    assert_eq!(center(&s), was);

    // the Shape tool takes it along by its head
    run(&mut s, "tool_shape");
    s.go(there);
    s.until(|_| true);
    s.drag(there, to);
    s.key("Return");
    s.until(|_| true);
    let went: [f64; 3] = std::array::from_fn(|i| center(&s)[i] - was[i]);
    let near = went.iter().zip([-0.3, -0.3, 0.0]).all(|(a, b)| (a - b).abs() < 0.02);
    assert!(near, "{went:?}");
    s.key("Escape");

    let (object, of) = (
        &now.picked[0],
        now.scene
            .nodes()
            .iter()
            .find(|(_, n)| *n.kind != *"hardware")
            .unwrap()
            .0,
    );
    let face = format!(
        r#"[{{"object": "{object}", "kind": "face", "of": [{{"shape": "{of}", "face": "+z"}}], "rest": [0.4, 0.4, 0.5]}}]"#
    );
    s.window
        .desk()
        .run("select_parts", [("parts", Value::read(&face).unwrap())]);
    s.until(|n| n.parts.len() == 1);
    // the window of this asks nothing about vents, and all of it can be reached
    s.key("F3");
    s.write("Screws along Edges");
    s.key("Return");
    s.step(vec![]);
    assert!(s.find("Spacing").is_some() && s.find("Slots").is_none() && s.find("Span Width").is_none());
    let does = s.find("Cancel").unwrap().1;
    assert!(does.bottom() < s.size[1], "{does:?}");
    photo(&mut s, &mut camera, "screws-along-edges-asked");
    s.key("Escape");
    s.until(|_| true);
    // it goes along the outside of the face, not around the screw in it
    let big = [
        ("inset", 0.12.into()),
        ("spacing", 0.25.into()),
        ("size", "own".into()),
        ("diameter", 0.05.into()),
        ("head", "hex".into()),
        ("by_chance", true.into()),
    ];
    s.window.desk().run("hardware_along_edges", big);
    s.until(|n| n.scene.nodes().len() == 3);
    photo(&mut s, &mut camera, "screws-along-edges");
    let now = s.now();
    let row = now.scene.nodes().get(&now.nodes[0]).unwrap();
    let places = Value::read(row.setting("places").and_then(Value::text).unwrap()).unwrap();
    let places: Vec<[f64; 2]> = places.list().unwrap().iter().filter_map(Value::numbers).collect();
    // 76 cm from corner to corner: three parts on each side
    assert_eq!(places.len(), 12);
    let corners = places
        .iter()
        .filter(|p| p.iter().all(|x| (x.abs() - 0.38).abs() < 1e-6));
    assert_eq!(corners.count(), 4);
}

/// A vent is as large as the box that is drawn, from corner to corner.
#[test]
fn a_vent_fills_the_box_that_is_drawn() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    run(&mut s, "tool_cut_vent");
    let [from, to] = [[-0.3, -0.3, 1.0], [0.1, 0.1, 1.0]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 2 && n.nodes.len() == 1);
    photo(&mut s, &mut camera, "vent");
    let now = s.now();
    let vent = now.scene.nodes().get(&now.nodes[0]).unwrap();
    let center: [f64; 3] = vent.setting("center").and_then(Value::numbers).unwrap();
    let span: [f64; 2] = vent.setting("span").and_then(Value::numbers).unwrap();
    assert!(span.iter().all(|x| (x - 0.4).abs() < 0.02), "{span:?}");
    assert!(center[..2].iter().all(|x| (x + 0.1).abs() < 0.01), "{center:?}");
}

/// A part that was made is kept with its picture, found in the box by its name, put on faces with a click each, and swapped for another.
#[test]
fn a_part_is_kept_and_put_on_faces_by_a_click() {
    let folder = tempfile::tempdir().unwrap();
    let folders = Folders {
        person: folder.path().join("person"),
        local: folder.path().join("local"),
    };
    let desk = Desk::open_in(Some(folders), Start::default(), || {});
    let mut s = Stage::of(desk);
    for (solid, name) in [("add_cylinder", "Knob"), ("add_cone", "Spike")] {
        s.window.desk().run(solid, []);
        s.until(|n| n.picked.len() == 1);
        s.window.desk().run("scale", [("by", [0.1; 3].into())]);
        s.window.desk().run("keep_kit_piece", [("name", name.into())]);
        let began = Instant::now();
        while !s.window.desk().notice().is_some_and(|n| n.text.contains(name)) {
            assert!(began.elapsed().as_secs() < 30, "{name} was not kept");
            s.step(vec![]);
            std::thread::sleep(Duration::from_millis(5));
        }
        s.window.desk().run("delete", []);
        s.until(|n| n.scene.objects().is_empty());
    }
    let mut s = framed(s, "add_cube");
    let mut camera = Camera::new(&s);

    // with none in the hand the tool asks which
    run(&mut s, "tool_cut_kit");
    let listed = |s: &mut Stage, name: &str| {
        let began = Instant::now();
        while s.find(name).is_none() {
            assert!(began.elapsed().as_secs() < 30, "{name} is not in the box");
            s.step(vec![]);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    listed(&mut s, "Knob");
    listed(&mut s, "Spike");
    photo(&mut s, &mut camera, "kit-box");
    s.write("kno");
    assert!(s.find("Spike").is_none());
    s.key("Return");
    let began = Instant::now();
    while s.window.look().kit.is_none() {
        assert!(began.elapsed().as_secs() < 30, "it never came into the hand");
        s.step(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        s.find("Spike").is_none() && s.find("Kit Pieces").is_none(),
        "the box is shut"
    );

    let pieces = |s: &Stage| -> Vec<(orrastra_scene::Name, std::sync::Arc<Node>)> {
        let now = s.now();
        let all = now.scene.nodes().iter().filter(|(_, n)| *n.kind == *"kit_piece");
        all.map(|(id, n)| (id.clone(), n.clone())).collect()
    };
    let places = [[0.2, 0.1, 1.0], [-0.3, -0.3, 1.0]];
    for (i, place) in places.into_iter().enumerate() {
        let on = at(&mut s, place);
        s.go(on);
        s.until(|_| true);
        photo(&mut s, &mut camera, "kit-before-the-click");
        s.click(on);
        s.until(|n| {
            n.scene.nodes().iter().filter(|(_, n)| *n.kind == *"kit_piece").count() == i + 1 && n.nodes.len() == 1
        });
    }
    photo(&mut s, &mut camera, "kit-two-knobs");
    let now = s.now();
    let second = now.nodes[0].clone();
    assert_eq!(&*now.scene.title(&second), "Knob.001");
    let center = |s: &Stage| -> [f64; 3] {
        let now = s.now();
        now.scene
            .nodes()
            .get(&second)
            .unwrap()
            .setting("center")
            .and_then(Value::numbers)
            .unwrap()
    };
    let was = center(&s);
    assert!(was[..2].iter().all(|x| (x + 0.3).abs() < 0.02), "{was:?}");

    // a click on the top of the first picks it, and G takes the picked one along
    let top = at(&mut s, [0.2, 0.1, 1.1]);
    s.go(top);
    s.until(|_| true);
    s.click(top);
    s.until(|n| !n.nodes.is_empty() && n.nodes[0] != second);
    assert_eq!(pieces(&s).len(), 2, "no other was put on it");
    let first = s.now().nodes[0].clone();
    let place = |s: &Stage| -> [f64; 3] {
        let now = s.now();
        now.scene
            .nodes()
            .get(&first)
            .unwrap()
            .setting("center")
            .and_then(Value::numbers)
            .unwrap()
    };
    let was = place(&s);
    s.key("G");
    let to = at(&mut s, [0.2, -0.2, 1.0]);
    s.go(to);
    s.until(|_| true);
    s.click(to);
    s.until(|n| {
        n.scene
            .nodes()
            .get(&first)
            .unwrap()
            .setting("center")
            .and_then(Value::numbers::<3>)
            != Some(was)
    });
    let now = place(&s);
    assert!(
        now[1] < was[1] - 0.1 && (now[2] - was[2]).abs() < 1e-9,
        "{was:?} {now:?}"
    );

    // another one in its place
    run(&mut s, "show_kit");
    listed(&mut s, "Spike");
    s.click_on("Swap the picked one");
    s.click_on("Spike");
    s.until(|n| *n.scene.title(&first) == *"Spike");
    photo(&mut s, &mut camera, "kit-swapped");
    assert_eq!(place(&s), now);
    let now = s.now();
    let of = |id: &str| now.scene.wires_in(id).filter(|w| *w.into == *"joins").count();
    assert_eq!([of(&first), of(&second)], [1, 1]);
}

/// With K a circle is only drawn: its inside is a face, picked and ready to be pulled. Pressed later, what was deep already is flat.
#[test]
fn a_face_is_drawn_and_pulled() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    run(&mut s, "tool_cut_circle");
    let [from, to] = [[0.0, -0.1, 1.0], [0.25, -0.1, 1.0]].map(|p| at(&mut s, p));
    s.go(from);
    s.until(|_| true);
    s.press();
    s.go(to);
    s.until(|n| n.scene.nodes().len() == 2);
    s.key("K");
    photo(&mut s, &mut camera, "face-while-drawn");
    s.release();
    s.until(|n| n.nodes.len() == 1 && n.parts.len() == 1);
    photo(&mut s, &mut camera, "face-drawn");
    let height = |s: &Stage, i: usize| cuts(s)[i].setting("height").and_then(Value::number);
    assert_eq!(height(&s, 0), Some(0.0));

    // the tool that pulls it is in the hand
    let up = at(&mut s, [0.0, -0.1, 1.2]);
    s.go(from);
    s.key("G");
    s.go(up);
    s.until(|n| {
        n.scene
            .nodes()
            .iter()
            .any(|(_, n)| n.setting("height").and_then(Value::number) > Some(0.1))
    });
    photo(&mut s, &mut camera, "face-pulled");
    s.write("-0.1");
    s.key("Return");
    s.until(|n| {
        n.scene
            .nodes()
            .iter()
            .any(|(_, n)| n.setting("height").and_then(Value::number) == Some(-0.1))
    });
    photo(&mut s, &mut camera, "face-pushed");
    assert_eq!(s.now().scene.nodes().len(), 2, "it is the same step");

    run(&mut s, "tool_cut_box");
    let [from, to] = [[-0.45, -0.4, 1.0], [-0.3, 0.3, 1.0]].map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().len() == 3);
    s.go([to[0], to[1] + 40.0]);
    s.until(|_| true);
    s.key("K");
    s.until(|n| n.nodes.len() == 1 && n.parts.len() == 1 && n.scene.nodes().len() == 3);
    let flat = |c: &std::sync::Arc<Node>| {
        c.setting("mode").and_then(Value::text) == Some("face")
            && c.setting("height").and_then(Value::number) == Some(0.0)
    };
    assert_eq!(cuts(&s).iter().filter(|c| flat(c)).count(), 1);
}

/// On the side of a mirrored part that is the image a screw goes along with the hand, by G and by its head.
#[test]
fn a_screw_in_an_image_goes_with_the_hand() {
    let mut s = cube();
    s.window.desk().run("mirror_part", []);
    s.until(|n| n.scene.nodes().len() == 2);
    run(&mut s, "tool_cut_screw");
    let on = at(&mut s, [0.3, 0.1, 1.0]);
    s.go(on);
    s.until(|_| true);
    s.click(on);
    s.until(|n| n.scene.nodes().len() == 3 && n.nodes.len() == 1);
    let center = |s: &Stage| -> [f64; 3] {
        let now = s.now();
        let screw = now
            .scene
            .nodes()
            .iter()
            .find(|(_, n)| *n.kind == *"hardware")
            .unwrap()
            .1;
        screw.setting("center").and_then(Value::numbers).unwrap()
    };
    let was = center(&s);
    // on the image of its head, and from there to the right and back: the screw itself goes the other way
    let [image, to] = [[-0.3, 0.1, 1.0], [-0.2, 0.0, 1.0]].map(|p| at(&mut s, p));
    s.go([image[0] + 1.0, image[1]]);
    s.until(|_| true);
    s.click([image[0] + 1.0, image[1]]);
    s.until(|_| true);
    let near = |s: &Stage| {
        let went: [f64; 3] = std::array::from_fn(|i| center(s)[i] - was[i]);
        let near = went.iter().zip([-0.1, -0.1, 0.0]).all(|(a, b)| (a - b).abs() < 0.02);
        assert!(near, "{went:?}");
    };
    s.key("G");
    s.go([to[0] + 1.0, to[1]]);
    s.until(|_| true);
    s.click([to[0] + 1.0, to[1]]);
    s.until(|_| true);
    near(&s);
    s.key("Ctrl+Z");
    s.until(|_| true);
    assert_eq!(center(&s), was);

    run(&mut s, "tool_shape");
    s.go(image);
    s.until(|_| true);
    s.drag(image, to);
    s.key("Return");
    s.until(|_| true);
    near(&s);
}
