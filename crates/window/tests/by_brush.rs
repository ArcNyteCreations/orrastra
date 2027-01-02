// SPDX-License-Identifier: GPL-3.0-or-later
//! Sculpting in the 3D view, by a hand.

mod stage;

use std::time::{Duration, Instant};

use orrastra_core::Look;
use orrastra_field::Gauge;
use orrastra_scene::{Node, V3, Value};
use orrastra_ui::{Button, Cursor, Event, Rect, rect};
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

fn camera(l: &mut Look) -> orrastra_core::Camera {
    l.view().camera
}

/// A cube of 1 m on the ground, as big as the view, and the Sculpt tool in the hand.
fn cube() -> Stage {
    cube_in([1440.0, 810.0])
}

fn cube_in(size: [f32; 2]) -> Stage {
    let mut s = Stage::new();
    s.size = size;
    s.window.desk().run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    s.go(view(&s).middle());
    s.key("Home");
    let mut was = camera(s.window.look());
    loop {
        std::thread::sleep(Duration::from_millis(30));
        s.step(vec![]);
        if std::mem::replace(&mut was, camera(s.window.look())) == was {
            break;
        }
    }
    s.window.look().tool = Some(orrastra_core::SCULPT);
    s.step(vec![]);
    s
}

fn sculpts(s: &Stage) -> Vec<std::sync::Arc<Node>> {
    let now = s.now();
    let all = now.scene.nodes().iter().filter(|(_, n)| *n.kind == *"sculpt_layer");
    all.map(|(_, n)| n.clone()).collect()
}

fn strokes(node: &Node) -> usize {
    node.setting("strokes")
        .and_then(Value::map)
        .map_or(0, |all| all.iter().count())
}

/// How far these places are from the surface of the shape that the view shows.
fn far(s: &mut Stage, places: &[V3]) -> Vec<f64> {
    let picture = s.step(vec![]);
    let part = picture.shown().unwrap().parts.all[0].clone();
    let gauge = Gauge::new(part.shape.shape().expect("a solid"));
    let mut probe = gauge.probe();
    places.iter().map(|p| probe.distance(part.back.point(*p))).collect()
}

/// Waits until the view shows what is in the scene.
#[track_caller]
fn rest(s: &mut Stage, strokes_of: &[usize]) {
    s.until(|n| {
        let all = n.scene.nodes().iter().filter(|(_, n)| *n.kind == *"sculpt_layer");
        all.map(|(_, n)| strokes(n)).eq(strokes_of.iter().copied())
    });
}

fn photo(s: &mut Stage, camera: &mut Camera, name: &str) {
    if std::env::var_os("ORRASTRA_PICTURES").is_some() {
        let picture = s.step(vec![]);
        camera.whole(&picture, s.size);
        camera.save(s, name);
    }
}

const TOP: [V3; 3] = [[-0.25, 0.0, 1.0], [0.0, 0.0, 1.0], [0.25, 0.0, 1.0]];

