// SPDX-License-Identifier: GPL-3.0-or-later
//! Looking around in the 3D views, with the mouse and the keys.

mod stage;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use orrastra_core::{Args, Desk, Job, Preferences, State, Urgency};
use orrastra_scene::Value;
use orrastra_ui::{Button, Event};
use orrastra_window::Window;
use stage::{Camera, Stage};

/// Presses this button in the view, moves in steps, and lets go.
fn drag(s: &mut Stage, button: Button, from: [f32; 2], by: [f32; 2]) {
    s.go(from);
    s.step(vec![Event::Press(button, 1)]);
    for i in 1..=10 {
        s.go([0, 1].map(|k| from[k] + by[k] * i as f32 / 10.0));
    }
    s.step(vec![Event::Release(button)]);
    s.step(vec![]);
}

fn middle(s: &Stage) -> [f32; 2] {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let is_view = |n: &&(_, orrastra_ui::accesskit::Node)| n.1.label().is_some_and(|l| l.starts_with("3D view"));
    let r = nodes.iter().find(is_view).unwrap().1.bounds().unwrap();
    [(r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0]
}

/// Steps until the views come to rest.
fn rest(s: &mut Stage) {
    std::thread::sleep(std::time::Duration::from_millis(300));
    s.step(vec![]);
    s.step(vec![]);
}

/// On the edge of this face and the top of the only cube. `cube`: as it was added.
fn bevel(s: &mut Stage, cube: &State, face: &str, size: f64) {
    let (object, held) = cube.scene.objects().iter().next().unwrap();
    let cube = held.node().unwrap();
    let edge = format!(
        r#"{{"object": "{object}", "kind": "edge", "of": [{{"shape": "{cube}", "face": "{face}"}},
            {{"shape": "{cube}", "face": "+z"}}]}}"#
    );
    let edge = Value::List([Value::read(&edge).unwrap()].into());
    let before = s.now().version;
    s.window.desk().run("bevel", [("parts", edge), ("size", size.into())]);
    s.until(|n| n.version != before);
}

fn at(s: &Stage, object: usize) -> [f64; 3] {
    let now = s.now();
    let (id, _) = now.scene.objects().iter().nth(object).unwrap();
    orrastra_nodes::places(&now.scene, orrastra_nodes::Time::default())
        .frame(id)
        .unwrap()
        .at
}

#[test]
fn looking_around_never_edits_and_holds_what_is_under_the_mouse() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let (before, m) = (s.now(), middle(&s));
    let was = s.window.look().view().camera;
    let point = was.eye().map(|_| 0.0);
    for button in [Button::Middle, Button::Left] {
        s.held[2] = button == Button::Left; // Alt, for those without a middle button
        for shift in [false, true] {
            s.held[1] = shift;
            drag(&mut s, button, m, [120.0, 40.0]);
        }
    }
    s.held = [false; 3];
    let now = s.window.look().view().camera;
    assert!(now.turn != was.turn && now.place(point)[0] > was.place(point)[0]);
    assert_eq!(s.now().version, before.version);
    assert_eq!(s.now().picked, before.picked);
    // back out of everything: right to left it is as it was
    s.step(vec![Event::Wheel([0.0, -5.0])]);
    assert!(s.window.look().view().camera.distance > now.distance);
    assert_eq!(s.now().version, before.version);
}

/// Zooming in used to creep ever slower toward one point and stop before it.
#[test]
fn the_wheel_goes_close_and_then_through() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.go(middle(&s));
    let start = s.window.look().view().camera;
    let ahead = |s: &mut Stage| {
        let ([from, way], eye) = (start.ray([0.0; 2]), s.window.look().view().camera.eye());
        (0..3).map(|i| (eye[i] - from[i]) * way[i]).sum::<f64>()
    };
    let far = start.distance;
    let mut steps = 0;
    while ahead(&mut s) < far + 3.0 {
        s.step(vec![Event::Wheel([0.0, 3.0])]);
        steps += 1;
        assert!(steps < 200, "stuck at {} of {far}", ahead(&mut s));
    }
}

#[test]
fn a_tool_goes_on_while_the_view_turns() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let (m, start) = (middle(&s), at(&s, 0));
    s.go(m);
    s.key("G");
    s.go([m[0] + 60.0, m[1]]);
    s.until(|_| true);
    let moved = at(&s, 0);
    assert_ne!(moved, start);
    drag(&mut s, Button::Middle, [m[0] + 60.0, m[1]], [80.0, 0.0]);
    s.until(|_| true);
    let still = at(&s, 0);
    let gap = (0..3).map(|i| (still[i] - moved[i]).powi(2)).sum::<f64>().sqrt();
    assert!(gap < 1e-6, "it jumped {gap} m");
    s.go([m[0] + 200.0, m[1]]);
    s.until(|_| true);
    assert_ne!(at(&s, 0), still, "the tool is still at work");
    s.key("Escape");
    s.until(|_| true);
    assert_eq!(at(&s, 0), start);

    // a key that puts the view elsewhere: the tool goes on from there
    for key in ["Num 1", "Num +", "Home"] {
        s.go(m);
        s.key("G");
        s.go([m[0] + 60.0, m[1]]);
        s.until(|_| true);
        let moved = at(&s, 0);
        s.key(key);
        rest(&mut s);
        s.go([m[0] + 61.0, m[1]]);
        s.until(|_| true);
        let now = at(&s, 0);
        let gap = (0..3).map(|i| (now[i] - moved[i]).powi(2)).sum::<f64>().sqrt();
        assert!(gap < 0.1, "{key}: it jumped {gap} m");
        s.key("Escape");
        s.until(|_| true);
    }
}

