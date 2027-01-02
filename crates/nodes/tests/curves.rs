// SPDX-License-Identifier: GPL-3.0-or-later
//! What is carried along a curve is as round as the curve, and a tube goes round through its points.

mod works;

use std::f64::consts::TAU;
use std::sync::Arc;

use orrastra_field::{Gauge, Shape, ShapeKind};
use orrastra_nodes::Data;
use orrastra_scene::{Scene, Value};

use works::{Works, node, want, wire};

type P3 = [f64; 3];

fn shape(works: &Works, scene: &Scene) -> Arc<Shape> {
    let results = works.work(scene, ["it"]);
    assert!(results.wrong.is_empty(), "{:?}", results.wrong);
    match results.all[&want("it")].data.as_deref() {
        Some([Data::Field(shape)]) => shape.clone(),
        _ => panic!("no shape"),
    }
}

fn spline<const N: usize>(settings: [(&str, Value); N]) -> Arc<Shape> {
    let mut scene = Scene::new();
    node(&mut scene, "it", "field_spline", settings);
    shape(&Works::new(2, 1 << 30, &[]), &scene)
}

fn stops(shape: &Shape) -> usize {
    match &shape.kind {
        ShapeKind::Sweep(sweep) => sweep.stops.len(),
        _ => panic!("it isn't carried along a line"),
    }
}

#[test]
fn a_ring_is_round() {
    // a circle as NURBS write one: eight points, with these weights and knots
    let places = [
        [1, 0],
        [1, 1],
        [0, 1],
        [-1, 1],
        [-1, 0],
        [-1, -1],
        [0, -1],
        [1, -1],
        [1, 0],
    ];
    let point = |(i, [x, y]): (usize, [i32; 2])| {
        let weight = if i % 2 == 1 { 0.5f64.sqrt() } else { 1.0 };
        format!(r#"{{"co": [{x}, {y}, 0], "weight": {weight}}}"#)
    };
    let points: Vec<_> = places.into_iter().enumerate().map(point).collect();
    let ring = spline([
        ("points", format!("[{}]", points.join(", ")).as_str().into()),
        ("type", "nurbs".into()),
        ("order", 3.into()),
        ("knots", "custom".into()),
        ("knot_vector", "[0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 4]".into()),
        ("profile", "rect".into()),
        ("width", 0.2.into()),
        ("height", 0.1.into()),
    ]);
    let gauge = Gauge::new(&ring);
    let mut probe = gauge.probe();
    for i in 0..500 {
        let (sin, cos) = (TAU * (f64::from(i) + 0.3) / 500.0).sin_cos();
        // one side of the outline is 0.05 or 0.1 out, whichever lies there
        let out = [1.05, 1.1].map(|r| probe.value([r * cos, r * sin, 0.0]).abs());
        assert!(out[0].min(out[1]) < 2e-3, "{i}: {out:?}");
    }
    assert!(stops(&ring) < 80, "{}", stops(&ring));
}

#[test]
fn a_curve_goes_where_its_handles_say_and_grows_evenly() {
    let points = r#"[{"co": [0, 0, 0], "right": [0, 1, 0], "handle": "free", "radius": 1},
        {"co": [2, 0, 0.5], "left": [2, 1, 0.5], "handle": "free", "radius": 2}]"#;
    let made = |taper: f64, smooth: bool| {
        spline([
            ("points", points.into()),
            ("radius", 0.05.into()),
            ("taper", taper.into()),
            ("resolution", 4.into()),
            ("smooth", smooth.into()),
        ])
    };
    let at = |t: f64| -> P3 {
        let u = 1.0 - t;
        let [b, c, d] = [3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        [2.0 * (c + d), b + c, 0.5 * (c + d)]
    };
    let worst = |shape: &Arc<Shape>| {
        let gauge = Gauge::new(shape);
        let mut probe = gauge.probe();
        let off = |i: i32| {
            let t = f64::from(i) / 200.0;
            let radius = 0.05 * (1.0 + t * t * (3.0 - 2.0 * t));
            (probe.value(at(t)) + radius).abs() / radius
        };
        (5..=195).map(off).fold(0.0, f64::max)
    };
    let round = made(1.0, true);
    assert!(worst(&round) < 0.03, "{}", worst(&round));
    assert!(stops(&round) < 80, "{}", stops(&round));
    assert!(worst(&made(1.0, false)) > 0.1, "off, it goes straight");
    let thin = made(0.0, true);
    let (size, end) = match &thin.kind {
        ShapeKind::Sweep(sweep) => (sweep.stops[0].size, sweep.stops[sweep.stops.len() - 1]),
        _ => unreachable!(),
    };
    assert!(
        size == 1.0 && end.size.abs() < 1e-9 && end.at == [2.0, 0.0, 0.5],
        "{end:?}"
    );
}

/// Handles that lie on their points, points that lie on each other, and a curve that turns back.
#[test]
fn odd_curves_are_made_too() {
    for points in [
        "[[0, 0, 0], [0, 0, 0], [1, 0, 0]]",
        "[[1, 1, 1], [1, 1, 1]]",
        r#"[{"co": [0, 0, 0], "handle": "free"}, {"co": [1, 0, 0], "handle": "free"}, {"co": [1, 1, 0], "handle": "free"}]"#,
        r#"[{"co": [0, 0, 0], "right": [1, 1, 0], "handle": "free"}, {"co": [1, 0, 0], "left": [0, 1, 0], "handle": "free"}]"#,
        r#"[{"co": [0, 0, 0], "right": [1, 0, 0], "handle": "free"}, {"co": [0, 0, 0], "left": [1, 0, 0], "handle": "free"}]"#,
    ] {
        for (kind, closed) in [("bezier", false), ("bezier", true), ("nurbs", false), ("nurbs", true)] {
            let made = spline([
                ("points", points.into()),
                ("type", kind.into()),
                ("cyclic", closed.into()),
                ("radius", 0.05.into()),
            ]);
            let [low, high] = Gauge::new(&made).bounds();
            assert!(
                low.iter().chain(&high).all(|x| x.abs() < 3.0),
                "{points}: {low:?} {high:?}"
            );
            assert!(stops(&made) < 400, "{points}: {}", stops(&made));
        }
    }
    // no size, so nothing to see
    let points = r#"[{"co": [0, 0, 0], "radius": 0}, {"co": [1, 2, 0], "radius": 0}, {"co": [3, 0, 1], "radius": 0}]"#;
    let made = spline([("points", points.into()), ("radius", 0.05.into())]);
    assert!(stops(&made) < 400, "{}", stops(&made));
}

/// A bar around a bend tighter than it is wide has nothing missing on the inside.
#[test]
fn a_wide_bar_goes_around_a_tight_bend() {
    let half_circle = r#"[{"co": [-0.1, 0, 0], "right": [-0.1, 0.1333, 0], "handle": "free"},
        {"co": [0.1, 0, 0], "left": [0.1, 0.1333, 0], "handle": "free"}]"#;
    let bar = spline([
        ("points", half_circle.into()),
        ("profile", "rect".into()),
        ("width", 0.4.into()),
        ("height", 0.4.into()),
        ("caps", "flat".into()),
    ]);
    let gauge = Gauge::new(&bar);
    let mut probe = gauge.probe();
    // at its highest the bar reaches from 0.3 down to -0.1
    for y in [-0.08, -0.05, -0.02, 0.02, 0.1, 0.28] {
        let inside = probe.value([0.0, y, 0.0]);
        assert!(inside < 0.0, "{y}: {inside}");
    }
}

