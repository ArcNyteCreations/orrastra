// SPDX-License-Identifier: GPL-3.0-or-later
//! Landing on what is under the pointer, by hand: with a tool, the 3D cursor and the work plane, and the arrows in the view.

mod stage;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use orrastra_core::{Aim, Desk, Script, State};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Matrix, Name, Scene, V3, Value, minus};
use orrastra_ui::{Button, Event, Rect, rect};
use stage::{Camera, Stage};

fn view(s: &Stage) -> Rect {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let is_view = |n: &&(_, orrastra_ui::accesskit::Node)| n.1.label().is_some_and(|l| l.starts_with("3D view"));
    let r = nodes.iter().find(is_view).unwrap().1.bounds().unwrap();
    // the tree counts in pixels, the mouse in points
    let [x, y, w, h] = [r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0].map(|x| x as f32 / s.scale);
    rect(x, y, w, h)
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

fn frame(scene: &Scene, label: &str) -> Matrix {
    let id: Name = scene.called(label).next().unwrap().clone();
    places(scene, Time::first(scene)).frame(&id).unwrap()
}

fn far(a: V3, b: V3) -> f64 {
    minus(a, b).iter().map(|x| x * x).sum::<f64>().sqrt()
}

/// A plate that is turned and sized unevenly, and a small cube beside it, which is picked.
fn two(s: &mut Stage) {
    if std::env::var_os("ORRASTRA_PICTURES").is_some() {
        s.scale = 2.0;
    }
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    desk.run("scale", [("by", [2.0, 1.1, 0.4].into())]);
    desk.run("rotate", [("by", [0.0, -14.0, 25.0].into())]);
    desk.run("add_cube", []);
    desk.run("scale", [("by", [0.5; 3].into())]);
    desk.run("move", [("by", [0.6, -2.2, 0.0].into())]);
    s.until(|n| n.scene.objects().len() == 2 && frame(&n.scene, "Cube.001").at[1] < -2.0);
    s.go(view(s).middle());
    s.key("Home");
    let mut was = s.window.look().view().camera;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(30));
        s.step(vec![]);
        let now = s.window.look().view().camera;
        if std::mem::replace(&mut was, now) == now {
            break;
        }
    }
}

/// A corner of a cube of one meter that stands on its origin or around it: as its shape has it.
fn corner(s: &Stage, label: &str, signs: V3) -> V3 {
    let now = s.now();
    let id = now.scene.called(label).next().unwrap().clone();
    let node = now.scene.objects().get(&id).unwrap().node().unwrap().clone();
    let node = now.scene.nodes().get(&node).unwrap();
    let three = |name: &str| node.setting(name).unwrap().numbers::<3>().unwrap();
    let (size, center) = (three("size"), three("center"));
    let own = std::array::from_fn(|i| center[i] + signs[i] * size[i] / 2.0);
    frame(&now.scene, label).point(own)
}

/// Goes there and waits until it is known what is there.
fn over(s: &mut Stage, p: V3) -> [f32; 2] {
    let to = at(s, p);
    s.go([to[0] + 3.0, to[1] + 2.0]);
    for _ in 0..40 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    [to[0] + 3.0, to[1] + 2.0]
}

fn photo(s: &mut Stage, camera: &mut Camera, name: &str) {
    if std::env::var_os("ORRASTRA_PICTURES").is_none() {
        return;
    }
    for _ in 0..4 {
        let picture = s.step(vec![]);
        camera.whole(&picture, s.size);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    camera.save(s, name);
}

/// Takes a tool by its button.
fn hand(s: &mut Stage, tool: &str) {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let mut all = nodes
        .iter()
        .filter(|n| n.1.label().is_some_and(|l| l.starts_with(tool)));
    let r = all.next().unwrap_or_else(|| panic!("no {tool}")).1.bounds().unwrap();
    let middle = [r.x0 + r.x1, r.y0 + r.y1].map(|x| x as f32 / 2.0 / s.scale);
    s.click(middle);
}

const TOP: V3 = [1.0, -1.0, 1.0];

#[test]
fn a_drag_lands_on_the_corner_of_another_object() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let target = corner(&s, "Cube", TOP);
    let was = frame(&s.now().scene, "Cube.001").at;
    let mine = corner(&s, "Cube.001", [-1.0, -1.0, 1.0]);
    s.go(view(&s).middle());
    s.key("Shift+Tab");
    assert!(s.window.look().handling.snapping.on);
    // this corner, on that one
    s.key("G");
    s.key("B");
    let on = over(&mut s, mine);
    photo(&mut s, &mut camera, "snap-choose-base");
    // it stands still while a place on it is chosen, so what is there is known soon
    for _ in 0..20 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(frame(&s.now().scene, "Cube.001").at, was);
    }
    s.click(on);
    let on = over(&mut s, target);
    photo(&mut s, &mut camera, "snap-corner");
    s.click(on);
    s.until(|n| frame(&n.scene, "Cube.001").at != was);
    let now = corner(&s, "Cube.001", [-1.0, -1.0, 1.0]);
    assert!(far(now, target) < 1e-12, "{now:?} is not {target:?}");
    // one step, and back
    s.key("Ctrl+Z");
    s.until(|n| frame(&n.scene, "Cube.001").at == was);
    // along Z only: as high as the corner, and nothing else
    s.key("G");
    s.key("Z");
    let on = over(&mut s, target);
    photo(&mut s, &mut camera, "snap-lock");
    s.click(on);
    s.until(|n| frame(&n.scene, "Cube.001").at != was);
    let now = frame(&s.now().scene, "Cube.001").at;
    assert_eq!(now[..2], was[..2]);
    let level = |signs| (corner(&s, "Cube.001", signs)[2] - target[2]).abs() < 1e-12;
    assert!(level(TOP) || level([1.0, 1.0, -1.0]) || (now[2] - target[2]).abs() < 1e-12);
    // given up in the middle of it, all is back
    s.key("Ctrl+Z");
    s.until(|n| frame(&n.scene, "Cube.001").at == was);
    s.key("G");
    over(&mut s, target);
    s.key("Escape");
    s.until(|n| frame(&n.scene, "Cube.001").at == was && n.redo.is_some());
}

/// O takes what stands near along, and the wheel says how near while it does.
#[test]
fn what_is_near_comes_along_while_o_is_on() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let places = |s: &Stage| ["Cube.001", "Cube"].map(|label| frame(&s.now().scene, label).at);
    let was = places(&s);
    s.go(view(&s).middle());
    s.key("G");
    s.key("O");
    // both are some 2.3 meters apart, and it begins with one
    let from = view(&s).middle();
    s.go([from[0] + 60.0, from[1]]);
    s.until(|n| frame(&n.scene, "Cube.001").at != was[0]);
    assert_eq!(places(&s)[1], was[1]);
    let looks = s.window.look().view().camera;
    for _ in 0..16 {
        s.step(vec![Event::Wheel([0.0, 1.0])]);
    }
    s.until(|n| frame(&n.scene, "Cube").at != was[1]);
    assert_eq!(s.window.look().view().camera, looks);
    photo(&mut s, &mut camera, "pull-along");
    s.key("Return");
    s.until(|n| n.last.as_ref().is_some_and(|l| l.command.id == "move"));
    let by = |i: usize| far(places(&s)[i], was[i]);
    assert!(by(1) > 0.05 * by(0) && by(1) < 0.9 * by(0), "{} {}", by(0), by(1));
    // one step, and the next time the near ones stay again
    s.key("Ctrl+Z");
    s.until(|n| frame(&n.scene, "Cube").at == was[1] && frame(&n.scene, "Cube.001").at == was[0]);
    s.key("G");
    s.go([from[0] - 60.0, from[1]]);
    s.until(|n| frame(&n.scene, "Cube.001").at != was[0]);
    assert_eq!(places(&s)[1], was[1]);
    s.key("Escape");
}

/// Quick hands: the click comes before it is known what is there, and lands there all the same.
#[test]
fn a_quick_click_lands_too() {
    let mut s = Stage::new();
    two(&mut s);
    let target = corner(&s, "Cube", TOP);
    let was = frame(&s.now().scene, "Cube.001").at;
    s.go(view(&s).middle());
    s.key("Shift+Tab");
    s.key("G");
    let to = at(&mut s, target);
    s.click(to);
    s.go([to[0] - 200.0, to[1] + 100.0]);
    s.until(|n| frame(&n.scene, "Cube.001").at != was);
    let signs = [-1.0, 1.0];
    let all = signs.map(|x| signs.map(|y| signs.map(|z| corner(&s, "Cube.001", [x, y, z]))));
    let near = |p: &V3| far(*p, target) < 1e-12;
    let origin = frame(&s.now().scene, "Cube.001").at;
    assert!(
        all.iter().flatten().flatten().any(near) || near(&origin),
        "{all:?} {target:?}"
    );
}

