// SPDX-License-Identifier: GPL-3.0-or-later
//! Copy in one Orrastra, paste in another.

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Copied, Desk, State};
use orrastra_scene::{Name, Scene, Value};

fn until<T>(desk: &Desk, what: impl Fn(&State) -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if !desk.behind()
            && let Some(got) = what(&desk.now())
        {
            return got;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "it never came; notice: {:?}",
            desk.notice()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Opens a scene written here.
fn open(folder: &std::path::Path, name: &str, text: &str) -> Desk {
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    let desk = Desk::open(|| ());
    desk.run("load_scene", [("path", path.to_string_lossy().as_ref().into())]);
    until(&desk, |s| s.file.as_ref().map(drop));
    desk
}

fn copy(desk: &Desk, objects: &str) -> Copied {
    desk.run("copy", [("objects", objects.into())]);
    until(desk, |_| desk.take_copied())
}

fn paste(desk: &Desk, piece: &str) -> Arc<State> {
    let before = desk.now().version;
    desk.run("paste", [("piece", piece.into())]);
    until(desk, |s| (s.version > before).then(|| Arc::new(s.clone())))
}

const FROM: &str = r#"{"graph": {
    "nodes": {
        "box": {"type": "field_box", "params": {"size": [2.0, 1.0, 0.1]}, "pos": [900.0, 50.0]},
        "leg box": {"type": "field_box", "params": {}, "pos": [900.0, 150.0], "expr": {"radius": "ch(\"box.size.x\") / 10"}},
        "own": {"type": "asset.wobble", "params": {}, "pos": [1100.0, 50.0]}},
    "links": [{"from": "box", "out": "field", "to": "own", "in": "field", "via": [[1, 2]]}],
    "assets": {"asset.wobble": {"1": {"label": "Wobble", "graph": {"nodes": {"x": {"type": "field_box"}}}}},
               "asset.unused": {"1": {}}},
    "objects": {
        "room": {"label": "Room", "location": [10.0, 0.0, 0.0]},
        "table": {"label": "Table", "node": "own", "parent": "room", "location": [1.0, 0.0, 0.0], "collections": ["old"]},
        "leg": {"label": "Leg", "node": "leg box", "parent": "table", "location": [0.0, 0.0, -1.0], "wish": 1,
                "constraints": [{"type": "copy_location", "target": "table"}, {"type": "limit", "target": "room"}]}},
    "collections": {"old": {"label": "Old"}}}}"#;

const TO: &str = r#"{"graph": {
    "nodes": {"ball": {"type": "field_sphere", "params": {}, "pos": [0.0, 0.0]}},
    "assets": {"asset.wobble": {"1": {"label": "Another wobble"}}},
    "objects": {"table": {"label": "Table", "node": "ball"}},
    "collections": {"here": {"label": "Here"}}}}"#;

