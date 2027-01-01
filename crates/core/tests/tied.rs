// SPDX-License-Identifier: GPL-3.0-or-later
//! Cutting and joining with objects that stay objects, and what becomes of that when one is moved, copied, deleted or taken to
//! another scene.

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Args, Desk, Edit, State, change, command};
use orrastra_field::{Shape, Standing, Twin};
use orrastra_nodes::{Anchor, Data, Time, places};
use orrastra_scene::{Name, Scene, V3, Value};
use works::{Works, want};

fn go<const N: usize>(edit: &mut Edit, id: &str, given: [(&str, Value); N]) {
    let given: Args = given.into_iter().map(|(n, v)| (n.into(), v)).collect();
    *edit = Edit::new(edit.state.clone()); // as the desk does it: one for each command
    change(edit, id, &command(id).unwrap().ready(&given)).unwrap_or_else(|e| panic!("{id}: {e:#}"));
}

fn refused<const N: usize>(edit: &Edit, id: &str, given: [(&str, Value); N]) -> String {
    let given: Args = given.into_iter().map(|(n, v)| (n.into(), v)).collect();
    let changed = change(
        &mut Edit::new(edit.state.clone()),
        id,
        &command(id).unwrap().ready(&given),
    );
    format!("{:#}", changed.expect_err("this can't be done"))
}

fn id(scene: &Scene, label: &str) -> Name {
    let found = scene.called(label).next();
    found.unwrap_or_else(|| panic!("no {label}")).clone()
}

/// The solid of an object, in its own space.
fn solid(scene: &Scene, label: &str) -> Arc<Shape> {
    let (works, id) = (Works::new(2, 1 << 28, &[]), id(scene, label));
    let node = scene.objects().get(&id).unwrap().node().unwrap();
    let results = works.work(scene, [&**node]);
    assert!(results.wrong.is_empty(), "{:?}", results.wrong);
    let data = results.all[&want(node)].data.clone().unwrap();
    let Data::Field(shape) = &data[0] else {
        panic!("no solid")
    };
    shape.clone()
}

/// Whether an object is there at a place of the world.
fn is_there(scene: &Scene, label: &str, p: V3) -> bool {
    let world = places(scene, Time::first(scene)).world(&id(scene, label)).unwrap();
    orrastra_field::Gauge::new(&solid(scene, label))
        .probe()
        .value(world.back().unwrap().point(p))
        < 0.0
}

/// A part of 2 m in the middle, and a ball of 1 m across, and of half as much by its scale, on its top.
fn scene() -> Edit {
    let mut edit = Edit::new(State::default());
    go(
        &mut edit,
        "add_cube",
        [("size", [2.0; 3].into()), ("location", [0.0; 3].into())],
    );
    go(&mut edit, "rename", [("label", "Part".into())]);
    go(
        &mut edit,
        "set_object_param",
        [
            ("object", "Part".into()),
            ("param", "location".into()),
            ("value", [0.0; 3].into()),
        ],
    );
    go(&mut edit, "add_sphere", [("size", [1.0; 3].into())]);
    go(&mut edit, "rename", [("label", "Ball".into())]);
    put(&mut edit, "Ball", [0.0, 0.0, 1.0]);
    edit
}

fn put(edit: &mut Edit, label: &str, at: V3) {
    go(
        edit,
        "set_object_param",
        [
            ("object", label.into()),
            ("param", "location".into()),
            ("value", at.into()),
        ],
    );
}

fn pick(edit: &mut Edit, all: &str) {
    go(edit, "select", [("objects", all.into())]);
}

const TOP: V3 = [0.0, 0.0, 0.9];