#[test]
fn the_cursor_and_the_work_plane_go_on_what_is_clicked() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let target = corner(&s, "Cube", TOP);
    // Shift and the right button: no menu, and the cursor is there, in one step however far it was dragged
    let on = over(&mut s, target);
    s.hold("Shift");
    s.step(vec![Event::Press(Button::Right, 1)]);
    s.go([on[0] - 40.0, on[1]]);
    s.go(on);
    s.step(vec![Event::Release(Button::Right)]);
    s.hold("");
    let is_there = |n: &State| n.scene.cursor().is_some_and(|(at, _)| far(at, target) < 1e-12);
    s.until(is_there);
    assert!(!s.window.ui.something_open());
    s.key("Ctrl+Z");
    s.until(|n| n.scene.cursor().is_none_or(|(at, _)| at == [0.0; 3]));

    // given up while the button is down it is where it was, and Escape again gives the Select tool
    hand(&mut s, "Cursor Tool");
    over(&mut s, target);
    s.press();
    s.until(is_there);
    s.key("Escape");
    s.release();
    s.until(|n| n.scene.cursor().is_none_or(|(at, _)| at == [0.0; 3]));
    assert!(s.window.look().tool.is_some());
    s.key("Escape");
    assert!(s.window.look().tool.is_none());

    // the work plane, on the upper face: its middle is a place too
    s.key("Shift+W");
    let place = frame(&s.now().scene, "Cube");
    let (a, b) = (
        corner(&s, "Cube", [1.0, 1.0, 1.0]),
        corner(&s, "Cube", [-1.0, -1.0, 1.0]),
    );
    let middle = std::array::from_fn(|i| 0.5 * (a[i] + b[i]));
    let on = over(&mut s, middle);
    photo(&mut s, &mut camera, "plane-choose");
    s.click(on);
    s.until(|n| n.scene.plane().is_some());
    let (zero, degrees) = s.now().scene.plane().unwrap();
    assert!(far(zero, middle) < 1e-12, "{zero:?} is not {middle:?}");
    let out = orrastra_scene::turned(degrees).map(|row| row[2]);
    for way in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        let way = place.way(way);
        let along: f64 = (0..3).map(|i| way[i] * out[i]).sum();
        assert!(along.abs() < 1e-9, "{along}");
    }
    // what is moved without a lock stays in it, and what is new stands on it
    let above = |s: &Stage, label: &str| {
        let at = minus(frame(&s.now().scene, label).at, zero);
        (0..3).map(|i| at[i] * out[i]).sum::<f64>()
    };
    let (was, high) = (frame(&s.now().scene, "Cube.001").at, above(&s, "Cube.001"));
    let middle = view(&s).middle();
    s.go(middle);
    s.key("G");
    s.go([middle[0] + 60.0, middle[1] + 30.0]);
    photo(&mut s, &mut camera, "plane-move");
    s.key("Return");
    s.until(|n| frame(&n.scene, "Cube.001").at != was);
    assert!((above(&s, "Cube.001") - high).abs() < 1e-9);
    s.window.desk().run("add_cylinder", []);
    s.until(|n| n.scene.objects().len() == 3);
    let axis = frame(&s.now().scene, "Cylinder").way([0.0, 0.0, 1.0]);
    assert!((0..3).map(|i| axis[i] * out[i]).sum::<f64>() > 0.999_999);
    photo(&mut s, &mut camera, "plane-new-shape");
    s.key("Ctrl+Shift+W");
    s.until(|n| n.scene.plane().is_none());
}

#[test]
fn arrows_and_rings_are_taken_by_the_mouse() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let was = frame(&s.now().scene, "Cube.001");
    s.key("W");
    for (tool, name) in [
        ("Rotate Tool", "handles-rotate"),
        ("Scale Tool", "handles-scale"),
        ("Transform Tool", "handles-all"),
        ("Move Tool", "handles-move"),
    ] {
        hand(&mut s, tool);
        photo(&mut s, &mut camera, name);
    }
    // along the arrow of X, in points as long on any screen
    let zero = at(&mut s, was.at);
    let seen = s.window.look().view().camera;
    let points = f64::from(view(&s).h) / 2.0;
    let long = 60.0 / points * seen.half_at(was.at);
    let on = |s: &mut Stage, i: usize| {
        let to = std::array::from_fn(|k| was.at[k] + if k == i { long } else { 0.0 });
        at(s, to)
    };
    let from = on(&mut s, 0);
    assert!((from[0] - zero[0]).hypot(from[1] - zero[1]) > 20.0);
    s.go(from);
    s.press();
    let to = [0, 1].map(|k| from[k] + 1.5 * (from[k] - zero[k]));
    s.go([from[0] + 9.0, from[1]]);
    s.go(to);
    s.release();
    s.until(|n| frame(&n.scene, "Cube.001").at != was.at);
    let now = frame(&s.now().scene, "Cube.001").at;
    assert!(now[0] - was.at[0] > 0.1 && now[1..] == was.at[1..], "{now:?}");
    s.key("Ctrl+Z");
    s.until(|n| frame(&n.scene, "Cube.001").at == was.at);
    // a click on it, and a number
    let from = on(&mut s, 2);
    s.click(from);
    s.go([from[0] + 80.0, from[1] - 50.0]);
    for key in ["1", ".", "5"] {
        s.write(key);
    }
    photo(&mut s, &mut camera, "handles-typed");
    s.key("Return");
    let up = [was.at[0], was.at[1], was.at[2] + 1.5];
    s.until(|n| far(frame(&n.scene, "Cube.001").at, up) < 1e-12);
    s.key("Ctrl+Z");
    s.until(|n| frame(&n.scene, "Cube.001").at == was.at);
    // a click that nothing follows changes nothing
    s.click(from);
    s.key("Escape");
    for _ in 0..5 {
        s.step(vec![]);
    }
    assert_eq!(frame(&s.now().scene, "Cube.001").at, was.at);
    // with the Select tool, a drag on what is picked moves it
    s.key("W");
    let from = over(&mut s, was.at);
    s.press();
    s.go([from[0] + 30.0, from[1]]);
    s.go([from[0] + 60.0, from[1]]);
    s.release();
    s.until(|n| frame(&n.scene, "Cube.001").at != was.at);
}

fn pick(s: &mut Stage, label: &str) {
    let id = s.now().scene.called(label).next().unwrap().clone();
    let objects = orrastra_scene::Value::Text(id.clone());
    s.window
        .desk()
        .run("select", [("objects", objects), ("how", "new".into())]);
    s.until(|n| *n.picked == [id.clone()]);
}

fn turns(s: &mut Stage, keys: &[&str]) {
    for key in keys {
        s.key(key);
    }
    s.write("9");
    s.write("0");
    s.key("Return");
}

