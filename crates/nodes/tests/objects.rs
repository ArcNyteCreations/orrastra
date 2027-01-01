// SPDX-License-Identifier: GPL-3.0-or-later
//! Steps that read other objects: a part cut with them follows when they move or change, and goes on without one that is gone.

mod works;

use std::sync::Arc;

use orrastra_field::{Gauge, Shape};
use orrastra_jobs::Urgency;
use orrastra_nodes::{Data, Time, places};
use orrastra_scene::{Object, Scene, V3, Value};

use works::{Works, want, wire};

/// A part of 2 m, turned, sized and away from the middle, which is cut with a ball of 1 m across and all that is in a collection.
fn scene() -> Scene {
    let text = r#"{"format": {"name": "orrastra-scene", "version": 2}, "graph": {
        "nodes": {
            "box": {"type": "field_box", "params": {"size": [2, 2, 2]}},
            "ball": {"type": "field_sphere", "params": {"radius": 0.5}},
            "peg": {"type": "field_box", "params": {"size": [0.2, 0.2, 8]}},
            "others": {"type": "object_shape", "params": {"object": "cutter", "collection": "holes", "from": "part"}},
            "cut": {"type": "field_boolean", "params": {"mode": "subtract"}}},
        "collections": {"holes": {"label": "Holes"}, "more": {"label": "More", "parent": "holes"}},
        "objects": {
            "part": {"node": "cut", "location": [5, 1, 0], "rotation": [0, 0, 30], "scale": [0.5, 0.5, 0.5]},
            "holder": {"location": [0, 0, 0]},
            "cutter": {"node": "ball", "location": [5, 1, 0.5], "scale": [0.2, 0.2, 0.2]},
            "peg": {"node": "peg", "location": [5.3, 1, 0], "scale": [1, 0.5, 1], "view": false}}}}"#;
    let mut scene = Scene::read(text).unwrap();
    wire(&mut scene, "box.field", "cut.a");
    wire(&mut scene, "others.field", "cut.b");
    scene
}

fn change(scene: &mut Scene, id: &str, what: &[(&str, Value)]) {
    let mut object = Object::clone(scene.objects().get(id).unwrap());
    what.iter().for_each(|(name, value)| object.set(name, value.clone()));
    scene.set_object(id, object);
}

fn made(works: &Works, scene: &Scene, frame: f64) -> Arc<Shape> {
    let time = Time { frame, fps: 24.0 };
    let results = works.ask_at(scene, time, vec![want("cut")], Urgency::View);
    assert!(results.wrong.is_empty(), "{:?}", results.wrong);
    match results.all[&want("cut")].data.as_deref() {
        Some([Data::Field(shape), ..]) => shape.clone(),
        _ => panic!("no shape"),
    }
}

/// Whether the part is there at a place of the world.
fn is_there(works: &Works, scene: &Scene, frame: f64, p: V3) -> bool {
    let shape = made(works, scene, frame);
    let world = places(scene, Time { frame, fps: 24.0 }).world("part").unwrap();
    Gauge::new(&shape).probe().value(world.back().unwrap().point(p)) < 0.0
}

#[test]
fn a_part_is_cut_with_other_objects_where_they_stand() {
    let (works, mut scene) = (Works::new(4, 1 << 30, &[]), scene());
    let at = |scene: &Scene, p| is_there(&works, scene, 0.0, p);
    // the ball is 0.1 in the world, on the top of a part that goes from -0.5 to 0.5
    assert!(!at(&scene, [5.0, 1.0, 0.41]) && at(&scene, [5.0, 1.0, 0.39]));
    assert!(at(&scene, [5.3, 1.0, 0.0]), "nothing is in the collection yet");

    // it goes along with the object, and with what that hangs on
    change(&mut scene, "cutter", &[("location", [5.0, 1.0, 0.3].into())]);
    assert!(at(&scene, [5.0, 1.0, 0.41]) && !at(&scene, [5.0, 1.0, 0.25]));
    change(&mut scene, "cutter", &[("parent", "holder".into())]);
    change(&mut scene, "holder", &[("location", [0.2, 0.0, 0.0].into())]);
    assert!(at(&scene, [5.0, 1.0, 0.25]) && !at(&scene, [5.2, 1.0, 0.25]));
    // and with its steps
    let mut ball = (**scene.nodes().get("ball").unwrap()).clone();
    ball.set("radius", 1.0.into());
    scene.set_node("ball", ball);
    assert!(!at(&scene, [5.2, 1.0, 0.12]));

    // whatever is put into the collection, in one inside it, hidden and unevenly sized
    change(
        &mut scene,
        "peg",
        &[("collections", Value::List([Value::from("more")].into()))],
    );
    assert!(!at(&scene, [5.3 + 0.09, 1.0, -0.2]) && at(&scene, [5.3, 1.0 + 0.06, -0.2]));
    // the part itself in it cuts nothing away
    change(
        &mut scene,
        "part",
        &[("collections", Value::List([Value::from("holes")].into()))],
    );
    assert!(at(&scene, [4.8, 1.0, 0.0]));

    // what is gone cuts no more
    scene.remove_object("cutter");
    scene.remove_object("peg");
    assert!(at(&scene, [5.2, 1.0, 0.12]) && at(&scene, [5.3, 1.0, -0.2]));
}

#[test]
fn a_cutter_with_keys_cuts_elsewhere_at_each_frame() {
    let (works, scene) = (Works::new(4, 1 << 30, &[]), scene());
    let text = scene.write().replacen(
        "\"objects\"",
        r#""actions": {"goes": {"channels": {"location.z": [[0, 0.5], [10, 0.0]]}}}, "objects""#,
        1,
    );
    let mut scene = Scene::read(&text).unwrap();
    change(&mut scene, "holder", &[("action", "goes".into())]);
    change(
        &mut scene,
        "cutter",
        &[("parent", "holder".into()), ("location", [5.0, 1.0, 0.0].into())],
    );
    for (frame, [top, middle]) in [(0.0, [false, true]), (10.0, [true, false]), (0.0, [false, true])] {
        assert_eq!(is_there(&works, &scene, frame, [5.0, 1.0, 0.45]), top, "frame {frame}");
        assert_eq!(
            is_there(&works, &scene, frame, [5.0, 1.0, 0.0]),
            middle,
            "frame {frame}"
        );
    }
}

/// At the frame that was made before, it stands where it stood without keys.
#[test]
fn a_cutter_that_gets_keys_where_it_stands_cuts_elsewhere_later() {
    let (works, scene) = (Works::new(4, 1 << 30, &[]), scene());
    let text = scene.write().replacen(
        "\"objects\"",
        r#""actions": {"goes": {"channels": {"location.z": [[0, 0.5], [10, 0.0]]}}}, "objects""#,
        1,
    );
    let mut scene = Scene::read(&text).unwrap();
    let top = |scene: &Scene, frame| is_there(&works, scene, frame, [5.0, 1.0, 0.45]);
    assert!(!top(&scene, 0.0));
    change(&mut scene, "cutter", &[("action", "goes".into())]);
    assert_eq!([0.0, 10.0].map(|f| top(&scene, f)), [false, true]);
}

#[test]
fn two_parts_that_cut_each_other_say_so() {
    let (works, mut scene) = (Works::new(4, 1 << 30, &[]), scene());
    change(&mut scene, "cutter", &[("node", "cut".into())]);
    let results = works.work(&scene, ["cut"]);
    assert!(
        results.wrong.iter().any(|w| format!("{w:?}").contains("circle")),
        "{:?}",
        results.wrong
    );
}
