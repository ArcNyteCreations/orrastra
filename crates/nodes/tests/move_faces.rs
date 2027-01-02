// SPDX-License-Identifier: GPL-3.0-or-later
//! Faces that go out, in or at a tilt, with the walls beside them carried on.

#[path = "../../field/tests/dice/mod.rs"]
#[allow(dead_code)] // only its rolls are used here
mod dice;
mod works;

use std::sync::Arc;

use dice::Dice;
use orrastra_field::{Gauge, NetMaker, Shape, Twin};
use orrastra_nodes::{Anchor, Data};
use orrastra_scene::{Map, Node, Scene, Value};

use works::{Works, want, wire};

type P3 = [f64; 3];

fn dot(a: P3, b: P3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

/// What comes of these steps, one after the other.
fn made(steps: &[(&str, &str, String)]) -> Arc<Shape> {
    let mut scene = Scene::new();
    let mut last: Option<&str> = None;
    for (id, kind, settings) in steps {
        let settings: Map = Value::read(settings).unwrap().map().unwrap().clone();
        scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
        if let Some(last) = last {
            wire(&mut scene, &format!("{last}.field"), &format!("{id}.field"));
        }
        last = Some(id);
    }
    let results = Works::new(2, 1 << 30, &[]).work(&scene, [last.unwrap()]);
    let outcome = &results.all[&want(last.unwrap())];
    assert!(outcome.wrong.is_none(), "{:?}", outcome.wrong);
    match &outcome.data.as_ref().unwrap()[0] {
        Data::Field(shape) => shape.clone(),
        _ => panic!("no shape"),
    }
}

fn face(by: &str, side: &str, at: P3) -> String {
    format!(r#"{{"kind": "face", "of": [{{"shape": "{by}", "face": "{side}"}}], "rest": {at:?}, "at": {at:?}}}"#)
}

/// A block with an outline of chance that only bends outward is what lies under all its sides. With one or two of them moved or
/// tilted, it is what lies under the sides with these in their new places, however slanted the others are.
#[test]
fn the_sides_beside_it_are_carried_on() {
    let (mut looked, mut came, mut went) = (0, 0, 0);
    for seed in 0..120 {
        let mut dice = Dice(7_919 * seed + 3);
        let n = 3 + dice.of(5) as usize;
        let mut turns: Vec<f64> = (0..n).map(|i| (i as f64 + dice.roll(-0.35, 0.35)) / n as f64).collect();
        turns.sort_by(f64::total_cmp);
        let points = turns.iter().map(|t| {
            let (sin, cos) = (t * std::f64::consts::TAU).sin_cos();
            [0.3 * cos, 0.3 * sin]
        });
        let points: Vec<[f64; 2]> = points.collect();
        let tall = dice.roll(0.1, 0.3);
        // each side by its normal and how far out it is
        let mut planes: Vec<(String, P3, f64, P3)> = vec![];
        for i in 0..n {
            let (a, b) = (points[i], points[(i + 1) % n]);
            let long = (b[0] - a[0]).hypot(b[1] - a[1]);
            let out = [(b[1] - a[1]) / long, (a[0] - b[0]) / long, 0.0];
            let on = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1]), 0.0];
            planes.push((format!("s{i}"), out, dot(out, on), on));
        }
        for (side, z) in [("+z", 1.0), ("-z", -1.0)] {
            planes.push((side.into(), [0.0, 0.0, z], 0.5 * tall, [0.0, 0.0, 0.5 * z * tall]));
        }
        let first = dice.of(planes.len() as u32) as usize;
        let second = (first + 1 + dice.of(planes.len() as u32 - 1) as usize) % planes.len();
        let picked = if dice.of(2) == 0 {
            vec![first]
        } else {
            vec![first, second]
        };
        let (far, x, y) = (dice.roll(-0.04, 0.04), dice.roll(-15.0, 15.0), dice.roll(-15.0, 15.0));
        let drawn = format!(r#"{{"shape": "lasso", "size": [1, 1, {tall}], "points": "{points:?}"}}"#);
        let block = ("block", "field_outline", drawn);
        let whole = made(std::slice::from_ref(&block));
        let faces: Vec<String> = picked
            .iter()
            .map(|i| face("block", &planes[*i].0, planes[*i].3))
            .collect();
        let step = format!(
            r#"{{"distance": {far}, "tilt_x": {x}, "tilt_y": {y}, "faces": [{}]}}"#,
            faces.join(", ")
        );
        for i in &picked {
            let (name, _, _, on) = planes[*i].clone();
            let handle = orrastra_field::Face {
                by: "block".into(),
                solid: 0,
                side: name,
                copies: vec![],
            };
            let rims = Twin::new(&whole).rims(&handle, on, on, &[]).unwrap().unwrap();
            let all = || rims.all[0].points.iter();
            let middle = [0, 1].map(|k| {
                let (low, high) = all().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[k]), b.max(p[k])));
                0.5 * (low + high)
            });
            let up = [-y.to_radians().tan(), x.to_radians().tan()];
            let long = (1.0 + up[0] * up[0] + up[1] * up[1]).sqrt();
            let out = rims.at.turn([-up[0] / long, -up[1] / long, 1.0 / long]);
            let on = rims.at.outside([middle[0], middle[1], far]);
            (planes[*i].1, planes[*i].2) = (out, dot(out, on));
        }
        let moved = made(&[block, ("out", "move_faces", step.clone())]);
        let (was, is) = (Gauge::new(&whole), Gauge::new(&moved));
        let (mut was, mut is) = (was.probe(), is.probe());
        for _ in 0..400 {
            let mut p = [dice.roll(-0.45, 0.45), dice.roll(-0.45, 0.45), dice.roll(-0.3, 0.3)];
            if dice.of(2) == 0 {
                // near where a face went
                let (_, out, off, _) = &planes[picked[dice.of(picked.len() as u32) as usize]];
                let by = off - dot(*out, p) + dice.roll(-0.03, 0.03);
                p = [0, 1, 2].map(|k| p[k] + by * out[k]);
            }
            let far = planes
                .iter()
                .map(|(_, out, off, _)| dot(*out, p) - off)
                .fold(f64::MIN, f64::max);
            if far.abs() < 1e-5 {
                continue;
            }
            looked += 1;
            let before = was.value(p) < 0.0;
            came += usize::from(!before && far < 0.0);
            went += usize::from(before && far > 0.0);
            let value = is.value(p);
            assert!(
                (value < 0.0) == (far < 0.0),
                "seed {seed}: {far} away from {p:?} it says {value}, {picked:?} of {n} sides, {step}"
            );
        }
    }
    assert!(looked > 30_000 && came > 300 && went > 300, "{looked} {came} {went}");
}