#[test]
fn a_3d_mouse_moves_the_thing_in_view() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.go(middle(&s));
    let [x, y, far] = s.window.look().view().camera.place([0.0; 3]);
    for (axis, moved) in [(0, 0), (1, 1), (2, 2)] {
        s.push[axis] = 1.0;
        for _ in 0..5 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.step(vec![]);
        }
        s.push = [0.0; 6];
        s.step(vec![]);
        let now = s.window.look().view().camera.place([0.0; 3]);
        // to the right, up, and toward the person
        let by = [now[0] - x, now[1] - y, far - now[2]][moved];
        assert!(by > 0.001, "pushed along {axis} it went {by}");
    }
    assert_eq!(s.now().undo.as_deref(), Some("Add Cube"));
}

#[test]
fn views_come_back_with_the_scene() {
    let file = std::env::temp_dir().join(format!("views-{}.orrastra", std::process::id()));
    let path: Value = file.to_string_lossy().as_ref().into();
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.go(middle(&s));
    s.key("Num 1");
    s.key("Ctrl+Alt+Q");
    rest(&mut s);
    assert_eq!(s.window.look().views.len(), 4);
    let solid = &mut s.window.look().view_mut().solid;
    solid.set("cavity", true.into()).unwrap();
    solid.set("reach", 2.0.into()).unwrap();
    rest(&mut s);
    let solids: Vec<_> = s.window.look().views.iter().map(|v| v.solid.clone()).collect();
    let were: Vec<_> = s.window.look().views.iter().map(|v| v.camera).collect();
    s.window.desk().run("save_scene", [("path", path.clone())]);
    s.until(|n| n.file.is_some() && !n.changed());
    let mut other = Stage::new();
    other.window.desk().run("load_scene", [("path", path)]);
    other.until(|n| n.scene.objects().len() == 1);
    let are: Vec<_> = other.window.look().views.iter().map(|v| v.camera).collect();
    std::fs::remove_file(file).unwrap();
    assert_eq!(are.len(), 4);
    for (are, was) in are.iter().zip(&were) {
        let gap = (0..3).map(|i| (are.eye()[i] - was.eye()[i]).abs()).fold(0.0, f64::max);
        assert!(gap < 1e-6 && are.flat == was.flat, "{are:?} was {was:?}");
    }
    let solid = other.window.look().views.iter().map(|v| v.solid.clone());
    assert_eq!(solid.collect::<Vec<_>>(), solids);
    assert!(!other.now().changed());
}

/// A part with a bevel keeps no view from its looks, and with them nothing comes up behind it.
#[test]
fn a_part_with_a_bevel_is_shown_as_solid_is_set() {
    let mut s = Stage::new();
    s.size = [800.0, 450.0]; // without a card the engine takes over a second for a large view of bevels
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let now = s.now();
    bevel(&mut s, &now, "+x", 0.1);
    s.window.desk().run("select_none", []);
    s.until(|n| n.picked.is_empty());
    rest(&mut s);
    let mut camera = Camera::new(&s);
    let picture = s.step(vec![]);
    let was = camera.whole(&picture, s.size);
    let orrastra_core::Run::Window(run) = orrastra_core::command("set_solid").unwrap().run else {
        panic!("it is about the window");
    };
    let how = [
        ("light", Value::from("matcap")),
        ("matcap", "red wax".into()),
        ("wires", true.into()),
    ];
    let how = how.into_iter().map(|(id, value)| (id.into(), value));
    run(s.window.look(), &how.collect());
    rest(&mut s);
    let picture = s.step(vec![]);
    let now = camera.whole(&picture, s.size);
    camera.save(&mut s, "solid bevel");
    let is_red = |p: &&[u8]| p[0] / 2 > p[1];
    let red = now.chunks(4).filter(is_red).count();
    assert!(red > 5_000, "only {red} pixels are of red wax");
    // left of the cube there is only the ground
    let wide = s.size[0] as usize;
    let ground = |all: &[u8]| -> Vec<u8> {
        let rows = (150..300).flat_map(|y| &all[(y * wide + 60) * 4..(y * wide + 100) * 4]);
        rows.copied().collect()
    };
    assert!(ground(&was) == ground(&now), "something is behind it now");
}

