// SPDX-License-Identifier: GPL-3.0-or-later
//! A model that parts into its objects looks and moves as it did.

use std::path::Path;
use std::time::{Duration, Instant};

use orrastra_core::{Desk, Folders, Start, State};
use orrastra_exchange::Model;
use orrastra_scene::{Name, Time, Value};
use serde_json::json;

fn until(desk: &Desk, there: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while desk.behind() || !there(&desk.now()) {
        let said = desk.notice().map(|n| n.text.clone());
        assert!(start.elapsed() < Duration::from_secs(30), "{said:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A mast that moves and turns, with a dish on it that turns on its own and one that stands still, both called alike and stretched. A
/// flag on bones, and a bone with nothing on it.
fn station(folder: &Path) -> std::path::PathBuf {
    let mut bytes: Vec<u8> = vec![];
    let (mut views, mut lists) = (vec![], vec![]);
    let mut floats = |kind: &str, each: usize, all: &[f32]| {
        views.push(json!({"buffer": 0, "byteOffset": bytes.len(), "byteLength": 4 * all.len()}));
        bytes.extend(all.iter().flat_map(|x| x.to_le_bytes()));
        lists.push(
            json!({"bufferView": views.len() - 1, "componentType": 5126, "count": all.len() / each, "type": kind}),
        );
        lists.len() - 1
    };
    let points = floats("VEC3", 3, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0, 0.5]);
    let times = floats("SCALAR", 1, &[0.0, 0.5, 1.0]);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let goes = floats("VEC3", 3, &[0.0, 0.0, 0.0, 3.0, 1.0, 0.0, 3.0, 1.0, -7.0]);
    let turns = floats(
        "VEC4",
        4,
        &[0.0, 0.0, 0.0, 1.0, 0.0, half, 0.0, half, half, 0.0, 0.0, half],
    );
    let joints = floats("VEC4", 4, &[0.0; 12]);
    let weights = floats("VEC4", 4, &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    // joints are whole numbers, and all are 0
    lists[joints]["componentType"] = 5123.into();
    let file = json!({
        "asset": {"version": "2.0"}, "buffers": [{
            "byteLength": bytes.len(), "uri": format!("data:application/octet-stream;base64,{}", orrastra_scene::base64(&bytes))}],
        "bufferViews": views, "accessors": lists,
        "materials": [{"name": "Paint"}, {"name": "Cloth"}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": points}, "material": 0}]},
            {"primitives": [{"attributes": {"POSITION": points, "JOINTS_0": joints, "WEIGHTS_0": weights}, "material": 1}]}],
        "skins": [{"joints": [5]}],
        "nodes": [
            {"name": "Site", "children": [1], "translation": [1, 2, 3], "scale": [2, 2, 2]},
            {"name": "Mast", "mesh": 0, "children": [2, 3, 4, 5]},
            {"name": "Dish", "mesh": 0, "translation": [0, 5, 0], "scale": [1, 3, 0.5]},
            {"name": "Dish", "mesh": 0, "translation": [2, 5, 0], "rotation": [half, 0, 0, half], "scale": [-1, 1, 1]},
            {"name": "Flag", "mesh": 1, "skin": 0, "translation": [0, 1, 0]},
            {"name": "Bone", "translation": [0, 1, 4]}],
        "scenes": [{"nodes": [0]}],
        "animations": [{"samplers": [{"input": times, "output": goes}, {"input": times, "output": turns}], "channels": [
            {"sampler": 0, "target": {"node": 1, "path": "translation"}}, {"sampler": 1, "target": {"node": 1, "path": "rotation"}},
            {"sampler": 1, "target": {"node": 2, "path": "rotation"}}, {"sampler": 0, "target": {"node": 5, "path": "translation"}}]}],
    });
    let path = folder.join("station.gltf");
    std::fs::write(&path, file.to_string()).unwrap();
    path
}

type Points = Vec<(String, [f64; 3])>;

/// Where all points of the model stand in the scene at a frame, as the objects of the scene say.
fn stand(state: &State, model: &Model, frame: f64) -> Points {
    let scene = &state.scene;
    let moment = orrastra_nodes::at(Time {
        frame,
        fps: scene.fps(),
    });
    let mut places = orrastra_scene::Places::new(scene, moment);
    let mut all: Points = vec![];
    for (id, object) in scene.objects().iter() {
        let Some(node) = object.node().and_then(|n| scene.nodes().get(n)) else {
            continue;
        };
        let number = |id: &str| node.setting(id).and_then(Value::number).unwrap();
        let own = model.frames[0] + (frame - number("offset") - model.frames[0]) * number("speed");
        let way = places.world(id).unwrap();
        let mut put = |piece: orrastra_exchange::Piece| {
            let points = piece
                .points
                .iter()
                .map(|p| way.point(p.map(|x| f64::from(x) * number("scale"))));
            all.extend(points.map(|p| (model.things[piece.thing].own_name.to_string(), p)));
            Ok(())
        };
        let part = node.setting("part").and_then(Value::text).unwrap_or_default();
        match part {
            "" => model.read(own, &model.chosen(""), &mut put),
            part => {
                let plain = node.setting("plain") == Some(&true.into());
                model.read_own(own, model.called(part).unwrap(), plain, &mut put)
            }
        }
        .unwrap();
    }
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

#[test]
fn a_model_parts_into_its_objects_and_nothing_moves() {
    let folder = tempfile::tempdir().unwrap();
    let path = std::env::var_os("ORRASTRA_MODEL").map_or_else(|| station(folder.path()), Into::into);
    let desk = Desk::open_in(None::<Folders>, Start::default(), || {});
    let text = path.to_string_lossy().into_owned();
    let materials = Value::read(r#"{"Paint": {}, "Cloth": {}}"#).unwrap();
    desk.run(
        "add_model",
        [("path", (&*text).into()), ("materials", materials.clone())],
    );
    until(&desk, |s| !s.picked.is_empty());
    let root = desk.now().picked[0].clone();
    let node = desk.now().scene.objects().get(&root).unwrap().node().cloned().unwrap();
    for (id, number) in [("scale", 0.5), ("offset", 4.0), ("speed", 1.5)] {
        desk.run(
            "set_node_param",
            [
                ("node", Value::Text(node.clone())),
                ("param", id.into()),
                ("value", number.into()),
            ],
        );
    }
    desk.run("move", [("by", [3.0, 0.0, 4.0].into())]);
    desk.run("rotate", [("by", [20.0, 30.0, 40.0].into())]);
    until(&desk, |_| true);
    let before = desk.now();
    let model = Model::open(&path, before.scene.fps()).unwrap();
    let materials_before = before.scene.materials().iter().count();

    desk.run("separate_model", []);
    until(&desk, |s| s.scene.nodes().get(&node).is_none());
    let after = desk.now();
    assert_eq!(*after.picked, *std::slice::from_ref(&root));
    assert!(after.scene.objects().get(&root).unwrap().node().is_none());
    for frame in [-3.0, 4.0, 5.0, 9.0, 12.0, 15.0, 20.0, 100.0] {
        let [a, b] = [&before, &after].map(|state| stand(state, &model, frame));
        assert!(!a.is_empty() && a.len() == b.len());
        for ((name, a), (_, b)) in a.iter().zip(&b) {
            let far = (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f64::max);
            assert!(far < 1e-3, "{name} at {frame}: {a:?} and {b:?}");
        }
    }
    if std::env::var_os("ORRASTRA_MODEL").is_some() {
        return;
    }

    // what has nothing to show and leads to nothing is left out
    let scene = &after.scene;
    let called = |label: &str| {
        scene
            .objects()
            .iter()
            .find(|(_, o)| o.label().is_some_and(|l| **l == *label))
    };
    let parent = |label: &str| called(label).unwrap().1.parent().cloned();
    let id = |label: &str| -> Option<Name> { Some(called(label).unwrap().0.clone()) };
    assert_eq!(parent("Site"), Some(root));
    assert_eq!(parent("Mast"), id("Site"));
    for label in ["Dish", "Dish.001", "Flag"] {
        assert_eq!(parent(label), id("Mast"));
    }
    assert!(called("Bone").is_none());
    // only what moves on its own has keys, and only as many as it needs
    let keys = |label: &str| called(label).unwrap().1.action().is_some();
    assert_eq!(
        ["Site", "Mast", "Dish", "Dish.001"].map(keys),
        [false, true, true, false]
    );
    // each has the materials that are on it
    let slots = |label: &str| {
        let (_, _, slots) = scene.material_slots(called(label).unwrap().1).remove(0);
        slots.iter().map(|(name, _)| name.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(
        (slots("Mast"), slots("Flag")),
        (vec!["Paint".into()], vec!["Cloth".into()])
    );
    desk.run("add_model", [("path", (&*text).into()), ("materials", materials)]);
    until(&desk, |s| s.version > after.version);
    assert_eq!(desk.now().scene.materials().iter().count(), materials_before);

    desk.run("undo", []);
    desk.run("undo", []);
    until(&desk, |s| s.scene.nodes().get(&node).is_some());
    assert_eq!(stand(&desk.now(), &model, 9.0), stand(&before, &model, 9.0));
}

/// Something that tumbles fast, so that it points straight up on its way, something that goes through no size into its mirror image, and
/// many that stand still.
#[test]
fn between_frames_it_moves_as_before_and_only_what_moves_counts() {
    let folder = tempfile::tempdir().unwrap();
    let (many, seconds) = (300, 150.0);
    let mut all: Vec<f32> = vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0, 0.5];
    let steps = 16;
    let desk = Desk::open_in(None::<Folders>, Start::default(), || {});
    let fps = desk.now().scene.fps() as f32;
    all.extend((0..=steps).map(|i| 2.0 * i as f32 / fps));
    all.extend([0.0, seconds]);
    for i in 0..=steps {
        // about an axis that slowly goes round
        let (turn, round) = (0.45 * i as f32, 0.2 * i as f32);
        let axis = [round.cos() * 0.8, 0.6, round.sin() * 0.8].map(|x| x * turn.sin());
        all.extend([axis[0], axis[1], axis[2], turn.cos()]);
    }
    all.extend([1.0, 2.0, 3.0, 1.0, 2.0, -3.0]);
    let list = |at: usize, count: usize, kind: &str| json!({"bufferView": 0, "byteOffset": 4 * at, "componentType": 5126, "count": count, "type": kind});
    let lists = [
        list(0, 3, "VEC3"),
        list(9, steps + 1, "SCALAR"),
        list(26, 2, "SCALAR"),
        list(28, steps + 1, "VEC4"),
        list(96, 2, "VEC3"),
    ];
    let bytes: Vec<u8> = all.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut nodes = vec![json!({"name": "Rock", "mesh": 0}), json!({"name": "Mirror", "mesh": 0})];
    nodes.extend((0..many).map(|i| json!({"name": "Hull", "mesh": 0, "translation": [i, 0, 0]})));
    let file = json!({
        "asset": {"version": "2.0"}, "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}], "nodes": nodes,
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}], "accessors": lists,
        "bufferViews": [{"buffer": 0, "byteLength": bytes.len()}], "buffers": [{
            "byteLength": bytes.len(), "uri": format!("data:application/octet-stream;base64,{}", orrastra_scene::base64(&bytes))}],
        "animations": [{"samplers": [{"input": 1, "output": 3}, {"input": 2, "output": 4}], "channels": [
            {"sampler": 0, "target": {"node": 0, "path": "rotation"}}, {"sampler": 1, "target": {"node": 1, "path": "scale"}}]}],
    });
    let path = folder.path().join("ship.gltf");
    std::fs::write(&path, file.to_string()).unwrap();
    desk.run(
        "add_model",
        [
            ("path", (&*path.to_string_lossy()).into()),
            ("materials", Value::read("{}").unwrap()),
        ],
    );
    until(&desk, |s| !s.picked.is_empty());
    let before = desk.now();
    let model = Model::open(&path, before.scene.fps()).unwrap();
    assert!((model.frames[1] - model.frames[0]) * f64::from(many) > 1e6);
    desk.run("separate_model", []);
    until(&desk, |s| s.scene.objects().iter().count() > many as usize);
    let after = desk.now();
    let frames = (0..24).map(|i| model.frames[0] + 0.5 * f64::from(i));
    for frame in frames.chain([1799.5, 1800.5, 3599.5]) {
        let [a, b] = [&before, &after].map(|state| stand(state, &model, frame));
        for ((name, a), (_, b)) in a.iter().zip(&b) {
            let far = (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f64::max);
            assert!(far < 0.01, "{name} at {frame}: {a:?} and {b:?}");
        }
    }
}
