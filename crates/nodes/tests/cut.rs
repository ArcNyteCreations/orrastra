// SPDX-License-Identifier: GPL-3.0-or-later
//! What a cut leaves of a shape, and that it goes along with the face it was drawn on.

mod works;

use orrastra_field::{Change, Gauge, Shape, ShapeKind, Twin, unit};
use orrastra_nodes::Data;
use orrastra_scene::{Map, Node, Scene, Value};
use std::sync::Arc;

use works::{Works, node, want, wire};

type P2 = [f64; 2];
type P3 = [f64; 3];

const UP: P3 = [0.0, 0.0, 1.0];

/// A plate, 40 x 26 x 8 cm, whatever is done to it before the cut, and the cut on its top.
fn cut(before: &[(&str, &str, Map)], settings: &str) -> Arc<Shape> {
    let [rest, _] = both(before, settings);
    rest
}

/// What is left, and the piece.
fn both(before: &[(&str, &str, Map)], settings: &str) -> [Arc<Shape>; 2] {
    let mut scene = Scene::new();
    node(&mut scene, "plate", "field_box", [("size", [0.4, 0.26, 0.08].into())]);
    let mut last = "plate";
    let top = r#"{"kind": "face", "of": [{"shape": "plate", "face": "+z"}], "rest": [0.1, 0, 0.04], "at": [0.1, 0, 0.04],
        "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]]}"#;
    let mut on = Map::default();
    on.set("on", Value::read(&format!("[{top}]")).unwrap());
    on.set("center", [0.1, 0.0, 0.04].into());
    on.set("size", [0.04, 0.06].into());
    for (name, value) in Value::read(settings).unwrap().map().unwrap().iter() {
        on.set(name, value.clone());
    }
    for (id, kind, settings) in before.iter().cloned().chain([("cut", "cut", on)]) {
        if *id == *last {
            scene.set_node(id, Node::new(kind, settings, [0.0; 2])); // the plate itself, otherwise
            continue;
        }
        scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
        wire(&mut scene, &format!("{last}.field"), &format!("{id}.field"));
        last = id;
    }
    let results = Works::new(2, 1 << 30, &[]).work(&scene, ["cut"]);
    let outcome = &results.all[&want("cut")];
    assert!(outcome.wrong.is_none(), "{:?}", outcome.wrong);
    [0, 1].map(|i| match &outcome.data.as_ref().unwrap()[i] {
        Data::Field(shape) => shape.clone(),
        _ => panic!("no shape"),
    })
}

fn with(settings: &str) -> Map {
    Value::read(settings).unwrap().map().unwrap().clone()
}

/// Which of these places have material.
#[track_caller]
fn holds(shape: &Arc<Shape>, all: &[(P3, bool)]) {
    let gauge = Gauge::new(shape);
    let mut probe = gauge.probe();
    for (p, there) in all {
        let v = probe.value(*p);
        assert_eq!(v < 0.0, *there, "{v} at {p:?}");
    }
}

