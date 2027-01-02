// SPDX-License-Identifier: GPL-3.0-or-later
//! Two faces of a part are joined along true curves, and the rest of the part stays as it is.

mod works;

use std::sync::Arc;

use orrastra_field::{Gauge, Shape};
use orrastra_nodes::Data;
use orrastra_scene::{Map, Node, Scene, Value};

use works::{Works, refused, want, wire};

type P3 = [f64; 3];
type Step<'a> = (&'a str, &'a str, &'a str);

/// A plate of 40 x 26 x 8 cm with these steps on it, and a bridge between two faces, each by its step, its side and a place on it. The
/// part without the bridge, and with it.
fn made(steps: &[Step], faces: [(&str, &str, P3); 2], settings: &str) -> Result<[Arc<Shape>; 2], String> {
    let read = |text: &str| -> Map { Value::read(text).unwrap().map().unwrap().clone() };
    let face = |(by, side, at): (&str, &str, P3)| {
        let at = format!("[{}, {}, {}]", at[0], at[1], at[2]);
        format!(r#"{{"kind": "face", "of": [{{"shape": "{by}", "face": "{side}"}}], "rest": {at}, "at": {at}}}"#)
    };
    let mut own = read(settings);
    own.set(
        "faces",
        Value::read(&format!("[{}]", faces.map(face).join(", "))).unwrap(),
    );
    let mut scene = Scene::new();
    let plate = ("plate", "field_box", r#"{"size": [0.4, 0.26, 0.08]}"#);
    let all = [&plate]
        .into_iter()
        .chain(steps)
        .map(|(id, kind, s)| (*id, *kind, read(s)));
    let mut last: Option<&str> = None;
    for (id, kind, settings) in all.chain([("out", "bridge_faces", own)]) {
        scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
        if let Some(last) = last {
            wire(&mut scene, &format!("{last}.field"), &format!("{id}.field"));
        }
        last = Some(id);
    }
    let before = steps.last().map_or("plate", |step| step.0);
    let results = Works::new(2, 1 << 30, &[]).work(&scene, [before, "out"]);
    let shape = |id: &str| {
        let outcome = &results.all[&want(id)];
        match (refused(&results, id), outcome.data.as_deref()) {
            (None, Some([Data::Field(shape), ..])) => Ok(shape.clone()),
            (wrong, _) => Err(format!("{wrong:?}")),
        }
    };
    Ok([shape(before)?, shape("out")?])
}

fn two(shape: &str, other: &str) -> [String; 2] {
    [(shape, 0.1), (other, -0.1)]
        .map(|(shape, x)| format!(r#"{{"mode": "add", "depth": 0.05, "center": [{x}, 0, 0.04], {shape}}}"#))
}

const ROUND: &str = r#""shape": "circle", "size": [0.06, 0.06]"#;

fn tops(shape: &str, other: &str, settings: &str) -> Result<[Arc<Shape>; 2], String> {
    let [a, b] = two(shape, other);
    made(
        &[("a", "cut", &a), ("b", "cut", &b)],
        [("a", "+z", [0.1, 0.0, 0.09]), ("b", "+z", [-0.1, 0.0, 0.09])],
        settings,
    )
}

/// Places all around, from step to step.
fn around(low: P3, high: P3, many: usize) -> impl Iterator<Item = P3> {
    (0..many.pow(3)).map(move |i| {
        let i = [i % many, i / many % many, i / many / many];
        std::array::from_fn(|k| low[k] + (high[k] - low[k]) * (i[k] as f64 + 0.5) / many as f64)
    })
}

#[test]
fn two_rods_are_joined_by_half_a_ring() {
    let [before, after] = tops(ROUND, ROUND, "{}").unwrap();
    let gauges = [&before, &after].map(Gauge::new);
    let [mut before, mut after] = gauges.each_ref().map(Gauge::probe);
    for p in around([-0.2, -0.1, 0.0], [0.2, 0.1, 0.3], 24) {
        let [x, y, z] = [p[0], p[1], p[2] - 0.09];
        let ring = (x.hypot(z) - 0.1).hypot(y) - 0.03;
        let (was, is) = (before.value(p), after.value(p));
        if z > 0.0 {
            // the true distance to the ring, or the rods under it
            assert!(
                (is - ring.min(was)).abs() < 1e-9 || is < 0.0 && ring < 0.0,
                "{is}, not {ring} at {p:?}"
            );
        } else {
            assert_eq!(is < 0.0, was < 0.0, "the part changed at {p:?}");
        }
    }
    // no skin is left where the faces were
    let met = after.crossings([0.1, 0.0, -0.2], [0.0, 0.0, 1.0], 0.34, 1e-7);
    assert!(met.len() == 2 && met[1] > 0.3399, "{met:?}");
}

/// Halfway two bends run into each other, and the plane between them was empty when the outline isn't round: a mesh of it had
/// a wall there.
#[test]
fn it_is_full_halfway_too() {
    for k in 0..8 {
        let x = 0.05 + 0.007 * f64::from(k);
        let [a, b] = [x, -x]
            .map(|x| format!(r#"{{"mode": "add", "depth": 0.05, "center": [{x}, 0, 0.04], "size": [0.06, 0.06]}}"#));
        let steps = [("a", "cut", &*a), ("b", "cut", &*b)];
        let faces = [("a", "+z", [x, 0.0, 0.09]), ("b", "+z", [-x, 0.0, 0.09])];
        let [_, after] = made(&steps, faces, r#"{"height": 0.013}"#).unwrap();
        let gauge = Gauge::new(&after);
        let mut probe = gauge.probe();
        for [_, y, z] in around([0.0, -0.02, 0.083 + x], [0.0, 0.02, 0.123 + x], 9) {
            let p = [0.0, y, z];
            assert!(probe.value(p) < -1e-3, "{x}: {} at {p:?}", probe.value(p));
        }
    }
}

#[test]
fn its_height_and_its_corners_can_be_changed() {
    let top = |settings: &str| {
        let [_, after] = tops(ROUND, ROUND, settings).unwrap();
        let gauge = Gauge::new(&after);
        gauge.probe().crossings([0.0, 0.0, 1.0], [0.0, 0.0, -1.0], 1.0, 1e-7)[0]
    };
    for (height, roundness, high) in [
        (0.0, 1.0, 0.1),
        (0.1, 1.0, 0.2),
        (-0.05, 1.0, 0.05),
        (-0.05, 0.0, 0.05),
        (0.0, 0.3, 0.1),
    ] {
        let top = top(&format!(r#"{{"height": {height}, "roundness": {roundness}}}"#));
        assert!(
            (top - (1.0 - 0.09 - high - 0.03)).abs() < 1e-5,
            "{height} {roundness}: {top}"
        );
    }
    // as low as its own thickness lets it
    assert!((top(r#"{"height": -5}"#) - (1.0 - 0.09 - 0.06)).abs() < 1e-5);
}

/// A half round with a hole, turned on one of the two and larger.
#[test]
fn any_outline_goes_over_with_a_turn_and_another_size() {
    let first = r#""shape": "ngon", "sides": 5, "size": [0.06, 0.06]"#;
    let other = r#""shape": "ngon", "sides": 5, "size": [0.09, 0.09], "rotation": [0, 0, 20]"#;
    let [before, after] = tops(first, other, "{}").unwrap();
    let gauges = [&before, &after].map(Gauge::new);
    let [mut before, mut after] = gauges.each_ref().map(Gauge::probe);
    // just over each face stands what is just under it
    for p in around([-0.16, -0.06, 0.0], [0.16, 0.06, 1.0], 30) {
        let (v, over) = (before.value([p[0], p[1], 0.0895]), after.value([p[0], p[1], 0.0905]));
        if before.value([p[0], p[1], 0.05]).abs() > 1e-3 && v.abs() > 4e-4 {
            assert_eq!(v < 0.0, over < 0.0, "{p:?}: {v} and {over}");
        }
    }
}

#[test]
fn faces_at_an_angle_and_toward_each_other_are_joined_too() {
    // out of the top and out of the side, a quarter of a ring and more: the middle line goes round the edge of the plate
    let side = r#"{"mode": "add", "depth": 0.05, "center": [0.2, 0, 0], "rotation": [0, 90, 0], "shape": "circle", "size": [0.04, 0.04]}"#;
    let top = r#"{"mode": "add", "depth": 0.05, "center": [0.1, 0, 0.04], "shape": "circle", "size": [0.04, 0.04]}"#;
    let steps = [("a", "cut", top), ("b", "cut", side)];
    let faces = [("a", "+z", [0.1, 0.0, 0.09]), ("b", "+z", [0.25, 0.0, 0.0])];
    let [_, after] = made(&steps, faces, "{}").unwrap();
    let gauge = Gauge::new(&after);
    let mut probe = gauge.probe();
    assert!(probe.value([0.1, 0.0, 0.1]) < -0.015 && probe.value([0.26, 0.0, 0.0]) < -0.015);
    // one piece, and nothing of it in the corner
    let met = probe.crossings(
        [0.2, 0.0, 0.05],
        [1.0, 0.0, 1.0].map(|x: f64| x / 2f64.sqrt()),
        1.0,
        1e-7,
    );
    assert!(met.len() == 2 && (met[1] - met[0] - 0.04).abs() < 2e-3, "{met:?}");

    // the walls of a slot, seen from both sides of it, and not right over from each other
    let slot = r#"{"size": [0.1, 1], "until": "through", "center": [0, 0, 0.04]}"#;
    let post = |x: f64, y: f64, turn: f64| {
        format!(
            r#"{{"mode": "add", "depth": 0.01, "center": [{x}, {y}, 0], "rotation": [0, {turn}, 0], "size": [0.02, 0.02]}}"#
        )
    };
    let [a, b] = [post(-0.05, -0.02, 90.0), post(0.05, 0.02, -90.0)];
    let steps = [("slot", "cut", slot), ("a", "cut", &*a), ("b", "cut", &*b)];
    let faces = [("a", "+z", [-0.04, -0.02, 0.0]), ("b", "+z", [0.04, 0.02, 0.0])];
    let [_, after] = made(&steps, faces, "{}").unwrap();
    let gauge = Gauge::new(&after);
    let mut probe = gauge.probe();
    assert!(probe.value([0.0; 3]) < -0.005, "{}", probe.value([0.0; 3]));
    let both = [[0.0, -0.02, 0.0], [-0.034, -0.02, 0.0]].map(|p| probe.value(p));
    assert!(both[0] > 0.0 && both[1] < -0.005, "{both:?}");
}

#[test]
fn what_it_cannot_join_it_says() {
    let says = |made: Result<[Arc<Shape>; 2], String>, what: &str| {
        let why = made.expect_err("it was made");
        assert!(why.contains(what), "{why}");
    };
    says(tops(ROUND, r#""size": [0.05, 0.05]"#, "{}"), "different outlines");
    let plate = |side: &'static str, at| ("plate", side, at);
    let ends = [plate("+x", [0.2, 0.0, 0.0]), plate("-x", [-0.2, 0.0, 0.0])];
    says(made(&[], ends, "{}"), "look away");
    says(made(&[], [ends[0]; 2], "{}"), "same face");
}

#[test]
fn a_pipe_stays_open_all_the_way() {
    let rods = two(ROUND, ROUND);
    let hole =
        |x: f64| format!(r#"{{"shape": "circle", "size": [0.04, 0.04], "depth": 0.05, "center": [{x}, 0, 0.09]}}"#);
    let holes = [hole(0.1), hole(-0.1)];
    let steps = [
        ("a", "cut", &*rods[0]),
        ("b", "cut", &*rods[1]),
        ("c", "cut", &*holes[0]),
        ("d", "cut", &*holes[1]),
    ];
    let faces = [("a", "+z", [0.125, 0.0, 0.09]), ("b", "+z", [-0.125, 0.0, 0.09])];
    let [_, after] = made(&steps, faces, "{}").unwrap();
    let gauge = Gauge::new(&after);
    let mut probe = gauge.probe();
    let met = probe.crossings([0.0, 0.0, 1.0], [0.0, 0.0, -1.0], 0.9, 1e-7);
    let right = [0.78, 0.79, 0.83, 0.84];
    assert!(
        met.len() == 4 && met.iter().zip(right).all(|(a, b)| (a - b).abs() < 1e-5),
        "{met:?}"
    );
    // down to the floor of the hole
    let met = probe.crossings([0.1, 0.0, 0.1], [0.0, 0.0, -1.0], 0.2, 1e-7);
    assert!((met[0] - 0.06).abs() < 1e-5, "{met:?}");
}
