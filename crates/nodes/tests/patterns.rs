// SPDX-License-Identifier: GPL-3.0-or-later
//! Steps made again in rows and rings: where the copies are, that they keep their numbers, and that they go along with the first.

mod works;

use std::sync::Arc;
use std::time::Instant;

use orrastra_field::{Gauge, Shape, Which};
use orrastra_nodes::Data;
use orrastra_scene::{Map, Node, Scene, Value};

use works::{Works, want, wire};

/// A hole of 2 cm in the top of the plate, at X -15 cm, 3 cm deep.
const HOLE: (&str, &str, &str) = (
    "hole",
    "cut",
    r#"{"shape": "circle", "size": [0.02, 0.02], "depth": 0.03, "center": [-0.15, 0, 0.04]}"#,
);

/// These steps on a plate of 40 x 26 x 8 cm.
fn scene(steps: &[(&str, &str, &str)]) -> Scene {
    let read = |text: &str| -> Map { Value::read(text).unwrap().map().unwrap().clone() };
    let mut scene = Scene::new();
    let plate = ("plate", "field_box", r#"{"size": [0.4, 0.26, 0.08]}"#);
    let mut last: Option<&str> = None;
    for (id, kind, settings) in [&plate].into_iter().chain(steps) {
        scene.set_node(id, Node::new(kind, read(settings), [0.0; 2]));
        if let Some(last) = last {
            wire(&mut scene, &format!("{last}.field"), &format!("{id}.field"));
        }
        last = Some(id);
    }
    scene
}

fn made(steps: &[(&str, &str, &str)]) -> Result<Arc<Shape>, String> {
    let (results, last) = (Works::new(2, 1 << 30, &[]), steps.last().unwrap().0);
    let results = results.work(&scene(steps), [last]);
    let outcome = &results.all[&want(last)];
    if let Some(wrong) = &outcome.wrong {
        return Err(format!("{wrong:?}"));
    }
    match &outcome.data.as_ref().unwrap()[0] {
        Data::Field(shape) => Ok(shape.clone()),
        _ => panic!("no shape"),
    }
}

fn pattern(settings: &str) -> String {
    format!(r#"{{"steps": [{{"step": "hole"}}], "center": [-0.15, 0, 0.04], {settings}}}"#)
}

fn holes(settings: &str) -> Arc<Shape> {
    made(&[HOLE, ("row", "pattern", &pattern(settings))]).unwrap()
}

/// How deep the shape lies under the top of the plate there, in millimeters.
fn deep(shape: &Arc<Shape>, x: f64, y: f64) -> i64 {
    let gauge = Gauge::new(shape);
    let met = gauge.probe().crossings([x, y, 1.0], [0.0, 0.0, -1.0], 2.0, 1e-7);
    (1000.0 * (met[0] - 0.96)).round() as i64
}

/// The places that have a hole, of all in steps of 2.5 cm on the plate.
fn seen(shape: &Arc<Shape>) -> Vec<[i32; 2]> {
    let places = (-4..=4).flat_map(|y| (-7..=7).map(move |x| [x, y]));
    let at = |[x, y]: &[i32; 2]| deep(shape, 0.025 * f64::from(*x), 0.025 * f64::from(*y)) == 30;
    places.filter(at).collect()
}

#[test]
fn rows_and_rings_put_each_copy_where_it_belongs() {
    assert_eq!(
        seen(&holes(r#""count": 3, "spacing": 0.1"#)),
        [[-6, 0], [-2, 0], [2, 0]]
    );
    // the last one is as far as it says, or as many as have room
    assert_eq!(
        seen(&holes(r#""count": 4, "fit": "length", "length": 0.3"#)),
        [[-6, 0], [-2, 0], [2, 0], [6, 0]]
    );
    assert_eq!(
        seen(&holes(r#""fit": "fill", "length": 0.29, "spacing": 0.1"#)),
        [[-6, 0], [-2, 0], [2, 0]]
    );
    assert_eq!(
        seen(&holes(r#""count": 2, "spacing": 0.1, "turn": 90"#)),
        [[-6, 0], [-6, 4]]
    );
    // several rows, every second one half a step on
    assert_eq!(
        seen(&holes(
            r#""count": 2, "spacing": 0.1, "rows": 2, "row_spacing": -0.05, "stagger": true"#
        )),
        [[-4, -2], [0, -2], [-6, 0], [-2, 0]]
    );
    // both ways
    let middle = r#"{"shape": "circle", "size": [0.02, 0.02], "depth": 0.03, "center": [0, 0, 0.04]}"#;
    let both = pattern(r#""count": 4, "spacing": 0.05, "centered": true"#);
    let both = made(&[("hole", "cut", middle), ("row", "pattern", &both)]).unwrap();
    assert_eq!(seen(&both), [[-2, 0], [0, 0], [2, 0], [4, 0]]);
    // round a middle: all the way without one on top of the first, and a part of the way with one at its end
    let ring = |more: &str| {
        let hole = r#"{"size": [0.02, 0.01], "depth": 0.03, "center": [0.1, 0, 0.04]}"#;
        let ring = format!(r#"{{"steps": [{{"step": "hole"}}], "layout": "ring", "center": [0, 0, 0.04], {more}}}"#);
        made(&[("hole", "cut", hole), ("ring", "pattern", &ring)]).unwrap()
    };
    let all = ring(r#""count": 4"#);
    assert_eq!(seen(&all), [[0, -4], [-4, 0], [4, 0], [0, 4]]);
    assert_eq!(seen(&ring(r#""count": 3, "angle": 180"#)), [[-4, 0], [4, 0], [0, 4]]);
    // each turned with the ring, or all alike
    assert_eq!([deep(&all, 0.008, 0.1), deep(&all, 0.0, 0.108)], [0, 30]);
    let alike = ring(r#""count": 4, "turns": false"#);
    assert_eq!([deep(&alike, 0.008, 0.1), deep(&alike, 0.0, 0.108)], [30, 0]);
}

/// Along a line that goes round the plate 3 cm inside of its edges, and over the plate with a hole left free in its middle.
#[test]
fn copies_follow_a_line_or_fill_an_area() {
    let round = "[[-0.15, -0.1], [0.15, -0.1], [0.15, 0.1], [-0.15, 0.1], [-0.15, -0.1]]";
    let along = |line: &str, more: &str| {
        let all = format!(
            r#"{{"steps": [{{"step": "hole"}}], "center": [0, 0, 0.04], "layout": "along", "path": "{line}", {more}}}"#
        );
        made(&[HOLE, ("row", "pattern", &all)]).unwrap()
    };
    // 1 m round it: 20 cm each, from where the first stands
    let fifth = [[-2, -4], [6, -4], [-6, 0], [-2, 4], [6, 4]];
    for more in [
        r#""fit": "length", "count": 5"#,
        r#""fit": "fill", "spacing": 0.19"#,
        r#""count": 9, "spacing": 0.2"#, // no more than go round once
    ] {
        let mut want = fifth.to_vec();
        want.sort_by_key(|p| (p[1], p[0]));
        assert_eq!(seen(&along(round, more)), want, "{more}");
    }
    // a line with two ends, to both sides of the first
    let open = "[[-0.15, -0.1], [-0.15, 0.1]]";
    let want = [[-6, -4], [-6, -2], [-6, 0], [-6, 2], [-6, 4]];
    assert_eq!(seen(&along(open, r#""fit": "fill", "spacing": 0.05"#)), want);

    // where a mirrored part has its middle, none lies partly in its own image: the last one goes, and those just in the middle stay
    let middles = format!("[{open}, [[-0.15, -1], [-0.15, 1], [-0.15, -1]], [[-1, 0.095], [1, 0.095], [-1, 0.095]]]");
    assert_eq!(seen(&along(&middles, r#""fit": "fill", "spacing": 0.05"#)), want[..4]);

    let over = |more: &str| {
        let plate = "[[[-0.2, -0.13], [0.2, -0.13], [0.2, 0.13], [-0.2, 0.13], [-0.2, -0.13]], [[-0.02, -0.02], [-0.02, 0.02], [0.02, 0.02], [0.02, -0.02], [-0.02, -0.02]]]";
        let all = format!(
            r#"{{"steps": [{{"step": "hole"}}], "center": [0, 0, 0.04], "layout": "area", "path": "{plate}", "spacing": 0.05,
                "row_spacing": 0.05, {more}}}"#
        );
        seen(&made(&[HOLE, ("row", "pattern", &all)]).unwrap())
    };
    // 7 in a row and 5 rows, less the one in the middle
    let all = over(r#""margin": 0.019"#);
    assert!(all.len() == 34 && !all.contains(&[0, 0]), "{all:?}");
    // 2 cm are free over the first row, under the last, and round the hole in the middle
    assert_eq!(over(r#""margin": 0.021"#).len(), 16);

    // a slot narrower than a copy, between its corners: none goes over it
    let slot = "[[[-0.2, -0.13], [0.2, -0.13], [0.2, 0.13], [-0.2, 0.13], [-0.2, -0.13]], [[0.006, -0.11], [0.006, 0.11], [0.012, 0.11], [0.012, -0.11], [0.006, -0.11]]]";
    let hole = HOLE.2.replace("circle", "box").replace("0.02, 0.02", "0.04, 0.04");
    let all = format!(
        r#"{{"steps": [{{"step": "hole"}}], "center": [0, 0, 0.04], "layout": "area", "path": "{slot}", "spacing": 0.05,
            "row_spacing": 0.05}}"#
    );
    let all = seen(&made(&[("hole", "cut", &hole), ("row", "pattern", &all)]).unwrap());
    assert!(all.len() > 20 && all.iter().all(|p| p[0] != 0), "{all:?}");

    // a round face, as two half circles and as four quarters: the 13 that lie in it, and the first
    let q = 2f64.sqrt() - 1.0;
    let quarters = format!("[[-0.12, 0, {q}], [0, -0.12, {q}], [0.12, 0, {q}], [0, 0.12, {q}], [-0.12, 0, {q}]]");
    for round in ["[[-0.12, 0, 1], [0.12, 0, 1], [-0.12, 0, 1]]", &quarters] {
        let all = format!(
            r#"{{"steps": [{{"step": "hole"}}], "center": [0, 0, 0.04], "layout": "area", "path": "{round}", "spacing": 0.05,
                "row_spacing": 0.05}}"#
        );
        let all = seen(&made(&[HOLE, ("row", "pattern", &all)]).unwrap());
        assert!(all.len() == 14 && all.contains(&[0, 4]), "{round}: {all:?}");
    }
}

#[test]
fn a_copy_keeps_its_number_and_what_was_changed_of_it() {
    let own = r#""spacing": 0.05, "rows": 2, "row_spacing": 0.05, "changes": [{"copy": 2, "skip": true},
        {"copy": 1, "deeper": 0.02}, {"copy": 10001, "move": [0, 0.025], "size": 0.5}]"#;
    for count in [3, 5] {
        let shape = holes(&format!(r#""count": {count}, {own}"#));
        let at = |i: i32, y: f64| deep(&shape, -0.15 + 0.05 * f64::from(i), y);
        assert_eq!([at(0, 0.0), at(1, 0.0), at(2, 0.0)], [30, 50, 0], "{count}");
        assert_eq!(
            [at(0, 0.05), at(1, 0.05), at(1, 0.075), at(2, 0.05)],
            [30, 0, 15, 30],
            "{count}"
        );
        // a click on the floor of a copy says which it is
        let face = Gauge::new(&shape).probe().face([-0.15, 0.05, 0.01]).unwrap();
        assert_eq!(
            (&*face.by, &face.copies[..]),
            ("hole", &[("row".into(), Which::Copy(10_000))][..])
        );
    }
}

/// Its walls once began to lean half of that much lower, so its mouth was another one.
#[test]
fn a_copy_that_goes_deeper_has_the_same_leaning_walls() {
    let hole = HOLE.2.replace("0.03", "0.03, \"taper\": 10");
    let row = pattern(r#""count": 2, "spacing": 0.05, "changes": [{"copy": 1, "deeper": 0.02}]"#);
    let shape = made(&[("hole", "cut", &hole), ("row", "pattern", &row)]).unwrap();
    let gauge = Gauge::new(&shape);
    let mut probe = gauge.probe();
    for i in 0..40 {
        for z in [0.039, 0.03, 0.02, 0.012] {
            let x = 0.0005 * f64::from(i);
            let [first, copy] = [-0.15, -0.1].map(|middle| probe.value([middle + x, 0.0, z]) < 0.0);
            assert_eq!(first, copy, "{x} {z}");
        }
    }
}

#[test]
fn the_copies_go_along_with_the_step_its_face_and_what_else_is_repeated() {
    // the bevel at its mouth, and a block on the same face, in a pattern of a pattern
    let hole = HOLE.2.replace("0.03", "0.03, \"bevel\": 0.005");
    let steps = r#"{"steps": [{"step": "hole"}, {"step": "row"}], "center": [0, 0, 0.04], "count": 2, "spacing": 0, "turn": 90,
        "rows": 2, "row_spacing": -0.05}"#;
    let row = pattern(r#""count": 2, "spacing": 0.1"#);
    let shape = made(&[
        ("hole", "cut", &hole),
        ("row", "pattern", &row),
        ("rows", "pattern", steps),
    ])
    .unwrap();
    for x in [-0.15, -0.1, -0.05, 0.0] {
        assert_eq!([deep(&shape, x, 0.0), deep(&shape, x + 0.0125, 0.0)], [30, 1], "{x}");
    }
    // a plate that gets higher takes cut and pattern along, as both hang on its top
    let on = |more: &str| {
        let face = r#""on": [{"kind": "face", "of": [{"shape": "plate", "face": "+z"}], "rest": [0, 0, 0.04], "at": [0, 0, 0.04],
            "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]], "out": [0, 0, 1]}]"#;
        format!("{}, {face}}}", more.trim_end_matches('}'))
    };
    let (hole, row) = (on(HOLE.2), on(&pattern(r#""count": 3, "spacing": 0.1"#)));
    let mut scene = scene(&[("hole", "cut", &hole), ("row", "pattern", &row)]);
    let mut plate = Node::clone(scene.nodes().get("plate").unwrap());
    plate.set("size", [0.4, 0.26, 0.12].into());
    scene.set_node("plate", plate);
    let results = Works::new(2, 1 << 30, &[]).work(&scene, ["row"]);
    let Data::Field(shape) = &results.all[&want("row")].data.as_ref().unwrap()[0] else {
        panic!("no shape")
    };
    assert_eq!([deep(shape, 0.05, 0.0), deep(shape, 0.0, 0.0)], [10, -20]);
}

#[test]
fn what_cannot_be_repeated_is_said() {
    let of = |steps: &str| made(&[HOLE, ("row", "pattern", steps)]);
    let why = of(r#"{"steps": [{"step": "plate"}]}"#).unwrap_err();
    assert!(why.contains("makes or changes the whole shape"), "{why}");
    let twist = ("twist", "field_mirror", "{}");
    let why = made(&[HOLE, twist, ("row", "pattern", &pattern(r#""count": 2"#))]).unwrap_err();
    assert!(why.contains("Move the pattern before that"), "{why}");
    let why = of(&pattern(r#""count": 1000, "rows": 11"#)).unwrap_err();
    assert!(why.contains("too many"), "{why}");
    // a step that is gone has no copies, and the rest stays
    assert_eq!(seen(&of(r#"{"steps": [{"step": "gone"}]}"#).unwrap()), [[-6, 0]]);
}

/// The work for each picture of a drag, on the processor: the nodes, and the shape made ready.
#[test]
fn a_thousand_copies_are_made_ready_in_a_moment() {
    let many = pattern(r#""count": 40, "spacing": 0.0075, "rows": 25, "row_spacing": 0.004"#);
    let start = Instant::now();
    let shape = made(&[HOLE, ("row", "pattern", &many)]).unwrap();
    let nodes = start.elapsed();
    let gauge = Gauge::new(&shape);
    let (written, left_out) = orrastra_field::Written::all(&gauge);
    println!("nodes {nodes:?}, all {:?}", start.elapsed());
    assert!(left_out.is_empty());
    assert!(written[0].0.steps.len() > 1000);
}
