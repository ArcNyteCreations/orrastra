// SPDX-License-Identifier: GPL-3.0-or-later
//! What the view shows, and what a click picks, are the same thing at the same place.

use std::sync::Arc;
use std::time::Duration;

use orrastra_core::{Camera, hall as practice};
use orrastra_gpu::{Card, Turns};
use orrastra_scene::{Map, Node, Object, Scene, Value, Wire};
use orrastra_view::{Eye, Parts, Shown, Viewer};

/// A scene as a camera sees it.
fn seen(parts: &Parts, camera: &Camera) -> Shown {
    Shown {
        parts: parts.clone(),
        picked: [].into(),
        active: None,
        eye: Eye {
            at: camera.eye(),
            axes: camera.axes(),
            half: if camera.flat { camera.half() } else { camera.spread },
            flat: camera.flat,
            before: camera.before(),
            side: false,
        },
        colors: true,
        grid: false,
        axes: false,
        xray: false,
        hidden: Arc::default(),
    }
}

/// Draws a scene and gives the pixels.
fn drawn(turns: &mut Turns, viewer: &mut Viewer, parts: &Parts, camera: &Camera, size: [u32; 2]) -> Vec<u8> {
    let shown = seen(parts, camera);
    let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
    viewer.draw(&mut work, 0, &shown, size).unwrap();
    work.send().unwrap();
    viewer.picture(0).unwrap().read(turns).unwrap()
}

/// Coming close to things the card needs long for used to hold the window up, for a tenth of a second and more: the card has
/// to notice by itself, before it draws all of them.
#[test]
fn a_picture_that_would_take_too_long_stays_rough() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut turns = Turns::new(&card).unwrap();
    let parts = Parts::of(&scene(shape("field_box", "{}"), &PLACES), &Parts::default(), || Ok(())).unwrap();
    let mut camera = Camera::FIRST;
    camera.distance = 12.0;
    let size = [480, 270];
    let whole = drawn(&mut turns, &mut Viewer::new(&card).unwrap(), &parts, &camera, size);
    for (most, all) in [(1e-3, false), (60_000.0, true)] {
        let mut viewer = Viewer::new(&card).unwrap();
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        let shown = seen(&parts, &camera);
        viewer
            .draw_quickly(&mut work, 0, &shown, size, ["rough", "whole"], most)
            .unwrap();
        work.send().unwrap();
        let got = viewer.picture(0).unwrap().read(&mut turns).unwrap();
        assert_eq!(got == whole, all, "with {most} ms");
        // the rough one still shows the same, as well as it can
        let off: u64 = got.iter().zip(&whole).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
        assert!(off / (got.len() as u64) < 4, "it shows something else");
    }
    assert_eq!(card.mistakes(), 0);
}

/// Objects by their settings, as a file has them, all of them showing one shape.
fn scene(shape: Node, objects: &[&str]) -> Scene {
    let mut scene = Scene::new();
    scene.set_node("shape", shape);
    for (i, settings) in objects.iter().enumerate() {
        let mut object = Object::new(&format!("thing {i}"), Some("shape"));
        let Value::Map(all) = Value::read(settings).unwrap() else {
            panic!("no settings")
        };
        all.iter().for_each(|(name, value)| object.set(name, value.clone()));
        scene.set_object(&format!("thing{i}"), object);
    }
    scene
}

fn shape(kind: &str, settings: &str) -> Node {
    let Value::Map(settings) = Value::read(settings).unwrap() else {
        panic!("no settings")
    };
    Node::new(kind, settings, [0.0; 2])
}

/// Turned, stretched unevenly, mirrored, about an origin of their own, beside a stretched parent, and far too flat.
const PLACES: [&str; 6] = [
    r#"{"location": [-3, 0, 0], "rotation": [30, 40, 50], "scale": [2, 0.5, 1]}"#,
    r#"{"location": [0, 0, 0], "rotation": [10, 0, 80], "scale": [-1, 1.5, 0.7]}"#,
    r#"{"location": [3, 0, 0], "rotation": [0, 60, 0], "origin": [0.5, 0.5, 0.5], "origin_rotation": [0, 0, 30], "scale": [1, 1, 2]}"#,
    r#"{"location": [0.5, 2, 1], "rotation": [0, 0, 45], "parent": "thing0", "scale": [0.5, 1, 1]}"#,
    r#"{"location": [0, -3, 0], "scale": [1, 0.002, 1]}"#,
    r#"{"location": [0, 0, 3], "scale": [1, 0, 1]}"#,
];

