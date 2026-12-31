// SPDX-License-Identifier: GPL-3.0-or-later
//! Old scenes open, and what is in a file comes out again: the promise about saved scenes.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use orrastra_scene::{FORMAT, Map, Node, OLD_APP, Object, Scene, Value, Wire, kind, new_id, open, save};

/// A new folder with the scenes that format 67 saved.
fn scenes(name: &str) -> PathBuf {
    let to = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&to);
    fs::create_dir_all(&to).unwrap();
    let zip = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/old-app/scenes/67.zip");
    let tar = std::env::var_os("SystemRoot").map(|w| Path::new(&w).join("System32/tar.exe"));
    let mut unpack = match tar {
        Some(tar) => {
            let mut c = Command::new(tar);
            c.arg("-xf");
            c
        }
        None => {
            let mut c = Command::new("unzip");
            c.arg("-q");
            c
        }
    };
    assert!(unpack.arg(zip).current_dir(&to).status().unwrap().success());
    to
}

fn all(folder: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(folder).unwrap().map(|e| e.unwrap().path());
    files.filter(|p| p.extension().is_some_and(|e| e == "orrun")).collect()
}

/// Everything in a file but its header, where the order of names doesn't count but every digit does.
#[derive(Debug, PartialEq)]
enum Data {
    One(String),
    List(Vec<Data>),
    Map(BTreeMap<String, Data>),
}

fn data(v: &Value) -> Data {
    match v {
        Value::List(l) => Data::List(l.iter().map(data).collect()),
        Value::Map(m) => Data::Map(
            m.iter()
                .filter(|(n, _)| &***n != "format")
                .map(|(n, v)| (n.to_string(), data(v)))
                .collect(),
        ),
        one => Data::One(one.write_short()),
    }
}

/// A file with what became of its objects put back: nodes that turned into places among the nodes again, and small settings,
/// wherever they were, in one pile for each object.
fn as_it_was(text: &str) -> Vec<Data> {
    let Value::Map(mut top) = Value::read(text).unwrap() else {
        panic!()
    };
    let mut graph = top.map("graph").cloned().unwrap_or_default();
    top.take("graph");
    let take = |graph: &mut Map, name: &str| match graph.take(name) {
        Some(Value::Map(m)) => m,
        _ => Map::default(),
    };
    let (mut nodes, mut piles) = (take(&mut graph, "nodes"), Map::default());
    // keys go back to the nodes they were on, and to the scene those of constraints
    let actions = take(&mut graph, "actions");
    let channels = |all: &Map| actions.map(all.text("action")?)?.map("channels").cloned();
    for (id, node) in nodes.clone().iter() {
        let Value::Map(mut node) = node.clone() else { panic!() };
        if let Some(keys) = channels(&node) {
            node.take("action");
            node.set("anim", Value::Map(keys));
            nodes.set(id, Value::Map(node));
        }
    }
    let mut ruling = vec![];
    let mut wires = graph
        .take("links")
        .and_then(|l| Some(l.list()?.to_vec()))
        .unwrap_or_default();
    for part in ["objects", "props"] {
        for (id, object) in take(&mut graph, part).iter() {
            let Value::Map(object) = object else { panic!() };
            let mut pile = piles.map(id).cloned().unwrap_or_default();
            for (path, keys) in channels(object).iter().flat_map(|c| c.iter()) {
                if let Some(path) = path.strip_prefix("constraints.") {
                    ruling.push((format!("constraint:{id}/{path}").into(), keys.clone()));
                }
            }
            for (name, value) in object.iter() {
                match (&**name, value) {
                    ("from", Value::Map(from)) => {
                        for (node, all) in from.map("nodes").unwrap().iter() {
                            nodes.set(node, all.clone());
                        }
                        wires.extend(from.get("links").and_then(Value::list).unwrap_or_default().to_vec());
                    }
                    // what the place is made of is checked against the old app's own answers; the rest is new
                    (
                        "node" | "location" | "rotation" | "scale" | "origin" | "origin_rotation" | "label" | "action",
                        _,
                    ) => {}
                    ("view" | "render", Value::Bool(false)) => {} // a part of another object is hidden now
                    ("parent_inverse" | "parent_was" | "sets" | "collections", _) => {}
                    _ => pile.set(name, value.clone()),
                }
            }
            piles.set(id, Value::Map(pile));
        }
    }
    if !ruling.is_empty() {
        let keys = Value::Map(ruling.into_iter().collect());
        let layers = Value::List([].into());
        let keys = [("channels".into(), keys), ("layers".into(), layers)];
        top.set("anim", Value::Map(keys.into_iter().collect()));
    }
    take(&mut graph, "sets");
    take(&mut graph, "collections");
    graph.take("display");
    let full = piles.iter().filter(|(_, p)| **p != Value::Map(Map::default()));
    let piles = full.map(|(n, p)| (n.clone(), p.clone())).collect();
    let mut wires: Vec<_> = wires.iter().map(Value::write_short).collect();
    wires.sort();
    let wires = Value::List(wires.iter().map(|w| Value::from(&**w)).collect());
    [
        Value::Map(top),
        Value::Map(graph),
        Value::Map(nodes),
        Value::Map(piles),
        wires,
    ]
    .iter()
    .map(data)
    .collect()
}

