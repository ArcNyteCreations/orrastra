// SPDX-License-Identifier: GPL-3.0-or-later
//! What the tests share: a scene worked out, and a picture of it.
#![allow(dead_code)] // each uses some of it

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::Result;
use orrastra_core::{Camera, Desk, Urgency};
use orrastra_geometry::Bench;
use orrastra_gpu::Turns;
use orrastra_nodes::{Results, Time};
use orrastra_scene::{Node, Object, Scene, Value, Wire};
use orrastra_view::{Eye, Parts, Shown, Surfaces, Viewer};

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
    let (send, made) = std::sync::mpsc::channel();
    let engine = desk.engine().clone();
    let work = move |job: &_| work(&engine.bench(job));
    let after = move |made: Result<T>| send.send(made).unwrap();
    desk.jobs().start("", "Test", Urgency::View, work, after);
    made.recv().unwrap().unwrap()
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
        grid: false,
        axes: false,
        xray: None,
        hidden: Arc::default(),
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
