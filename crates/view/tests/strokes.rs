// SPDX-License-Identifier: GPL-3.0-or-later
//! What brushes painted lies on the shape of each object that wears it.

mod stage;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use orrastra_core::Desk;
use orrastra_field::{Stands, Twin};
use orrastra_geometry::{Column, Cuts, Domain, Geometry};
use orrastra_gpu::Card;
use orrastra_nodes::hang;
use orrastra_render::{Limits, Quality, Slot, Subject, Tracer, trials};
use orrastra_scene::{Map, Name, Node, Object, Scene, V3, Value, Wire};
use orrastra_strokes::{Brush, Point, Stroke};
use orrastra_view::{Parts, Subjects};

const RED: V3 = [0.8, 0.1, 0.05];

/// Along X on top of a box of 1 m, as a file has it.
fn stroke(y: f64) -> Value {
    let points = (-10..=10).map(|i| [0.02 * f64::from(i), y, 0.5]).collect();
    laid("albedo", RED, 0.1, points)
}

/// Light, along Y, high enough for the slab and the block below.
fn glowing(x: f64) -> Value {
    let points = (-10..=10).map(|i| [x, 0.005 * f64::from(i), if x < 0.0 { 0.01 } else { 0.05 }]);
    laid("emission", [1.0; 3], 0.02, points.collect())
}

fn laid(channel: &str, color: V3, radius: f64, places: Vec<V3>) -> Value {
    let mut brush = Brush::default();
    let paint = [(Name::from(channel), color.into())].into_iter().collect::<Map>();
    for (id, value) in [
        ("strength", 1.0.into()),
        ("pressure_strength", false.into()),
        ("paint", Value::Map(paint)),
    ] {
        brush.set(id, value).unwrap();
    }
    let mut stroke = Stroke::new(brush);
    let point = |at: V3| Point {
        at,
        out: [0.0, 0.0, 1.0],
        radius,
        apart: 0.2 * radius,
        pressure: 1.0,
        tilt: [0.0; 2],
        turn: 0.0,
        time: 0.0,
    };
    stroke.points = places.into_iter().map(point).collect();
    Value::Map(stroke.write()).write_short().as_str().into()
}

fn strokes(all: &[(String, Value)]) -> Node {
    let all = all.iter().map(|(id, text)| ((**id).into(), text.clone()));
    let all = Value::Map(all.collect::<Map>());
    Node::new(
        "paint_strokes",
        [("strokes".into(), all)].into_iter().collect(),
        [0.0; 2],
    )
}

/// Whether an object is red at these places. Nothing of it is anything between.
fn red_at<const N: usize>(desk: &Desk, parts: &Parts, subject: &Subject, id: &str, places: [V3; N]) -> [bool; N] {
    let thing = subject.things.iter().find(|t| *parts.all[t.id as usize].object == *id);
    let material = subject.materials[thing.unwrap().material as usize].clone();
    let green = Slot::BASE_COLOR.part(1);
    let green = material.given.into_iter().find(|(at, _)| *at == green);
    let green = green.expect("a stroke isn't the same everywhere").1;
    let all: [Vec<f32>; 1] = stage::in_a_job(desk, move |bench| {
        let cuts = Cuts::even(N as u64);
        let column = |all: Vec<f32>| {
            Column::make(bench, &cuts, 3, move |rows: std::ops::Range<u64>| {
                Ok(all[rows.start as usize * 3..rows.end as usize * 3].to_vec())
            })
        };
        let place = column(places.iter().flatten().map(|x| *x as f32).collect())?;
        let out = column(places.iter().flat_map(|_| [0.0, 0.0, 1.0]).collect())?;
        let mut ground = Geometry::points(place, cuts);
        ground.rows_mut(Domain::Point).set("N", out);
        ground.numbers(bench, Domain::Point, [green])
    });
    // what lies under it is gray, half under a blue
    std::array::from_fn(|i| {
        let much = (0.5 - f64::from(all[0][i])) / (0.5 - RED[1]);
        much > 0.7
            || (much > 1e-3)
                .then(|| panic!("{id}: {much} at {:?}", places[i]))
                .is_some()
    })
}