#[test]
fn a_hand_sculpts_a_cube() {
    let mut s = cube();
    let mut pictures = Camera::new(&s);
    let [from, middle, to] = TOP.map(|p| at(&mut s, p));
    photo(&mut s, &mut pictures, "brush-row");

    // a stroke raises the face along its way, as one step of undo
    s.drag(from, to);
    let began = Instant::now();
    rest(&mut s, &[1]);
    println!("one stroke at rest after {:?}", began.elapsed());
    photo(&mut s, &mut pictures, "one-stroke");
    let raised = far(&mut s, &TOP);
    assert!(raised.iter().all(|d| *d < -5e-3), "the face was not raised: {raised:?}");
    let beside = far(&mut s, &[[0.0, 0.45, 1.0], [0.5, 0.0, 0.5]]);
    assert!(beside.iter().all(|d| d.abs() < 1e-3), "it reached too far: {beside:?}");
    // and the box around it is larger on that side only, and not by much
    let picture = s.step(vec![]);
    let [low, high] = Gauge::new(picture.shown().unwrap().parts.all[0].shape.shape().unwrap()).tight();
    assert!((high[0] - low[0] - 1.0).abs() < 1e-3 && (high[1] - low[1] - 1.0).abs() < 1e-3);
    let top = -raised.iter().copied().fold(0.0, f64::min);
    let more = high[2] - low[2] - 1.0;
    assert!(top <= more && more < 3.0 * top, "{low:?} {high:?}, {top} high");
    s.key("Ctrl+Z");
    rest(&mut s, &[]);
    assert!(far(&mut s, &TOP).iter().all(|d| d.abs() < 1e-9));
    s.key("Ctrl+Shift+Z");
    rest(&mut s, &[1]);
    assert_eq!(far(&mut s, &TOP), raised);

    // the next one goes into the same step; with Ctrl it digs
    s.hold("Ctrl");
    s.drag(from, to);
    s.hold("");
    rest(&mut s, &[2]);
    let dug = far(&mut s, &TOP);
    assert!(
        dug.iter().zip(&raised).all(|(now, was)| now > was),
        "{dug:?} after {raised:?}"
    );

    // Grab takes hold of the shape and brings it where the hand goes, also where nothing was
    s.click_on("Grab");
    let [_, up, _] = camera(s.window.look()).axes();
    let over = |by: f64| [by * up[0], by * up[1], 1.0 + by * up[2]];
    let high = at(&mut s, over(0.2));
    s.drag(middle, high);
    rest(&mut s, &[3]);
    let pulled = far(&mut s, &[over(0.15)]);
    assert!(pulled[0] < 0.0, "it was not pulled: {pulled:?}");
    s.key("Ctrl+Z");
    rest(&mut s, &[2]);
    s.click_on("Draw");

    // Escape in the middle of a stroke leaves nothing of it, and neither an undo step
    let before = s.now().scene.write();
    s.go(from);
    s.press();
    for _ in 0..20 {
        s.go(middle);
        s.go(to);
        std::thread::sleep(Duration::from_millis(10));
    }
    s.key("Escape");
    s.release();
    rest(&mut s, &[2]);
    assert_eq!(s.now().scene.write(), before);
    assert_eq!(far(&mut s, &TOP), dug);
}

#[test]
fn a_sculpt_is_taken_off_as_an_object() {
    let mut s = cube();
    let [from, _, to] = TOP.map(|p| at(&mut s, p));
    s.drag(from, to);
    rest(&mut s, &[1]);
    let places = [TOP[1], [0.0, 0.0, 0.9], [0.0, 0.45, 1.0]];
    let raised = -far(&mut s, &places)[0];
    s.window.desk().run("sculpt_take_off", []);
    s.until(|n| n.scene.objects().len() == 2);
    let picture = s.step(vec![]);
    let parts = &picture.shown().unwrap().parts;
    assert_eq!(parts.all.len(), 2);
    let new = s.now().active.clone().unwrap();
    let of = |is_new: bool| {
        let part = parts.all.iter().find(|p| (p.object == new) == is_new).unwrap();
        Gauge::new(part.shape.shape().unwrap())
    };
    let cube = of(false);
    assert!(
        cube.probe().distance([0.0, 0.0, 0.5]).abs() < 1e-9,
        "the cube is as it was"
    );
    let off = of(true);
    let mut probe = off.probe();
    // the hill is there, and neither the cube nor a skin of it
    assert!(probe.distance([0.0, 0.0, 0.5 + 0.5 * raised]) < 0.0);
    for p in [[0.0, 0.0, 0.4], [0.0, 0.45, 0.5], [0.5, 0.0, 0.0]] {
        assert!(probe.distance(p) > 1e-4, "{p:?}");
    }
}