#[test]
fn every_old_scene_opens_and_nothing_is_lost() {
    let folder = scenes("nothing_lost");
    let files = all(&folder);
    assert_eq!(files.len(), 20);
    for path in files {
        let before = fs::read_to_string(&path).unwrap();
        let old = Value::read(&before).unwrap();
        // numbers keep their exact digits: the old files have no spaces, ours in one line has them only outside text
        let tight = |s: &str| s.replace([' ', '\n'], "");
        assert_eq!(tight(&old.write_short()), tight(&before), "{path:?}");

        let scene = open(&path).unwrap_or_else(|e| panic!("{path:?}: {e:#}"));
        let written = scene.write();
        assert_eq!(as_it_was(&written), as_it_was(&before), "{path:?}");
        assert_eq!(Scene::read(&written).unwrap().write(), written, "{path:?}");
        for (name, node) in scene.nodes().iter() {
            if node.kind.is_empty() || node.kind.starts_with("asset.") {
                continue; // a change to another file's node, or a type the scene brings itself
            }
            let kind = kind(&node.kind).unwrap_or_else(|| panic!("{path:?}: {name} is an unknown {}", node.kind));
            for setting in &kind.settings {
                if let Some(value) = node.setting(&setting.id) {
                    assert_eq!(setting.refuses(value), None, "{path:?}: {name}");
                }
            }
        }
    }
}

#[test]
fn the_unknown_stays() {
    let text = r#"{"format": {"name": "orrastra-scene", "version": 1}, "new_part": {"x": [1.50, 1e-07, 12345678901234567890]},
        "graph": {"nodes": {"a": {"type": "of_tomorrow", "params": {"é": "\ud83d\ude00"}, "mood": null}},
                  "links": [{"from": "a", "out": "x", "to": "gone", "in": "y", "via": [[1, 2]]}],
                  "objects": {"a": {"node": "a", "wish": [1, {}]}}, "later": 1}}"#;
    let mut scene = Scene::read(text).unwrap();
    scene.set_node("b", Node::new("field_box", Default::default(), [0.0, 0.0]));
    scene.add_wire(Wire::new("b", "field", "a", "x"));
    scene.remove_node("b");
    assert_eq!(
        data(&Value::read(&scene.write()).unwrap()),
        data(&Value::read(text).unwrap())
    );
}