/// The box with how Solid looks shows what counts, and what is set there is seen in the view once the engine draws it.
#[test]
fn solid_options_change_the_view() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.go(middle(&s));
    rest(&mut s);
    let mut camera = Camera::new(&s);
    let wide = s.size[0] as usize;
    // whether the edge of the cube that is nearest is lighter than both sides beside it
    let comes = |camera: &mut Camera, s: &mut Stage, lighter: bool| {
        let began = std::time::Instant::now();
        loop {
            let now = camera.take(s);
            let row = &now[430 * wide * 4..];
            let most = (560..640).map(|x| row[x * 4]).max().unwrap();
            if (most > row[500 * 4].max(row[660 * 4]).saturating_add(20)) == lighter {
                return camera.save(s, if lighter { "solid cavity" } else { "solid usual" });
            }
            assert!(began.elapsed() < stage::PATIENCE, "{lighter} never comes");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    let set = |s: &mut Stage, on: bool| {
        let orrastra_core::Run::Window(run) = orrastra_core::command("solid_options").unwrap().run else {
            panic!("it is about the window");
        };
        run(s.window.look(), &Args::default());
        rest(s);
        assert_eq!(s.says("Ridge"), !on, "only with cavity does it do something");
        s.click_on("Cavity");
        rest(s);
        assert!(s.says("Ridge") == on && s.window.look().view().solid.is("cavity") == on);
        s.key("Escape");
        rest(s);
    };
    set(&mut s, true);
    comes(&mut camera, &mut s, true);
    set(&mut s, false);
    comes(&mut camera, &mut s, false);
    // each ball that can be picked is there, and the view gets its color
    let names = orrastra_render::MATCAPS.iter().map(|ball| ball.name);
    assert!(names.eq(orrastra_core::MATCAPS));
    let orrastra_core::Run::Window(run) = orrastra_core::command("solid_options").unwrap().run else {
        panic!("it is about the window");
    };
    run(s.window.look(), &Args::default());
    rest(&mut s);
    // the list of a setting opens over the box, which stays
    s.click_on("Light");
    rest(&mut s);
    assert!(s.says("matcap") && s.says("Cavity"));
    s.key("Escape");
    rest(&mut s);
    assert!(!s.says("matcap") && s.says("Cavity"), "only the list closes");
    s.click_on("Light");
    rest(&mut s);
    s.click_on("matcap");
    rest(&mut s);
    s.click_on("MatCap red wax");
    let began = std::time::Instant::now();
    loop {
        let now = camera.take(&mut s);
        let side = &now[(430 * wide + 660) * 4..];
        if side[0] / 2 > side[1] {
            break;
        }
        assert!(began.elapsed().as_secs() < 60, "{:?} is no red wax", &side[..3]);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    camera.save(&mut s, "solid matcap");
}

#[test]
fn walking_goes_and_escape_comes_back() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.go(middle(&s));
    let was = s.window.look().view().camera;
    let walk = |s: &mut Stage| {
        s.key("Shift+`");
        s.down = vec!["W".into()];
        for _ in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.step(vec![]);
        }
        s.down.clear();
    };
    walk(&mut s);
    assert_ne!(s.window.look().view().camera.eye(), was.eye());
    s.key("Escape");
    assert_eq!(s.window.look().view().camera, was);
    walk(&mut s);
    s.press();
    s.release();
    let there = s.window.look().view().camera;
    assert_ne!(there.eye(), was.eye());
    assert_eq!(s.now().picked.len(), 1, "the click that ends it picks nothing");
    s.key("Shift+Home");
    assert_eq!(s.window.look().view().camera, was);
}

/// In a town the jump never came: what is ahead was only known a picture later.
#[test]
fn a_jump_while_walking_comes_also_when_the_way_is_found_late() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.go(middle(&s));
    s.key("Shift+`");
    s.until(|_| true);
    let was = s.window.look().view().camera.eye();
    let (goes_on, waits) = std::sync::mpsc::channel::<()>();
    let waits = Arc::new(Mutex::new(waits));
    let jobs = s.window.desk().jobs().clone();
    for _ in 0..jobs.threads() + 2 {
        let waits = waits.clone();
        let wait = move |_: &Arc<Job>| {
            let _ = waits.lock().unwrap().recv();
            Ok(())
        };
        jobs.start("", "Wait", Urgency::ALL[0], wait, |_| {});
    }
    s.key("Space");
    let far = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max);
    assert!(
        far(s.window.look().view().camera.eye(), was) < 1e-9,
        "nobody could look yet"
    );
    drop(goes_on);
    s.until(|_| true);
    let is = s.window.look().view().camera.eye();
    let above = is[2] - 1.6; // where the feet are
    assert!(
        is.map(f64::abs)[..2].iter().all(|x| *x < 1.1) && above.abs() < 1.1,
        "{is:?}"
    );
}

/// Every view is drawn, with all that can lie over it. To look at with ORRASTRA_PICTURES.
#[test]
fn views_side_by_side_are_drawn() {
    let mut s = Stage::new();
    s.hall();
    let mut camera = Camera::new(&s);
    for _ in 0..3 {
        camera.take(&mut s);
    }
    camera.save(&mut s, "one view");
    s.go(middle(&s));
    s.key("Ctrl+Alt+Q");
    rest(&mut s);
    for id in ["toggle_names", "toggle_counts", "toggle_origins", "toggle_xray"] {
        let orrastra_core::Run::Window(run) = orrastra_core::command(id).unwrap().run else {
            panic!("{id}");
        };
        run(s.window.look(), &Args::default());
    }
    let size = s.size;
    // all shapes are there by then; smooth edges would take four views long
    let all = (0..40).map(|_| camera.take(&mut s)).last().unwrap();
    // no quarter is empty
    let [w, h] = size.map(|s| s as usize);
    for (x, y) in [(300, 250), (800, 250), (300, 600), (800, 540)] {
        let colors: std::collections::HashSet<_> = (0..100)
            .flat_map(|i| (0..100).map(move |j| (x + i, y + j)))
            .filter(|(x, y)| *x < w && *y < h)
            .map(|(x, y)| &all[(y * w + x) * 4..][..3])
            .collect();
        assert!(colors.len() > 20, "nothing at {x} {y}");
    }
    camera.save(&mut s, "four views");
    // back to one from the menu, which changes the views while they are drawn
    s.click_on("View");
    s.click_on("One View");
    rest(&mut s);
    assert_eq!(s.window.look().views.len(), 1);
}

