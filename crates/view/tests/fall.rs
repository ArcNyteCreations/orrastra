// SPDX-License-Identifier: GPL-3.0-or-later
//! Where things come to rest, against what paper says.

mod stage;

use orrastra_core::Desk;
use orrastra_field::dot;
use orrastra_nodes::{Time, places};
use orrastra_scene::{Name, Object, Scene, V3, Value, turned, unit, way};
use orrastra_view::{Fall, Faller, Parts, Rest, Toward};
use stage::{in_a_job, made, shape};

const DOWN: Fall = Fall {
    toward: Toward::Way([0.0, 0.0, -1.0]),
    floor: Some([[0.0; 3], [0.0, 0.0, 1.0]]),
    lands: true,
    tilts: false,
};

/// An object of its own for each: its name, what makes it, and where it is.
fn scene(all: &[(&str, &str, &str, &str)]) -> Scene {
    let mut scene = Scene::new();
    for (id, kind, settings, place) in all {
        scene.set_node(id, shape(kind, settings));
        put(&mut scene, id, place);
    }
    scene
}

fn put(scene: &mut Scene, id: &str, place: &str) {
    let mut object = Object::new(id, Some(id));
    let Ok(Value::Map(place)) = Value::read(place) else {
        panic!("{place}")
    };
    place.iter().for_each(|(name, value)| object.set(name, value.clone()));
    scene.set_object(id, object);
}

/// Has these fall, each of them alone.
fn falls(desk: &Desk, scene: &Scene, fall: Fall, all: &[&str]) -> Vec<Option<Rest>> {
    let mut places = places(scene, Time::first(scene));
    let one = |id: &&str| {
        let frame = places.frame(&Name::from(*id)).unwrap();
        Faller {
            objects: vec![(*id).into()],
            origin: frame.at,
            up: unit(frame.turn.map(|row| row[2])).unwrap(),
        }
    };
    let all: Vec<Faller> = all.iter().map(one).collect();
    let (parts, _) = made(desk, scene, &Parts::default());
    let began = std::time::Instant::now();
    let rests = in_a_job(desk, move |bench| fall.all(&parts, &all, bench));
    println!("{:?} for {} things", began.elapsed(), rests.len());
    rests
}

#[track_caller]
fn goes(rest: Option<Rest>, by: V3, near: f64) {
    let rest = rest.expect("it lands");
    let off = (0..3).map(|k| (rest.by[k] - by[k]).abs()).fold(0.0, f64::max);
    assert!(off <= near, "{:?} instead of {by:?}, {off:e} off", rest.by);
}

