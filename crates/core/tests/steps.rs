// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps of a shape as a list: what is in it, and what moving, copying and deleting a step does to the rest.

use orrastra_core::{Args, Edit, State, Steps, change, command};
use orrastra_scene::{Name, Scene, Value};

fn args<const N: usize>(all: [(&str, Value); N]) -> Args {
    all.into_iter().map(|(n, v)| (n.into(), v)).collect()
}

/// A box with a rounded edge, a ball cut out, moved and turned, and a second box with one step.
fn scene() -> Edit {
    let node = |id: &str, kind: &str, params: &str| {
        format!(r#""{id}": {{"type": "{kind}", "version": 1, "label": "{id}", "params": {{{params}}}}}"#)
    };
    let link = |from, to, into| format!(r#"{{"from": "{from}", "out": "field", "to": "{to}", "in": "{into}"}}"#);
    let faces = r#""edges": [{"of": [{"shape": "plate", "face": "x+"}]}]"#;
    let nodes = [
        node("plate", "field_box", ""),
        node("round", "field_edge_bevel", faces),
        node("ball", "field_sphere", r#""radius": 0.7, "center": [1, 0, 0]"#),
        node("cut", "field_boolean", r#""mode": "subtract""#),
        node("turn", "field_transform", ""),
        node("lid", "field_box", ""),
        node("lift", "field_transform", ""),
    ];
    let links = [
        link("plate", "round", "field"),
        link("round", "cut", "a"),
        link("ball", "cut", "b"),
        link("cut", "turn", "field"),
        link("lid", "lift", "field"),
    ];
    let text = format!(
        r#"{{"format": "orrun", "version": 69, "graph": {{"nodes": {{{}}}, "links": [{}],
        "objects": {{"Part": {{"node": "turn"}}, "Cover": {{"node": "lift", "origin": [2, 0, 0]}}, "Sun": {{"type": "light"}}}}}}}}"#,
        nodes.join(","),
        links.join(",")
    );
    let mut edit = Edit::new(State {
        scene: Scene::read(&text).unwrap(),
        ..State::default()
    });
    edit.pick(vec!["Part".into()]);
    edit
}

fn go(edit: &mut Edit, id: &str, given: Args) {
    let given = command(id).unwrap().ready(&given);
    if let Err(e) = change(edit, id, &given) {
        panic!("{id}: {e:#}");
    }
}

/// On a copy, as the desk does it: what fails changes nothing.
fn refused(edit: &Edit, id: &str, given: Args) -> String {
    let given = command(id).unwrap().ready(&given);
    let changed = change(&mut Edit::new(edit.state.clone()), id, &given);
    format!("{:#}", changed.expect_err("this can't be done"))
}

/// The list as it reads, what goes into a step indented under it.
fn rows(edit: &Edit, object: &str) -> Vec<String> {
    let scene = &edit.state.scene;
    let last = scene.objects().get(object).unwrap().node().unwrap().clone();
    let one = |r: &orrastra_core::StepRow| format!("{}{}", "  ".repeat(r.depth), scene.title(&r.id));
    Steps::of(scene, &last).rows.iter().map(one).collect()
}

fn setting(edit: &Edit, id: &str, name: &str) -> Value {
    let node = edit.state.scene.nodes().get(id).unwrap();
    node.setting(name).cloned().unwrap_or(Value::Null)
}