#[test]
fn a_cutter_stays_an_object_and_its_cut_follows() {
    let mut edit = scene();
    pick(&mut edit, "Ball,Part");
    go(&mut edit, "slice_with", []);
    let scene = &edit.state.scene;
    assert_eq!(scene.objects().len(), 3, "the part, the cutter and what was cut out");
    assert!(!is_there(scene, "Part", TOP) && is_there(scene, "Part Piece", TOP));
    assert!(is_there(scene, "Part", [0.6, 0.0, 0.9]) && !is_there(scene, "Part Piece", [0.6, 0.0, 0.9]));
    let ball = scene.objects().get(&id(scene, "Ball")).unwrap();
    assert!(ball.setting("shown_as") == Some(&"BOUNDS".into()) && !ball.is("render"));
    assert_eq!(edit.state.active, Some(id(scene, "Ball")), "the hand can go on with it");

    put(&mut edit, "Ball", [0.7, 0.0, 1.0]);
    let scene = &edit.state.scene;
    assert!(is_there(scene, "Part", TOP) && !is_there(scene, "Part", [0.6, 0.0, 0.9]));
    assert!(is_there(scene, "Part Piece", [0.6, 0.0, 0.9]));

    // a piece that was put aside keeps its shape when the part goes, and so does one that is told to
    put(&mut edit, "Part Piece", [5.0, 0.0, 0.0]);
    let mut other = Edit::new(edit.state.clone());
    go(&mut edit, "delete", [("objects", "Part".into())]);
    go(&mut other, "untie", [("objects", "Part Piece".into())]);
    put(&mut other, "Ball", [0.0, 0.0, 9.0]);
    for edit in [&edit, &other] {
        let scene = &edit.state.scene;
        assert!(is_there(scene, "Part Piece", [5.6, 0.0, 0.9]) && !is_there(scene, "Part Piece", [5.0, 0.0, 0.9]));
    }
}

#[test]
fn what_cuts_what_is_turned_around() {
    let mut edit = scene();
    pick(&mut edit, "Ball,Part");
    go(&mut edit, "cut_with", []);
    pick(&mut edit, "Part");
    go(&mut edit, "swap_cutter", []);
    let scene = &edit.state.scene;
    assert!(is_there(scene, "Part", TOP) && !is_there(scene, "Ball", TOP) && is_there(scene, "Ball", [0.0, 0.0, 1.1]));
    let shown = |label: &str| {
        scene
            .objects()
            .get(&id(scene, label))
            .unwrap()
            .setting("shown_as")
            .cloned()
    };
    assert_eq!(
        [shown("Part"), shown("Ball")],
        [Some("BOUNDS".into()), Some("SOLID".into())]
    );
    // one that is cut with another can't cut that one
    pick(&mut edit, "Ball,Part");
    let why = refused(&edit, "cut_with", []);
    assert!(why.contains("circle"), "{why}");
    go(&mut edit, "duplicate_linked", [("objects", "Part".into())]);
    let why = refused(&edit, "cut_with", [("objects", "Part,Part.001".into())]);
    assert!(why.contains("share one shape"), "{why}");
}

#[test]
fn a_collection_cuts_with_all_that_is_put_into_it() {
    let mut edit = scene();
    go(&mut edit, "group", [("objects", "Ball".into())]);
    let set = edit.state.scene.collections().iter().next().unwrap().0.clone();
    go(
        &mut edit,
        "cut_with",
        [("objects", "Part".into()), ("collection", Value::Text(set.clone()))],
    );
    assert!(!is_there(&edit.state.scene, "Part", TOP));
    go(&mut edit, "add_sphere", [("size", [1.0; 3].into())]);
    put(&mut edit, "Sphere", [0.0, 0.0, -1.0]);
    assert!(is_there(&edit.state.scene, "Part", [0.0, 0.0, -0.9]));
    go(
        &mut edit,
        "move_to_collection",
        [("objects", "Sphere".into()), ("collection", Value::Text(set.clone()))],
    );
    assert!(!is_there(&edit.state.scene, "Part", [0.0, 0.0, -0.9]));
    go(&mut edit, "delete_collection", [("collections", Value::Text(set))]);
    assert!(!is_there(&edit.state.scene, "Part", [0.0, 0.0, -0.9]) && !is_there(&edit.state.scene, "Part", TOP));
}

