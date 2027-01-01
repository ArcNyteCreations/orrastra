// SPDX-License-Identifier: GPL-3.0-or-later
//! What comes of faces that are pulled out or pushed in, and that it goes along with them.

#[path = "../../field/tests/dice/mod.rs"]
#[allow(dead_code)] // only its rolls are used here
mod dice;
mod works;

use std::sync::Arc;

use dice::Dice;
use orrastra_field::{Gauge, Shape};
use orrastra_nodes::Data;
use orrastra_scene::{Map, Node, Scene, Value};

use works::{Works, want, wire};

type P3 = [f64; 3];

/// A plate of 40 x 26 x 8 cm, what comes after it, and the faces of these steps, each by a place on it.
fn made(steps: &[(&str, &str, &str)], faces: &[(&str, &str, P3)], settings: &str) -> Arc<Shape> {
    let read = |text: &str| -> Map { Value::read(text).unwrap().map().unwrap().clone() };
    let face = |(by, side, at): &(&str, &str, P3)| {
        let at = format!("[{}, {}, {}]", at[0], at[1], at[2]);
        format!(r#"{{"kind": "face", "of": [{{"shape": "{by}", "face": "{side}"}}], "rest": {at}, "at": {at}}}"#)
    };
    let faces: Vec<String> = faces.iter().map(face).collect();
    let mut own = read(settings);
    own.set("faces", Value::read(&format!("[{}]", faces.join(", "))).unwrap());
    let mut scene = Scene::new();
    let mut last: Option<&str> = None;
    let plate = ("plate", "field_box", r#"{"size": [0.4, 0.26, 0.08]}"#);
    let first = if steps.first().is_some_and(|s| s.0 == "plate") {
        None
    } else {
        Some(plate)
    };
    let all = first.iter().chain(steps).map(|(id, kind, s)| (*id, *kind, read(s)));
    for (id, kind, settings) in all.chain([("out", "extrude_faces", own)]) {
        scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
        if let Some(last) = last {
            wire(&mut scene, &format!("{last}.field"), &format!("{id}.field"));
        }
        last = Some(id);
    }
    let results = Works::new(2, 1 << 30, &[]).work(&scene, ["out"]);
    let outcome = &results.all[&want("out")];
    assert!(outcome.wrong.is_none(), "{:?}", outcome.wrong);
    match &outcome.data.as_ref().unwrap()[0] {
        Data::Field(shape) => shape.clone(),
        _ => panic!("no shape"),
    }
}

/// Which of these places have material, and how far it is to the surface where that is given.
#[track_caller]
fn holds(shape: &Arc<Shape>, all: &[(P3, bool)]) {
    let gauge = Gauge::new(shape);
    let mut probe = gauge.probe();
    for (p, there) in all {
        let v = probe.value(*p);
        assert_eq!(v < 0.0, *there, "{v} at {p:?}");
        assert!(v.abs() > 1e-7, "a skin at {p:?}");
    }
}

/// No skin is left in the air: a line from there meets the shape where it should.
#[track_caller]
fn meets(shape: &Arc<Shape>, from: P3, way: P3, at: &[f64]) {
    let gauge = Gauge::new(shape);
    let met = gauge.probe().crossings(from, way, 2.0, 1e-7);
    let right = met.len() == at.len() && met.iter().zip(at).all(|(a, b)| (a - b).abs() < 1e-5);
    assert!(right, "{met:?} instead of {at:?}");
}

const TOP: (&str, &str, P3) = ("plate", "+z", [0.1, 0.05, 0.04]);
const DOWN: P3 = [0.0, 0.0, -1.0];
const HOLE: (&str, &str, &str) = (
    "hole",
    "cut",
    r#"{"shape": "circle", "size": [0.06, 0.06], "depth": 0.03, "center": [-0.1, 0, 0.04]}"#,
);
const BLOCK: (&str, &str, &str) = (
    "block",
    "cut",
    r#"{"mode": "add", "size": [0.06, 0.06], "depth": 0.02, "center": [0.1, -0.05, 0.04]}"#,
);

#[test]
fn a_face_goes_out_and_in_with_all_of_its_outline() {
    let out = made(&[], &[TOP], r#"{"distance": 0.05}"#);
    meets(&out, [0.199, 0.129, 1.0], DOWN, &[0.91, 1.04]);
    meets(&out, [-1.0, 0.0, 0.06], [1.0, 0.0, 0.0], &[0.8, 1.2]);
    meets(&out, [0.21, 0.0, 1.0], DOWN, &[]);
    // in: shorter, without a skin above or beside it
    let into = made(&[], &[TOP], r#"{"distance": -0.03}"#);
    meets(&into, [0.199, 0.129, 1.0], DOWN, &[0.99, 1.04]);
    meets(&into, [-1.0, 0.0, 0.03], [1.0, 0.0, 0.0], &[]);
    let gauge = Gauge::new(&into);
    assert!(gauge.probe().value([0.2, 0.0, 0.03]) > 0.015);
    // nothing for nothing, and never all of a part
    holds(
        &made(&[], &[TOP], "{}"),
        &[([0.0, 0.0, 0.039], true), ([0.0, 0.0, 0.041], false)],
    );
    let all = made(&[], &[TOP], r#"{"distance": -0.5}"#);
    meets(&all, [0.0, 0.0, 1.0], DOWN, &[1.0392, 1.04]);
}

#[test]
fn a_rim_stays_around_it_and_deep_enough_it_is_a_hole() {
    let pocket = made(&[], &[TOP], r#"{"distance": -0.03, "inset": 0.02}"#);
    meets(&pocket, [0.179, 0.109, 1.0], DOWN, &[0.99, 1.04]);
    meets(&pocket, [0.181, 0.0, 1.0], DOWN, &[0.96, 1.04]);
    for through in ["-0.08", "-0.2"] {
        let hole = made(&[], &[TOP], &format!(r#"{{"distance": {through}, "inset": 0.02}}"#));
        meets(&hole, [0.179, 0.109, 1.0], DOWN, &[]);
        meets(&hole, [0.0, 0.0, 1.0], DOWN, &[]);
        meets(&hole, [0.0, 0.125, 1.0], DOWN, &[0.96, 1.04]);
    }
    let step = made(&[], &[TOP], r#"{"distance": 0.03, "inset": 0.02}"#);
    meets(&step, [0.179, 0.109, 1.0], DOWN, &[0.93, 1.04]);
    meets(&step, [0.19, 0.0, 1.0], DOWN, &[0.96, 1.04]);
    // larger than the face: it hangs over, and the other way it cuts wider than the face is
    let over = made(&[], &[TOP], r#"{"distance": 0.03, "inset": -0.02}"#);
    meets(&over, [0.21, 0.0, 1.0], DOWN, &[0.93, 0.96]);
    meets(&over, [0.1, 0.0, 1.0], DOWN, &[0.93, 1.04]);
    // it stops in the middle
    let most = made(&[], &[TOP], r#"{"distance": 0.03, "inset": 5}"#);
    meets(&most, [0.19, 0.0, 1.0], DOWN, &[0.96, 1.04]);
    meets(&most, [0.06, 0.0, 1.0], DOWN, &[0.93, 1.04]);
}

#[test]
fn what_is_in_the_face_stays() {
    let steps = [HOLE, BLOCK];
    let at = |x: f64, y: f64| [x, y, 1.0];
    // out past the top of the block: that and the pocket go on as holes
    let out = made(&steps, &[TOP], r#"{"distance": 0.05}"#);
    meets(&out, at(-0.1, 0.0), DOWN, &[0.99, 1.04]);
    meets(&out, at(-0.071, 0.0), DOWN, &[0.99, 1.04]);
    meets(&out, at(-0.069, 0.0), DOWN, &[0.91, 1.04]);
    meets(&out, at(0.1, -0.05), DOWN, &[0.94, 1.04]);
    meets(&out, at(0.071, -0.05), DOWN, &[0.94, 1.04]);
    meets(&out, at(0.069, -0.05), DOWN, &[0.91, 1.04]);
    // not as far as that: the block sticks out
    let less = made(&steps, &[TOP], r#"{"distance": 0.01}"#);
    meets(&less, at(0.1, -0.05), DOWN, &[0.94, 1.04]);
    meets(&less, at(0.0, 0.0), DOWN, &[0.95, 1.04]);
    // in: the block goes down with it, and a pocket that isn't as deep as that is gone
    let into = made(&steps, &[TOP], r#"{"distance": -0.05}"#);
    meets(&into, at(0.1, -0.05), DOWN, &[0.94, 1.04]);
    meets(&into, at(0.129, -0.05), DOWN, &[0.94, 1.04]);
    meets(&into, at(0.131, -0.05), DOWN, &[1.01, 1.04]);
    meets(&into, at(-0.1, 0.0), DOWN, &[1.01, 1.04]);
    meets(&into, at(-0.071, 0.0), DOWN, &[1.01, 1.04]);
    let into = made(&steps, &[TOP], r#"{"distance": -0.02}"#);
    meets(&into, at(-0.1, 0.0), DOWN, &[0.99, 1.04]);
    meets(&into, at(-0.069, 0.0), DOWN, &[0.98, 1.04]);
    meets(&into, at(-0.0701, 0.0), DOWN, &[0.99, 1.04]);
    // with a rim there is one around each of them
    let rim = made(&steps, &[TOP], r#"{"distance": -0.02, "inset": 0.01}"#);
    meets(&rim, at(-0.065, 0.0), DOWN, &[0.96, 1.04]);
    meets(&rim, at(0.065, -0.05), DOWN, &[0.96, 1.04]);
    meets(&rim, at(0.0, 0.0), DOWN, &[0.98, 1.04]);
    // the block alone, down through the plate it stands on, without its edges left in the air
    let gone = made(&steps, &[("block", "+z", [0.0, 0.0, 0.02])], r#"{"distance": -0.2}"#);
    meets(&gone, at(0.1, -0.05), DOWN, &[]);
    meets(&gone, at(0.129, -0.05), DOWN, &[]);
    meets(&gone, at(0.1305, -0.05), DOWN, &[0.96, 1.04]);
}

#[test]
fn a_pipe_stays_open_and_a_pin_in_a_hole_stays() {
    let bore = (
        "bore",
        "cut",
        r#"{"shape": "circle", "size": [0.04, 0.04], "depth": 0.03, "center": [0.1, -0.05, 0.06]}"#,
    );
    let pipe = made(
        &[BLOCK, bore],
        &[("plate", "+z", [0.0, 0.05, 0.04])],
        r#"{"distance": 0.01}"#,
    );
    meets(&pipe, [0.1, -0.05, 1.0], DOWN, &[0.97, 1.04]);
    meets(&pipe, [0.075, -0.05, 1.0], DOWN, &[0.94, 1.04]);
    meets(&pipe, [0.0, 0.05, 1.0], DOWN, &[0.95, 1.04]);
    let pin = (
        "pin",
        "cut",
        r#"{"mode": "add", "shape": "circle", "size": [0.02, 0.02], "depth": 0.025, "center": [-0.1, 0, 0.01]}"#,
    );
    let pinned = made(&[HOLE, pin], &[TOP], r#"{"distance": -0.01}"#);
    meets(&pinned, [-0.1, 0.0, 1.0], DOWN, &[0.965, 1.04]);
    meets(&pinned, [-0.08, 0.0, 1.0], DOWN, &[0.99, 1.04]);
    meets(&pinned, [0.0, 0.0, 1.0], DOWN, &[0.97, 1.04]);
}

#[test]
fn faces_side_by_side_go_together_or_each_on_its_own() {
    let side = ("plate", "+x", [0.2, 0.0, 0.0]);
    let both = made(&[], &[TOP, side], r#"{"distance": 0.05}"#);
    meets(&both, [0.249, 0.0, 1.0], DOWN, &[0.91, 1.04]);
    meets(&both, [0.0, 0.0, 1.0], DOWN, &[0.91, 1.04]);
    let each = made(&[], &[TOP, side], r#"{"distance": 0.05, "together": false}"#);
    meets(&each, [0.249, 0.0, 1.0], DOWN, &[0.96, 1.04]);
    // one rim around both
    let rim = made(&[], &[TOP, side], r#"{"distance": 0.05, "inset": 0.02}"#);
    meets(&rim, [0.249, 0.0, 1.0], DOWN, &[0.91, 1.02]);
    meets(&rim, [0.249, 0.12, 1.0], DOWN, &[]);
    let into = made(&[], &[TOP, side], r#"{"distance": -0.02}"#);
    meets(&into, [0.19, 0.0, 1.0], DOWN, &[]);
    meets(&into, [0.179, 0.0, 1.0], DOWN, &[0.98, 1.04]);
}

#[test]
fn roundings_go_under_and_it_follows_when_the_part_is_resized() {
    let round = (
        "plate",
        "field_box",
        r#"{"size": [0.4, 0.26, 0.08], "corner_radius": 0.01}"#,
    );
    let out = made(&[round], &[TOP], r#"{"distance": 0.05}"#);
    meets(&out, [-1.0, 0.0, 0.035], [1.0, 0.0, 0.0], &[0.8, 1.2]);
    let larger = ("plate", "field_box", r#"{"size": [0.6, 0.26, 0.1]}"#);
    let pocket = made(&[larger], &[TOP], r#"{"distance": -0.03, "inset": 0.02}"#);
    meets(&pocket, [0.279, 0.0, 1.0], DOWN, &[0.98, 1.05]);
    meets(&pocket, [0.281, 0.0, 1.0], DOWN, &[0.95, 1.05]);
}

/// Chance cuts and blocks on the plate, and its top goes out, in, or both with a rim. Lines from above meet it where they did before,
/// so much higher or lower.
#[test]
fn of_chance_parts_the_face_goes_where_it_should() {
    let mut looked = 0;
    for seed in 0..24 {
        let mut dice = Dice(6_007 * seed + 11);
        let names: Vec<String> = (0..6).map(|i| format!("c{i}")).collect();
        let many = 1 + dice.of(5) as usize;
        let settings = (0..many).map(|_| {
            let (x, y) = (dice.roll(-0.2, 0.2), dice.roll(-0.13, 0.13));
            let mode = ["cut", "cut", "add"][dice.of(3) as usize];
            let outline = ["box", "circle", "ngon"][dice.of(3) as usize];
            let (wide, high) = (dice.roll(0.02, 0.1), dice.roll(0.02, 0.1));
            let (turn, deep, until) = (dice.roll(-90.0, 90.0), dice.roll(0.005, 0.06), dice.of(4));
            let until = if until == 0 && mode == "cut" {
                "through"
            } else {
                "depth"
            };
            format!(
                r#"{{"mode": "{mode}", "shape": "{outline}", "size": [{wide}, {high}], "turn": {turn}, "depth": {deep},
                    "until": "{until}", "center": [{x}, {y}, 0.04]}}"#
            )
        });
        let settings: Vec<String> = settings.collect();
        let steps: Vec<_> = names.iter().zip(&settings).map(|(n, s)| (&**n, "cut", &**s)).collect();
        let before = Gauge::new(&made(&steps, &[TOP], "{}"));
        let mut probe = before.probe();
        // a place on the top that is still there
        let from = (0..50).map(|_| [dice.roll(-0.2, 0.2), dice.roll(-0.13, 0.13), 1.0]);
        let on = from.into_iter().find(|p| {
            probe
                .crossings(*p, DOWN, 2.0, 1e-7)
                .first()
                .is_some_and(|f| (f - 0.96).abs() < 1e-6)
        });
        let Some([x, y, _]) = on else { continue };
        let far = dice.roll(0.005, 0.07) * if dice.of(2) == 0 { 1.0 } else { -1.0 };
        let after = Gauge::new(&made(
            &steps,
            &[("plate", "+z", [x, y, 0.04])],
            &format!(r#"{{"distance": {far}}}"#),
        ));
        let mut moved = after.probe();
        for _ in 0..40 {
            let p = [dice.roll(-0.22, 0.22), dice.roll(-0.15, 0.15), 1.0];
            let was = probe.crossings(p, DOWN, 2.0, 1e-7);
            let is = moved.crossings(p, DOWN, 2.0, 1e-7);
            // right beside a wall the line goes along it
            let beside = [[1e-3, 0.0], [-1e-3, 0.0], [0.0, 1e-3], [0.0, -1e-3]]
                .iter()
                .any(|[a, b]| {
                    let near = probe.crossings([p[0] + a, p[1] + b, 1.0], DOWN, 2.0, 1e-7);
                    near.len() != was.len() || near.iter().zip(&was).any(|(a, b)| (a - b).abs() > 1e-5)
                });
            if beside {
                continue;
            }
            looked += 1;
            let same = |a: &[f64]| a.len() == is.len() && a.iter().zip(&is).all(|(a, b)| (a - b).abs() < 1e-5);
            // pushed further than it is thick it is open there
            let open = was.first().is_some_and(|f| (f - 0.96).abs() < 1e-6) && far < 0.0 && was[1] - was[0] <= -far;
            let goes = was.first().is_some_and(|f| (f - 0.96).abs() < 1e-6);
            let should: Vec<f64> = match goes {
                true if open => was[2..].to_vec(),
                true => std::iter::once(was[0] - far).chain(was[1..].iter().copied()).collect(),
                false => was.clone(),
            };
            // of pockets with several floors in one, those over the new face go down with it
            let floors = was
                .first()
                .is_some_and(|f| *f > 0.96 + 1e-6 && *f < 0.96 - far && was[1] > 0.96 - far);
            let lowered: Vec<f64> = match floors {
                true => std::iter::once(0.96 - far).chain(was[1..].iter().copied()).collect(),
                false => was.clone(),
            };
            // what is not joined to the place that was picked is a face of its own
            assert!(
                same(&should) || same(&was) || same(&lowered),
                "seed {seed}, {far} at {p:?}: {is:?}, it was {was:?}\n{settings:?}"
            );
        }
    }
    assert!(looked > 500, "{looked}");
}

/// A block put in later fills the pocket whose floor had been taken: the step leaves that face out. It broke, and the object had no
/// shape any more.
#[test]
fn a_face_that_is_covered_by_now_is_left_out() {
    let pocket = (
        "pocket",
        "cut",
        r#"{"mode": "cut", "center": [0, 0, 0.04], "size": [0.1, 0.1], "depth": 0.03}"#,
    );
    let fill = (
        "fill",
        "cut",
        r#"{"mode": "add", "center": [0, 0, 0], "size": [0.2, 0.2], "depth": 0.06}"#,
    );
    let floor = [("pocket", "-z", [0.0, 0.0, 0.01])];
    for (far, goes) in [(-0.02, [0.0, 0.0, 0.0]), (0.01, [0.0, 0.0, 0.015])] {
        let settings = format!(r#"{{"distance": {far}}}"#);
        holds(&made(&[pocket], &floor, &settings), &[(goes, far > 0.0)]);
        holds(
            &made(&[pocket, fill], &floor, &settings),
            &[(goes, true), ([0.0, 0.0, 0.059], true)],
        );
    }
}

/// What stands on a wall beside a face that is pushed in stays as it is. Up to a tenth of the face's size was cut out of it.
#[test]
fn what_stands_beside_it_stays() {
    for shape in [r#""circle", "size": [0.06, 0.06]"#, r#""box", "size": [0.01, 0.06]"#] {
        let boss = format!(
            r#"{{"mode": "add", "shape": {shape}, "depth": 0.05, "center": [0.03, -0.13, 0], "rotation": [90, 0, 0]}}"#
        );
        let steps = [("boss", "cut", &*boss)];
        let was = Gauge::new(&made(&steps, &[], "{}"));
        let pushed = made(&steps, &[("plate", "+z", [0.0, 0.0, 0.04])], r#"{"distance": -0.05}"#);
        holds(
            &pushed,
            &[
                ([0.03, -0.12, 0.0], false),
                ([-0.15, 0.1, 0.0], false),
                ([0.0, 0.0, -0.02], true),
            ],
        );
        let pushed = Gauge::new(&pushed);
        let (mut was, mut is) = (was.probe(), pushed.probe());
        let mut looked = 0;
        for i in 0..40_000 {
            let [x, y, z] =
                [(i % 50, 0.0014), (i / 50 % 20, 0.0026), (i / 1000, 0.0017)].map(|(i, by)| f64::from(i) * by);
            // half a millimeter goes at the most
            let p = [x - 0.0043, -0.1308 - y, z - 0.034];
            if was.value(p) < -1e-6 {
                looked += 1;
                assert!(is.value(p) < 0.0, "{p:?} is gone");
            }
        }
        assert!(looked > 2000, "{looked}");
    }
}

#[test]
fn round_cuts_over_the_border_stay_round() {
    let centers = [[0.2, 0.05], [0.2, -0.06], [-0.2, 0.0], [0.05, 0.13], [-0.08, -0.13]];
    let texts = centers.map(|[x, y]| {
        format!(r#"{{"shape": "circle", "size": [0.06, 0.06], "depth": 0.02, "center": [{x}, {y}, 0.04]}}"#)
    });
    let names = ["a", "b", "c", "d", "e"];
    let steps: Vec<_> = names
        .iter()
        .zip(&texts)
        .map(|(name, text)| (*name, "cut", &**text))
        .collect();
    let face = ("plate", "+z", [0.0, 0.0, 0.04]);
    let out = Gauge::new(&made(&steps, &[face], r#"{"distance": 0.03}"#));
    let pocket = Gauge::new(&made(&steps, &[face], r#"{"distance": -0.015, "inset": 0.01}"#));
    let (mut out, mut pocket) = (out.probe(), pocket.probe());
    let mut dice = Dice(7);
    for _ in 0..4000 {
        let [x, y]: [f64; 2] = [dice.roll(-0.2, 0.2), dice.roll(-0.13, 0.13)];
        // how far it is to the outline of the face
        let sides = (0.2f64 - x.abs()).min(0.13 - y.abs());
        let round = centers.iter().map(|c| (x - c[0]).hypot(y - c[1]) - 0.03);
        let far = round.fold(sides, f64::min);
        for (probe, z, goes, rim) in [(&mut out, 0.06, true, 0.0), (&mut pocket, 0.03, false, 0.01)] {
            if (far - rim).abs() > 2e-5 && (goes || far > 2e-5) {
                assert_eq!(probe.value([x, y, z]) < 0.0, (far > rim) == goes, "{far} at {x} {y}");
            }
        }
    }
}

/// Over a border with holes the pocket went out by a fraction of a millimeter, and from afar the view took that for a wall at the old
/// height.
#[test]
fn nothing_seems_to_stand_where_holes_cross_the_border() {
    let cube = ("plate", "field_box", r#"{"size": [1, 1, 1]}"#);
    let grid = [-0.5, -0.25, 0.0, 0.25, 0.5];
    let grid: Vec<[f64; 2]> = grid.iter().flat_map(|x| grid.map(|y| [*x, y])).collect();
    for holes in [vec![[-0.25, 0.5], [0.25, 0.5]], vec![[-0.5, 0.0], [0.25, 0.5]], grid] {
        let cut = |[x, y]: &[f64; 2]| {
            format!(r#"{{"shape": "circle", "size": [0.09, 0.09], "depth": 0.05, "center": [{x}, {y}, 0.5]}}"#)
        };
        let all: Vec<_> = holes
            .iter()
            .map(cut)
            .enumerate()
            .map(|(i, c)| (format!("c{i}"), c))
            .collect();
        let steps = all.iter().map(|(id, settings)| (&**id, "cut", &**settings));
        let steps: Vec<_> = [cube].into_iter().chain(steps).collect();
        let shape = made(&steps, &[("plate", "+z", [0.1, 0.1, 0.5])], r#"{"distance": -0.2}"#);
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        // a cut that isn't as deep is gone, and there is no post where its floor was
        for [x, y] in &holes {
            let p = [x.clamp(-0.48, 0.48), y.clamp(-0.48, 0.48)];
            assert!(
                probe.value([p[0], p[1], 0.305]) > 0.0 && probe.value([p[0], p[1], 0.295]) < 0.0,
                "{p:?}"
            );
        }
        for i in 0..200 {
            let u = (f64::from(i) + 0.5) / 200.0 - 0.5;
            // beside the wall of a hole the two cuts meet
            if [-0.5, -0.25, 0.0, 0.25, 0.5]
                .iter()
                .any(|x: &f64| ((u - x).abs() - 0.045).abs() < 0.03)
            {
                continue;
            }
            for [x, y] in [[u, 0.5], [u, -0.5], [0.5, u], [-0.5, u]] {
                let gap = probe.value([x, y, 0.47]);
                assert!(gap > 0.01, "{gap} at {x} {y} with {} holes", holes.len());
            }
        }
    }
}
