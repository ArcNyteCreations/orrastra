// SPDX-License-Identifier: GPL-3.0-or-later
//! Landing on what is under the pointer, by hand: with a tool, the 3D cursor and the work plane, and the arrows in the view.

mod stage;

use orrastra_core::State;
use orrastra_nodes::{Time, places};
use orrastra_scene::{Matrix, Name, Scene, V3, minus};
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

/// With the Measure tool, by hand: from corner to corner, an edge alone, through a plate, then bent, put elsewhere and taken out.
#[test]
fn rulers_are_drawn_changed_and_taken_out_by_hand() {
    let mut s = Stage::new();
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
    let objects = s.now().scene.objects().len();
    s.key("Delete");
    s.until(|n| many(n) == 3);
    s.key("Delete");
    rulers(&mut s);
    assert_eq!(s.now().scene.objects().len(), objects);
}