/// The floor touches the lowest spot of the shape, not of the box around it: level things to the last digit, turned ones to a billionth.
#[test]
fn a_thing_rests_on_its_lowest_spot() {
    let desk = Desk::open(|| {});
    let turn = [31.0, 17.0, 50.0];
    // the lowest corner of the cube turned like that
    let corner: f64 = way(&turned(turn), [0.0; 3])[2] + turned(turn)[2].iter().map(|x| x.abs() * 0.5).sum::<f64>();
    let tilted = r#"{"location": [4, 0, 3], "rotation": [31, 17, 50]}"#;
    for (kind, settings) in [
        ("field_box", r#"{"size": [1, 1, 1]}"#),
        ("box_mesh", r#"{"size": [1, 1, 1]}"#),
    ] {
        let scene = scene(&[
            ("level", kind, settings, r#"{"location": [0, 0, 3.7]}"#),
            ("sunk", kind, settings, r#"{"location": [2, 0, 0.2]}"#),
            ("tilted", kind, settings, tilted),
            (
                "edge",
                kind,
                settings,
                r#"{"location": [6, 0, 3], "rotation": [0, 30, 0], "scale": [2, 1, 1]}"#,
            ),
        ]);
        let rests = falls(&desk, &scene, DOWN, &["level", "sunk", "tilted", "edge"]);
        goes(rests[0], [0.0, 0.0, -3.2], 1e-14);
        goes(rests[1], [0.0, 0.0, 0.3], 1e-14);
        goes(rests[2], [0.0, 0.0, corner - 3.0], 1e-9);
        let edge = 30f64.to_radians().sin() + 30f64.to_radians().cos() / 2.0;
        goes(rests[3], [0.0, 0.0, edge - 3.0], 1e-9);
    }
}

/// Round things meet beside their lowest spot, and a table stands on what is under its top, or on its thin legs.
#[test]
fn a_thing_rests_on_what_is_below() {
    let desk = Desk::open(|| {});
    let ball = r#"{"radius": 0.5}"#;
    let mut all = scene(&[
        ("upper", "field_sphere", ball, r#"{"location": [0.6, 0, 5]}"#),
        ("lower", "field_sphere", ball, r#"{"location": [0, 0, 0.5]}"#),
        (
            "wall",
            "field_box",
            r#"{"size": [0.2, 4, 3]}"#,
            r#"{"location": [10.1, 0, 1.5]}"#,
        ),
        // a hair in the wall, as things are that were put there by hand
        (
            "beside",
            "field_box",
            r#"{"size": [1, 1, 1]}"#,
            r#"{"location": [9.5000001, 0, 2]}"#,
        ),
        (
            "flush",
            "box_mesh",
            r#"{"size": [1, 1, 1]}"#,
            r#"{"location": [9.5, 1.2, 2]}"#,
        ),
        (
            "low",
            "field_box",
            r#"{"size": [0.3, 0.3, 1]}"#,
            r#"{"location": [20.2, 0.1, 0.5]}"#,
        ),
        (
            "cup",
            "box_mesh",
            r#"{"size": [0.1, 0.1, 0.1]}"#,
            r#"{"location": [19.8, 0, 2.15]}"#,
        ),
        (
            "ground",
            "grid",
            r#"{"size": [40, 40, 0], "rows": 3, "columns": 3}"#,
            r#"{"location": [20, 0, -0.5]}"#,
        ),
    ]);
    // a table: a top and two legs as thin as a finger, its upper side at 2.1 and its feet at 1.1
    all.set_node(
        "top",
        shape("field_box", r#"{"size": [1, 1, 0.1], "center": [0, 0, 0.45]}"#),
    );
    all.set_node(
        "leg",
        shape(
            "field_cylinder",
            r#"{"radius": 0.01, "height": 0.95, "center": [0.437, 0.311, -0.025]}"#,
        ),
    );
    all.set_node(
        "leg2",
        shape(
            "field_cylinder",
            r#"{"radius": 0.01, "height": 0.9, "center": [-0.437, 0.311, 0]}"#,
        ),
    );
    all.set_node("legs", shape("field_boolean", r#"{"mode": "union"}"#));
    all.set_node("table", shape("field_boolean", r#"{"mode": "union"}"#));
    for (from, to, input) in [
        ("leg", "legs", "a"),
        ("leg2", "legs", "b"),
        ("top", "table", "a"),
        ("legs", "table", "b"),
    ] {
        all.add_wire(orrastra_scene::Wire::new(from, "field", to, input));
    }
    put(&mut all, "table", r#"{"location": [20, 0, 1.6]}"#);
    let rests = falls(&desk, &all, DOWN, &["upper", "beside", "flush"]);
    goes(rests[0], [0.0, 0.0, 0.5 + 0.8 - 5.0], 1e-9);
    goes(rests[1], [0.0, 0.0, -1.5], 1e-12);
    goes(rests[2], [0.0, 0.0, -1.5], 1e-12);
    // the low box is 1 high, and its upper side is nearer to the table's top than the floor to its feet
    goes(falls(&desk, &all, DOWN, &["table"])[0], [0.0, 0.0, 1.0 - 2.0], 1e-9);
    all.remove_object("low");
    goes(falls(&desk, &all, DOWN, &["table"])[0], [0.0, 0.0, -1.1], 1e-9);
    // only the ground, and the cup comes along onto the table when both fall
    let both = falls(&desk, &all, Fall { floor: None, ..DOWN }, &["cup", "table"]);
    goes(both[1], [0.0, 0.0, -1.6], 1e-7);
    goes(both[0], [0.0, 0.0, -1.6], 1e-7);
    assert_eq!(
        falls(&desk, &all, Fall { floor: None, ..DOWN }, &["wall"])[0].map(|r| r.by[2]),
        Some(-0.5)
    );
}

/// On a slope a thing can stand square to it, and it can go away from the eye or to what is nearest.
#[test]
fn a_thing_goes_the_way_it_is_sent() {
    let desk = Desk::open(|| {});
    let cube = r#"{"size": [1, 1, 1]}"#;
    for kind in ["field_box", "box_mesh"] {
        let all = scene(&[
            (
                "slope",
                kind,
                r#"{"size": [6, 6, 1]}"#,
                r#"{"location": [0, 0, 1], "rotation": [0, 25, 0]}"#,
            ),
            ("cube", "field_box", cube, r#"{"location": [0.3, 0.2, 5]}"#),
        ]);
        let up = way(&turned([0.0, 25.0, 0.0]), [0.0, 0.0, 1.0]);
        let rest = falls(&desk, &all, Fall { tilts: true, ..DOWN }, &["cube"])[0].unwrap();
        let stands = rest.up.unwrap();
        assert!(dot(stands, up) > 1.0 - 1e-12, "{stands:?} instead of {up:?}");
        // its middle is half a meter over the slope, whose upper side is half a meter from its own middle
        let from = [0.3 + rest.by[0], 0.2 + rest.by[1], 5.0 + rest.by[2] - 1.0];
        assert!(
            (dot(from, up) - 1.0).abs() < 1e-7,
            "{} over the slope",
            dot(from, up) - 0.5
        );

        let eye = [0.3, 0.2, 20.0];
        let rest = falls(
            &desk,
            &all,
            Fall {
                toward: Toward::Away(eye),
                ..DOWN
            },
            &["cube"],
        );
        let down = falls(&desk, &all, DOWN, &["cube"]);
        goes(rest[0], down[0].unwrap().by, 1e-9);
        let rest = falls(
            &desk,
            &all,
            Fall {
                toward: Toward::Nearest,
                ..DOWN
            },
            &["cube"],
        )[0]
        .unwrap();
        let long = dot(rest.by, rest.by).sqrt();
        assert!(dot(rest.by, up) / long < -1.0 + 1e-6, "{:?}", rest.by);
    }
}
