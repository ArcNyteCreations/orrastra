// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenes used as one object in another.

mod works;

use std::path::Path;
use std::time::{Duration, Instant};

use orrastra_geometry::Domain;
use orrastra_nodes::{Results, Time, Wrong};
use orrastra_scene::{Frames, How, Node, Object, Scene, Value, Wire, save};

use works::{Works, geometry, node, want};

fn stands(scene: &mut Scene, id: &str, made_by: &str, at: [f64; 3]) {
    let mut object = Object::new(id, Some(made_by));
    object.set("location", at.into());
    scene.set_object(id, object);
}

fn links(scene: &mut Scene, id: &str, path: &Path) {
    node(scene, id, "linked_scene", [("path", path.to_str().unwrap().into())]);
}

/// A house of a box and a grid, and something that a render doesn't show.
fn house(wide: f64) -> Scene {
    let mut scene = Scene::new();
    node(&mut scene, "walls", "field_box", [("size", [wide, 2.0, 2.0].into())]);
    node(&mut scene, "floor", "grid", [("size", [1.0, 1.0, 0.0].into())]);
    stands(&mut scene, "walls", "walls", [0.0, 0.0, 1.0]);
    stands(&mut scene, "floor", "floor", [10.0, 0.0, 0.0]);
    stands(&mut scene, "helper", "walls", [100.0, 0.0, 0.0]);
    let mut helper = (**scene.objects().get("helper").unwrap()).clone();
    helper.set("render", false.into());
    scene.set_object("helper", helper);
    scene
}

fn write(scene: &Scene, path: &Path) {
    save(scene, path, How::default()).unwrap();
}

fn wide(works: &Works, results: &Results, node: &str) -> f32 {
    let [low, high] = geometry(results, node).bounds(&works.bench()).unwrap().unwrap();
    high[0] - low[0]
}

