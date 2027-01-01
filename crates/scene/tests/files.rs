// SPDX-License-Identifier: GPL-3.0-or-later
//! Old scenes open, and what is in a file comes out again: the promise about saved scenes.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Result;
use orrastra_scene::data::{self, Data, clean_up};
use orrastra_scene::{
    FORMAT, How, Map, Moment, Name, Node, OLD_APP, Object, Places, Scene, Time, Value, Wire, color_settings, kind,
    new_id, node_at, object_at, older, one_file, outside,
};

fn open(path: &Path) -> Result<Scene> {
    orrastra_scene::open(path, |_| Ok(()))
}

fn save(scene: &Scene, path: &Path, from: Option<&Path>) -> Result<()> {
    orrastra_scene::save(scene, path, How { from, older: 1 }).map(drop)
}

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
enum Said {
    One(String),
    List(Vec<Said>),
    Map(BTreeMap<String, Said>),
}

fn said(v: &Value) -> Said {
    match v {
        Value::List(l) => Said::List(l.iter().map(said).collect()),
        Value::Map(m) => Said::Map(
            m.iter()
                .filter(|(n, _)| &***n != "format")
                .map(|(n, v)| (n.to_string(), said(v)))
                .collect(),
        ),
        one => Said::One(one.write_short()),
    }
}

/// A file with what became of its objects put back: nodes that turned into places among the nodes again, and small settings,
/// wherever they were, in one pile for each object.
fn as_it_was(text: &str) -> Vec<Said> {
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
    let (mut ruling, mut lamps) = (vec![], vec![]);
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
                    ("from", Value::Map(from)) if from.get("reference").is_some() => {
                        nodes.take(object.text("node").unwrap());
                        let mut compose = top.map("compose").unwrap().clone();
                        let mut all = compose.get("references").and_then(Value::list).unwrap().to_vec();
                        all.push(from.get("reference").unwrap().clone());
                        compose.set("references", Value::List(all.into()));
                        top.set("compose", Value::Map(compose));
                    }
                    ("from", Value::Map(from)) if from.get("light").is_some() => {
                        nodes.take(object.text("node").unwrap());
                        lamps.push(from.get("light").unwrap().clone());
                    }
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
                    ("parent_inverse" | "parent_was" | "sets" | "collections" | "material", _) => {}
                    _ => pile.set(name, value.clone()),
                }
            }
            piles.set(id, Value::Map(pile));
        }
    }
    // lamps go back to their list. The one that every scene began with is the sun of the program now
    if let Some(mut lighting) = top.map("lighting").cloned() {
        let listed = lighting.take("lights");
        lamps.extend(listed.iter().flat_map(|l| l.list().unwrap()).cloned());
        let is_usual = |l: &Value| l.map().is_some_and(|l| l.text("name").is_some_and(|n| &**n == "key"));
        if lamps.len() == 1 && is_usual(&lamps[0]) {
            lamps.clear();
        }
        lighting.set("lights", Value::List(lamps.into()));
        top.set("lighting", Value::Map(lighting));
    }
    if !ruling.is_empty() {
        let keys = Value::Map(ruling.into_iter().collect());
        let layers = Value::List([].into());
        let keys = [("channels".into(), keys), ("layers".into(), layers)];
        top.set("anim", Value::Map(keys.into_iter().collect()));
    }
    // its colors are said twice now: where the old app had them, and as settings of the scene
    let mut settings = take(&mut top, "settings");
    for setting in color_settings() {
        settings.take(&setting.id);
    }
    top.set("settings", Value::Map(settings));
    take(&mut graph, "sets");
    take(&mut graph, "collections");
    graph.take("display");
    // none of these scenes says how anything looks; `materials.rs` has those that do
    take(&mut graph, "materials");
    graph.take("default_material");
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
    .map(said)
    .collect()
}

/// In the middle of what moves, without expressions.
fn moment() -> Moment {
    Moment {
        time: Time { frame: 7.5, fps: 24.0 },
        object: |scene, _, object, time| object_at(scene, object, time.frame, &mut |_, _, _| None),
        part: |_, _, _, _| None,
        node: |scene, _, node, time| node_at(scene, node, time.frame, &mut |_, _, _| None),
    }
}

fn said_by(scene: &Scene) -> Said {
    said(&Value::read(&scene.write()).unwrap())
}