#[test]
fn a_click_picks_what_is_seen() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, mut viewer) = (Turns::new(&card).unwrap(), Viewer::new(&card).unwrap());
    let size = [480, 270];
    let cut = {
        let mut cut = scene(shape("field_boolean", r#"{"mode": "subtract"}"#), &PLACES);
        cut.set_node("box", shape("field_box", "{}"));
        cut.set_node("hole", shape("field_cylinder", r#"{"radius": 0.3, "height": 2}"#));
        cut.add_wire(Wire::new("box", "field", "shape", "a"));
        cut.add_wire(Wire::new("hole", "field", "shape", "b"));
        cut
    };
    let cones = scene(shape("field_cone", r#"{"top_radius": 0.1}"#), &PLACES);
    let hall = ([-10.0, 0.0, 1.5], [(26.0, false), (3.0, false), (26.0, true)]);
    let few = ([0.0, 0.0, 0.3], [(8.0, false), (4.0, false), (8.0, true)]);
    for (scene, many, (target, views)) in [(practice(), 2406, hall), (cut, 5, few), (cones, 5, few)] {
        let parts = Parts::of(&scene, &Parts::default(), || Ok(())).unwrap();
        assert_eq!(parts.all.len(), many, "what is scaled to nothing isn't seen");
        assert!(parts.all.iter().all(|p| !p.shape.partly));
        for (distance, flat) in views {
            let camera = Camera {
                target,
                distance,
                flat,
                ..Camera::FIRST
            };
            let pixels = drawn(&mut turns, &mut viewer, &parts, &camera, size);
            let (mut all, mut met, mut same) = (0, 0, 0);
            for y in (3..size[1]).step_by(13) {
                for x in (3..size[0]).step_by(13) {
                    let [w, h] = size.map(f64::from);
                    let hit = |dx: f64, dy: f64| {
                        let [x, y] = [f64::from(x) + 0.5 + dx, f64::from(y) + 0.5 + dy];
                        let [from, way] = camera.ray([x / h * 2.0 - w / h, 1.0 - y / h * 2.0]);
                        parts.hit(from, way).map(|(_, p)| p.color)
                    };
                    let here = hit(0.0, 0.0);
                    // edges are softened, so only places inside something count
                    let around = [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];
                    if around.iter().any(|(dx, dy)| hit(*dx, *dy) != here) {
                        continue;
                    }
                    let i = (y * size[0] + x) as usize * 4;
                    let light = [0, 1, 2].map(|c| (f32::from(pixels[i + c]) / 255.0).powi(2));
                    // light only makes an object's color brighter or darker; what is behind everything is gray
                    let color = here.unwrap_or([1.0; 3]);
                    let long = |v: [f32; 3]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
                    let off = [0, 1, 2].map(|c| light[c] / long(light) - color[c] / long(color));
                    all += 1;
                    met += usize::from(here.is_some());
                    same += usize::from(long(off) < 0.03);
                }
            }
            println!("{same} of {all} places at {distance} m, {met} on something");
            assert!(
                all > 300 && met > 20 && same * 100 >= all * 99,
                "{same} of {all} places, {met} on something"
            );
        }
    }
    assert_eq!(card.mistakes(), 0);
}

/// A stretched box looks like a box of that size, the light on it too, and a mirrored cone like one that stands on its tip.
#[test]
fn scale_looks_like_size() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, mut viewer) = (Turns::new(&card).unwrap(), Viewer::new(&card).unwrap());
    let size = [320, 240];
    let turn = r#""location": [1, 0.5, 0], "rotation": [20, 30, 40]"#;
    let bodies = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let pairs = [
        (
            "field_box",
            bodies(r#"{"size": [1, 1, 1]}"#, r#"{"size": [2, 0.5, 1.5]}"#),
            "[2, 0.5, 1.5]",
        ),
        (
            "field_cone",
            bodies(
                r#"{"bottom_radius": 0.8, "top_radius": 0.2}"#,
                r#"{"bottom_radius": 0.2, "top_radius": 0.8}"#,
            ),
            "[1, 1, -1]",
        ),
    ];
    for (kind, (plain, sized), scale) in pairs {
        for flat in [false, true] {
            let camera = Camera {
                target: [1.0, 0.5, 0.0],
                flat,
                ..Camera::FIRST
            };
            let mut picture = |settings: &str, place: String| {
                let scene = scene(shape(kind, settings), &[&place]);
                let parts = Parts::of(&scene, &Parts::default(), || Ok(())).unwrap();
                drawn(&mut turns, &mut viewer, &parts, &camera, size)
            };
            let scaled = picture(&plain, format!("{{{turn}, \"scale\": {scale}}}"));
            let same = picture(&sized, format!("{{{turn}}}"));
            let off = scaled.iter().zip(&same).filter(|(a, b)| a.abs_diff(**b) > 6).count();
            let seen = same.chunks(4).filter(|p| p[0].abs_diff(p[1]) > 8).count();
            assert!(seen > 2000 && off < seen / 50, "{kind}: {off} differ, {seen} seen");
        }
    }
    // and 14 km from the middle of the world it is as steady as in it
    let mut at = |x: f64| {
        let place = format!(r#"{{"location": [{x}, {x}, 0], "rotation": [20, 30, 40], "scale": [2, 1, -1]}}"#);
        let parts = Parts::of(
            &scene(shape("field_box", "{}"), &[&place]),
            &Parts::default(),
            || Ok(()),
        )
        .unwrap();
        let camera = Camera {
            target: [x, x, 0.0],
            distance: 1.0,
            ..Camera::FIRST
        };
        drawn(&mut turns, &mut viewer, &parts, &camera, size)
    };
    let (near, far) = (at(0.0), at(10_000.0));
    let off = near.iter().zip(&far).filter(|(a, b)| a.abs_diff(**b) > 6).count();
    assert!(off < 100, "{off} differ far away");
    assert_eq!(card.mistakes(), 0);
}

/// Shapes of every kind, moved, turned, cut and joined, and where the old app says rays meet them (tests/old-app/shapes.py).
#[test]
fn shapes_are_where_the_old_app_has_them() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/old-app/answers/shapes.json");
    let Value::Map(all) = Value::read(&std::fs::read_to_string(file).unwrap()).unwrap() else {
        panic!("not a scene");
    };
    let list = |name| all.get(name).and_then(Value::list).unwrap();
    let mut scene = Scene::new();
    for node in list("nodes") {
        let Value::Map(node) = node else { panic!("no node") };
        let Some(Value::Map(settings)) = node.get("params") else {
            panic!("no settings")
        };
        let made = Node::new(node.text("type").unwrap(), settings.clone(), [0.0; 2]);
        scene.set_node(node.text("id").unwrap(), made);
    }
    for wire in list("wires") {
        let [from, to, into] = [0, 1, 2].map(|i| wire.list().unwrap()[i].text().unwrap());
        scene.add_wire(Wire::new(from, "field", to, into));
    }
    let (mut met, mut wrong) = (0, vec![]);
    for rays in list("rays").chunk_by(|a, b| a.list().unwrap()[0] == b.list().unwrap()[0]) {
        let name = rays[0].list().unwrap()[0].text().unwrap();
        let mut one = scene.clone();
        one.set_object("thing", Object::new("thing", Some(name)));
        let parts = Parts::of(&one, &Parts::default(), || Ok(())).unwrap();
        assert!(
            parts.all.len() == 1 && !parts.all[0].shape.partly,
            "{name} is not all there"
        );
        for ray in rays {
            let ray = ray.list().unwrap();
            let [x, y, z, a, b, c] = ray[1].numbers().unwrap();
            let (want, ours) = (ray[2].number(), parts.hit([x, y, z], [a, b, c]).map(|h| h.0));
            met += usize::from(want.is_some());
            if want.is_some() != ours.is_some() || want.zip(ours).is_some_and(|(a, b)| (a - b).abs() > 2e-5) {
                wrong.push(format!("{name}: {want:?} there, {ours:?} here"));
            }
        }
    }
    assert!(met > 200 && wrong.is_empty(), "{met} met, wrong: {wrong:#?}");
}

/// Files can hold these; one of them once took all the memory, the other never ended.
#[test]
fn shapes_made_of_themselves_are_drawn_in_part() {
    let object = |scene: &mut Scene, node: &str| scene.set_object("thing", Object::new("thing", Some(node)));
    let boolean = || Node::new("field_boolean", Map::default(), [0.0; 2]);
    // Each is the one before it, twice.
    let mut twice = Scene::new();
    twice.set_node("n0", Node::new("field_box", Map::default(), [0.0; 2]));
    for i in 1..60 {
        let (from, to) = (format!("n{}", i - 1), format!("n{i}"));
        twice.set_node(&to, boolean());
        twice.add_wire(Wire::new(&from, "field", &to, "a"));
        twice.add_wire(Wire::new(&from, "field", &to, "b"));
    }
    object(&mut twice, "n59");
    let mut ring = Scene::new();
    ring.set_node("box", Node::new("field_box", Map::default(), [0.0; 2]));
    ring.set_node("a", boolean());
    ring.set_node("b", boolean());
    for (from, to, into) in [("box", "a", "a"), ("b", "a", "b"), ("a", "b", "a")] {
        ring.add_wire(Wire::new(from, "field", to, into));
    }
    object(&mut ring, "a");
    for scene in [twice, ring] {
        let parts = Parts::of(&scene, &Parts::default(), || Ok(())).unwrap();
        assert!(parts.all.len() == 1 && parts.all[0].shape.partly);
        let again = Parts::of(&scene, &parts, || Ok(())).unwrap();
        assert!(Arc::ptr_eq(&parts.all[0], &again.all[0]), "nothing changed");
    }
}