/// A plate with a hole through it, a pocket and a round post, tilted on top: the hole stays open, the pocket keeps its floor, and
/// what stands on the face stays as it is.
#[test]
fn what_is_in_a_tilted_face_stays() {
    let cut = |how: &str| format!(r#"{{"mode": {how}, "center": [0.1, 0, 0.04]}}"#);
    let hole = cut(r#""cut", "shape": "circle", "size": [0.06, 0.06], "depth": 0.3"#);
    let pocket = hole.replace("0.1, 0,", "-0.1, 0,").replace("0.3", "0.02");
    let steps = |faces: &str, far: f64, tilt: f64| {
        made(&[
            ("plate", "field_box", r#"{"size": [0.4, 0.26, 0.08]}"#.into()),
            ("hole", "cut", hole.clone()),
            ("pocket", "cut", pocket.clone()),
            (
                "out",
                "move_faces",
                format!(r#"{{"distance": {far}, "tilt_y": {tilt}, "faces": [{faces}]}}"#),
            ),
        ])
    };
    let top = face("plate", "+z", [0.0, 0.1, 0.04]);
    for (far, tilt) in [(0.01, 0.0), (0.03, 4.0), (-0.005, 0.0), (0.0, 2.0), (0.0, -2.0)] {
        let shape = steps(&top, far, tilt);
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        let mut dice = Dice(11);
        for _ in 0..4000 {
            let p = [dice.roll(-0.22, 0.22), dice.roll(-0.14, 0.14), dice.roll(-0.05, 0.1)];
            let over = 0.04 + far - f64::to_radians(tilt).tan() * p[0];
            let out = [p[0].abs() - 0.2, p[1].abs() - 0.13, -0.04 - p[2], p[2] - over];
            let out = out.into_iter().fold(f64::MIN, f64::max);
            let hole = 0.03 - (p[0] - 0.1).hypot(p[1]);
            let pocket = (0.03 - (p[0] + 0.1).hypot(p[1])).min(p[2] - 0.02);
            let value = out.max(hole).max(pocket);
            if value.abs() > 1e-4 {
                let is = probe.value(p);
                assert!((is < 0.0) == (value < 0.0), "{far} {tilt}: {is} at {p:?}, not {value}");
            }
        }
    }
}

/// The end of a drum with holes, some over its border. Where nothing of a hole would be taken or filled it is left out of the steps, and a
/// notch at the border is round as it was. A pin that stands in a hole stays. Places right beside the walls find a skin
/// that was left there.
#[test]
fn an_end_with_holes_over_its_border_goes_as_a_whole() {
    let holes: Vec<[f64; 2]> = (0..25)
        .map(|i| [0.08 * f64::from(i % 5) - 0.16, 0.08 * f64::from(i / 5) - 0.16])
        .collect();
    let names: Vec<String> = (0..25).map(|i| format!("h{i:02}")).collect();
    let mut drum = vec![("drum", "field_cylinder", r#"{"radius": 0.25, "height": 1}"#.to_owned())];
    for ([x, y], name) in holes.iter().zip(&names) {
        let hole = r#""mode": "cut", "shape": "circle", "size": [0.05, 0.05], "depth": 0.05"#;
        drum.push((name, "cut", format!(r#"{{{hole}, "center": [{x}, {y}, 0.5]}}"#)));
    }
    let pin = r#"{"mode": "add", "shape": "circle", "size": [0.02, 0.02], "depth": 0.03, "center": [0, 0, 0.45]}"#;
    let steps_of = |shape: &Arc<Shape>| {
        let gauge = Gauge::new(shape);
        orrastra_field::Written::all(&gauge)
            .0
            .iter()
            .map(|w| w.0.steps.len())
            .sum::<usize>()
    };
    for (has_pin, far, tilt) in [
        (false, 0.0, 2.0),
        (false, 0.0, 14.0),
        (false, 0.0, -14.0),
        (false, -0.02, 0.0),
        (false, 0.03, 5.0),
        (true, 0.0, 2.0),
        (true, 0.0, 14.0),
        (true, -0.04, 0.0),
    ] {
        let mut steps = drum.clone();
        steps.extend(has_pin.then(|| ("pin", "cut", pin.to_owned())));
        let top = face("drum", "+z", [0.04, 0.04, 0.5]);
        let out = format!(r#"{{"distance": {far}, "tilt_x": {tilt}, "faces": [{top}]}}"#);
        steps.push(("out", "move_faces", out));
        let shape = made(&steps);
        let many = steps_of(&shape);
        assert!(many <= 40, "{far} {tilt}: {many} steps");
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        let mut dice = Dice(5);
        for i in 0..30_000 {
            // beside a wall, or anywhere
            let off = dice.roll(-1.0, 1.0) * [1e-5, 1e-3, 1e-2][dice.of(3) as usize];
            let (middle, radius) = match i % 4 {
                0 => ([0.0; 2], 0.25 + off),
                1 => ([0.0; 2], 0.27 * dice.roll(0.0, 1.0).sqrt()),
                _ => (holes[dice.of(25) as usize], 0.025 + off),
            };
            let (sin, cos) = dice.roll(0.0, std::f64::consts::TAU).sin_cos();
            let [x, y] = [middle[0] + radius * cos, middle[1] + radius * sin];
            let p = [x, y, dice.roll(0.4, 0.62)];
            let over = 0.5 + far + f64::to_radians(tilt).tan() * y;
            let round = x.hypot(y) - 0.25;
            let nearest = holes
                .iter()
                .map(|h| (x - h[0]).hypot(y - h[1]))
                .fold(f64::MAX, f64::min);
            let hole = (0.025 - nearest).min(p[2] - 0.45);
            let mut value = (p[2] - over).max(round).max(hole);
            if has_pin {
                value = value.min((x.hypot(y) - 0.01).max(p[2] - 0.48).max(0.4 - p[2]));
            }
            if value.abs() > 1e-6 {
                let is = probe.value(p);
                assert!(
                    (is < 0.0) == (value < 0.0),
                    "{has_pin} {far} {tilt}: {is} at {p:?}, not {value}"
                );
            }
        }
    }
}

/// A box with rows of holes, those outside over its border.
#[test]
fn a_box_with_holes_over_its_border_is_clean_along_it() {
    let holes: Vec<[f64; 2]> = (0..100)
        .map(|i| [f64::from(i % 10) / 9.0 - 0.5, f64::from(i / 10) / 9.0 - 0.5])
        .collect();
    let names: Vec<String> = (0..100).map(|i| format!("h{i:02}")).collect();
    let mut steps = vec![("box", "field_box", r#"{"size": [1, 1, 1]}"#.to_owned())];
    for ([x, y], name) in holes.iter().zip(&names) {
        let hole = r#""mode": "cut", "shape": "circle", "size": [0.065, 0.065], "depth": 0.05"#;
        steps.push((name, "cut", format!(r#"{{{hole}, "center": [{x}, {y}, 0.5]}}"#)));
    }
    for (far, tilt) in [(0.0, 3.0), (0.0, 15.0), (0.0, -15.0), (-0.03, 0.0), (-0.1, 0.0)] {
        let mut steps = steps.clone();
        let top = face("box", "+z", [0.0, 0.0, 0.5]);
        let out = format!(r#"{{"distance": {far}, "tilt_x": {tilt}, "faces": [{top}]}}"#);
        steps.push(("out", "move_faces", out));
        let shape = made(&steps);
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        let mut dice = Dice(5);
        for _ in 0..30_000 {
            let edge = 0.5 + dice.roll(-1.0, 1.0) * [1e-5, 1e-3, 1e-1][dice.of(3) as usize];
            let along = dice.roll(-0.52, 0.52);
            let [x, y] = [[edge, along], [-edge, along], [along, edge], [along, -edge]][dice.of(4) as usize];
            let p = [x, y, dice.roll(0.3, 0.6)];
            let over = 0.5 + far + f64::to_radians(tilt).tan() * y;
            let wall = x.abs().max(y.abs()) - 0.5;
            let nearest = holes
                .iter()
                .map(|h| (x - h[0]).hypot(y - h[1]))
                .fold(f64::MAX, f64::min);
            let value = (p[2] - over).max(wall).max((0.0325 - nearest).min(p[2] - 0.45));
            if value.abs() > 1e-6 {
                let is = probe.value(p);
                assert!((is < 0.0) == (value < 0.0), "{far} {tilt}: {is} at {p:?}, not {value}");
            }
        }
    }
}

/// The ids of nodes are made by chance, so a copy has them in another order. The same steps made one shape in one order and another
/// one in the other: the line around the front was not found where it ends beside a side that had come to lie inside.
#[test]
fn a_face_beside_moved_ones_goes_however_the_steps_are_called() {
    let drawn =
        r#"{"shape": "lasso", "size": [1, 1, 1.2], "points": "[[-0.5, -0.5], [0.5, -0.5], [0.65, 0.4], [-0.5, 0.5]]"}"#;
    let all = [["a", "b"], ["b", "a"]].map(|[block, step]| {
        let top = face(block, "+z", [-0.25, 0.0, 0.6]);
        let left = face(block, "s3", [-0.5, 0.0, 0.0]);
        let steps = [
            (block, "field_outline", drawn.to_owned()),
            (
                step,
                "move_faces",
                format!(r#"{{"distance": 0.2, "faces": [{top}, {left}]}}"#),
            ),
        ];
        let handle = orrastra_field::Face {
            by: block.into(),
            solid: 0,
            side: "s0".into(),
            copies: vec![],
        };
        let at = [0.0, -0.5, 0.0];
        let rims = made(&steps).rims(&handle, at, at, &[]).expect("its line closes");
        let [[x, y], [u, v]] = [f64::min, f64::max].map(|least| {
            let own = |k: usize| rims.all[0].points.iter().map(|p| p[k]).reduce(least).unwrap();
            [own(0), own(1)]
        });
        assert!(
            (u - x - 1.2).abs() < 1e-6 && (v - y - 1.4).abs() < 1e-6,
            "{x} {y} {u} {v}"
        );
        let names = rims.all[0].sides.iter().map(|s| s.name.clone());
        names.collect::<Vec<_>>()
    });
    assert_eq!(all[0], all[1]);
}

/// A block put in later covers the floor that had been moved: the step leaves that face out. It broke, and the object was gone.
#[test]
fn a_face_that_is_covered_by_now_is_left_out() {
    let floor = face("pocket", "-z", [0.0, 0.0, 0.1]);
    for far in [-0.05, 0.05] {
        let steps = [
            ("block", "field_box", r#"{"size": [0.4, 0.4, 0.4]}"#.to_owned()),
            (
                "pocket",
                "cut",
                r#"{"mode": "cut", "center": [0, 0, 0.2], "size": [0.1, 0.1], "depth": 0.1}"#.into(),
            ),
            (
                "fill",
                "cut",
                r#"{"mode": "add", "center": [0, 0, 0], "size": [0.2, 0.2], "depth": 0.25}"#.into(),
            ),
            (
                "out",
                "move_faces",
                format!(r#"{{"distance": {far}, "faces": [{floor}]}}"#),
            ),
        ];
        let shape = made(&steps);
        assert!(Gauge::new(&shape).probe().value([0.0, 0.0, 0.1]) < -0.05, "{far}");
    }
}

/// The bevel at the rim of a cut, and the bevels around a face, once stayed behind where the face had been. It is the shape that comes of
/// cutting and beveling a block whose top was there from the start.
#[test]
fn bevels_go_along_with_a_face() {
    let cut = |more: &str| {
        let cut = r#"{"mode": "cut", "center": [0.1, 0, 0.04], "size": [0.08, 0.06], "depth": 0.05, "bevel": 0.006"#;
        format!("{cut}{more}}}")
    };
    let post = r#"{"mode": "add", "shape": "circle", "center": [-0.1, 0, 0.04], "size": [0.06, 0.06], "depth": 0.08, "bevel": 0.006}"#;
    let edge = |a: &str, b: &str, at: P3, middle: f64| {
        let rest = [at[0], at[1], at[2] - middle];
        let of = [a, b].map(|face| {
            let (by, side) = face.split_once(' ').unwrap();
            format!(r#"{{"shape": "{by}", "face": "{side}"}}"#)
        });
        format!(
            r#"{{"kind": "edge", "of": [{}, {}], "rest": {rest:?}, "at": {at:?}}}"#,
            of[0], of[1]
        )
    };
    // `middle` is how high the middle of the block is
    let bevels = |top: &str, far: f64, middle: f64| {
        let all = [
            edge(top, "block +x", [0.2, 0.03, 0.04 + far], middle),
            edge(top, "block -y", [0.02, -0.13, 0.04 + far], middle),
            edge("block +x", "block -y", [0.2, -0.13, 0.0], middle),
        ];
        format!(r#"{{"edges": [{}], "size": 0.01}}"#, all.join(", "))
    };
    let top = face("block", "+z", [0.0, 0.1, 0.04]);
    for (far, tilt) in [(0.01, 0.0), (-0.01, 0.0), (0.03, 5.0), (0.0, 5.0), (-0.005, -5.0)] {
        // as long that it goes through the face wherever that is
        let (long, tall) = (r#", "lift": 0.06"#, post.replace("0.08,", r#"0.08, "lift": 0.04,"#));
        let lid = format!(
            r#"{{"mode": "cut", "center": [0, 0, {}], "rotation": [0, {tilt}, 0], "size": [2, 2], "depth": 0, "lift": 0.5}}"#,
            0.04 + far
        );
        let want = made(&[
            (
                "block",
                "field_box",
                r#"{"size": [0.4, 0.26, 0.28], "center": [0, 0, 0.1]}"#.into(),
            ),
            ("lid", "cut", lid),
            ("cut", "cut", cut(long)),
            ("post", "cut", tall),
            ("bevel", "field_edge_bevel", bevels("lid -z", far, 0.1)),
        ]);
        let is = made(&[
            ("block", "field_box", r#"{"size": [0.4, 0.26, 0.08]}"#.into()),
            ("cut", "cut", cut("")),
            ("post", "cut", post.into()),
            ("bevel", "field_edge_bevel", bevels("block +z", 0.0, 0.0)),
            (
                "go",
                "move_faces",
                format!(r#"{{"distance": {far}, "tilt_y": {tilt}, "faces": [{top}]}}"#),
            ),
        ]);
        let [is, want] = [is, want].map(|shape| Gauge::new(&shape));
        let (mut is, mut want, mut dice) = (is.probe(), want.probe(), Dice(5));
        for _ in 0..20_000 {
            let p = [dice.roll(-0.21, 0.21), dice.roll(-0.14, 0.14), dice.roll(-0.05, 0.13)];
            let (a, b) = (is.value(p), want.value(p));
            assert!(
                (a < 0.0) == (b < 0.0) || a.abs().min(b.abs()) < 1e-6,
                "{far} {tilt}: {a}, not {b}, at {p:?}"
            );
        }
    }
}

/// A face pushed out or in beside a beveled edge once left a square corner. It is the block that had that size from the start, beveled.
#[test]
fn a_bevel_beside_an_extruded_face_stays_round() {
    // the upright edge and two at the top, of a block whose far side and top are there
    let bevels = |x: f64, top: f64, half: P3| {
        let edge = |a: &str, b: &str, at: P3, rest: P3| {
            let of = [a, b].map(|side| format!(r#"{{"shape": "block", "face": "{side}"}}"#));
            let of = of.join(", ");
            format!(r#"{{"kind": "edge", "of": [{of}], "rest": {rest:?}, "at": {at:?}}}"#)
        };
        let [u, v, w] = half;
        let all = [
            edge("+x", "-y", [x, -0.13, top - w], [u, -v, 0.0]),
            edge("+z", "-y", [x - u, -0.13, top], [0.0, -v, w]),
            edge("+z", "+x", [x, 0.0, top], [u, 0.0, w]),
        ];
        format!(r#"{{"edges": [{}], "size": 0.02}}"#, all.join(", "))
    };
    let side = face("block", "+x", [0.2, 0.05, 0.0]);
    let top = face("block", "+z", [0.0, 0.1, 0.04]);
    for (far, up) in [
        (0.05, 0.0),
        (-0.05, 0.0),
        (0.0, 0.05),
        (0.0, -0.03),
        (0.005, 0.0),
        (0.03, 0.03),
    ] {
        let (wide, tall) = (0.4 + far, 0.08 + up);
        let size = format!(
            r#"{{"size": [{wide}, 0.26, {tall}], "center": [{}, 0, {}]}}"#,
            0.5 * far,
            0.5 * up
        );
        let want = bevels(0.2 + far, 0.04 + up, [0.5 * wide, 0.13, 0.5 * tall]);
        let want = made(&[("block", "field_box", size), ("bevel", "field_edge_bevel", want)]);
        let (faces, out) = match (far == 0.0, up == 0.0) {
            (false, true) => (side.clone(), far),
            (true, _) => (top.clone(), up),
            _ => (format!("{side}, {top}"), up),
        };
        let is = made(&[
            ("block", "field_box", r#"{"size": [0.4, 0.26, 0.08]}"#.into()),
            ("bevel", "field_edge_bevel", bevels(0.2, 0.04, [0.2, 0.13, 0.04])),
            (
                "go",
                "extrude_faces",
                format!(r#"{{"distance": {out}, "faces": [{faces}], "together": true}}"#),
            ),
        ]);
        let [is, want] = [is, want].map(|shape| Gauge::new(&shape));
        let (mut is, mut want, mut dice) = (is.probe(), want.probe(), Dice(5));
        for i in 0..20_000 {
            // half of them around the edge
            let x = if i % 2 == 0 {
                dice.roll(-0.21, 0.26)
            } else {
                dice.roll(0.12, 0.26)
            };
            let y = if i % 2 == 0 {
                dice.roll(-0.14, 0.14)
            } else {
                dice.roll(-0.14, -0.1)
            };
            let p = [x, y, dice.roll(-0.05, 0.1)];
            let (a, b) = (is.value(p), want.value(p));
            assert!(
                (a < 0.0) == (b < 0.0) || a.abs().min(b.abs()) < 1e-6,
                "{far} {up}: {a}, not {b}, at {p:?}"
            );
        }
    }
}

/// Where a face tilts about its middle, one half of it is new and the other cut off, and a bevel over both was torn there.
#[test]
fn bevels_go_on_from_one_half_of_a_tilted_face_to_the_other() {
    let bevels = |top: &str, tilt: f64, middle: f64| {
        let (by, side) = top.split_once(' ').unwrap();
        let (ways, steep) = (["+x", "-x", "+y", "-y"], libm::tan(tilt.to_radians()));
        let edge = |(of, far): (&str, f64), i: usize| {
            let far = [far, -far][i % 2];
            let [x, y] = if i < 2 { [far, 0.0] } else { [0.0, far] };
            let (z, way) = (0.5 - steep * x, ways[i]);
            format!(
                r#"{{"kind": "edge", "of": [{{"shape": "{by}", "face": "{side}"}}, {{"shape": "{of}", "face": "{way}"}}],
                    "rest": [{x}, {y}, {}], "at": [{x}, {y}, {z}]}}"#,
                z - middle
            )
        };
        let all = [("cut", 0.2), ("block", 0.5)].map(|of| [0, 1, 2, 3].map(|i| edge(of, i)));
        format!(r#"{{"edges": [{}], "size": 0.05}}"#, all.as_flattened().join(", "))
    };
    // as a hand picks them afterwards, each edge by one click
    let clicked = |shape: &Arc<Shape>| {
        let twin = Arc::new(Twin::new(shape));
        let maker = NetMaker::new(&twin);
        let net = maker.join((0..maker.many()).map(|i| maker.piece(i)).collect());
        let places = [0.2, 0.5].map(|far| [[far, 0.0], [-far, 0.0], [0.5 * far, far], [-0.5 * far, -far]]);
        let all = places.as_flattened().iter().map(|[x, y]| {
            let near = |p: &P3| (p[0] - x).hypot(p[1] - y) < 1e-6;
            let on = |line: &[P3]| {
                let (a, b) = (line[0], line[line.len() - 1]);
                let part = ((x - a[0]) * (b[0] - a[0]) + (y - a[1]) * (b[1] - a[1]))
                    / ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).max(1e-12);
                let p = [0, 1, 2].map(|k| a[k] + part * (b[k] - a[k]));
                (0.0..=1.0).contains(&part) && near(&p) && p[2] > 0.31
            };
            let edge = &net.edges.iter().find(|e| on(&e.line)).expect("an edge is there").is;
            let anchor = Anchor {
                object: None,
                handle: edge.handle.clone(),
                on: edge.on,
                rest: edge.rest,
                at: edge.at,
                axes: None,
                out: None,
            };
            anchor.write().write_short()
        });
        format!(r#"{{"edges": [{}], "size": 0.05}}"#, all.collect::<Vec<_>>().join(", "))
    };
    let top = face("block", "+z", [0.0, 0.4, 0.5]);
    for tilt in [5.0, 15.0] {
        let cut = |lift: f64| format!(r#"{{"center": [0, 0, 0.5], "size": [0.4, 0.4], "depth": 0.2, "lift": {lift}}}"#);
        let lid = format!(
            r#"{{"center": [0, 0, 0.5], "rotation": [0, {tilt}, 0], "size": [4, 4], "depth": 0, "lift": 0.5}}"#
        );
        let want = made(&[
            (
                "block",
                "field_box",
                r#"{"size": [1, 1, 1.5], "center": [0, 0, 0.25]}"#.into(),
            ),
            ("lid", "cut", lid),
            ("cut", "cut", cut(0.3)),
            ("bevel", "field_edge_bevel", bevels("lid -z", tilt, 0.25)),
        ]);
        // beveled after it, each edge by the name of one of its halves
        let tilted = [
            ("block", "field_box", r#"{"size": [1, 1, 1]}"#.into()),
            ("cut", "cut", cut(0.01)),
            ("go", "move_faces", format!(r#"{{"tilt_y": {tilt}, "faces": [{top}]}}"#)),
        ];
        let edges = clicked(&made(&tilted));
        let after = made(&[&tilted[..], &[("bevel", "field_edge_bevel", edges)]].concat());
        let is = made(&[
            ("block", "field_box", r#"{"size": [1, 1, 1]}"#.into()),
            ("cut", "cut", cut(0.01)),
            ("bevel", "field_edge_bevel", bevels("block +z", 0.0, 0.0)),
            ("go", "move_faces", format!(r#"{{"tilt_y": {tilt}, "faces": [{top}]}}"#)),
        ]);
        let [is, after, want] = [is, after, want].map(|shape| Gauge::new(&shape));
        let (mut is, mut after, mut want, mut dice) = (is.probe(), after.probe(), want.probe(), Dice(5));
        for _ in 0..20_000 {
            let p = [dice.roll(-0.51, 0.51), dice.roll(-0.51, 0.51), dice.roll(0.25, 0.65)];
            let b = want.value(p);
            for (what, a) in [("before", is.value(p)), ("after", after.value(p))] {
                assert!(
                    (a < 0.0) == (b < 0.0) || a.abs().min(b.abs()) < 1e-6,
                    "beveled {what} {tilt}: {a}, not {b}, at {p:?}"
                );
            }
        }
    }
}

/// Two blocks side by side, with a slot over where they meet, and the top of one goes. Beneath the slot and the bevel they have one top.
#[test]
fn the_top_past_a_slot_stays() {
    let edge = r#"{"kind": "edge", "of": [{"shape": "block", "face": "+z"}, {"shape": "block", "face": "-x"}],
        "rest": [-0.2, 0, 0.04], "at": [-0.2, 0, 0.04]}"#;
    let left = face("block", "+z", [-0.1, 0.0, 0.04]);
    for (kind, far) in [
        ("move_faces", 0.02),
        ("move_faces", -0.02),
        ("extrude_faces", 0.02),
        ("extrude_faces", -0.02),
    ] {
        let shape = made(&[
            ("block", "field_box", r#"{"size": [0.4, 0.26, 0.08]}"#.into()),
            (
                "more",
                "cut",
                r#"{"mode": "add", "center": [0.3, 0, -0.04], "size": [0.2, 0.26], "depth": 0.08}"#.into(),
            ),
            (
                "slot",
                "cut",
                r#"{"center": [0.2, 0, 0.04], "size": [0.02, 0.4], "depth": 0.01}"#.into(),
            ),
            (
                "bevel",
                "field_edge_bevel",
                format!(r#"{{"edges": [{edge}], "size": 0.005}}"#),
            ),
            ("go", kind, format!(r#"{{"distance": {far}, "faces": [{left}]}}"#)),
        ]);
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        for (x, top) in [(0.3, 0.04), (-0.1, 0.04 + far)] {
            let [over, under] = [0.001, -0.001].map(|by| probe.value([x, 0.0, top + by]));
            assert!(over > 0.0 && under < 0.0, "{kind} {far}: at {x} {over} and {under}");
        }
    }
}

/// The end of a side that was pushed out and the side of it that goes on from the top once had one name, so no edge between them could be beveled.
#[test]
fn the_end_of_an_extruded_face_gets_bevels() {
    for (side, at) in [
        ("+x", [0.5, 0.0, 0.0]),
        ("-y", [0.0, -0.5, 0.0]),
        ("+z", [0.0, 0.0, 0.5]),
    ] {
        let face = face("block", side, at);
        let shape = made(&[
            ("block", "field_box", r#"{"size": [1, 1, 1]}"#.into()),
            (
                "go",
                "extrude_faces",
                format!(r#"{{"distance": 0.2, "faces": [{face}], "together": true}}"#),
            ),
        ]);
        let twin = Arc::new(Twin::new(&shape));
        let maker = NetMaker::new(&twin);
        let net = maker.join((0..maker.many()).map(|i| maker.piece(i)).collect());
        let end = |p: &P3| dot(*p, at) > 0.34;
        let edges: Vec<_> = net.edges.iter().filter(|e| e.line.iter().all(end)).collect();
        assert_eq!(edges.len(), 4, "{side}");
        for edge in edges {
            let anchor = Anchor {
                object: None,
                handle: edge.is.handle.clone(),
                on: edge.is.on,
                rest: edge.is.rest,
                at: edge.is.at,
                axes: None,
                out: None,
            };
            let read = Anchor::read(&anchor.write()).unwrap_or_else(|e| panic!("{side}: {e}"));
            let want = orrastra_field::Bevels {
                size: 0.05,
                flat: false,
                ratio: 1.0,
                held: true,
                follow: true,
            };
            assert_eq!(shape.bevels(&[read.place()], want).without, [], "{side}");
        }
    }
}

/// Where a tilted top goes down past the floor of a pocket, that is gone. With a bevel on the rim a post stood there once, and the upright
/// corners got the bevel too.
#[test]
fn no_post_is_left_where_a_beveled_top_goes_under_a_pocket() {
    let places = [-0.8, -0.3, 0.3, 0.8].map(|x| [-0.8, 0.0, 0.8].map(|y| [x, y]));
    let pockets = |lift: f64| {
        let all = places.as_flattened().iter().map(|[x, y]| {
            format!(r#"{{"shape": "circle", "center": [{x}, {y}, 0.15], "size": [0.09, 0.09], "depth": 0.1, "lift": {lift}}}"#)
        });
        all.collect::<Vec<_>>()
    };
    let bevels = |top: &str, tilt: f64, middle: f64| {
        let (by, side) = top.split_once(' ').unwrap();
        let steep = tilt.to_radians().tan();
        let all = [("+x", 1.0, 0.0), ("-x", -1.0, 0.0), ("+y", 0.4, 1.0), ("-y", 0.4, -1.0)].map(|(way, x, y)| {
            let z = 0.15 - steep * x;
            format!(
                r#"{{"kind": "edge", "of": [{{"shape": "{by}", "face": "{side}"}}, {{"shape": "block", "face": "{way}"}}],
                    "rest": [{x}, {y}, {}], "at": [{x}, {y}, {z}]}}"#,
                z - middle
            )
        });
        format!(r#"{{"edges": [{}], "size": 0.1}}"#, all.join(", "))
    };
    let names: Vec<_> = (0..12).map(|i| format!("cut{i}")).collect();
    let with = |block: &str, lid: Option<String>, lift: f64, last: &[(&str, &str, String)]| {
        let mut all = vec![("block", "field_box", block.to_string())];
        all.extend(lid.map(|lid| ("lid", "cut", lid)));
        all.extend(
            names
                .iter()
                .zip(pockets(lift))
                .map(|(id, cut)| (id.as_str(), "cut", cut)),
        );
        all.extend(last.iter().cloned());
        made(&all)
    };
    let top = face("block", "+z", [0.05, 0.05, 0.15]);
    for tilt in [3.0, 8.0, 15.0] {
        let lid =
            format!(r#"{{"center": [0, 0, 0.15], "rotation": [0, {tilt}, 0], "size": [8, 8], "depth": 0, "lift": 2}}"#);
        let want = with(
            r#"{"size": [2, 2, 1.3], "center": [0, 0, 0.5]}"#,
            Some(lid),
            0.5,
            &[("bevel", "field_edge_bevel", bevels("lid -z", tilt, 0.5))],
        );
        let is = with(
            r#"{"size": [2, 2, 0.3]}"#,
            None,
            0.01,
            &[
                ("bevel", "field_edge_bevel", bevels("block +z", 0.0, 0.0)),
                ("go", "move_faces", format!(r#"{{"tilt_y": {tilt}, "faces": [{top}]}}"#)),
            ],
        );
        let [is, want] = [is, want].map(|shape| Gauge::new(&shape));
        let (mut is, mut want, mut dice) = (is.probe(), want.probe(), Dice(5));
        for _ in 0..20_000 {
            let p = [dice.roll(-1.01, 1.01), dice.roll(-1.01, 1.01), dice.roll(-0.16, 0.5)];
            let (a, b) = (is.value(p), want.value(p));
            assert!(
                (a < 0.0) == (b < 0.0) || a.abs().min(b.abs()) < 1e-6,
                "{tilt}: {a}, not {b}, at {p:?}"
            );
        }
    }
}

/// A pocket with a bevel of its own runs out through the beveled rim of a top that is tilted. Beside it the rim was up to 5 mm off.
#[test]
fn a_tilted_rim_is_right_beside_a_pocket_with_a_bevel() {
    let (tilt, up, size) = (-1.63f64, 0.028, 0.052);
    let pocket = |lift: f64, bevel: f64| {
        format!(
            r#"{{"shape": "box", "center": [-1, -0.6, 0.15], "size": [0.09, 0.09], "depth": 0.14, "lift": {lift}, "bevel": {bevel}}}"#
        )
    };
    let rim = |of: [&str; 2], z: f64, middle: f64| {
        let [by, side] = of;
        format!(
            r#"{{"edges": [{{"kind": "edge", "of": [{{"shape": "{by}", "face": "{side}"}}, {{"shape": "block", "face": "-x"}}],
                "rest": [-1, 0.03, {}], "at": [-1, 0.03, {z}]}}], "size": {size}}}"#,
            z - middle
        )
    };
    let high = 0.15 + up + tilt.to_radians().tan();
    let lid = format!(
        r#"{{"center": [0, 0, {}], "rotation": [0, {tilt}, 0], "size": [8, 8], "depth": 0, "lift": 2}}"#,
        0.15 + up
    );
    // made that high and slanted from the start. There the bevel of the pocket would stand elsewhere, so it has none
    let want = made(&[
        (
            "block",
            "field_box",
            r#"{"size": [2, 2, 1.3], "center": [0, 0, 0.5]}"#.into(),
        ),
        ("lid", "cut", lid),
        ("pocket", "cut", pocket(0.6, 0.0)),
        ("bevel", "field_edge_bevel", rim(["lid", "-z"], high, 0.5)),
    ]);
    let top = face("block", "+z", [0.9, 0.05, 0.15]);
    let is = made(&[
        ("block", "field_box", r#"{"size": [2, 2, 0.3]}"#.into()),
        ("pocket", "cut", pocket(0.01, 0.015)),
        ("bevel", "field_edge_bevel", rim(["block", "+z"], 0.15, 0.0)),
        (
            "go",
            "move_faces",
            format!(r#"{{"tilt_y": {tilt}, "distance": {up}, "faces": [{top}]}}"#),
        ),
    ]);
    let [is, want] = [is, want].map(|shape| Gauge::new(&shape));
    let (mut is, mut want, mut dice) = (is.probe(), want.probe(), Dice(5));
    for _ in 0..30_000 {
        let p = [dice.roll(-1.01, -0.9), dice.roll(-0.47, 0.99), dice.roll(0.05, 0.2)];
        let (a, b) = (is.value(p), want.value(p));
        assert!(
            (a < 0.0) == (b < 0.0) || a.abs().min(b.abs()) < 1e-5,
            "{a}, not {b}, at {p:?}"
        );
    }
}

/// A pocket whose walls lean goes on leaning where the face around it goes: out it gets wider or narrower by the same slant, and in it
/// ends at the face. The face moves by as much as was said, by each of the tools that take it as a whole.
#[test]
fn a_leaning_pocket_goes_on_leaning() {
    let mut wrong = vec![];
    for seed in 0..80 {
        let mut dice = Dice(7_919 * seed + 5);
        let (taper, far) = (dice.roll(-25.0, 25.0), dice.roll(-0.05, 0.05));
        let (w, h, depth) = (dice.roll(0.1, 0.16), dice.roll(0.1, 0.16), dice.roll(0.02, 0.07));
        let (x, y) = (dice.roll(-0.05, 0.05), dice.roll(-0.03, 0.03));
        let tilt = if seed % 3 == 0 { dice.roll(-8.0, 8.0) } else { 0.0 };
        let shape = ["box", "circle"][dice.of(2) as usize];
        let cut = format!(
            r#"{{"shape": "{shape}", "center": [{x}, {y}, 0.05], "size": [{w}, {h}], "depth": {depth}, "taper": {taper}}}"#
        );
        let top = face("block", "+z", [0.19, 0.0, 0.05]);
        let (kind, step) = match seed % 3 {
            2 => ("extrude_faces", format!(r#"{{"distance": {far}, "faces": [{top}]}}"#)),
            _ => (
                "move_faces",
                format!(r#"{{"distance": {far}, "tilt_y": {tilt}, "faces": [{top}]}}"#),
            ),
        };
        let block = ("block", "field_box", r#"{"size": [0.4, 0.3, 0.1]}"#.to_owned());
        let all = [block, ("pocket", "cut", cut), ("moved", kind, step.clone())];
        // the same pocket, begun so far over the face that it goes through wherever that is now
        let was = Gauge::new(&made(&all[..2]));
        let is = Gauge::new(&made(&all));
        let (mut was, mut is) = (was.probe(), is.probe());
        for _ in 0..300 {
            let p = [dice.roll(-0.21, 0.21), dice.roll(-0.16, 0.16), dice.roll(-0.06, 0.12)];
            let top = 0.05 + far - tilt.to_radians().tan() * p[0];
            let in_block = p[0].abs() < 0.2 && p[1].abs() < 0.15 && p[2] > -0.05 && p[2] < top;
            // how the walls of the pocket go on is read off it at two heights
            let mut wide = |z: f64| {
                let met = was.crossings([x, y, z], [1.0, 0.0, 0.0], 0.15, 1e-9);
                met.first().copied().unwrap_or(f64::NAN)
            };
            let (a, b) = (wide(0.049), wide(0.05 - 0.9 * depth));
            let more = (a - b) / (0.9 * depth - 0.001) * (p[2] - 0.049);
            let (u, v) = (p[0] - x, p[1] - y);
            let past = match shape {
                "circle" => u.hypot(v) - a - more,
                _ => (u.abs() - a - more).max(v.abs() - 0.5 * h - (a - 0.5 * w) - more),
            };
            let in_pocket = past.max(0.05 - depth - p[2]) < 0.0;
            let near = [
                past,
                0.05 - depth - p[2],
                top - p[2],
                0.2 - p[0].abs(),
                0.15 - p[1].abs(),
                0.05 + p[2],
            ];
            if near.iter().any(|x| x.abs() < 1e-4) {
                continue;
            }
            let value = is.value(p);
            if (value < 0.0) != (in_block && !in_pocket) {
                wrong.push(format!(
                    "{seed}: {kind} {shape} {taper:.1} {far:.3} {tilt:.1} at {p:?}: {value:.4}"
                ));
                break;
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}