/// All a scene says but for the table of its outside files, which is made anew in every save.
fn but_files(scene: &Scene) -> Said {
    let Value::Map(mut all) = Value::read(&scene.write()).unwrap() else {
        panic!()
    };
    all.take("files");
    said(&Value::Map(all))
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
        // in memory the scenes it is made of are named in full
        let here = Value::from(&*folder.join("").to_string_lossy()).write_short();
        let as_named = written.replace(here.trim_matches('"'), "");
        assert_eq!(as_it_was(&as_named), as_it_was(&before), "{path:?}");
        let new = path.with_extension("orrastra");
        save(&scene, &new, Some(&path)).unwrap();
        let again = open(&new).unwrap();
        assert_eq!(but_files(&again), but_files(&scene), "{path:?}: saved and opened");
        assert_eq!(fs::read_to_string(&path).unwrap(), before, "the old file is as it was");
        assert_eq!(Scene::read(&written).unwrap().write(), written, "{path:?}");
        // all of it as a piece, under other ids: everything still finds everything
        let all = |ids: Vec<&Name>| ids.into_iter().cloned().collect::<Vec<_>>();
        let objects = all(scene.objects().iter().map(|(id, _)| id).collect());
        let nodes = all(scene.nodes().iter().map(|(id, _)| id).collect());
        let piece = scene.piece(
            &objects,
            &nodes,
            &all(scene.collections().iter().map(|(id, _)| id).collect()),
        );
        let new: HashMap<Name, Name> = piece.ids().into_iter().zip((1..).map(new_id)).collect();
        let back = new.iter().map(|(old, new)| (new.clone(), old.clone())).collect();
        let other = piece.with_ids(&new);
        assert!(
            piece.left_behind().is_empty() && other.left_behind().is_empty(),
            "{path:?}"
        );
        assert_eq!(said_by(&other.with_ids(&back)), said_by(&piece), "{path:?}");
        let (mut here, mut there) = (Places::new(&scene, moment()), Places::new(&other, moment()));
        for id in &objects {
            assert_eq!(there.world(&new[id]), here.world(id), "{path:?}: {id}");
        }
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
    let text = r#"{"format": {"name": "orrastra-scene", "version": 3}, "new_part": {"x": [1.50, 1e-07, 12345678901234567890]},
        "graph": {"nodes": {"a": {"type": "of_tomorrow", "params": {"é": "\ud83d\ude00"}, "mood": null}},
                  "links": [{"from": "a", "out": "x", "to": "gone", "in": "y", "via": [[1, 2]]}],
                  "objects": {"a": {"node": "a", "wish": [1, {}], "display": {"as": "wire", "in_front": true}}}, "later": 1},
        "project": {"name": "film", "file": "../film.project"},
        "pictures": {"~1": {"made": "painted", "width": 2, "data": "AAEC"}}}"#;
    // The last ones have their tools in stage 4: how an object is shown, the project a scene is of, a picture made here.
    let mut scene = Scene::read(text).unwrap();
    scene.set_node("b", Node::new("field_box", Default::default(), [0.0, 0.0]));
    scene.add_wire(Wire::new("b", "field", "a", "x"));
    scene.remove_node("b");
    assert_eq!(
        said(&Value::read(&scene.write()).unwrap()),
        said(&Value::read(text).unwrap())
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
fn one_stroke_among_thousands_is_a_small_change() {
    let mut scene = Scene::read(r#"{"graph": {"nodes": {"clay": {"type": "x"}}}}"#).unwrap();
    let with = |scene: &mut Scene, how: &dyn Fn(&mut Map)| {
        let mut node = Node::clone(scene.nodes().get("clay").unwrap());
        let mut all = node
            .setting("strokes")
            .and_then(Value::map)
            .cloned()
            .unwrap_or_default();
        how(&mut all);
        node.set("strokes", Value::Map(all));
        scene.set_node("clay", node);
    };
    let text = "a stroke ".repeat(20);
    let all = |i: usize| (format!("s{i}").as_str().into(), format!("{i} {text}").as_str().into());
    with(&mut scene, &|strokes| *strokes = (0..20_000).map(all).collect());
    scene.take_touched();
    let changes: [&dyn Fn(&mut Map); 3] = [
        &|all| all.set("new", "the newest".into()),
        &|all| drop(all.take("s7000")),
        &|all| all.set("s7001", "another".into()),
    ];
    let start = std::time::Instant::now();
    for how in changes {
        let mut next = scene.clone();
        with(&mut next, how);
        let touched = next.take_touched();
        let change = scene.change_to(&next, touched);
        assert!(
            Value::Map(change.clone()).write_short().len() < 600,
            "it has only that stroke"
        );
        assert_eq!(scene.changed_by(&change, true).unwrap().write(), next.write());
        assert_eq!(
            next.changed_by(&change, false).unwrap().write(),
            scene.write(),
            "in its old place"
        );
        scene = next;
    }
    // looking for each in all of them took 20 times as long
    assert!(start.elapsed().as_secs_f64() < 5.0, "{:?}", start.elapsed());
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

/// A scene with a picture, a row of numbered ones, a sound named inside a list that is kept as text, and one that is gone.
fn with_files(folder: &Path) -> (Scene, Vec<Name>) {
    fs::create_dir_all(folder.join("wood")).unwrap();
    fs::create_dir_all(folder.join("shots")).unwrap();
    let full = |way: &str| folder.join(way).to_string_lossy().replace('\\', "/");
    for (file, what) in [
        ("wood/oak.png", "oak"),
        ("wood/row.0001.png", "one"),
        ("shots/hit.wav", "hit"),
    ] {
        fs::write(folder.join(file), what).unwrap();
    }
    let sounds = Value::List([Value::from(&*full("shots/hit.wav"))].into()).write_short();
    let settings = [
        ("image", full("wood/oak.png")),
        ("row", full("wood/row.####.png")),
        ("sounds", sounds),
        ("lost", full("wood/lost.png")),
    ];
    let settings = settings
        .map(|(n, v)| (n.into(), v.as_str().into()))
        .into_iter()
        .collect();
    let mut scene = Scene::new();
    scene.set_node("a", Node::new("of_tomorrow", settings, [0.0; 2]));
    let files = ["shots/hit.wav", "wood/lost.png", "wood/oak.png", "wood/row.####.png"];
    (scene, files.map(|f| full(f).into()).to_vec())
}

#[test]
fn a_scene_that_moved_with_its_files_finds_them_all() {
    let folder = tempfile::tempdir().unwrap();
    let (old, new) = (folder.path().join("film"), folder.path().join("film 2"));
    let (scene, files) = with_files(&old);
    assert_eq!(scene.outside().into_keys().collect::<Vec<_>>(), files);
    fs::write(old.join("wood/lost.png"), "lost").unwrap();
    save(&scene, &old.join("shots/a.orrastra"), None).unwrap();
    fs::remove_file(old.join("wood/lost.png")).unwrap();
    fs::rename(&old, &new).unwrap();

    let moved = open(&new.join("shots/a.orrastra")).unwrap();
    let missing = |scene: &Scene| {
        let mut looker = outside::Looker::default();
        let all = scene.outside().into_keys();
        all.filter(|p| looker.find(p).is_none()).collect::<Vec<_>>()
    };
    let gone = missing(&moved);
    assert!(gone.len() == 1 && gone[0].ends_with("lost.png"), "{gone:?}");

    // what is known of the missing one stays through a save elsewhere, and finds it under another name's folder
    fs::create_dir_all(folder.path().join("away/deep")).unwrap();
    save(
        &moved,
        &folder.path().join("away/b.orrastra"),
        Some(&new.join("shots/a.orrastra")),
    )
    .unwrap();
    let away = open(&folder.path().join("away/b.orrastra")).unwrap();
    assert_eq!(missing(&away), gone);
    fs::write(folder.path().join("away/lost.png"), "another of that name").unwrap();
    fs::write(folder.path().join("away/deep/LOST.png"), "lost").unwrap();
    let found = outside::search(&away, &gone, &folder.path().join("away"), || Ok(())).unwrap();
    assert!(
        found[&gone[0]].sure && found[&gone[0]].places[0].ends_with("LOST.png"),
        "{found:?}"
    );
    fs::remove_file(folder.path().join("away/deep/LOST.png")).unwrap();
    let other = outside::search(&away, &gone, &folder.path().join("away"), || Ok(())).unwrap();
    assert!(!other[&gone[0]].sure, "only the name is right");
    fs::write(folder.path().join("away/deep/LOST.png"), "lost").unwrap();
    let new = found
        .into_iter()
        .map(|(old, new)| (old, new.places[0].clone()))
        .collect();
    assert_eq!(missing(&away.with_paths(&new)), Vec::<Name>::new());
}

#[test]
fn a_numbered_file_stands_for_its_row() {
    for (old, new, then) in [
        ("/a/row.####.png", "/b 2/row.0012.png", "/b 2/row.####.png"),
        ("/a/row.####.png", "/b/v2_12.png", "/b/v2_##.png"),
        ("/a/row.####.png", "/b 2/still.png", "/b 2/still.png"),
        ("/a/oak.png", "/b/oak.0012.png", "/b/oak.0012.png"),
    ] {
        assert_eq!(outside::in_place_of(old, new), then);
    }
}

fn big(scene: &mut Scene, node: &str, strokes: String) {
    let settings = [("strokes".into(), strokes.as_str().into())].into_iter().collect();
    scene.set_node(node, Node::new("of_tomorrow", settings, [0.0; 2]));
}

#[test]
fn big_data_that_is_missing_or_unused_is_handled() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.orrastra");
    let mut scenes = vec![Scene::new()];
    for i in 0..4 {
        let mut next = scenes[i].clone();
        next.remove_node("changes");
        big(&mut next, "changes", format!("{i}").repeat(200_000));
        big(&mut next, &format!("stays{i}"), format!("{i}-").repeat(100_000));
        save(&next, &path, None).unwrap();
        scenes.push(next);
    }
    // the first two are neither in the scene nor in its kept copy
    let would = clean_up(&path, true).unwrap();
    assert!(would.after < would.before, "{would:?}");
    clean_up(&path, false).unwrap();
    assert_eq!(open(&path).unwrap().write(), scenes[4].write());
    assert_eq!(open(&older(&path)[0]).unwrap().write(), scenes[3].write());

    // when the scene isn't there under its name, nobody can say what it needs
    let packs = || fs::read_dir(data::folder(&path)).unwrap().count();
    let (many, moved) = (packs(), folder.path().join("b"));
    fs::rename(&path, &moved).unwrap();
    assert!(clean_up(&path, false).is_err());
    assert_eq!(packs(), many);
    fs::rename(&moved, &path).unwrap();

    let (lies, away) = (data::folder(&path), folder.path().join("away"));
    fs::rename(&lies, &away).unwrap();
    let without = open(&path).unwrap();
    assert_eq!(without.unfilled(), 5);
    save(&without, &path, Some(&path)).unwrap();
    let again = open(&path).unwrap().filled(&Data::open(&away).unwrap());
    assert_eq!((again.unfilled(), again.write()), (0, scenes[4].write()));
}

/// The promise is a second for 1 GB: `ORRASTRA_BIG=1024`. By itself it takes 64 MB.
#[test]
fn a_small_change_beside_big_data_is_saved_quickly() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.orrastra");
    let many: usize = std::env::var("ORRASTRA_BIG").map_or(64, |m| m.parse().unwrap());
    let mut scene = Scene::new();
    for i in 0..many {
        big(&mut scene, &format!("n{i}"), format!("{i:07} ").repeat(1 << 17));
    }
    save(&scene, &path, None).unwrap();
    let packs = || fs::read_dir(data::folder(&path)).unwrap().count();
    let before = packs();
    let start = std::time::Instant::now();
    scene.set_node("small", Node::new("field_box", Default::default(), [0.0; 2]));
    save(&scene, &path, Some(&path)).unwrap();
    let took = start.elapsed();
    println!("{many} MB: {took:?}");
    assert!(took.as_secs_f32() < 1.0, "it took {took:?}");
    assert_eq!(packs(), before, "nothing big was new");
}

/// One file for each format there was, as that version saved it. They never change.
#[test]
fn scenes_of_every_format_open() {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scenes");
    for format in 1..=FORMAT {
        let path = from.join(format!("{format}/shot.orrastra"));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(&format!("\"version\": {format}")));
        let scene = open(&path).unwrap();
        let ways = scene.outside().into_keys().map(|p| outside::file_name(&p).to_owned());
        assert_eq!(ways.collect::<Vec<_>>(), ["oak.png"][..usize::from(format > 1)]);
        assert!(
            scene.outside().keys().all(|p| Path::new(&**p).is_file()),
            "found beside the scene"
        );
        assert_eq!(scene.unfilled(), 0);
        let leg = scene.called("Leg").next().expect("the leg");
        assert_eq!(
            scene
                .label(scene.objects().get(leg).unwrap().parent().unwrap())
                .as_ref(),
            "Table"
        );
        assert_eq!(scene.top("later"), Some(&Value::from("kept")));
        if format > 2 {
            let of = |id: &str| scene.material_of(scene.objects().get(id).unwrap()).1;
            let table = of(scene.objects().get(leg).unwrap().parent().unwrap());
            assert_eq!((table.density(), of(leg).density()), (750.0, 7850.0));
            assert_eq!(table.layers().count(), 1);
        }
        if format > 3 {
            let lamp = scene.objects().get(scene.called("Lamp").next().unwrap()).unwrap();
            let light = scene.nodes().get(lamp.node().unwrap()).unwrap();
            assert_eq!(light.setting("power"), Some(&40.0.into()));
        }
    }
}