/// A copy has the holes of the original. Copied together with the cutter it goes its own way with that.
#[test]
fn copies_keep_their_holes() {
    let mut edit = scene();
    pick(&mut edit, "Ball,Part");
    go(&mut edit, "cut_with", []);
    go(&mut edit, "duplicate", [("objects", "Part".into())]);
    put(&mut edit, "Part.001", [4.0, 0.0, 0.0]);
    assert!(!is_there(&edit.state.scene, "Part.001", [4.0, 0.0, 0.9]));
    go(&mut edit, "delete", [("objects", "Part".into())]);
    assert!(!is_there(&edit.state.scene, "Part.001", [4.0, 0.0, 0.9]));

    let mut edit = scene();
    pick(&mut edit, "Ball,Part");
    go(&mut edit, "cut_with", []);
    go(&mut edit, "duplicate", [("objects", "Part,Ball".into())]);
    put(&mut edit, "Ball", [0.0, 0.0, 9.0]);
    let scene = &edit.state.scene;
    assert!(is_there(scene, "Part", TOP) && !is_there(scene, "Part.001", TOP));
    put(&mut edit, "Ball.001", [0.0, 0.0, 9.0]);
    assert!(is_there(&edit.state.scene, "Part.001", TOP));
    // a cutter that is deleted leaves the part whole
    put(&mut edit, "Ball", [0.0, 0.0, 1.0]);
    go(&mut edit, "delete", [("objects", "Ball".into())]);
    assert!(is_there(&edit.state.scene, "Part", TOP));
}

