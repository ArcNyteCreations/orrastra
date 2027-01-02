// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves by hand: what the old app answers (tests/old-app/answers/curves.jsonl), and that a curve keeps its form through whatever should
//! leave it as it is.

use std::path::Path;
use std::sync::Arc;

use orrastra_core::{Args, Edit, State, change, command};
use orrastra_field::{Gauge, Shape};
use orrastra_jobs::Urgency;
use orrastra_nodes::Data;
use orrastra_scene::{Map, Name, V3, Value};

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

use works::{Works, want};

fn try_it(edit: &mut Edit, id: &str, all: &[(&str, Value)]) -> anyhow::Result<()> {
    let args: Args = all.iter().map(|(n, v)| (Name::from(*n), v.clone())).collect();
    change(edit, id, &command(id).unwrap().ready(&args))
}

fn go(edit: &mut Edit, id: &str, all: &[(&str, Value)]) {
    try_it(edit, id, all).unwrap_or_else(|why| panic!("{id} {all:?}: {why:#}"));
}

fn op(edit: &mut Edit, op: &str, all: &[(&str, Value)]) {
    go(edit, "curve_edit", &[&[("op", op.into())], all].concat());
}

fn read(text: &str) -> Value {
    Value::read(text).unwrap()
}

/// What the active curve says of itself.
fn says(edit: &Edit) -> Map {
    let orrastra_core::Run::Answer(ask) = command("curve_points").unwrap().run else {
        panic!("it only answers")
    };
    match ask(&edit.state, &Args::default()).unwrap() {
        Value::Map(map) => map,
        _ => panic!("it gives a map"),
    }
}

fn points(map: &Map) -> Vec<Map> {
    let all = map.get("points").and_then(Value::list).unwrap();
    all.iter().map(|p| p.map().unwrap().clone()).collect()
}

fn set(edit: &mut Edit, setting: &str, value: Value) {
    let node = orrastra_core::curve_of(&edit.state.scene, edit.state.active.as_ref().unwrap()).unwrap();
    edit.set(&node, setting, value).unwrap();
}

/// The shapes of the objects, where they stand.
fn shapes(edit: &Edit) -> Vec<(orrastra_scene::Matrix, Arc<Shape>)> {
    let works = Works::new(2, 1 << 30, &[]);
    let all = edit.state.scene.objects().iter().map(|(id, object)| {
        let node = object.node().unwrap();
        let results = works.ask(&edit.state.scene, vec![want(node)], Urgency::View);
        match &results.all[&want(node)].data.as_ref().unwrap()[0] {
            Data::Field(shape) => (edit.world(id).back().unwrap(), shape.clone()),
            _ => panic!("no shape"),
        }
    });
    all.collect()
}

/// How far some places around a curve are from all that is there.
fn looks(edit: &Edit) -> Vec<f64> {
    let shapes = shapes(edit);
    let gauges: Vec<_> = shapes.iter().map(|(back, shape)| (back, Gauge::new(shape))).collect();
    let mut probes: Vec<_> = gauges.iter().map(|(back, gauge)| (back, gauge.probe())).collect();
    let mut all = vec![];
    for i in 0..25_000 {
        let part = |by: f64| (f64::from(i) * by).fract();
        let p: V3 = [
            5.0 * part(0.754_877_666) - 0.75,
            3.0 * part(0.569_840_291) - 1.0,
            2.0 * part(0.362_0) - 1.0,
        ];
        let near = probes.iter_mut().map(|(back, probe)| probe.value(back.point(p)));
        // inside, an end that lies on another one would count
        all.push(near.fold(f64::INFINITY, f64::min).max(0.0));
    }
    all
}

/// Farther away a distance is only a bound, so places near the surface count.
fn same_look(before: &[f64], after: &[f64], off: f64, what: &str) {
    let far = before.iter().zip(after).filter(|(a, _)| **a > 0.0 && **a < 0.06);
    let (many, worst) = far.fold((0, 0.0f64), |(n, w), (a, b)| (n + 1, w.max((a - b).abs())));
    assert!(many > 100, "{what}: only {many} places are near it");
    assert!(worst < off, "{what}: {worst}");
}

const CURVE: &str = r#"[{"co": [0, 0, 0], "handle": "auto", "radius": 1, "tilt": 0},
    {"co": [1, 0.5, 0.2], "left": [0.7, 0.4, 0.2], "right": [1.6, 0.7, 0.2], "handle": "aligned", "radius": 1.5, "tilt": 20, "note": "kept"},
    {"co": [2, -0.3, 0.1], "handle": "vector", "radius": 1, "tilt": 40},
    {"co": [3, 0.4, -0.5], "left": [2.8, 0.1, -0.4], "right": [3.0, 0.9, -0.8], "handle": "free", "radius": 0.7, "tilt": 10},
    {"co": [3.5, 1.5, 0], "handle": "auto", "radius": 1, "tilt": 0}]"#;