/// The lamps of an old scene are lights: they stand and shine as before, each with its numbers, and what hung on one still does.
#[test]
fn lamps_of_an_old_scene_become_lights() {
    let lamps = r#"[
        {"name": "sun.up", "kind": "sun", "color": [1, 0.5, 0.25], "power": 4, "position": [0, 0, 9], "direction": [0, 1, -1],
         "size": 0.5, "volume": 0.5},
        {"name": "window", "kind": "area", "power": 200, "position": [1, 2, 3], "direction": [-1, 0, 0], "size": 2, "size_y": 0,
         "shape": "ellipse", "spread": 60, "normalize": false, "roll": 90},
        {"name": "door", "kind": "area", "power": 50, "size": 2, "size_y": 1, "shape": "square", "portal": true},
        {"name": "torch", "kind": "spot", "power": 30, "size": 0.01, "spot_angle": 200, "use_temperature": true,
         "temperature": 300, "enabled": false},
        {"name": "of tomorrow", "kind": "glowworm"}]"#;
    let text = format!(
        r#"{{"format": {{"name": "orrun-scene", "version": 69}}, "lighting": {{"lights": {lamps}, "backdrop": null}},
            "graph": {{"nodes": {{"cart": {{"type": "field_box"}}, "sail": {{"type": "field_box"}}}}, "links": [],
                "objects": {{"cart": {{"node": "cart"}}, "sail": {{"node": "sail"}}}},
                "props": {{"light:window": {{"parent": "cart", "sets": "lamps", "show_render": false}},
                    "sail": {{"parent": "light:window", "parent_inverse": [1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]}},
                    "cart": {{"parent": "light:sun.up"}}}}}}}}"#
    );
    let scene = Scene::read(&text).unwrap();
    let object = |name: &str| {
        let id = scene.called(name).next().unwrap_or_else(|| panic!("{name}"));
        (id, scene.objects().get(id).unwrap())
    };
    let says = |name: &str| {
        let node = scene.nodes().get(object(name).1.node().unwrap()).unwrap();
        let all = [
            "kind",
            "power",
            "strength",
            "angle",
            "radius",
            "size",
            "size_y",
            "shape",
            "spot_angle",
            "temperature",
        ];
        let said = all
            .iter()
            .filter_map(|s| Some(format!("{s} {}", node.setting(s)?.write_short())));
        said.collect::<Vec<_>>().join(", ")
    };
    assert_eq!(
        says("sun.up"),
        r#"kind "sun", strength 4.0, angle 0.5, temperature 6500.0"#
    );
    assert_eq!(
        says("window"),
        r#"kind "area", power 200.0, size 2.0, size_y 2.0, shape "ellipse", temperature 6500.0"#
    );
    assert_eq!(
        says("torch"),
        r#"kind "spot", power 30.0, radius 0.01, spot_angle 180.0, temperature 800.0"#
    );
    let shows = |name: &str| ["view", "render"].map(|s| object(name).1.is(s));
    assert_eq!(shows("window"), [true, false]);
    assert_eq!(
        [shows("torch"), shows("door")],
        [[false; 2]; 2],
        "off, and one that only lets the sky in"
    );
    assert_eq!(object("window").1.collections().collect::<Vec<_>>(), ["lamps"]);

    let mut places = Places::new(&scene, moment());
    let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9);
    let sun = places.world(object("sun.up").0).unwrap();
    let way = [0.0, 0.5f64.sqrt(), -0.5f64.sqrt()];
    assert!(
        close(sun.turn.map(|row| -row[2]), way) && close(sun.at, [0.0, 0.0, 9.0]),
        "{sun:?}"
    );
    // the old app held the sail by the window without its roll: 5 m along the edge that lay level
    let [window, sail] = ["window", "sail"].map(|name| places.world(object(name).0).unwrap());
    let level = [0, 1, 2].map(|i| (sail.at[i] - window.at[i]) / 5.0);
    assert!(close(level, window.turn.map(|row| -row[1])), "{window:?} {sail:?}");

    let Value::Map(lighting) = scene.top("lighting").unwrap() else {
        panic!()
    };
    let left = lighting.get("lights").unwrap().write_short();
    assert_eq!(
        left, r#"[{"name": "of tomorrow", "kind": "glowworm"}]"#,
        "nobody knows it, so it is kept"
    );
    let light = |name: &str| object(name).1.all().map("from").unwrap().map("light").unwrap().clone();
    assert_eq!(
        light("sun.up").get("volume"),
        Some(&0.5.into()),
        "kept for when it has a setting"
    );
}

