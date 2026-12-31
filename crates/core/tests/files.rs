// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenes and their files: what a person does with them, and copy in one Orrastra and paste in another.

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Copied, Desk, Folders, NodeCard, Start, State};
use orrastra_nodes::{Time, places};
use orrastra_scene::{FORMAT, Name, Scene, Value};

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
    let now = until(&desk, |s| s.file.is_some().then(|| s.clone()));
    assert_eq!(now.scene.home(), Some(folder), "nodes may open what lies there");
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
        "box": {"type": "field_box", "net": "group", "action": "grows", "params": {"size": [2.0, 1.0, 0.1]}, "pos": [900.0, 50.0]},
        "leg box": {"type": "field_box", "params": {}, "pos": [900.0, 150.0], "expr": {"radius": "ch(\"box.size.x\") / 10"}},
        "own": {"type": "asset.wobble", "params": {}, "pos": [1100.0, 50.0]}},
    "links": [{"from": "box", "out": "field", "to": "own", "in": "field", "via": [[1, 2]]}],
    "nets": {"group": {"label": "From"}},
    "assets": {"asset.wobble": {"1": {"label": "Wobble", "graph": {"nodes": {"x": {"type": "field_box"}}}}},
               "asset.unused": {"1": {}}},
    "objects": {
        "room": {"label": "Room", "location": [10.0, 0.0, 0.0]},
        "table": {"label": "Table", "node": "own", "parent": "room", "location": [1.0, 0.0, 0.0], "collections": ["old"]},
        "leg": {"label": "Leg", "node": "leg box", "parent": "table", "location": [0.0, 0.0, -1.0], "wish": 1, "action": "kick",
                "constraints": [{"type": "copy_location", "target": "table"}, {"type": "limit", "target": "room"}]}},
    "actions": {
        "kick": {"label": "Kick", "channels": {"rotation.x": [[1, 0.0, "linear"], [11, 90.0, "linear"]]}, "wish": 2},
        "grows": {"channels": {"size.x": [[1, 2.0, "linear"], [11, 4.0, "linear"]]}},
        "other": {"channels": {"location.x": [[1, 0.0, "linear"]]}}},
    "collections": {"old": {"label": "Old"}}}}"#;

const TO: &str = r#"{"graph": {
    "nodes": {"ball": {"type": "field_sphere", "params": {}, "pos": [0.0, 0.0]}},
    "nets": {"group": {"label": "To"}},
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
    let world = |id: &Name| places(scene, Time::first(scene)).world(id).unwrap();
    assert_eq!(
        world(table).at,
        [11.0, 0.0, 0.0],
        "the room stayed behind, and the table in its place"
    );
    assert_eq!(world(leg).at, [11.0, 0.0, 0.0], "where its constraint says");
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
    let all = Value::read(&scene.write()).unwrap();
    let nets = all.map().and_then(|a| a.map("graph")?.map("nets")).unwrap();
    let group = scene.nodes().get(board).unwrap().all().text("net").unwrap();
    let called = |id: &str| nets.map(id).and_then(|n| n.text("label")).unwrap().to_string();
    assert_eq!(
        (called(group), called("group"), nets.iter().count()),
        ("From".into(), "To".into(), 2)
    );
    // and it moves as it did, by keys of its own
    let kick = scene.actions().get(leg_is.action().unwrap()).unwrap();
    assert_eq!(
        (kick.settings(), kick.all().get("wish")),
        (vec!["rotation"], Some(&2.into()))
    );
    let grows = scene.nodes().get(board).unwrap().action().unwrap();
    assert_eq!(scene.actions().get(grows).unwrap().settings(), ["size"]);
    assert_eq!(scene.actions().len(), 2, "no keys of what stayed behind");
    let text = scene.write();
    assert!(text.contains("Another wobble") && text.contains("\"Wobble\"") && !text.contains("asset.unused"));
    let said = to.notice().map(|n| n.text).unwrap_or_default();
    assert!(said.contains("1 thing that stayed"), "the room: {said}");
    let looks = scene
        .nodes()
        .get(leg_is.node().unwrap())
        .unwrap()
        .all()
        .map("expr")
        .unwrap();
    assert_eq!(**looks.text("radius").unwrap(), format!("ch(\"{board}.size.x\") / 10"));

    let again = paste(&to, &piece);
    assert_eq!(again.scene.objects().len(), 5);
    assert_eq!(again.scene.called("Leg.001").count(), 1);
    assert_eq!(again.scene.actions().len(), 4, "the second copy has its own keys too");
    to.run("undo", []);
    to.run("undo", []);
    let before = until(&to, |s| (s.scene.objects().len() == 1).then(|| s.scene.write()));
    assert!(!before.contains("asset.wobble_2") && !before.contains("Leg") && !before.contains("Kick"));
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
        let notice = until(&desk, |_| desk.notice().filter(|n| n.bad && n.text.contains(says)));
        assert!(!notice.text.contains("line 1"), "{}", notice.text);
    }
    // what a newer version copied comes in, and that is said
    let newer = Scene::read(TO)
        .unwrap()
        .write()
        .replacen(&format!("\"version\": {FORMAT}"), "\"version\": 9", 1);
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
        assert!(comes.iter().eq([table]));
        let looks = now.scene.nodes().get(leg).unwrap().all().get("expr").unwrap();
        let looks = looks.map().unwrap().text("radius").unwrap();
        assert_eq!(**looks, format!("ch(\"{table}.size.x\") / 10"));
        desk.run("undo", []);
        until(&desk, |s| (s.scene.nodes().len() == before).then_some(()));
    }
}

