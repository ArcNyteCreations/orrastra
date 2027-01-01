// SPDX-License-Identifier: GPL-3.0-or-later
//! Cutting and joining with objects that stay objects, and what becomes of that when one is moved, copied, deleted or taken to
//! another scene.

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

use std::time::{Duration, Instant};

use orrastra_core::{Args, Desk, Edit, State, change, command};
use orrastra_nodes::{Data, Time, places};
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

/// Whether an object is there at a place of the world.
fn is_there(scene: &Scene, label: &str, p: V3) -> bool {
    let (works, id) = (Works::new(2, 1 << 28, &[]), id(scene, label));
    let node = scene.objects().get(&id).unwrap().node().unwrap();
    let results = works.work(scene, [&**node]);
    assert!(results.wrong.is_empty(), "{:?}", results.wrong);
    let data = results.all[&want(node)].data.clone().unwrap();
    let Data::Field(shape) = &data[0] else {
        panic!("no solid")
    };
    let world = places(scene, Time::first(scene)).world(&id).unwrap();
    orrastra_field::Gauge::new(shape)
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
