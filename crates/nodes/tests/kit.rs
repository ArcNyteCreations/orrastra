// SPDX-License-Identifier: GPL-3.0-or-later
//! Kit pieces sit right on flat faces and round walls.

mod works;

use orrastra_field::{Gauge, Shape};
use orrastra_nodes::Data;
use orrastra_scene::{Map, Node, Scene, Value};
use std::sync::Arc;

use works::{Works, node, want, wire};

/// A piece of two parts on a plate of 2 cm or a rod with a radius of 5 cm: a block of 4 x 2 cm that stands 1 cm out of the face, and a pocket of
/// 2 x 1 cm, 5 mm deep, whose top ends right on the face.
fn put(round: bool, settings: &str) -> Arc<Shape> {
    put_with(round, settings, "pocket.field")
}

fn put_with(round: bool, settings: &str, cuts: &str) -> Arc<Shape> {
    let mut scene = Scene::new();
    let on = if round {
        node(
            &mut scene,
            "part",
            "field_cylinder",
            [("radius", 0.05.into()), ("height", 0.4.into())],
        );
        r#"[{"kind": "face", "of": [{"shape": "part", "face": "wall"}], "rest": [0.05, 0, 0], "at": [0.05, 0, 0],
            "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]], "out": [1, 0, 0]}]"#
    } else {
        node(&mut scene, "part", "field_box", [("size", [0.2, 0.2, 0.02].into())]);
        r#"[{"kind": "face", "of": [{"shape": "part", "face": "+z"}], "rest": [0, 0, 0.01], "at": [0, 0, 0.01],
            "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]], "out": [0, 0, 1]}]"#
    };
    for (name, size, at) in [
        ("block", [0.04, 0.02, 0.01], [0.0, 0.0, 0.005]),
        ("pocket", [0.02, 0.01, 0.005], [0.06, 0.0, -0.0025]),
    ] {
        node(
            &mut scene,
            name,
            "field_box",
            [("size", size.into()), ("center", at.into())],
        );
    }
    let mut all: Map = Value::read(settings).unwrap().map().unwrap().clone();
    all.set("on", Value::read(on).unwrap());
    // on the rod X of the piece goes around, and Y along it
    all.set("center", if round { [0.05, 0.0, 0.0] } else { [0.0, 0.0, 0.01] }.into());
    all.set("rotation", if round { [90.0, 0.0, 90.0] } else { [0.0; 3] }.into());
    scene.set_node("put", Node::new("kit_piece", all, [0.0; 2]));
    wire(&mut scene, "part.field", "put.field");
    wire(&mut scene, "block.field", "put.joins");
    // 10 mm deep: 10 mm wide at the face, and 20 at its ground
    let cone = [
        ("bottom_radius", 0.01.into()),
        ("top_radius", 0.005.into()),
        ("height", 0.01.into()),
        ("center", [0.06, 0.0, -0.005].into()),
    ];
    node(&mut scene, "cone", "field_cone", cone);
    // a slot under a lip of 0.3 mm
    for (name, size, deep) in [
        ("neck", [0.004, 0.02, 0.001], 0.0005),
        ("slot", [0.012, 0.02, 0.0097], 0.00515),
    ] {
        let center = [0.06, 0.0, -deep];
        node(
            &mut scene,
            name,
            "field_box",
            [("size", size.into()), ("center", center.into())],
        );
    }
    node(&mut scene, "lip", "field_boolean", [("mode", "union".into())]);
    wire(&mut scene, "neck.field", "lip.a");
    wire(&mut scene, "slot.field", "lip.b");
    wire(&mut scene, cuts, "put.cuts");
    let results = Works::new(2, 1 << 30, &[]).work(&scene, ["put"]);
    let outcome = &results.all[&want("put")];
    assert!(outcome.wrong.is_none(), "{:?}", outcome.wrong);
    match &outcome.data.as_ref().unwrap()[0] {
        Data::Field(shape) => shape.clone(),
        _ => panic!("no shape"),
    }
}

/// Where the surface is, in millimeters over the face, seen from 3 cm over it at this place: how far around or along X, and along Y.
#[track_caller]
fn height(shape: &Arc<Shape>, round: bool, [x, y]: [f64; 2], want: f64) {
    let [x, y] = [x * 1e-3, y * 1e-3];
    let (from, way) = if round {
        let (sin, cos) = (x / 0.05).sin_cos();
        ([0.08 * cos, 0.08 * sin, y], [-cos, -sin, 0.0])
    } else {
        ([x, y, 0.04], [0.0, 0.0, -1.0])
    };
    let met = Gauge::new(shape).probe().crossings(from, way, 0.05, 1e-9);
    let met = 30.0 - met.first().unwrap() * 1e3;
    assert!((met - want).abs() < 2e-3, "{met}, not {want}, at {x} {y}");
}