fn until(mut done: impl FnMut() -> bool) {
    let since = Instant::now();
    while !done() {
        assert!(since.elapsed() < Duration::from_secs(60), "it never came");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// To another scene a part goes with its cutters, also those of a collection.
#[test]
fn cutters_come_along_to_another_scene() {
    let desk = Desk::open(|| {});
    let code = r#"
app.add_cube(size=[2, 2, 2], location=[0, 0, 0])
app.set_object_param(object="Cube", param="location", value=[0, 0, 0])
app.add_sphere(size=[1, 1, 1])
app.set_object_param(object="Sphere", param="location", value=[0, 0, 1])
app.add_sphere(size=[1, 1, 1])
app.set_object_param(object="Sphere.001", param="location", value=[0, 0, -1])
app.group(objects="Sphere,Sphere.001", label="Cutters")
app.cut_with(objects="Cube", collection="Cutters")
"#;
    desk.run("run_script", [("code", code.into()), ("name", "Test".into())]);
    until(|| desk.now().scene.objects().len() == 3 && desk.now().scene.nodes().len() == 5);
    desk.run("copy", [("objects", "Cube".into())]);
    let mut copied = None;
    until(|| {
        copied = desk.take_copied();
        copied.is_some()
    });
    let mut edit = Edit::new(State::default());
    go(&mut edit, "paste", [("piece", copied.unwrap().piece.as_str().into())]);
    let scene = &edit.state.scene;
    assert_eq!(scene.objects().len(), 3);
    for at in [TOP, [0.0, 0.0, -0.9]] {
        assert!(!is_there(scene, "Cube", at), "{at:?}");
    }

    desk.run("cut_with", [("objects", "Sphere,Cube".into())]);
    desk.run("delete", [("objects", "Sphere".into())]);
    until(|| {
        desk.messages()
            .iter()
            .any(|m| m.text.contains("Cube: cut or joined with what is deleted"))
    });
}

/// What fills a hole later is cut as well, when the hole stays last.
#[test]
fn a_cut_that_stays_last_cuts_what_is_joined_on_later() {
    for (stays, join) in [(false, "join"), (true, "join"), (true, "join_with")] {
        let mut edit = scene();
        let hole = [
            ("objects", "Part".into()),
            ("location", [0.5, 0.0, 1.0].into()),
            ("size", [0.2, 0.2].into()),
            ("until", "through".into()),
            ("keep_last", stays.into()),
        ];
        go(&mut edit, "draw_cut", hole);
        let node = |edit: &Edit| {
            let scene = &edit.state.scene;
            scene.objects().get(&id(scene, "Part")).unwrap().node().unwrap().clone()
        };
        let cut = node(&edit);
        put(&mut edit, "Ball", [0.5, 0.0, 0.5]);
        pick(&mut edit, "Ball,Part");
        go(&mut edit, join, []);
        assert_eq!(is_there(&edit.state.scene, "Part", [0.5, 0.0, 0.5]), !stays, "{join}");
        assert_eq!(node(&edit) == cut, stays, "{join}");
    }
}

/// What lands in an empty scene when these are copied and pasted there.
fn taken(scene: &Scene, objects: &str) -> Scene {
    let desk = Desk::open(|| {});
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("from.orrun");
    std::fs::write(&path, scene.write()).unwrap();
    desk.begin_here(|d| d.open_now(&path).unwrap());
    until(|| desk.now().scene.objects().len() == scene.objects().len());
    desk.run("copy", [("objects", objects.into())]);
    let mut copied = None;
    until(|| {
        copied = desk.take_copied();
        copied.is_some()
    });
    let mut edit = Edit::new(State::default());
    go(&mut edit, "paste", [("piece", copied.unwrap().piece.as_str().into())]);
    edit.state.scene
}

/// What keeps all that lies in one of several keeps it also when these are taken apart.
#[test]
fn several_stay_as_one() {
    for (command, label, picked) in [
        ("keep_inside", "Part", false),
        ("keep_inside", "Part", true),
        ("slice_with", "Part Piece", false),
    ] {
        let mut edit = scene();
        put(&mut edit, "Ball", [0.6, 0.0, 1.0]);
        go(&mut edit, "duplicate", [("objects", "Ball".into())]);
        put(&mut edit, "Ball.001", [-0.6, 0.0, 1.0]);
        go(
            &mut edit,
            "group",
            [("objects", "Ball,Ball.001".into()), ("label", "Balls".into())],
        );
        if picked {
            pick(&mut edit, "Ball,Ball.001,Part");
            go(&mut edit, command, []);
        } else {
            let given = [("objects", "Part".into()), ("collection", "Balls".into())];
            go(&mut edit, command, given);
        }
        let holds = |scene: &Scene, how: &str| {
            let at = [[0.6, 0.0, 0.9], [-0.6, 0.0, 0.9], [0.9, 0.9, -0.9]].map(|p| is_there(scene, label, p));
            assert_eq!(at, [true, true, false], "{command} {how}");
        };
        holds(&edit.state.scene, "made");
        holds(&taken(&edit.state.scene, label), "taken to another scene");
        // one that goes leaves the other, whether they were made one from the start or when their collection went
        for apart in [false, true] {
            let mut edit = Edit::new(edit.state.clone());
            if apart && !picked {
                go(&mut edit, "delete_collection", [("collections", "Balls".into())]);
            }
            for (gone, left) in [
                ("Ball", [false, true, false]),
                ("Ball.001", [true, false, false]),
                ("Ball,Ball.001", [command == "keep_inside"; 3]),
            ] {
                if gone.contains(',') && command != "keep_inside" {
                    continue; // nothing is left of the slice
                }
                let mut then = Edit::new(edit.state.clone());
                go(&mut then, "delete", [("objects", gone.into())]);
                let scene = &then.state.scene;
                let at = [[0.6, 0.0, 0.9], [-0.6, 0.0, 0.9], [0.9, 0.9, -0.9]].map(|p| is_there(scene, label, p));
                assert_eq!(at, left, "{command}, {gone} deleted");
                // and what is made permanent then is whole
                go(&mut then, "untie", [("objects", label.into())]);
                let scene = &then.state.scene;
                let at = [[0.6, 0.0, 0.9], [-0.6, 0.0, 0.9], [0.9, 0.9, -0.9]].map(|p| is_there(scene, label, p));
                assert_eq!(at, left, "{command}, {gone} deleted, and then apart");
            }
        }
        for (id, what) in [
            ("untie", ("objects", label)),
            ("delete_collection", ("collections", "Balls")),
        ] {
            let mut then = Edit::new(edit.state.clone());
            go(&mut then, id, [(what.0, what.1.into())]);
            holds(&then.state.scene, id);
        }
    }
}

/// A copy and a slice see the cutter from where the first part stands, which may stay behind.
#[test]
fn a_copy_alone_keeps_its_hole_in_another_scene() {
    let mut edit = scene();
    pick(&mut edit, "Ball,Part");
    go(&mut edit, "slice_with", []);
    go(&mut edit, "duplicate", [("objects", "Part".into())]);
    for (label, hole) in [("Part", true), ("Part.001", true), ("Part Piece", false)] {
        let there = taken(&edit.state.scene, label);
        assert_eq!(is_there(&there, label, TOP), !hole, "{label}");
        assert_eq!(is_there(&there, label, [0.9, 0.9, 0.9]), hole, "{label}");
    }
}

/// The step that pulls a face knows it by the step that made it, which has another id in each copy.
#[test]
fn a_part_with_a_pulled_face_keeps_both_when_it_is_copied() {
    let mut edit = scene();
    let part = id(&edit.state.scene, "Part");
    let step = edit.state.scene.objects().get(&part).unwrap().node().unwrap().clone();
    let face = format!(
        r#"[{{"object": "{part}", "kind": "face", "of": [{{"shape": "{step}", "face": "+y"}}], "rest": [0, 1, 0], "at": [0, 1, 0]}}]"#
    );
    let face = ("parts", Value::read(&face).unwrap());
    go(&mut edit, "extrude", [face, ("distance", 0.5.into())]);
    pick(&mut edit, "Ball,Part");
    go(&mut edit, "slice_with", []);
    go(&mut edit, "duplicate", [("objects", "Part".into())]);
    for (label, hole) in [("Part", true), ("Part.001", true), ("Part Piece", false)] {
        let there = taken(&edit.state.scene, label);
        for scene in [&edit.state.scene, &there] {
            assert_eq!(is_there(scene, label, TOP), !hole, "{label}");
            assert_eq!(is_there(scene, label, [0.9, 1.4, 0.0]), hole, "{label}");
            assert!(!is_there(scene, label, [0.9, 1.6, 0.0]), "{label}");
        }
    }
    // and it goes on following: a cut made after that, and a pull after the cut
    put(&mut edit, "Ball", [0.0, 1.5, 0.0]);
    for label in ["Part", "Part.001"] {
        assert!(!is_there(&edit.state.scene, label, [0.0, 1.4, 0.0]), "{label}");
        assert!(is_there(&edit.state.scene, label, TOP), "{label}");
    }
}

/// Paint drawn on a part and into its hole stays on both, whatever becomes of the part, of its copies and of the cutter.
#[test]
fn paint_stays_in_the_hole() {
    const PLACES: [V3; 2] = [[0.9, 0.9, 1.0], [0.0, 0.0, 0.5]];
    let holds = |scene: &Scene, label: &str| {
        let twin = Twin::new(&solid(scene, label));
        let paint = scene.objects().get(&id(scene, label)).unwrap().paint().unwrap();
        let on = scene.nodes().get(paint).unwrap().setting("on").unwrap().clone();
        for (stroke, place) in on.map().unwrap().iter().zip(PLACES) {
            let on = Anchor::read(&stroke.1.list().unwrap()[0]).unwrap();
            let Standing::Here(now) = twin.stands(&on.handle, on.on, on.rest) else {
                panic!("{label}: the paint at {place:?} hangs on nothing: {on:?}")
            };
            let far = now.at.iter().zip(place).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            assert!(far < 1e-3, "{label}: {:?} instead of {place:?}", now.at);
        }
    };
    let painted = || {
        let mut edit = scene();
        pick(&mut edit, "Ball,Part");
        go(&mut edit, "cut_with", []);
        let twin = Twin::new(&solid(&edit.state.scene, "Part"));
        let on = PLACES.iter().enumerate().map(|(i, place)| {
            let Some(at) = twin.face_at(*place, 0.01) else {
                panic!("no face at {place:?}")
            };
            let anchor = Anchor {
                object: None,
                handle: at.handle,
                on: 0,
                rest: at.rest,
                at: at.at,
                axes: None,
                out: None,
            };
            (format!("s{i}").as_str().into(), Value::List([anchor.write()].into()))
        });
        let on = Value::Map(on.collect());
        go(&mut edit, "add_node", [("type", "paint_strokes".into())]);
        let layer = edit.state.nodes[0].clone();
        let set = [("node", (&*layer).into()), ("param", "on".into()), ("value", on)];
        go(&mut edit, "set_node_param", set);
        go(
            &mut edit,
            "show_paint",
            [("objects", "Part".into()), ("node", (&*layer).into())],
        );
        holds(&edit.state.scene, "Part");
        edit
    };
    // copied alone and with its cutter, here and into another scene
    for all in ["Part", "Part,Ball"] {
        let mut edit = painted();
        holds(&taken(&edit.state.scene, all), "Part");
        go(&mut edit, "duplicate", [("objects", all.into())]);
        holds(&edit.state.scene, "Part");
        holds(&edit.state.scene, "Part.001");
    }
    // taken apart: the hole is made by a copy of the ball now
    let mut edit = painted();
    go(&mut edit, "duplicate", [("objects", "Part".into())]);
    go(&mut edit, "untie", [("objects", "Part".into())]);
    put(&mut edit, "Ball", [0.0, 0.0, 9.0]);
    assert!(!is_there(&edit.state.scene, "Part", TOP));
    holds(&edit.state.scene, "Part");
}

/// Ids of the old app are plain words, and nothing but the setting says that they are ids.
#[test]
fn old_ids_are_renamed_with_the_rest() {
    let old = r#"{"format": {"name": "orrastra-scene", "version": 2}, "graph": {"nodes": {
        "box": {"type": "field_box", "params": {"size": [2, 2, 2]}},
        "round": {"type": "field_sphere", "params": {"radius": 0.5}}},
        "objects": {"part": {"node": "box", "label": "Part"},
        "ball": {"node": "round", "label": "Ball", "location": [0, 0, 1]}}}}"#;
    let mut edit = Edit::new(State {
        scene: Scene::read(old).unwrap(),
        ..State::default()
    });
    pick(&mut edit, "Ball,Part");
    go(&mut edit, "cut_with", []);
    assert!(!is_there(&edit.state.scene, "Part", TOP));
    assert!(!is_there(&taken(&edit.state.scene, "Part"), "Part", TOP));
}