fn curve(text: &str) -> Edit {
    let mut edit = Edit::new(State::default());
    go(
        &mut edit,
        "curve_new",
        &[("points", text.into()), ("radius", 0.08.into())],
    );
    edit
}

/// A bar, which shows how the curve is tilted.
fn bar(text: &str) -> Edit {
    let mut edit = curve(text);
    set(&mut edit, "profile", "rect".into());
    set(&mut edit, "width", 0.2.into());
    set(&mut edit, "height", 0.08.into());
    edit
}

#[test]
fn it_gives_the_answers_of_the_old_app() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/old-app/answers/curves.jsonl");
    let text = std::fs::read_to_string(file).unwrap();
    assert_eq!(text.lines().count(), 94);
    for (line, case) in text.lines().enumerate() {
        let Value::Map(case) = read(case) else { panic!() };
        let (name, closed) = (case.text("op").unwrap(), case.get("cyclic") == Some(&Value::Bool(true)));
        let mut edit = curve(&case.get("points").unwrap().write_short());
        set(&mut edit, "cyclic", closed.into());
        set(&mut edit, "type", Value::Text(case.text("type").unwrap().clone()));
        let inputs = [
            "co", "indices", "at", "end", "left", "right", "handle", "radius", "tilt", "factor",
        ];
        let given: Vec<(&str, Value)> = inputs.iter().filter_map(|i| Some((*i, case.get(i)?.clone()))).collect();
        op(&mut edit, name, &given);
        let (mine, want) = (says(&edit), case.map("result").unwrap());
        let (mut mine_points, want_points) = (points(&mine), points(want));
        if &**name == "reverse" && closed {
            mine_points.rotate_left(1); // ours still begins at the same point
        }
        let what = format!("line {}: {name}", line + 1);
        assert_eq!(mine_points.len(), want_points.len(), "{what}");
        for (i, (mine, want)) in mine_points.iter().zip(&want_points).enumerate() {
            for part in ["co", "left", "right"] {
                let [a, b] = [mine, want].map(|p| p.get(part).unwrap().numbers::<3>().unwrap());
                let off = (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f64::max);
                assert!(off < 1e-9, "{what}: {part} of point {i} is {a:?}, not {b:?}");
            }
            for (part, usual) in [("radius", 1.0), ("tilt", 0.0), ("weight", 1.0)] {
                let [a, b] = [mine, want].map(|p| p.get(part).and_then(Value::number).unwrap_or(usual));
                assert!((a - b).abs() < 1e-9, "{what}: {part} of point {i} is {a}, not {b}");
            }
            assert_eq!(mine.text("handle"), want.text("handle"), "{what}: point {i}");
        }
        let [a, b] = [&mine, want].map(|m| m.get("length").unwrap().number().unwrap());
        assert!((a - b).abs() < 1e-6 * b, "{what}: {a} m long, not {b}");
        if let Some(knots) = want.get("knot_vector") {
            let mine = read(mine.text("knot_vector").unwrap());
            let each = mine.list().unwrap().iter().zip(knots.list().unwrap());
            assert_eq!(mine.list().unwrap().len(), knots.list().unwrap().len(), "{what}");
            assert!(
                each.clone()
                    .all(|(a, b)| (a.number().unwrap() - b.number().unwrap()).abs() < 1e-9),
                "{what}"
            );
        }
    }
}

#[test]
fn what_should_leave_a_curve_as_it_is_does() {
    let kinds = [("bezier", false), ("bezier", true), ("nurbs", false)];
    for (kind, closed) in kinds {
        let start = |text: &str| {
            let mut edit = bar(text);
            set(&mut edit, "cyclic", closed.into());
            set(&mut edit, "type", kind.into());
            edit
        };
        let tried = |what: &str, off: f64, how: &dyn Fn(&mut Edit)| {
            // at a corner in space a bar goes a little differently there and back
            let text = CURVE.replace("vector", "auto").replace("free", "auto");
            let text = if what == "the other way" && kind != "nurbs" {
                &*text
            } else {
                CURVE
            };
            let was = looks(&start(text));
            let mut edit = start(text);
            how(&mut edit);
            same_look(&was, &looks(&edit), off, &format!("{kind}, closed {closed}: {what}"));
        };
        tried("the other way", 4e-3, &|e| op(e, "reverse", &[]));
        // round a loop an outline doesn't come back as it set out, and that seam stays where the loop begins
        let at = i64::from(!closed);
        tried("split", 4e-3, &|e| go(e, "curve_split", &[("point", at.into())]));
        if !closed {
            // thickness and tilt ease from point to point, so a new one on the way changes them a little
            tried("one more point", 8e-3, &|e| {
                op(e, "insert", &[("indices", read("[1]")), ("t", 0.3.into())])
            });
        }
        if kind != "nurbs" && !closed {
            tried("split and joined", 4e-3, &|e| {
                go(e, "curve_split", &[("point", 1.into())]);
                go(e, "curve_join", &[]);
                assert_eq!(points(&says(e)).len(), 5);
            });
        }
    }
    // a bar that gets thinner and turns on its way
    let start = || {
        let mut edit = bar(&CURVE.replace("vector", "auto").replace("free", "auto"));
        set(&mut edit, "taper", 0.4.into());
        set(&mut edit, "twist", 90.0.into());
        edit
    };
    let was = looks(&start());
    for split in [false, true] {
        let mut edit = start();
        match split {
            true => go(&mut edit, "curve_split", &[("point", 3.into())]),
            false => op(&mut edit, "reverse", &[]),
        }
        same_look(&was, &looks(&edit), 5e-3, &format!("thinner on its way, split {split}"));
    }
}