#[test]
fn a_scene_stands_in_another_and_follows_its_file() {
    let folder = tempfile::tempdir().unwrap();
    let (house_file, street_file) = (
        folder.path().join("house.orrastra"),
        folder.path().join("street.orrastra"),
    );
    write(&house(2.0), &house_file);
    let mut street = Scene::new();
    links(&mut street, "house", &house_file);
    stands(&mut street, "left", "house", [0.0; 3]);
    stands(&mut street, "right", "house", [20.0, 0.0, 0.0]);
    write(&street, &street_file);
    let mut town = Scene::new();
    links(&mut town, "street", &street_file);

    let works = Works::new(4, 1 << 30, &[]);
    let results = works.work(&town, ["street"]);
    let made = geometry(&results, "street");
    assert_eq!(
        (made.points.many(), made.things.len()),
        (2, 1),
        "two copies of one house"
    );
    assert_eq!(made.things[0].points.many(), 2, "the box and the grid, not the helper");
    let names = made.points.get("name").unwrap().all_texts().unwrap();
    assert_eq!(names.iter().map(|n| &**n).collect::<Vec<_>>(), ["left", "right"]);
    // from the left wall at -1 to the grid's end at 10.5, once more 20 further
    assert!((wide(&works, &results, "street") - 31.5).abs() < 0.01);
    let ids = made.points.ids.all(2).unwrap();

    write(&house(6.0), &house_file);
    let began = Instant::now();
    let results = loop {
        let results = works.wait();
        if (wide(&works, &results, "street") - 33.5).abs() < 0.01 {
            break results;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "it never saw the other house"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    let made = geometry(&results, "street");
    assert_eq!(
        made.points.ids.all(2).unwrap(),
        ids,
        "a copy goes by the same number still"
    );
    assert!(made.rows(Domain::Point).many() == 2);
}

#[test]
fn a_circle_of_links_is_refused_and_what_is_gone_stands_as_a_box() {
    let folder = tempfile::tempdir().unwrap();
    let [one, two, lone] = ["one", "two", "lone"].map(|name| folder.path().join(format!("{name}.orrastra")));
    for (file, other) in [(&one, &two), (&two, &one)] {
        let mut scene = house(2.0);
        links(&mut scene, "other", other);
        stands(&mut scene, "other", "other", [0.0; 3]);
        write(&scene, file);
    }
    let mut scene = house(2.0);
    links(&mut scene, "gone", &folder.path().join("gone.orrastra"));
    stands(&mut scene, "gone", "gone", [0.0; 3]);
    write(&scene, &lone);

    let mut town = Scene::new();
    links(&mut town, "circle", &one);
    links(&mut town, "lone", &lone);
    let works = Works::new(4, 1 << 30, &[]);
    let results = works.work(&town, ["circle", "lone"]);
    let Some(Wrong::Failed(why)) = &results.all[&want("circle")].wrong else {
        panic!("it is not refused");
    };
    assert!(why.contains("circle"), "{why}");
    let made = geometry(&results, "lone");
    assert_eq!(made.points.many(), 3, "the box of what is gone too");
    assert!(made.things.iter().any(|thing| thing.whole.get("lost").is_some()));

    // mended in the file that the town doesn't name itself
    write(&house(3.0), &two);
    let ends = Instant::now() + Duration::from_secs(20);
    while works.wait().all[&want("circle")].wrong.is_some() {
        assert!(Instant::now() < ends, "nobody saw that the circle is gone");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn what_moves_in_a_linked_scene_moves_here_and_the_rest_is_worked_out_once() {
    let folder = tempfile::tempdir().unwrap();
    let [still, moving] = ["still", "moving"].map(|name| folder.path().join(format!("{name}.orrastra")));
    write(&house(2.0), &still);
    let mut scene = house(2.0);
    let mut walls = (**scene.objects().get("walls").unwrap()).clone();
    walls.set(
        "expr",
        Value::Map([("location.x".into(), "F".into())].into_iter().collect()),
    );
    scene.set_object("walls", walls);
    write(&scene, &moving);
    let mut town = Scene::new();
    links(&mut town, "still", &still);
    links(&mut town, "moving", &moving);
    let works = Works::new(4, 1 << 30, &[]);
    let at = |frame: f64| {
        let time = Time {
            frame,
            ..Time::first(&town)
        };
        works.ask_at(
            &town,
            time,
            vec![want("still"), want("moving")],
            orrastra_jobs::Urgency::View,
        )
    };
    let (first, later) = (at(1.0), at(50.0));
    assert!(std::sync::Arc::ptr_eq(
        &geometry(&first, "still"),
        &geometry(&later, "still")
    ));
    assert!((wide(&works, &first, "moving") - 10.5).abs() < 0.01);
    assert!((wide(&works, &later, "moving") - 41.5).abs() < 0.01);
}

/// What looks through a camera there sees through its own. The scene around it neither cuts to it nor moves with it.
#[test]
fn a_camera_in_a_linked_scene_stays_there() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("shots.orrastra");
    let mut scene = house(2.0);
    let shake = [("amount".into(), 1.0.into())];
    scene.set_node(
        "shake",
        Node::new("camera_shake", shake.into_iter().collect(), [0.0; 2]),
    );
    for id in ["wide", "close"] {
        scene.set_node(id, Node::new("camera_output", Default::default(), [0.0; 2]));
        scene.add_wire(Wire::new("shake", "camera", id, "camera"));
        stands(&mut scene, id, id, [0.0; 3]);
    }
    let cut = |frame: i64, to: &str| {
        let marker = [("frame".into(), frame.into()), ("camera".into(), to.into())];
        Value::Map(marker.into_iter().collect())
    };
    scene.set_top("markers", Value::List(vec![cut(1, "wide"), cut(20, "close")].into()));
    let render = [("active_camera".into(), "wide".into())];
    scene.set_top("render", Value::Map(render.into_iter().collect()));
    write(&scene, &file);
    assert_eq!(orrastra_nodes::camera::cuts(&scene), [20.0]);

    let mut town = Scene::new();
    links(&mut town, "shots", &file);
    let works = Works::new(4, 1 << 30, &[]);
    let results = works.work(&town, ["shots"]);
    assert_eq!(geometry(&results, "shots").points.many(), 2, "the walls and the floor");
    assert_eq!(results.all[&want("shots")].frames, Frames::ALL, "it stands still");
    assert!(orrastra_nodes::camera::cuts(&town).is_empty());
}