#[test]
fn a_cut_is_as_its_settings_say() {
    let pocket = cut(&[], r#"{"depth": 0.03}"#);
    holds(&pocket, &[([0.1, 0.0, 0.011], false), ([0.1, 0.0, 0.009], true)]);
    holds(
        &pocket,
        &[
            ([0.119, 0.029, 0.02], false),
            ([0.121, 0.0, 0.02], true),
            ([0.1, 0.031, 0.02], true),
        ],
    );

    // its mouth is well open, also for the ray of a pixel that is a tenth as wide as it
    assert!(Gauge::new(&pocket).probe().value([0.1, 0.0, 0.04]) > 0.003);

    // but in the floor of a slot a large pocket leaves the slot's roof as it is
    let slot = r#"{"size": [1, 0.005], "center": [0, -0.13, 0.0025], "rotation": [90, 0, 0], "until": "through"}"#;
    let pocket = r#"{"on": [], "center": [0, 0, 0], "size": [0.3, 0.2], "depth": 0.01}"#;
    holds(
        &cut(&[("slot", "cut", with(slot))], pocket),
        &[
            ([0.0, 0.0, 0.0055], true),
            ([0.0, 0.0, 0.004], false),
            ([0.0, 0.0, -0.009], false),
        ],
    );

    // through, however thick the part gets
    let thick = [("plate", "field_box", with(r#"{"size": [0.4, 0.26, 2.0]}"#))];
    holds(
        &cut(&thick, r#"{"until": "through"}"#),
        &[([0.1, 0.0, -0.999], false), ([0.13, 0.0, -0.999], true)],
    );

    let post = cut(&[], r#"{"mode": "add", "shape": "circle", "depth": 0.05}"#);
    holds(
        &post,
        &[
            ([0.119, 0.0, 0.08], true),
            ([0.113, 0.013, 0.08], true),
            ([0.1, 0.021, 0.08], false),
            ([0.1, 0.0, 0.091], false),
        ],
    );
    let only = cut(&[], r#"{"mode": "intersect", "until": "through"}"#);
    holds(&only, &[([0.1, 0.0, 0.0], true), ([0.0, 0.0, 0.0], false)]);

    // six sides, one corner at the top; turned, one at the side
    let six = r#"{"shape": "ngon", "size": [0.04, 0.04], "until": "through""#;
    let six = |more: &str| cut(&[], &format!("{six}{more}}}"));
    holds(&six(""), &[([0.1, 0.0195, 0.0], false), ([0.1195, 0.0, 0.0], true)]);
    holds(
        &six(r#", "turn": 30"#),
        &[([0.1, 0.0195, 0.0], true), ([0.1195, 0.0, 0.0], false)],
    );

    // a drawn one with round corners has straight sides where they were
    let drawn = |more: &str| {
        let l = r#""shape": "drawn", "points": "[[-0.03, -0.03], [0.03, -0.03], [0.03, 0.0], [0.0, 0.0], [0.0, 0.03], [-0.03, 0.03]]""#;
        cut(&[], &format!("{{{l}{more}}}"))
    };
    for style in ["round", "flat"] {
        let l = drawn(&format!(r#", "corner": 0.008, "corner_style": "{style}""#));
        holds(
            &l,
            &[
                ([0.0701, 0.0, 0.03], false),
                ([0.0699, 0.0, 0.03], true),
                ([0.0705, -0.0295, 0.03], true),
            ],
        );
    }
    holds(
        &drawn(""),
        &[([0.0705, -0.0295, 0.03], false), ([0.11, 0.01, 0.03], true)],
    );
}

#[test]
fn a_bevel_is_on_the_face_and_a_floor_at_the_bottom() {
    let both = cut(
        &[],
        r#"{"depth": 0.03, "bevel": 0.005, "floor": 0.005, "bevel_style": "flat", "floor_style": "flat"}"#,
    );
    // beside the mouth it is gone, and in the corner of the floor something is left
    holds(&both, &[([0.1225, 0.0, 0.039], false), ([0.1225, 0.0, 0.034], true)]);
    holds(&both, &[([0.119, 0.0, 0.011], true), ([0.114, 0.0, 0.011], false)]);
}

/// The plate gets thicker, is mirrored and then turned: the cut is where it was on the plate. Told to stay, it stays.
#[test]
fn a_cut_goes_along_with_its_face() {
    let moved = [
        ("plate", "field_box", with(r#"{"size": [0.4, 0.26, 0.1]}"#)),
        (
            "turn",
            "field_transform",
            with(r#"{"rotate": [90, 0, 0], "translate": [0, 0, 1]}"#),
        ),
    ];
    // X stays, Y points up, and the top looks along -Y
    let along = cut(&moved, r#"{"depth": 0.03}"#);
    holds(
        &along,
        &[
            ([0.1, -0.021, 1.0], false),
            ([0.1, -0.019, 1.0], true),
            ([0.1, -0.03, 1.029], false),
            ([0.121, -0.03, 1.0], true),
        ],
    );
    let stays = cut(&moved, r#"{"depth": 0.03, "stays": true}"#);
    holds(&stays, &[([0.1, -0.03, 1.0], true)]);
    // the face is gone: it stays where it was
    let gone = [(
        "plate",
        "field_torus",
        with(r#"{"major_radius": 0.1, "minor_radius": 0.05}"#),
    )];
    holds(
        &cut(&gone, r#"{"depth": 0.03}"#),
        &[([0.1, 0.0, 0.03], false), ([0.1, 0.0, 0.0], true)],
    );
}

/// What is put on a thin part is not seen from behind, however large it and its bevel are.
#[test]
fn a_boss_does_not_come_out_behind() {
    for (thick, size, bevel) in [
        (0.02, 0.2, 0.01),
        (0.01, 0.2, 0.01),
        (0.004, 0.2, 0.0),
        (0.004, 0.1, 0.01),
        (0.001, 0.2, 0.002),
    ] {
        let panel = [(
            "plate",
            "field_box",
            with(&format!(r#"{{"size": [0.4, 0.4, {thick}]}}"#)),
        )];
        let top = 0.5 * thick;
        let boss = cut(
            &panel,
            &format!(
                r#"{{"mode": "add", "size": [{size}, {size}], "depth": 0.03, "bevel": {bevel}, "center": [0, 0, {top}],
                "on": [{{"kind": "face", "of": [{{"shape": "plate", "face": "+z"}}], "rest": [0, 0, {top}], "at": [0, 0, {top}]}}]}}"#
            ),
        );
        let gauge = Gauge::new(&boss);
        let mut probe = gauge.probe();
        for i in 0..41 {
            let x = 0.19 * f64::from(i) / 40.0;
            for y in [0.0, 0.4 * size, 0.5 * size + 0.001] {
                let v = probe.value([x, y, -top - 2e-5]);
                assert!(v > 0.0, "{thick} thick, bevel {bevel}: {v} behind it at {x}, {y}");
            }
        }
        holds(
            &boss,
            &[
                ([0.0, 0.0, top + 0.029], true),
                ([0.4 * size, 0.0, top + 1e-5], true),
                ([0.0, 0.0, 0.0], true),
            ],
        );
    }
    // on a pipe with a wall of 3 mm, wide enough that its edges lie lower than the bore does in the middle
    let mut pipe = vec![("plate", "field_cylinder", with(r#"{"radius": 0.025, "height": 0.4}"#))];
    pipe.push(("pipe", "field_shell", with(r#"{"thickness": 0.003}"#)));
    let boss = cut(
        &pipe,
        r#"{"mode": "add", "shape": "circle", "size": [0.036, 0.036], "depth": 0.02, "center": [0.0265, 0, 0], "rotation": [0, 90, 0],
        "bevel": 0.001,
        "on": [{"kind": "face", "of": [{"shape": "plate", "face": "wall"}], "rest": [0.025, 0, 0], "at": [0.0265, 0, 0]}]}"#,
    );
    let round = |r: f64, turn: f64, z: f64| [r * turn.cos(), r * turn.sin(), z];
    for i in 0..60 {
        let turn = -1.2 + 0.04 * f64::from(i);
        for z in [0.0, 0.01, 0.017] {
            holds(
                &boss,
                &[(round(0.02345, turn, z), false), (round(0.0262, turn, z), true)],
            );
        }
    }
    holds(
        &boss,
        &[
            ([0.046, 0.0, 0.0], true),
            ([0.04, 0.0175, 0.0], true),
            ([0.021, 0.0165, 0.0], true),
        ],
    );
}

/// On a round wall a hole reaches all that lies in it, and what is added stands on all of it.
#[test]
fn on_a_round_wall_nothing_is_left_standing() {
    let bar = [("plate", "field_cylinder", with(r#"{"radius": 0.05, "height": 0.4}"#))];
    let wall = |mode: &str| {
        format!(
            r#"{{"mode": "{mode}", "size": [0.08, 0.08], "depth": 0.03, "center": [0.05, 0, 0], "rotation": [0, 90, 0],
            "on": [{{"kind": "face", "of": [{{"shape": "plate", "face": "wall"}}], "rest": [0.05, 0, 0], "at": [0.05, 0, 0]}}]}}"#
        )
    };
    holds(
        &cut(&bar, &wall("cut")),
        &[([0.03, 0.035, 0.0], false), ([0.019, 0.0, 0.0], true)],
    );
    holds(
        &cut(&bar, &wall("add")),
        &[
            ([0.035, 0.039, 0.0], true),
            ([0.079, 0.0, 0.0], true),
            ([0.081, 0.0, 0.0], false),
        ],
    );
}

#[test]
fn a_piece_is_what_the_cut_took_less_the_gap() {
    let l = r#""shape": "drawn", "points": "[[-0.03, -0.03], [0.03, -0.03], [0.03, 0.0], [0.0, 0.0], [0.0, 0.03], [-0.03, 0.03]]""#;
    for outline in [r#""shape": "box", "size": [0.06, 0.06]"#, l] {
        let slice = |more: &str| {
            both(
                &[],
                &format!(r#"{{"mode": "slice", "gap": 0.004, "depth": 0.03, {outline}{more}}}"#),
            )
        };
        let [rest, piece] = slice("");
        // half of the gap on each side of the line, and as much at the floor
        let line = [0.0671, 0.0679, 0.0689, 0.0719, 0.0721].map(|x| [x, -0.01, 0.03]);
        holds(
            &rest,
            &[(line[0], true), (line[1], true), (line[2], false), (line[4], false)],
        );
        holds(
            &piece,
            &[(line[1], false), (line[2], false), (line[3], false), (line[4], true)],
        );
        let down = [0.0079, 0.0081, 0.0119, 0.0121].map(|z| [0.08, -0.01, z]);
        holds(&rest, &[(down[0], true), (down[1], false)]);
        holds(&piece, &[(down[2], false), (down[3], true)]);
        // it ends where the shape does
        holds(&piece, &[([0.08, -0.01, 0.0399], true), ([0.08, -0.01, 0.0401], false)]);
    }
    let whole = ([0.1, 0.0, 0.03], true);
    let [rest, piece] = both(&[], r#"{"mode": "extract", "depth": 0.03}"#);
    holds(&rest, &[whole]);
    holds(
        &piece,
        &[whole, ([0.1, 0.0, 0.009], false), ([0.1, 0.0, 0.0401], false)],
    );
    let [rest, piece] = both(&[], r#"{"mode": "make", "depth": 0.03}"#);
    holds(&rest, &[whole, ([0.1, 0.0, 0.05], false)]);
    holds(
        &piece,
        &[
            ([0.1, 0.0, 0.0399], false),
            ([0.1, 0.0, 0.0401], true),
            ([0.1, 0.0, 0.069], true),
        ],
    );
    let [_, piece] = both(&[], r#"{"depth": 0.03}"#);
    assert!(Gauge::new(&piece).is_empty(), "a plain cut keeps no piece");
}

/// How much of the plate is there at this height, in cm².
fn area(shape: &Arc<Shape>, z: f64) -> f64 {
    let gauge = Gauge::new(shape);
    let mut probe = gauge.probe();
    let places = (0..200 * 130).map(|i| [f64::from(i % 200) - 99.5, f64::from(i / 200) - 64.5, 500.0 * z]);
    places.filter(|p| probe.value(p.map(|x| 0.002 * x)) < 0.0).count() as f64 * 0.04
}

/// Corners rounded by a hand have sides far shorter than the gap. Each of them moved for itself, the piece was gone.
#[test]
fn a_gap_may_be_larger_than_the_details_of_an_outline() {
    let slice = |points: &[P2], gap: f64| {
        both(
            &[],
            &format!(r#"{{"mode": "slice", "gap": {gap}, "depth": 0.03, "shape": "drawn", "points": "{points:?}"}}"#),
        )
    };
    let middles = [
        ([0.034, 0.024], 0.0),
        ([-0.034, 0.024], 90.0),
        ([-0.034, -0.024], 180.0),
        ([0.034, -0.024], 270.0f64),
    ];
    let round = middles.iter().flat_map(|(at, from)| {
        (0..10).map(move |i| {
            let (sin, cos) = (from + 10.0 * f64::from(i)).to_radians().sin_cos();
            [at[0] + 0.006 * cos, at[1] + 0.006 * sin]
        })
    });
    let [rest, piece] = slice(&round.collect::<Vec<_>>(), 0.012);
    let (hole, piece) = (1040.0 - area(&rest, 0.03), area(&piece, 0.03));
    assert!((piece - 6.8 * 4.8).abs() < 0.5, "the piece has {piece}");
    assert!((hole - 9.2 * 7.2 + 1.3).abs() < 0.5, "the hole has {hole}");

    // two squares and a neck that is thinner than the gap: two pieces
    let neck = [
        [-0.05, -0.02],
        [-0.01, -0.02],
        [-0.01, -0.003],
        [0.01, -0.003],
        [0.01, -0.02],
        [0.05, -0.02],
        [0.05, 0.02],
        [0.01, 0.02],
        [0.01, 0.003],
        [-0.01, 0.003],
        [-0.01, 0.02],
        [-0.05, 0.02],
    ];
    let [_, two] = slice(&neck, 0.007);
    holds(
        &two,
        &[
            ([0.07, 0.0, 0.03], true),
            ([0.1, 0.0, 0.03], false),
            ([0.13, 0.0, 0.03], true),
        ],
    );

    // in the notch of a U, which the gap fills from both sides, nothing is left standing
    let u = [
        [-0.03, -0.03],
        [0.03, -0.03],
        [0.03, 0.03],
        [0.003, 0.03],
        [0.003, 0.0],
        [-0.003, 0.0],
        [-0.003, 0.03],
        [-0.03, 0.03],
    ];
    let [rest, _] = slice(&u, 0.01);
    for i in 0..21 {
        holds(&rest, &[([0.098 + 0.0002 * f64::from(i), 0.02, 0.03], false)]);
    }
}

/// What goes out behind is as wide there as on the face, and its piece is as long as the part is thick.
#[test]
fn nothing_of_a_floor_is_left_where_a_cut_comes_out() {
    let to = r#""up_to": [{"kind": "face", "of": [{"shape": "plate", "face": "-z"}], "rest": [0, 0, -0.04], "at": [0, 0, -0.04]}]"#;
    for until in ["through", "wall", "face"] {
        let [rest, piece] = both(
            &[],
            &format!(
                r#"{{"mode": "slice", "gap": 0.01, "until": "{until}", "floor": 0.01, "size": [0.042, 0.042], {to}}}"#
            ),
        );
        for z in [0.039, -0.0399] {
            let (hole, piece) = (1040.0 - area(&rest, z), area(&piece, z));
            assert!(
                (hole - 27.04).abs() < 0.1 && (piece - 10.24).abs() < 0.1,
                "{until}: {hole}, {piece} at {z}"
            );
        }
    }
}

#[test]
fn a_band_is_cut_along_the_line() {
    let l = r#""shape": "drawn", "points": "[[-0.03, -0.03], [0.03, -0.03], [0.03, 0.03], [-0.03, 0.03]]""#;
    for outline in [r#""size": [0.06, 0.06]"#, l] {
        for (side, from) in [("inside", 0.126), ("middle", 0.128), ("outside", 0.13)] {
            let ring = cut(
                &[],
                &format!(r#"{{"band": 0.004, "band_side": "{side}", "depth": 0.01, {outline}}}"#),
            );
            let at = |x: f64| [x, 0.0, 0.035];
            let all = [(at(0.1), true), (at(from - 1e-4), true), (at(from + 1e-4), false)];
            holds(&ring, &all);
            holds(&ring, &[(at(from + 0.0039), false), (at(from + 0.0041), true)]);
            // around the corner it is as wide
            holds(&ring, &[([from + 0.003, 0.027, 0.035], false)]);
        }
    }
}

#[test]
fn a_depth_can_be_a_word() {
    let case = [("shell", "field_shell", with(r#"{"thickness": 0.01}"#))];
    let first = cut(&case, r#"{"until": "wall"}"#);
    holds(
        &first,
        &[
            ([0.1, 0.0, 0.04], false),
            ([0.1, 0.0, 0.036], false),
            ([0.1, 0.0, -0.04], true),
        ],
    );
    let all = cut(&case, r#"{"until": "through"}"#);
    holds(&all, &[([0.1, 0.0, -0.04], false)]);

    let both = cut(&[], r#"{"until": "both", "mode": "add", "depth": 0.06}"#);
    holds(
        &both,
        &[
            ([0.1, 0.0, 0.099], true),
            ([0.1, 0.0, 0.101], false),
            ([0.1, 0.0, -0.019], true),
        ],
    );

    // up to the bottom, and that is where it goes when the plate gets thicker
    let to = r#""up_to": [{"kind": "face", "of": [{"shape": "plate", "face": "-z"}], "rest": [0, 0, -0.04], "at": [0, 0, -0.04]}]"#;
    let up_to = |past: f64| {
        cut(
            &[("plate", "field_box", with(r#"{"size": [0.4, 0.26, 0.2]}"#))],
            &format!(r#"{{"until": "face", "past": {past}, {to}}}"#),
        )
    };
    holds(
        &up_to(-0.02),
        &[([0.1, 0.0, -0.079], false), ([0.1, 0.0, -0.081], true)],
    );
    holds(&up_to(0.0), &[([0.1, 0.0, -0.1], false)]);
}

/// A side that is part of a circle stays one, whatever is done to the corners beside it, and a line inside another is a hole.
#[test]
fn a_drawn_outline_has_round_sides_and_holes() {
    // straight for 4 cm, with half a circle of 1 cm at either end
    let slot = r#""points": "[[-0.02, -0.01], [0.02, -0.01, 1], [0.02, 0.01], [-0.02, 0.01, 1]]""#;
    // the same round the other way, its points with names, and a hole of 5 mm in the middle
    let holed = concat!(
        r#""points": "[[[-0.02, 0.01, \"a\"], [0.02, 0.01, \"b\", -1], [0.02, -0.01, \"c\"], "#,
        r#"[-0.02, -0.01, \"d\", -1]], [[-0.005, 0, 1], [0.005, 0, 1]]]""#
    );
    let places = (0..400).map(|i| {
        let (turn, far) = (f64::from(i) * 2.4, 0.0017 * f64::from(i).sqrt());
        [far * turn.cos(), far * turn.sin()]
    });
    for (points, hole) in [(slot, -1.0), (holed, 0.005)] {
        // no corner of it is sharp, so they change nothing
        for more in [
            "",
            r#", "corner": 0.004"#,
            r#", "corner": 0.004, "corner_style": "flat""#,
        ] {
            let shape = cut(
                &[],
                &format!(r#"{{"shape": "drawn", "until": "through", {points}{more}}}"#),
            );
            let gauge = Gauge::new(&shape);
            let mut probe = gauge.probe();
            for [x, y] in places.clone() {
                let slot = f64::hypot((x.abs() - 0.02).max(0.0), y) - 0.01;
                let want = -slot.max(hole - x.hypot(y));
                let is = probe.value([0.1 + x, y, 0.0]);
                let off = if want.abs() > 0.01 { 0.0 } else { (is - want).abs() };
                assert!(
                    off < 1e-9 && (is < 0.0) == (want < 0.0),
                    "{points}{more} {x} {y}: {is}, not {want}"
                );
            }
        }
    }

    // half a disc of 2 cm with its two corners rounded by 3 mm, and then cut flat
    let half = r#"{"shape": "drawn", "until": "through", "points": "[[-0.02, 0], [0.02, 0, 1]]", "corner": 0.003"#;
    for (style, at_corner) in [("round", 0.0172), ("flat", 0.0172)] {
        let shape = cut(&[], &format!(r#"{half}, "corner_style": "{style}"}}"#));
        let gauge = Gauge::new(&shape);
        let mut probe = gauge.probe();
        for turn in [0.5f64, 1.0, 1.57, 2.2, 2.6] {
            let on = [0.1 + 0.02 * turn.cos(), 0.02 * turn.sin(), 0.0];
            assert!(probe.value(on).abs() < 1e-9, "{style} {turn}");
        }
        assert!(probe.value([0.1, 0.0, 0.0]).abs() < 1e-9 && probe.value([0.11, 0.0, 0.0]).abs() < 1e-9);
        assert!(
            probe.value([0.1195, 0.0005, 0.0]) < -5e-4,
            "{style}: the corner is still there"
        );
        assert!(probe.value([0.1 + at_corner, 0.0015, 0.0]) > 0.0, "{style}");
    }
}

/// On the face the outline is as it was drawn. Away from it the walls lean by that angle, and the floor is deeper on one side.
#[test]
fn walls_lean_and_a_floor_slopes() {
    let narrow = cut(&[], r#"{"depth": 0.02, "taper": 30}"#);
    let at = |x: f64, z: f64| [0.1 + x, 0.0, z];
    holds(&narrow, &[(at(0.0195, 0.0399), false), (at(0.0205, 0.0399), true)]);
    holds(&narrow, &[(at(0.0083, 0.0201), false), (at(0.0087, 0.0201), true)]);
    let wide = cut(&[], r#"{"depth": 0.02, "taper": -30}"#);
    holds(&wide, &[(at(0.0195, 0.0399), false), (at(0.0205, 0.0399), true)]);
    holds(&wide, &[(at(0.0312, 0.0201), false), (at(0.0317, 0.0201), true)]);
    let post = cut(&[], r#"{"mode": "add", "depth": 0.02, "taper": 30}"#);
    holds(
        &post,
        &[
            (at(0.0195, 0.0401), true),
            (at(0.0083, 0.0599), true),
            (at(0.0087, 0.0599), false),
        ],
    );

    // a part lifted out has the same gap to what is left everywhere
    let parts = both(
        &[],
        r#"{"mode": "slice", "depth": 0.02, "taper": 30, "wedge": 0.01, "gap": 0.002}"#,
    );
    let [rest, piece] = parts.each_ref().map(Gauge::new);
    for p in [at(0.02 - 0.01 * 30f64.to_radians().tan(), 0.03), at(0.0, 0.015)] {
        let [a, b] = [&rest, &piece].map(|g| g.probe().value(p));
        assert!((a - 0.001).abs() < 1e-9 && (b - 0.001).abs() < 1e-9, "{a} {b}");
    }

    for (side, ahead) in [("+x", [1.0, 0.0]), ("-y", [0.0, -1.0])] {
        let ramp = cut(
            &[],
            &format!(r#"{{"depth": 0.02, "wedge": 0.02, "wedge_side": "{side}"}}"#),
        );
        let far = if ahead[0] == 0.0 { 0.0299 } else { 0.0199 };
        let at = |by: f64, z: f64| [0.1 + by * far * ahead[0], by * far * ahead[1], z];
        holds(&ramp, &[(at(-1.0, 0.0205), false), (at(-1.0, 0.0195), true)]);
        holds(&ramp, &[(at(1.0, 0.0005), false), (at(1.0, -0.0005), true)]);
    }
}

/// A mark is a line along the outline, half as deep as it is wide. Inside of it and beside it the face stays as it is.
#[test]
fn a_mark_is_a_line_and_takes_nothing_out() {
    for depth in ["0.001", "0.03", "0.2"] {
        let marked = cut(&[], &format!(r#"{{"mode": "mark", "gap": 0.002, "depth": {depth}}}"#));
        let at = |x: f64, z: f64| [0.1 + x, 0.0, z];
        holds(
            &marked,
            &[
                (at(0.02, 0.0392), false),
                (at(0.02, 0.0388), true),
                (at(0.0188, 0.0399), true),
                (at(0.0212, 0.0399), true),
                (at(0.0, 0.0399), true),
                (at(0.02, 0.0), true),
            ],
        );
    }
}

/// Laid around a round wall a cut is as wide on it as it was drawn and as deep everywhere, in a hole as on a bar, however the outline is
/// turned. By hand its middle lies beside the spot where the plane touches the wall: it goes as far around from there, past the back too.
#[test]
fn an_outline_is_laid_around_a_round_wall() {
    let bar = ("plate", "field_cylinder", with(r#"{"radius": 0.05, "height": 0.4}"#));
    let hole = r#"{"shape": "circle", "size": [0.08, 0.08], "center": [0, 0, 0.2], "until": "through"}"#;
    let hole = ("hole", "cut", with(hole));
    for (before, radius, out) in [(vec![bar.clone()], 0.05, 1.0), (vec![bar, hole], 0.04, -1.0)] {
        // the hole counts from the top of the bar
        let (by, rest) = if out > 0.0 { ("plate", 0.0) } else { ("hole", -0.2) };
        let turned = if out > 0.0 { 90 } else { -90 };
        // the outline is 10 cm wide round the wall and 4 cm along it, whichever way it was turned
        for (turn, size) in [(0, "[0.04, 0.1]"), (90, "[0.1, 0.04]")] {
            for (mode, aside) in [
                ("cut", 0.0),
                ("add", 0.0),
                ("cut", 0.03),
                ("add", -0.05),
                ("cut", 0.14),
                ("add", 0.2),
            ] {
                let shape = cut(
                    &before,
                    &format!(
                        r#"{{"mode": "{mode}", "wrap": true, "size": {size}, "turn": {turn}, "depth": 0.005, "center": [{radius}, {aside}, 0],
                        "rotation": [0, {turned}, 0], "on": [{{"kind": "face", "of": [{{"shape": "{by}", "face": "wall"}}],
                        "rest": [{radius}, 0, {rest}], "at": [{radius}, 0, 0]}}]}}"#
                    ),
                );
                let at = |along: f64, by: f64, z: f64| {
                    let (sin, cos) = ((along + aside) / radius).sin_cos();
                    [(radius + out * by) * cos, (radius + out * by) * sin, z]
                };
                let (by, is) = if mode == "cut" {
                    (-0.0048, false)
                } else {
                    (0.0048, true)
                };
                let past = if mode == "cut" { -0.0052 } else { 0.0052 };
                for along in [-0.049, 0.0, 0.03, 0.049] {
                    holds(&shape, &[(at(along, by, 0.019), is), (at(along, past, 0.019), !is)]);
                }
                holds(&shape, &[(at(0.051, by, 0.0), !is), (at(0.0, by, 0.021), !is)]);
                if mode == "cut" {
                    // thicker by more than it begins over the wall, and still open. Beside a bend an offset goes a little less far
                    let (of, change) = (shape.with_mouths(0.008), Change::Offset(0.008));
                    let thick = Shape::new(ShapeKind::Changed { of, change }, &"thick".into());
                    let all = [0.0, 0.03]
                        .map(|along| [(0.0025, true), (0.006, false)].map(|(by, is)| (at(along, by, 0.0), is)));
                    holds(&thick, &all.concat());
                }
            }
        }
    }
}

/// What comes out of a file may have thousands of round sides. It is made in no time, also with round corners and a round floor.
#[test]
fn an_outline_with_many_points_is_quick() {
    let turn = |k: usize| std::f64::consts::TAU * k as f64 / 2000.0;
    let at = |k: usize| {
        let (sin, cos) = turn(k).sin_cos();
        let far = 0.03 * (1.0 + 0.002 * (0.7 * k as f64).sin());
        format!("[{}, {}, 0.05]", far * cos, far * sin)
    };
    let points = (0..2000).map(at).collect::<Vec<_>>().join(", ");
    for edges in ["", r#", "floor": 0.002"#] {
        let began = std::time::Instant::now();
        let made = cut(
            &[],
            &format!(r#"{{"shape": "drawn", "depth": 0.02, "points": "[{points}]"{edges}}}"#),
        );
        let took = began.elapsed();
        assert!(took.as_secs_f64() < 5.0, "{took:?}");
        holds(&made, &[([0.1, 0.0, 0.021], false), ([0.1, 0.0, 0.019], true)]);
    }
}

/// An offset or a shell put a lid over each cut, whose start is nearer to the face than they are thick, and the old corner over a bevel.
#[test]
fn what_makes_a_part_thicker_leaves_its_cuts_open() {
    let made = |steps: &[(&str, &str)]| {
        let mut scene = Scene::new();
        node(&mut scene, "plate", "field_box", [("size", [0.4, 0.26, 0.08].into())]);
        let mut last = "plate".to_owned();
        for (i, (kind, settings)) in steps.iter().enumerate() {
            let id = format!("{kind}{i}");
            scene.set_node(&id, Node::new(kind, with(settings), [0.0; 2]));
            wire(&mut scene, &format!("{last}.field"), &format!("{id}.field"));
            last = id;
        }
        let results = Works::new(2, 1 << 30, &[]).work(&scene, [&*last]);
        let outcome = &results.all[&want(&last)];
        assert!(outcome.wrong.is_none(), "{:?}", outcome.wrong);
        match &outcome.data.as_ref().unwrap()[0] {
            Data::Field(shape) => shape.clone(),
            _ => panic!("no shape"),
        }
    };
    // where a line into it meets the surface
    let meets = |steps: &[(&str, &str)], from: P3, to: P3, at: &[f64]| {
        let way = std::array::from_fn(|k| to[k] - from[k]);
        let met = Gauge::new(&made(steps)).probe().crossings(from, unit(way), 2.0, 1e-7);
        let right = met.len() == at.len() && met.iter().zip(at).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(right, "{steps:?}: {met:?} instead of {at:?}");
    };
    let (over, under) = ([0.1, 0.0, 0.5], [0.1, 0.0, 0.0]);
    let cut = |more: &str| format!(r#"{{"center": [0.1, 0, 0.04], "size": [0.06, 0.06], "depth": 0.03{more}}}"#);
    let (offset, shell) = (
        ("field_offset", r#"{"amount": 0.01}"#),
        ("field_shell", r#"{"thickness": 0.01}"#),
    );

    let pocket = cut("");
    meets(&[("cut", &pocket), offset], over, under, &[0.48, 0.55]);
    meets(&[("cut", &pocket), shell], over, under, &[0.485, 0.495, 0.535, 0.545]);
    let bevel = cut(r#", "bevel": 0.004, "shape": "circle""#);
    meets(&[("cut", &bevel), offset], over, under, &[0.48, 0.55]);
    let hole = cut(r#", "until": "through""#);
    meets(&[("cut", &hole), offset], over, under, &[]);
    // walls that lean go on as they did, and their middle stays where it was
    for (taper, wall) in [(30.0f64, 0.03 - 0.01 / 3f64.sqrt()), (-30.0, 0.03 + 0.01 / 3f64.sqrt())] {
        let leans = cut(&format!(r#", "taper": {taper}"#));
        let near = wall - 0.01 / 30f64.to_radians().cos();
        meets(&[("cut", &leans), offset], over, under, &[0.48, 0.55]);
        meets(
            &[("cut", &leans), offset],
            [0.1, 0.0, 0.03],
            [0.2, 0.0, 0.03],
            &[near, 0.11],
        );
    }
    // also when what stands between makes the part smaller
    let small = ("field_transform", r#"{"scale": [0.1, 0.1, 0.1]}"#);
    meets(
        &[("cut", &hole), small, offset],
        [0.01, 0.0, 0.5],
        [0.01, 0.0, 0.0],
        &[],
    );

    // holes, and lines that follow the surface
    let put = |more: &str| format!(r#"{{"center": [0.1, 0, 0.04], "size": "own", "diameter": {more}}}"#);
    let drilled = put("0.06");
    meets(&[("hardware", &drilled), offset], over, under, &[]);
    meets(&[("hardware", &drilled), shell], over, under, &[]);
    let (bore, shoulder) = (put(r#"0.04, "mouth": "counterbore""#), 0.122);
    meets(&[("hardware", &bore), offset], over, under, &[]);
    meets(
        &[("hardware", &bore), offset],
        [shoulder, 0.0, 0.5],
        [shoulder, 0.0, 0.0],
        &[0.494, 0.55],
    );
    let line = r#"{"center": [0.1, 0, 0.04], "shape": "line", "points": "[[-0.05, 0], [0.05, 0]]", "band": 0.06, "depth": 0.005, "follow": true}"#;
    meets(&[("cut", line), offset], over, under, &[0.455, 0.55]);
    // but not into what hangs over them
    let room = r#"{"center": [0.2, 0, 0], "rotation": [0, 90, 0], "size": [0.03, 0.2], "depth": 0.15}"#;
    let inside =
        r#"{"center": [0.1, 0, -0.015], "size": "own", "diameter": 0.02, "until": "depth", "depth": 0.01, "tip": 0}"#;
    meets(
        &[
            ("cut", room),
            ("hardware", inside),
            ("field_offset", r#"{"amount": 0.003}"#),
        ],
        over,
        under,
        &[0.457, 0.488, 0.522, 0.543],
    );

    // one that runs on under a wall beside it takes nothing of the wall: its floor and the foot of the wall come toward each other
    let ledge = r#"{"center": [0.1, 0, 0.04], "size": [0.2, 0.3], "depth": 0.04}"#;
    let under_wall = r#"{"center": [0, 0, 0], "size": [0.08, 0.08], "depth": 0.03}"#;
    let foot = 0.02 * 0.04 * 2f64.sqrt(); // it begins so much over the ledge
    meets(
        &[("cut", ledge), ("cut", under_wall), offset],
        [-0.02, 0.0, 0.5],
        [-0.02, 0.0, 0.0],
        &[0.45, 0.51 - foot, 0.52, 0.55],
    );

    // under a bridge a pocket is open only as far as that is, however often the part is made thicker
    let slot = r#"{"center": [0, -0.13, 0], "rotation": [90, 0, 0], "size": [0.2, 0.015], "until": "through"}"#;
    let pocket = r#"{"center": [0, 0, -0.0075], "size": [0.04, 0.04], "depth": 0.02}"#;
    let half = ("field_offset", r#"{"amount": 0.005}"#);
    for thicker in [vec![offset], vec![half, half]] {
        let steps = [vec![("cut", slot), ("cut", pocket)], thicker].concat();
        let at = [0.45, 0.4825, 0.4975, 0.55];
        meets(&steps, [0.0, 0.0, -0.5], [0.0; 3], &at);
    }

    let face = |more: &str| {
        let face = r#"{"kind": "face", "of": [{"shape": "plate", "face": "+z"}], "rest": [0.1, 0, 0.04], "at": [0.1, 0, 0.04]}"#;
        format!(r#"{{"faces": [{face}], "inset": 0.04, {more}}}"#)
    };
    meets(
        &[("extrude_faces", &face(r#""distance": -0.03"#)), offset],
        over,
        under,
        &[0.48, 0.55],
    );
    meets(
        &[("extrude_faces", &face(r#""distance": -0.08"#)), offset],
        over,
        under,
        &[],
    );

    // the corner is as round as before and by the offset more, all along
    let edge = r#"{"kind": "edge", "of": [{"shape": "plate", "face": "+x"}, {"shape": "plate", "face": "+z"}],
        "rest": [0.2, 0, 0.04], "at": [0.2, 0, 0.04]}"#;
    let bevel = |more: &str| format!(r#"{{"edges": [{edge}], "size": 0.03{more}}}"#);
    let far = 0.5 * std::f64::consts::SQRT_2;
    for y in [-0.139, 0.0, 0.1] {
        let (from, to) = ([0.67, y, 0.51], [0.17, y, 0.01]);
        let first = |steps: &[(&str, &str)]| {
            let way = std::array::from_fn(|k| to[k] - from[k]);
            Gauge::new(&made(steps)).probe().crossings(from, unit(way), 2.0, 1e-7)[0]
        };
        let [round, flat] =
            [bevel(""), bevel(r#", "style": "flat""#)].map(|b| first(&[("field_edge_bevel", &b), offset]));
        assert!((round - (far - 0.04)).abs() < 1e-5, "{y}: {round}");
        assert!((flat - (far - 0.01 - 0.03 / 2f64.sqrt())).abs() < 1e-5, "{y}: {flat}");
    }
}

/// How deep a line is at a place on the surface, which faces this way.
fn deep(shape: &Arc<Shape>, at: P3, out: P3) -> f64 {
    let from = [0, 1, 2].map(|k| at[k] + 0.01 * out[k]);
    let hit = Gauge::new(shape).probe().hit(from, out.map(|x| -x), 1.0);
    hit.expect("the part").far - 0.01
}

#[track_caller]
fn is_deep(shape: &Arc<Shape>, all: &[(P3, P3, f64)]) {
    for (at, out, want) in all {
        let found = deep(shape, *at, *out);
        assert!((found - want).abs() < 1e-7, "{found}, not {want}, at {at:?}");
    }
}

#[test]
fn a_line_is_cut_from_end_to_end() {
    let line = |more: &str| {
        let all = r#""shape": "line", "band": 0.01, "depth": 0.004, "points": "[[-0.05, 0], [0, 0], [0, 0.05]]""#;
        cut(&[], &format!("{{{all}{more}}}"))
    };
    let (on, beside) = ([0.07, 0.0, 0.04], [0.07, 0.0051, 0.04]);
    let past = [0.0451, 0.0, 0.04]; // just before its round end
    let round = line("");
    is_deep(&round, &[(on, UP, 0.004), (beside, UP, 0.0), (past, UP, 0.004)]);
    // nothing leads from its one end to the other
    is_deep(
        &round,
        &[([0.075, 0.025, 0.04], UP, 0.0), ([0.1, 0.0549, 0.04], UP, 0.004)],
    );
    let flat = line(r#", "ends": "flat""#);
    is_deep(
        &flat,
        &[(on, UP, 0.004), (past, UP, 0.0), ([0.0501, 0.0049, 0.04], UP, 0.004)],
    );
    // a corner goes round the same way the line does
    let corner = line(r#", "corner": 0.03"#);
    is_deep(
        &corner,
        &[([0.1, 0.0, 0.04], UP, 0.0), ([0.1 - 0.0088, 0.0088, 0.04], UP, 0.004)],
    );
    // as deep as half its width in the middle, and a V gets there evenly
    let v = line(r#", "profile": "v""#);
    is_deep(&v, &[(on, UP, 0.005), ([0.07, 0.002, 0.04], UP, 0.003)]);
    let round = line(r#", "profile": "round""#);
    is_deep(&round, &[(on, UP, 0.005), ([0.07, 0.003, 0.04], UP, 0.004)]);
    // one that ends on itself has nothing cut off there
    let t = r#"{"shape": "line", "band": 0.01, "depth": 0.004, "ends": "flat", "points":
        "[[-0.05, 0], [0.05, 0], [0.05, 0.03], [0, 0.03], [0, 0]]"}"#;
    is_deep(
        &cut(&[], t),
        &[([0.1, 0.004, 0.04], UP, 0.004), ([0.1, -0.004, 0.04], UP, 0.004)],
    );
    // and a slot goes through
    holds(
        &line(r#", "until": "through""#),
        &[([0.07, 0.0, -0.039], false), ([0.07, 0.006, 0.0], true)],
    );
}

/// Over an edge and around a curve a line stays as deep, and lines that cross are no deeper there.
#[test]
fn a_line_follows_the_surface() {
    let over = r#""shape": "line", "band": 0.01, "depth": 0.004, "follow": true, "points": "[[-0.05, 0], [0.2, 0]]""#;
    let side = [1.0, 0.0, 0.0];
    let down = [0.0, 0.0, -1.0];
    let half = cut(&[], &format!("{{{over}}}"));
    is_deep(&half, &[([0.1, 0.0, 0.04], UP, 0.004), ([0.2, 0.0, 0.02], side, 0.004)]);
    is_deep(&half, &[([0.2, 0.0, -0.01], side, 0.0), ([0.1, 0.0, -0.04], down, 0.0)]);
    let whole = cut(&[], &format!("{{{over}, \"around\": true}}"));
    for (x, out) in [(0.2, side), (-0.2, [-1.0, 0.0, 0.0])] {
        is_deep(&whole, &[([x, 0.0, 0.0], out, 0.004), ([x, 0.006, 0.0], out, 0.0)]);
    }
    is_deep(
        &whole,
        &[([-0.15, 0.0, -0.04], down, 0.004), ([-0.15, 0.0, 0.04], UP, 0.004)],
    );

    // a ball, where only the way out of it says what deep is
    let ball = [("plate", "field_sphere", with(r#"{"radius": 0.2}"#))];
    let line = cut(
        &ball,
        &format!("{{{over}, \"on\": [], \"center\": [0, 0, 0.2], \"around\": true}}"),
    );
    for turn in [0.3f64, 1.2, 2.0, 4.0, 5.5] {
        let out = [turn.cos(), 0.0, turn.sin()];
        is_deep(&line, &[(out.map(|x| 0.2 * x), out, 0.004)]);
    }

    let first = with(
        r#"{"shape": "line", "band": 0.008, "depth": 0.006, "follow": true, "center": [0.1, 0, 0.04],
        "points": "[[0, -0.1], [0, 0.1]]"}"#,
    );
    let hole = with(r#"{"shape": "circle", "size": [0.02, 0.02], "until": "through", "center": [-0.1, 0, 0.04]}"#);
    for before in [
        vec![("first", "cut", first.clone())],
        vec![("first", "cut", first), ("hole", "cut", hole)],
    ] {
        let both = cut(&before, &format!("{{{over}}}"));
        // the deeper one where they cross, and each alone beside that
        is_deep(&both, &[([0.1, 0.0, 0.04], UP, 0.006), ([0.1, 0.02, 0.04], UP, 0.006)]);
        is_deep(
            &both,
            &[([0.1045, 0.0, 0.04], UP, 0.004), ([0.1039, 0.0049, 0.04], UP, 0.006)],
        );
        if before.len() > 1 {
            holds(&both, &[([-0.1, 0.0, 0.0], false)]);
        }
    }
}

/// It climbs over what stands in its way, and goes down a ledge when it goes to the wall.
#[test]
fn a_line_goes_over_steps() {
    let up = with(r#"{"on": [], "mode": "add", "size": [0.06, 0.1], "depth": 0.05, "center": [0.1, 0, 0.04]}"#);
    let ledge = with(r#"{"on": [], "size": [0.1, 0.3], "depth": 0.06, "center": [-0.15, 0, 0.04]}"#);
    let before = [("up", "cut", up), ("ledge", "cut", ledge)];
    for (until, below) in [("depth", 0.0), ("wall", 0.003), ("through", 0.003)] {
        let line = r#""shape": "line", "on": [], "center": [0, 0, 0.04], "band": 0.01, "depth": 0.003, "follow": true"#;
        let made = cut(
            &before,
            &format!(r#"{{{line}, "until": "{until}", "points": "[[-0.3, 0], [0.3, 0]]"}}"#),
        );
        is_deep(&made, &[([0.0, 0.0, 0.04], UP, 0.003), ([0.1, 0.0, 0.09], UP, 0.003)]);
        is_deep(&made, &[([0.07, 0.0, 0.065], [-1.0, 0.0, 0.0], 0.003)]);
        is_deep(&made, &[([-0.15, 0.0, -0.02], UP, below)]);
    }
}

/// A flat end takes nothing from a line that is near it, not from its own either.
#[test]
fn a_flat_end_leaves_the_lines_beside_it() {
    for gap in [0.001, 0.003, 0.006, 0.011] {
        let x = 0.01 + gap;
        let hook = format!("[[{x}, 0], [{x}, 0.05], [-0.05, 0.05], [-0.05, 0], [0, 0]]");
        for points in [
            format!("[[[-0.05, 0], [0, 0]], [[{x}, -0.05], [{x}, 0.05]]]"),
            hook.replace(&format!("[{x}, 0]"), &format!("[{x}, -0.05]")),
        ] {
            let made = cut(
                &[],
                &format!(r#"{{"shape": "line", "band": 0.01, "depth": 0.004, "ends": "flat", "points": "{points}"}}"#),
            );
            let at = |x: f64, deep: f64| ([0.1 + x, 0.0, 0.04], UP, deep);
            is_deep(
                &made,
                &[
                    at(-0.001, 0.004),
                    at(x - 0.0049, 0.004),
                    at(x, 0.004),
                    at(x + 0.0049, 0.004),
                ],
            );
            if gap > 0.005 {
                is_deep(&made, &[at(0.5 * gap, 0.0), at(0.0005, 0.0)]);
            }
            // the flat end reaches its corners
            let corner = ([0.0995, 0.0045, 0.04], UP, 0.004);
            is_deep(&made, &[corner]);
        }
    }
}

/// Which face is at a place, and which way it faces.
fn face_at(shape: &Arc<Shape>, p: P3) -> (String, P3) {
    let found = Twin::new(shape).face_at(p, 1e-5).expect("there is a face");
    let face = &found.handle.of[0];
    (format!("{} {} {}", face.by, face.solid, face.side), found.out[0])
}

#[test]
fn a_drawn_face_is_flat_until_it_is_pulled_and_keeps_its_name() {
    let drawn = |high: f64| {
        cut(
            &[],
            &format!(r#"{{"mode": "face", "shape": "circle", "height": {high}}}"#),
        )
    };
    let plate = cut(&[], r#"{"size": [0, 0]}"#);
    let (a, b) = (Gauge::new(&plate), Gauge::new(&drawn(0.0)));
    for i in 0..200 {
        let p = [0.61803, 0.75488, 0.56984].map(|step: f64| 0.5 * ((f64::from(i) * step).fract() - 0.5));
        assert_eq!(a.probe().value(p), b.probe().value(p));
    }
    for high in [0.03, 1e-6, 0.0, -1e-6, -0.03] {
        let shape = drawn(high);
        let (name, out) = face_at(&shape, [0.105, 0.0, 0.04 + high]);
        assert_eq!((name.as_str(), out[2] > 0.999_999), ("cut 0 +z", true), "{high}");
        assert_eq!(face_at(&shape, [0.13, 0.0, 0.04]).0, "plate 0 +z");
        if high.abs() > 1e-3 {
            assert_eq!(face_at(&shape, [0.12, 0.0, 0.04 + 0.5 * high]).0, "cut 0 wall");
        }
    }
}

#[test]
fn a_drawn_face_ends_where_the_one_below_it_does() {
    // over the rim of the plate, and with a hole in it
    let hole = (
        "hole",
        "cut",
        with(r#"{"center": [0.17, 0, 0.04], "shape": "circle", "size": [0.02, 0.02], "until": "through"}"#),
    );
    let drawn = |high: f64| {
        let set = format!(r#"{{"mode": "face", "center": [0.2, 0, 0.04], "size": [0.1, 0.06], "height": {high}}}"#);
        cut(std::slice::from_ref(&hole), &set)
    };
    let out = drawn(0.02);
    holds(
        &out,
        &[
            ([0.19, 0.0, 0.055], true),
            ([0.201, 0.0, 0.055], false),
            ([0.201, 0.0, 0.039], false),
            ([0.17, 0.0, 0.055], false),
            ([0.17, 0.0, 0.03], false),
            ([0.155, 0.0, 0.055], true),
        ],
    );
    assert_eq!(face_at(&out, [0.19, 0.0, 0.06]).0, "cut 0 +z");
    let into = drawn(-0.02);
    holds(
        &into,
        &[
            ([0.1999, 0.0, 0.025], false),
            ([0.1999, 0.0, 0.015], true),
            ([0.155, 0.0, 0.025], false),
            ([0.1499, 0.0, 0.025], true),
        ],
    );
    assert_eq!(face_at(&into, [0.19, 0.0, 0.02]).0, "cut 0 +z");
}

#[test]
fn a_face_drawn_on_a_round_wall_goes_round_with_it() {
    let pole = ("plate", "field_cylinder", with(r#"{"radius": 0.1, "height": 0.4}"#));
    let wall = r#""on": [{"kind": "face", "of": [{"shape": "plate", "face": "wall"}], "rest": [0.1, 0, 0], "at": [0.1, 0, 0],
        "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]]}], "center": [0.1, 0, 0], "rotation": [90, 0, 90], "wrap": true"#;
    for high in [0.0, 0.02, -0.02] {
        let shape = cut(
            std::slice::from_ref(&pole),
            &format!(r#"{{{wall}, "mode": "face", "shape": "box", "size": [0.1, 0.1], "height": {high}}}"#),
        );
        // half a meter around the pole, at the middle and near its end
        for turn in [0.0f64, 0.4, -0.45] {
            let at = |r: f64| [r * turn.cos(), r * turn.sin(), 0.03];
            let (name, out) = face_at(&shape, at(0.1 + high));
            assert_eq!(name, "cut 0 +z", "{high} {turn}");
            assert!(
                unit(at(1.0)).iter().zip(out).take(2).all(|(a, b)| (a - b).abs() < 0.05),
                "{out:?}"
            );
        }
        assert_eq!(
            face_at(&shape, [0.1 * 0.6f64.cos(), 0.1 * 0.6f64.sin(), 0.03]).0,
            "plate 0 wall"
        );
        // the line around it lies on the wall as well. Pulled, its edges show without
        let long = |[a, b]: [[f64; 3]; 2]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt();
        let around: f64 = shape.partings().into_iter().map(|(ends, _)| long(ends)).sum();
        let told = if high == 0.0 { 0.4 } else { 0.0 };
        assert!((around - told).abs() < 1e-3, "{around}");
    }
}

#[test]
fn steps_go_on_from_a_drawn_face_and_from_the_one_around_it() {
    let on = |step: &str| {
        let at = if step == "first" {
            "[0.1, 0, 0]"
        } else {
            "[-0.1, 0, 0.04]"
        };
        format!(
            r#"[{{"kind": "face", "of": [{{"shape": "{step}", "face": "+z"}}], "rest": {at}, "at": {at}, "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]]}}]"#
        )
    };
    let ring = |high: f64| {
        let top = on("plate");
        let set = format!(
            r#"{{"on": {top}, "mode": "face", "shape": "circle", "size": [0.06, 0.06], "center": [0.1, 0, 0.04], "height": {high}}}"#
        );
        ("first", "cut", with(&set))
    };
    // a hole that hangs on it goes along
    for high in [0.0, 0.03] {
        let middle = on("first").replace("[0.1, 0, 0]", "[0, 0, 0]");
        let set = format!(r#"{{"on": {middle}, "center": [0, 0, 0], "size": [0.02, 0.02], "depth": 0.01}}"#);
        let holed = cut(&[ring(high)], &set);
        let p = |z: f64| [0.1, 0.0, 0.04 + high + z];
        holds(&holed, &[(p(-0.009), false), (p(-0.011), true)]);
    }
    // each is pulled out, or given a rim, without the other
    let faces = |step: &str, more: &str| {
        let on = on(step).replace("[0.1, 0, 0]", "[0, 0, 0]");
        let out = ("pull", "extrude_faces", with(&format!(r#"{{"faces": {on}, {more}}}"#)));
        cut(&[ring(0.0), out], r#"{"size": [0, 0]}"#)
    };
    let (inside, rim, around) = ([0.1, 0.0, 0.05], [0.128, 0.0, 0.05], [0.14, 0.0, 0.05]);
    let out = r#""distance": 0.02"#;
    holds(&faces("first", out), &[(inside, true), (rim, true), (around, false)]);
    holds(&faces("plate", out), &[(inside, false), (rim, false), (around, true)]);
    let inset = r#""distance": 0.02, "inset": 0.005"#;
    holds(&faces("first", inset), &[(inside, true), (rim, false), (around, false)]);
}
