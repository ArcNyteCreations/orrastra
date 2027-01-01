// SPDX-License-Identifier: GPL-3.0-or-later
//! Whatever hangs on a face (a bevel, paint, a joint, how much a bone moves it) finds it again after later changes.

mod works;

use std::collections::HashSet;

use orrastra_field::{Face, Gauge};
use orrastra_nodes::Data;
use orrastra_scene::{Scene, Value};

use works::{Works, node, want, wire};

const PLATE: &str = r#"[[0, 0, "a"], [4, 0, "b"], [4, 2, "c"], [0, 2, "d"]]"#;
/// With a point more, so every point has another number.
const CHANGED: &str = r#"[[-1, 1, "new"], [0, 0, "a"], [4, 0, "b"], [4, 2, "c"], [0, 2, "d"]]"#;

/// A row of plates with a bevel on one edge, joined with a mirrored block.
fn plates(points: &str, many: i64, more: bool) -> Scene {
    let mut scene = Scene::new();
    let bevel = r#"[{"part": "e", "convex": true, "nodes": {"e": {"kind": "edge", "radius": 0.2, "mode": "chamfer",
            "faces": [{"shape": "plate", "face": "sb"}, {"shape": "plate", "face": "+z"}]}}}]"#;
    let plate = [
        ("shape", "lasso".into()),
        ("points", points.into()),
        ("size", [1.0, 1.0, 1.0].into()),
        ("corner_radius", 0.0.into()),
    ];
    node(&mut scene, "plate", "field_outline", plate);
    node(&mut scene, "bevel", "field_edge_bevel", [("edits", bevel.into())]);
    let row = [("count", many.into()), ("step", [10.0, 0.0, 0.0].into())];
    node(&mut scene, "row", "field_array", row);
    let block = [("center", [3.0, 9.0, 0.0].into()), ("size", [1.0; 3].into())];
    node(&mut scene, "block", "field_box", block);
    node(&mut scene, "mirror", "field_mirror", [("axis", "x".into())]);
    node(
        &mut scene,
        "early",
        "field_sphere",
        [("center", [0.0, -9.0, 0.0].into())],
    );
    for (id, a, b) in [
        ("before", "early", "row"),
        ("all", if more { "before" } else { "row" }, "mirror"),
    ] {
        node(&mut scene, id, "field_boolean", []);
        wire(&mut scene, &format!("{a}.field"), &format!("{id}.a"));
        wire(&mut scene, &format!("{b}.field"), &format!("{id}.b"));
    }
    for (a, b) in [("plate", "bevel"), ("bevel", "row"), ("block", "mirror")] {
        wire(&mut scene, &format!("{a}.field"), &format!("{b}.field"));
    }
    scene
}

#[test]
fn a_face_keeps_its_name_when_other_things_change() {
    let works = Works::new(2, 1 << 30, &[]);
    let faces = |scene: &Scene| -> Vec<(f64, Face)> {
        let results = works.work(scene, ["all"]);
        let Data::Field(shape) = &results.all[&want("all")].data.as_ref().unwrap()[0] else {
            panic!("no shape")
        };
        let gauge = Gauge::new(shape);
        let mut probe = gauge.probe();
        let places = [
            [2.0, 0.0, 0.1],
            [4.0, 1.0, 0.1],
            [2.0, 1.0, 0.5],
            [12.0, 0.0, 0.1],
            [22.0, 0.0, 0.1],
            [3.5, 9.0, 0.1],
            [-3.5, 9.0, 0.1],
            [3.9, 1.0, 0.4], // on the bevel
        ];
        places.map(|p| (probe.distance(p), probe.face(p).unwrap())).into()
    };
    let (old, new) = (faces(&plates(PLATE, 3, false)), faces(&plates(CHANGED, 5, true)));
    for (far, face) in old.iter().chain(&new) {
        assert!(far.abs() < 1e-9, "{face:?} is {far} away");
    }
    assert_eq!(
        old.iter().map(|(_, f)| f).collect::<HashSet<_>>().len(),
        old.len(),
        "{old:?}"
    );
    for (i, (old, new)) in old.iter().zip(&new).enumerate() {
        assert_eq!(old.1, new.1, "place {i}");
    }
}

/// What a later build or a script wrote in another way costs one bevel, not the shape.
#[test]
fn an_edge_that_cannot_be_read_costs_only_its_own_bevel() {
    let mut scene = Scene::new();
    node(&mut scene, "box", "field_box", [("size", [2.0; 3].into())]);
    let edges = r#"[{"kind": "ring", "of": 3}, "?",
        {"kind": "edge", "of": [{"shape": "box", "face": "+x"}, {"shape": "box", "face": "+z"}]}]"#;
    let settings = [
        ("edges", Value::read(edges).unwrap()),
        ("size", 0.2.into()),
        ("style", "flat".into()),
    ];
    node(&mut scene, "bevel", "field_edge_bevel", settings);
    wire(&mut scene, "box.field", "bevel.field");
    let results = Works::new(2, 1 << 30, &[]).work(&scene, ["bevel"]);
    let Data::Field(shape) = &results.all[&want("bevel")].data.as_ref().unwrap()[0] else {
        panic!("no shape")
    };
    let gauge = Gauge::new(shape);
    let mut probe = gauge.probe();
    let [cut, whole] = [[0.9, 0.0, 0.9], [-1.0, 0.0, 1.0]].map(|p| probe.distance(p));
    assert!(cut.abs() < 1e-9 && whole.abs() < 1e-9, "{cut} {whole}");
}
