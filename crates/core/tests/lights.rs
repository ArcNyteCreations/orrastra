// SPDX-License-Identifier: GPL-3.0-or-later
//! Lights as a person adds them: in a place from where they light what they are for, however large that is.

use std::f64::consts::PI;
use std::time::{Duration, Instant};

use orrastra_core::{Desk, State};
use orrastra_nodes::light::{Light, Shines};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Matrix, Name, Value, across, dot, minus, unit};

fn now(desk: &Desk) -> std::sync::Arc<State> {
    let began = Instant::now();
    while desk.behind() {
        assert!(began.elapsed() < Duration::from_secs(20), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
    }
    desk.now()
}

/// The active object's light as it stands in the scene at a frame, and where.
fn light(state: &State, frame: f64) -> (Light, Matrix) {
    let id: &Name = state.active.as_ref().unwrap();
    let time = Time { frame, fps: 24.0 };
    let own = Light::at(&state.scene, state.scene.objects().get(id).unwrap(), time).unwrap();
    own.stands(&places(&state.scene, time).frame(id).unwrap())
}

#[test]
fn a_new_light_lights_what_is_picked_however_large_it_is() {
    for size in [0.01, 1.0, 400.0] {
        for kind in ["area", "point", "sun", "spot"] {
            let desk = Desk::open(|| {});
            desk.run("add_cube", [("location", [3.0, -2.0, 1.0].into())]);
            let cube = now(&desk).active.clone().unwrap();
            desk.run(
                "set_object_param",
                [
                    ("object", Value::Text(cube)),
                    ("param", "scale".into()),
                    ("value", [size; 3].into()),
                ],
            );
            desk.run("add_light", [("kind", kind.into())]);
            let state = now(&desk);
            let (light, at) = light(&state, 0.0);
            let to = minus([3.0, -2.0, 1.5], at.at);
            let far = dot(to, to).sqrt();
            let ahead = at.turn.map(|row| -row[2]);
            assert!(
                dot(unit(to).unwrap(), ahead) > 1.0 - 1e-3,
                "{kind} of {size} looks past it"
            );
            assert!(far > size && at.at[2] > 1.5, "{kind} stands inside of it or below");
            // what a wall there gets, by the formulas of the picture engine
            let falls = match light.shape {
                Shines::Sun { .. } => light.watts(),
                Shines::Area { .. } => light.watts() / (PI * far * far),
                _ => light.watts() / (4.0 * PI * far * far),
            };
            assert!((2.5..3.6).contains(&falls), "{kind} of {size}: {falls}");
            desk.close();
        }
    }
}

/// A scale sizes a sheet and nothing else, and no scale turns one round without it being seen where its arrow goes.
#[test]
fn a_scaled_light_shines_where_its_object_points() {
    let desk = Desk::open(|| {});
    for (kind, scale, sheet) in [
        ("area", [2.0, 3.0, 1.0], Some([2.0, 3.0])),
        ("area", [-2.0, 1.0, 1.0], Some([2.0, 1.0])),
        ("area", [1.0, 1.0, 0.0], Some([1.0, 1.0])),
        ("area", [0.0, 0.0, 0.0], Some([0.0, 0.0])),
        ("point", [5.0, 5.0, 5.0], None),
    ] {
        desk.run("add_light", [("kind", kind.into()), ("power", 100.0.into())]);
        let object = Value::Text(now(&desk).active.clone().unwrap());
        let set = |what: &str, value: Value| {
            desk.run(
                "set_object_param",
                [("object", object.clone()), ("param", what.into()), ("value", value)],
            );
        };
        set("rotation", [0.0; 3].into());
        set("scale", scale.into());
        if kind == "area" {
            desk.run(
                "set_node_param",
                [
                    ("node", object.clone()),
                    ("param", "size".into()),
                    ("value", 1.0.into()),
                ],
            );
        }
        let (light, at) = light(&now(&desk), 0.0);
        let [x, y, z] = [0, 1, 2].map(|i| at.turn.map(|row| row[i]));
        assert_eq!(z, [0.0, 0.0, 1.0], "{scale:?}");
        assert!(dot(across(x, y), z) > 1.0 - 1e-12, "{scale:?}");
        match (light.shape, sheet) {
            (Shines::Area { size, .. }, Some(sheet)) => assert_eq!(size, sheet),
            (Shines::Point { radius }, None) => assert!(radius < 1.0),
            other => panic!("{other:?}"),
        }
        assert!(
            (light.watts() - 100.0).abs() < 1e-9,
            "a larger one is softer, not stronger"
        );
    }
    desk.close();
}

/// The numbers of a light as the old app and Blender count them.
#[test]
fn settings_of_a_light_count_as_they_say() {
    let desk = Desk::open(|| {});
    desk.run("add_light", [("power", 10.0.into())]);
    let node = Value::Text(now(&desk).active.clone().unwrap());
    let set = |settings: &[(&str, Value)]| {
        for (what, value) in settings {
            desk.run(
                "set_node_param",
                [
                    ("node", node.clone()),
                    ("param", (*what).into()),
                    ("value", value.clone()),
                ],
            );
        }
        light(&now(&desk), 0.0).0
    };
    let near = |a: f64, b: f64| assert!((a / b - 1.0).abs() < 1e-9, "{a} is not {b}");
    near(set(&[("exposure", 1.0.into())]).watts(), 20.0);
    // for each square meter of it
    let sheet = [
        ("size", 2.0.into()),
        ("size_y", 3.0.into()),
        ("normalize", false.into()),
    ];
    near(set(&sheet).watts(), 20.0 * 4.0);
    near(set(&[("shape", "rectangle".into())]).watts(), 20.0 * 6.0);
    near(set(&[("shape", "ellipse".into())]).watts(), 20.0 * 6.0 * PI / 4.0);
    near(
        set(&[("kind", "point".into()), ("radius", 0.5.into())]).watts(),
        20.0 * PI,
    );
    // a sun has a strength of its own, and no size to go by
    near(set(&[("kind", "sun".into()), ("strength", 4.0.into())]).watts(), 8.0);
    let [r, g, b] = set(&[("use_temperature", true.into()), ("temperature", 2700.0.into())]).color;
    assert!(r > g && g > b, "a warm one is red: {r} {g} {b}");
    desk.close();
}

/// What is hidden in the panel must do nothing, at no frame.
#[test]
fn only_what_acts_at_no_frame_is_left_out() {
    let desk = Desk::open(|| {});
    desk.run("add_sun_light", []);
    let object = now(&desk).active.clone().unwrap();
    let node = now(&desk).scene.objects().get(&object).unwrap().node().unwrap().clone();
    let reads = |state: &State, setting: &str| state.scene.reads(state.scene.nodes().get(&node).unwrap(), setting);
    let state = now(&desk);
    assert!(reads(&state, "strength") && !reads(&state, "power") && !reads(&state, "temperature"));
    desk.run(
        "set_expression",
        [
            ("node", Value::Text(node.clone())),
            ("param", "use_temperature".into()),
            ("text", "F > 10".into()),
        ],
    );
    let state = now(&desk);
    assert!(reads(&state, "temperature"), "{:?}", desk.notice());
    desk.close();
}

/// Nothing looks for a light inside an asset: its object would go dark without a word.
#[test]
fn a_light_stays_out_of_assets() {
    let desk = Desk::open(|| {});
    desk.run("add_light", []);
    let node = Value::Text(now(&desk).active.clone().unwrap());
    desk.run("group_nodes", [("nodes", node)]);
    desk.run("create_asset", [("name", "Lamp".into())]);
    let state = now(&desk);
    light(&state, 0.0);
    assert!(
        desk.notice().is_some_and(|n| format!("{n:?}").contains("Take it out")),
        "{:?}",
        desk.notice()
    );
    desk.close();
}