/// What the old app kept of a lamp outside its entry comes along: keys on its constraints, and cameras that look at it. Its first
/// sun is left out only if nobody did anything with it.
#[test]
fn what_an_old_scene_says_of_a_lamp_elsewhere_still_counts() {
    let read = |lamp: &str, props: &str| {
        let text = format!(
            r#"{{"format": {{"name": "orrun-scene", "version": 69}},
                "anim": {{"channels": {{"constraint:light:w.1/a.influence": [[0, 0.0, "linear"], [10, 1.0, "linear"]]}},
                    "layers": []}},
                "lighting": {{"lights": [{lamp}]}},
                "graph": {{"links": [], "objects": {{"cart": {{"node": "cart"}}, "sail": {{"node": "sail"}}}},
                    "nodes": {{"cart": {{"type": "field_box", "params": {{"center": [10, 0, 0]}}}}, "sail": {{"type": "field_box"}},
                        "eye": {{"type": "camera", "params": {{"follow": "light:w.1"}}}}}},
                    "props": {{{props}}}}}}}"#
        );
        Scene::read(&text).unwrap()
    };
    let lamp = r#"{"name": "w.1", "kind": "area", "position": [0, 0, 0]}"#;
    let rule = r#""light:w.1": {"constraints": [{"id": "a", "type": "copy_location", "target": "cart"}]}"#;
    let scene = read(lamp, rule);
    let id = scene.called("w.1").next().unwrap();
    let at = |frame| {
        let mut moment = moment();
        moment.time.frame = frame;
        Places::new(&scene, moment).world(id).unwrap().at[0]
    };
    assert_eq!([0.0, 5.0, 10.0].map(at), [0.0, 5.0, 10.0]);
    assert!(scene.top("anim").is_none(), "nothing is left where nobody reads it");
    let eye = scene.nodes().get("eye").unwrap();
    assert_eq!(eye.setting("follow"), Some(&Value::Text(id.clone())));

    let usual = r#"{"name": "key", "kind": "sun", "color": [1, 0.9531249999999999, 0.890625], "power": 3.2,
        "position": [0, 0, 3], "direction": [-0.45, 0.55, -0.7], "size": 2, "spot_angle": 45, "spot_blend": 0.15, "size_y": 0,
        "shape": "square", "spread": 180, "temperature": 6500, "use_temperature": false, "exposure": 0, "normalize": true,
        "cast_shadow": true, "camera": true, "volume": 1, "lightgroup": "", "enabled": true}"#;
    let suns = |props: &str| read(usual, props).called("key").count();
    assert_eq!([suns(""), suns(r#""light:key": {}"#)], [0, 0]);
    for touched in [
        r#""light:key": {"show_render": false}"#,
        r#""sail": {"parent": "light:key"}"#,
    ] {
        assert_eq!(suns(touched), 1, "{touched}");
    }
}

/// The person ticked every one.
fn ticked(scene: &Scene) -> Vec<Name> {
    scene.outside().into_keys().collect()
}

/// Whoever made a scene can write any path into it. What is there doesn't leave this computer without a word.
#[test]
fn files_that_a_scene_only_names_stay_here() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    fs::create_dir_all(at("film")).unwrap();
    let mut scene = Scene::new();
    for (node, kind, setting, file) in [
        ("a", "tex_image", "image", "film/oak.png"),
        ("b", "tex_image", "image", "wood.png"),
        ("c", "made_up", "note_to_self", "passwords.txt"),
        ("d", "tex_image", "image", "film/letter.docx"),
        ("e", "tex_image", "image", "film/../key.png"),
    ] {
        fs::write(at(file), file).unwrap();
        let settings = [(setting.into(), at(file).as_str().into())];
        scene.set_node(node, Node::new(kind, settings.into_iter().collect(), [0.0; 2]));
    }
    let (from, one) = (
        folder.path().join("film/a.orrastra"),
        folder.path().join("one.orrastra"),
    );
    let mut along: Vec<_> = one_file::along(&scene, Some(&from))
        .into_iter()
        .map(|a| (outside::file_name(&a.path).to_owned(), a.beside, a.read))
        .collect();
    along.sort();
    let is = |name: &str, beside, read| (name.to_owned(), beside, read);
    assert_eq!(
        along,
        [
            is("key.png", false, true),
            is("letter.docx", true, false),
            is("oak.png", true, true),
            is("passwords.txt", false, false),
            is("wood.png", false, true),
        ]
    );
    let without = one_file::pack(&scene, Some(&from), &one, None, |_| Ok(()));
    assert_eq!(without.unwrap().left.len(), 4, "nobody was asked");
    let may = ["film/oak.png", "wood.png"].map(|n| at(n).as_str().into());
    let without = one_file::pack(&scene, Some(&from), &one, Some(&may), |_| Ok(()));
    assert_eq!(without.unwrap().left.len(), 3);
    let (packed, there) = one_file::open_any(&one, |_| Ok(())).unwrap();
    let text = fs::read_to_string(there).unwrap();
    let home = folder.path().file_name().unwrap().to_string_lossy();
    assert!(!text.contains(&*home), "nothing says where they were: {text}");
    let mut looker = outside::Looker::default();
    let mut came = vec![];
    for path in packed.outside().into_keys() {
        let there = looker.find(&path).is_some();
        assert_eq!(
            packed.print_of(&path).is_some(),
            there,
            "nothing is told of the others: {path}"
        );
        if there {
            came.push(outside::file_name(&path).to_owned());
        }
    }
    came.sort();
    assert_eq!(came, ["oak.png", "wood.png"]);
}

#[cfg(unix)] // on Windows making a link takes special rights
#[test]
fn a_link_is_what_it_leads_to() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    fs::create_dir(at("film")).unwrap();
    let mut scene = Scene::new();
    for (link, to) in [("a.png", "passwords.txt"), ("b.png", "oak.png")] {
        fs::write(at(to), "what is in it").unwrap();
        let path = at("film").join(link);
        std::os::unix::fs::symlink(at(to), &path).unwrap();
        let settings = [("image".into(), path.to_string_lossy().as_ref().into())];
        scene.set_node(link, Node::new("tex_image", settings.into_iter().collect(), [0.0; 2]));
    }
    let along = one_file::along(&scene, Some(&at("film/a.orrastra")));
    let is: Vec<_> = along.iter().map(|a| (a.beside, a.read)).collect();
    assert_eq!(is, [(false, false), (false, true)]);
}

