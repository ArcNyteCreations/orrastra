// SPDX-License-Identifier: GPL-3.0-or-later
//! Looking around in the 3D views, with the mouse and the keys.

mod stage;

use orrastra_core::Args;
use orrastra_scene::Value;
use orrastra_ui::{Button, Event};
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

fn at(s: &Stage, object: usize) -> [f64; 3] {
    let now = s.now();
    let (id, _) = now.scene.objects().iter().nth(object).unwrap();
    now.scene.frame(id).unwrap().at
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
    assert!(!other.now().changed());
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
    let picture = s.step(vec![]);
    let size = s.size;
    let all = camera.whole(&picture, size);
    // no quarter is empty
    let [w, h] = size.map(|s| s as usize);
    for (x, y) in [(300, 250), (800, 250), (300, 600), (800, 600)] {
        let colors: std::collections::HashSet<_> = (0..100)
            .flat_map(|i| (0..100).map(move |j| (x + i, y + j)))
            .filter(|(x, y)| *x < w && *y < h)
            .map(|(x, y)| &all[(y * w + x) * 4..][..3])
            .collect();
        assert!(colors.len() > 20, "nothing at {x} {y}");
    }
    camera.save(&mut s, "four views");
}

#[test]
fn a_view_that_takes_long_is_rough_at_first_and_whole_at_rest() {
    let mut s = Stage::new();
    s.hall();
    s.size = [640.0, 400.0]; // so small that nothing at all is drawn quickly here too
    (s.window.look().sidebar, s.window.look().view_mut().grid) = (false, false);
    s.window.look().view_mut().camera.go([0.0, 0.0, 500.0]); // nothing is in sight, but the card gets every shape
    let mut camera = Camera::new(&s);
    let (away, size) = (s.step(vec![]), s.size);
    camera.whole(&away, size);
    s.window.look().view_mut().camera.go([0.0, 0.0, -500.0]);
    let close = s.step(vec![]);
    let first = camera.take(&mut s);
    let whole = camera.whole(&close, size);
    let new = Camera::new(&s).whole(&close, size);
    // only the view: words and buttons are none of this
    let view = |all: &[u8]| -> Vec<u8> {
        let row = |y: usize| (y * size[0] as usize + 100) * 4..(y * size[0] as usize + 400) * 4;
        (150..300).flat_map(|y| all[row(y)].to_vec()).collect()
    };
    assert!(view(&first) != view(&whole), "it was drawn whole at once");
    assert!(view(&new) == view(&whole), "at rest it is not the whole picture");
}