#[test]
fn it_becomes_another_kind_of_curve_and_looks_the_same() {
    for (from, to) in [
        ("bezier", "nurbs"),
        ("poly", "bezier"),
        ("poly", "nurbs"),
        ("nurbs", "bezier"),
    ] {
        let mut edit = curve(CURVE);
        set(&mut edit, "type", from.into());
        let was = looks(&edit);
        op(&mut edit, "type", &[("kind", to.into())]);
        // straight from point to point thickness grows evenly, with handles it eases in and out
        same_look(&was, &looks(&edit), 5e-3, &format!("{from} to {to}"));
    }
}

/// Another object, turned and sized and beside the first, goes on from its end: nothing moves but what comes between.
#[test]
fn two_curves_become_one_where_they_stand() {
    let mut edit = curve(CURVE);
    let first = edit.state.active.clone().unwrap();
    go(
        &mut edit,
        "curve_new",
        &[
            ("points", "[[0, 0, 0], [0.2, 0.1, 0], [0.5, 0, 0]]".into()),
            ("radius", 0.02.into()),
        ],
    );
    go(&mut edit, "scale", &[("by", [2.0, 2.0, 2.0].into())]);
    go(&mut edit, "rotate", &[("by", [0.0, 0.0, 90.0].into())]);
    go(&mut edit, "move", &[("by", [0.5, -0.8, 0.3].into())]);
    let second = edit.state.active.clone().unwrap();
    let place = edit.world(&second);
    let ends = [[0.0; 3], [0.2, 0.1, 0.0], [0.5, 0.0, 0.0]].map(|p| place.point(p));
    let both = Value::List([second.clone(), first.clone()].map(Value::Text).into());
    go(
        &mut edit,
        "curve_join",
        &[("objects", both), ("ends", "start to end".into())],
    );
    assert_eq!(edit.state.scene.objects().iter().count(), 1);
    assert_eq!(
        edit.state.scene.nodes().iter().count(),
        1,
        "what it was made of is gone"
    );
    let made = points(&says(&edit));
    assert_eq!(made.len(), 8);
    for (p, want) in made.iter().zip(ends) {
        let at = p.get("co").unwrap().numbers::<3>().unwrap();
        assert!((0..3).all(|k| (at[k] - want[k]).abs() < 1e-9), "{at:?} {want:?}");
        // 0.02 twice as large, where 0.08 counts as 1
        assert!((p.get("radius").unwrap().number().unwrap() - 0.5).abs() < 1e-9);
    }
    assert!(made[4].get("note").is_some(), "what we don't know stays with its point");
}

