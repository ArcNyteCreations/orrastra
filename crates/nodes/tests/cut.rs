// SPDX-License-Identifier: GPL-3.0-or-later
//! What a cut leaves of a shape, and that it goes along with the face it was drawn on.

mod works;

use orrastra_field::{Gauge, Shape, unit};
use orrastra_nodes::Data;
use orrastra_scene::{Map, Node, Scene, Value};
use std::sync::Arc;

use works::{Works, node, want, wire};

type P2 = [f64; 2];
type P3 = [f64; 3];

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
    // also when what stands between makes the part smaller
    let small = ("field_transform", r#"{"scale": [0.1, 0.1, 0.1]}"#);
    meets(
        &[("cut", &hole), small, offset],
        [0.01, 0.0, 0.5],
        [0.01, 0.0, 0.0],
        &[],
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