/// Nothing is cut with itself, also not by way of a collection, and an asset can't take along what a step in it reads.
#[test]
fn what_can_not_be_is_refused() {
    let mut edit = scene();
    go(
        &mut edit,
        "group",
        [("objects", "Ball".into()), ("label", "Cutters".into())],
    );
    go(
        &mut edit,
        "cut_with",
        [("objects", "Part".into()), ("collection", "Cutters".into())],
    );
    go(&mut edit, "add_cube", []);
    go(&mut edit, "rename", [("label", "Other".into())]);
    // what is cut with the part can't cut it
    pick(&mut edit, "Part,Other");
    go(&mut edit, "cut_with", []);
    let given = [("objects", "Other".into()), ("collection", "Cutters".into())];
    assert!(refused(&edit, "move_to_collection", given).contains("circle"));

    let scene = &edit.state.scene;
    let node = scene.objects().get(&id(scene, "Part")).unwrap().node().unwrap();
    let steps: Vec<Name> = scene.steps(node, 9);
    go(
        &mut edit,
        "group_nodes",
        [("nodes", Value::List(steps.into_iter().map(Value::Text).collect()))],
    );
    assert!(refused(&edit, "create_asset", [("name", "Part".into())]).contains("Stop Following Cutters"));
}

/// A part skips itself in the collection it is cut with. A copy there would read the part, and the part the copy.
#[test]
fn a_part_in_its_own_collection_is_not_copied_into_a_circle() {
    let mut edit = scene();
    let given = [("objects", "Ball".into()), ("label", "All".into())];
    go(&mut edit, "group", given);
    let given = [("objects", "Part".into()), ("collection", "All".into())];
    go(&mut edit, "cut_with", given.clone());
    go(&mut edit, "move_to_collection", given);
    assert!(!is_there(&edit.state.scene, "Part", TOP));
    assert!(refused(&edit, "duplicate", [("objects", "Part".into())]).contains("circle"));

    // neither can a piece of it lie there, however it is cut off
    go(&mut edit, "add_sphere", [("size", [1.0; 3].into())]);
    go(&mut edit, "rename", [("label", "Second".into())]);
    put(&mut edit, "Second", [1.0, 0.0, 0.0]);
    pick(&mut edit, "Second,Part");
    assert!(refused(&edit, "slice_with", []).contains("circle"));
    let slice = [
        ("objects", "Part".into()),
        ("mode", "slice".into()),
        ("location", [0.7, 0.7, 1.0].into()),
        ("size", [0.2, 0.2].into()),
        ("depth", 0.25.into()),
    ];
    assert!(refused(&edit, "draw_cut", slice).contains("circle"));
    let list = |all: Vec<Value>| Value::List(all.into());
    let space = [0.9, 0.0, 0.0, 0.3, 3.0, 3.0, 0.0, 0.0, 0.0].map(Value::from);
    let pieces = list(vec![list(vec![list(vec![list(space.into())])])]);
    let part = list(vec![Value::Text(id(&edit.state.scene, "Part"))]);
    let given = [("objects", part), ("pieces", pieces)];
    assert!(refused(&edit, "separate_boxes", given).contains("circle"));
}