/// A trembling hand: loops, corners, a spiral. The curve stays as near as it was told, with few points.
#[test]
fn a_drawn_line_is_followed_closely() {
    let wave = |i: usize| {
        let t = i as f64 / 40.0;
        [t, 0.4 * (3.0 * t).sin(), 0.1 * (2.0 * t).cos()]
    };
    let spiral = |i: usize| {
        let t = i as f64 / 20.0;
        [0.1 * t * t.cos(), 0.1 * t * t.sin(), 0.02 * t]
    };
    let corner = |i: usize| {
        let t = i as f64 / 50.0;
        if t < 2.0 { [t, 0.0, 0.0] } else { [2.0, t - 2.0, 0.0] }
    };
    type Line<'a> = (&'a str, &'a dyn Fn(usize) -> V3, usize, usize);
    let lines: [Line; 3] = [
        ("wave", &wave, 200, 14),
        ("spiral", &spiral, 250, 24),
        ("corner", &corner, 200, 8),
    ];
    for (what, line, many, most) in lines {
        for shake in [0.0, 0.001] {
            let off = 0.004;
            let samples: Vec<V3> = (0..many)
                .map(|i| {
                    let by = |k: f64| shake * ((i as f64 * k).sin() * 437.58).fract();
                    let p = line(i);
                    [p[0] + by(12.9), p[1] + by(78.2), p[2] + by(39.4)]
                })
                .collect();
            let text = Value::List(samples.iter().map(|p| Value::from(*p)).collect());
            let mut edit = curve(CURVE);
            op(&mut edit, "draw", &[("samples", text), ("tolerance", off.into())]);
            let node = orrastra_core::curve_of(&edit.state.scene, edit.state.active.as_ref().unwrap()).unwrap();
            let made = orrastra_core::read_curve(&edit.state.scene, &edit.node(&node).unwrap()).unwrap();
            assert!(
                made.points.len() <= most,
                "{what}, {shake}: {} points",
                made.points.len()
            );
            let curve = made.line(200).unwrap();
            let far = |p: &V3, all: &[V3]| {
                let each = all.windows(2).map(|two| {
                    let (way, to): (V3, V3) = (
                        std::array::from_fn(|k| two[1][k] - two[0][k]),
                        std::array::from_fn(|k| p[k] - two[0][k]),
                    );
                    let dot = |a: V3, b: V3| (0..3).map(|k| a[k] * b[k]).sum::<f64>();
                    let on = (dot(to, way) / dot(way, way).max(1e-300)).clamp(0.0, 1.0);
                    (0..3).map(|k| (to[k] - way[k] * on).powi(2)).sum::<f64>().sqrt()
                });
                each.fold(f64::INFINITY, f64::min)
            };
            let worst = samples.iter().map(|p| far(p, &curve)).fold(0.0, f64::max);
            assert!(worst <= off * 1.001, "{what}, {shake}: {worst} from the hand");
            let between = curve.iter().map(|p| far(p, &samples)).fold(0.0, f64::max);
            assert!(between <= 2.2 * off, "{what}, {shake}: {between} beside the line");
        }
    }
}

#[test]
fn points_that_are_not_needed_go_and_the_curve_stays() {
    let mut edit = curve(CURVE);
    op(&mut edit, "set", &[("radius", 1.0.into()), ("tilt", 0.0.into())]);
    let was = looks(&edit);
    op(&mut edit, "subdivide", &[]);
    op(&mut edit, "subdivide", &[]);
    assert_eq!(points(&says(&edit)).len(), 17);
    op(&mut edit, "simplify", &[("tolerance", 1e-4.into())]);
    assert_eq!(points(&says(&edit)).len(), 5);
    same_look(&was, &looks(&edit), 3e-3, "simplified");
    // bent by hand it goes through the place where the hand is
    op(
        &mut edit,
        "bend",
        &[
            ("indices", read("[1]")),
            ("t", 0.5.into()),
            ("by", [0.0, 0.0, 0.3].into()),
        ],
    );
    let node = orrastra_core::curve_of(&edit.state.scene, edit.state.active.as_ref().unwrap()).unwrap();
    let bent = orrastra_core::read_curve(&edit.state.scene, &edit.node(&node).unwrap()).unwrap();
    let mut before = curve(CURVE);
    op(&mut before, "set", &[("radius", 1.0.into()), ("tilt", 0.0.into())]);
    let old = orrastra_core::read_curve(
        &before.state.scene,
        &before
            .node(&orrastra_core::curve_of(&before.state.scene, before.state.active.as_ref().unwrap()).unwrap())
            .unwrap(),
    )
    .unwrap();
    let (a, b) = (old.line(2).unwrap()[3], bent.line(2).unwrap()[3]);
    assert!((b[2] - a[2] - 0.3).abs() < 2e-3, "{a:?} {b:?}");
}

#[test]
fn what_makes_no_sense_is_refused_in_words() {
    let mut edit = curve(CURVE);
    let mut why = |id: &str, all: &[(&str, Value)]| {
        let before = edit.state.scene.write();
        let why = try_it(&mut edit, id, all).expect_err(id).to_string();
        assert_eq!(before, edit.state.scene.write());
        why
    };
    assert!(
        why(
            "curve_edit",
            &[("op", "delete".into()), ("indices", read("[0, 1, 2, 3]"))]
        )
        .contains("at least two")
    );
    assert!(why("curve_edit", &[("op", "move".into()), ("indices", read("[9]"))]).contains("0 to 4"));
    assert!(why("curve_split", &[("point", 0.into())]).contains("end already"));
    assert!(why("curve_split", &[("point", 40.into())]).contains("no point 40"));
    assert!(why("curve_join", &[]).contains("Pick two"));
}