fn text(path: &std::path::Path) -> Value {
    path.to_string_lossy().as_ref().into()
}

/// Waits for a message with these words.
fn told(desk: &Desk, words: &str) {
    until(desk, |_| desk.notice().filter(|n| n.text.contains(words)));
}

#[test]
fn saving_opening_and_going_back() {
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str| folder.path().join(name);
    let at = |name: &str| file(name).to_string_lossy().into_owned();
    let folders = Folders {
        person: file("home"),
        local: file("here"),
    };
    let desk = Desk::open_in(Some(folders.clone()), Start::default(), || ());
    let is_at = |name: &str| {
        until(&desk, |s| {
            (s.file.as_ref() == Some(&file(name)) && !s.changed()).then_some(())
        })
    };
    let labels = |s: &State| {
        s.scene
            .objects()
            .iter()
            .map(|(id, _)| s.scene.label(id).to_string())
            .collect::<Vec<_>>()
    };

    desk.run("add_cube", []);
    desk.run("save_scene", [("path", text(&file("shot_002")))]);
    is_at("shot_002.orrastra");
    desk.run("add_cone", []);
    desk.run("save_copy", [("path", text(&file("copy.orrastra")))]);
    told(&desk, "Saved a copy");
    assert!(
        desk.now().changed() && desk.now().file == Some(file("shot_002.orrastra")),
        "a copy changes nothing here"
    );
    std::fs::write(file("shot_003.orrastra"), "somebody else's").unwrap();
    desk.run("save_incremental", []);
    is_at("shot_004.orrastra");
    desk.run("add_sphere", []);
    desk.run("save", []);
    is_at("shot_004.orrastra");

    // undo back to what is saved is saved; back to the file after more changes too
    desk.run("add_torus", []);
    until(&desk, |s| s.changed().then_some(()));
    desk.run("undo", []);
    until(&desk, |s| (!s.changed()).then_some(()));
    desk.run("delete", []);
    until(&desk, |s| s.changed().then_some(()));
    desk.run("revert", []);
    let now = until(&desk, |s| {
        (s.scene.objects().len() == 3 && !s.changed()).then(|| s.clone())
    });
    assert_eq!(
        now.active.as_ref().map(|a| now.scene.label(a).to_string()).as_deref(),
        Some("Sphere"),
        "picked as it was saved"
    );

    // the version from before the last save, as a scene without a file
    let older = orrastra_scene::older(&file("shot_004.orrastra"));
    desk.run("open_older", [("path", text(&older[0]))]);
    let now = until(&desk, |s| s.beside.is_some().then(|| s.clone()));
    assert_eq!(
        (now.name().as_str(), now.file.clone(), now.scene.objects().len()),
        ("shot_004 (older version)", None, 2)
    );
    desk.run("save", []);
    told(&desk, "Use Save As");

    // a damaged file is refused, with the kept ones to open instead, and what was open stays
    std::fs::write(file("shot_004.orrastra"), "\0\0\0\0").unwrap();
    desk.run("load_scene", [("path", text(&file("shot_004.orrastra")))]);
    let broken = until(&desk, |_| desk.take_broken());
    assert!(
        broken.why.contains("shot_004.orrastra is damaged") && broken.older == older,
        "{broken:?}"
    );
    assert_eq!(desk.now().scene.objects().len(), 2);

    // what was open is remembered, the newest first, and what is gone is still shown
    let recent = || desk.home().unwrap().recent();
    until(&desk, |_| {
        let all = recent();
        (all.len() == 2 && all[0].objects == 3).then_some(())
    });
    std::fs::remove_file(file("shot_002.orrastra")).unwrap();
    let all: Vec<_> = recent().into_iter().map(|r| (r.path, r.objects, r.there)).collect();
    assert_eq!(
        all,
        [
            (file("shot_004.orrastra"), 3, true),
            (file("shot_002.orrastra"), 1, false)
        ]
    );
    desk.run("forget_recent", [("path", text(&file("shot_002.orrastra")))]);
    until(&desk, |_| (recent().len() == 1).then_some(()));

    // New starts with the startup scene, and with our own again when that is damaged
    desk.run("save_startup", []);
    told(&desk, "startup");
    desk.run("new_scene", []);
    let now = until(&desk, |s| (!s.older).then(|| s.clone()));
    assert_eq!(
        (labels(&now).len(), now.name().as_str(), now.changed()),
        (2, "untitled", false)
    );
    let begins = Desk::open_in(Some(folders.clone()), Start::default(), || ());
    begins.begin(None);
    until(&begins, |s| (s.scene.objects().len() == 2).then_some(()));
    std::fs::write(file("home/startup.orrastra"), "broken").unwrap();
    desk.run("new_scene", []);
    until(&desk, |s| s.scene.objects().is_empty().then_some(()));
    assert!(file("home/startup-damaged.orrastra").exists(), "{}", at("home"));
    assert!(
        !std::fs::read_to_string(file("copy.orrastra"))
            .unwrap()
            .contains(&at("")),
        "no folder of this computer is in it"
    );
}

