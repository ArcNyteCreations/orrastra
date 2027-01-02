// SPDX-License-Identifier: GPL-3.0-or-later
//! Holes as wide as the standards say, and screws that sit in them.

mod works;

use orrastra_field::{Gauge, Shape};
use orrastra_nodes::Data;
use orrastra_scene::{Map, Node, Scene, Value};
use std::sync::Arc;

use works::{Works, node, want, wire};

const PLATE: f64 = 0.02;

/// On top of a plate of 20 x 20 x 2 cm.
fn put(settings: &str) -> Arc<Shape> {
    let mut scene = Scene::new();
    node(&mut scene, "plate", "field_box", [("size", [0.2, 0.2, PLATE].into())]);
    let on = r#"[{"kind": "face", "of": [{"shape": "plate", "face": "+z"}], "rest": [0, 0, 0.01], "at": [0, 0, 0.01],
        "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]]}]"#;
    let mut all: Map = Value::read(settings).unwrap().map().unwrap().clone();
    all.set("on", Value::read(on).unwrap());
    all.set("center", [0.0, 0.0, 0.01].into());
    scene.set_node("put", Node::new("hardware", all, [0.0; 2]));
    wire(&mut scene, "plate.field", "put.field");
    let results = Works::new(2, 1 << 30, &[]).work(&scene, ["put"]);
    let outcome = &results.all[&want("put")];
    assert!(outcome.wrong.is_none(), "{:?}", outcome.wrong);
    match &outcome.data.as_ref().unwrap()[0] {
        Data::Field(shape) => shape.clone(),
        _ => panic!("no shape"),
    }
}

/// How far along X from this place the next surface is, in millimeters. Heights are in millimeters from the face.
#[track_caller]
fn to_wall(shape: &Arc<Shape>, [x, height]: [f64; 2], want: f64) {
    let from = [x * 1e-3, 0.0, 0.01 + height * 1e-3];
    let met = Gauge::new(shape).probe().crossings(from, [1.0, 0.0, 0.0], 0.09, 1e-9);
    // in the material it says 0 first
    let met = met.iter().find(|far| **far > 0.0).map_or(f64::NAN, |far| x + far * 1e3);
    assert!(
        (met - want).abs() < 2e-3,
        "{met}, not {want}, {height} mm from the face"
    );
}

fn holds(shape: &Arc<Shape>, all: &[([f64; 3], bool)]) {
    let gauge = Gauge::new(shape);
    for (p, there) in all {
        let at = [p[0] * 1e-3, p[1] * 1e-3, 0.01 + p[2] * 1e-3];
        let v = gauge.probe().value(at);
        assert_eq!(v < 0.0, *there, "{v} at {p:?}");
    }
}