/// The three views from the sides only slide. One of them that was left alone could not be turned any more.
#[test]
fn one_view_after_four_can_be_turned() {
    let mut s = Stage::new();
    s.hall();
    s.go(middle(&s));
    rest(&mut s);
    let own = s.window.look().view().camera;
    let [x, y] = middle(&s);
    let over_top = [x - 200.0, y - 100.0];
    // by its key: one's own view comes back, wherever the mouse is
    s.key("Ctrl+Alt+Q");
    s.go(over_top);
    assert!(s.window.look().view().camera.flat);
    s.key("Ctrl+Alt+Q");
    assert_eq!(s.window.look().view().camera, own);
    // the menu keeps the view the mouse was in, and it turns
    s.key("Ctrl+Alt+Q");
    s.go(over_top);
    let orrastra_core::Run::Window(run) = orrastra_core::command("one_view").unwrap().run else {
        panic!("it is about the window");
    };
    run(s.window.look(), &Args::default());
    s.go([x, y]);
    let top = s.window.look().view().camera;
    assert!(top.flat);
    drag(&mut s, Button::Middle, [x, y], [80.0, 40.0]);
    rest(&mut s);
    assert_ne!(s.window.look().view().camera.turn, top.turn);
}

/// One thing left far away by mistake used to make all the others too small to see.
#[test]
fn framing_all_leaves_out_what_is_far_away() {
    let mut s = Stage::new();
    for (i, x) in [1.0, 3.0, 5.0, 5000.0].into_iter().enumerate() {
        s.window.desk().run("add_cube", []);
        s.until(|n| n.scene.objects().len() == i + 1);
        s.window.desk().run("move", [("by", [x, 0.0, 0.0].into())]);
        s.until(|n| n.undo.as_deref().is_some_and(|u| !u.starts_with("Add")));
    }
    s.go(middle(&s));
    s.key("Home");
    rest(&mut s);
    assert!(s.window.look().view().camera.distance < 50.0);
    let said = s.window.desk().notice().unwrap().text;
    assert!(said.contains("so far away"), "{said}");
    s.key("Num .");
    let camera = s.window.look().view().camera;
    assert!((camera.target[0] - 5000.0).abs() < 5.0, "the picked one is not in view");
}

/// Escape used to leave the zoom box waiting: the next box, drawn to pick, zoomed instead.
#[test]
fn escape_ends_the_zoom_box() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.window.desk().run("select_none", []);
    s.until(|n| n.picked.is_empty());
    let (m, was) = (middle(&s), s.window.look().view().camera);
    let corners = [[m[0] - 150.0, m[1] - 150.0], [m[0] + 150.0, m[1] + 150.0]];
    s.go(m);
    s.key("Shift+B");
    s.key("Escape");
    s.drag(corners[0], corners[1]);
    s.until(|n| n.picked.len() == 1);
    assert_eq!(s.window.look().view().camera, was);
    s.key("Shift+B");
    s.drag(corners[0], corners[1]);
    rest(&mut s);
    assert!(s.window.look().view().camera != was, "the box itself zooms");
}

/// Where pictures come slowly, all of a flick can fall between two of them: it did nothing.
#[test]
fn a_flick_between_two_pictures_turns_as_far_as_a_drag() {
    let mut turns = vec![];
    for (between, middle_button) in [(false, true), (true, true), (false, false), (true, false)] {
        let mut s = Stage::new();
        s.go([0.0; 2]);
        let m = middle(&s);
        let button = if middle_button { Button::Middle } else { Button::Left };
        s.held[2] = button == Button::Left;
        s.go(m);
        s.step(vec![Event::Press(button, 1)]);
        s.mouse[0] += 200.0;
        if !between {
            s.step(vec![]);
        }
        s.step(vec![Event::Release(button)]);
        s.step(vec![]);
        turns.push(s.window.look().view().camera.turn);
    }
    assert!(turns.iter().all(|t| (t - turns[0]).abs() < 1e-9), "{turns:?}");
    assert!((turns[0] - orrastra_core::Camera::FIRST.turn).abs() > 0.1);
}

/// While someone drags a number of a large shape, each new one was drawn roughly, then sharply, then the next roughly: it flickered.
/// It stays rough until the hand rests.
#[test]
fn a_heavy_view_does_not_flicker_while_the_hand_goes_on() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("crowd.orrastra");
    let text = r#"{"graph": {"nodes": {
        "box": {"type": "box_mesh", "params": {"size": [0.5, 0.5, 0.5]}},
        "places": {"type": "grid", "params": {"size": [200, 200, 0], "rows": 200, "columns": 200}},
        "crowd": {"type": "instance_on_points"}},
        "links": [{"from": "places", "out": "geometry", "to": "crowd", "in": "points"},
            {"from": "box", "out": "geometry", "to": "crowd", "in": "things"}],
        "objects": {"crowd": {"node": "crowd"}}}}"#;
    std::fs::write(&file, text).unwrap();
    let mut s = Stage::new();
    s.window
        .desk()
        .run("load_scene", [("path", file.to_str().unwrap().into())]);
    s.until(|n| n.scene.objects().len() == 1);
    let mut camera = Camera::new(&s);
    s.window.look().view_mut().camera.distance = 130.0;
    let has_all = |s: &mut Stage| {
        let picture = s.step(vec![]);
        let shape = picture.shown().and_then(|v| Some(v.parts.all.first()?.shape.clone()));
        shape.is_some_and(|shape| !shape.bodies.is_empty() && !shape.partly)
    };
    let began = Instant::now();
    while !has_all(&mut s) {
        assert!(began.elapsed() < stage::PATIENCE, "the shape never came");
        std::thread::sleep(Duration::from_millis(5));
    }
    let (picture, size) = (s.step(vec![]), s.size);
    camera.whole(&picture, size);
    // how much the pixels in the middle differ from their neighbours: a rough picture is a blur
    let detail = |picture: &[u8]| -> u64 {
        let row = |y: usize| (500..900).map(move |x| (y * 1440 + x) * 4);
        let differ = |at: usize| u64::from(picture[at].abs_diff(picture[at + 4]));
        (300..600).flat_map(row).map(differ).sum()
    };
    let mut seen = vec![];
    for value in 0..4 {
        let args = [
            ("node", "places".into()),
            ("param", "columns".into()),
            ("value", Value::from(190 + value)),
        ];
        s.window.desk().run("set_node_param", args);
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(700) {
            // the mouse moves, so the window has something new each time
            s.mouse[0] += if seen.len() % 2 == 0 { 1.0 } else { -1.0 };
            seen.push(detail(&camera.take(&mut s)));
        }
    }
    let sharper = seen.windows(2).filter(|two| two[1] > two[0] * 3 / 2).count();
    assert_eq!(sharper, 0, "{seen:?}");
    let picture = s.step(vec![]);
    let rests = detail(&camera.whole(&picture, size));
    assert!(rests > *seen.iter().max().unwrap() / 2, "{rests}, {seen:?}");
}

