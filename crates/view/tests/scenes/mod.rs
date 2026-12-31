// SPDX-License-Identifier: GPL-3.0-or-later
//! Small scenes, and working out what they show.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use orrastra_core::{Desk, Urgency};
use orrastra_nodes::Time;
use orrastra_scene::{Node, Object, Scene, Value, Wire};
use orrastra_view::{Parts, Surfaces};

/// What a scene looks like once all of it is worked out, and how many nodes that took.
pub fn made(desk: &Desk, scene: &Scene, old: &Parts) -> (Parts, usize) {
    made_at(desk, scene, Time::first(scene), old, true)
}

/// At a moment, and with the first, rough meshes of its surfaces if not `finer`.
pub fn made_at(desk: &Desk, scene: &Scene, time: Time, old: &Parts, finer: bool) -> (Parts, usize) {
    static VERSION: AtomicU64 = AtomicU64::new(1);
    let version = VERSION.fetch_add(1, Ordering::Relaxed);
    let engine = desk.engine();
    engine.want("view", version, scene, time, Urgency::View, move |scene| {
        Parts::wants(scene, time)
    });
    loop {
        let results = engine.results("view");
        if results.done && results.version == version {
            let parts = meshed(desk, finer, |surfaces| {
                Parts::of(scene, version, time, &results, surfaces, old, None).unwrap()
            });
            return (parts, results.worked);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The parts once their surfaces have meshes.
pub fn meshed(desk: &Desk, finer: bool, parts: impl Fn(&Surfaces) -> Parts) -> Parts {
    thread_local!(static LAST: RefCell<Arc<Surfaces>> = RefCell::default());
    let mut surfaces = LAST.with_borrow(Arc::clone);
    loop {
        let parts = parts(&surfaces);
        if !surfaces.lack(&parts, finer) {
            return parts;
        }
        let (send, more) = std::sync::mpsc::channel();
        let work = move |job: &_| surfaces.more(&parts, job);
        let after = move |made| send.send(made).unwrap();
        desk.jobs().start("", "Surfaces", Urgency::View, work, after);
        surfaces = Arc::new(more.recv().unwrap().unwrap());
        LAST.set(surfaces.clone());
    }
}

/// Objects by their settings, as a file has them, all of them showing one shape.
pub fn scene(shape: Node, objects: &[&str]) -> Scene {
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

pub fn shape(kind: &str, settings: &str) -> Node {
    let Value::Map(settings) = Value::read(settings).unwrap() else {
        panic!("no settings")
    };
    Node::new(kind, settings, [0.0; 2])
}

/// A scene of one object that shows the last of these nodes. The wires as "from.output to.input".
pub fn wired(nodes: &[(&str, &str, &str)], wires: &[&str]) -> Scene {
    let mut scene = Scene::new();
    for (id, kind, settings) in nodes {
        scene.set_node(id, shape(kind, settings));
    }
    for wire in wires {
        let (from, to) = wire.split_once(' ').unwrap();
        let ((from, output), (to, input)) = (from.split_once('.').unwrap(), to.split_once('.').unwrap());
        scene.add_wire(Wire::new(from, output, to, input));
    }
    scene.set_object("all", Object::new("all", nodes.last().map(|node| node.0)));
    scene
}

/// Copies of copies, turned, stretched and mirrored, beside points that stand for nothing.
pub fn crowd() -> Scene {
    let wires = [
        "small.geometry few.points",
        "box.geometry few.things",
        "ground.geometry many.points",
        "few.geometry many.things",
    ];
    wired(
        &[
            ("small", "grid", r#"{"size": [0.5, 0.5, 0], "rows": 2, "columns": 2}"#),
            ("box", "box_mesh", r#"{"size": [0.2, 0.3, 0.4]}"#),
            (
                "few",
                "instance_on_points",
                r#"{"rotation": [20, 30, 0], "scale": [1, -1, 0.5]}"#,
            ),
            ("ground", "grid", r#"{"size": [6, 6, 0], "rows": 5, "columns": 5}"#),
            (
                "many",
                "instance_on_points",
                r#"{"random_turn": 180, "random_size": 0.5}"#,
            ),
        ],
        &wires,
    )
}

/// Turned, stretched unevenly, mirrored, about an origin of their own, beside a stretched parent, and far too flat.
pub const PLACES: [&str; 6] = [
    r#"{"location": [-3, 0, 0], "rotation": [30, 40, 50], "scale": [2, 0.5, 1]}"#,
    r#"{"location": [0, 0, 0], "rotation": [10, 0, 80], "scale": [-1, 1.5, 0.7]}"#,
    r#"{"location": [3, 0, 0], "rotation": [0, 60, 0], "origin": [0.5, 0.5, 0.5], "origin_rotation": [0, 0, 30], "scale": [1, 1, 2]}"#,
    r#"{"location": [0.5, 2, 1], "rotation": [0, 0, 45], "parent": "thing0", "scale": [0.5, 1, 1]}"#,
    r#"{"location": [0, -3, 0], "scale": [1, 0.002, 1]}"#,
    r#"{"location": [0, 0, 3], "scale": [1, 0, 1]}"#,
];
