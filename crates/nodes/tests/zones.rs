// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts of a graph that run for each piece or many times, and nodes made of nodes. What the old app answers for one zone is in
//! `answers`; here they are put into one another.

mod works;

use std::time::{Duration, Instant};

use orrastra_jobs::Urgency;
use orrastra_nodes::{Time, Wrong};
use orrastra_scene::{Node, Scene, Value};

use works::{Works, bytes, geometry, node, want, wire};

/// Each piece of a grid and a line goes up twice by `up`. The zone goes from `a` to `b`, the one inside from `c` to `d`.
fn zones(scene: &mut Scene, from: &str, up: f64) {
    node(scene, "a", "foreach_begin", []);
    node(scene, "c", "repeat_begin", [("iterations", 2.into())]);
    node(scene, "lift", "value_position_set", [("offset", [0.0, 0.0, up].into())]);
    node(scene, "d", "repeat_end", []);
    node(scene, "b", "foreach_end", []);
    if !from.is_empty() {
        wire(scene, from, "a.geometry");
    }
    for (from, to) in [
        ("a.piece", "c.geometry"),
        ("c.geometry", "lift.geometry"),
        ("lift.geometry", "d.geometry"),
        ("c.zone", "d.zone"),
        ("d.geometry", "b.piece"),
        ("a.zone", "b.zone"),
    ] {
        wire(scene, from, to);
    }
}

fn things() -> Scene {
    let mut scene = Scene::new();
    node(&mut scene, "grid", "grid", []);
    node(&mut scene, "line", "line", []);
    node(&mut scene, "both", "merge_geometry", []);
    wire(&mut scene, "grid.geometry", "both.geometry");
    wire(&mut scene, "line.geometry", "both.geometry");
    scene
}

/// How high the first and the last point are.
fn heights(works: &Works, scene: &Scene, of: &str) -> [f32; 2] {
    let made = geometry(&works.work(scene, [of]), of);
    let place = made.points.get("P").unwrap().all::<f32>().unwrap();
    [place[2], place[place.len() - 1]]
}

#[test]
fn a_zone_in_a_zone_runs_for_each_piece() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = things();
    zones(&mut scene, "both.geometry", 0.5);
    let [first, last] = heights(&works, &scene, "both");
    assert_eq!(heights(&works, &scene, "b"), [first + 1.0, last + 1.0]);
    // looked at by itself, a node between shows the first run
    assert_eq!(heights(&works, &scene, "lift")[0], first + 0.5);
    // what fails in a run is said at the end, with the node
    node(&mut scene, "lift", "shape_sort", [("on", "vertex".into())]);
    let results = works.work(&scene, ["b"]);
    println!("{:?}", results.wrong);
    assert!(matches!(&results.wrong["b"], Wrong::Failed(why) if why.contains("Sort Elements")));
}

#[test]
fn many_small_runs_are_quick() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    let size = [("rows", 100.into()), ("columns", 100.into())];
    node(&mut scene, "grid", "grid", size);
    zones(&mut scene, "grid.geometry", 0.5);
    node(&mut scene, "a", "foreach_begin", [("over", "point".into())]);
    let began = Instant::now();
    let made = geometry(&works.work(&scene, ["b"]), "b");
    println!("10,000 runs: {:?}", began.elapsed());
    assert_eq!(made.points.many(), 10_000);
    assert!(began.elapsed() < Duration::from_secs(20));
}

/// The nodes of a scene as an asset with one input, one output and one setting, all of nodes in it.
fn asset(id: &str, inside: &Scene, input: &str, output: &str, setting: &str) -> Value {
    let Value::Map(file) = Value::read(&inside.write()).unwrap() else {
        panic!()
    };
    let graph = file.map("graph").unwrap();
    let graph = ["nodes", "links"].map(|n| format!("{n:?}: {}", graph.get(n).unwrap().write_short()));
    let ends = |end: &str| end.split_once('.').map(|(a, b)| format!("{a:?}, {b:?}")).unwrap();
    let (node, socket) = output.split_once('.').unwrap();
    let text = format!(
        r#"{{"1": {{"format": "orrun-asset", "type": "asset.{id}", "label": "{id}", "version": 1,
        "graph": {{{}}},
        "inputs": [{{"name": "geometry", "type": "geometry", "to": [[{}]]}}],
        "outputs": [{{"name": "geometry", "type": "geometry", "node": "{node}", "socket": "{socket}"}}],
        "params": [{{"name": "up", "target": "{setting}", "label": "Up"}}]}}}}"#,
        graph.join(", "),
        ends(input),
    );
    Value::read(&text).unwrap()
}

fn with_assets(mut scene: Scene, all: &[(&str, Value)]) -> Scene {
    let all = all
        .iter()
        .map(|(id, v)| (format!("asset.{id}").as_str().into(), v.clone()));
    scene.set_graph("assets", Value::Map(all.collect()));
    scene
}