#[test]
fn steps_read_first_to_last_and_move() {
    let mut edit = scene();
    assert_eq!(rows(&edit, "Part"), ["plate", "round", "cut", "  ball", "turn"]);
    let to = |nodes: &str, after: &str| args([("nodes", nodes.into()), ("after", after.into())]);
    go(&mut edit, "move_steps", to("turn", "round"));
    assert_eq!(rows(&edit, "Part"), ["plate", "round", "turn", "cut", "  ball"]);
    go(&mut edit, "move_steps", to("round,turn", "cut"));
    assert_eq!(rows(&edit, "Part"), ["plate", "cut", "  ball", "round", "turn"]);

    let why = refused(&edit, "move_steps", to("plate", "cut"));
    assert!(why.contains("stays the first"), "{why}");
    // a round on a face of a step can't come before that step
    let id = Value::Text("cut".into());
    let mut node = edit.node("round").unwrap();
    node.set(
        "edges",
        Value::read(r#"[{"of": [{"shape": "cut", "face": "x+"}]}]"#).unwrap(),
    );
    edit.put_node("round", node);
    let why = refused(
        &edit,
        "move_steps",
        args([("nodes", "round".into()), ("after", "plate".into())]),
    );
    assert_eq!(why, "round hangs on cut, so it has to come after it");
    let why = refused(&edit, "move_steps", args([("nodes", id), ("after", "turn".into())]));
    assert_eq!(why, "round hangs on cut, so it has to come after it");
}

#[test]
fn a_deleted_step_takes_only_its_own_along() {
    let mut edit = scene();
    // someone else goes on from the middle
    let mut other = edit.object("Cover").unwrap();
    other.set("node", "cut".into());
    edit.put_object("Cover", other);
    go(&mut edit, "delete_steps", args([("nodes", "cut,turn".into())]));
    assert_eq!(rows(&edit, "Part"), ["plate", "round"]);
    assert_eq!(rows(&edit, "Cover"), ["plate", "round"]);
    assert!(edit.state.scene.nodes().get("ball").is_none());
    // the first is what the others change
    let why = refused(&edit, "delete_steps", args([("nodes", "plate".into())]));
    assert!(why.contains("Delete the object instead"), "{why}");
}

#[test]
fn a_step_again_and_on_another_object() {
    let mut edit = scene();
    go(&mut edit, "duplicate_steps", args([("nodes", "cut".into())]));
    let all = rows(&edit, "Part");
    assert_eq!(all.len(), 7, "{all:?}");
    assert_eq!((&*all[2], &*all[6]), ("cut", "turn"));
    assert!(all[4].starts_with("cut") && all[5].starts_with("  ball"), "{all:?}");
    assert_eq!(edit.state.nodes.len(), 1);

    // the round goes on the same face there, the ball to the same place from the origin
    let to = args([
        ("nodes", "round,cut".into()),
        ("object", "Part".into()),
        ("objects", "Part,Cover,Sun".into()),
    ]);
    go(&mut edit, "copy_steps", to);
    let all = rows(&edit, "Cover");
    assert_eq!(all[..2], ["lid", "lift"]);
    assert_eq!(all.len(), 5, "{all:?}");
    let last = edit.state.scene.objects().get("Cover").unwrap().node().unwrap().clone();
    let steps = Steps::of(&edit.state.scene, &last);
    let ids: Vec<&Name> = steps.rows.iter().map(|r| &r.id).collect();
    let edges = setting(&edit, ids[2], "edges");
    assert!(
        edges.write_short().contains(r#""shape": "lid""#),
        "{}",
        edges.write_short()
    );
    assert_eq!(setting(&edit, ids[4], "center").numbers(), Some([3.0, 0.0, 0.0]));
    // nothing of the first one changed
    assert!(setting(&edit, "round", "edges") == setting(&scene(), "round", "edges"));
    let why = refused(
        &edit,
        "copy_steps",
        args([("nodes", "plate".into()), ("objects", "Cover".into())]),
    );
    assert!(why.contains("changes none"), "{why}");
}

/// What the old app's scenes hold has a place in the list, each step once.
#[test]
fn every_step_of_old_scenes_is_in_the_list() {
    for name in ["67.zip", "69.zip"] {
        let zip = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/old-app/scenes")
            .join(name);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(zip).unwrap()).unwrap();
        let mut met = 0;
        for i in 0..zip.len() {
            let Ok(text) = std::io::read_to_string(zip.by_index(i).unwrap()) else {
                continue;
            };
            let Ok(scene) = Scene::read(&text) else { continue };
            for (_, object) in scene.objects().iter() {
                let Some(last) = object.node().filter(|n| scene.nodes().get(n).is_some()) else {
                    continue;
                };
                let steps = Steps::of(&scene, last);
                let mut rows: Vec<&Name> = steps.rows.iter().map(|r| &r.id).collect();
                let (mut next, mut above) = (vec![last.clone()], std::collections::HashSet::new());
                while let Some(id) = next.pop() {
                    if scene.nodes().get(&id).is_some() && above.insert(id.clone()) {
                        next.extend(scene.wires_in(&id).filter(|w| !w.muted()).map(|w| w.from.clone()));
                    }
                }
                rows.sort();
                rows.dedup();
                assert_eq!((rows.len(), steps.rows.len()), (above.len(), above.len()));
                met += rows.len();
            }
        }
        assert!(met > 100, "{name}: only {met} steps");
    }
}