/// Smooth edges take the card's time while nothing moves in the view, and letters came three times later when one typed then.
#[test]
fn smooth_edges_wait_for_a_hand_that_types() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let mut camera = Camera::new(&s);
    let late = |camera: &Camera| camera.again.is_none_or(|again| again.as_millis() > 50);
    let began = Instant::now();
    while {
        camera.take(&mut s);
        !late(&camera)
    } {
        // the driver makes the programs of the view first, 50 seconds on a slow machine with other tests beside
        assert!(began.elapsed() < stage::PATIENCE, "it never has all pixels");
        std::thread::sleep(Duration::from_millis(30)); // the engine draws on the same processor here
    }
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(200)); // the view has long been at rest
        s.key("Right");
        camera.take(&mut s);
        assert!(late(&camera), "again after {:?}", camera.again);
    }
}

/// The preferences and the menus say the same thing, and the hand and the words in the bar go by it.
#[test]
fn a_view_moves_as_the_person_prefers() {
    let mut s = Stage::new();
    s.step(vec![]);
    let m = middle(&s);
    let prefer = |s: &mut Stage, id: &str, value: Value| {
        s.window.desk().prefer([Preferences::set(id, value)]);
        s.step(vec![]);
    };
    let moved = |s: &mut Stage, by: [f32; 2]| {
        let was = s.window.look().view().camera;
        drag(s, Button::Middle, m, by);
        let now = s.window.look().view().camera;
        let near = was.distance / now.distance;
        *s.window.look().view_mut() = orrastra_core::View::default();
        (now.turn - was.turn, now.target != was.target, near)
    };
    let (usual, slid, _) = moved(&mut s, [100.0, 0.0]);
    assert!(usual != 0.0 && !slid);
    prefer(&mut s, "turn_speed", 2.0.into());
    assert!((moved(&mut s, [100.0, 0.0]).0 / usual - 2.0).abs() < 1e-6);
    prefer(&mut s, "navigation_ways", "3ds Max".into());
    let (turned, slid, _) = moved(&mut s, [100.0, 0.0]);
    assert!(turned == 0.0 && slid, "there the middle button slides");
    s.go(m);
    let hint = s.find("Mouse and keys").unwrap().0.value().unwrap().to_owned();
    assert!(hint.contains("Middle: move   Alt+Middle: turn"), "{hint}");

    prefer(&mut s, "navigation_ways", "Blender".into());
    s.hold("Ctrl");
    assert!(moved(&mut s, [0.0, -100.0]).2 > 1.1, "up is nearer");
    prefer(&mut s, "zoom_drag", "To the Side".into());
    prefer(&mut s, "zoom_reversed", true.into());
    assert!(moved(&mut s, [100.0, 0.0]).2 < 0.9, "to the side, and turned round");
    s.hold("");

    prefer(&mut s, "turn_step", 90.0.into());
    prefer(&mut s, "flat_from_sides", false.into());
    let was = s.window.look().view().camera.turn;
    s.key("Num 4");
    assert!((s.window.look().view().camera.turn - was).abs() > 1.5);
    s.key("Num 1");
    assert!(!s.window.look().view().camera.flat);

    s.click_on("Navigate");
    s.click_on("Zoom to Mouse");
    assert!(
        !s.window.desk().preferences().is("zoom_to_mouse"),
        "the menu changes the same"
    );

    s.key("Ctrl+,");
    s.click_on("Search preferences and keys");
    s.write("3D mouse");
    s.click_on("3D Mouse Slides Reversed Y");
    assert_eq!(
        s.window.look().navigation.puck.reversed,
        [false, true, false, false, false]
    );
    Camera::new(&s).save(&mut s, "3D mouse");

    let desk = Desk::open(|| {});
    desk.prefer([Preferences::set("turn_step", 90.0.into())]);
    let mut next = Window::new(desk);
    assert_eq!(next.look().navigation.turn_step, 90.0, "from the start");
}