#[test]
fn strokes_lie_on_each_shape_and_are_soon_laid() {
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    for (id, kind, settings) in [
        ("solid", "field_box", "{}"),
        ("mesh", "box_mesh", r#"{"size": [1, 1, 1]}"#),
        ("other", "box_mesh", r#"{"size": [1, 1, 0.5]}"#),
        ("base", "paint_fill", r#"{"albedo": [0.1, 0.2, 0.3], "opacity": 0.5}"#),
    ] {
        scene.set_node(id, stage::shape(kind, settings));
    }
    let many = |n: usize| -> Vec<(String, Value)> {
        (0..n)
            .map(|i| (format!("s{i}"), stroke(-0.3 + 0.3 * i as f64 / n.max(2) as f64)))
            .collect()
    };
    let one = vec![("first".to_owned(), stroke(0.0))];
    let mut two = one.clone();
    two.push(("second".into(), stroke(0.3)));
    scene.set_node("red", strokes(&one));
    scene.add_wire(Wire::new("base", "layers", "red", "layers"));
    for id in ["solid", "mesh", "other"] {
        let mut object = Object::new(id, Some(id));
        object.set("paint", "red".into());
        scene.set_object(id, object);
    }
    // as the old app kept them: a line, and a dab that takes some of it away
    let old = r#"[
        {"path": {"points": [[-0.3, 0.3, 0.5], [0.3, 0.3, 0.5]], "radius": 0.05, "hardness": 0.9},
            "channels": {"albedo": [0.8, 0.1, 0.05]}},
        {"dabs": [[0.2, 0.3, 0.5, 0.1, 0.9, 1]], "erase": true}
    ]"#;
    let mut node = stage::shape("paint_strokes", "{}");
    node.set("strokes", old.into());
    scene.set_node("old", node);
    let mut object = Object::new("aged", Some("solid"));
    object.set("paint", "old".into());
    scene.set_object("aged", object);
    let (mut parts, mut subjects) = (Parts::default(), Subjects::default());
    let mut show = |scene: &Scene| {
        parts = stage::made(&desk, scene, &parts).0;
        let results = stage::with_looks(&desk, scene, &parts).2;
        let all: Arc<HashSet<Name>> = Arc::default();
        let began = Instant::now();
        subjects = stage::next(&desk, &subjects, &parts, scene, &results, std::slice::from_ref(&all));
        let took = began.elapsed().as_millis();
        assert!(subjects.wrong.is_empty(), "{:?}", subjects.wrong);
        (parts.clone(), subjects.get(&all).unwrap().clone(), took)
    };
    let places = [
        [0.0, 0.0, 0.5],
        [0.15, 0.03, 0.5],
        [0.0, 0.3, 0.5],
        [0.45, 0.0, 0.5],
        [0.0, 0.0, 0.25],
    ];
    let (parts, first, _) = show(&scene);
    assert_eq!(
        red_at(&desk, &parts, &first, "solid", places),
        [true, true, false, false, false]
    );
    assert_eq!(
        red_at(&desk, &parts, &first, "mesh", places),
        [true, true, false, false, false]
    );
    assert_eq!(
        red_at(&desk, &parts, &first, "other", places),
        [false; 5],
        "its top is lower"
    );

    scene.set_node("red", strokes(&two));
    let (parts, second, _) = show(&scene);
    for id in ["solid", "mesh"] {
        assert_eq!(
            red_at(&desk, &parts, &second, id, places),
            [true, true, true, false, false],
            "{id}"
        );
    }
    scene.set_node("red", strokes(&one));
    let (parts, back, _) = show(&scene);
    for id in ["solid", "mesh"] {
        assert_eq!(
            red_at(&desk, &parts, &back, id, places),
            [true, true, false, false, false],
            "{id}"
        );
    }

    let mut all = many(100);
    scene.set_node("red", strokes(&all));
    let (.., long) = show(&scene);
    all.push(("last".into(), stroke(0.3)));
    scene.set_node("red", strokes(&all));
    let (.., took) = show(&scene);
    assert!(took < long / 5, "100 strokes take {long} ms, and one more {took} ms");

    // a slot across the strokes: its floor is bare, and all beside it stays
    scene.set_node(
        "slot",
        stage::shape("field_box", r#"{"size": [0.1, 2, 0.4], "center": [0, 0, 0.5]}"#),
    );
    scene.set_node("cut", stage::shape("field_boolean", r#"{"mode": "subtract"}"#));
    scene.add_wire(Wire::new("solid", "field", "cut", "a"));
    scene.add_wire(Wire::new("slot", "field", "cut", "b"));
    let mut object = scene.objects().get("solid").unwrap().as_ref().clone();
    object.set("node", "cut".into());
    scene.set_object("solid", object);
    for id in ["mesh", "other"] {
        scene.remove_object(id);
    }
    let (parts, cut, _) = show(&scene);
    let beside = [[0.1, 0.0, 0.5], [0.1, 0.3, 0.5], [0.0, 0.0, 0.3], [0.45, 0.0, 0.5]];
    assert_eq!(red_at(&desk, &parts, &cut, "solid", beside), [true, true, false, false]);
}

/// Strokes go with the face they were drawn on when its solid changes, is moved or mirrored, and a layer without faces stays where it is.
#[test]
fn strokes_go_with_their_face() {
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    let box_of = |size: V3, center: V3| {
        let settings = [("size".into(), size.into()), ("center".into(), center.into())];
        Node::new("field_box", settings.into_iter().collect(), [0.0; 2])
    };
    scene.set_node("solid", box_of([1.0; 3], [0.0; 3]));
    scene.set_node(
        "red",
        strokes(&[("one".into(), stroke(0.0)), ("two".into(), stroke(0.3))]),
    );
    for (id, paint) in [("goes", "red"), ("stays", "left")] {
        let mut object = Object::new(id, Some("solid"));
        object.set("paint", paint.into());
        scene.set_object(id, object);
    }
    scene.set_node("left", scene.nodes().get("red").unwrap().as_ref().clone());
    let (mut parts, mut subjects) = (Parts::default(), Subjects::default());
    let mut show = |scene: &Scene| {
        parts = stage::made(&desk, scene, &parts).0;
        let results = stage::with_looks(&desk, scene, &parts).2;
        let all: Arc<HashSet<Name>> = Arc::default();
        subjects = stage::next(&desk, &subjects, &parts, scene, &results, std::slice::from_ref(&all));
        assert!(subjects.wrong.is_empty(), "{:?}", subjects.wrong);
        (parts.clone(), subjects.get(&all).unwrap().clone())
    };
    let (parts, _) = show(&scene);
    // as the hand that draws them writes it
    let mut red = scene.nodes().get("red").unwrap().as_ref().clone();
    let shape = parts.all[0].shape.shape().unwrap().clone();
    let all = red.setting("strokes").and_then(Value::map).unwrap().clone();
    let on = all.iter().map(|(id, text)| {
        let stroke = Value::read(text.text().unwrap()).unwrap();
        let stroke = Stroke::read(stroke.map().unwrap()).unwrap();
        let on = hang(&Twin::new(&shape), &mut Stands::new(&shape), &stroke);
        assert_eq!(on.list().unwrap().len(), 1, "one face");
        (id.clone(), on)
    });
    red.set("on", Value::Map(on.collect()));
    scene.set_node("red", red);
    let mut is = |scene: &Scene, goes: [bool; 3], stays: [bool; 3], places: [V3; 3]| {
        let (parts, subject) = show(scene);
        for (id, want) in [("goes", goes), ("stays", stays)] {
            assert_eq!(red_at(&desk, &parts, &subject, id, places), want, "{id} {places:?}");
        }
    };
    let none = [false; 3];
    is(
        &scene,
        [true, true, false],
        [true, true, false],
        [[0.1, 0.0, 0.5], [0.1, 0.3, 0.5], [0.45, 0.0, 0.5]],
    );
    // higher, and then pushed aside
    scene.set_node("solid", box_of([1.0, 1.0, 1.4], [0.0; 3]));
    is(
        &scene,
        [true, true, false],
        none,
        [[0.1, 0.0, 0.7], [0.1, 0.3, 0.7], [0.45, 0.0, 0.7]],
    );
    scene.set_node("solid", box_of([1.0, 1.0, 1.4], [1.0, 0.0, 0.0]));
    is(
        &scene,
        [true, true, false],
        none,
        [[1.1, 0.0, 0.7], [1.1, 0.3, 0.7], [1.45, 0.0, 0.7]],
    );
    // the other half has none of it
    scene.set_node("mirror", stage::shape("field_mirror", r#"{"axis": "x"}"#));
    scene.add_wire(Wire::new("solid", "field", "mirror", "field"));
    for id in ["goes", "stays"] {
        let mut object = scene.objects().get(id).unwrap().as_ref().clone();
        object.set("node", "mirror".into());
        scene.set_object(id, object);
    }
    is(
        &scene,
        [true, true, false],
        none,
        [[1.1, 0.0, 0.7], [1.1, 0.3, 0.7], [-1.1, 0.0, 0.7]],
    );
    // without the solid they lie where they were drawn
    scene.set_node("other", box_of([1.0; 3], [0.0; 3]));
    for id in ["goes", "stays"] {
        let mut object = scene.objects().get(id).unwrap().as_ref().clone();
        object.set("node", "other".into());
        scene.set_object(id, object);
    }
    is(
        &scene,
        [true, true, false],
        [true, true, false],
        [[0.1, 0.0, 0.5], [0.1, 0.3, 0.5], [0.45, 0.0, 0.5]],
    );
}

/// Rules go by the edges, the corners, what is around and how thick it is, and the engine draws strokes: each mask glows by itself.
#[test]
fn rules_find_edges_and_cracks_and_strokes_are_drawn() {
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    for (id, kind, settings) in [
        // a block of 5 cm on one half of a slab, and a thin plate
        ("slab", "field_box", r#"{"size": [0.2, 0.2, 0.02]}"#),
        (
            "block",
            "field_box",
            r#"{"size": [0.1, 0.2, 0.05], "center": [0.05, 0, 0.025]}"#,
        ),
        ("step", "field_boolean", "{}"),
        ("plate", "field_box", r#"{"size": [0.2, 0.2, 0.004]}"#),
        ("bends", "mask_curvature", r#"{"side": "signed"}"#),
        ("cracks", "mask_cavity", "{}"),
        ("open", "mask_ao", "{}"),
        ("thick", "mask_thickness", "{}"),
    ] {
        scene.set_node(id, stage::shape(kind, settings));
    }
    scene.add_wire(Wire::new("slab", "field", "step", "a"));
    scene.add_wire(Wire::new("block", "field", "step", "b"));
    for mask in ["bends", "cracks", "open", "thick"] {
        let glow = format!("{mask} glows");
        let settings = r#"{"set_emission": true, "emission": [1, 1, 1], "set_albedo": false}"#;
        scene.set_node(&glow, stage::shape("paint_fill", settings));
        scene.add_wire(Wire::new(mask, "mask", &glow, "mask"));
    }
    let shown = [
        ("step", "bends glows"),
        ("step", "cracks glows"),
        ("step", "open glows"),
        ("plate", "thick glows"),
        ("step", "red"),
    ];
    scene.set_node("red", strokes(&[("one".into(), glowing(-0.05))]));
    for (i, (shape, paint)) in shown.iter().enumerate() {
        let mut object = Object::new(paint, Some(shape));
        object.set("paint", (*paint).into());
        object.set("location", [i as f64, 0.0, 0.0].into());
        scene.set_object(paint, object);
    }
    let (mut parts, mut subjects) = (Parts::default(), Subjects::default());
    let all: Arc<HashSet<Name>> = Arc::default();
    let mut show = |scene: &Scene| {
        parts = stage::made(&desk, scene, &parts).0;
        let results = stage::with_looks(&desk, scene, &parts).2;
        subjects = stage::next(&desk, &subjects, &parts, scene, &results, std::slice::from_ref(&all));
        assert!(subjects.wrong.is_empty(), "{:?}", subjects.wrong);
        Subject {
            lamps: vec![],
            sky: [0.0; 3],
            ..Subject::clone(subjects.get(&all).unwrap())
        }
    };
    let first = show(&scene);
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    tracer.ready().unwrap();
    // 1 mm is a pixel
    let quality = Quality {
        samples: 4,
        bounces: 1,
        ..Quality::default()
    };
    let size = [200, 21];
    let mut glows = |subject: &Subject, i: usize, places: [f64; 4]| {
        let x = i as f64;
        let view = trials::look([x, -1e-3, 10.0], [x, 0.0, 0.0], 0.00105);
        tracer.begin(subject, false, &view, size, quality, None).unwrap();
        while !tracer.is_finished() {
            tracer.work().unwrap();
        }
        let light = tracer.light().unwrap();
        places.map(|at| f64::from(light.pixels()[10 * 200 + (100.0 + 1000.0 * at) as usize][0]))
    };
    // on the flat of the slab, in the corner, on the edge of the block, and on its flat top
    let places = [-0.05, -0.002, 0.002, 0.05];
    let near = |made: [f64; 4], want: [f64; 4], off: f64| {
        let all = made.iter().zip(want).all(|(a, b)| (a - b).abs() < off);
        assert!(all, "{made:.3?} and not {want:.3?}");
    };
    let bent = 0.5f64.tanh();
    near(
        glows(&first, 0, places),
        [0.5, 0.5 - bent / 2.0, 0.5 + bent / 2.0, 0.5],
        0.02,
    );
    near(
        glows(&first, 1, [-0.05, -0.001, 0.005, 0.05]),
        [0.0, bent, 0.0, 0.0],
        0.05,
    );
    near(glows(&first, 2, places), [0.0, 0.47, 0.0, 0.0], 0.05); // the wall hides near half of what is above
    // a ray gets through 4 mm within 1 cm where it goes straight enough
    near(glows(&first, 3, places), [0.16; 4], 0.1);
    let places = [-0.05, -0.02, 0.01, 0.05];
    near(glows(&first, 4, places), [1.0, 0.0, 0.0, 0.0], 0.02);
    // one more goes into what the card has
    let two = [("one".into(), glowing(-0.05)), ("two".into(), glowing(0.05))];
    scene.set_node("red", strokes(&two));
    near(glows(&show(&scene), 4, places), [1.0, 0.0, 0.0, 1.0], 0.02);
}
