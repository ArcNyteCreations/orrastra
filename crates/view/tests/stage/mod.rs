// SPDX-License-Identifier: GPL-3.0-or-later
//! What the tests share: a scene worked out, and a picture of it.
#![allow(dead_code)] // each uses some of it

#[path = "../../../gpu/tests/lent/mod.rs"]
mod lent;

#[allow(unused_imports)] // not each makes pictures
pub use lent::card;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::Result;
use orrastra_core::{Camera, Desk, Urgency};
use orrastra_field::Shape;
use orrastra_geometry::Bench;
use orrastra_gpu::Turns;
use orrastra_nodes::{Data, Results, Time, Want};
use orrastra_render::Subject;
use orrastra_scene::{Node, Object, Scene, Value, Wire};
use orrastra_view::{Eye, Left, Parts, Shown, Subjects, Surfaces, Viewer};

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
            // as in the window, each goes on from the one before
            let mut old = old.clone();
            let parts = meshed(desk, finer, |surfaces| {
                old = of(desk, scene, version, time, &results, surfaces, &old);
                old.clone()
            });
            return (parts, results.worked);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// What a job makes.
pub fn in_a_job<T: Send + 'static>(desk: &Desk, work: impl FnOnce(&Bench) -> Result<T> + Send + 'static) -> T {
    in_a_job_at(desk, Urgency::View, work)
}

pub fn in_a_job_at<T: Send + 'static>(
    desk: &Desk,
    urgency: Urgency,
    work: impl FnOnce(&Bench) -> Result<T> + Send + 'static,
) -> T {
    let (send, made) = std::sync::mpsc::channel();
    let engine = desk.engine().clone();
    let work = move |job: &_| work(&engine.bench(job));
    let after = move |made: Result<T>| send.send(made).unwrap();
    desk.jobs().start("", "Test", urgency, work, after);
    made.recv().unwrap().unwrap()
}

/// [`Parts::subject`] in a job.
pub fn subject(desk: &Desk, parts: &Parts, scene: &Scene, results: &Arc<Results>) -> (Subject, Vec<String>) {
    let (parts, scene, results) = (parts.clone(), scene.clone(), results.clone());
    in_a_job(desk, move |bench| parts.subject(&scene, &results, None, bench))
}

/// What the engine gets once the nodes that say how things look are worked out too.
pub fn with_looks(desk: &Desk, scene: &Scene, parts: &Parts) -> (Subject, Vec<String>, Arc<Results>) {
    static VERSION: AtomicU64 = AtomicU64::new(1);
    let version = VERSION.fetch_add(1, Ordering::Relaxed);
    let (engine, time) = (desk.engine(), Time::first(scene));
    engine.want("picture", version, scene, time, Urgency::View, move |scene| {
        // and each mask, for who looks at one alone
        let masks = scene.nodes().iter().filter(|(_, n)| n.kind.starts_with("mask_"));
        let masks = masks.map(|(id, _)| Want {
            node: id.clone(),
            facts: false,
        });
        Parts::default().looks(scene, time).into_iter().chain(masks).collect()
    });
    let results = loop {
        let results = engine.results("picture");
        if results.done && results.version == version {
            break results;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let (subject, wrong) = subject(desk, parts, scene, &results);
    (subject, wrong, results)
}

/// [`Subjects::next`] in a job.
pub fn next(
    desk: &Desk,
    old: &Subjects,
    parts: &Parts,
    scene: &Scene,
    results: &Arc<Results>,
    views: &[Left],
) -> Subjects {
    let (old, parts, scene) = (old.clone(), parts.clone(), scene.clone());
    let (results, views) = (results.clone(), views.to_vec());
    in_a_job(desk, move |bench| {
        old.next(&parts, &scene, &results, &views, &Surfaces::default(), bench)
    })
}

/// [`Parts::of`] in a job.
#[allow(clippy::too_many_arguments)]
pub fn of(
    desk: &Desk,
    scene: &Scene,
    version: u64,
    time: Time,
    results: &Arc<Results>,
    surfaces: &Arc<Surfaces>,
    old: &Parts,
) -> Parts {
    let (scene, results, surfaces, old) = (scene.clone(), results.clone(), surfaces.clone(), old.clone());
    in_a_job(desk, move |bench| {
        Parts::of(&scene, version, time, &results, &surfaces, &old, bench)
    })
}

/// The parts once their surfaces have meshes.
pub fn meshed(desk: &Desk, finer: bool, mut parts: impl FnMut(&Arc<Surfaces>) -> Parts) -> Parts {
    thread_local!(static LAST: RefCell<Arc<Surfaces>> = RefCell::default());
    let mut surfaces = LAST.with_borrow(Arc::clone);
    loop {
        let parts = parts(&surfaces);
        if !surfaces.lack(&parts, finer) {
            return parts;
        }
        surfaces = Arc::new(in_a_job(desk, move |bench| surfaces.more(&parts, bench)));
        LAST.set(surfaces.clone());
    }
}

/// What an object shows whose node made this shape.
pub fn parts(desk: &Desk, shape: Arc<Shape>) -> Parts {
    let version = desk.engine().results("view").version + 1;
    let scene: Scene = wired(&[("part", "field_box", "{}")], &[]);
    let time = Time::first(&scene);
    let engine = desk.engine();
    engine.want("view", version, &scene, time, Urgency::View, move |s| {
        Parts::wants(s, time)
    });
    let results = loop {
        let results = engine.results("view");
        if results.done && results.version == version {
            break results;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let mut all = HashMap::clone(&results.all);
    all.values_mut()
        .for_each(|o| o.data = Some([Data::Field(shape.clone())].into()));
    let results = Arc::new(Results {
        all: Arc::new(all),
        ..Results::clone(&results)
    });
    meshed(desk, true, |surfaces| {
        of(desk, &scene, version, time, &results, surfaces, &Parts::default())
    })
}

/// A scene as a camera sees it.
pub fn seen(parts: &Parts, camera: &Camera) -> Shown {
    Shown {
        parts: parts.clone(),
        picked: [].into(),
        active: None,
        hover: None,
        eye: Eye {
            at: camera.eye(),
            axes: camera.axes(),
            half: if camera.flat { camera.half() } else { camera.spread },
            flat: camera.flat,
            before: camera.before(),
            side: false,
        },
        colors: true,
        by_material: false,
        cavity: None,
        shine: Default::default(),
        wires: None,
        grid: false,
        axes: false,
        xray: None,
        stripes: false,
        sides: false,
        lens: None,
        peaking: None,
        masked: None,
        hidden: Arc::default(),
        rendering: None,
    }
}

pub fn pixels(strips: u32, turns: &mut Turns, viewer: &mut Viewer, shown: &Shown, size: [u32; 2]) -> Vec<u8> {
    let mut strip = 0;
    while strip < strips {
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        viewer
            .draw_part(&mut work, 0, shown, size, [strip, strips], "view")
            .unwrap();
        work.send().unwrap();
        // all strips show the same: the first one waits for what is on its way
        let begins_anew = strips > 1 && viewer.waits();
        strip = if begins_anew { 0 } else { strip + 1 };
    }
    // until all of it is on the card
    for _ in 0..1000 {
        if !viewer.waits() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        viewer.draw(&mut work, 0, shown, size, "view").unwrap();
        work.send().unwrap();
    }
    assert!(!viewer.waits());
    viewer.picture(0).unwrap().read(turns).unwrap()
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