#[test]
fn only_what_changed_is_new() {
    let first = Scene::read(r#"{"graph": {"nodes": {"a": {"type": "x"}, "b": {"type": "y"}}, "links": []}}"#).unwrap();
    let mut second = first.clone();
    let mut a = Node::clone(second.nodes().get("a").unwrap());
    a.set("size", 2.0.into());
    second.set_node("a", a);
    assert_eq!(first.nodes().get("a").unwrap().setting("size"), None);
    assert_eq!(second.nodes().get("a").unwrap().setting("size"), Some(&2.0.into()));
    let same = std::sync::Arc::ptr_eq(first.nodes().get("b").unwrap(), second.nodes().get("b").unwrap());
    assert!(same, "the other node is shared");
}

#[test]
fn an_old_scene_is_saved_beside_itself_with_what_belongs_to_it() {
    let folder = scenes("saving");
    let (old, new) = (folder.join("sculpted.orrun"), folder.join("sculpted.orrastra"));
    let before = fs::read(&old).unwrap();
    let scene = open(&old).unwrap();
    let why = save(&scene, &old, Some(&old)).unwrap_err().to_string();
    assert!(why.contains("belongs to the old app"), "{why}");
    assert_eq!(fs::read(&old).unwrap(), before);
    let fresh = folder.join("fresh.orrun");
    assert!(save(&scene, &fresh, Some(&old)).is_err());
    assert!(!fresh.exists(), "the old app would find a file it can't read");
    save(&scene, &new, Some(&old)).unwrap();
    let first = fs::read(&new).unwrap();
    save(&scene, &new, Some(&new)).unwrap();
    assert_eq!(fs::read_to_string(&new).unwrap(), scene.write());
    assert_eq!(
        fs::read(folder.join("sculpted.orrastra1")).unwrap(),
        first,
        "the one before is kept"
    );

    let away = folder.join("away");
    fs::create_dir(&away).unwrap();
    save(&scene, &away.join("other.orrastra"), Some(&new)).unwrap();
    let count = |p: PathBuf| fs::read_dir(p).unwrap().count();
    let bricks = count(folder.join("sculpted.orrun.bricks/chunks"));
    assert!(bricks > 0);
    assert_eq!(count(away.join("other.orrastra.bricks/chunks")), bricks);
    let left = fs::read_dir(&away).unwrap().count();
    assert_eq!(left, 2, "the scene and its bricks, and nothing half done");
}

#[test]
fn a_file_of_a_newer_orrastra_is_never_saved_over() {
    let path = std::env::temp_dir().join(format!("orrastra-newer-{}.orrastra", std::process::id()));
    let text = Scene::new()
        .write()
        .replace(
            &format!("\"version\": {FORMAT}"),
            &format!("\"version\": {}", FORMAT + 1),
        )
        .replace(&format!("format {FORMAT}"), &format!("format {}", FORMAT + 1));
    std::fs::write(&path, &text).unwrap();
    let scene = open(&path).unwrap();
    assert_eq!(scene.newer(), Some(FORMAT + 1));
    assert!(save(&scene, &path, Some(&path)).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let other = path.with_extension("2.orrastra");
    for _ in 0..2 {
        save(&scene, &other, Some(&path)).expect("under another name it can be saved, and again");
    }
    for file in [&path, &other, &other.with_extension("orrastra1")] {
        std::fs::remove_file(file).unwrap();
    }
}

/// Lists by node, parent and label find an object as it is now, never as it was.
#[test]
fn objects_are_found_as_they_are_now() {
    let mut scene = Scene::new();
    let ids: Vec<_> = (0..3).map(new_id).collect();
    for id in &ids {
        scene.set_object(id, Object::new("Leg", Some("shape")));
    }
    assert_eq!(scene.objects_of("shape").count(), 3);
    assert_eq!(scene.free_label("Leg"), "Leg.001");
    let mut one = Object::new("Leg.001", Some("other"));
    one.set("parent", Value::Text(ids[0].clone()));
    scene.set_object(&ids[1], one);
    assert_eq!(scene.objects_of("shape").count(), 2);
    assert_eq!(scene.children(&ids[0]).collect::<Vec<_>>(), [&ids[1]]);
    assert_eq!(scene.free_label("Leg.001"), "Leg.002");
    scene.remove_object(&ids[1]);
    assert_eq!(scene.children(&ids[0]).count() + scene.called("Leg.001").count(), 0);
    let again = Scene::read(&scene.write()).unwrap();
    assert_eq!(again.called("Leg").count(), 2);
}

#[test]
fn what_is_no_scene_is_refused_in_words() {
    let of = |version| format!(r#"{{"format": {{"name": "orrun-scene", "version": {version}}}}}"#);
    for (text, says) in [
        (of(OLD_APP.start() - 1), "before December 29, 2026"),
        (of(OLD_APP.end() + 1), "later version of the old app"),
        ("{\"graph\": {\"nodes\": {\"a\": 1}}}".into(), "node a"),
        ("{\"settings\": {\"fps\": 24".into(), "ends too early, at line 1"),
        ("{\"a\": 01}".into(), "not a number"),
        ("[".repeat(100_000), "too many lists"),
        ("{} x".into(), "left over"),
        (String::new(), "ends too early"),
    ] {
        let e = format!("{:#}", Scene::read(&text).unwrap_err());
        assert!(e.contains(says), "{e}");
    }
}

/// Groups of the old app had any color. Here there are eight, and the nearest one is taken.
#[test]
fn the_colors_of_old_groups_are_seen() {
    let text = r#"{"format": {"name": "orrun-scene", "version": 69}, "graph": {"nodes": {}, "links": [], "sets": {
        "Doors": {"colour": [0.1, 0.4, 1.0]}, "Walls": {"parent": "Doors"}, "Floor": {"colour": [0.5, 0.5, 0.5]}}}}"#;
    let scene = Scene::read(text).unwrap();
    let color = |id: &str| scene.collections().get(id).unwrap().color().map(|c| c.to_string());
    assert_eq!(
        [color("Doors"), color("Walls"), color("Floor")],
        [Some("Blue".into()), None, None]
    );
}