/// Looking at a server signs in to it, on Windows without a question.
#[cfg(target_os = "linux")] // here such a path leads to an own folder, so it would be found
#[test]
fn a_server_is_not_looked_at_before_the_person_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("oak.png");
    fs::write(&path, "oak").unwrap();
    let there = format!("/{}", path.display());
    let mut scene = Scene::new();
    let settings = [("image".into(), there.as_str().into())];
    scene.set_node("a", Node::new("tex_image", settings.into_iter().collect(), [0.0; 2]));
    let file = folder.path().join("a.orrastra");
    save(&scene, &file, None).unwrap();
    assert_eq!(open(&file).unwrap().print_of(&there), None);
    assert!(outside::waits(&there).is_some() && one_file::along(&scene, Some(&file)).is_empty());
    outside::trust(&there);
    save(&scene, &file, None).unwrap();
    assert!(open(&file).unwrap().print_of(&there).is_some());
    assert_eq!(one_file::along(&scene, Some(&file)).len(), 1);
}

/// Another Orrastra that cleans up holds this lock, so a save waits for it.
#[test]
fn a_save_and_a_clean_up_elsewhere_take_turns() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.orrastra");
    let mut scene = Scene::new();
    big(&mut scene, "a", "1.5 ".repeat(50_000));
    save(&scene, &path, None).unwrap();
    let lock = fs::File::options()
        .write(true)
        .open(data::folder(&path).join("lock"))
        .unwrap();
    lock.lock().unwrap();
    let saves = std::thread::spawn({
        let path = path.clone();
        move || save(&scene, &path, None)
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!saves.is_finished());
    drop(lock);
    saves.join().unwrap().unwrap();
    clean_up(&path, false).unwrap();
}