#[test]
fn a_point_to_turn_about_is_kept_until_another_is_chosen() {
    let mut s = Stage::new();
    two(&mut s);
    let was = frame(&s.now().scene, "Cube.001");
    let target = corner(&s, "Cube", TOP);
    let aim = |s: &mut Stage| {
        s.key("Alt+.");
        let on = at(s, target);
        s.go(on);
        // quick hands: what was clicked counts, wherever the pointer is when it is known what is there
        s.step(vec![Event::Press(Button::Left, 1), Event::Release(Button::Left)]);
        s.go([on[0] + 160.0, on[1] + 60.0]);
        for _ in 0..400 {
            if s.window.look().pivot_at.is_some() {
                break;
            }
            s.step(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let about = s.window.look().pivot_at.unwrap();
        assert!(far(about, target) < 1e-12, "{about:?} is not {target:?}");
    };
    let goes = |s: &mut Stage| {
        s.go(view(s).middle());
        turns(s, &["R", "Z"]);
        s.until(|n| frame(&n.scene, "Cube.001").turn != was.turn);
        let went = far(frame(&s.now().scene, "Cube.001").at, was.at);
        s.key("Ctrl+Z");
        s.until(|n| frame(&n.scene, "Cube.001").turn == was.turn);
        went
    };
    aim(&mut s);
    assert!(goes(&mut s) > 1.0);
    // the pivot that was chosen all along, chosen again
    let median = orrastra_core::command("pivot_median").unwrap();
    let orrastra_core::Run::Window(choose) = median.run else {
        panic!("it is done by the window");
    };
    choose(s.window.look(), &Default::default());
    assert!(goes(&mut s) < 1e-9);
    aim(&mut s);
    pick(&mut s, "Cube");
    s.step(vec![]);
    pick(&mut s, "Cube.001");
    assert!(goes(&mut s) < 1e-9);
}

/// R, X, V and a corner of the thing itself: it turns about X, like a door on that corner. Also one that nothing snaps to.
#[test]
fn a_hinge_is_chosen_while_it_turns() {
    let mut s = Stage::new();
    two(&mut s);
    let id = s.now().scene.called("Cube.001").next().unwrap().clone();
    let args = [
        ("object", orrastra_scene::Value::Text(id.clone())),
        ("param", "snaps".into()),
        ("value", false.into()),
    ];
    s.window.desk().run("set_object_param", args);
    s.until(|n| !n.scene.objects().get(&id).unwrap().is("snaps"));
    let was = frame(&s.now().scene, "Cube.001");
    let mine = corner(&s, "Cube.001", [-1.0, -1.0, 1.0]);
    s.go(view(&s).middle());
    for key in ["R", "X", "V"] {
        s.key(key);
    }
    let on = over(&mut s, mine);
    s.click(on);
    s.go([on[0] + 60.0, on[1]]);
    for _ in 0..20 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    turns(&mut s, &[]);
    s.until(|n| frame(&n.scene, "Cube.001").turn != was.turn && n.scene.objects().len() == 2);
    let x = |now: &State| frame(&now.scene, "Cube.001").way([1.0, 0.0, 0.0]);
    let up = |now: &State| frame(&now.scene, "Cube.001").way([0.0, 0.0, 1.0])[1];
    s.until(|n| (up(n) + was.way([0.0, 0.0, 1.0])[2]).abs() < 1e-9);
    assert!(far(x(&s.now()), was.way([1.0, 0.0, 0.0])) < 1e-9);
    let now = corner(&s, "Cube.001", [-1.0, -1.0, 1.0]);
    assert!(far(now, mine) < 1e-9, "{now:?} is not {mine:?}");
}

/// A middle that was gone over is not landed on through the object once the view is on its other side.
#[test]
fn a_middle_on_the_far_side_is_not_there() {
    let mut s = Stage::new();
    two(&mut s);
    let ends = [corner(&s, "Cube", [1.0; 3]), corner(&s, "Cube", [-1.0, -1.0, 1.0])];
    let top: V3 = std::array::from_fn(|i| 0.5 * (ends[0][i] + ends[1][i]));
    s.go(view(&s).middle());
    s.key("Shift+Tab");
    s.key("G");
    let on = over(&mut s, top);
    s.step(vec![]);
    assert!(s.now().scene.objects().len() == 2 && on[0] > 0.0);
    s.key("Ctrl+Num 7");
    for _ in 0..80 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(s.window.look().view().camera.axes()[2][2] < -0.99);
    let on = over(&mut s, top);
    s.click(on);
    let was = frame(&s.now().scene, "Cube.001").at;
    for _ in 0..40 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let signs = [-1.0, 1.0];
    let all = signs.map(|x| signs.map(|y| signs.map(|z| corner(&s, "Cube.001", [x, y, z]))));
    let least = all
        .iter()
        .flatten()
        .flatten()
        .map(|p| far(*p, top))
        .fold(f64::MAX, f64::min);
    assert!(least > 0.1, "it is on it, {least:e} beside: {was:?}");
}

/// What each ruler says, as a script reads it.
fn rulers(s: &mut Stage) -> Vec<(String, f64)> {
    let desk = s.window.desk().clone();
    let old = desk.python().log().0.len();
    let code = "for r in app.get_rulers(): print(r['kind'], r['value'])\nprint('end')";
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    loop {
        s.step(vec![]);
        let log = desk.python().log().0;
        let new: Vec<&str> = log[old..].iter().flat_map(|l| l.text.lines()).collect();
        assert!(!new.iter().any(|l| l.contains("Error")), "{new:?}");
        if new.contains(&"end") {
            let said = new.iter().filter_map(|l| l.split_once(' '));
            return said
                .filter_map(|(a, b)| Some((a.to_owned(), b.parse().ok()?)))
                .collect();
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// A window that says when its desk wakes it.
fn waking() -> (Stage, Arc<AtomicBool>) {
    let woken = Arc::new(AtomicBool::new(false));
    let wakes = woken.clone();
    (Stage::of(Desk::open(move || wakes.store(true, Relaxed))), woken)
}

/// Draws only when the window asks for it or is woken, as the program does when nobody touches it, until all is done. What it asks
/// for later, such as a tip going away, is not waited for: that picture would hide that one was missing.
fn rests(s: &mut Stage, woken: &AtomicBool) {
    let desk = s.window.desk().clone();
    loop {
        let busy = desk.behind() || !desk.jobs().now().is_empty();
        if woken.swap(false, Relaxed) || s.window.ui_of(0).asks.again.is_some_and(|wait| wait < 0.1) {
            s.step(vec![]);
        } else if !busy {
            return;
        }
        // as long as a screen shows one picture: all that wakes it meanwhile is one more picture, not many
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
}

/// The number of a picked ruler, typed and taken back: the field says what is true without the mouse being moved.
#[test]
fn a_rulers_field_follows_an_undo() {
    let (mut s, woken) = waking();
    let code = r#"
app.add_cylinder()
app.parts_all(kind="EDGE")
app.add_ruler(start=next(p for p in app.get_parts() if p["of"][0]["face"] == "+z"))
app.select(objects=[])
"#;
    let desk = s.window.desk().clone();
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    s.until(|n| orrastra_core::rulers(&n.scene).len() == 1);
    s.key("Home");
    rests(&mut s, &woken);
    hand(&mut s, "Measure Tool");
    // its line goes from the middle of the rim to where it was put
    let scene = s.now().scene.clone();
    let rim = orrastra_core::rulers(&scene)[0].1.start.at;
    let middle = frame(&scene, "Cylinder").point([0.5 * rim[0], 0.5 * rim[1], rim[2]]);
    let on = over(&mut s, middle);
    s.click(on);
    rests(&mut s, &woken);
    let says = |s: &Stage| s.find("What the ruler says").unwrap().0.value().unwrap().to_owned();
    assert_eq!(says(&s), "0.25 m");
    hand(&mut s, "What the ruler says");
    s.key("Ctrl+A");
    s.write("40 cm");
    s.key("Return");
    rests(&mut s, &woken);
    assert_eq!(says(&s), "0.4 m");
    let undo = orrastra_ui::Stroke {
        key: "Z".into(),
        ctrl: true,
        ..Default::default()
    };
    s.step(vec![Event::Key(undo)]);
    rests(&mut s, &woken);
    assert_eq!(says(&s), "0.25 m");
    // a number alone is in the unit that stands there
    for (typed, is) in [("6 mm", "6 mm"), ("7", "7 mm"), ("0.3 m", "0.3 m"), ("0.2", "0.2 m")] {
        hand(&mut s, "What the ruler says");
        s.key("Ctrl+A");
        s.write(typed);
        s.key("Return");
        rests(&mut s, &woken);
        assert_eq!(says(&s), is, "{typed}");
    }
}

/// With the Measure tool, by hand: from corner to corner, an edge alone, through a plate, then bent, put elsewhere and taken out.
#[test]
fn rulers_are_drawn_changed_and_taken_out_by_hand() {
    let (mut s, woken) = waking();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let many = |n: &State| orrastra_core::rulers(&n.scene).len();
    let is = |(kind, value): &(String, f64), k: &str, v: f64| {
        assert!(kind == k && (value - v).abs() < 1e-9, "{kind} {value}, not {k} {v}")
    };
    let (a, b) = (corner(&s, "Cube", TOP), corner(&s, "Cube.001", [1.0, 1.0, 1.0]));
    hand(&mut s, "Measure Tool");
    // a drag
    over(&mut s, a);
    s.press();
    let on = over(&mut s, b);
    photo(&mut s, &mut camera, "measure-drag");
    s.step(vec![Event::Release(Button::Left)]);
    s.go([on[0] + 60.0, on[1] - 200.0]);
    s.until(|n| many(n) == 1);
    is(&rulers(&mut s)[0], "length", far(a, b));
    // two clicks, the second one quick, from the plate to the cube: how far its corner is from the face
    let c = corner(&s, "Cube", [-1.0, -1.0, 1.0]);
    let d = corner(&s, "Cube", [-1.0, 1.0, 1.0]);
    let mix = |p: V3, q: V3, share: f64| -> V3 { std::array::from_fn(|i| p[i] + (q[i] - p[i]) * share) };
    let on_top = |x: f64, y: f64| std::array::from_fn(|i| a[i] + (c[i] - a[i]) * x + (d[i] - c[i]) * y);
    let on = over(&mut s, on_top(0.7, 0.35));
    s.click(on);
    let to = at(&mut s, b);
    s.click([to[0] + 1.0, to[1] + 1.0]);
    s.until(|n| many(n) == 2);
    let out = {
        let (u, v) = (minus(c, a), minus(d, c));
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        n.map(|x| x / far(n, [0.0; 3]))
    };
    let off = minus(b, a);
    let off = (0..3).map(|i| off[i] * out[i]).sum::<f64>().abs();
    is(&rulers(&mut s)[1], "length", off);
    // an edge alone, and through the plate
    let low = corner(&s, "Cube.001", [1.0, 1.0, -1.0]);
    let on = over(&mut s, mix(b, low, 0.3));
    s.click(on);
    s.key("Return");
    s.until(|n| many(n) == 3);
    is(&rulers(&mut s)[2], "length", 0.5);
    let on = over(&mut s, on_top(0.4, 0.6));
    s.hold("Shift");
    s.click(on);
    s.hold("");
    s.until(|n| many(n) == 4);
    is(&rulers(&mut s)[3], "length", 0.4);
    photo(&mut s, &mut camera, "measure-all");
    // the first one bent over a corner: its label is halfway
    let on = at(&mut s, mix(a, b, 0.5));
    s.go(on);
    s.press();
    over(&mut s, low);
    photo(&mut s, &mut camera, "measure-bend");
    s.release();
    s.until(|n| n.scene.write().contains("\"corner\""));
    let ways = [minus(a, low), minus(b, low)];
    let dot: f64 = (0..3).map(|i| ways[0][i] * ways[1][i]).sum();
    let long = ways.map(|w| far(w, [0.0; 3]));
    is(
        &rulers(&mut s)[0],
        "angle",
        (dot / long[0] / long[1]).acos().to_degrees(),
    );
    // a click picks the fourth: its lower end goes to the cube, and Delete takes the ruler and no object
    let top: V3 = on_top(0.4, 0.6);
    let low = std::array::from_fn(|i| top[i] - 0.4 * out[i] * out[2].signum());
    let on = over(&mut s, mix(top, low, 0.8));
    s.click(on);
    over(&mut s, low);
    s.press();
    over(&mut s, b);
    s.release();
    let mut said = rulers(&mut s);
    for _ in 0..20 {
        if (said[3].1 - off).abs() < 1e-9 {
            break;
        }
        said = rulers(&mut s);
    }
    is(&said[3], "length", off);
    // a third as far: the plate's corner is the start, so the cube comes nearer. Typed over what stands there
    rests(&mut s, &woken);
    hand(&mut s, "What the ruler says");
    s.key("Ctrl+A");
    s.write("20 cm");
    photo(&mut s, &mut camera, "measure-type");
    let stood = frame(&s.now().scene, "Cube.001").at;
    s.key("Return");
    s.until(|n| frame(&n.scene, "Cube.001").at != stood);
    is(&rulers(&mut s)[3], "length", 0.2);
    s.go(view(&s).middle());
    let objects = s.now().scene.objects().len();
    s.key("Delete");
    s.until(|n| many(n) == 3);
    s.key("Delete");
    rulers(&mut s);
    assert_eq!(s.now().scene.objects().len(), objects);
}

/// Who clicks two places wants to know how far it is: on walls at right angles, on tops that are level, and across a gap.
#[test]
fn two_clicks_give_a_distance() {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    desk.run("add_cube", []);
    desk.run("move", [("by", [1.6, 0.0, 0.0].into())]);
    s.until(|n| n.scene.objects().len() == 2 && frame(&n.scene, "Cube.001").at[0] > 1.5);
    s.go(view(&s).middle());
    s.key("Home");
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        s.step(vec![]);
    }
    hand(&mut s, "Measure Tool");
    let (top, other): (V3, V3) = ([0.15, 0.13, 1.0], [1.45, -0.2, 1.0]);
    let (front, beside): (V3, V3) = ([-0.2, -0.5, 0.35], [1.8, -0.5, 0.7]);
    // not where a ruler ends already: a click there picks that
    let (back, low): (V3, V3) = ([-0.3, 0.3, 1.0], [0.2, -0.5, 0.15]);
    for (i, (a, b)) in [(top, front), (back, other), (low, beside)].into_iter().enumerate() {
        for p in [a, b] {
            let on = over(&mut s, p);
            s.click(on);
        }
        s.until(|n| orrastra_core::rulers(&n.scene).len() == i + 1);
        let (kind, value) = rulers(&mut s)[i].clone();
        // `over` goes a little beside it
        assert!(
            kind == "length" && (value - far(a, b)).abs() < 0.03,
            "{kind} {value}, not {}",
            far(a, b)
        );
    }
}

/// Where the shape itself stands.
fn stands(scene: &Scene, label: &str) -> Matrix {
    let id: Name = scene.called(label).next().unwrap().clone();
    places(scene, Time::first(scene)).world(&id).unwrap()
}

/// With D, G and the arrows take the origin and leave the shape. It lands on the thing itself too.
#[test]
fn an_origin_is_moved_by_hand() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let (was, shape) = (frame(&s.now().scene, "Cube.001"), stands(&s.now().scene, "Cube.001"));
    let mine = corner(&s, "Cube.001", [1.0, -1.0, 1.0]);
    s.go(view(&s).middle());
    s.key("Shift+Tab");
    s.key("D");
    assert!(s.window.look().only_origins);
    s.key("G");
    let on = over(&mut s, mine);
    photo(&mut s, &mut camera, "origin-by-hand");
    s.click(on);
    s.until(|n| far(frame(&n.scene, "Cube.001").at, mine) < 1e-12);
    assert!(stands(&s.now().scene, "Cube.001").same(&shape, 1.0), "the shape moved");
    // turned by a number, and it has no size
    turns(&mut s, &["R", "Z"]);
    s.until(|n| frame(&n.scene, "Cube.001").turn != was.turn);
    assert!(stands(&s.now().scene, "Cube.001").same(&shape, 1.0), "the shape turned");
    s.key("S");
    assert!(s.says("An origin has no size. Leave Only Origins to scale"));
    // by an arrow, which is there without a tool in the hand, and all of a drag is one step
    s.key("Ctrl+Z");
    s.until(|n| frame(&n.scene, "Cube.001").turn == was.turn);
    for _ in 0..20 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    photo(&mut s, &mut camera, "origin-arrows");
    let seen = s.window.look().view().camera;
    let long = 60.0 / (f64::from(view(&s).h) / 2.0) * seen.half_at(mine);
    let from = at(&mut s, [mine[0], mine[1], mine[2] + long]);
    s.drag(from, [from[0], from[1] - 40.0]);
    s.until(|n| frame(&n.scene, "Cube.001").at[2] > mine[2] + 1e-3);
    assert!(stands(&s.now().scene, "Cube.001").same(&shape, 1.0));
    s.key("Ctrl+Z");
    s.until(|n| far(frame(&n.scene, "Cube.001").at, mine) < 1e-12);
    s.key("Escape");
    assert!(!s.window.look().only_origins);
    // held down it is there only for as long
    s.down = vec!["D".into()];
    s.key("D");
    assert!(s.window.look().only_origins);
    std::thread::sleep(std::time::Duration::from_millis(400));
    s.down.clear();
    s.step(vec![]);
    assert!(!s.window.look().only_origins);
    // a tap stays one, however long the next picture takes
    s.key("D");
    std::thread::sleep(std::time::Duration::from_millis(400));
    s.step(vec![]);
    assert!(s.window.look().only_origins);
}

/// One click: on a face its Z goes out of it, for what is picked or else for what is clicked.
#[test]
fn an_origin_goes_where_a_click_says() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let (a, b) = (
        corner(&s, "Cube", [1.0, 1.0, 1.0]),
        corner(&s, "Cube", [-1.0, -1.0, 1.0]),
    );
    let middle = std::array::from_fn(|i| 0.5 * (a[i] + b[i]));
    let out = {
        let (a, b) = (
            corner(&s, "Cube", [1.0, 1.0, 1.0]),
            corner(&s, "Cube", [1.0, 1.0, -1.0]),
        );
        orrastra_scene::unit(minus(a, b)).unwrap()
    };
    let shapes = |n: &State| ["Cube", "Cube.001"].map(|label| stands(&n.scene, label));
    let before = shapes(&s.now());
    for picked in ["Cube.001", ""] {
        let label = if picked.is_empty() { "Cube" } else { picked };
        if picked.is_empty() {
            s.window.desk().run("select_none", []);
            s.until(|n| n.picked.is_empty());
        }
        s.window.look().aim = Some(Aim::Origin);
        let on = over(&mut s, middle);
        photo(&mut s, &mut camera, "origin-click");
        s.go(on);
        s.press();
        for _ in 0..60 {
            s.step(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        s.release();
        s.until(|n| far(frame(&n.scene, label).at, middle) < 1e-9);
        let z = frame(&s.now().scene, label).apart().unwrap().0.map(|row| row[2]);
        assert!(far(z, out) < 1e-7, "{z:?} is not {out:?}");
        let now = shapes(&s.now());
        assert!(now.iter().zip(&before).all(|(a, b)| a.same(b, 1.0)), "something moved");
    }
}

/// Two clicks: the top of the small cube, then the top of the plate, and it lies there upside down, also when it was moved between them.
/// A click beside everything asks again, and what goes along with it is no place to lie on.
#[test]
fn a_face_is_laid_on_another_by_two_clicks() {
    let mut s = Stage::new();
    two(&mut s);
    let top = |s: &Stage, label: &str| -> [V3; 3] {
        let [a, b] = [[1.0, 1.0, 1.0], [-1.0, -1.0, 1.0]].map(|c| corner(s, label, c));
        let [below, beside] = [[1.0, 1.0, -1.0], [-1.0, 1.0, 1.0]].map(|c| corner(s, label, c));
        let way = |from| orrastra_scene::unit(minus(a, from)).unwrap();
        [std::array::from_fn(|i| 0.5 * (a[i] + b[i])), way(below), way(beside)]
    };
    let mut camera = Camera::new(&s);
    let click = |s: &mut Stage, p: V3, then: Option<Aim>| {
        let on = over(s, p);
        s.click(on);
        let began = std::time::Instant::now();
        s.step(vec![]);
        for _ in 0..40 {
            s.step(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        while s.window.look().aim != then {
            s.step(vec![]);
            assert!(began.elapsed().as_secs() < 20, "{:?}", s.window.look().aim);
        }
    };
    // with nothing picked the first click says what moves, and the tools take that too
    s.window.desk().run("select_none", []);
    s.window.look().aim = Some(Aim::Side);
    click(&mut s, [0.0, 0.0, 2.2], Some(Aim::Side));
    let [small, plate] = ["Cube.001", "Cube"].map(|label| top(&s, label));
    click(&mut s, small[0], Some(Aim::OtherSide));
    let id = s.now().scene.called("Cube.001").next().unwrap().clone();
    s.until(|n| n.picked.len() == 1 && n.picked.contains(&id));

    // onto what hangs on it nothing is laid
    let desk = s.window.desk().clone();
    desk.run("parent", [("objects", "Cube".into()), ("to", "Cube.001".into())]);
    s.until(|_| true);
    click(&mut s, plate[0], Some(Aim::OtherSide));
    assert_eq!(top(&s, "Cube.001"), small);
    assert!(desk.messages().iter().any(|m| m.text.contains("goes along with")));
    desk.run("undo", []);
    desk.run("select", [("objects", "Cube.001".into())]);
    // turned as the plate is, so their edges are in line and stay so
    desk.run("move", [("by", [0.0, -0.4, 1.0].into())]);
    desk.run("rotate", [("by", [0.0, -14.0, 25.0].into())]);
    s.until(|n| n.last.as_ref().is_some_and(|l| l.command.id == "rotate"));
    photo(&mut s, &mut camera, "face-second");
    click(&mut s, plate[0], None);
    s.until(|n| n.last.as_ref().is_some_and(|l| l.command.id == "lay_on"));
    photo(&mut s, &mut camera, "face-to-face");
    let now = top(&s, "Cube.001");
    assert!(far(now[0], plate[0]) < 1e-9, "{now:?} is not at {plate:?}");
    assert!(
        far(now[1], plate[1].map(|x| -x)) < 1e-7,
        "{now:?} doesn't face {plate:?}"
    );
    let along = orrastra_scene::dot(now[2], plate[2]).abs();
    assert!(
        along < 1e-6 || along > 1.0 - 1e-6,
        "{now:?} is turned against {plate:?}"
    );

    // moved by hand between the clicks
    desk.run("undo", []);
    s.until(|n| n.last.as_ref().is_none_or(|l| l.command.id != "lay_on"));
    let small = top(&s, "Cube.001");
    s.window.look().aim = Some(Aim::Side);
    click(&mut s, small[0], Some(Aim::OtherSide));
    for key in ["G", "Z", "1", "Return"] {
        s.key(key);
    }
    s.until(|n| frame(&n.scene, "Cube.001").at[2] > small[0][2]);
    click(&mut s, plate[0], None);
    s.until(|n| n.last.as_ref().is_some_and(|l| l.command.id == "lay_on"));
    let now = top(&s, "Cube.001");
    assert!(far(now[0], plate[0]) < 1e-9, "{now:?} is not at {plate:?}");
}

/// One click on a face: what is picked goes along with it when the shape is changed, and undo takes that back. The origin does so
/// when the strip is told to.
#[test]
fn what_is_picked_follows_the_face_that_is_clicked() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let middle = |s: &Stage| -> V3 {
        let [a, b] = [[1.0, 1.0, 1.0], [-1.0, -1.0, 1.0]].map(|c| corner(s, "Cube", c));
        std::array::from_fn(|i| 0.5 * (a[i] + b[i]))
    };
    let taller = |s: &mut Stage, tall: f64| {
        let now = s.now();
        let id = now.scene.called("Cube").next().unwrap();
        let node = now.scene.objects().get(id).unwrap().node().unwrap().clone();
        let how = [
            ("node", Value::Text(node)),
            ("param", "size".into()),
            ("value", [1.0, 1.0, tall].into()),
        ];
        does(s, "set_node_param", how);
    };
    let (top, was) = (middle(&s), frame(&s.now().scene, "Cube.001"));
    s.window.look().aim = Some(Aim::Follow);
    let on = over(&mut s, top);
    photo(&mut s, &mut camera, "follow-click");
    s.click(on);
    s.until(|n| n.last.as_ref().is_some_and(|l| l.command.id == "follow_part"));
    assert!(s.window.look().aim.is_none());
    assert!(frame(&s.now().scene, "Cube.001").same(&was, 1.0));
    photo(&mut s, &mut camera, "follow-done");
    taller(&mut s, 2.0);
    let went = minus(middle(&s), top);
    let now = minus(frame(&s.now().scene, "Cube.001").at, was.at);
    assert!(
        far(went, [0.0; 3]) > 0.1 && far(now, went) < 1e-9,
        "{now:?}, not {went:?}"
    );
    does(&mut s, "undo", []);
    assert!(frame(&s.now().scene, "Cube.001").same(&was, 1.0));

    // the origin of the cube itself, by the strip; with nothing picked it is the one that is clicked
    for picked in [true, false] {
        s.window.desk().run("select_none", []);
        if picked {
            s.window.desk().run("select", [("objects", "Cube".into())]);
        }
        s.until(|n| n.picked.len() == usize::from(picked));
        s.window.look().aim = Some(Aim::Origin);
        // beside the middle: there the origin itself comes under the pointer while the button is down
        let [a, b] = [[1.0, 1.0, 1.0], [-1.0, -1.0, 1.0]].map(|c| corner(&s, "Cube", c));
        let beside = std::array::from_fn(|i| 0.65 * a[i] + 0.35 * b[i]);
        over(&mut s, beside);
        s.press();
        s.until(|n| far(frame(&n.scene, "Cube").at, beside) < 0.1);
        for _ in 0..40 {
            s.step(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        s.release();
        s.until(|_| true);
        let put = frame(&s.now().scene, "Cube").at;
        photo(&mut s, &mut camera, "follow-origin");
        hand(&mut s, "Follow"); // its tick box
        s.until(|n| {
            n.last
                .as_ref()
                .is_some_and(|l| l.args.0.get("follow") == Some(&true.into()))
        });
        taller(&mut s, 3.0);
        // 2 m more on both sides of its middle, at a scale of 0.4
        let now = frame(&s.now().scene, "Cube");
        let up = now.way([0.0, 0.0, 1.0]);
        let to = std::array::from_fn(|i| put[i] + up[i]);
        assert!(far(now.at, to) < 1e-9, "{picked}: {:?} is not {to:?}", now.at);
        for _ in 0..2 {
            does(&mut s, "undo", []);
        }
    }
}

/// What is added by a click stands on the face under the pointer, also when the button stays down for a while.
#[test]
fn a_new_thing_stands_on_the_face_that_is_clicked() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    // the top, and the side towards the person: two corners across it, and one on the other side of the cube
    let top = [[1.0, 1.0, 1.0], [-1.0, -1.0, 1.0], [1.0, 1.0, -1.0]];
    let front = [[1.0, -1.0, 1.0], [-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]];
    for (id, label, face) in [("add_cylinder", "Cylinder", front), ("add_cone", "Cone", top)] {
        let [a, b, beyond] = face.map(|c| corner(&s, "Cube", c));
        let out = orrastra_scene::unit(minus(a, beyond)).unwrap();
        // beside the middle, which is a place of its own
        let on: V3 = std::array::from_fn(|i| 0.6 * a[i] + 0.4 * b[i]);
        s.window.look().aim = Some(Aim::New(orrastra_core::command(id).unwrap().id));
        over(&mut s, on);
        s.press();
        for _ in 0..60 {
            s.step(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        s.release();
        s.until(|n| n.scene.called(label).next().is_some());
        photo(&mut s, &mut camera, label);
        let stands = frame(&s.now().scene, label);
        let z = stands.apart().unwrap().0.map(|row| row[2]);
        assert!(far(z, out) < 1e-7, "{label}: {z:?} is not {out:?}");
        // one meter high, with its origin in the middle
        let foot = std::array::from_fn(|i| stands.at[i] - 0.5 * out[i]);
        let off = orrastra_scene::dot(minus(foot, a), out);
        assert!(
            off.abs() < 1e-7 && far(foot, on) < 0.2,
            "{label}: {foot:?} is not at {on:?}"
        );
        s.window.desk().run("undo", []);
        s.until(|n| n.scene.objects().len() == 2);
    }
}

/// A pinned pivot outlives another selection, and becomes the origin when asked to.
#[test]
fn a_pivot_is_pinned_and_made_the_origin() {
    let mut s = Stage::new();
    two(&mut s);
    let to = [1.0, 2.0, 3.0];
    let window = |s: &mut Stage, id: &str| {
        let orrastra_core::Run::Window(run) = orrastra_core::command(id).unwrap().run else {
            panic!("it is done by the window");
        };
        run(s.window.look(), &Default::default());
    };
    s.window.look().pivot_at = Some(to);
    window(&mut s, "pin_pivot");
    pick(&mut s, "Cube");
    s.step(vec![]);
    assert_eq!(s.window.look().pivot_at, Some(to));
    let shape = stands(&s.now().scene, "Cube");
    s.go(view(&s).middle());
    s.key("F3");
    s.write("Origin to Pivot");
    s.key("Return");
    s.until(|n| far(frame(&n.scene, "Cube").at, to) < 1e-9);
    assert!(stands(&s.now().scene, "Cube").same(&shape, 1.0));
    window(&mut s, "pin_pivot");
    pick(&mut s, "Cube.001");
    s.step(vec![]);
    assert_eq!(s.window.look().pivot_at, None);
}

/// Shift on an arrow drags a copy, and Shift+R makes the next in the same step.
#[test]
fn an_arrow_drags_a_copy_and_it_goes_on() {
    let mut s = Stage::new();
    two(&mut s);
    let was = frame(&s.now().scene, "Cube.001");
    s.go(view(&s).middle());
    hand(&mut s, "Move Tool");
    for _ in 0..20 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let long = 60.0 / (f64::from(view(&s).h) / 2.0) * s.window.look().view().camera.half_at(was.at);
    let from = at(&mut s, [was.at[0] + long, was.at[1], was.at[2]]);
    s.hold("Shift");
    s.drag(from, [from[0] + 60.0, from[1] + 20.0]);
    s.hold("");
    s.until(|n| n.scene.objects().len() == 3 && frame(&n.scene, "Cube.002").at[0] > was.at[0] + 0.1);
    let one = frame(&s.now().scene, "Cube.002").at;
    assert_eq!((frame(&s.now().scene, "Cube.001"), &one[1..]), (was, &was.at[1..]));
    s.key("Shift+R");
    s.until(|n| n.scene.objects().len() == 4);
    let two = frame(&s.now().scene, "Cube.003").at;
    assert!(far(minus(two, one), minus(one, was.at)) < 1e-12);
    s.key("Ctrl+Z");
    s.key("Ctrl+Z");
    s.until(|n| n.scene.objects().len() == 2);
}

/// Ctrl+M shows the planes, and a key says over which: about the 3D cursor, with Shift to a copy.
#[test]
fn a_key_says_across_what_to_mirror() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let was = frame(&s.now().scene, "Cube.001").at;
    let command = orrastra_core::command("pivot_cursor").unwrap();
    let orrastra_core::Run::Window(run) = command.run else {
        panic!("it is done by the window");
    };
    run(s.window.look(), &Default::default());
    s.go(view(&s).middle());
    s.key("Ctrl+M");
    photo(&mut s, &mut camera, "mirror-planes");
    s.key("Shift+Y");
    s.until(|n| n.scene.objects().len() == 3);
    assert_eq!(frame(&s.now().scene, "Cube.002").at, [was[0], -was[1], was[2]]);
    s.key("Ctrl+M");
    s.key("X");
    s.until(|n| frame(&n.scene, "Cube.002").at == [-was[0], -was[1], was[2]]);
    s.key("Ctrl+M");
    s.key("Escape");
    assert!(!s.window.look().mirrors);
}

/// Presses End, and what floats comes down onto what is under it. The bar then says how, and does it over another way; a script gets
/// the same.
#[test]
fn a_dropped_thing_lands_on_what_is_below() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let desk = s.window.desk().clone();
    desk.run("move", [("by", [-0.4, 2.3, 2.0].into())]);
    s.until(|n| frame(&n.scene, "Cube.001").at[2] > 1.5);
    let was = frame(&s.now().scene, "Cube.001").at;
    let plate = frame(&s.now().scene, "Cube");
    let up = plate.turn.map(|row| row[2] / 0.4);
    let over = |p: V3| (0..3).map(|k| (p[k] - plate.at[k]) * up[k]).sum::<f64>();
    let top = over(corner(&s, "Cube", TOP));
    photo(&mut s, &mut camera, "drop-before");

    s.go(view(&s).middle());
    s.key("End");
    s.until(|n| frame(&n.scene, "Cube.001").at != was);
    // a corner of it touches the plate, and none is in it
    let lowest = |s: &Stage| {
        let corners = (0..4).map(|k| {
            corner(
                s,
                "Cube.001",
                [0, 1]
                    .map(|i| if k >> i & 1 == 0 { -1.0 } else { 1.0 })
                    .into_iter()
                    .chain([-1.0])
                    .collect::<Vec<f64>>()
                    .try_into()
                    .unwrap(),
            )
        });
        corners.map(over).fold(f64::MAX, f64::min) - top
    };
    assert!(lowest(&s).abs() < 1e-9, "{:e} off", lowest(&s));
    let level = frame(&s.now().scene, "Cube.001");
    assert_eq!([level.at[0], level.at[1]], [was[0], was[1]]);
    photo(&mut s, &mut camera, "drop-below");

    // the same step, now standing square on it
    let how = Value::Map([("align".into(), true.into())].into_iter().collect());
    desk.run("adjust_last", [("inputs", how)]);
    s.until(|n| frame(&n.scene, "Cube.001").turn != level.turn);
    let stands = frame(&s.now().scene, "Cube.001").turn.map(|row| row[2] / 0.5);
    assert!(far(stands, up) < 1e-9, "{stands:?} instead of {up:?}");
    assert!(lowest(&s).abs() < 1e-9, "{:e} off", lowest(&s));
    photo(&mut s, &mut camera, "drop-aligned");
    s.key("Ctrl+Z");
    s.until(|n| frame(&n.scene, "Cube.001").at == was);

    // away from the eye: it is as far to the side in the view as before
    s.key("Shift+End");
    s.until(|n| frame(&n.scene, "Cube.001").at != was);
    let look = s.window.look().view().camera;
    let [before, after] = [was, frame(&s.now().scene, "Cube.001").at].map(|p| look.place(p));
    assert!((0..2).all(|k| (before[k] - after[k]).abs() < 1e-9) && after[2] > before[2]);
    photo(&mut s, &mut camera, "drop-behind");

    s.key("Ctrl+Z");
    s.until(|n| frame(&n.scene, "Cube.001").at == was);
    let script = Script {
        code: "app.drop_to_floor(objects='Cube.001')".into(),
        ..Script::default()
    };
    assert!(desk.python().wait(&desk, script));
    s.until(|n| frame(&n.scene, "Cube.001").at[2] < was[2]);
    let floor = corner(&s, "Cube.001", [-1.0; 3])[2];
    assert!(floor.abs() < 1e-14, "{floor:e} over the floor");
}

/// Does something and waits until it is done.
fn does<const N: usize>(s: &mut Stage, id: &str, args: [(&str, Value); N]) {
    let version = s.now().version;
    s.window.desk().run(id, args);
    s.until(|n| n.version != version);
}

/// The real ends of turned things: one stands on the other, and three have the same room between them.
#[test]
fn turned_things_stand_in_line_and_spread_out() {
    let mut s = Stage::new();
    two(&mut s);
    let ends = |s: &Stage, label: &str, axis: usize| {
        let all = (0..8).map(|k| corner(s, label, [0, 1, 2].map(|i| if k >> i & 1 == 0 { -1.0 } else { 1.0 }))[axis]);
        all.fold([f64::MAX, f64::MIN], |[low, high], x| [low.min(x), high.max(x)])
    };
    does(&mut s, "rotate", [("by", [20.0, 35.0, 10.0].into())]);
    s.window
        .desk()
        .run("select", [("objects", "Cube.001,Cube".into()), ("how", "new".into())]);
    let still = frame(&s.now().scene, "Cube");
    // from the menu nothing moves before an axis is chosen
    s.until(|n| n.picked.len() == 2);
    let (version, was) = (s.now().version, frame(&s.now().scene, "Cube.001"));
    s.go(view(&s).middle());
    s.key("F3");
    s.write("Align Objects");
    s.key("Return");
    s.step(vec![]);
    s.key("Return");
    for _ in 0..20 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(s.says("Along which axis"));
    assert_eq!(s.now().version, version);
    // a choice shows before the mouse moves
    let low = s.find("LOW").expect("the sides").1;
    s.go(low.middle());
    s.press();
    s.step(vec![Event::Release(Button::Left)]);
    assert_eq!(s.window.ui_of(0).asks.again, Some(0.0));
    let z = s.find("Z").expect("it asks again").1;
    s.click(z.middle());
    s.key("Return");
    s.until(|n| frame(&n.scene, "Cube.001") != was);
    let went = minus(frame(&s.now().scene, "Cube.001").at, was.at);
    assert!(far(went, [0.0, 0.0, went[2]]) < 1e-12, "{went:?}");
    does(&mut s, "undo", []);
    // and a script hears why
    let script = Script {
        code: "app.align_objects()".into(),
        ..Script::default()
    };
    let desk = s.window.desk().clone();
    assert!(!desk.python().wait(&desk, script));
    let mistake = desk.python().mistake().expect("it says what is wrong");
    assert!(mistake.why.contains("Along which axis"), "{}", mistake.why);
    let how = [
        ("x", false.into()),
        ("z", true.into()),
        ("mine", "LOW".into()),
        ("side", "HIGH".into()),
    ];
    does(&mut s, "align_objects", how);
    let (low, high) = (ends(&s, "Cube.001", 2)[0], ends(&s, "Cube", 2)[1]);
    assert!((low - high).abs() < 1e-9, "{:e} apart", low - high);
    assert_eq!(frame(&s.now().scene, "Cube"), still);
    // the same step along another axis, by the strip
    let how = Value::Map(
        [("x".into(), true.into()), ("z".into(), false.into())]
            .into_iter()
            .collect(),
    );
    does(&mut s, "adjust_last", [("inputs", how)]);
    let (low, high) = (ends(&s, "Cube.001", 0)[0], ends(&s, "Cube", 0)[1]);
    assert!((low - high).abs() < 1e-9, "{:e} apart", low - high);

    does(&mut s, "add_cube", []);
    does(&mut s, "move", [("by", [9.0, 0.0, 0.0].into())]);
    does(&mut s, "rotate", [("by", [0.0, 0.0, 45.0].into())]);
    s.window.desk().run("select_all", []);
    does(&mut s, "spread_objects", []);
    let mut all = ["Cube", "Cube.001", "Cube.002"].map(|label| ends(&s, label, 0));
    all.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let gaps = [all[1][0] - all[0][1], all[2][0] - all[1][1]];
    assert!((gaps[0] - gaps[1]).abs() < 1e-9 && gaps[0] > 0.1, "{gaps:?}");
}

/// Quick hands, a script beside them, and things that are elsewhere at another frame.
#[test]
fn drops_get_out_of_each_others_way() {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    desk.run("move", [("by", [0.3, 0.2, 4.0].into())]);
    desk.run("rotate", [("by", [10.0, 20.0, 5.0].into())]);
    let lowest = |s: &Stage| {
        let all = (0..8).map(|k| corner(s, "Cube", [0, 1, 2].map(|i| if k >> i & 1 == 0 { -1.0 } else { 1.0 })));
        all.map(|p| p[2]).fold(f64::MAX, f64::min)
    };
    let lies = |s: &Stage| lowest(s).abs() < 1e-8;
    let is_bad = |s: &Stage| s.window.desk().messages().iter().any(|m| m.bad);
    s.until(|n| n.scene.objects().len() == 1 && frame(&n.scene, "Cube").at[2] > 3.0);

    // a second change in the strip goes on from the first, which has not landed yet
    desk.run("drop_onto_below", []);
    desk.run("drop_onto_below", []);
    s.until(|n| n.last.as_ref().is_some_and(|l| l.command.id == "drop_onto_below"));
    assert!(lies(&s), "{}", lowest(&s));
    for how in ["align", "together"] {
        let how = Value::Map([(how.into(), true.into())].into_iter().collect());
        desk.run("adjust_last", [("inputs", how)]);
    }
    let is_on = |n: &State, name: &str| {
        let last = n.last.as_ref().unwrap();
        last.args.0.get(name) == Some(&Value::Bool(true))
    };
    s.until(|n| is_on(n, "together"));
    assert!(is_on(&s.now(), "align") && !is_bad(&s));

    // a script never ends with the hand's drop, nor puts things into the floor because of it
    desk.run("move", [("by", [0.0, 0.0, 3.0].into())]);
    s.until(|n| frame(&n.scene, "Cube").at[2] > 3.0);
    let (to, code) = (
        desk.clone(),
        "for i in range(4):\n    app.drop_to_floor(objects='Cube')\n",
    );
    let script = std::thread::spawn(move || {
        let script = Script {
            code: code.into(),
            ..Script::default()
        };
        to.python().wait(&to, script)
    });
    while !script.is_finished() {
        desk.run("drop_onto_below", []);
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    s.until(|n| frame(&n.scene, "Cube").at[2] < 1.0);
    assert!(lies(&s), "{}", lowest(&s));
    let all = desk.messages();
    assert!(
        !all.iter()
            .any(|m| m.text.contains("closed") || m.text.contains("stopped"))
    );

    // with keys, it lands at the frame it was dropped at and stays elsewhere at another
    desk.run("move", [("by", [0.0, 0.0, 3.0].into())]);
    for frame in [1.0, 20.0] {
        desk.run("insert_key", [("frame", frame.into())]);
    }
    let high = |n: &State, frame: f64| {
        let id: Name = n.scene.called("Cube").next().unwrap().clone();
        let time = Time {
            frame,
            ..Time::first(&n.scene)
        };
        places(&n.scene, time).frame(&id).unwrap().at[2]
    };
    s.until(|n| high(n, 20.0) > 3.0);
    let was = high(&s.now(), 1.0);
    desk.run("drop_onto_below", [("frame", 20.0.into())]);
    s.until(|n| high(n, 20.0) < 1.0);
    assert_eq!(high(&s.now(), 1.0), was);
}

/// How high a place is over a plane.
fn off(plane: (V3, V3), p: V3) -> f64 {
    let out = orrastra_scene::turned(plane.1).map(|row| row[2]);
    (0..3).map(|i| (p[i] - plane.0[i]) * out[i]).sum()
}

/// A face picked by hand is the work plane with one key, and the view looks straight onto it. Then a corner beside a plane counts where it
/// lies in it.
#[test]
fn the_work_plane_goes_by_what_is_picked() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let tops = [[1.0, 1.0, 1.0], [-1.0, -1.0, 1.0], [1.0, -1.0, 1.0]].map(|c| corner(&s, "Cube", c));
    pick(&mut s, "Cube");
    s.go(view(&s).middle());
    s.key("Tab");
    let on: V3 = std::array::from_fn(|i| 0.4 * tops[0][i] + 0.6 * tops[1][i]);
    let on = over(&mut s, on);
    s.click(on);
    s.until(|n| n.parts.len() == 1 && n.parts[0].kind() == "face");
    s.key("Alt+W");
    s.until(|n| n.scene.plane().is_some());
    let plane = s.now().scene.plane().unwrap();
    for p in tops {
        assert!(off(plane, p).abs() < 1e-9, "{p:?} is {:e} off", off(plane, p));
    }
    for _ in 0..40 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let look = s.window.look().view().camera;
    let deep = tops.map(|p| look.place(p)[2]);
    assert!(
        look.flat && (deep[0] - deep[1]).abs() < 1e-9 && (deep[0] - deep[2]).abs() < 1e-9,
        "{deep:?}"
    );
    photo(&mut s, &mut camera, "plane-by-face");
}

#[test]
fn places_beside_the_work_plane_count_in_it() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let how = |s: &mut Stage, id: &str| {
        let orrastra_core::Run::Window(does) = orrastra_core::command(id).unwrap().run else {
            panic!("it is done by the window");
        };
        does(s.window.look(), &Default::default());
    };
    // without a plane it says so and does nothing
    let refuses = orrastra_core::command("snap_onto_plane").unwrap().refuses;
    assert!(refuses(&s.now()).is_some());
    let plane = ([0.1, 0.2, 0.05], [8.0, -5.0, 0.0]);
    let set = [("location", plane.0.into()), ("rotation", plane.1.into())];
    s.window.desk().run("set_work_plane", set);
    s.until(|n| n.scene.plane().is_some() && refuses(n).is_none());
    how(&mut s, "snap_onto_plane");
    let target = corner(&s, "Cube", TOP);
    let out = orrastra_scene::turned(plane.1).map(|row| row[2]);
    let high = off(plane, target);
    assert!(high > 0.05, "{high}");
    let in_it: V3 = std::array::from_fn(|i| target[i] - high * out[i]);
    s.go(view(&s).middle());
    s.key("Shift+Tab");
    let was = frame(&s.now().scene, "Cube.001").at;
    let mine = corner(&s, "Cube.001", [-1.0, -1.0, 1.0]);
    s.key("G");
    s.key("B");
    let on = over(&mut s, mine);
    s.click(on);
    let on = over(&mut s, target);
    photo(&mut s, &mut camera, "snap-laid");
    s.click(on);
    s.until(|n| frame(&n.scene, "Cube.001").at != was);
    let now = corner(&s, "Cube.001", [-1.0, -1.0, 1.0]);
    assert!(far(now, in_it) < 1e-12, "{now:?} is not {in_it:?}");
    s.key("Ctrl+Z");
    s.until(|n| frame(&n.scene, "Cube.001").at == was);
    how(&mut s, "snap_onto_plane");

    // where the front edge goes through a plane is a place of its own
    let ends = [[1.0, -1.0, -1.0], TOP].map(|c| corner(&s, "Cube", c));
    let plane = (std::array::from_fn(|i| target[i] - 0.15 * out[i]), plane.1);
    let set = [("location", plane.0.into()), ("rotation", plane.1.into())];
    s.window.desk().run("set_work_plane", set);
    s.until(|n| n.scene.plane() == Some(plane));
    let [a, b] = ends.map(|p| off(plane, p));
    assert!(a < 0.0 && b > 0.0, "{a} {b}");
    let there: V3 = std::array::from_fn(|i| ends[0][i] + (ends[1][i] - ends[0][i]) * a / (a - b));
    hand(&mut s, "Cursor Tool");
    let puts = |s: &mut Stage, camera: &mut Camera, there: V3, name: &str, says: &str| {
        let on = over(s, there);
        let nodes = &s.tree.as_ref().unwrap().nodes;
        let mut said = nodes.iter().filter_map(|n| n.1.label().or(n.1.value()));
        assert!(said.any(|l| l.contains(says)), "it doesn't say {says}");
        photo(s, camera, name);
        s.click(on);
        s.until(|n| n.scene.cursor().is_some_and(|(at, _)| far(at, there) < 1e-12));
    };
    puts(
        &mut s,
        &mut camera,
        there,
        "snap-crossing",
        "Edge of Cube at the work plane",
    );

    // and where the shape is mirrored, though there is no point
    s.key("Ctrl+Shift+W");
    s.until(|n| n.scene.plane().is_none());
    let desk = s.window.desk().clone();
    let cube = s.now().scene.called("Cube").next().unwrap().clone();
    let made_by = |n: &State| n.scene.objects().get(&cube).unwrap().node().unwrap().clone();
    let first = made_by(&s.now());
    let there = frame(&s.now().scene, "Cube").turn.map(|row| -0.2 * row[0]);
    let [left, right] = [-1.0, 1.0].map(|x| corner(&s, "Cube", [x, -1.0, 1.0]));
    let there: V3 = std::array::from_fn(|i| (left[i] + right[i]) / 2.0 + there[i]);
    let on = [("type", "field_mirror"), ("source", &*first), ("output", "field")];
    desk.run("add_node", on.map(|(name, value)| (name, value.into())));
    s.until(|n| n.scene.wires().count() == 1);
    let mirror = s.now().nodes[0].clone();
    let set = [
        ("node", Value::from(&*mirror)),
        ("param", "center".into()),
        ("value", [-0.2, 0.0, 0.0].into()),
    ];
    desk.run("set_node_param", set);
    desk.run("show_node", [("node", (&*mirror).into()), ("object", (&*cube).into())]);
    s.until(|n| made_by(n) == mirror);
    puts(&mut s, &mut camera, there, "snap-mirror", "Edge of Cube at its mirror");
}

/// Picked with the Shape tool, two faces say how big they are and what lies between them.
#[test]
fn what_is_picked_says_how_big_it_is() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let desk = s.window.desk().clone();
    let code = r#"
app.select(objects="Cube")
app.parts_all(kind="FACE")
app.select_parts(parts=[p for p in app.get_parts() if p["of"][0]["face"][1] == "z"])
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    s.until(|n| n.parts.len() == 2);
    s.go(view(&s).middle());
    s.key("Tab");
    let v = view(&s);
    s.go([v.x + 40.0, v.middle()[1]]);
    for _ in 0..200 {
        s.step(vec![]);
        if s.says("2 faces: 4.4 m\u{b2}") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    photo(&mut s, &mut camera, "measure-picked");
    assert!(s.says("2 faces: 4.4 m\u{b2}"));
}

/// Check Shapes lists what is wrong. A click on one goes there and picks its faces, and the list says when it is out of date.
#[test]
fn what_a_check_finds_is_listed_and_shown() {
    let (mut s, woken) = waking();
    let mut camera = Camera::new(&s);
    two(&mut s);
    let desk = s.window.desk().clone();
    let code = r#"
app.add_cube()
app.scale(by=[1, 1, 0.0005])
app.move(by=[0, 6, 0])
app.select(objects=["Cube", "Cube.001", "Cube.002"])
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    s.until(|n| n.picked.len() == 3);
    desk.run("check_shapes", []);
    let wait = |s: &mut Stage, words: &str| {
        for _ in 0..400 {
            s.step(vec![]);
            if s.says(words) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let all = desk.report().map(|r| {
            r.faults
                .iter()
                .map(|f| (f.kind, f.objects.clone(), f.size))
                .collect::<Vec<_>>()
        });
        panic!(
            "it never says {words}: {all:?}, {:?}",
            desk.notice().map(|n| n.text.clone())
        );
    };
    wait(&mut s, "1 thing found");
    photo(&mut s, &mut camera, "check-found");
    s.click_on("Thin wall, Cube.002, 0.5 mm");
    s.until(|n| n.parts.len() == 2);
    let gone_to = |s: &mut Stage| {
        rests(s, &woken);
        let camera = s.window.look().view().camera;
        (camera, camera.place([0.0, 6.0, 0.0]))
    };
    // a plate of 1 m: some of it is around the fault, not only the half millimeter
    let (seen, [x, y, _]) = gone_to(&mut s);
    assert!(x.abs().max(y.abs()) < 0.9, "{x} {y}");
    assert!((0.1..1.0).contains(&seen.half()), "{} m are seen", seen.half());
    photo(&mut s, &mut camera, "check-gone-to");
    desk.run("move", [("by", [0.0, 0.0, 1.0].into())]);
    wait(&mut s, "Changed since. Check again to see what is true now");
    s.click_on("Check Again");
    wait(&mut s, "1 thing found");
    s.click_on("Close this list");
    s.step(vec![]);
    assert!(!s.says("1 thing found"));
    // a skin of half a millimeter under a block, looked at from above: not from within the block
    let code = r#"
app.add_cube()
app.scale(by=[2, 2, 2])
app.move(by=[0, 12, 0])
block = app.get_active()
app.add_cube()
app.scale(by=[1, 1, 0.1])
app.move(by=[0, 12, -0.9495])
app.select(objects=[app.get_active(), block])
app.cut()
app.select(objects=[block])
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    rests(&mut s, &woken);
    desk.run("check_shapes", []);
    wait(&mut s, "things found");
    let wall = desk.report().unwrap().faults[0].clone();
    assert!(
        wall.kind == orrastra_core::FaultKind::ThinWall && wall.at[2] < -0.49,
        "{wall:?}"
    );
    let row = format!("Thin wall, {}, 0.5 mm", s.now().scene.label(&wall.objects[0]));
    s.click_on(&row);
    rests(&mut s, &woken);
    let eye = s.window.look().view().camera.eye();
    photo(&mut s, &mut camera, "check-below");
    assert!(
        eye[2] > 1.5 || (eye[1] - 12.0).abs() > 1.0 || eye[0].abs() > 1.0,
        "{eye:?}"
    );
}

/// Two cubes that reach 2 mm into each other: a click shows all of one, and the line around where they meet.
#[test]
fn an_overlap_is_shown_from_far_enough() {
    let (mut s, woken) = waking();
    let mut camera = Camera::new(&s);
    let desk = s.window.desk().clone();
    let code = r#"
app.add_cube()
app.add_cube()
app.move(by=[0.998, 0.1, 0])
app.select(objects=["Cube", "Cube.001"])
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    s.until(|n| n.picked.len() == 2);
    desk.run("check_shapes", []);
    for _ in 0..400 {
        s.step(vec![]);
        if s.says("1 thing found") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    photo(&mut s, &mut camera, "overlap-found");
    let fault = desk.report().unwrap().faults[0].clone();
    let limits = ["Thinnest Wall", "Narrowest Face"]
        .map(|name| s.find(name).map(|n| n.0.value().unwrap_or_default().to_owned()));
    assert_eq!(limits, ["1.00 mm", "0.10 mm"].map(|x| Some(x.to_owned())));
    // it goes around the 0.9 by 1 m that both share
    let ends = |k: usize| {
        let all = fault.lines.iter().flatten().map(|p| p[k]);
        all.fold([f64::MAX, f64::MIN], |[a, b], x| [a.min(x), b.max(x)])
    };
    for (k, [low, high]) in [[0.498, 0.5], [-0.4, 0.5], [0.0, 1.0]].into_iter().enumerate() {
        let [a, b] = ends(k);
        assert!(a > low - 1e-4 && b < high + 1e-4, "{k}: {a} {b}");
        assert!(k == 0 || a < low + 0.01 && b > high - 0.01, "{k}: {a} {b}");
    }
    s.click_on("Overlap, Cube and Cube.001, 2 mm");
    rests(&mut s, &woken);
    for _ in 0..30 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    photo(&mut s, &mut camera, "overlap-gone-to");
    let camera = s.window.look().view().camera;
    assert!((0.5..4.0).contains(&camera.half()), "{} m are seen", camera.half());
    for p in [[0.5, -0.4, 0.0], [0.5, 0.5, 1.0]] {
        let [x, y, _] = camera.place(p);
        assert!(x.abs() < 1.6 && y.abs() < 1.0, "{p:?} is out of sight");
    }
}

/// Statistics say what is picked comes to, with the size an object has in the scene, and follow a change.
#[test]
fn the_numbers_of_what_is_picked_are_in_the_corner() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    let desk = s.window.desk().clone();
    let code = r#"
app.add_cube()
app.scale(by=[2, 3, 1])
app.toggle_counts()
app.toggle_sides()
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    let wait = |s: &mut Stage, all: &[&str]| {
        for _ in 0..400 {
            s.step(vec![]);
            if all.iter().all(|words| s.says(words)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let missing: Vec<_> = all.iter().filter(|words| !s.says(words)).collect();
        panic!("it never says {missing:?}: {:?}", desk.notice().map(|n| n.text.clone()));
    };
    // 2 by 3 by 1 m, of plastic where nothing else is said
    wait(
        &mut s,
        &[
            "Points 8",
            "Edges 12",
            "Faces 6",
            "Area 22 m\u{b2}",
            "Volume 6 m\u{b3}",
            "Weight 6,300 kg",
        ],
    );
    photo(&mut s, &mut camera, "statistics");
    desk.run("scale", [("by", [0.5, 1.0, 1.0].into())]);
    wait(&mut s, &["Volume 3 m\u{b3}"]);
    // a ball has no edges, though the cylinder it is made of has two
    desk.run("add_sphere", []);
    wait(&mut s, &["Volume 0.524 m\u{b3}"]);
    assert!(!s.says("Edges") && !s.says("Faces"));
    desk.run("select", [("objects", Value::List([].into()))]);
    s.until(|n| n.picked.is_empty());
    s.step(vec![]);
    assert!(!s.says("Volume"));
}