#[test]
fn missing_files_are_found_in_one_step() {
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str| folder.path().join(name);
    for name in ["new/a/oak.png", "new/b/oak.png", "new/deep/hit.wav"] {
        std::fs::create_dir_all(file(name).parent().unwrap()).unwrap();
        std::fs::write(file(name), name).unwrap();
    }
    let scene =
        r#"{"graph": {"nodes": {"a": {"type": "x", "params": {"image": "/gone/oak.png", "sound": "/gone/hit.wav"}}}}}"#;
    let desk = open(folder.path(), "a.orrastra", scene);
    desk.run("find_files", [("folder", text(&file("new")))]);
    let hit = file("new/deep/hit.wav"); // compared as paths: Windows writes them with both slashes
    let names_it = |s: &State| s.scene.outside().keys().any(|p| std::path::Path::new(&**p) == hit);
    until(&desk, |s| names_it(s).then_some(()));
    let several = desk.several();
    assert_eq!(several.len(), 1);
    assert_eq!(several["/gone/oak.png"].len(), 2, "both are offered");
    desk.run("undo", []);
    until(&desk, |s| s.scene.outside().contains_key("/gone/hit.wav").then_some(()));
}

#[test]
fn a_collection_of_another_scene_comes_in_with_all_that_is_in_it() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("from.orrastra"), FROM).unwrap();
    let to = open(folder.path(), "to.orrastra", TO);
    to.run(
        "bring_in",
        [
            ("path", text(&folder.path().join("from.orrastra"))),
            ("groups", "Old".into()),
        ],
    );
    let now = until(&to, |s| (s.scene.objects().len() == 3).then(|| s.clone()));
    let old = now
        .scene
        .collections()
        .iter()
        .find(|(_, c)| c.label().is_some_and(|l| **l == *"Old"));
    let (old, _) = old.expect("the collection came too");
    let table = now.scene.called("Table.001").next().unwrap();
    assert!(now.scene.objects().get(table).unwrap().collections().eq([&**old]));
    assert_eq!(now.scene.called("Leg").count(), 1, "what goes along with the table");
}

/// Copies of something that was deleted keep their places. Where another node has the name it went by, they must not become that.
#[test]
fn what_was_lost_is_not_found_again_in_another_scene() {
    let from = r#"{"graph": {
        "nodes": {"dots": {"type": "scatter"}, "copies": {"type": "instance_on_points"}},
        "links": [{"from": "dots", "out": "geometry", "to": "copies", "in": "points"},
                  {"from": "ball", "out": "geometry", "to": "copies", "in": "things", "lost": "Ball"}],
        "objects": {"wood": {"label": "Wood", "node": "copies"}}}}"#;
    let folder = tempfile::tempdir().unwrap();
    let copied = copy(&open(folder.path(), "from.orrastra", from), "wood");
    let now = paste(&open(folder.path(), "to.orrastra", TO), &copied.piece);
    let lost: Vec<_> = now.scene.wires().filter(|w| w.lost().is_some()).collect();
    assert_eq!(lost.len(), 1, "it still says what was lost");
    let copies = NodeCard::of_node(&now.scene, &lost[0].to, now.scene.nodes().get(&lost[0].to).unwrap());
    let told: Vec<_> = copies.inputs.iter().filter_map(|plug| plug.lost.as_deref()).collect();
    assert_eq!(told, ["Ball"], "and the card shows where");
    assert!(now.scene.nodes().get("ball").is_some() && now.scene.nodes().get(&lost[0].from).is_none());
}