#[test]
fn brushes_are_as_they_were_left_after_the_next_start() {
    let mut s = cube();
    let set = |l: &mut Look| {
        l.sculpts.take("Clay");
        l.sculpts.set("strength", 0.3.into()).unwrap();
        l.sculpts.set("pixels", 77.0.into()).unwrap();
        l.sculpts.take("Grab");
        l.sculpts.mirror[0] = true;
    };
    set(s.window.look());
    s.step(vec![]);
    let was = s.window.look().sculpts.clone();
    let mut next = orrastra_window::Window::new(s.window.desk().clone());
    let now = &next.look().sculpts;
    assert_eq!(
        (&**now.name(), now.size().1, now.mirror),
        ("Grab", 77.0, [true, false, false])
    );
    let clay = |sculpts: &orrastra_core::Brushes| {
        let mut all = sculpts.clone();
        all.take("Clay");
        all.brush(false).write()
    };
    assert_eq!(clay(now), clay(&was));
}

#[test]
fn a_click_draws_a_straight_stroke_from_the_last_one() {
    let mut s = cube();
    let places = [[-0.3, -0.3, 1.0], [0.3, -0.3, 1.0], [0.3, 0.3, 1.0]];
    let [from, corner, to] = places.map(|p| at(&mut s, p));
    s.drag(corner, from);
    rest(&mut s, &[1]);
    // the one before is not at rest yet when the click comes
    s.drag(from, corner);
    let halfway = [[0.3, 0.0, 1.0], [0.0, 0.0, 1.0]];
    s.hold("Ctrl+Shift");
    s.click(to);
    s.hold("");
    rest(&mut s, &[3]);
    let raised = far(&mut s, &[places[1], halfway[0], places[2], halfway[1]]);
    assert!(raised[..3].iter().all(|d| *d < -5e-3), "not along the line: {raised:?}");
    assert!(raised[3].abs() < 1e-3, "{raised:?}");

    // the line is undone, and the next one starts where it did
    s.window.desk().run("undo", []);
    rest(&mut s, &[2]);
    let beside = at(&mut s, [-0.3, 0.3, 1.0]);
    s.hold("Ctrl+Shift");
    s.click(beside);
    s.hold("");
    rest(&mut s, &[3]);
    let raised = far(&mut s, &[halfway[1], halfway[0]]);
    assert!(raised[0] < -5e-3 && raised[1].abs() < 1e-3, "{raised:?}");
}

#[test]
fn a_pen_that_presses_less_does_less_and_its_other_end_digs() {
    let mut s = cube();
    let y = [-0.3, 0.0, 0.3];
    let hold = [(1.0, false), (0.3, false), (1.0, true)];
    for (i, (pressure, flipped)) in hold.into_iter().enumerate() {
        let [from, to] = [-0.2, 0.2].map(|x| at(&mut s, [x, y[i], 1.0]));
        s.pen = Some(orrastra_ui::Pen {
            pressure,
            tilt: [0.0; 2],
            turn: 0.0,
            flipped,
        });
        s.drag(from, to);
        rest(&mut s, &[i + 1]);
    }
    let picture = s.step(vec![]);
    let part = picture.shown().unwrap().parts.all[0].clone();
    let gauge = Gauge::new(part.shape.shape().expect("a solid"));
    let [full, light, dug] = y.map(|y| {
        let above = part.back.point([0.0, y, 2.0]);
        gauge.probe().hit(above, [0.0, 0.0, -1.0], 2.0).unwrap().far - 1.0
    });
    assert!(
        full < 2.0 * light && light < -1e-4 && dug > 1e-3,
        "{full} {light} {dug}"
    );
}

#[test]
fn a_press_beside_the_shape_turns_the_view_and_one_on_another_object_takes_that() {
    let mut s = cube();
    let was = camera(s.window.look());
    let corner = [view(&s).x + 90.0, view(&s).bottom() - 60.0];
    s.go(corner);
    s.press();
    // what it is on is found beside the window
    for i in 0..200 {
        s.go([corner[0] + i as f32, corner[1]]);
        std::thread::sleep(Duration::from_millis(2));
    }
    s.release();
    assert_ne!(camera(s.window.look()).eye(), was.eye());
    assert!(sculpts(&s).is_empty());

    let first = s.now().active.clone();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 2);
    let other = s.now().active.clone();
    s.window.desk().run("move", [("by", [5.0, 0.0, 0.0].into())]);
    s.until(|n| !n.picked.is_empty());
    let top = at(&mut s, TOP[1]);
    let around = at(&mut s, TOP[0]);
    assert_ne!(first, other);
    s.drag(top, around);
    s.until(|n| n.active == first);
    assert!(sculpts(&s).is_empty(), "the first click only says which one is meant");
    s.drag(top, around);
    rest(&mut s, &[1]);
}

