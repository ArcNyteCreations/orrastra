// SPDX-License-Identifier: GPL-3.0-or-later
//! Old scenes open, and what is in a file comes out again: the promise about saved scenes.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use orrastra_scene::{FORMAT, Node, OLDEST, Scene, Value, Wire, kind, open, save};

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
        assert_eq!(data(&Value::read(&written).unwrap()), data(&old), "{path:?}");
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
    let text = r#"{"format": {"name": "orrun-scene", "version": 69}, "new_part": {"x": [1.50, 1e-07, 12345678901234567890]},
        "graph": {"nodes": {"a": {"type": "of_tomorrow", "params": {"é": "\ud83d\ude00"}, "mood": null}},
                  "links": [{"from": "a", "out": "x", "to": "gone", "in": "y", "via": [[1, 2]]}], "later": 1}}"#;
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
fn saving_keeps_the_old_file_and_brings_what_lies_beside() {
    let folder = scenes("saving");
    let path = folder.join("sculpted.orrun");
    let before = fs::read(&path).unwrap();
    let scene = open(&path).unwrap();
    save(&scene, &path, Some(&path)).unwrap();
    save(&scene, &path, Some(&path)).unwrap(); // our own file needs no copy
    assert_eq!(fs::read(folder.join("sculpted.orrun67")).unwrap(), before);
    assert_eq!(fs::read_to_string(&path).unwrap(), scene.write());

    let away = folder.join("away");
    fs::create_dir(&away).unwrap();
    save(&scene, &away.join("other.orrun"), Some(&path)).unwrap();
    let count = |p: PathBuf| fs::read_dir(p).unwrap().count();
    let bricks = count(folder.join("sculpted.orrun.bricks/chunks"));
    assert!(bricks > 0);
    assert_eq!(count(away.join("other.orrun.bricks/chunks")), bricks);
    let left = fs::read_dir(&away).unwrap().count();
    assert_eq!(left, 2, "the scene and its bricks, and nothing half done");
}

#[test]
fn a_file_of_a_newer_orrastra_is_never_saved_over() {
    let path = std::env::temp_dir().join(format!("orrastra-newer-{}.orrun", std::process::id()));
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
    let other = path.with_extension("2.orrun");
    for _ in 0..2 {
        save(&scene, &other, Some(&path)).expect("under another name it can be saved, and again");
    }
    for file in [&path, &other, &other.with_extension("orrun1")] {
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn what_is_no_scene_is_refused_in_words() {
    let of = |version| format!(r#"{{"format": {{"name": "orrun-scene", "version": {version}}}}}"#);
    for (text, says) in [
        (of(OLDEST - 1), "before December 29, 2026"),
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