/// What is made or undone where the person doesn't look is told. What they see needs no word.
#[test]
fn what_happens_out_of_sight_is_told() {
    let mut s = Stage::new();
    let said = |s: &Stage| s.window.desk().notice().map_or(String::new(), |n| n.text.to_string());
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    assert_eq!(said(&s), "");
    s.window.desk().run("move", [("by", [1.0, 0.0, 0.0].into())]);
    s.until(|_| true);
    s.key("Ctrl+Z");
    s.until(|n| n.redo.is_some());
    assert!(said(&s).starts_with("Undid"), "{}", said(&s));

    s.window.look().view_mut().camera.target = [500.0, 0.0, 0.0];
    s.key("Ctrl+Shift+Z");
    s.until(|n| n.redo.is_none());
    assert_eq!(said(&s), "Cube is outside the view. Num . goes there");
    s.window.desk().run("add_cone", []);
    s.until(|n| n.scene.objects().len() == 2);
    assert_eq!(said(&s), "Cone is outside the view. Num . goes there");
}

/// Four views become one while a shape that never comes is still looked for.
#[test]
fn views_can_go_while_something_is_looked_for() {
    let text = r#"{"format": {"name": "orrastra-scene", "version": 2}, "graph": {
        "nodes": {"a": {"type": "bevel"}, "b": {"type": "field_box"}},
        "objects": {"Far": {"node": "b", "location": [900, 700, 500]}, "Thing": {"node": "a"}}}}"#;
    let path = std::env::temp_dir().join(format!("orrastra-sight-{}.orrastra", std::process::id()));
    orrastra_scene::save(&orrastra_scene::Scene::read(text).unwrap(), &path, Default::default()).unwrap();
    let mut s = Stage::new();
    s.window.desk().open_now(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    s.until(|n| n.scene.objects().len() == 2);
    s.key("Ctrl+Alt+Q");
    for view in &mut s.window.look().views {
        view.camera.target = [-9000.0, 0.0, 0.0];
    }
    let args = [("objects", "Far,Thing".into()), ("by", [1.0, 0.0, 0.0].into())];
    s.window.desk().run("move", args);
    s.until(|n| n.undo.is_some());
    s.key("Ctrl+Z");
    s.until(|n| n.redo.is_some());
    s.click_on("View");
    s.click_on("One View");
    assert_eq!(s.window.look().views.len(), 1);
}

/// The view goes along one picture later, when the hand has moved on.
#[test]
fn a_tool_goes_as_far_in_a_view_that_follows() {
    let ends = [(false, 1), (true, 1), (true, 10)].map(|(follows, moves)| {
        let mut s = Stage::new();
        s.window.desk().run("add_cube", []);
        s.until(|n| n.scene.objects().len() == 1);
        let m = middle(&s);
        s.go(m);
        if follows {
            s.key("Shift+Num .");
        }
        s.key("G");
        for i in 1..=moves {
            s.go([m[0] + 120.0 * i as f32 / moves as f32, m[1]]);
            while s.window.desk().behind() {
                std::thread::yield_now();
            }
        }
        s.until(|_| true);
        at(&s, 0)
    });
    let near = |end: &[f64; 3]| (0..3).all(|i| (end[i] - ends[0][i]).abs() < 1e-3);
    assert!(ends[0][0] > 0.1 && ends.iter().all(near), "{ends:?}");
}

/// The mouse was in the view below before the drag had begun, and that one turned.
#[test]
fn a_flick_out_of_a_view_turns_that_view() {
    for (alt, button) in [(true, Button::Left), (true, Button::Middle), (false, Button::Middle)] {
        let mut s = Stage::new();
        s.key("Ctrl+Alt+Q");
        s.go([900.0, 300.0]);
        let look = s.window.look();
        let (at, was) = (look.at, look.views.clone());
        s.held[2] = alt;
        s.step(vec![Event::Press(button, 1)]);
        s.go([900.0, 560.0]);
        s.go([900.0, 600.0]);
        s.step(vec![Event::Release(button)]);
        let views = &s.window.look().views;
        let moved: Vec<_> = (0..4).filter(|i| views[*i].camera != was[*i].camera).collect();
        assert_eq!(moved, [at], "Alt {alt}, {button:?}");
    }
}

#[test]
fn a_view_that_looks_through_what_it_follows_stays_in_it() {
    let mut s = Stage::new();
    s.window.desk().run("add_empty", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.go(middle(&s));
    s.key("Shift+Num .");
    s.key("Num 0");
    s.until(|_| true);
    s.window.desk().run("move", [("by", [3.0, 0.0, 0.0].into())]);
    while at(&s, 0)[0] != 3.0 || s.window.desk().behind() {
        std::thread::yield_now();
    }
    s.step(vec![]);
    let eye = s.window.look().view().camera.eye();
    assert!((eye[0] - 3.0).abs() < 1e-6, "{eye:?}");
}

/// Views were kept that could not be read again: a box in a box in a box, and framing in a window with no room for a view.
#[test]
fn a_view_stays_one_that_can_be_kept() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let m = middle(&s);
    s.go(m);
    s.key("Num 1");
    let reads = |s: &mut Stage, what: &str| {
        s.until(|_| true);
        let c = s.window.look().view().camera;
        let kept = orrastra_core::Camera::read(&c.write()).is_some();
        assert!(kept && c.eye().iter().all(|x| x.is_finite()), "{what}: {c:?}");
    };
    for _ in 0..12 {
        s.key("Shift+B");
        s.drag(m, [m[0] + 12.0, m[1] + 10.0]);
        rest(&mut s);
    }
    reads(&mut s, "boxes");
    s.size = [200.0, 100.0];
    s.go([60.0, 60.0]);
    s.key("Home");
    rest(&mut s);
    reads(&mut s, "no room");
}