#[test]
fn keys_change_the_brush() {
    let mut s = cube();
    let middle = at(&mut s, TOP[1]);
    s.go(middle);
    let size = |s: &mut Stage| s.window.look().sculpts.size().1;
    let was = size(&mut s);
    s.key("]");
    assert!((size(&mut s) - was * 1.1).abs() < 1e-9);
    // F: the rim follows the mouse, a click keeps it and lays nothing
    s.key("F");
    s.go([middle[0] + 30.0, middle[1]]);
    s.step(vec![Event::Press(Button::Left, 1)]);
    s.release();
    assert!((size(&mut s) - (was * 1.1 + 30.0)).abs() < 1e-3, "{}", size(&mut s));
    s.key("Shift+F");
    s.write("0.25");
    for key in ["0", ".", "2", "5"] {
        s.key(key);
    }
    s.key("Return");
    assert_eq!(s.window.look().sculpts.brush(false).number("strength"), 0.25);
    s.key("F");
    s.go(middle);
    s.key("Escape");
    assert!((size(&mut s) - (was * 1.1 + 30.0)).abs() < 1e-3);
    s.click_on("Grab");
    assert_eq!(&**s.window.look().sculpts.name(), "Grab");
    s.until(|_| true);
    assert!(sculpts(&s).is_empty());
}

/// How large the mesh of each shape in the view is.
fn meshes(s: &mut Stage) -> Vec<usize> {
    let picture = s.step(vec![]);
    let parts = &picture.shown().unwrap().parts;
    let bodies = parts.all.iter().flat_map(|p| &p.shape.bodies);
    bodies.filter_map(|b| Some(b.levels()?.patches.len())).collect()
}