#[test]
fn what_is_copied_can_be_pasted_in_another_scene() {
    let folder = tempfile::tempdir().unwrap();
    let from = open(folder.path(), "from.orrastra", FROM);
    let to = open(folder.path(), "to.orrastra", TO);
    let Copied { piece, names } = copy(&from, "Table,Leg");
    assert_eq!(names, "Table\nLeg");
    drop(from); // it works after that one was closed
    to.run("pick_collections", [("collections", "Here".into())]);
    let now = paste(&to, &piece);

    let scene = &now.scene;
    let label = |id: &Name| scene.label(id).to_string();
    assert_eq!(now.picked.iter().map(label).collect::<Vec<_>>(), ["Table.001", "Leg"]);
    let [table, leg] = [&now.picked[0], &now.picked[1]];
    assert_eq!(
        scene.world(table).unwrap().at,
        [11.0, 0.0, 0.0],
        "the room stayed behind, and the table in its place"
    );
    assert_eq!(scene.world(leg).unwrap().at, [11.0, 0.0, -1.0]);
    let [table_is, leg_is] = [table, leg].map(|id| scene.objects().get(id).unwrap());
    assert_eq!((table_is.parent(), leg_is.parent()), (None, Some(table)));
    assert!(
        [table_is, leg_is].iter().all(|o| o.collections().eq(["here"])),
        "both are in the active collection"
    );
    assert_eq!(leg_is.all().get("wish"), Some(&1.into()), "the unknown comes along");
    let targets = leg_is.all().get("constraints").and_then(Value::list).unwrap();
    let target = |i: usize| targets[i].map().unwrap().text("target").unwrap().clone();
    assert_eq!((target(0), &*target(1)), (table.clone(), "room"));

    // the shape with all it is made of, and nothing of what was here is another thing now
    let own = table_is.node().unwrap();
    let made_of: Vec<_> = scene.wires_in(own).map(|w| w.from.clone()).collect();
    let [board] = &made_of[..] else { panic!("{made_of:?}") };
    assert_eq!(&*scene.nodes().get(board).unwrap().kind, "field_box");
    assert_eq!(&*scene.nodes().get("ball").unwrap().kind, "field_sphere");
    assert_eq!(&*scene.nodes().get(own).unwrap().kind, "asset.wobble_2");
    let text = scene.write();
    assert!(text.contains("Another wobble") && text.contains("\"Wobble\"") && !text.contains("asset.unused"));
    let said = to.notice().map(|n| n.text).unwrap_or_default();
    assert!(said.contains("1 thing that stayed"), "the room: {said}");

    let again = paste(&to, &piece);
    assert_eq!(again.scene.objects().len(), 5);
    assert_eq!(again.scene.called("Leg.001").count(), 1);
    to.run("undo", []);
    to.run("undo", []);
    let before = until(&to, |s| (s.scene.objects().len() == 1).then(|| s.scene.write()));
    assert!(!before.contains("asset.wobble_2") && !before.contains("Leg"));
}

#[test]
fn what_is_no_piece_is_refused_in_words() {
    let desk = Desk::open(|| ());
    for (text, says) in [
        ("", "Nothing was copied"),
        ("hello", "nothing from Orrastra"),
        ("{}", "nothing in it"),
    ] {
        desk.run("paste", [("piece", text.into())]);
        until(&desk, |_| desk.notice().filter(|n| n.bad && n.text.contains(says)));
    }
    // what a newer version copied comes in, and that is said
    let newer = Scene::read(TO)
        .unwrap()
        .write()
        .replacen("\"version\": 2", "\"version\": 9", 1);
    paste(&desk, &newer);
    assert!(desk.notice().unwrap().text.contains("newer Orrastra"));
}

/// Nodes on their own, by the keys of the node editor: the copies hang together as what was copied did, and look at each other.
#[test]
fn copied_nodes_keep_their_wires_and_expressions() {
    let folder = tempfile::tempdir().unwrap();
    let from = open(folder.path(), "from.orrastra", FROM);
    from.run("copy_nodes", [("nodes", "box,leg box,own".into())]);
    let piece = until(&from, |_| from.take_copied()).piece;
    for (desk, before) in [(open(folder.path(), "to.orrastra", TO), 1), (from, 3)] {
        let now = paste(&desk, &piece);
        assert_eq!(
            (now.scene.nodes().len(), now.nodes.len()),
            (before + 3, 3),
            "the copies are picked"
        );
        let kind = |id: &Name| now.scene.nodes().get(id).unwrap().kind.to_string();
        let copy = |kind_is: &str, looks: bool| {
            let is = |id: &&Name| {
                let expressions = now.scene.nodes().get(id).unwrap().all().get("expr").is_some();
                kind(id).starts_with(kind_is) && expressions == looks
            };
            now.nodes.iter().find(is).unwrap()
        };
        let [table, leg, own] = [copy("field_box", false), copy("field_box", true), copy("asset.", false)];
        let comes: Vec<_> = now.scene.wires_in(own).map(|w| w.from.clone()).collect();
        assert_eq!(comes, [table.clone()]);
        let looks = now.scene.nodes().get(leg).unwrap().all().get("expr").unwrap();
        let looks = looks.map().unwrap().text("radius").unwrap();
        assert_eq!(**looks, format!("ch(\"{table}.size.x\") / 10"));
        desk.run("undo", []);
        until(&desk, |s| (s.scene.nodes().len() == before).then_some(()));
    }
}