#[test]
fn a_tube_goes_round_through_its_points() {
    let works = Works::new(2, 1 << 30, &[]);
    let mut scene = Scene::new();
    let circle = [("points", 25.into()), ("radius", 1.0.into())];
    node(&mut scene, "line", "curve_shape", circle);
    node(
        &mut scene,
        "it",
        "field_curve",
        [("radius", 0.05.into()), ("closed", true.into())],
    );
    wire(&mut scene, "line.geometry", "it.geometry");
    let ring = shape(&works, &scene);
    let gauge = Gauge::new(&ring);
    let mut probe = gauge.probe();
    for i in 0..300 {
        let (sin, cos) = (TAU * f64::from(i) / 300.0).sin_cos();
        let inside = probe.value([cos, sin, 1.0]);
        assert!((inside + 0.05).abs() < 1e-5, "{i}: {inside}");
    }

    // the sides of a box keep their corners
    let mut scene = Scene::new();
    node(&mut scene, "line", "box_mesh", [("size", [1.0; 3].into())]);
    node(
        &mut scene,
        "it",
        "field_curve",
        [("radius", 0.05.into()), ("closed", true.into())],
    );
    wire(&mut scene, "line.geometry", "it.geometry");
    let edges = shape(&works, &scene);
    let gauge = Gauge::new(&edges);
    let mut probe = gauge.probe();
    for p in [[0.5, 0.5, 0.1], [0.5, 0.5, 0.5]] {
        assert!((probe.value(p) + 0.05).abs() < 1e-6, "{p:?}");
    }
    assert!(probe.value([0.5, 0.0, 0.0]) > 0.4);
}