/// A piece that is seen from a part that goes, in a cut that is seen from another object that goes with it. Which of the two comes first is
/// chance, as ids are.
#[test]
fn two_that_go_at_once_leave_a_hole_where_it_was() {
    for _ in 0..12 {
        let mut edit = scene();
        pick(&mut edit, "Ball,Part");
        go(&mut edit, "slice_with", []);
        go(&mut edit, "add_cube", [("size", [3.0; 3].into())]);
        go(&mut edit, "rename", [("label", "Block".into())]);
        put(&mut edit, "Block", [0.0; 3]);
        go(&mut edit, "duplicate_linked", [("objects", "Block".into())]);
        go(&mut edit, "rename", [("label", "Other".into())]);
        put(&mut edit, "Other", [0.5, 0.0, 0.0]);
        pick(&mut edit, "Part Piece,Other");
        go(&mut edit, "cut_with", []);
        let holes = |scene: &Scene| {
            let all = (-14..=14).map(|i| is_there(scene, "Block", [0.1 * f64::from(i), 0.0, 0.9]));
            all.collect::<Vec<bool>>()
        };
        let was = holes(&edit.state.scene);
        assert!(was.contains(&false));
        go(&mut edit, "delete", [("objects", "Part,Other".into())]);
        assert_eq!(holes(&edit.state.scene), was);
    }
}