/// No skin, gap or wall is inside of it where the piece meets the part.
fn is_one(shape: &Arc<Shape>, round: bool) {
    let gauge = Gauge::new(shape);
    for deep in -40..40 {
        let deep = f64::from(deep) * 1e-5;
        let (block, pocket) = if round {
            let (sin, cos) = 1.2f64.sin_cos();
            ([0.05 + deep, 0.0, 0.0], [(0.05 + deep) * cos, (0.05 + deep) * sin, 0.0])
        } else {
            ([0.0, 0.0, 0.01 + deep], [0.06, 0.0, 0.01 + deep])
        };
        let (block, pocket) = (gauge.probe().value(block), gauge.probe().value(pocket));
        assert!(block < 0.0 && pocket > 1e-4, "{block} {pocket} at {deep}");
    }
}

/// From the part up into what stands on it.
fn is_solid(shape: &Arc<Shape>, round: bool) {
    let gauge = Gauge::new(shape);
    for up in 0..15 {
        let up = f64::from(up) * 1e-3;
        let p = if round {
            [0.05 + up, 0.0, 0.0]
        } else {
            [0.0, 0.0, 0.01 + up]
        };
        assert!(gauge.probe().value(p) < 0.0, "a gap {up} over the face");
    }
}

#[test]
fn a_piece_sits_on_its_face_and_around_a_wall() {
    for round in [false, true] {
        let piece = put(round, "{}");
        height(&piece, round, [0.0, 0.0], 10.0);
        height(&piece, round, [19.9, 9.9], 10.0);
        height(&piece, round, [20.1, 0.0], 0.0);
        height(&piece, round, [0.0, 10.1], 0.0);
        height(&piece, round, [60.0, 0.0], -5.0);
        height(&piece, round, [50.1, 4.9], -5.0);
        height(&piece, round, [49.9, 0.0], 0.0);
        is_one(&piece, round);
    }
}

/// Dovetails and slots with a lip are as wide at the face as they were made.
#[test]
fn what_gets_wider_below_the_face_opens_as_it_was_made() {
    let cone = put_with(false, "{}", "cone.field");
    height(&cone, false, [64.95, 0.0], -10.0);
    height(&cone, false, [65.1, 0.0], 0.0);
    let slot = put_with(false, "{}", "lip.field");
    height(&slot, false, [61.9, 0.0], -10.0);
    height(&slot, false, [62.1, 0.0], 0.0);
    height(&slot, false, [65.0, 0.0], 0.0);
}

#[test]
fn it_can_be_turned_sized_mirrored_and_lifted() {
    for round in [false, true] {
        let turned = put(round, r#"{"turn": 180, "scale": 0.5}"#);
        height(&turned, round, [-30.0, 0.0], -2.5);
        height(&turned, round, [9.9, 4.9], 5.0);
        height(&turned, round, [10.1, 0.0], 0.0);
        let mirrored = put(round, r#"{"mirror": true, "lift": -0.004}"#);
        height(&mirrored, round, [-60.0, 0.0], -9.0);
        height(&mirrored, round, [60.0, 0.0], 0.0);
        height(&mirrored, round, [0.0, 0.0], 6.0);
        // the block now cuts as deep as it was high, and is sunk as well
        let cut = put(round, r#"{"mode": "cut", "lift": -0.002}"#);
        height(&cut, round, [0.0, 0.0], -12.0);
        // lifted it stands on a foot of its own outline
        let joined = put(round, r#"{"mode": "join", "lift": 0.006}"#);
        height(&joined, round, [60.0, 0.0], 0.0);
        height(&joined, round, [19.9, 0.0], 16.0);
        is_solid(&joined, round);
    }
}

#[test]
fn a_straight_piece_on_a_wall_leaves_no_gap() {
    let piece = put(true, r#"{"wrap": false}"#);
    let gauge = Gauge::new(&piece);
    // right under its edges, all the way down to the wall
    for y in [-0.0195, 0.0195] {
        for x in 0..40 {
            let p = [0.0455 + f64::from(x) * 1e-4, y, 0.0];
            assert!(gauge.probe().value(p) < 0.0, "a gap at {p:?}");
        }
    }
}
