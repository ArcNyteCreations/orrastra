// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps of a shape as a list: what is in it, and what moving, copying and deleting a step does to the rest.

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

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
    // a step and what goes into it, in any order
    for both in ["cut,ball", "ball,cut", "turn,ball,round,cut"] {
        let mut edit = scene();
        go(&mut edit, "delete_steps", args([("nodes", both.into())]));
        assert!(
            !rows(&edit, "Part")
                .iter()
                .any(|r| r.contains("cut") || r.contains("ball"))
        );
        assert!(edit.state.scene.nodes().get("ball").is_none());
    }
    let why = refused(&scene(), "delete_steps", args([("nodes", "ball,turn".into())]));
    assert!(why.contains("Delete the step it goes into"), "{why}");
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

/// A drill that was turned and sized unevenly stands behind a stretch, where its own center is measured in other lengths and ways.
#[test]
fn a_copied_hole_keeps_its_place_from_the_origin() {
    let mut edit = scene();
    let set = |edit: &mut Edit, id: &Name, name: &str, to: [f64; 3]| {
        let given = [
            ("object", Value::Text(id.clone())),
            ("param", name.into()),
            ("value", to.into()),
        ];
        go(edit, "set_object_param", args(given));
    };
    let new = |edit: &mut Edit, what: &str| {
        go(edit, what, args([]));
        edit.state.active.clone().unwrap()
    };
    let drill = new(&mut edit, "add_cylinder");
    set(&mut edit, &drill, "location", [0.3, 0.1, 0.2]);
    set(&mut edit, &drill, "rotation", [0.0, 0.0, 90.0]);
    set(&mut edit, &drill, "scale", [2.0, 1.0, 1.0]);
    let part = new(&mut edit, "add_cube");
    edit.pick(vec![drill, part.clone()]);
    go(&mut edit, "cut", args([]));
    let other = new(&mut edit, "add_cube");
    set(&mut edit, &other, "origin", [2.0, 0.5, 0.0]);
    let last = |edit: &Edit, id: &Name| edit.state.scene.objects().get(id).unwrap().node().unwrap().clone();
    let cut = last(&edit, &part);
    go(
        &mut edit,
        "copy_steps",
        args([
            ("nodes", Value::Text(cut.clone())),
            ("object", Value::Text(part)),
            ("objects", Value::Text(other.clone())),
        ]),
    );
    let scene = &edit.state.scene;
    let [was, is] = [cut, last(&edit, &other)].map(|cut| {
        let beside = scene.wires_in(&cut).find(|w| &*w.into == "b").unwrap();
        beside.from.to_string()
    });
    let works = works::Works::new(2, 1 << 28, &[]);
    let results = works.work(scene, [&*was, &*is]);
    let shape = |id: &str| match &results.all[&works::want(id)].data.as_ref().unwrap()[0] {
        orrastra_nodes::Data::Field(shape) => orrastra_field::Gauge::new(shape),
        _ => panic!("{id} is no shape"),
    };
    let (was, is) = (shape(&was), shape(&is));
    let (mut was, mut is) = (was.probe(), is.probe());
    for p in [[0.3, 0.1, 0.2], [0.3, 1.5, 0.2], [1.0, 0.0, 0.0], [-0.4, -0.7, 0.9]] {
        let (here, there) = (was.value(p), is.value([p[0] + 2.0, p[1] + 0.5, p[2]]));
        assert!((here - there).abs() < 1e-9, "{p:?}: {here} and {there}");
    }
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

/// Any node of a graph can become an object. One at the old app's Effect Output shows what came into that.
#[test]
fn a_node_becomes_an_object() {
    let mut edit = scene();
    let end = orrastra_scene::Node::new("effect_output", Default::default(), [0.0; 2]);
    edit.state.scene.set_node("end", end);
    let wire = orrastra_scene::Wire::new("ball", "field", "end", "geometry");
    edit.state.scene.add_wire(wire);
    go(
        &mut edit,
        "object_from_nodes",
        args([("nodes", Value::List(["round".into(), "end".into()].into()))]),
    );
    let made: Vec<_> = edit
        .state
        .picked
        .iter()
        .map(|id| {
            let object = edit.state.scene.objects().get(id).unwrap();
            (object.label().unwrap().to_string(), object.node().unwrap().to_string())
        })
        .collect();
    let pair = |label: &str, node: &str| (label.to_string(), node.to_string());
    assert_eq!(made, [pair("round", "round"), pair("ball", "ball")]);
}

/// A hole drawn on the floor of a pocket says that it is lost when the pocket goes, and hangs on another face when told.
#[test]
fn a_step_that_lost_its_face_says_so_and_is_attached_again() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_object", args([("type", "field_box".into())]));
    let object = edit.state.active.clone().unwrap();
    // the box is 1 m, and stands on the ground
    let face = |step: &str, side: &str, z: f64| {
        let text = format!(
            r#"[{{"object": "{object}", "kind": "face", "of": [{{"shape": "{step}", "face": "{side}"}}],
            "rest": [0, 0, {z}], "at": [0, 0, {z}], "out": [0, 0, 1]}}]"#
        );
        Value::read(&text).unwrap()
    };
    let cut = |edit: &mut Edit, z: f64, size: f64, on: Value| {
        let all = [
            ("location", [0.0, 0.0, z].into()),
            ("size", [size, size].into()),
            ("depth", 0.2.into()),
            ("on", on),
        ];
        go(edit, "draw_cut", args(all));
        edit.state.nodes.last().unwrap().clone()
    };
    let solid = edit.object(&object).unwrap().node().unwrap().clone();
    let pocket = cut(&mut edit, 1.0, 0.6, face(&solid, "+z", 0.5));
    let hole = cut(&mut edit, 0.8, 0.2, face(&pocket, "-z", -0.2));
    let lost = |edit: &Edit, step: &Name| {
        let time = orrastra_nodes::Time::first(&edit.state.scene);
        !orrastra_core::lost_parts(&edit.state.scene, step, time).is_empty()
    };
    assert!(!lost(&edit, &pocket) && !lost(&edit, &hole));

    go(
        &mut edit,
        "delete_steps",
        args([("nodes", Value::Text(pocket.clone()))]),
    );
    assert!(lost(&edit, &hole));
    let why = refused(
        &edit,
        "attach_step",
        args([("node", Value::Text(hole.clone())), ("on", face(&pocket, "-z", -0.2))]),
    );
    assert!(why.contains("Pick a face that is there"), "{why}");
    let to = args([("node", Value::Text(hole.clone())), ("on", face(&solid, "+z", 0.5))]);
    go(&mut edit, "attach_step", to);
    assert!(!lost(&edit, &hole));
    // up to the face it was given to, where it was across it
    assert_eq!(setting(&edit, &hole, "center"), Value::from([0.0, 0.0, 0.5]));

    // a hole from below that only lost what it goes up to stays where it is, and goes up to what is picked
    let pocket = cut(&mut edit, 1.0, 0.6, face(&solid, "+z", 0.5));
    let below = [
        ("location", [0.0, 0.0, 0.0].into()),
        ("rotation", [180.0, 0.0, 0.0].into()),
        ("size", [0.1, 0.1].into()),
        ("until", "face".into()),
        ("up_to", face(&pocket, "-z", -0.2)),
    ];
    go(&mut edit, "draw_cut", args(below));
    let below = edit.state.nodes.last().unwrap().clone();
    assert!(!lost(&edit, &below));
    go(&mut edit, "delete_steps", args([("nodes", Value::Text(pocket))]));
    assert!(lost(&edit, &below));
    let was = setting(&edit, &below, "center");
    let to = args([("node", Value::Text(below.clone())), ("on", face(&solid, "+z", 0.5))]);
    go(&mut edit, "attach_step", to);
    assert!(!lost(&edit, &below));
    assert_eq!(setting(&edit, &below, "center"), was);
}

