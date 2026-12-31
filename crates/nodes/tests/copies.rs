// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person changes on one copy by hand hangs on its id, so that has to stay whatever comes after.

mod works;

use std::collections::HashMap;

use orrastra_geometry::copies::Copy;
use orrastra_scene::{Scene, Value};
use works::{Works, geometry, node, wire};

#[test]
fn a_copy_is_known_by_its_id_whatever_happens_to_others() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "ground", "grid", []);
    node(&mut scene, "rock", "box_mesh", [("size", [0.1, 0.2, 0.3].into())]);
    for (scatter, copies, seed) in [("here", "rocks", 1), ("there", "more", 2)] {
        node(
            &mut scene,
            scatter,
            "scatter",
            [("count", 500.0.into()), ("seed", Value::Int(seed))],
        );
        node(
            &mut scene,
            copies,
            "instance_on_points",
            [("random_turn", 180.0.into())],
        );
        wire(&mut scene, "ground.geometry", &format!("{scatter}.geometry"));
        wire(&mut scene, &format!("{scatter}.geometry"), &format!("{copies}.points"));
        wire(&mut scene, "rock.geometry", &format!("{copies}.things"));
    }
    // some go, and the rest are put in another order
    node(&mut scene, "both", "merge_geometry", []);
    wire(&mut scene, "more.geometry", "both.geometry");
    wire(&mut scene, "rocks.geometry", "both.geometry");
    let gone = [("group", "0-900:3".into()), ("element", "point".into())];
    node(&mut scene, "fewer", "blast", gone);
    wire(&mut scene, "both.geometry", "fewer.geometry");
    node(&mut scene, "chance", "attribute_randomize", [("name", "by".into())]);
    wire(&mut scene, "fewer.geometry", "chance.geometry");
    node(&mut scene, "sorted", "shape_sort", [("on", "point".into())]);
    wire(&mut scene, "chance.geometry", "sorted.geometry");
    node(&mut scene, "by", "value_attribute", [("name", "by".into())]);
    wire(&mut scene, "by.number", "sorted.by");

    let results = works.work(&scene, ["both", "sorted"]);
    let copies = |name: &str| -> Vec<(i64, Copy)> {
        let made = geometry(&results, name);
        let ids = made.points.ids.all(made.points.many()).unwrap();
        ids.into_iter().zip(made.copies(&works.bench()).unwrap()).collect()
    };
    let (all, now) = (copies("both"), copies("sorted"));
    let known: HashMap<i64, Copy> = all.iter().copied().collect();
    assert_eq!(known.len(), 1000, "no two have the same id");
    assert_eq!(now.len(), 1000 - 301);
    assert_ne!(now[..300], all[..300], "they are in another order");
    for (id, copy) in &now {
        let before = known[id];
        assert_eq!((copy.place, copy.turn), (before.place, before.turn));
    }
}