#[test]
fn a_scene_sent_as_one_file_opens_with_everything() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("Someone");
    let (mut scene, files) = with_files(&home);
    big(&mut scene, "b", "1.5 2.5 ".repeat(20_000));
    let bricks = home.join("shots/a.orrastra.bricks/chunks");
    fs::create_dir_all(&bricks).unwrap();
    fs::write(bricks.join("1"), "brick").unwrap();
    let (from, one) = (home.join("shots/a.orrastra"), folder.path().join("a-packed.orrastra"));
    save(&scene, &from, None).unwrap();
    let lost = one_file::pack(&scene, Some(&from), &one, Some(&ticked(&scene)), |_| Ok(())).unwrap();
    assert_eq!((lost.missing, lost.left), (vec![files[1].clone()], vec![]));
    // a scene is not packed over; what was packed before is
    let plain = folder.path().join("other.orrastra");
    save(&Scene::new(), &plain, None).unwrap();
    assert!(one_file::pack(&scene, Some(&from), &plain, Some(&ticked(&scene)), |_| Ok(())).is_err());
    assert_eq!(open(&plain).unwrap().write(), Scene::new().write());
    fs::remove_file(&plain).unwrap();
    one_file::pack(&scene, Some(&from), &one, Some(&ticked(&scene)), |_| Ok(())).unwrap();
    fs::remove_dir_all(&home).unwrap();

    assert!(one_file::is_packed(&one));
    let there = one_file::unpack(&one, |_| Ok(())).unwrap();
    assert!(there.ends_with("a-packed/a.orrastra"), "{there:?}");
    let text = fs::read_to_string(&there).unwrap();
    assert!(!text.contains("Someone"), "it says nothing about where it was made");
    let opened = open(&there).unwrap();
    assert_eq!(opened.unfilled(), 0);
    let read = |p: &Name| fs::read_to_string(outside::at_frame(p, 1.0)).ok();
    let mut all: Vec<_> = opened.outside().keys().map(read).collect();
    all.sort();
    assert_eq!(all, [None, Some("hit".into()), Some("oak".into()), Some("one".into())]);
    assert!(there.with_file_name("a.orrastra.bricks").join("chunks/1").is_file());

    // one that somebody broke, or made to write elsewhere, leaves nothing behind
    let bytes = fs::read(&one).unwrap();
    let mut evil = bytes.clone();
    for at in 0..evil.len() - 8 {
        if evil[at..].starts_with(b"/files/") {
            evil[at + 1..at + 6].copy_from_slice(b"../..");
        }
    }
    // or says it is smaller than what comes out
    let mut lies = bytes.clone();
    for at in 0..lies.len() - 46 {
        if lies[at..].starts_with(b"PK\x01\x02") {
            lies[at + 24..at + 28].copy_from_slice(&1u32.to_le_bytes());
        }
    }
    let short = bytes[..bytes.len() / 2].to_vec();
    for (name, bad) in [("short", short), ("evil", evil), ("lies", lies)] {
        let path = folder.path().join(format!("{name}.orrastra"));
        fs::write(&path, bad).unwrap();
        assert!(one_file::unpack(&path, |_| Ok(())).is_err());
        assert!(!folder.path().join(name).exists());
    }
    let left = fs::read_dir(folder.path()).unwrap().count();
    assert_eq!(left, 5, "the packed file, its folder and the three broken ones");
}

