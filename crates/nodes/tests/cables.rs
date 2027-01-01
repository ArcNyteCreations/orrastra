// SPDX-License-Identifier: GPL-3.0-or-later
//! Ropes, cables and chains hang as they should, and go along with what holds them.

mod works;

use std::sync::Arc;

use orrastra_field::{Gauge, Shape};
use orrastra_geometry::Geometry;
use orrastra_jobs::Urgency;
use orrastra_nodes::{Data, Time};
use orrastra_scene::{Object, Scene, Value};

use works::{Works, node, want, wire};

fn hung(works: &Works, scene: &Scene, frame: f64) -> (Arc<Shape>, Arc<Geometry>) {
    let results = works.ask_at(scene, Time { frame, fps: 24.0 }, vec![want("it")], Urgency::View);
    assert!(results.wrong.is_empty(), "{:?}", results.wrong);
    match results.all[&want("it")].data.as_deref() {
        Some([Data::Field(shape), Data::Geometry(line)]) => (shape.clone(), line.clone()),
        _ => panic!("no cable"),
    }
}

fn places(line: &Geometry) -> Vec<[f64; 3]> {
    let all = line.points.get("P").unwrap().all::<f32>().unwrap();
    all.as_chunks::<3>().0.iter().map(|p| p.map(f64::from)).collect()
}

fn far(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

#[test]
fn it_hangs_in_the_curve_of_its_weight() {
    let works = Works::new(4, 1 << 30, &[]);
    for (kind, thick) in [("rope", 0.04), ("cable", 0.02), ("chain", 0.01)] {
        let mut scene = Scene::new();
        let settings = [
            ("kind", kind.into()),
            ("thickness", thick.into()),
            ("sag", 0.5.into()),
            ("points", 65.0.into()),
            ("end", [2.0, 0.0, 2.5].into()),
        ];
        node(&mut scene, "it", "hanging_cable", settings);
        let (shape, line) = hung(&works, &scene, 0.0);
        let all = places(&line);
        assert_eq!((all[0], all[64]), ([-2.0, 0.0, 2.5], [2.0, 0.0, 2.5]));
        assert!(far(all[32], [0.0, 0.0, 2.0]) < 1e-5, "{:?}", all[32]);
        // of a cable of its own weight the height is a cosh of the way: a from how deep it is, by halves
        let (mut low, mut high) = (0.1, 100.0);
        for _ in 0..100 {
            let a: f64 = 0.5 * (low + high);
            *(if a * ((2.0 / a).cosh() - 1.0) > 0.5 {
                &mut low
            } else {
                &mut high
            }) = a;
        }
        let steps: Vec<f64> = all.windows(2).map(|two| far(two[0], two[1])).collect();
        for p in &all {
            let z = 2.0 + low * ((p[0] / low).cosh() - 1.0);
            assert!((p[2] - z).abs() < 1e-5, "{p:?}, by hand {z}");
        }
        assert!(
            steps.iter().all(|s| (s / steps[0] - 1.0).abs() < 2e-3),
            "as far from one to the next"
        );

        // the shape is round that line, as thick as it says
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        probe.check().unwrap();
        let wide = if kind == "chain" { 1.7 * thick } else { 0.5 * thick };
        for p in &all {
            let d = probe.value(*p);
            assert!(d < wide && d > -wide, "{kind}: {d} at {p:?}");
            assert!(
                probe.value([p[0], 1.02 * wide, p[2]]) > 0.0,
                "{kind} is thicker at {p:?}"
            );
        }
        // between three strands there is a little room
        let room = if kind == "rope" { 0.05 * thick } else { 0.0 };
        let inside = all[1..64].iter().filter(|p| probe.value(**p) < room).count();
        match kind {
            "chain" => assert!(inside < 50, "a link has a hole"),
            _ => assert_eq!(inside, 63, "{kind}"),
        }
    }
}

#[test]
fn its_ends_follow_what_holds_them() {
    let works = Works::new(4, 1 << 30, &[]);
    let text = r#"{"format": {"name": "orrastra-scene", "version": 5}, "graph": {
        "nodes": {"it": {"type": "hanging_cable", "params": {"kind": "cable", "by": "length", "length": 3, "start": [-1, 0, 0],
            "start_on": "hook", "end_on": "lamp", "from": "cable"}}},
        "actions": {"goes": {"channels": {"location.x": [[0, 2], [10, 4]]}}},
        "objects": {"cable": {"node": "it", "location": [0, 0, 5]},
            "hook": {"location": [0, 0, 5]}, "lamp": {"location": [2, 0, 5], "action": "goes"}}}}"#;
    let mut scene = Scene::read(text).unwrap();
    let ends = |scene: &Scene, frame| {
        let all = places(&hung(&works, scene, frame).1);
        let long: f64 = all.windows(2).map(|two| far(two[0], two[1])).sum();
        (all[0], all[all.len() - 1], (long * 100.0).round() / 100.0)
    };
    assert_eq!(ends(&scene, 0.0), ([0.0; 3], [2.0, 0.0, 0.0], 3.0));
    assert_eq!(ends(&scene, 5.0).1[0], 3.0);
    assert_eq!(
        ends(&scene, 10.0),
        ([0.0; 3], [4.0, 0.0, 0.0], 4.0),
        "too far: it is pulled straight"
    );
    let mut hook = Object::clone(scene.objects().get("hook").unwrap());
    hook.set("location", Value::from([1.0, 0.0, 6.0]));
    scene.set_object("hook", hook);
    assert_eq!(ends(&scene, 0.0).0, [1.0, 0.0, 1.0]);
    scene.remove_object("hook");
    assert_eq!(
        ends(&scene, 0.0).0,
        [-1.0, 0.0, 0.0],
        "on its own it is where its step says"
    );
}

