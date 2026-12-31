// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person changes on one copy by hand hangs on its id, so that has to stay whatever comes after.

mod works;

use std::collections::HashMap;

use orrastra_geometry::copies::Copy;
use orrastra_jobs::Urgency;
use orrastra_nodes::Time;
use orrastra_scene::{Scene, Value};
use works::{Works, geometry, node, want, wire};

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

/// Joined curves lie in several blocks, and what came out of Resample said they lay in one: the next node broke.
#[test]
fn joined_curves_can_be_resampled_and_sorted_out() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "a", "line", []);
    node(&mut scene, "b", "line", []);
    node(&mut scene, "both", "merge_geometry", []);
    node(&mut scene, "even", "curve_resample", []);
    let second = [("group", "1".into()), ("element", "face".into())];
    node(&mut scene, "one", "blast", second);
    wire(&mut scene, "a.geometry", "both.geometry");
    wire(&mut scene, "b.geometry", "both.geometry");
    wire(&mut scene, "both.geometry", "even.geometry");
    wire(&mut scene, "even.geometry", "one.geometry");
    let results = works.work(&scene, ["even", "one"]);
    assert_eq!(geometry(&results, "even").faces.many(), 2);
    assert_eq!(geometry(&results, "one").faces.many(), 1);
}

/// They used to become faces of their own there, in every frame.
#[test]
fn copies_stay_copies_when_they_move() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(
        &mut scene,
        "ground",
        "grid",
        [("rows", 4.into()), ("columns", 5.into())],
    );
    node(&mut scene, "rock", "box_mesh", [("size", [0.1, 0.2, 0.3].into())]);
    let turned = [("random_turn", 180.0.into()), ("scale", [1.0, 2.0, 0.5].into())];
    node(&mut scene, "rocks", "instance_on_points", turned);
    wire(&mut scene, "ground.geometry", "rocks.points");
    wire(&mut scene, "rock.geometry", "rocks.things");
    for name in ["moved", "moved after"] {
        let way = [("start", [1.0, 2.0, 3.0].into()), ("turn", [20.0, 30.0, 40.0].into())];
        node(&mut scene, name, "geometry_move", way);
    }
    for name in ["real", "real after"] {
        node(&mut scene, name, "instance_realize", []);
    }
    for (from, to) in [
        ("rocks", "moved"),
        ("moved", "real after"),
        ("rocks", "real"),
        ("real", "moved after"),
    ] {
        wire(&mut scene, &format!("{from}.geometry"), &format!("{to}.geometry"));
    }
    let time = Time { frame: 12.0, fps: 24.0 };
    let wants = ["moved", "real after", "moved after"].map(want).into();
    let results = works.ask_at(&scene, time, wants, Urgency::View);
    assert_eq!(geometry(&results, "moved").points.many(), 20);
    let places = |name| geometry(&results, name).points.get("P").unwrap().all::<f32>().unwrap();
    let (one, other) = (places("real after"), places("moved after"));
    assert_eq!(one.len(), other.len());
    assert!(one.iter().zip(&other).all(|(a, b)| (a - b).abs() < 1e-5));
}

/// Rows of rocks in a town of such rows: one rock is moved, one is gone, one is of glass, and nothing else becomes another.
#[test]
fn one_copy_of_a_copy_can_be_another() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "rock", "box_mesh", [("size", [0.1, 0.2, 0.3].into())]);
    for name in ["row", "town"] {
        let place = format!("{name} places");
        let size = if name == "row" { 9.0 } else { 90.0 };
        node(
            &mut scene,
            &place,
            "grid",
            [
                ("rows", 3.into()),
                ("columns", 4.into()),
                ("size", [size, size, 0.0].into()),
            ],
        );
        node(&mut scene, name, "instance_on_points", []);
        wire(&mut scene, &format!("{place}.geometry"), &format!("{name}.points"));
    }
    wire(&mut scene, "rock.geometry", "row.things");
    wire(&mut scene, "row.geometry", "town.things");
    type Change = (&'static str, &'static str, Vec<(&'static str, Value)>);
    let changes: [Change; 4] = [
        (
            "moved",
            "5/7",
            vec![
                ("move", [0.0, 0.0, 2.0].into()),
                ("rotate", [0.0, 0.0, 90.0].into()),
                ("scale", [1.0, 3.0, 1.0].into()),
            ],
        ),
        ("gone", "5/8", vec![("hide", true.into())]),
        ("glass", "6", vec![("material", "glass".into())]),
        ("nobody", "5/99", vec![("hide", true.into())]),
    ];
    let mut last = "town";
    for (name, copy, settings) in &changes {
        node(&mut scene, name, "change_copy", [("copy", (*copy).into())]);
        let mut all = (**scene.nodes().get(name).unwrap()).clone();
        settings.iter().for_each(|(id, value)| all.set(id, value.clone()));
        scene.set_node(name, all);
        wire(&mut scene, &format!("{last}.geometry"), &format!("{name}.geometry"));
        last = name;
    }
    let results = works.work(&scene, ["town", "nobody"]);
    let bench = works.bench();
    let real = |name| geometry(&results, name).real(&bench).unwrap();
    let (old, new) = (real("town"), real("nobody"));
    assert_eq!(old.points.many(), 12 * 12 * 8);
    assert_eq!(new.points.many(), (12 * 12 - 1) * 8, "one rock is gone");
    let glass = new.faces.get("material").unwrap().all_texts().unwrap();
    assert_eq!(glass.iter().filter(|name| &***name == "glass").count(), 12 * 6);
    let places = |of: &orrastra_geometry::Geometry| -> Vec<[f32; 3]> {
        let all = of.points.get("P").unwrap().all::<f32>().unwrap();
        all.as_chunks::<3>().0.to_vec()
    };
    let (old, new) = (places(&old), places(&new));
    let high: Vec<_> = new.iter().filter(|p| p[2] > 1.0).collect();
    assert_eq!(high.len(), 8);
    // three times as long, and that way lies along x now
    let wide = |k: usize| {
        let all = high.iter().map(|p| p[k]);
        all.clone().fold(f32::MIN, f32::max) - all.fold(f32::MAX, f32::min)
    };
    assert!((wide(0) - 0.6).abs() < 1e-4 && (wide(1) - 0.1).abs() < 1e-4);
    let others = |all: &[[f32; 3]]| {
        let mut all: Vec<[i32; 3]> = all
            .iter()
            .filter(|p| p[2] < 1.0)
            .map(|p| p.map(|x| (x * 1e3).round() as i32))
            .collect();
        all.sort_unstable();
        all
    };
    let (old, new) = (others(&old), others(&new));
    assert_eq!(new.len(), old.len() - 16);
    assert!(
        new.iter().all(|p| old.binary_search(p).is_ok()),
        "another copy moved too"
    );
}
