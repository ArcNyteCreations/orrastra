// SPDX-License-Identifier: GPL-3.0-or-later
//! An engine with its own threads, and scenes made in a few words.

#![allow(dead_code)] // each test uses some of it

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use orrastra_geometry::{Bench, Geometry};
use orrastra_jobs::{Job, Jobs, Urgency};
use orrastra_nodes::{Data, Engine, NodeCode, Results, Time, Want};
use orrastra_scene::{Map, Node, Scene, Value, Wire};
use orrastra_store::Store;

pub struct Works {
    pub jobs: Jobs,
    pub store: Store,
    pub engine: Engine,
    version: AtomicU64,
    _folder: tempfile::TempDir,
}

impl Works {
    pub fn new(threads: usize, hold: u64, more: &'static [NodeCode]) -> Works {
        let folder = tempfile::tempdir().unwrap();
        let (jobs, store) = (Jobs::new(threads), Store::new(folder.path().into(), hold));
        Works {
            engine: Engine::new(&jobs, &store, more, || {}),
            jobs,
            store,
            version: AtomicU64::new(0),
            _folder: folder,
        }
    }

    pub fn work<const N: usize>(&self, scene: &Scene, nodes: [&str; N]) -> Arc<Results> {
        self.ask(scene, nodes.map(want).into(), Urgency::View)
    }

    pub fn ask(&self, scene: &Scene, wants: Vec<Want>, urgency: Urgency) -> Arc<Results> {
        self.want(scene, wants, urgency);
        self.wait()
    }

    pub fn ask_at(&self, scene: &Scene, time: Time, wants: Vec<Want>, urgency: Urgency) -> Arc<Results> {
        self.want_at(scene, time, wants, urgency);
        self.wait()
    }

    pub fn want(&self, scene: &Scene, wants: Vec<Want>, urgency: Urgency) {
        self.want_at(scene, Time::first(scene), wants, urgency);
    }

    fn want_at(&self, scene: &Scene, time: Time, wants: Vec<Want>, urgency: Urgency) {
        let version = self.version.fetch_add(1, Ordering::Relaxed) + 1;
        self.engine.want("test", version, scene, time, urgency, move |_| wants);
    }

    pub fn wait(&self) -> Arc<Results> {
        let began = Instant::now();
        loop {
            let results = self.engine.results("test");
            if results.done && results.version == self.version.load(Ordering::Relaxed) {
                return results;
            }
            assert!(began.elapsed() < Duration::from_secs(60), "it never ends");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn bench(&self) -> Bench {
        let (to, from) = channel();
        let work = move |job: &Arc<Job>| Ok(to.send(job.clone())?);
        self.jobs.start("", "Test", Urgency::Hand, work, |_| {});
        Bench {
            job: from.recv().unwrap(),
            store: self.store.clone(),
        }
    }
}

pub fn want(node: &str) -> Want {
    Want {
        node: node.into(),
        facts: false,
    }
}

pub fn node<const N: usize>(scene: &mut Scene, name: &str, kind: &str, settings: [(&str, Value); N]) {
    let settings: Map = settings.into_iter().map(|(n, v)| (n.into(), v)).collect();
    scene.set_node(name, Node::new(kind, settings, [0.0; 2]));
}

pub fn muted(node: &Node) -> Node {
    let mut scene = Scene::new();
    scene.set_node("node", node.clone());
    let text = scene
        .write()
        .replace("\"params\"", "\"flags\": {\"bypass\": true}, \"params\"");
    (**Scene::read(&text).unwrap().nodes().get("node").unwrap()).clone()
}

/// From "node.output" to "node.input".
pub fn wire(scene: &mut Scene, from: &str, to: &str) {
    let ((from, out), (to, into)) = (from.split_once('.').unwrap(), to.split_once('.').unwrap());
    scene.add_wire(Wire::new(from, out, to, into));
}

pub fn geometry(results: &Results, node: &str) -> Arc<Geometry> {
    match results.all[&want(node)].data.as_deref() {
        Some([Data::Geometry(geometry), ..]) => geometry.clone(),
        _ => panic!("{node} made no geometry: {:?}", results.wrong),
    }
}

/// All it holds, one block after the other.
pub fn bytes(geometry: &Geometry) -> Vec<u8> {
    let all = geometry.blocks().map(|b| b.read().unwrap());
    all.flat_map(|b| b.to_vec()).collect()
}