/// A face of a part, at a place.
fn face(edit: &Edit, label: &str, place: V3) -> Value {
    let found = Twin::new(&solid(&edit.state.scene, label))
        .face_at(place, 0.01)
        .unwrap();
    let anchor = Anchor {
        object: Some(id(&edit.state.scene, label)),
        handle: found.handle,
        on: 0,
        rest: found.rest,
        at: found.at,
        axes: None,
        out: None,
    };
    Value::List([anchor.write()].into())
}

/// An empty goes along with the part at this place, and stays there when the part is taken apart from what it is made with.
#[track_caller]
fn a_peg_stays(mut edit: Edit, place: V3) {
    go(&mut edit, "add_empty", []);
    go(&mut edit, "rename", [("label", "Peg".into())]);
    put(&mut edit, "Peg", place);
    let on = face(&edit, "Part", place);
    go(&mut edit, "follow_part", [("objects", "Peg".into()), ("parts", on)]);
    go(&mut edit, "untie", [("objects", "Part".into())]);
    let scene = &edit.state.scene;
    let now = places(scene, Time::first(scene)).frame(&id(scene, "Peg")).unwrap().at;
    assert!(
        now.iter().zip(place).all(|(a, b)| (a - b).abs() < 1e-6),
        "{now:?}, not {place:?}"
    );
}

/// A part and its piece come from one box. What goes along with a face of the part stays there when the part is cut with its piece and then
/// taken apart from it. And the part can't go along with the wall of its piece, which is seen from where the part stands.
#[test]
fn a_part_and_its_own_piece() {
    let mut sliced = scene();
    pick(&mut sliced, "Ball,Part");
    go(&mut sliced, "slice_with", []);
    const TOP: V3 = [-0.9, -0.9, 1.0];
    for how in ["cut_with", "join_with", "slice_with"] {
        let mut edit = Edit::new(sliced.state.clone());
        put(&mut edit, "Part Piece", [1.0, 1.0, 0.0]);
        pick(&mut edit, "Part Piece,Part");
        go(&mut edit, how, []);
        a_peg_stays(edit, TOP);
    }
    let wall = face(&sliced, "Part Piece", [0.0, 0.0, 0.5]);
    let why = refused(&sliced, "follow_part", [("objects", "Part".into()), ("parts", wall)]);
    assert!(why.contains("circle"), "{why}");
}

/// A box that has a scale cuts a part, and something stands on the wall of its hole, away from the middle of that.
#[test]
fn a_scaled_cutter_keeps_its_wall() {
    for (size, scale) in [(2.0, 0.5), (0.5, 2.0)] {
        for (how, z) in [("cut_with", 0.8), ("join_with", 1.3)] {
            let mut edit = scene();
            go(&mut edit, "add_cube", [("size", [size; 3].into())]);
            go(&mut edit, "rename", [("label", "Box".into())]);
            put(&mut edit, "Box", [0.0, 0.0, 1.0]);
            let scale = [
                ("object", "Box".into()),
                ("param", "scale".into()),
                ("value", [scale; 3].into()),
            ];
            go(&mut edit, "set_object_param", scale);
            pick(&mut edit, "Box,Part");
            go(&mut edit, how, []);
            a_peg_stays(edit, [0.5, 0.3, z]);
        }
    }
}