fn until_meshed(s: &mut Stage, many: usize) {
    let began = Instant::now();
    while meshes(s).iter().filter(|m| **m > 0).count() < many {
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "a shape is missing in the view"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Draws until all plain views are the engine's.
fn until_by_rays(s: &mut Stage, camera: &mut Camera) {
    let began = Instant::now();
    loop {
        camera.take(s);
        let picture = s.step(vec![]);
        if picture.shown().unwrap().parts.is_by_rays() {
            return;
        }
        assert!(began.elapsed() < Duration::from_secs(180), "the engine draws nothing");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A mesh of a whole object is too rough for a small brush: its stroke fell through the cells.
#[test]
fn a_small_brush_is_seen_while_it_draws() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    until_by_rays(&mut s, &mut camera);
    s.window.look().sculpts.set("pixels", 12.0.into()).unwrap();
    let [from, to] = [-0.1, 0.1].map(|x| at(&mut s, [x, 0.0, 1.0]));
    s.go(from);
    s.press();
    s.go(to);
    let began = Instant::now();
    while far(&mut s, &[[0.0, 0.0, 1.0]])[0] > -1e-4 {
        assert!(began.elapsed() < Duration::from_secs(20), "nothing is seen");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(meshes(&mut s), [0], "the engine draws it from its own distances");
    s.release();
    rest(&mut s, &[1]);
    assert_eq!(meshes(&mut s), [0]);
    // when the engine fails, say for want of memory, the older drawing takes over, and it can only draw meshes
    let picture = s.step(vec![]);
    let by_rays = &picture.shown().unwrap().parts.plain.by_rays;
    by_rays.refused.store(true, std::sync::atomic::Ordering::Relaxed);
    until_meshed(&mut s, 1);
}

/// How bright the view is at some places.
fn bright(s: &mut Stage, camera: &mut Camera, places: &[V3]) -> Vec<u32> {
    let at: Vec<[f32; 2]> = places.iter().map(|p| at(s, *p)).collect();
    let pixels = camera.take(s);
    let wide = (s.size[0] * s.scale) as usize;
    let pixel = |p: [f32; 2]| {
        let [x, y] = p.map(|x| (x * s.scale) as usize);
        pixels[4 * (y * wide + x)..][..3].iter().map(|c| u32::from(*c)).sum()
    };
    at.into_iter().map(pixel).collect()
}

/// Draws until some of these places are less than half as bright as they were, and the others about the same.
#[track_caller]
fn until_dark(s: &mut Stage, camera: &mut Camera, places: &[V3], was: &[u32], dark: &[bool]) {
    let began = Instant::now();
    loop {
        let now = bright(s, camera, places);
        let same = |((now, was), dark): ((&u32, &u32), &bool)| (10 * now < 7 * was) == *dark;
        if now.iter().zip(was).zip(dark).all(same) {
            return;
        }
        let waited = began.elapsed();
        assert!(waited < stage::PATIENCE, "{was:?} became {now:?}, dark is {dark:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn what_is_masked_by_hand_is_darker_and_holds_still() {
    // without a card one picture of a sculpted shape takes up to 20 seconds in the whole window
    let mut s = cube_in([960.0, 540.0]);
    let mut camera = Camera::new(&s);
    until_by_rays(&mut s, &mut camera);
    let places = [[0.0, -0.01, 1.0], [0.0, -0.35, 1.0]];
    let was = bright(&mut s, &mut camera, &places);
    let [left, right, front, behind] = [[-0.2, 0.0], [0.2, 0.0], [0.0, -0.4], [0.0, 0.4]];
    let [left, right, front, behind] = [left, right, front, behind].map(|[x, y]| at(&mut s, [x, y, 1.0]));

    s.window.look().sculpts.take("Mask");
    s.drag(left, right);
    rest(&mut s, &[1]);
    until_dark(&mut s, &mut camera, &places, &was, &[true, false]);
    photo(&mut s, &mut camera, "masked");
    assert!(
        far(&mut s, &TOP).iter().all(|d| d.abs() < 1e-9),
        "the mask changed the shape"
    );

    s.window.look().sculpts.take("Draw");
    s.drag(front, behind);
    rest(&mut s, &[2]);
    let now = far(&mut s, &places);
    assert!(now[0].abs() < 1e-9 && now[1] < -5e-3, "{now:?}");
    photo(&mut s, &mut camera, "drawn-around-a-mask");

    s.window.look().sculpts.take("Mask");
    s.key("Ctrl+I");
    rest(&mut s, &[3]);
    until_dark(&mut s, &mut camera, &places, &was, &[false, true]);
    // Ctrl frees, and Shift does too: it would smooth the shape with other brushes
    for key in ["Shift", "Ctrl"] {
        s.hold(key);
        s.drag(front, behind);
        s.hold("");
        rest(&mut s, &[4]);
        until_dark(&mut s, &mut camera, &places, &was, &[false, false]);
        s.key("Ctrl+Z");
        rest(&mut s, &[3]);
        until_dark(&mut s, &mut camera, &places, &was, &[false, true]);
    }
    s.key("Alt+M");
    rest(&mut s, &[4]);
    until_dark(&mut s, &mut camera, &places, &was, &[false, false]);
}

/// What the mask leaves free goes with the arrows and with G, as an object does, and the cube itself stays.
#[test]
fn what_is_not_masked_is_moved_by_hand() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    let [left, right] = [[-0.2, 0.0, 1.0], [0.2, 0.0, 1.0]].map(|p| at(&mut s, p));
    s.window.look().sculpts.take("Mask");
    s.drag(left, right);
    rest(&mut s, &[1]);
    s.key("Ctrl+I");
    rest(&mut s, &[2]);
    s.window.look().sculpts.take("Transform");
    // the arrows come when the middle of what is free is known: along that of Z, in points as long on any screen
    let (began, top) = (Instant::now(), [0.0, 0.0, 1.0]);
    let long = 120.0 / f64::from(view(&s).h) * s.window.look().view().camera.half_at(top);
    let arrow = at(&mut s, [0.0, 0.0, 1.0 + long]);
    s.go(arrow);
    while s.window.ui_of(s.at).asks.cursor != Cursor::Grab {
        s.step(vec![]);
        assert!(began.elapsed() < Duration::from_secs(60), "no arrow comes");
        std::thread::sleep(Duration::from_millis(5));
    }
    photo(&mut s, &mut camera, "a-part-with-its-arrows");
    s.press();
    let zero = at(&mut s, top);
    s.go([arrow[0], arrow[1] - 9.0]);
    s.go([arrow[0], 2.0 * arrow[1] - zero[1]]);
    s.release();
    rest(&mut s, &[3]);
    let [up, still] = far(&mut s, &[top, [0.0, -0.4, 1.0]])[..] else {
        panic!()
    };
    assert!(up < -0.02 && still.abs() < 1e-3, "{up} {still}");
    s.key("Ctrl+Z");
    rest(&mut s, &[2]);

    for key in ["G", "Z"] {
        s.key(key);
    }
    s.write("0.1");
    s.key("Return");
    s.step(vec![]);
    rest(&mut s, &[3]);
    let now = far(&mut s, &[[0.0, 0.0, 1.1], [0.0, -0.4, 1.0]]);
    assert!(now.iter().all(|d| d.abs() < 3e-3), "{now:?}");
    photo(&mut s, &mut camera, "a-part-moved");
    // what is kept is the fine one
    let last = sculpts(&s)[0].setting("strokes").unwrap().write_short();
    assert!(last.contains("transform") && !last.contains("rough"), "{last}");
}

/// Project takes the top of a cube onto a block that stands a little higher, and lies over it. What was done stays when that block is
/// hidden, and other brushes go on from there.
#[test]
fn project_goes_onto_what_else_is_picked() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    let now = s.now();
    let cube = now.active.clone().unwrap();
    let places = [[-0.25, 0.0, 1.0], [0.25, 0.0, 1.0]].map(|p| at(&mut s, p));
    s.window.look().sculpts.take("Project");
    let began = Instant::now();
    s.drag(places[0], places[1]);
    while !{ s.window.desk().notice() }.is_some_and(|n| n.text.contains("nothing to go onto")) {
        s.step(vec![]);
        assert!(began.elapsed() < Duration::from_secs(60), "it says nothing");
        std::thread::sleep(Duration::from_millis(5));
    }

    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().iter().count() == 2 && n.active.as_ref() != Some(&cube));
    let other = s.now().active.clone().unwrap();
    s.window.desk().run("move", [("by", [0.3, 0.0, 0.03].into())]);
    let names = Value::List([&other, &cube].map(|id| Value::Text(id.clone())).into());
    s.window.desk().run("select", [("objects", names)]);
    s.until(|n| n.picked.len() == 2 && n.active.as_ref() == Some(&cube));
    s.drag(places[0], places[1]);
    rest(&mut s, &[1]);
    photo(&mut s, &mut camera, "projected");
    s.window.desk().run("hide", [("objects", Value::Text(other.clone()))]);
    s.until(|n| !n.picked.contains(&other));
    photo(&mut s, &mut camera, "projected-alone");
    let high = [[0.0, 0.0, 1.03], [-0.3, 0.0, 1.0], [0.0, 0.3, 1.0]];
    let now = far(&mut s, &high);
    assert!(now.iter().all(|d| d.abs() < 1e-3), "{now:?}");

    s.window.look().sculpts.take("Clay");
    s.drag(places[0], places[1]);
    rest(&mut s, &[2]);
    let now = far(&mut s, &high);
    assert!(now[0] < -0.002 && now[2].abs() < 1e-3, "{now:?}");
    photo(&mut s, &mut camera, "projected-and-clay");

    // the step has what it went onto, and another stroke takes nothing of it away
    s.window.desk().run("delete", [("objects", Value::Text(other.clone()))]);
    s.until(|n| n.scene.objects().get(&other).is_none());
    s.drag(places[0], places[1]);
    rest(&mut s, &[3]);
    let now = far(&mut s, &high);
    assert!(now[0] < -0.002 && now[2].abs() < 1e-3, "{now:?}");
}

/// What has no mesh stays in sight when something comes that the engine doesn't draw, and comes back soon after the card was lost.
#[test]
fn nothing_goes_out_of_sight_for_want_of_a_mesh() {
    let mut s = cube();
    let mut camera = Camera::new(&s);
    until_by_rays(&mut s, &mut camera);
    let middle = at(&mut s, [0.0, 0.0, 1.0]);
    s.go(middle);
    s.press();
    s.release();
    rest(&mut s, &[1]);
    assert_eq!(meshes(&mut s), [0]);
    let front = at(&mut s, [0.4, -0.4, 1.0]);
    let (x, y, wide) = (front[0] as usize, front[1] as usize, s.size[0] as usize);
    let color = |all: &[u8]| -> [u8; 3] { std::array::from_fn(|k| all[4 * (y * wide + x) + k]) };
    let of_cube = color(&camera.take(&mut s));
    let is_there = |all: &[u8]| (0..3).all(|k| color(all)[k].abs_diff(of_cube[k]) < 16);

    s.window
        .desk()
        .run("add_object", [("type", "field_nurbs_surface".into())]);
    let began = Instant::now();
    while meshes(&mut s).iter().filter(|m| **m > 0).count() < 2 {
        assert!(is_there(&camera.take(&mut s)), "gone after {:?}", began.elapsed());
        assert!(began.elapsed() < Duration::from_secs(60), "the meshes don't come");
    }
    assert!(is_there(&camera.take(&mut s)));
    s.key("Ctrl+Z");
    until_by_rays(&mut s, &mut camera);

    let picture = s.step(vec![]);
    let size = s.size;
    camera.lose(&s, &picture, size);
    let began = Instant::now();
    while !is_there(&camera.take(&mut s)) {
        assert!(began.elapsed() < Duration::from_secs(60), "it never comes back");
    }
    println!("back {:?} after the card was lost", began.elapsed());
}

/// The first picture of a stroke doesn't wait for the scene and the results: the stroke gives its shape to the view itself. Once they have it
/// too, it is the same one, and what was there before never comes back in between.
#[test]
fn a_stroke_is_seen_before_the_scene_has_it() {
    let mut s = cube();
    let place = at(&mut s, TOP[1]);
    let shown = |s: &mut Stage| {
        let parts = s.step(vec![]).shown().unwrap().parts.clone();
        (
            parts.all[0].shape.shape().unwrap().clone(),
            parts.ahead.is_some(),
            parts.is_settled(),
        )
    };
    s.go(place);
    let (bare, ..) = shown(&mut s);
    s.press();
    let began = Instant::now();
    let is_bare = |shape: &std::sync::Arc<orrastra_field::Shape>| std::sync::Arc::ptr_eq(shape, &bare);
    let (first, is_ahead, _) = loop {
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "nothing is seen of the stroke"
        );
        let now = shown(&mut s);
        if !is_bare(&now.0) {
            break now;
        }
    };
    assert!(is_ahead, "it came by the scene and the results");
    s.release();
    let last = loop {
        let (shape, is_ahead, is_settled) = shown(&mut s);
        assert!(!is_bare(&shape), "the cube as it was came back");
        if !is_ahead && is_settled && sculpts(&s).len() == 1 {
            break shape;
        }
        assert!(began.elapsed() < Duration::from_secs(40), "the scene never has it");
    };
    assert!(std::sync::Arc::ptr_eq(&first, &last), "the results have another shape");
}