#[test]
fn links_of_the_old_app_are_linked_scenes() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("town.orrun");
    let text = r#"{"format": 69, "graph": {"nodes": {}}, "compose": {"sublayers": ["below.orrun"], "references": [
        {"name": "house", "asset": "parts/house.orrun", "payload": true, "loaded": false,
            "translate": [[0.0, [1.0, 2.0, 3.0]]], "scale": [[0.0, 2.0]]},
        {"name": "train", "asset": "train.orrun", "payload": false, "translate": [[0.0, [0, 0, 0]], [9.0, [9, 0, 0]]]}]}}"#;
    fs::write(&path, text).unwrap();
    let scene = open(&path).unwrap();
    let house = scene.objects().get("house").unwrap();
    let place = house.transform();
    assert_eq!((place.location, place.scale), ([1.0, 2.0, 3.0], [2.0; 3]));
    assert_eq!(house.unloaded(), Some(None));
    let node = scene.nodes().get(house.node().unwrap()).unwrap();
    let there = folder.path().join("parts").join("house.orrun");
    assert_eq!(node.setting("path"), Some(&there.to_str().unwrap().into()));
    let left = scene.top("compose").unwrap().write_short();
    assert!(left.contains("below.orrun") && left.contains("train") && !left.contains("house"));

    // what the old app saved by itself has all it links in it already
    fs::write(&path, text.replace(r#""compose": {"#, r#""compose": {"flat": true, "#)).unwrap();
    assert!(open(&path).unwrap().objects().is_empty());
}

/// A town of two streets with a house in both, a street in the town's folder and one elsewhere. The house has a picture.
#[test]
fn linked_scenes_come_along_with_all_they_use() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    for place in ["town", "library/pictures"] {
        fs::create_dir_all(at(place)).unwrap();
    }
    fs::write(at("library/pictures/brick.png"), "brick").unwrap();
    let write = |place: &str, names: &[(&str, &str, &str)]| {
        let mut scene = Scene::new();
        for (kind, setting, file) in names {
            let path = at(file).to_string_lossy().into_owned();
            let settings = [((*setting).into(), (*path).into())];
            let id = format!("{kind} {file}");
            scene.set_node(&id, Node::new(kind, settings.into_iter().collect(), [0.0; 2]));
        }
        big(&mut scene, place, format!("{place} ").repeat(20_000));
        save(&scene, &at(place), None).unwrap();
        open(&at(place)).unwrap()
    };
    let link = |to: &'static str| ("linked_scene", "path", to);
    write(
        "library/house.orrastra",
        &[("tex_image", "image", "library/pictures/brick.png")],
    );
    write("library/street.orrastra", &[link("library/house.orrastra")]);
    write("town/street.orrastra", &[link("library/house.orrastra")]);
    let streets = [link("library/street.orrastra"), link("town/street.orrastra")];
    let town = write("town/town.orrastra", &streets);

    // where a scene leads, by the links in it
    let read = |path: &Path| {
        let (mut all, mut next) = (vec![], vec![path.to_owned()]);
        while let Some(path) = next.pop() {
            let scene = open(&path).unwrap();
            assert_eq!(scene.unfilled(), 0, "its big data came along");
            for path in scene.outside().into_keys() {
                match path.ends_with(".orrastra") {
                    true => next.push(PathBuf::from(&*path)),
                    false => all.push(path),
                }
            }
        }
        all
    };
    let from = at("town/town.orrastra");
    let along = one_file::along(&town, Some(&from));
    let sure: Vec<_> = along.iter().filter(|a| a.is_sure()).map(|a| &a.path).collect();
    assert_eq!((along.len(), sure.len()), (4, 1), "{along:?}");
    let all: Vec<Name> = along.iter().map(|a| a.path.clone()).collect();

    let one = at("one.orrastra");
    let lost = one_file::pack(&town, Some(&from), &one, Some(&all), |_| Ok(())).unwrap();
    assert_eq!((lost.missing, lost.left), (vec![], vec![]));
    let house = fs::read(at("library/house.orrastra")).unwrap();
    fs::write(at("library/house.orrastra"), "{ damaged").unwrap();
    let lost = one_file::pack(&town, Some(&from), &at("less.orrastra"), Some(&all), |_| Ok(())).unwrap();
    assert!(lost.missing.len() == 1 && lost.missing[0].contains("house"), "{lost:?}");
    fs::write(at("library/house.orrastra"), house).unwrap();
    let (new, left) = one_file::collect(&town, &from, &all, |_| Ok(())).unwrap();
    assert_eq!((new.len(), left.len()), (3, 0));
    save(&town.with_paths(&new), &from, None).unwrap();
    fs::rename(at("library/street.orrastra"), at("library/moved")).unwrap();
    let pictures = read(&from);
    assert_eq!(pictures.len(), 2);
    let own = at("town").to_string_lossy().into_owned();
    assert_eq!(
        pictures.iter().filter(|p| p.starts_with(&*own)).count(),
        1,
        "the street that was there is as it was"
    );

    fs::remove_dir_all(at("library")).unwrap();
    fs::remove_dir_all(at("town")).unwrap();
    let there = one_file::unpack(&one, |_| Ok(())).unwrap();
    let pictures = read(&there);
    assert_eq!(pictures.len(), 2);
    assert!(pictures.iter().all(|p| fs::read_to_string(&**p).unwrap() == "brick"));
}

#[cfg(target_os = "linux")] // elsewhere they can't be in one folder to begin with
#[test]
fn files_that_differ_in_capitals_are_kept_apart_for_windows() {
    let folder = tempfile::tempdir().unwrap();
    let mut scene = Scene::new();
    for name in ["Oak.png", "oak.png"] {
        let path = folder.path().join(name);
        fs::write(&path, name).unwrap();
        let settings = [("image".into(), path.to_string_lossy().as_ref().into())];
        scene.set_node(name, Node::new("x", settings.into_iter().collect(), [0.0; 2]));
    }
    let one = folder.path().join("one.orrastra");
    one_file::pack(&scene, None, &one, Some(&ticked(&scene)), |_| Ok(())).unwrap();
    let (scene, _) = one_file::open_any(&one, |_| Ok(())).unwrap();
    let all: Vec<_> = scene.outside().into_keys().map(|p| p.to_lowercase()).collect();
    assert!(all.len() == 2 && all[0] != all[1], "{all:?}");
}

