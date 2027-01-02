// SPDX-License-Identifier: GPL-3.0-or-later
//! An engine with its own threads, and scenes made in a few words.

#![allow(dead_code)] // each test uses some of it

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_geometry::{Bench, Geometry};
use orrastra_jobs::{Job, Jobs, Urgency};
use orrastra_nodes::{Data, Engine, NodeCode, Results, Time, Want, Wrong, simulate};
use orrastra_scene::{Map, Name, Node, Scene, Value, Wire};
use orrastra_store::{Budget, Shelf, Store};

pub struct Works {
    pub jobs: Jobs,
    pub store: Store,
    pub engine: Engine,
    pub folder: PathBuf,
    version: AtomicU64,
}

impl Works {
    pub fn new(threads: usize, hold: u64, more: &'static [NodeCode]) -> Works {
        let folder = tempfile::tempdir().unwrap().keep(); // it goes with the store
        Works::in_folder(&folder, false, threads, hold, more)
    }

    pub fn in_folder(folder: &Path, stays: bool, threads: usize, hold: u64, more: &'static [NodeCode]) -> Works {
        let budget = Budget::new(hold);
        let store = Store::new(folder.into(), stays, &budget, 1 << 40, |_| None);
        let jobs = Jobs::new(threads, &budget);
        let shelf = Shelf::new(&folder.join("runs"));
        shelf.look().unwrap();
        store.use_shelf(Some(shelf));
        Works {
            engine: Engine::new(&jobs, &store, more, || {}),
            jobs,
            store,
            folder: folder.into(),
            version: AtomicU64::new(0),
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

    /// Has the frames of a simulation made here, as the process beside the window does it. Gives those that were not there.
    pub fn simulate(&self, scene: &Scene, end: &str, until: i64) -> Result<Vec<i64>> {
        let (scene, end, fps) = (scene.clone(), Name::from(end), scene.fps());
        let mut all = vec![];
        let made = simulate(&self.engine, &self.bench(), &scene, fps, &end, until, |_, frame| {
            all.push(frame);
            Ok(())
        });
        made.map(|()| all)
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

/// Why a node could not be worked out, or was left out.
pub fn refused<'a>(results: &'a Results, node: &str) -> Option<&'a Wrong> {
    let outcome = &results.all[&want(node)];
    let own = || {
        outcome
            .without
            .iter()
            .find(|left| ***left == *node)
            .or(outcome.without.first())
    };
    outcome.wrong.as_ref().or_else(|| results.wrong.get(own()?))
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

/// The same as the window reads it: what was lost on the disk is made again.
pub fn bytes_of(works: &Works, node: &str) -> Vec<u8> {
    let began = Instant::now();
    loop {
        assert!(began.elapsed() < Duration::from_secs(20), "it stays lost");
        let results = works.wait();
        assert!(results.wrong.is_empty(), "{:?}", results.wrong);
        let geometry = geometry(&results, node);
        let mut all = vec![];
        let read = geometry.blocks().try_for_each(|b| {
            all.extend_from_slice(&b.read()?);
            anyhow::Ok(())
        });
        match read {
            Ok(()) => return all,
            Err(e) => assert!(works.engine.mend(&e), "{e:#}"),
        }
    }
}

/// All it holds, one block after the other.
pub fn bytes(geometry: &Geometry) -> Vec<u8> {
    let all = geometry.blocks().map(|b| b.read().unwrap());
    all.flat_map(|b| b.to_vec()).collect()
}

/// The nodes of a scene as an asset with these inputs and outputs and one setting, all of nodes in it. An input or output is called
/// what the node calls it, the second of a name "geometry 2" and so on.
pub fn asset(id: &str, inside: &Scene, inputs: &[&str], outputs: &[&str], setting: &str) -> Value {
    let Value::Map(file) = Value::read(&inside.write()).unwrap() else {
        panic!()
    };
    let graph = file.map("graph").unwrap();
    let graph = ["nodes", "links"].map(|n| format!("{n:?}: {}", graph.get(n).unwrap().write_short()));
    let plugs = |all: &[&str], say: &dyn Fn(&str, &str) -> String| {
        let all: Vec<_> = all.iter().map(|plug| plug.split_once('.').unwrap()).collect();
        let one = |(i, (node, socket)): (usize, &(&str, &str))| {
            let before = all[..i].iter().filter(|(_, other)| other == socket).count();
            let name = if before == 0 {
                socket.to_string()
            } else {
                format!("{socket} {}", before + 1)
            };
            let what = if *socket == "zone" { "zone" } else { "geometry" };
            format!(r#"{{"name": "{name}", "type": "{what}", {}}}"#, say(node, socket))
        };
        all.iter().enumerate().map(one).collect::<Vec<_>>().join(", ")
    };
    let text = format!(
        r#"{{"1": {{"format": "orrun-asset", "type": "asset.{id}", "label": "{id}", "version": 1,
        "graph": {{{}}}, "inputs": [{}], "outputs": [{}],
        "params": [{{"name": "up", "target": "{setting}", "label": "Up"}}]}}}}"#,
        graph.join(", "),
        plugs(inputs, &|node, socket| format!(r#""to": [["{node}", "{socket}"]]"#)),
        plugs(outputs, &|node, socket| format!(
            r#""node": "{node}", "socket": "{socket}""#
        )),
    );
    Value::read(&text).unwrap()
}

pub fn with_assets(mut scene: Scene, all: &[(&str, Value)]) -> Scene {
    let all = all.iter();
    let all = all.map(|(id, v)| (format!("asset.{id}").as_str().into(), v.clone()));
    scene.set_graph("assets", Value::Map(all.collect()));
    scene
}