#[test]
fn a_locked_view_does_not_turn() {
    let mut s = Stage::new();
    s.key("Ctrl+Alt+Q");
    s.go([500.0, 600.0]);
    let was = s.window.look().view().clone();
    assert!(was.locked);
    for key in ["Num 4", "Num 8", "Shift+Num 4", "Shift+`"] {
        s.key(key);
        rest(&mut s);
        let now = s.window.look().view();
        assert_eq!((now.camera, now.locked), (was.camera, true), "{key}");
    }
}

/// Where a point of the world is in the picture of the camera that is looked through: 0 to 1, from the left and from the top.
fn in_frame(s: &mut Stage, at: [f64; 3]) -> [f64; 2] {
    let camera = s.window.look().view().camera;
    let is_view = |l: &str| l.starts_with("3D view");
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let view = nodes.iter().find(|n| n.1.label().is_some_and(is_view)).unwrap();
    let view = view.1.bounds().unwrap();
    let (_, frame) = s.find("The camera's picture").expect("a frame around the picture");
    let from: [f64; 3] = std::array::from_fn(|k| at[k] - camera.eye()[k]);
    let [x, y, back] = camera.axes().map(|a| (0..3).map(|k| a[k] * from[k]).sum::<f64>());
    let pixels = view.height() / 2.0 / camera.spread / -back;
    let (x, y) = (
        (view.x0 + view.x1) / 2.0 + x * pixels,
        (view.y0 + view.y1) / 2.0 - y * pixels,
    );
    let [left, top, wide, high] = [frame.x, frame.y, frame.w, frame.h].map(f64::from);
    [(x - left) / wide, (y - top) / high]
}

#[test]
fn a_view_through_a_camera_shows_its_picture_and_cuts_with_it() {
    let mut s = Stage::new();
    let aim = |s: &Stage, name: &str, eye: [f64; 3], fov: f64| {
        s.window.desk().run("create_camera", [("name", name.into())]);
        let to: [(&str, Value); 4] = [
            ("camera", name.into()),
            ("eye", eye.into()),
            ("aim", [0.0, 0.0, 1.0].into()),
            ("fov", fov.into()),
        ];
        s.window.desk().run("aim_camera", to);
    };
    aim(&s, "Side", [10.0, 0.0, 1.0], 30.0);
    aim(&s, "Front", [0.0, -10.0, 1.0], 40.0);
    s.window
        .desk()
        .run("cut_to_camera", [("camera", "Side".into()), ("frame", 2.0.into())]);
    s.until(|n| n.scene.objects().len() == 2);
    s.go(middle(&s));
    s.key("Num 0");
    s.until(|_| true);
    let near = |a: [f64; 2], b: [f64; 2]| (0..2).all(|k| (a[k] - b[k]).abs() < 2e-3);
    let high = 10.0 * 20f64.to_radians().tan(); // from the middle to the top edge
    for (at, is) in [
        ([0.0, 0.0, 1.0], [0.5, 0.5]),
        ([0.0, 0.0, 1.0 + high], [0.5, 0.0]),
        ([high * 16.0 / 9.0, 0.0, 1.0 - high], [1.0, 1.0]),
    ] {
        let seen = in_frame(&mut s, at);
        assert!(near(seen, is), "{at:?}: {seen:?}");
    }

    // the other one from the cut on
    s.key("Right");
    s.key("Right");
    s.until(|_| true);
    let eye = s.window.look().view().camera.eye();
    assert!((eye[0] - 10.0).abs() < 1e-6, "{eye:?}");
    let high = 10.0 * 15f64.to_radians().tan();
    let top = in_frame(&mut s, [0.0, 0.0, 1.0 + high]);
    assert!(near(top, [0.5, 0.0]), "{top:?}");

    // a picture of another shape is all in the view
    let now = s.now();
    let mut all = now.scene.objects().iter();
    let (_, side) = all.find(|(id, _)| &**now.scene.label(id) == "Side").unwrap();
    let node = Value::from(&**side.node().unwrap());
    for (param, to) in [("width", 1000), ("height", 2000)] {
        let set = [
            ("node", node.clone()),
            ("param", param.into()),
            ("value", Value::Int(to)),
        ];
        s.window.desk().run("set_node_param", set);
    }
    s.until(|_| true);
    let (view, (_, frame)) = (middle(&s), s.find("The camera's picture").unwrap());
    assert!((frame.h / frame.w - 2.0).abs() < 1e-2, "{frame:?}");
    assert!((frame.middle()[1] - view[1]).abs() < 1.0 && frame.y > 0.0, "{frame:?}");

    // renders make only what is in a box, until it is taken away
    let at = |x: f32, y: f32| [frame.x + frame.w * x, frame.y + frame.h * y];
    s.go(view);
    s.key("Ctrl+B");
    s.drag(at(0.25, 0.5), at(1.2, 0.75));
    s.until(|n| *n.scene.render_setting("region") == true.into());
    for (id, wants) in [
        ("region_x0", 0.25),
        ("region_y0", 0.5),
        ("region_x1", 1.0),
        ("region_y1", 0.75),
    ] {
        let is = s.now().scene.render_setting(id).number().unwrap();
        assert!((is - wants).abs() < 0.01, "{id} {is}");
    }
    Camera::new(&s).save(&mut s, "camera");
    s.key("Ctrl+Alt+B");
    s.until(|n| *n.scene.render_setting("region") == false.into());
}