#[test]
fn a_piece_says_what_could_not_come_along() {
    let scene = r#"{"graph": {"nodes": {"a": {"type": "x"}, "b": {"type": "x"}}, "objects": {"a": {"node": "a"}, "b": {"node": "b"}}},
        "bricks": [{"name": "rock"}]}"#;
    let scene = Scene::read(scene).unwrap();
    let left = |objects: &[Name]| {
        let piece = scene.piece(objects, &[], &[]).write();
        Scene::read(&piece).unwrap().left_out()
    };
    assert_eq!(left(&["a".into(), "b".into()]), ["rock".into()]);
    assert!(left(&["a".into()]).is_empty());
}

#[test]
fn collected_files_lie_beside_the_scene() {
    let folder = tempfile::tempdir().unwrap();
    let (scene, _) = with_files(&folder.path().join("library"));
    let path = folder.path().join("film/a.orrastra");
    fs::create_dir_all(folder.path().join("film/files")).unwrap();
    fs::write(folder.path().join("film/files/oak.png"), "another oak").unwrap();
    let (new, left) = one_file::collect(&scene, &path, &[], |_| Ok(())).unwrap();
    assert_eq!((new.len(), left.len()), (0, 3), "nothing comes unless somebody says so");
    let (new, left) = one_file::collect(&scene, &path, &ticked(&scene), |_| Ok(())).unwrap();
    assert_eq!((new.len(), left.len()), (3, 0), "the lost one stays where it was");
    let scene = scene.with_paths(&new);
    let again = one_file::collect(&scene, &path, &ticked(&scene), |_| Ok(())).unwrap();
    assert_eq!((again.0.len(), again.1.len()), (0, 0));
    let mut looker = outside::Looker::default();
    let there = scene.outside().into_keys().filter_map(|p| looker.find(&p));
    let there: Vec<_> = there.map(|p| fs::read_to_string(p).unwrap()).collect();
    assert!(there.len() == 3 && there.contains(&"oak".to_owned()), "{there:?}");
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

/// Old scenes keep the view they were made with, also those that an earlier Orrastra already saved anew, and nothing said means Standard.
#[test]
fn an_old_scene_keeps_its_view() {
    let old = r#"{"format": {"name": "orrun-scene", "version": 69}, "render": {"view": "ACES 2.0", "options": {"look": "medium high contrast", "gamma": 1.1,
        "white_balance": true, "temperature": 4000.0}}, "graph": {"nodes": {}, "links": []}}"#;
    let mut scene = Scene::read(old).unwrap();
    for _ in 0..2 {
        let grade = scene.grade();
        assert_eq!((grade.view.name, grade.look.name), ("ACES 2.0", "Medium High Contrast"));
        assert_eq!(
            (grade.exposure, grade.gamma, grade.white),
            (0.0, 1.1, Some([4000.0, 10.0]))
        );
        scene = Scene::read(&scene.write()).unwrap();
    }
    scene.set_own_setting("view_transform", "Orrastra".into());
    assert_eq!(Scene::read(&scene.write()).unwrap().grade().view.name, "Orrastra");
    // a new one begins with our own view and says so; one of ours that says nothing is Standard, whatever of the old app's it still has
    assert_eq!(Scene::new().grade().view.name, "Orrastra");
    let ours = r#"{"format": {"name": "orrastra-scene", "version": 2}, "render": {"view": "AgX"}}"#;
    assert_eq!(Scene::read(ours).unwrap().grade(), Default::default());
    // the old app's own scenes name a view we lack: said as well
    let odd = r#"{"format": {"name": "orrun-scene", "version": 69}, "render": {"view": "Film"}}"#;
    assert_eq!(Scene::read(odd).unwrap().unknown_view().as_deref(), Some("Film"));
    // one that only a later Orrastra has: said, and not lost
    scene.set_own_setting("view_transform", "Orrastra 7".into());
    let again = Scene::read(&scene.write()).unwrap();
    assert_eq!(again.unknown_view().as_deref(), Some("Orrastra 7"));
    assert_eq!(again.grade().view.name, "Standard");
}

/// The old app put paint on a shape by a node at its end. Here the object has it, and what is below stays as it was.
#[test]
fn paint_of_the_old_app_goes_to_the_object() {
    let wires = r#"[{"from": "box", "out": "field", "to": "paint", "in": "field"}, {"from": "fill", "out": "layers", "to": "paint", "in": "layers"},
        {"from": "paint", "out": "field", "to": "both", "in": "a"}]"#;
    let scene = |object: &str, wires: &str| {
        let text = format!(
            r#"{{"format": {{"name": "orrun-scene", "version": 69}}, "graph": {{"nodes": {{"box": {{"type": "field_box"}},
            "fill": {{"type": "paint_fill"}}, "paint": {{"type": "field_paint"}}, "both": {{"type": "field_boolean"}}}},
            "links": {wires}, "objects": {{"A": {{"node": "{object}"}}}}}}}}"#
        );
        Scene::read(&text).unwrap()
    };
    let alone = format!("{}]", wires.rsplit_once(",\n").unwrap().0);
    let of = |scene: &Scene| {
        let (_, object) = scene.objects().iter().next().unwrap();
        [object.node(), object.paint()].map(|n| n.map(|n| n.to_string()))
    };
    let painted = scene("paint", &alone);
    assert_eq!(of(&painted), [Some("box".into()), Some("fill".into())]);
    assert!(painted.nodes().get("paint").is_none());
    let within = scene("both", wires);
    assert_eq!(of(&within), [Some("both".into()), None]);
    assert!(within.nodes().get("paint").is_some());
}