/// What is still there is never called lost: a hole, a bevel and an extrude after the box they are on is made larger.
#[test]
fn a_face_that_is_still_there_is_not_lost() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_object", args([("type", "field_box".into())]));
    let object = edit.state.active.clone().unwrap();
    let solid = edit.object(&object).unwrap().node().unwrap().clone();
    let part = |kind: &str, sides: &[&str], rest: [f64; 3]| {
        let of: Vec<String> = sides
            .iter()
            .map(|s| format!(r#"{{"shape": "{solid}", "face": "{s}"}}"#))
            .collect();
        let text = format!(
            r#"[{{"object": "{object}", "kind": "{kind}", "of": [{}], "rest": {rest:?}, "at": {rest:?}}}]"#,
            of.join(",")
        );
        Value::read(&text).unwrap()
    };
    let mut made: Vec<Name> = vec![];
    let hole = [
        ("location", [0.2, 0.2, 1.0].into()),
        ("size", [0.1, 0.1].into()),
        ("on", part("face", &["+z"], [0.2, 0.2, 0.5])),
    ];
    for (id, all) in [
        ("draw_cut", args(hole)),
        (
            "bevel",
            args([("parts", part("edge", &["+x", "-y"], [0.5, -0.5, 0.0]))]),
        ),
        (
            "extrude",
            args([
                ("parts", part("face", &["-x"], [-0.5, 0.0, 0.0])),
                ("distance", 0.2.into()),
            ]),
        ),
    ] {
        go(&mut edit, id, all);
        made.push(edit.state.nodes.last().unwrap().clone());
    }
    let resize = [
        ("node", Value::Text(solid.clone())),
        ("param", "size".into()),
        ("value", [1.5, 1.5, 1.5].into()),
    ];
    go(&mut edit, "set_node_param", args(resize));
    let time = orrastra_nodes::Time::first(&edit.state.scene);
    for step in made {
        let gone = orrastra_core::lost_parts(&edit.state.scene, &step, time);
        assert!(gone.is_empty(), "{}: {gone:?}", edit.state.scene.title(&step));
    }
}
