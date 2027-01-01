// SPDX-License-Identifier: GPL-3.0-or-later
//! Painting in the 3D view, by a hand.

mod stage;

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Look, Only};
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

fn camera(l: &mut Look) -> orrastra_core::Camera {
    l.view().camera
}

/// A cube of 1 m on the ground, as big as the view, and the Paint tool in the hand.
fn cube() -> Stage {
    let mut s = Stage::new();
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
    s.click_on("Paint Tool");
    s.step(vec![]);
    s
}

fn layers(s: &Stage) -> Vec<Arc<Node>> {
    let now = s.now();
    let all = now.scene.nodes().iter().filter(|(_, n)| *n.kind == *"paint_strokes");
    all.map(|(_, n)| n.clone()).collect()
}

fn many(node: &Node, setting: &str) -> usize {
    let all = node.setting(setting).and_then(Value::map);
    all.map_or(0, |all| all.iter().count())
}

/// Waits until the scene has a layer with so many strokes, and no other.
#[track_caller]
fn rest(s: &mut Stage, strokes: &[usize]) {
    s.until(|n| {
        let all = n.scene.nodes().iter().filter(|(_, n)| *n.kind == *"paint_strokes");
        all.map(|(_, n)| many(n, "strokes")).eq(strokes.iter().copied())
    });
}

/// How much more red than green and blue it is at this place of the scene, once that has come to rest near `wants`.
#[track_caller]
fn red(s: &mut Stage, pictures: &mut Camera, p: V3, wants: impl Fn(f64) -> bool, name: &str) {
    seen(s, pictures, p, |[r, g, b]| wants(r - g.max(b)), name);
}

/// Waits until the color at this place of the scene is as `wants` says, and keeps the picture.
#[track_caller]
fn seen(s: &mut Stage, pictures: &mut Camera, p: V3, wants: impl Fn([f64; 3]) -> bool, name: &str) {
    let place = at(s, p);
    s.go([view(s).x + 30.0, view(s).bottom() - 30.0]);
    let began = Instant::now();
    loop {
        let all = pictures.take(s);
        let i = 4 * (place[1] as usize * s.size[0] as usize + place[0] as usize);
        let now = [0, 1, 2].map(|k| f64::from(all[i + k]));
        if wants(now) {
            std::thread::sleep(Duration::from_millis(300));
            return pictures.save(s, name);
        }
        // without a card the engine's programs alone take half a minute, the first time, and over two on a slow machine
        if began.elapsed() > Duration::from_secs(240) {
            pictures.save(s, name);
            panic!("it stays at {now:?}");
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

const TOP: [V3; 3] = [[-0.25, 0.0, 1.0], [0.0, 0.0, 1.0], [0.25, 0.0, 1.0]];

#[test]
fn a_hand_paints_a_cube() {
    let mut s = cube();
    let mut pictures = Camera::new(&s);
    let [from, _, to] = TOP.map(|p| at(&mut s, p));
    let (gray, painted) = (|x: f64| x.abs() < 12.0, |x: f64| x > 60.0);

    // a stroke becomes a layer, and hangs on the face it lies on; it is one step of undo
    s.drag(from, to);
    let began = Instant::now();
    rest(&mut s, &[1]);
    println!("one stroke at rest after {:?}", began.elapsed());
    assert_eq!(many(&layers(&s)[0], "on"), 1);
    red(&mut s, &mut pictures, TOP[1], painted, "paint-one");
    red(&mut s, &mut pictures, [0.0, 0.45, 1.0], gray, "paint-one");
    s.key("Ctrl+Z");
    rest(&mut s, &[]);
    s.key("Ctrl+Shift+Z");
    rest(&mut s, &[1]);

    // the next one goes into the same layer; with Ctrl it takes away
    s.hold("Ctrl");
    s.drag(from, to);
    s.hold("");
    rest(&mut s, &[2]);
    red(&mut s, &mut pictures, TOP[1], gray, "paint-erased");

    // it paints what is turned on, and no color without that
    s.click_on("Roughness");
    s.click_on("Base Color");
    s.drag(from, to);
    rest(&mut s, &[3]);
    let strokes = layers(&s)[0].setting("strokes").and_then(Value::map).cloned().unwrap();
    let last = strokes.iter().last().unwrap().1.text().unwrap().to_owned();
    let last = Value::read(&last).unwrap();
    let paint = last.map().unwrap().map("brush").unwrap().map("paint").unwrap();
    let names: Vec<_> = paint.iter().map(|(name, _)| &**name).collect();
    assert_eq!(names, ["roughness"]);

    // Escape in the middle of a stroke leaves nothing of it
    let before = s.now().scene.write();
    s.go(from);
    s.press();
    for _ in 0..20 {
        s.go(to);
        s.go(from);
        std::thread::sleep(Duration::from_millis(10));
    }
    s.key("Escape");
    s.release();
    rest(&mut s, &[3]);
    assert_eq!(s.now().scene.write(), before);
}

/// With a painted mask picked the same brush paints that, in numbers and not in colors.
#[test]
fn a_hand_paints_a_mask() {
    let mut s = cube();
    s.window.desk().run("add_paint_layer", []);
    s.window.desk().run("add_mask", [("mask", "painted".into())]);
    s.until(|n| n.scene.nodes().iter().any(|(_, n)| *n.kind == *"mask_painted"));
    let [from, _, to] = TOP.map(|p| at(&mut s, p));
    s.drag(from, to);
    s.until(|n| n.scene.nodes().iter().any(|(_, n)| many(n, "strokes") == 1));
    let now = s.now();
    let mask = now.scene.nodes().iter().find(|(_, n)| *n.kind == *"mask_painted");
    let strokes = mask.unwrap().1.setting("strokes").unwrap().map().unwrap().clone();
    let stroke = Value::read(strokes.iter().next().unwrap().1.text().unwrap()).unwrap();
    let paint = stroke.map().unwrap().map("brush").unwrap().map("paint").unwrap();
    assert_eq!(
        paint.iter().map(|(k, v)| (&**k, v.number())).collect::<Vec<_>>(),
        [("mask", Some(1.0))]
    );

    // and is looked at alone: white where it was painted, black elsewhere, until Escape
    let mut pictures = Camera::new(&s);
    s.key("Shift+V");
    assert_eq!(s.window.look().view().only, Some(Only::Mask));
    let is = |x: f64| move |color: [f64; 3]| color.iter().all(|c| (c - x).abs() < 4.0);
    seen(&mut s, &mut pictures, TOP[1], is(255.0), "mask-alone");
    seen(&mut s, &mut pictures, [0.0, 0.45, 1.0], is(0.0), "mask-alone");
    s.key("Escape");
    assert_eq!(s.window.look().view().only, None);
    s.key("V");
    s.key("V");
    seen(&mut s, &mut pictures, TOP[1], is(127.0), "roughness-alone");
}