#[test]
fn an_asset_is_worked_out_as_the_nodes_in_it() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut inner = Scene::new();
    zones(&mut inner, "", 0.25);
    let lifted = asset("lifted", &inner, "a.geometry", "b.geometry", "lift.offset");
    let mut outer = Scene::new();
    outer = with_assets(outer, &[]);
    node(&mut outer, "one", "asset.lifted", [("up", [0.0, 0.0, 1.0].into())]);
    node(&mut outer, "two", "asset.lifted", []);
    wire(&mut outer, "one.geometry", "two.geometry");
    let twice = asset("twice", &outer, "one.geometry", "two.geometry", "one.up");

    let all = [("twice", twice), ("lifted", lifted)]; // the one inside comes later in the file
    let mut scene = with_assets(things(), &all);
    node(&mut scene, "it", "asset.twice", []);
    wire(&mut scene, "both.geometry", "it.geometry");
    let [first, last] = heights(&works, &scene, "both");
    assert_eq!(heights(&works, &scene, "it"), [first + 2.5, last + 2.5]);
    // its setting is the one of the node inside, and only what hangs on that is worked out again
    node(&mut scene, "it", "asset.twice", [("up", [0.0, 0.0, 2.0].into())]);
    assert_eq!(heights(&works, &scene, "it"), [first + 4.5, last + 4.5]);

    // the same nodes without the asset make the same, to the byte
    let mut flat = things();
    zones(&mut flat, "both.geometry", 2.0);
    node(&mut scene, "short", "asset.lifted", [("up", [0.0, 0.0, 2.0].into())]);
    wire(&mut scene, "both.geometry", "short.geometry");
    let ours = bytes(&geometry(&works.work(&scene, ["short"]), "short"));
    assert!(ours == bytes(&geometry(&works.work(&flat, ["b"]), "b")));
}

#[test]
fn what_would_never_end_or_fill_the_memory_is_refused_in_words() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut inner = Scene::new();
    node(&mut inner, "again", "asset.snake", []);
    let snake = asset("snake", &inner, "again.geometry", "again.geometry", "again.up");
    let mut scene = with_assets(things(), &[("snake", snake)]);
    node(&mut scene, "it", "asset.snake", []);
    wire(&mut scene, "both.geometry", "it.geometry");
    let results = works.work(&scene, ["it"]);
    assert!(matches!(&results.wrong["it"], Wrong::Failed(why) if why.contains("holds itself")));
    // left out, it hands on what comes in
    let muted = works::muted(scene.nodes().get("it").unwrap());
    scene.set_node("it", muted);
    let results = works.work(&scene, ["it", "both"]);
    assert!(bytes(&geometry(&results, "it")) == bytes(&geometry(&results, "both")));

    // each holds two of the one before: a few KB that open into half a million nodes
    let ids: Vec<String> = (0..19).map(|i| format!("a{i}")).collect();
    let twice = |i: usize| {
        let mut inner = Scene::new();
        let kind = i
            .checked_sub(1)
            .map_or("asset.none".into(), |i| format!("asset.{}", ids[i]));
        node(&mut inner, "one", &kind, []);
        node(&mut inner, "two", &kind, []);
        asset(&ids[i], &inner, "one.geometry", "two.geometry", "one.up")
    };
    let all: [(&str, Value); 19] = std::array::from_fn(|i| (&*ids[i], twice(i)));
    let mut scene = with_assets(things(), &all);
    node(&mut scene, "it", "asset.a18", []);
    // a file can ask for more copies than the setting goes to
    node(
        &mut scene,
        "a",
        "foreach_begin",
        [("over", "copy".into()), ("copies", 1e9.into())],
    );
    wire(&mut scene, "both.geometry", "a.geometry");
    let results = works.work(&scene, ["it", "a"]);
    assert!(matches!(&results.wrong["it"], Wrong::Failed(why) if why.contains("more than 100,000 nodes")));
    assert!(matches!(&results.wrong["a"], Wrong::Failed(why) if why.contains("is the most")));
}

/// A node inside reads its neighbor there, which gets its setting from outside, by an expression too.
#[test]
fn expressions_reach_into_assets_and_out() {
    let works = Works::new(4, 1 << 30, &[]);
    let say = |scene: &mut Scene, id: &str, channel: &str, text: &str| {
        let mut node = Node::clone(scene.nodes().get(id).unwrap());
        node.put(
            "expr",
            Value::Map([(channel.into(), text.into())].into_iter().collect()),
        );
        scene.set_node(id, node);
    };
    let mut inner = Scene::new();
    node(&mut inner, "base", "value_position_set", []);
    node(&mut inner, "lift", "value_position_set", []);
    wire(&mut inner, "base.geometry", "lift.geometry");
    say(&mut inner, "lift", "offset.z", "ch('base.offset.z') * 10 + F");
    let part = asset("part", &inner, "base.geometry", "lift.geometry", "base.offset");
    let mut scene = with_assets(things(), &[("part", part)]);
    // it has the name of the one inside, and is another one
    node(
        &mut scene,
        "base",
        "value_position_set",
        [("offset", [0.0, 0.0, 1.0].into())],
    );
    for id in ["it", "other"] {
        node(&mut scene, id, "asset.part", []);
        wire(&mut scene, "line.geometry", &format!("{id}.geometry"));
    }
    say(&mut scene, "it", "up.z", "ch('base.offset.z') + 1");
    let at = |scene: &Scene, id: &str, frame: f64| {
        let time = Time { frame, fps: 24.0 };
        let results = works.ask_at(scene, time, vec![want(id)], Urgency::View);
        let made = geometry(&results, id);
        made.points.get("P").unwrap().all::<f32>().unwrap()[2]
    };
    let rest = at(&scene, "line", 0.0);
    assert_eq!([0.0, 5.0].map(|f| at(&scene, "it", f) - rest), [22.0, 27.0]);
    assert_eq!([0.0, 5.0].map(|f| at(&scene, "other", f) - rest), [0.0, 5.0]);
    node(
        &mut scene,
        "base",
        "value_position_set",
        [("offset", [0.0, 0.0, 2.0].into())],
    );
    assert_eq!([5.0, 0.0].map(|f| at(&scene, "it", f) - rest), [38.0, 33.0]);
    // what is outside can read a setting of the asset
    node(&mut scene, "after", "value_position_set", []);
    wire(&mut scene, "line.geometry", "after.geometry");
    say(&mut scene, "after", "offset.z", "ch('it.up.z')");
    assert_eq!(at(&scene, "after", 0.0) - rest, 3.0);
}
