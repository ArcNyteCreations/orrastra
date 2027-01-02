// SPDX-License-Identifier: GPL-3.0-or-later
//! Lights as a person adds them: in a place from where they light what they are for, however large that is.

use std::f64::consts::PI;
use std::time::{Duration, Instant};

use orrastra_core::{Desk, State};
use orrastra_nodes::light::{Light, Measure, Shines};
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

/// What a data sheet says of a lamp is what its light does: lumens over all it shines at, candela ahead, nits of its surface.
#[test]
fn a_light_typed_from_a_data_sheet_gives_that_light() {
    let desk = Desk::open(|| {});
    let time = Time { frame: 0.0, fps: 24.0 };
    let red = [1.0, 0.0, 0.0];
    for (kind, settings, scale, expected) in [
        (
            "point",
            vec![("radius", 0.1.into())],
            1.0,
            [1.0, 1.0 / (4.0 * PI), 1.0 / (4.0 * PI * PI * 0.01)],
        ),
        // a quarter of a ball, with a sharp edge: 120 degrees
        (
            "spot",
            vec![
                ("radius", 0.1.into()),
                ("spot_angle", 120.0.into()),
                ("spot_blend", 0.0.into()),
            ],
            1.0,
            [1.0, 1.0 / PI, 1.0 / (PI * PI * 0.01)],
        ),
        (
            "area",
            vec![("size", 1.0.into())],
            2.0,
            [1.0, 1.0 / PI, 1.0 / (4.0 * PI)],
        ),
        (
            "area",
            vec![
                ("size", 2.0.into()),
                ("shape", "disk".into()),
                ("normalize", false.into()),
            ],
            1.0,
            [1.0, 1.0 / PI, 1.0 / (PI * PI)],
        ),
    ] {
        desk.run("add_light", [("kind", kind.into()), ("power", 1.0.into())]);
        let state = now(&desk);
        let object = state.active.clone().unwrap();
        let node = state.scene.objects().get(&object).unwrap().node().unwrap().clone();
        let set = |command: &str, what: &str, id: &Name, name: &str, value: Value| {
            let all = [
                (what, Value::Text(id.clone())),
                ("param", name.into()),
                ("value", value),
            ];
            desk.run(command, all);
        };
        set("set_object_param", "object", &object, "scale", [scale; 3].into());
        for (name, value) in settings {
            set("set_node_param", "node", &node, name, value);
        }
        let measure = || Measure::of(&now(&desk).scene, &node, Some(&object), "power", time).unwrap();
        let many = |unit: &str| measure().units.iter().find(|u| u.0 == unit).unwrap().1;
        let [lm, cd, nits] = ["lm", "cd", "nits"].map(many);
        for (name, is, per) in [("cd", cd, expected[1]), ("nits", nits, expected[2])] {
            assert!((is / lm / per - 1.0).abs() < 1e-9, "{kind}: {is} {name} for {lm} lm");
        }
        // what the engine gives a white card 1 m ahead, in lux. It counts as candela does
        let (light, _) = light(&now(&desk), 0.0);
        let falls = match light.shape {
            Shines::Area { .. } => light.watts() / PI,
            _ => light.watts() / (4.0 * PI),
        };
        assert!((falls * 683.0 / cd - 1.0).abs() < 1e-9, "{kind}: {cd} cd, {falls}");
        let whole = many("lm");
        set("set_node_param", "node", &node, "color", red.into());
        assert!((many("lm") / whole - 0.2126).abs() < 1e-9, "red looks darker");
        set("set_node_param", "node", &node, "exposure", 3.0.into());
        assert!((many("lm") / whole - 0.2126).abs() < 1e-9, "stops are on top of it");
    }
    desk.close();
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
    let all = |l: Light| (l.shadow, l.seen, l.shares);
    assert_eq!(all(set(&[])), (true, false, [1.0; 3]), "as in Blender");
    let told = set(&[
        ("cast_shadow", false.into()),
        ("visible_camera", true.into()),
        ("diffuse", 0.5.into()),
        ("glossy", 0.0.into()),
        ("transmission", 2.0.into()),
    ]);
    assert_eq!(all(told), (false, true, [0.5, 0.0, 2.0]));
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

/// A scene has one sky, and a wall under a new one is about as white in any exposure.
#[test]
fn adding_a_sky_again_changes_the_one_there() {
    let desk = Desk::open(|| {});
    let setting = |id: &str| {
        let state = now(&desk);
        let all: Vec<Value> = state
            .scene
            .nodes_typed("sky")
            .filter_map(|n| state.scene.nodes().get(n)?.setting(id).cloned())
            .collect();
        assert_eq!(all.len(), 1, "one sky");
        all[0].clone()
    };
    desk.run("set_colors", [("exposure", 2.0.into())]);
    desk.run("add_sky", []);
    assert_eq!(setting("strength"), 0.005.into());
    let sky = now(&desk).active.clone();
    desk.run("select_none", []);
    desk.run("add_sky_picture", [("path", "day.hdr".into())]);
    assert_eq!(
        (setting("kind"), setting("image")),
        ("picture".into(), "day.hdr".into())
    );
    assert_eq!(setting("strength"), 0.25.into());
    assert!(now(&desk).active == sky && now(&desk).scene.objects().len() == 1);
    desk.close();
}

/// A flag goes between the light and what is picked with it, a bounce card to the side away from the light.
#[test]
fn a_card_stands_where_the_active_light_needs_it() {
    for kind in ["spot", "sun"] {
        let desk = Desk::open(|| {});
        desk.run("add_cube", [("location", [3.0, -2.0, 1.0].into())]);
        let cube = now(&desk).active.clone().unwrap();
        desk.run("add_light", [("kind", kind.into())]);
        let lamp = light(&now(&desk), 0.0).1;
        let middle = [3.0, -2.0, 1.5];
        let to_light = unit(minus(lamp.at, middle)).unwrap();
        desk.run("select", [("object", Value::Text(cube)), ("extend", true.into())]);
        for (card, between) in [("add_flag", true), ("add_bounce_card", false)] {
            desk.run(card, []);
            let state = now(&desk);
            let at = places(&state.scene, Time::first(&state.scene))
                .frame(state.active.as_ref().unwrap())
                .unwrap();
            let way = minus(at.at, middle);
            let far = dot(way, way).sqrt();
            let along = dot(way, to_light) / far;
            assert!(
                far > 0.9 && if between { along > 0.999 } else { along < -0.3 },
                "{kind} {card}: {along}"
            );
            desk.run("undo", []);
        }
        desk.close();
    }
}

/// One card after the other, each for what the light lights and not for the card before it.
#[test]
fn cards_in_a_row_stand_around_one_light() {
    let desk = Desk::open(|| {});
    desk.run("add_cube", [("location", [3.0, -2.0, 1.0].into())]);
    // the nearest of all is another one on the other side
    let lamp = |at: [f64; 3]| {
        let given = [("location", at.into()), ("aim", [3.0, -2.0, 1.0].into())];
        desk.run("add_light", given);
    };
    lamp([3.0, 0.5, 1.5]);
    for far in [2.5, 1.0] {
        let way = [-0.1, -0.6, 0.8];
        let at: [f64; 3] = std::array::from_fn(|k| [3.0, -2.0, 1.0][k] + way[k] * far);
        lamp(at);
        let before = now(&desk).scene.objects().len();
        for card in ["add_flag", "add_net", "add_diffusion", "add_bounce_card"] {
            desk.run(card, []);
            let state = now(&desk);
            let place = places(&state.scene, Time::first(&state.scene))
                .frame(state.active.as_ref().unwrap())
                .unwrap();
            let way = minus(place.at, [3.0, -2.0, 1.0]);
            let along = dot(way, unit(minus(at, [3.0, -2.0, 1.0])).unwrap());
            assert!(
                if card == "add_bounce_card" {
                    along < -0.3
                } else {
                    along > 0.4 * far && along < 0.95 * far
                },
                "{card} with the light at {far} m: {along}"
            );
        }
        (0..now(&desk).scene.objects().len() - before).for_each(|_| desk.run("undo", []));
        now(&desk);
    }
    desk.close();
}

/// Numbers by chance between -1 and 1, the same on every run.
fn chance(seed: &mut u64) -> [f64; 3] {
    std::array::from_fn(|_| {
        *seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
        (*seed >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    })
}

fn long(v: [f64; 3]) -> f64 {
    dot(v, v).sqrt()
}

/// A light placed by its shine is seen in the surface just where it was clicked, whatever way that faces and from wherever it is seen.
/// One that faces a spot stands straight out from it, and one placed by a shadow stands behind what throws it. All look at the place.
#[test]
fn a_light_placed_by_a_click_does_what_was_clicked() {
    let desk = Desk::open(|| {});
    desk.run("add_light", [("kind", "area".into())]);
    let mut seed = 7;
    for n in 0..40 {
        let at = chance(&mut seed).map(|x| x * 9.0);
        let out = unit(chance(&mut seed)).unwrap();
        let toward = unit(chance(&mut seed)).unwrap();
        let toward = if dot(out, toward) < 0.0 {
            toward.map(|x| -x)
        } else {
            toward
        };
        let caster: [f64; 3] = std::array::from_fn(|k| at[k] + out[k] * 0.5);
        let by = ["shine", "face", "shadow"][n % 3];
        desk.run(
            "aim_light",
            [
                ("at", at.into()),
                ("out", out.into()),
                ("toward", toward.into()),
                ("caster", caster.into()),
                ("by", by.into()),
            ],
        );
        let (_, place) = light(&now(&desk), 0.0);
        let to = unit(minus(place.at, at)).unwrap();
        let ahead = place.turn.map(|row| -row[2]);
        assert!(dot(to.map(|x| -x), ahead) > 1.0 - 1e-6, "{by} {n} looks past the place");
        match by {
            // the way to the eye, mirrored at the surface, meets the light
            "shine" => {
                let twice = 2.0 * dot(out, toward);
                let mirrored: [f64; 3] = std::array::from_fn(|k| out[k] * twice - toward[k]);
                assert!(dot(mirrored, to) > 1.0 - 1e-6, "{n}: its shine is elsewhere");
            }
            "face" => assert!(dot(to, out) > 1.0 - 1e-6, "{n}: not straight out"),
            _ => {
                assert!(
                    dot(to, out) > 1.0 - 1e-6,
                    "{n}: not in line with what throws the shadow"
                );
                assert!(long(minus(place.at, at)) > 0.5, "{n}: before what throws the shadow");
            }
        }
    }
    desk.close();
}

/// Only the distance changes with another distance: the light falling on the place, and how large the light looks from there, stay.
/// Others that are picked keep their places around it, and a sun can't throw a shadow from below the ground.
#[test]
fn a_light_taken_farther_looks_the_same_from_the_place() {
    let desk = Desk::open(|| {});
    desk.run("add_light", [("kind", "area".into())]);
    let aim = |distance: Value, times: Value, keep: bool| {
        desk.run(
            "aim_light",
            [
                ("at", [0.0; 3].into()),
                ("out", [0.0, 0.0, 1.0].into()),
                ("by", "face".into()),
                ("distance", distance),
                ("times", times),
                ("keep", keep.into()),
            ],
        );
    };
    aim(2.0.into(), Value::Null, true);
    let (near, _) = light(&now(&desk), 0.0);
    aim(Value::Null, 3.0.into(), true);
    let (far, place) = light(&now(&desk), 0.0);
    assert!((long(place.at) - 6.0).abs() < 1e-6);
    let falls = |light: &Light, away: f64| light.watts() / (away * away);
    assert!((falls(&far, 6.0) / falls(&near, 2.0) - 1.0).abs() < 1e-3);
    let (Shines::Area { size: a, .. }, Shines::Area { size: b, .. }) = (near.shape, far.shape) else {
        panic!("no area light");
    };
    assert!((b[0] / a[0] - 3.0).abs() < 1e-3);
    // switched off, only the place changes
    aim(Value::Null, 0.5.into(), false);
    assert_eq!(light(&now(&desk), 0.0).0.watts(), far.watts());

    let first = now(&desk).active.clone().unwrap();
    desk.run("add_point_light", [("location", [3.0, 0.0, 3.0].into())]);
    let second = now(&desk).active.clone().unwrap();
    let all = Value::List([Value::Text(second.clone()), Value::Text(first.clone())].into());
    desk.run("select", [("objects", all)]);
    let apart = |state: &State| {
        let mut places = places(&state.scene, Time { frame: 0.0, fps: 24.0 });
        let [a, b] = [&first, &second].map(|id| places.frame(id).unwrap().at);
        [long(a), long(b), long(minus(a, b))]
    };
    let was = apart(&now(&desk));
    desk.run(
        "aim_light",
        [
            ("at", [0.0; 3].into()),
            ("out", [1.0, 0.0, 0.0].into()),
            ("by", "face".into()),
        ],
    );
    let is = apart(&now(&desk));
    assert!(was.iter().zip(is).all(|(a, b)| (a - b).abs() < 1e-6), "{was:?} {is:?}");

    desk.run("add_sun_light", []);
    let sun = now(&desk).active.clone();
    desk.run(
        "aim_light",
        [
            ("at", [0.0; 3].into()),
            ("out", [0.0, 0.0, 1.0].into()),
            ("by", "shadow".into()),
            ("caster", [0.0, 0.0, -1.0].into()),
        ],
    );
    assert_eq!(now(&desk).active, sun);
    assert!(desk.messages().iter().any(|m| m.text.contains("below the ground")));
    desk.close();
}