/// The key moved whatever was picked to the eye, and people lost their part.
#[test]
fn the_camera_comes_to_the_view_and_the_picked_part_stays() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.go(middle(&s));
    s.key("Ctrl+Alt+Num 0");
    s.until(|_| true);
    let stands = at(&s, 0);
    assert_eq!(stands, [0.0, 0.0, 0.5], "without a camera nothing moves");
    // one that is shaken stands elsewhere than its object
    s.window.desk().run("create_camera", [("shot", "portrait".into())]);
    s.until(|n| n.scene.objects().len() == 2);
    s.window.desk().run("select", [("objects", "Cube".into())]);
    s.until(|n| n.scene.label(n.active.as_ref().unwrap()) == &"Cube".into());
    s.key("Num 3");
    rest(&mut s);
    let eye = s.window.look().view().camera.eye();
    s.key("Ctrl+Alt+Num 0");
    let began = std::time::Instant::now();
    while s.window.look().view().through.is_none() {
        assert!(began.elapsed() < stage::PATIENCE, "it never looks through the camera");
        s.step(vec![]);
        std::thread::yield_now();
    }
    s.until(|_| true);
    let now = s.window.look().view().camera.eye();
    assert!((0..3).all(|k| (now[k] - eye[k]).abs() < 1e-3), "{now:?} is not {eye:?}");
    assert_eq!(of(&s, "Cube"), stands);
}

/// Where the object of this name stands.
fn of(s: &Stage, name: &str) -> [f64; 3] {
    let now = s.now();
    let mut all = now.scene.objects().iter();
    at(s, all.position(|(id, _)| **now.scene.label(id) == *name).unwrap())
}

/// What the settings of its nodes don't tell the size of was filmed as if it were a meter large and stood in the middle.
#[test]
fn a_new_camera_shows_what_is_there() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.window.desk().run("add_step", [("type", "field_array".into())]);
    s.window.desk().run("move", [("by", [40.0, 0.0, 0.0].into())]);
    s.until(|n| n.scene.nodes().len() == 2);
    s.go(middle(&s));
    s.key("F3");
    s.write("camera");
    s.key("Return");
    s.until(|_| true);
    s.key("Return");
    s.until(|n| n.scene.objects().len() == 2);
    let eye = of(&s, "Camera");
    assert!((eye[0] - 40.0).abs() < 15.0, "{eye:?} is not before what stands at 40");
}

#[test]
fn a_camera_is_picked_by_its_lines_and_shows_its_numbers_and_guides() {
    let mut s = Stage::new();
    s.window.desk().run("create_camera", [("name", "Side".into())]);
    s.until(|n| n.scene.objects().len() == 1);
    s.go(middle(&s));
    s.key("Num .");
    rest(&mut s);
    s.window.desk().run("select_none", []);
    s.until(|n| n.picked.is_empty());
    let camera = s.window.look().view().camera;
    let (m, eye) = (middle(&s), at(&s, 0));
    let from: [f64; 3] = std::array::from_fn(|k| eye[k] - camera.eye()[k]);
    let [x, y, back] = camera.axes().map(|a| (0..3).map(|k| a[k] * from[k]).sum::<f64>());
    let bounds = s.find("3D view, 1 objects").or_else(|| s.find("3D view, 0 objects"));
    let high = f64::from(bounds.expect("a view").1.h) / 2.0 / camera.spread / -back;
    s.click([m[0] + (x * high) as f32, m[1] - (y * high) as f32]);
    s.until(|n| n.picked.len() == 1);

    s.key("Num 0");
    s.until(|_| true);
    for (search, label) in [("sensor width", "Sensor Width"), ("thirds", "Thirds")] {
        s.click_on("Filter settings");
        s.key("Ctrl+A");
        s.write(search);
        s.until(|_| true);
        assert!(s.find(label).is_some(), "no {label}");
    }
    s.click_on("Thirds");
    s.until(|n| orrastra_core::Viewing::of(&n.scene).is("thirds"));
    Camera::new(&s).save(&mut s, "camera-guides");
}

/// After an undo the view of a beveled part stayed in few pixels for 3 seconds, as if a hand went on: work that came in drew
/// the window anew.
#[test]
fn a_view_gets_all_its_pixels_while_only_work_comes_in() {
    let mut s = Stage::new();
    s.size = [800.0, 450.0]; // without a card the engine takes over a second for a large view of bevels
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let now = s.now();
    for (i, face) in ["+x", "-x", "+y"].into_iter().enumerate() {
        bevel(&mut s, &now, face, 0.1 + 0.05 * i as f64);
    }
    let mut camera = Camera::new(&s);
    let (picture, size) = (s.step(vec![]), s.size);
    camera.whole(&picture, size);
    // its finer shapes may still be on the way
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(1) {
        camera.take(&mut s);
    }
    camera.whole(&s.step(vec![]), size);
    // a change that no hand is on, as an undo or a script makes one
    let now = s.now();
    let mut steps = now.scene.nodes().iter().filter(|(_, n)| &*n.kind == "field_edge_bevel");
    let step = steps.next().unwrap().0.clone();
    let args = [
        ("node", Value::from(&*step)),
        ("param", "size".into()),
        ("value", Value::from(0.2)),
    ];
    s.window.desk().run("set_node_param", args);
    // no hand: the window is drawn anew all the time, as while something is worked out. How long a picture takes is the card's matter,
    // but one has to come, and the view stays as it is then
    let (began, mut rough) = (Instant::now(), Instant::now());
    while rough.elapsed() < Duration::from_secs(3) {
        camera.take(&mut s);
        if !camera.view_sharpens() {
            rough = Instant::now();
        }
        assert!(began.elapsed() < stage::PATIENCE, "it stays in few pixels");
        std::thread::sleep(Duration::from_millis(20));
    }
}