/// Wind moves it, and without any it is made once for all frames.
#[test]
fn wind_swings_it() {
    let works = Works::new(4, 1 << 30, &[]);
    for (wind, moves) in [(0.0, false), (8.0, true)] {
        let mut scene = Scene::new();
        node(&mut scene, "it", "hanging_cable", [("wind", wind.into())]);
        let [a, b] = [0.0, 7.0].map(|frame| hung(&works, &scene, frame));
        let middle = places(&a.1)[32];
        assert_eq!(!Arc::ptr_eq(&a.0, &b.0), moves);
        assert_eq!(middle[1] > 0.01, moves, "{middle:?}");
    }
}

/// Nothing makes an odd number of links as long as each other in a loop narrower than one of them. It must not shrink to nothing for that.
#[test]
fn a_chain_in_a_narrow_loop_hangs_all_the_way_down() {
    let works = Works::new(4, 1 << 30, &[]);
    for across in [0.0, 0.003, 0.01, 0.03] {
        for long in [2.0, 2.03, 4.0] {
            let mut scene = Scene::new();
            let settings = [
                ("kind", "chain".into()),
                ("thickness", 0.008.into()),
                ("by", "length".into()),
                ("length", long.into()),
                ("start", [0.0, 0.0, 2.0].into()),
                ("end", [across, 0.0, 2.0].into()),
            ];
            node(&mut scene, "it", "hanging_cable", settings);
            let (shape, line) = hung(&works, &scene, 0.0);
            let gauge = Gauge::new(&shape);
            let mut probe = gauge.probe();
            probe.check().unwrap();
            for p in places(&line) {
                let d = probe.value(p);
                assert!(d < 0.008, "{across} across, {long} long: {d} at {p:?}");
            }
        }
    }
}

/// How smooth a wire is never hangs on how many points its middle line gets, and a link is two half circles and what is straight between them.
#[test]
fn wires_are_round_and_bend_in_true_curves() {
    let works = Works::new(4, 1 << 30, &[]);
    let thick = 0.1;
    let hang = |kind: &str, points: f64, sag: f64| {
        let mut scene = Scene::new();
        let settings = [
            ("kind", kind.into()),
            ("thickness", thick.into()),
            ("sag", sag.into()),
            ("points", points.into()),
            ("end", [2.0, 0.0, 2.5].into()),
        ];
        node(&mut scene, "it", "hanging_cable", settings);
        hung(&works, &scene, 0.0)
    };
    let (coarse, fine) = (hang("cable", 2.0, 2.0).0, hang("cable", 4000.0, 2.0).1);
    let gauge = Gauge::new(&coarse);
    let mut probe = gauge.probe();
    for p in &places(&fine)[50..3950] {
        let d = probe.value(*p);
        assert!((d + 0.5 * thick).abs() < 0.02 * 0.5 * thick, "{d} at {p:?}");
    }
    // one link of a chain that is pulled straight, the middle one of 13: 0.3 by 0.34 outside what it takes from the next
    let chain = hang("chain", 2.0, 0.0).0;
    let gauge = Gauge::new(&chain);
    let mut probe = gauge.probe();
    let size = 4.0 / (4.0f64 / 0.3).round() / 0.3;
    let (bend, half) = (0.5 * 2.4 * thick * size, 0.5 * 4.0 * thick * size);
    for i in 0..=90 {
        let (sin, cos) = f64::from(i).to_radians().sin_cos();
        let (x, out) = (half - bend + bend * cos, bend * sin);
        let on = [[x, out, 2.5], [x, 0.0, 2.5 + out]].map(|p| probe.value(p));
        let least = on[0].min(on[1]);
        assert!((least + 0.5 * thick * size).abs() < 1e-6, "{i}: {on:?}");
    }
}

/// What is laid along a cable follows its bends, however few parts of circles those are.
#[test]
fn a_thing_laid_along_a_cable_bends_with_it() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    let hangs = [
        ("kind", "cable".into()),
        ("thickness", 0.4.into()),
        ("sag", 1.5.into()),
        ("end", [2.0, 0.0, 2.5].into()),
    ];
    node(&mut scene, "it", "hanging_cable", hangs);
    node(
        &mut scene,
        "rod",
        "field_cylinder",
        [("radius", 0.05.into()), ("height", 8.0.into())],
    );
    node(&mut scene, "bent", "field_curve_deform", [("axis", "z".into())]);
    wire(&mut scene, "rod.field", "bent.field");
    wire(&mut scene, "it.field", "bent.curve");
    let (_, line) = hung(&works, &scene, 0.0);
    let results = works.ask_at(
        &scene,
        Time { frame: 0.0, fps: 24.0 },
        vec![want("bent")],
        Urgency::View,
    );
    let Some([Data::Field(bent)]) = results.all[&want("bent")].data.as_deref() else {
        panic!("{:?}", results.wrong);
    };
    let gauge = Gauge::new(bent);
    let mut probe = gauge.probe();
    for p in &places(&line)[1..40] {
        let d = probe.value(*p);
        assert!(d < -0.045, "{d} at {p:?}");
    }
}