#[test]
fn a_hole_is_as_wide_as_the_standard_says() {
    for (settings, want) in [
        (r#"{"size": "M6"}"#, 3.3),
        (r#"{"size": "M6", "fit": "close"}"#, 3.2),
        (r#"{"size": "M6", "fit": "tapped"}"#, 2.5),
        (r#"{"size": "1/4"}"#, 0.2656 * 12.7),
        (r#"{"size": "own", "diameter": 0.02}"#, 11.0),
    ] {
        let hole = put(settings);
        to_wall(&hole, [0.0, -10.0], want);
        holds(&hole, &[([0.0, 0.0, -19.9], false)]);
    }
    let deep = put(r#"{"until": "depth", "depth": 0.012}"#);
    // the tip of a drill goes 3.3 / tan(59 degrees) farther
    holds(&deep, &[([3.0, 0.0, -11.9], false), ([3.2, 0.0, -12.3], true)]);
    holds(&deep, &[([0.0, 0.0, -13.9], false), ([0.0, 0.0, -14.1], true)]);
    let flat = put(r#"{"until": "depth", "depth": 0.012, "tip": 0}"#);
    holds(&flat, &[([3.0, 0.0, -11.9], false), ([0.0, 0.0, -12.1], true)]);
    // room for a head, which an M6 screw has 10 mm across and 6 mm high
    let bore = put(r#"{"mouth": "counterbore"}"#);
    to_wall(&bore, [0.0, -6.5], 5.5);
    to_wall(&bore, [0.0, -6.7], 3.3);
    let sink = put(r#"{"mouth": "countersink"}"#);
    to_wall(&sink, [0.0, -1.0], 5.72);
    // several at once, each on its place
    let many = put(r#"{"places": "[[-0.05, 0], [0.05, 0.02]]"}"#);
    holds(&many, &[([-50.0, 0.0, -10.0], false), ([50.0, 20.0, -10.0], false)]);
    holds(&many, &[([0.0, 0.0, -10.0], true)]);
}

#[test]
fn a_screw_and_its_hole_go_by_one_size() {
    for (size, d, hole, head, high) in [("M6", 6.0, 6.6, 10.0, 6.0), ("M10", 10.0, 11.0, 16.0, 10.0)] {
        let on = put(&format!(r#"{{"what": "screw", "size": "{size}"}}"#));
        // the shank, then the gap around it up to the hole
        to_wall(&on, [0.0, -10.0], 0.5 * d);
        to_wall(&on, [0.5 * d + 0.01, -10.0], 0.5 * hole);
        to_wall(&on, [0.45 * head, 0.3 * high], 0.5 * head);
        holds(&on, &[([0.45 * head, 0.0, high + 0.1], false)]);
        // its socket
        holds(&on, &[([0.0, 0.0, 0.9 * high], false), ([0.0, 0.0, 0.3 * high], true)]);
    }
    let sunk = put(r#"{"what": "screw", "sunk": true}"#);
    holds(
        &sunk,
        &[
            ([4.0, 0.0, 0.1], false),
            ([4.5, 0.0, -2.0], true),
            ([5.25, 0.0, -2.0], false),
        ],
    );
    // a nut stands on the back of the plate: 10 mm across its flats and 5.2 high, and the screw looks out of it
    let nut = put(r#"{"what": "screw", "head": "hex", "nut": true}"#);
    holds(
        &nut,
        &[
            ([4.9, 0.0, -22.0], true),
            ([5.1, 0.0, -22.0], false),
            ([4.0, 0.0, -25.1], true),
            ([4.0, 0.0, -25.3], false),
            ([0.0, 0.0, -27.0], true),
            ([0.0, 0.0, -27.3], false),
            ([0.0, 4.9, 2.0], true),
        ],
    );
    let flush = put(r#"{"what": "screw", "head": "countersunk"}"#);
    holds(
        &flush,
        &[
            ([5.0, 0.0, 0.01], false),
            ([5.0, 0.0, -0.5], true),
            ([0.0, 0.0, -0.5], false),
        ],
    );
    // no gap around a rivet, and a head on both sides
    let rivet = put(r#"{"what": "rivet"}"#);
    holds(
        &rivet,
        &[
            ([3.0, 0.0, -10.0], true),
            ([0.0, 0.0, 3.5], true),
            ([0.0, 0.0, 3.7], false),
            ([0.0, 0.0, -23.5], true),
            ([0.0, 0.0, -23.7], false),
        ],
    );
}

#[test]
fn vents_panels_and_handles_fit_the_box_they_are_drawn_in() {
    // 10 x 7 cm, sunk 4 mm; 5 slots share 56 mm, half of that open
    let vent = put(r#"{"what": "vent"}"#);
    to_wall(&vent, [0.0, -2.0], 50.0);
    holds(
        &vent,
        &[
            ([0.0, 0.0, -3.9], false),
            ([0.0, 0.0, -10.0], false),
            ([0.0, 2.7, -10.0], false),
            ([0.0, 2.9, -10.0], true),
            ([0.0, 11.2, -19.9], false),
            ([0.0, 22.4, -10.0], false),
            ([0.0, 28.5, -10.0], true),
            ([0.0, 34.0, -3.9], false),
            ([0.0, 36.0, -3.9], true),
        ],
    );
    // each slot is as high seen from the front, and comes out lower behind
    let louvres = put(r#"{"what": "vent", "slant": 30, "until": "depth", "depth": 0.015}"#);
    let lower = 6.0 * 30f64.to_radians().tan();
    holds(&louvres, &[([0.0, 2.7, -4.01], false), ([0.0, 2.9, -4.01], true)]);
    holds(
        &louvres,
        &[([0.0, lower, -10.0], false), ([0.0, lower + 2.9, -10.0], true)],
    );
    // 6 mm thick, with a screw in each corner: 8.4 mm from the edges
    let panel = put(r#"{"what": "panel"}"#);
    holds(
        &panel,
        &[
            ([0.0, 0.0, 5.9], true),
            ([0.0, 0.0, 6.1], false),
            ([49.5, 0.0, 3.0], true),
            ([50.5, 0.0, 3.0], false),
            ([41.6 + 4.0, 26.6, 11.9], true),
            ([41.6, 26.6, 11.9], false),
            ([-41.6, -26.6, -8.0], true),
            ([-41.6 + 3.15, -26.6, -8.0], false),
        ],
    );
    let bare = put(r#"{"what": "panel", "held": "nothing"}"#);
    holds(&bare, &[([41.6, 26.6, 5.0], true), ([41.6, 26.6, 7.0], false)]);
    // stands off by 30 mm, its bar 12 across
    let handle = put(r#"{"what": "handle"}"#);
    holds(
        &handle,
        &[
            ([0.0, 0.0, 35.9], true),
            ([0.0, 0.0, 36.1], false),
            ([0.0, 0.0, 10.0], false),
            ([50.0, 0.0, 10.0], true),
            ([-55.9, 0.0, 10.0], true),
        ],
    );
}

/// ISO 68-1 for M10 x 1.5: ridges to 5 mm, their bottom at 5 - 0.5413 * 1.5 mm, half as thick as the pitch in the middle between the two. The
/// screw is 0.0315 mm thinner (ISO 965-1, 6g), so it touches the nut nowhere.
#[test]
fn a_screw_fits_its_nut_by_the_standard() {
    let (pitch, core) = (1.5, 5.0 - 0.541266 * 1.5);
    let slack = 0.5 * 0.0315;
    for (settings, hand) in [("", 1.0), (r#", "left": true"#, -1.0)] {
        let with = |more: &str| {
            put(&format!(
                r#"{{"what": "screw", "size": "M10", "head": "hex", "nut": true, "thread": "real"{settings}{more}}}"#
            ))
        };
        let screw = with("");
        let gauge = Gauge::new(&screw);
        // a ridge has its middle where the height is a whole number of turns
        let at = |r: f64, turns: f64, angle: f64| {
            let height = pitch * (turns + hand * angle / std::f64::consts::TAU);
            let p = [r * angle.cos(), r * angle.sin(), height];
            gauge.probe().value([p[0] * 1e-3, p[1] * 1e-3, 0.01 + p[2] * 1e-3]) * 1e3
        };
        for angle in [0.0, 1.0, 2.5, -2.0] {
            // in the air between plate and screw
            let top = at(5.0 - slack - 0.005, -5.0, angle);
            assert!(
                top < 0.0 && at(5.0 - slack + 0.005, -5.0, angle) > 0.0,
                "{angle}: {top}"
            );
            assert!(at(core - slack - 0.005, -5.5, angle) < 0.0);
            assert!(at(core - slack + 0.005, -5.5, angle) > 0.0);
            // in the nut, 23 to 28 mm below the face, there is air between the two all along the flanks
            let r = 4.6;
            let on_flank = 1.0 / 16.0 + (5.0 - 0.5 * slack - r) / (3f64.sqrt() * pitch);
            for turns in [-16.0 - on_flank, -16.0 + on_flank] {
                let v = at(r, turns, angle);
                assert!(v > 0.0 && v < slack, "{v} at {angle}");
            }
        }
    }
    // a tapped hole has the same thread, and a smooth one that is as wide as the drill
    let tapped = put(r#"{"size": "M10", "fit": "tapped", "thread": "real"}"#);
    let met = |height: f64| {
        let from = [0.0, 0.0, 0.01 + height * 1e-3];
        let all = Gauge::new(&tapped).probe().crossings(from, [1.0, 0.0, 0.0], 0.09, 1e-9);
        all[0] * 1e3
    };
    assert!((met(-7.5) - 5.0).abs() < 2e-3, "{}", met(-7.5));
    assert!((met(-8.25) - 4.25).abs() < 2e-3, "{}", met(-8.25));
}

/// What the window hides for a kind may still be set from before, for a screw with a real thread for one.
#[test]
fn settings_that_are_not_shown_change_nothing() {
    let hidden = r#""fit": "loose", "thread": "real", "pitch": 0.05, "left": true, "length": 0.03, "tip": 90"#;
    for what in [
        r#""what": "rivet""#,
        r#""what": "vent""#,
        r#""what": "handle""#,
        r#""what": "panel", "held": "screws""#,
        r#""what": "panel", "held": "holes""#,
    ] {
        let [with, without] =
            [format!("{{{what}, {hidden}}}"), format!("{{{what}}}")].map(|all| format!("{:?}", put(&all)));
        assert!(with == without, "{what}");
    }
}
