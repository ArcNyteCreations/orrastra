// SPDX-License-Identifier: GPL-3.0-or-later
//! What a cut leaves of a shape, and that it goes along with the face it was drawn on.

mod works;

use orrastra_field::{Gauge, Shape};
use orrastra_nodes::Data;
use orrastra_scene::{Map, Node, Scene, Value};
use std::sync::Arc;

use works::{Works, node, want, wire};

type P3 = [f64; 3];

/// A plate, 40 x 26 x 8 cm, whatever is done to it before the cut, and the cut on its top.
fn cut(before: &[(&str, &str, Map)], settings: &str) -> Arc<Shape> {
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
    let Data::Field(shape) = &outcome.data.as_ref().unwrap()[0] else {
        panic!("no shape")
    };
    shape.clone()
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
