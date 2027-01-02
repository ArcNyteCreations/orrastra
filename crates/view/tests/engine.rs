// SPDX-License-Identifier: GPL-3.0-or-later
//! The picture engine shows what the view shows. Apart from the view's other tests, because a software driver takes long to make its programs:
//! beside them a slow machine got nothing done for a minute, which counts as a lost card.

mod stage;

use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use orrastra_core::{Camera, Desk};
use orrastra_gpu::Card;
use orrastra_render::{
    Form, Kind, Lamp, LampKind, Limits, Lobe, Look, Mixed, Pane, Projection, Quality, Strands, Subject, Tracer, View,
};
use orrastra_scene::{Material, Name, Object, Scene, Value, Wire};
use orrastra_view::{Parts, Shutter, Subjects, Tells};

use stage::{PLACES, crowd, made, scene, shape, wired};

/// A tracer of a test's own, with the programs of the first one: a software driver takes long to make them. The tests work side by side: one
/// alone keeps under half of the processor busy.
fn engine() -> Option<Tracer> {
    static ONE: LazyLock<Mutex<Tracer>> = LazyLock::new(|| Mutex::new(ready()));
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    Some(one.beside(Limits::default()).unwrap())
}

fn ready() -> Tracer {
    let mut tracer = Tracer::new(&Arc::new(Card::open(None).unwrap()), Limits::default()).unwrap();
    tracer.ready().unwrap();
    tracer
}

/// The picture engine shows the same things in the same places: triangles, lines, dots, copies of copies, and shapes that are drawn as a
/// mesh.
#[test]
fn the_picture_engine_shows_the_same() {
    let desk = Desk::open(|| {});
    let blade = r#"{"origin": [0.1, 0, 0], "direction": [0.2, 0.3, 1], "length": 0.7, "points": 4}"#;
    let ground = ("ground", "grid", r#"{"size": [6, 6, 0], "rows": 5, "columns": 5}"#);
    let turned = r#"{"random_turn": 180, "random_size": 0.5}"#;
    let blades = [("blade", "line", blade), ground, ("all", "instance_on_points", turned)];
    let blades = wired(&blades, &["ground.geometry all.points", "blade.geometry all.things"]);
    let points = [ground, ("all", "scatter", r#"{"count": 400}"#)];
    let points = wired(&points, &["ground.geometry all.geometry"]);
    let mut both = scene(shape("box_mesh", "{}"), &PLACES);
    both.set_node("bent", shape("field_simple_deform", r#"{"mode": "bend", "angle": 90}"#));
    both.set_node("bar", shape("field_box", r#"{"size": [2, 0.4, 0.4]}"#));
    both.add_wire(Wire::new("bar", "field", "bent", "field"));
    let mut bent = Object::new("bent", Some("bent"));
    bent.set("location", [1.5, -1.5, 1.5].into());
    both.set_object("bent", bent);
    // distances in tiles, and a smooth surface
    both.set_node("block", shape("field_box", r#"{"size": [1, 1, 1]}"#));
    both.set_node(
        "rounded",
        shape("field_filter", r#"{"filter": "round", "radius": 0.2, "cell": 0.05}"#),
    );
    both.add_wire(Wire::new("block", "field", "rounded", "field"));
    let mut rounded = Object::new("rounded", Some("rounded"));
    rounded.set("location", [1.5, 1.5, 1.5].into());
    both.set_object("rounded", rounded);
    both.set_node("smooth", shape("field_nurbs_surface", "{}"));
    let mut smooth = Object::new("smooth", Some("smooth"));
    smooth.set("location", [-1.5, -1.5, 1.5].into());
    both.set_object("smooth", smooth);
    let size = [240, 136];
    let mut engine = engine();
    let tracer = engine.get_or_insert_with(ready);
    for (name, scene, thin) in [
        ("faces", both, false),
        ("copies", crowd(), false),
        ("lines", blades, true),
        ("dots", points, true),
    ] {
        let parts = made(&desk, &scene, &Parts::default()).0;
        let subject = stage::subject(&desk, &parts, &scene, &desk.engine().results("view")).0;
        if name == "faces" {
            // smooth surfaces are too slow to turn a view of them, so a plain one leaves them to `Viewer`
            let plain = |hidden: &[&str]| (Arc::new(hidden.iter().map(|n| Name::from(*n)).collect()), Tells::Plain);
            let views = [plain(&["rounded"]), plain(&["rounded", "smooth"])]; // the rounded one has too many corners
            let none = Arc::default();
            let made = stage::next(&desk, &Subjects::default(), &parts, &scene, &none, &views);
            assert_eq!(views.map(|v| made.get(&v).is_some()), [false, true]);
        }
        let marched = |f: &Arc<Form>| !matches!(f.kind, Kind::Triangles(_) | Kind::Lines(_) | Kind::Dots(_));
        let marched = subject.forms.iter().filter(|f| marched(f)).count();
        let (forms, of_steps) = if name == "faces" { (4, 3) } else { (1, 0) };
        assert_eq!((subject.forms.len(), marched), (forms, of_steps), "{name}");
        for (distance, flat) in [(9.0, false), (1.0, false), (9.0, true)] {
            let camera = Camera {
                target: [0.0, 0.0, 0.3],
                distance,
                flat,
                ..Camera::FIRST
            };
            let (at, axes) = (camera.eye(), camera.axes());
            let mut view = View::plain(at, axes, camera.spread);
            if flat {
                let (half, before) = (camera.half(), camera.before());
                view.kind = Projection::Flat { half, before };
            }
            let one = Quality {
                samples: 1,
                bounces: 1,
                ..Default::default()
            };
            tracer.begin(&subject, false, &view, size, one, None).unwrap();
            while !tracer.is_finished() {
                tracer.work().unwrap();
            }
            let given = tracer.given().unwrap();
            let [w, h] = size.map(f64::from);
            // the part that is there, and how far along the camera's axis
            let hit = |x: f64, y: f64, wide: f64| {
                let [from, way] = camera.ray([x / h * 2.0 - w / h, 1.0 - y / h * 2.0]);
                let (far, part) = parts.hit(from, way, camera.wide(wide * 2.0 / h))?;
                let place = |k: usize| from[k] + way[k] * far - at[k];
                let depth = -(0..3).map(|k| place(k) * axes[2][k]).sum::<f64>();
                Some((parts.places[&part.object], depth))
            };
            let (mut all, mut met, mut same) = (0, 0, 0);
            for (i, given) in given.iter().enumerate() {
                let (x, y) = ((i as u32 % size[0]) as f64, (i as u32 / size[0]) as f64);
                let there = (given.thing != u32::MAX).then_some((given.thing, f64::from(given.depth)));
                if thin {
                    // a line is half as wide as a pixel is, each way, and the ray goes through any place of the pixel
                    let (is, may) = (
                        hit(x + 0.5, y + 0.5, 0.25).is_some(),
                        hit(x + 0.5, y + 0.5, 2.3).is_some(),
                    );
                    all += 1;
                    met += usize::from(there.is_some());
                    same += usize::from(if there.is_some() { may } else { !is });
                    continue;
                }
                // an edge may go through the pixel, so only places inside something count
                let ends =
                    [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)].map(|(a, b)| hit(x + a, y + b, 0.0));
                let part = |p: Option<(u32, f64)>| p.map(|p| p.0);
                if ends.iter().any(|end| part(*end) != part(ends[0])) {
                    continue;
                }
                let depths = ends.iter().flatten().map(|p| p.1);
                let (low, high) = depths.fold((f64::MAX, f64::MIN), |(l, h), d| (l.min(d), h.max(d)));
                // one thing in front of another part of itself
                if ends[0].is_some() && high - low > 0.1 {
                    continue;
                }
                all += 1;
                met += usize::from(ends[0].is_some());
                let near = |d: f64| low - 0.01 - (high - low) < d && d < high + 0.01 + (high - low);
                same += usize::from(part(there) == part(ends[0]) && there.is_none_or(|p| near(p.1)));
            }
            println!("{name}: {same} of {all} pixels at {distance} m, flat: {flat}, {met} on something");
            assert!(
                met > 100 && all - same <= all / 1000,
                "{name}, {distance} m, flat: {flat}"
            );
        }
    }
    assert_eq!(tracer.card().mistakes(), 0);
}

/// A million copies are a million things for the engine.
#[test]
fn the_picture_engine_takes_a_million_copies() {
    let desk = Desk::open(|| {});
    let ground = r#"{"size": [2000, 2000, 0], "rows": 1000, "columns": 1000}"#;
    let nodes = [
        ("ground", "grid", ground),
        ("box", "box_mesh", "{}"),
        ("all", "instance_on_points", "{}"),
    ];
    let scene = wired(&nodes, &["ground.geometry all.points", "box.geometry all.things"]);
    let parts = made(&desk, &scene, &Parts::default()).0;
    let subject = stage::subject(&desk, &parts, &scene, &desk.engine().results("view")).0;
    println!("{} things", subject.things.len());
    assert!(subject.things.len() >= 1_000_000);
    assert_eq!(subject.forms.len(), 1);
    let mut engine = engine();
    let tracer = engine.get_or_insert_with(ready);
    // straight down on a corner of it
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let view = View::plain([-990.0, 990.0, 20.0], axes, 1.0);
    let one = Quality {
        samples: 1,
        ..Default::default()
    };
    tracer.begin(&subject, false, &view, [64, 64], one, None).unwrap();
    while !tracer.is_finished() {
        tracer.work().unwrap();
    }
    let given = tracer.given().unwrap();
    let on = given.iter().filter(|g| g.thing == 0).count();
    println!("{on} of {} pixels on a box, {:?}", given.len(), tracer.memory());
    // boxes of a meter every two meters, seen from above and a little from the side
    assert!((given.len() / 5..given.len() * 3 / 4).contains(&on));
    assert_eq!(tracer.card().mistakes(), 0);
}

/// Whatever a picture does not show must not begin it anew, and a shape that nobody touched must not go to the card again.
#[test]
fn what_stays_the_same_is_the_same_for_the_engine() {
    let desk = Desk::open(|| {});
    let mut scene = scene(shape("box_mesh", "{}"), &PLACES);
    scene.set_node("bar", shape("field_box", r#"{"size": [2, 0.4, 0.4]}"#));
    scene.set_object("bar", Object::new("bar", Some("bar")));
    let everything = (Arc::default(), Tells::Lit);
    let bar = (Arc::new([Name::from("bar")].into()), Tells::Lit);
    let views = [everything.clone(), bar.clone()];
    let (parts, none) = (made(&desk, &scene, &Parts::default()).0, Arc::default());
    let first = stage::next(&desk, &Subjects::default(), &parts, &scene, &none, &views);
    let all = first.get(&everything).unwrap();
    assert_eq!(first.get(&bar).unwrap().things.len() + 1, all.things.len());

    let mut brighter = scene.clone();
    brighter.set_own_setting("exposure", 2.0.into());
    assert!(brighter.grade() != scene.grade());
    let parts = made(&desk, &brighter, &parts).0;
    let second = stage::next(&desk, &first, &parts, &brighter, &none, &views);
    assert!(Arc::ptr_eq(second.get(&everything).unwrap(), all));

    let mut moved = Object::new("bar", Some("bar"));
    moved.set("location", [0.0, 0.0, 3.0].into());
    brighter.set_object("bar", moved);
    let parts = made(&desk, &brighter, &parts).0;
    let third = stage::next(&desk, &second, &parts, &brighter, &none, &views);
    let now = third.get(&everything).unwrap();
    assert!(!Arc::ptr_eq(now, all), "it does not show the move");
    assert!(now.forms.iter().zip(&all.forms).all(|(a, b)| Arc::ptr_eq(a, b)));
    assert!(Arc::ptr_eq(third.get(&bar).unwrap(), first.get(&bar).unwrap()));

    // a light that is dragged shows in what follows light, and no plain view begins anew for it
    let plain = (Arc::default(), Tells::Plain);
    let views = [everything.clone(), plain.clone()];
    brighter.set_node("lamp", shape("light", "{}"));
    brighter.set_object("lamp", Object::new("lamp", Some("lamp")));
    let (mut parts, mut before) = (parts, third);
    let mut plains = vec![];
    for high in 1..4 {
        let mut lamp = Object::new("lamp", Some("lamp"));
        lamp.set("location", [0.0, 0.0, f64::from(high)].into());
        brighter.set_object("lamp", lamp);
        parts = made(&desk, &brighter, &parts).0;
        let next = stage::next(&desk, &before, &parts, &brighter, &none, &views);
        let lit = next.get(&everything).unwrap();
        assert!(before.get(&everything).is_none_or(|b| !Arc::ptr_eq(b, lit)));
        plains.push(next.get(&plain).unwrap().clone());
        before = next;
    }
    assert!(Arc::ptr_eq(&plains[1], &plains[2]), "a plain view has no lights");
    brighter.remove_object("lamp");
    let sun = |scene: &Scene| made(&desk, scene, &Parts::default()).0;
    let bare = stage::next(&desk, &before, &sun(&brighter), &brighter, &none, &views);
    assert_eq!(
        bare.get(&everything).unwrap().lamps.len(),
        1,
        "without a light there is one sun"
    );
}

/// Thousands of copies are one crowd in a plain view, with all that a view of light has as single things. It stays the same one while it is
/// moved as a whole or something beside it is, else each step of a drag would send all of it to the card.
#[test]
fn copies_are_a_crowd_that_stays() {
    let desk = Desk::open(|| {});
    let mut scene = crowd();
    scene.set_node(
        "ground",
        shape("grid", r#"{"size": [90, 90, 0], "rows": 60, "columns": 60}"#),
    );
    scene.set_node("bar", shape("field_box", "{}"));
    let (plain, lit) = ((Arc::default(), Tells::Plain), (Arc::default(), Tells::Lit));
    let views = [plain.clone(), lit.clone()];
    let (mut parts, mut made_before, mut all) = (Parts::default(), Subjects::default(), vec![]);
    for (bar, copies) in [(0.0, 0.0), (1.0, 0.0), (1.0, 2.0)] {
        for (name, high) in [("bar", bar), ("all", copies)] {
            let mut object = Object::new(name, Some(if name == "all" { "many" } else { name }));
            object.set("location", [0.0, 0.0, high].into());
            object.set("rotation", [0.0, 30.0, 0.0].into());
            scene.set_object(name, object);
        }
        parts = made(&desk, &scene, &parts).0;
        let next = stage::next(&desk, &made_before, &parts, &scene, &Arc::default(), &views);
        let [crowded, alone] = [&plain, &lit].map(|view| next.get(view).unwrap().clone());
        let ([crowd], [_]) = (&*crowded.crowds, &*crowded.things) else {
            panic!("{} crowds, {} things", crowded.crowds.len(), crowded.things.len())
        };
        let single: Vec<_> = alone.things.iter().filter(|t| t.id == crowd.id).collect();
        assert_eq!((single.len(), crowd.crowd.things.len()), (60 * 60 * 4, 60 * 60 * 4));
        assert!(alone.crowds.is_empty(), "light knows nothing of crowds yet");
        for (one, inside) in single.iter().zip(&crowd.crowd.things) {
            let form = &crowd.crowd.forms[inside.form as usize];
            assert!(Arc::ptr_eq(form, &alone.forms[one.form as usize]));
            let place = orrastra_render::trials::within(&crowd.place, &inside.place);
            let off = place.as_flattened().iter().zip(one.place.as_flattened());
            assert!(
                off.clone().all(|(a, b)| (a - b).abs() < 1e-9),
                "{place:?}, not {:?}",
                one.place
            );
        }
        all.push(crowd.clone());
        made_before = next;
    }
    assert!(all[0] == all[1] && Arc::ptr_eq(&all[1].crowd, &all[2].crowd));
    assert!(all[1].place != all[2].place);
}

/// Points that say how wide they are come as balls of that size, and the others as dots.
#[test]
fn points_with_a_radius_are_balls() {
    let desk = Desk::open(|| {});
    for is_wide in [false, true] {
        let radius = match is_wide {
            true => r#"{"name": "radius", "value": [0.05, 0, 0]}"#,
            false => r#"{"name": "radius", "value": [0, 0, 0]}"#,
        };
        let nodes = [
            ("box", "box_mesh", "{}"),
            ("points", "scatter", "{}"),
            ("wide", "attribute_create", radius),
        ];
        let wires = ["box.geometry points.geometry", "points.geometry wide.geometry"];
        let scene = wired(&nodes, &wires);
        let parts = made(&desk, &scene, &Parts::default()).0;
        let subject = stage::subject(&desk, &parts, &scene, &desk.engine().results("view")).0;
        let [form] = &subject.forms[..] else {
            panic!("{} forms", subject.forms.len())
        };
        assert_eq!(matches!(form.kind, Kind::Balls(_)), is_wide);
        // they lie on a box of a meter, and its sides are in millimeters
        let reach = form.high[0] - form.low[0];
        assert!((reach > 1050.0) == is_wide && reach < 1101.0, "{reach}");
    }
}

/// A curve that says how thick it is is a strand of that size, in the shape the render settings choose, and a copy of it as well. Set Curve
/// Radius says so, from the start to the tip.
#[test]
fn a_curve_with_a_radius_is_a_strand() {
    let desk = Desk::open(|| {});
    for (tip, shape) in [(0.0, Strands::Ribbons), (1.0, Strands::Round)] {
        let wide = format!(r#"{{"radius": 0.05, "tip": {tip}}}"#);
        let nodes = [
            ("line", "line", r#"{"direction": [0, 0, 1], "length": 1, "points": 5}"#),
            ("wide", "curve_radius", &*wide),
            ("ground", "grid", r#"{"size": [6, 6, 0], "rows": 2, "columns": 2}"#),
            ("all", "instance_on_points", "{}"),
        ];
        let wires = [
            "line.geometry wide.geometry",
            "ground.geometry all.points",
            "wide.geometry all.things",
        ];
        let mut scene = wired(&nodes, &wires);
        if shape == Strands::Ribbons {
            scene.set_render("curve_shape", "ribbons".into());
        }
        let parts = made(&desk, &scene, &Parts::default()).0;
        let subject = stage::subject(&desk, &parts, &scene, &desk.engine().results("view")).0;
        assert_eq!((subject.strands, subject.things.len()), (shape, 4));
        let [form] = &subject.forms[..] else {
            panic!("{} forms", subject.forms.len())
        };
        assert!(matches!(form.kind, Kind::Strands(_)));
        // in millimeters: round at the start, and at the tip too unless it is a point
        let long = form.high[2] - form.low[2];
        assert!((long - (1050.0 + 50.0 * tip as f32)).abs() < 1.0, "{long}");
        assert!((form.high[0] - form.low[0] - 100.0).abs() < 1.0);
    }
}

/// Two meters of it, 32 pixels wide and high.
fn light_from_above(tracer: &mut Tracer, subject: Subject) -> Vec<[f32; 3]> {
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut view = View::plain([0.0, 0.0, 3.0], axes, 0.5);
    view.kind = Projection::Flat { half: 1.0, before: 0.0 };
    let quality = Quality {
        samples: 16,
        bounces: 2,
        ..Default::default()
    };
    tracer.begin(&subject, false, &view, [32, 32], quality, None).unwrap();
    while !tracer.is_finished() {
        tracer.work().unwrap();
    }
    tracer.light().unwrap().pixels().to_vec()
}

/// Thousands of them are seen in a plain view as well, where thousands of other things are a crowd.
#[test]
fn thousands_of_strands_are_seen() {
    let desk = Desk::open(|| {});
    let nodes = [
        ("line", "line", r#"{"direction": [0, 0, 1], "length": 1, "points": 2}"#),
        ("wide", "curve_radius", r#"{"radius": 0.05}"#),
        ("ground", "grid", r#"{"size": [7, 7, 0], "rows": 70, "columns": 70}"#),
        ("all", "instance_on_points", "{}"),
    ];
    let wires = [
        "line.geometry wide.geometry",
        "ground.geometry all.points",
        "wide.geometry all.things",
    ];
    let scene = wired(&nodes, &wires);
    let plain = (Arc::default(), Tells::Plain);
    let parts = made(&desk, &scene, &Parts::default()).0;
    let all = stage::next(
        &desk,
        &Subjects::default(),
        &parts,
        &scene,
        &Arc::default(),
        std::slice::from_ref(&plain),
    );
    let subject = all.get(&plain).unwrap();
    assert_eq!(subject.things.len(), 70 * 70);
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut view = View::plain([0.0, 0.0, 3.0], axes, 0.5);
    view.kind = Projection::Flat { half: 3.0, before: 0.0 };
    let mut engine = engine();
    let tracer = engine.get_or_insert_with(ready);
    let mut pane = Pane::new(tracer.card(), [160, 160]).unwrap();
    tracer.see(&mut pane, subject, &view, None).unwrap();
    let seen = tracer.seen(&pane).unwrap();
    let many = 100 * seen.iter().filter(|s| s.id != u32::MAX).count() / seen.len();
    // round ones of this size a tenth of a meter apart cover 76 of 100
    assert!((70..85).contains(&many), "{many} of 100");
}

/// What the points of a strand say, such as their color, goes from one to the next along it.
#[test]
fn a_strand_says_what_its_points_say() {
    let desk = Desk::open(|| {});
    let color = |of: &str, rgb: &str| format!(r#"{{"name": "Cd", "type": "vector", "group": "{of}", "value": {rgb}}}"#);
    let (red, blue) = (color("", "[0.8, 0, 0]"), color("1", "[0, 0, 0.8]"));
    let nodes = [
        (
            "line",
            "line",
            r#"{"origin": [-1, 0, 0], "direction": [1, 0, 0], "length": 2, "points": 2}"#,
        ),
        ("wide", "curve_radius", r#"{"radius": 0.3}"#),
        ("red", "attribute_create", &*red),
        ("blue", "attribute_create", &*blue),
        ("said", "value_attribute", "{}"),
        ("look", "look_surface", "{}"),
        ("all", "look_output", "{}"),
    ];
    let wires = [
        "line.geometry wide.geometry",
        "wide.geometry red.geometry",
        "red.geometry blue.geometry",
        "blue.geometry all.geometry",
        "said.colour look.colour",
        "look.shader all.shader",
    ];
    let scene = wired(&nodes, &wires);
    let parts = made(&desk, &scene, &Parts::default()).0;
    let (mut subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
    assert_eq!(wrong, Vec::<String>::new());
    (subject.sky, subject.lamps) = ([1.0; 3], vec![]);
    let mut engine = engine();
    let light = light_from_above(engine.get_or_insert_with(ready), subject);
    for x in [4, 12, 20, 28] {
        let [r, g, b] = light[16 * 32 + x];
        // what is white of it is the sky in its skin
        let share = (b - g) / (r + b - 2.0 * g);
        // the curve through two points is slower at its ends, as Blender's is
        let (t, along) = (share, (x as f32 + 0.5) / 32.0);
        let at = ((1.5 - t) * t + 0.5) * t;
        assert!((at - along).abs() < 0.02, "{share} at {along}");
    }
}

/// A material knows where along a strand a place is, how long the strand is and how thick. And what is typed into the hair node is what Blender
/// makes of the same numbers.
#[test]
fn hair_says_what_it_is() {
    let desk = Desk::open(|| {});
    let nodes = [
        (
            "line",
            "line",
            r#"{"origin": [-1, 0, 0], "direction": [1, 0, 0], "length": 2, "points": 2}"#,
        ),
        ("wide", "curve_radius", r#"{"radius": 0.3}"#),
        ("info", "look_strand", "{}"),
        ("three", "value_combine", "{}"),
        ("look", "look_lobe", r#"{"kind": "glow"}"#),
        ("all", "look_output", "{}"),
    ];
    let wires = [
        "line.geometry wide.geometry",
        "wide.geometry all.geometry",
        "info.intercept three.x",
        "info.length three.y",
        "info.thickness three.z",
        "three.value look.colour",
        "look.shader all.shader",
    ];
    let subject = |nodes: &[(&str, &str, &str)], wires: &[&str]| {
        let scene = wired(nodes, wires);
        let parts = made(&desk, &scene, &Parts::default()).0;
        let (subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
        assert_eq!(wrong, Vec::<String>::new());
        subject
    };
    let mut engine = engine();
    let light = light_from_above(engine.get_or_insert_with(ready), subject(&nodes, &wires));
    for x in [4, 12, 20, 28] {
        let [t, long, thick] = light[16 * 32 + x].map(f64::from);
        let (at, along) = (((1.5 - t) * t + 0.5) * t, (x as f64 + 0.5) / 32.0);
        assert!((at - along).abs() < 0.02, "{t} at {along}");
        assert!(
            (long - 2.0).abs() < 0.01 && (thick - 0.6).abs() < 0.01,
            "{long}, {thick}"
        );
    }

    let hair = r#"{"model": "chiang", "coloring": "melanin", "melanin": 0.5, "melanin_redness": 0.3, "tint": [0.5, 0.25, 0.1],
        "radial_roughness": 0.4}"#;
    let nodes = [nodes[0], nodes[1], ("look", "look_hair", hair), nodes[5]];
    let wires = ["line.geometry wide.geometry", wires[1], wires[6]];
    let subject = subject(&nodes, &wires);
    let Some(Mixed { of, .. }) = subject.materials.iter().find_map(|m| match m.lobe {
        Lobe::All => m.mixture.as_ref()?.parts.first().cloned(),
        _ => Some(Mixed {
            much: 1.0.into(),
            of: m.clone(),
        }),
    }) else {
        panic!("no hair")
    };
    let Look::Principled(look) = of.look else { panic!() };
    // what its pigment takes and what the tint does, by Cycles' own formulas
    for (is, should) in look.base_color.iter().zip([0.331386, 0.618674, 1.362675]) {
        assert!((is - should).abs() < 1e-4, "{:?}", look.base_color);
    }
    assert_eq!((of.lobe, look.coat_roughness), (Lobe::HairChiang, 0.4));
}

/// A simulation knows whole frames only. For motion blur its points go by the speed they have, so it doesn't matter when others come or go.
#[test]
fn points_of_a_simulation_go_by_their_speed() {
    let desk = Desk::open(|| {});
    let way = r#"{"start": [0, 0, 0], "end": [20, 0, 0], "start_frame": -120, "seconds": 10, "ease": "steady"}"#;
    let nodes = [
        ("grid", "grid", r#"{"rows": 3, "columns": 3}"#),
        ("move", "geometry_move", way),
        ("sim", "sim_begin", "{}"),
        ("all", "sim_end", "{}"),
    ];
    let wires = [
        "grid.geometry move.geometry",
        "move.geometry sim.geometry",
        "sim.geometry all.geometry",
        "sim.zone all.zone",
    ];
    let mut scene = wired(&nodes, &wires);
    for (id, value) in [
        ("motion_blur", true.into()),
        ("shutter", 0.5.into()),
        ("shape_steps", 8.into()),
    ] {
        scene.set_render(id, value);
    }
    let parts = made(&desk, &scene, &Parts::default()).0;
    let shutter = Shutter::of(&scene, None).unwrap().unwrap();
    let mut changing = parts.changing(&scene, &shutter);
    let names = changing.clone();
    assert_eq!(names.len(), 1, "its shape is another one at other frames");
    let carried = Arc::new(parts.carried(&scene, &mut changing));
    assert!(changing.is_empty() && carried.still.is_empty() && !carried.is_empty());
    let results = desk.engine().results("view");
    let mut subject = stage::subject(&desk, &parts, &scene, &results).0;
    let moments = shutter.moments(results.time.frame);
    let open = shutter.open.map(|frames| frames / results.time.fps);
    let all: Vec<_> = (0..moments.len())
        .map(|i| {
            let (carried, then, many) = (carried.clone(), results.clone(), moments.len());
            let then = stage::in_a_job(&desk, move |bench| carried.at(&then, [i, many], open, bench));
            let then = Arc::new(then);
            let parts = stage::meshed(&desk, true, |surfaces| {
                stage::of(&desk, &scene, then.version, then.time, &then, surfaces, &parts)
            });
            let subject = stage::subject(&desk, &parts, &scene, &then).0;
            (parts, subject)
        })
        .collect();
    parts.put_shapes(&mut subject, &names, &all);
    assert_eq!((subject.things.len(), subject.moves.whiles.len()), (8, 8));
    let middle = |thing: &orrastra_render::Thing| {
        let form = &subject.forms[thing.form as usize];
        let at = |k: usize| f64::from(form.low[k] + form.high[k]) / 2.0;
        thing.place[0][3] + (0..3).map(|k| thing.place[0][k] * at(k)).sum::<f64>()
    };
    let here = middle(&subject.things[0]);
    for (i, (thing, (number, [from, to]))) in subject.things.iter().zip(&subject.moves.whiles).enumerate() {
        assert_eq!(
            (*number as usize, *from, *to),
            (i, i as f32 / 8.0, (i + 1) as f32 / 8.0)
        );
        // 2 m a second, and half a frame of 24 is open
        let gone = 2.0 * 0.5 / 24.0 * i as f64 / 8.0;
        assert!(
            (middle(thing) - here - gone).abs() < 1e-5,
            "{i}: {} {gone}",
            middle(thing) - here
        );
    }
}

/// A material moves the surface for real only when it says so. What does not move keeps its bumps.
#[test]
fn a_material_moves_faces() {
    use orrastra_scene::DISPLACEMENT;
    let desk = Desk::open(|| {});
    let settings = r#"{"middle": 0, "scale": 0.25, "height": 1}"#;
    let mut scene = wired(&[("by", "look_displace", settings), ("box", "box_mesh", "{}")], &[]);
    for (method, wide) in [("bump", 1000.0), ("displacement", 1500.0), ("both", 1500.0)] {
        let mut material = Material::usual().clone();
        material.feed(DISPLACEMENT, Some(("by", "move")));
        material.set("displacement_method", method.into());
        scene.set_material("m1", Some(material));
        let (id, object) = scene.objects().iter().next().unwrap();
        let (id, mut object) = (id.clone(), Object::clone(object));
        object.set("material", "m1".into());
        scene.set_object(&id, object);
        let parts = made(&desk, &scene, &Parts::default()).0;
        let (subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
        assert!(wrong.is_empty(), "{wrong:?}");
        let form = &subject.forms[0];
        let reach = form.high[0] - form.low[0];
        assert!((reach - wide).abs() < 0.5, "{method}: {reach}");
    }
}

/// What feeds the normal of a material itself does what the same wire into a Principled BSDF does, also with bumps on top.
#[test]
fn a_material_faces_as_a_node_says() {
    use orrastra_scene::{DISPLACEMENT, NORMAL, SURFACE};
    let desk = Desk::open(|| {});
    let nodes = [
        ("high", "value_noise", r#"{"scale": 3}"#),
        ("bump", "look_bump", r#"{"distance": 0.1}"#),
        ("by", "look_displace", "{}"),
        ("surface", "look_surface", "{}"),
        ("box", "box_mesh", "{}"),
    ];
    let wires = [
        "high.value bump.height",
        "bump.normal surface.normal",
        "high.value by.height",
    ];
    let mut scene = wired(&nodes, &wires);
    let mut looks = |feeds: &[(&str, &str, &str)]| {
        let mut material = Material::usual().clone();
        // the node has no light of its own said in this way
        material.set("principled.emission_color", [0.0; 3].into());
        material.set("principled.emission_strength", 1.0.into());
        for (to, node, out) in feeds {
            material.feed(to, Some((node, out)));
        }
        scene.set_material("m1", Some(material));
        let (id, object) = scene.objects().iter().next().unwrap();
        let (id, mut object) = (id.clone(), Object::clone(object));
        object.set("material", "m1".into());
        scene.set_object(&id, object);
        let parts = made(&desk, &scene, &Parts::default()).0;
        let (subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
        assert!(wrong.is_empty(), "{wrong:?}");
        subject.materials[subject.things[0].material as usize].clone()
    };
    let (alone, by_surface) = ((NORMAL, "bump", "normal"), (SURFACE, "surface", "shader"));
    let bumps = (DISPLACEMENT, "by", "move");
    let plain = looks(&[]);
    assert_ne!(looks(&[alone]), plain);
    assert_eq!(looks(&[alone]), looks(&[by_surface]));
    assert_eq!(looks(&[alone, bumps]), looks(&[by_surface, bumps]));
    assert_ne!(looks(&[alone, bumps]), looks(&[alone]));
}

/// The same material moves our own shapes, with no mesh: they stay steps, and what it says is made of them as before.
#[test]
fn a_material_moves_our_own_shapes() {
    use orrastra_scene::DISPLACEMENT;
    let desk = Desk::open(|| {});
    let settings = r#"{"middle": 0, "scale": 0.25, "height": 1}"#;
    let mut scene = wired(&[("by", "look_displace", settings), ("box", "field_box", "{}")], &[]);
    let mut wide = vec![];
    for method in ["bump", "displacement", "both"] {
        let mut material = Material::usual().clone();
        material.feed(DISPLACEMENT, Some(("by", "move")));
        material.set("displacement_method", method.into());
        scene.set_material("m1", Some(material));
        let (id, object) = scene.objects().iter().next().unwrap();
        let (id, mut object) = (id.clone(), Object::clone(object));
        object.set("material", "m1".into());
        scene.set_object(&id, object);
        let parts = made(&desk, &scene, &Parts::default()).0;
        let (subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
        assert!(wrong.is_empty(), "{wrong:?}");
        let [form] = &subject.forms[..] else { panic!("one form") };
        let orrastra_render::Kind::Recipe(written) = &form.kind else {
            panic!("steps")
        };
        wide.push(f64::from(written.high[0] - written.low[0]) * written.unit);
    }
    // with a little room around it: where it lies exactly `moved/shapes.rs` tests
    assert!(wide[0] < 1.01 && wide[1] > 1.5 && wide[1] < 1.9, "{wide:?}");
    assert_eq!(wide[1], wide[2]);
}

/// Faces can say what they are made of, by the name of a material of the scene or by stuff. What the object is given wins.
#[test]
fn faces_say_what_they_are_made_of() {
    let desk = Desk::open(|| {});
    let says = |text: &str, group: &str| {
        format!(r#"{{"name": "material", "element": "prim", "type": "string", "text": "{text}", "group": "{group}"}}"#)
    };
    let (all, some) = (says("steel", ""), says("Paint", "0"));
    let nodes = [
        ("ground", "grid", r#"{"size": [2, 1, 0], "rows": 2, "columns": 3}"#),
        ("all", "attribute_create", &*all),
        ("some", "attribute_create", &*some),
    ];
    let mut scene = wired(&nodes, &["ground.geometry all.geometry", "all.geometry some.geometry"]);
    let mut paint = Material::usual().clone();
    paint.set("label", "Paint".into());
    scene.set_material("m1", Some(paint));
    assert!(scene.unused_materials().is_empty(), "the node names it");
    for given in [false, true] {
        if given {
            let (id, object) = scene.objects().iter().next().unwrap();
            let (id, mut object) = (id.clone(), Object::clone(object));
            object.set("material", "m1".into());
            scene.set_object(&id, object);
        }
        let parts = made(&desk, &scene, &Parts::default()).0;
        let subject = stage::subject(&desk, &parts, &scene, &desk.engine().results("view")).0;
        // along the ground, in millimeters
        let reach = |t: &orrastra_render::Thing| {
            let form = &subject.forms[t.form as usize];
            (form.low[0].round() as i32, form.high[0].round() as i32, t.material)
        };
        let all: Vec<_> = subject.things.iter().map(reach).collect();
        match given {
            false => assert_eq!(all, [(-1000, 0, 0), (0, 1000, 1)]),
            true => assert_eq!(all, [(-1000, 1000, 0)]),
        }
        assert_eq!(subject.materials.len(), all.len());
    }
}

/// A Material Output gives a part of a geometry the look of what is wired into it, with no material in the scene. Another look makes no new
/// geometry, and what has none says so.
#[test]
fn a_material_output_gives_faces_their_look() {
    let desk = Desk::open(|| {});
    let nodes = [
        ("ground", "grid", r#"{"size": [2, 1, 0], "rows": 2, "columns": 3}"#),
        ("red", "look_surface", r#"{"colour": [1, 0, 0]}"#),
        ("blue", "look_surface", r#"{"colour": [0, 0, 1]}"#),
        (
            "first",
            "attribute_create",
            r#"{"name": "first", "element": "prim", "group": "0", "value": [1, 1, 1]}"#,
        ),
        ("is", "value_attribute", r#"{"name": "first"}"#),
        ("all", "look_output", "{}"),
        ("some", "look_output", "{}"),
    ];
    let wires = [
        "ground.geometry first.geometry",
        "first.geometry all.geometry",
        "red.shader all.shader",
        "all.geometry some.geometry",
        "blue.shader some.shader",
        "is.number some.where",
    ];
    let mut scene = wired(&nodes, &wires);
    let looks = |scene: &Scene| {
        let parts = made(&desk, scene, &Parts::default()).0;
        let (subject, wrong, _) = stage::with_looks(&desk, scene, &parts);
        let color = |m: u32| match subject.materials[m as usize].look {
            orrastra_render::Look::Principled(look) => look.base_color,
            _ => panic!(),
        };
        let all: Vec<_> = subject.things.iter().map(|t| color(t.material)).collect();
        let shown = desk.engine().results("view");
        let (_, shape) = shown.all.iter().find(|(want, _)| *want.node == *"some").unwrap();
        (all, format!("{wrong:?}"), shape.data.clone().unwrap())
    };
    let (all, _, before) = looks(&scene);
    assert_eq!(all, [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]);
    scene.set_node("blue", shape("look_surface", r#"{"colour": [0, 1, 0]}"#));
    let (all, _, now) = looks(&scene);
    assert_eq!(all[0], [0.0, 1.0, 0.0]);
    assert!(Arc::ptr_eq(&before, &now));
    // our own shapes have one too
    scene.set_node("ball", shape("field_sphere", "{}"));
    scene.set_node("round", shape("field_look", "{}"));
    scene.add_wire(Wire::new("ball", "field", "round", "field"));
    scene.add_wire(Wire::new("red", "shader", "round", "shader"));
    scene.set_object("round", Object::new("round", Some("round")));
    assert!(looks(&scene).0.contains(&[1.0, 0.0, 0.0]));
    assert_eq!(looks(&scene).0.len(), 3);
    scene.remove_object("round");
    scene.unplug("some", "shader");
    let (all, wrong, _) = looks(&scene);
    assert_eq!(all[1], [1.0, 0.0, 0.0]);
    assert!(wrong.contains("nothing is wired into its shader"), "{wrong}");
}

/// An Energy Surface on one of our own shapes gives its light and lets what is behind it through, at each of its walls. Its lens moves what
/// is seen through it, and nothing beside it.
#[test]
fn an_energy_surface_shines_and_bends_what_is_behind() {
    let desk = Desk::open(|| {});
    let mut engine = engine();
    let tracer = engine.get_or_insert_with(ready);
    let mut seen = |settings: &str| {
        let even = r#"{"pattern": "even", "rim": 0, "colour2": [0.2, 0.4, 0.8]"#;
        let nodes = [
            ("ball", "field_sphere", r#"{"radius": 0.5}"#),
            ("light", "energy_surface", &*format!("{even}, {settings}}}")),
            ("half", "box_mesh", r#"{"size": [1, 4, 0.1]}"#),
            (
                "bright",
                "energy_surface",
                &*format!("{even}, \"brightness\": 2, \"opacity\": 1}}"),
            ),
            ("behind", "look_output", "{}"),
        ];
        let wires = ["half.geometry behind.geometry", "bright.shader behind.shader"];
        let mut scene = wired(&nodes, &wires);
        let mut look = Material::usual().clone();
        look.feed("surface", Some(("light", "shader")));
        scene.set_material("light", Some(look));
        for (id, node, at) in [("ball", "ball", [0.0; 3]), ("all", "behind", [0.6, 0.0, -2.0])] {
            let mut object = Object::new(id, Some(node));
            object.set("location", at.into());
            if id == "ball" {
                object.set("material", "light".into());
            }
            scene.set_object(id, object);
        }
        let parts = made(&desk, &scene, &Parts::default()).0;
        let (mut subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
        assert_eq!(wrong, Vec::<String>::new());
        subject.sky = [0.1; 3];
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let view = View::plain([0.0, 0.0, 3.0], axes, 0.5);
        let quality = Quality {
            samples: 4,
            bounces: 8,
            ..Default::default()
        };
        tracer.begin(&subject, false, &view, [33, 33], quality, None).unwrap();
        while !tracer.is_finished() {
            tracer.work().unwrap();
        }
        tracer.light().unwrap().pixels().to_vec()
    };
    let plain = seen(r#""brightness": 0"#);
    let lit = seen(r#""brightness": 0.5, "opacity": 0.25"#);
    let (left, middle_row) = (14, 16 * 33);
    for (k, glow) in [0.1f32, 0.2, 0.4].into_iter().enumerate() {
        let (before, now) = (plain[middle_row + left][k], lit[middle_row + left][k]);
        assert!((before - 0.1).abs() < 1e-3, "clear as air: {before}");
        let expects = glow + 0.75 * (glow + 0.75 * before);
        assert!((now - expects).abs() < 2e-3, "{now}, by hand {expects}");
    }
    let bent = seen(r#""brightness": 0, "lens": 30"#);
    let moved: Vec<usize> = (0..33 * 33)
        .filter(|i| (bent[*i][2] - plain[*i][2]).abs() > 0.05)
        .collect();
    let far = |i: &usize| ((i % 33) as f64 - 16.0).hypot((i / 33) as f64 - 16.0);
    println!("{} moved, {:?}", moved.len(), moved.iter().map(far).reduce(f64::max));
    assert!(moved.len() > 10 && moved.iter().all(|i| far(i) < 13.0));
}

/// Lights of each type over a wide floor, held to what their numbers say. They stand in turned and sized parents, as lights do.
#[test]
fn lights_of_a_scene_light_as_their_numbers_say() {
    use std::f64::consts::PI;
    let desk = Desk::open(|| {});
    let with = |lights: &[(&str, &str, &str)]| {
        let mut scene = scene(
            shape("box_mesh", r#"{"size": [60, 60, 0.2]}"#),
            &[r#"{"location": [0, 0, -0.1]}"#],
        );
        for (id, settings, place) in lights {
            scene.set_node(id, shape("light", settings));
            let mut object = Object::new(id, Some(id));
            let Value::Map(place) = Value::read(place).unwrap() else {
                panic!()
            };
            place.iter().for_each(|(name, value)| object.set(name, value.clone()));
            scene.set_object(id, object);
        }
        scene
    };
    let mut engine = engine();
    let tracer = engine.get_or_insert_with(ready);
    let mut seen = |scene: &Scene| {
        let parts = made(&desk, scene, &Parts::default()).0;
        let mut subject = stage::subject(&desk, &parts, scene, &desk.engine().results("view")).0;
        // on something dull and half white it can be worked out by hand
        subject.materials.fill(orrastra_render::Material::plain([0.5; 3]));
        subject.sky = [0.0; 3];
        // straight down at the middle, from so far that a light in between is beside the picture
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let view = View::plain([0.0, 0.0, 1.0], axes, 0.02);
        let quality = Quality {
            samples: 256,
            bounces: 1,
            ..Default::default()
        };
        tracer.begin(&subject, false, &view, [8, 8], quality, None).unwrap();
        while !tracer.is_finished() {
            tracer.work().unwrap();
        }
        let light = tracer.light().unwrap();
        let all = light.pixels();
        // in watts for each square meter
        let falls = |k: usize| all.iter().map(|p| f64::from(p[k])).sum::<f64>() / all.len() as f64 / 0.5 * PI;
        [falls(0), falls(1), falls(2)]
    };
    assert!(seen(&with(&[]))[0] > 1.0, "a scene without lights stands in the sun");
    // at 2 m above, in watts for each square meter of the floor right below
    let round = 4.0 * PI * 4.0;
    for (name, settings, place, falls) in [
        (
            "point",
            r#"{"kind": "point", "power": 50, "radius": 0.05}"#,
            r#"{"location": [0, 0, 2]}"#,
            50.0 / round,
        ),
        (
            "spot",
            r#"{"kind": "spot", "power": 50, "exposure": 1, "radius": 0.05}"#,
            r#"{"location": [0, 0, 2], "scale": [3, 3, 3]}"#,
            100.0 / round,
        ),
        (
            "a spot that looks away",
            r#"{"kind": "spot", "power": 50, "radius": 0.05}"#,
            r#"{"location": [0, 0, 2], "rotation": [90, 0, 0]}"#,
            0.0,
        ),
        (
            "area",
            r#"{"kind": "area", "power": 20, "size": 0.1}"#,
            r#"{"location": [0, 0, 2], "scale": [-1, 2, 1]}"#,
            20.0 / PI / 4.0,
        ),
        (
            "sun",
            r#"{"kind": "sun", "strength": 2}"#,
            r#"{"location": [5, 5, -3], "rotation": [60, 0, 20]}"#,
            1.0,
        ),
    ] {
        let lit = seen(&with(&[(name, settings, place)]));
        let got = lit[1];
        println!("{name}: {got:.4}, by hand {falls:.4}");
        assert!(
            (got - falls).abs() < 0.04 * falls.max(0.2),
            "{name}: {got}, by hand {falls}"
        );
    }
    let red = seen(&with(&[("red", r#"{"kind": "sun", "color": [1, 0, 0]}"#, "{}")]));
    assert!((red[0] - 3.0).abs() < 0.1 && red[1] == 0.0, "{red:?}");
    // one that is hidden gives no light, and the sun of scenes without lights stays away
    assert_eq!(
        seen(&with(&[("sun", r#"{"kind": "sun"}"#, r#"{"viewport": false}"#)])),
        [0.0; 3]
    );
    // what is chosen for bright patterns gets there
    for chosen in [false, true] {
        let mut scene = with(&[("lamp", &format!(r#"{{"caustics": {chosen}}}"#), "{}")]);
        let all: Vec<_> = scene
            .objects()
            .iter()
            .map(|(id, o)| (id.clone(), Object::clone(o)))
            .collect();
        for (id, mut object) in all {
            object.set("caustics", chosen.into());
            scene.set_object(&id, object);
        }
        let parts = made(&desk, &scene, &Parts::default()).0;
        let subject = stage::subject(&desk, &parts, &scene, &desk.engine().results("view")).0;
        assert_eq!([subject.lamps[0].throws, subject.objects[0].throws], [chosen; 2]);
    }
    assert_eq!(tracer.card().mistakes(), 0);
}

/// A sky lights in place of the program's sun and even gray, turned as its object is, and one whose picture is gone is gray and says so.
#[test]
fn a_sky_is_what_is_around_a_scene() {
    let desk = Desk::open(|| {});
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("round.hdr");
    // four dots that go once round: the third begins at +X and goes to the right of it
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 4\n".to_vec();
    [0_u8, 0, 128, 0].iter().for_each(|x| bytes.extend([*x, *x, *x, 133]));
    std::fs::write(&file, bytes).unwrap();
    let sky = |settings: &str, turned: f64, hidden: bool| {
        let mut scene = Scene::new();
        scene.set_node("sky", shape("sky", settings));
        let mut object = Object::new("The day", Some("sky"));
        object.set("rotation", [0.0, 0.0, turned].into());
        object.set("scale", [2.0, 1.0, 3.0].into());
        scene.set_object("sky", object);
        let parts = made(&desk, &scene, &Parts::default()).0;
        if hidden {
            let views = [(Arc::new([Name::from("sky")].into_iter().collect()), Tells::Lit)];
            let (_, _, results) = stage::with_looks(&desk, &scene, &parts);
            let made = stage::next(&desk, &Subjects::default(), &parts, &scene, &results, &views);
            let subject = made.get(&views[0]).unwrap();
            return (
                (subject.sky, subject.lamps.clone(), subject.light_pictures.clone()),
                vec![],
            );
        }
        let (subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
        ((subject.sky, subject.lamps, subject.light_pictures), wrong)
    };
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
    let sun = |lamps: &[Lamp]| {
        let of = |lamp: &Lamp| match lamp.kind {
            LampKind::Sun { to, .. } => Some(to),
            _ => None,
        };
        lamps.iter().find_map(of)
    };
    // straight east, and north once the sky is turned to the left
    let low = r#"{"sun_elevation": 0.5, "sun_rotation": 90, "altitude": 5000}"#;
    for (turned, to) in [(0.0, [1.0, 0.0]), (90.0, [0.0, 1.0])] {
        let ((even, lamps, skies), wrong) = sky(low, turned, false);
        assert!(wrong.is_empty(), "{wrong:?}");
        assert_eq!((even, lamps.len(), skies.len()), ([0.0; 3], 2, 1));
        let (sin, cos) = 0.5_f64.to_radians().sin_cos();
        assert!(near(sun(&lamps).unwrap(), [to[0] * cos, to[1] * cos, sin]), "{lamps:?}");
        // the brightest of the sky is there too
        let LampKind::Sky { axes, .. } = lamps.iter().find(|l| sun(&[**l]).is_none()).unwrap().kind else {
            panic!()
        };
        let light = |way: [f64; 3]| {
            let own = axes.map(|a| (0..3).map(|k| a[k] * way[k]).sum());
            skies[0].at(own).iter().sum::<f32>()
        };
        let (to_it, away) = (light([to[0], to[1], 0.05]), light([-to[0], -to[1], 0.05]));
        assert!(to_it > 1.5 * away, "{to_it} {away}, {axes:?}");
    }
    let ((even, lamps, _), _) = sky(low, 0.0, true);
    assert!(even == [0.0; 3] && lamps.is_empty(), "who hides the sky wants it dark");

    let path = file.to_string_lossy().replace('\\', "/");
    let of_file = format!(r#"{{"kind": "picture", "image": "{path}", "strength": 2, "background": "color"}}"#);
    let ((_, lamps, skies), wrong) = sky(&of_file, 0.0, false);
    assert!(wrong.is_empty(), "{wrong:?}");
    let seen: Vec<_> = lamps.iter().map(|l| (l.seen, l.shares)).collect();
    assert_eq!(
        seen,
        [(false, [1.0; 3]), (true, [0.0; 3])],
        "the color is only looked at"
    );
    let right = skies[0].at([0.5_f64.sqrt(), -(0.5_f64.sqrt()), 0.0]);
    assert!((right[0] * lamps[0].light[0] - 32.0).abs() < 0.3, "{right:?}");

    let ((even, lamps, _), _) = sky(r#"{"kind": "color", "color": [1, 0.5, 0], "exposure": 1}"#, 0.0, false);
    assert_eq!((even, lamps.len()), ([2.0, 1.0, 0.0], 0));

    std::fs::remove_file(&file).unwrap();
    let gone = of_file.replace("round", "gone");
    let ((even, lamps, _), wrong) = sky(&gone, 0.0, false);
    assert_eq!((even, lamps.len()), ([0.25; 3], 0));
    assert!(
        wrong.len() == 1 && wrong[0].contains("The day is gray") && wrong[0].contains("gone.hdr"),
        "{wrong:?}"
    );
}

/// Smoke is where the lines of its box are, as large as its settings and its object say, and hidden smoke is not there.
#[test]
fn smoke_stands_where_its_object_does() {
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    let settings = r#"{"shape": "box", "size": [1, 2, 4], "cells": 32, "density": 3, "color": [1, 0.5, 0]}"#;
    scene.set_node("smoke", shape("smoke", settings));
    for (id, x) in [("one", 1.0), ("two", 9.0)] {
        let mut object = Object::new(id, Some("smoke"));
        object.set("location", [x, 2.0, 3.0].into());
        object.set("rotation", [0.0, 0.0, 90.0].into());
        object.set("scale", [2.0, 1.0, 1.0].into());
        scene.set_object(id, object);
    }
    let parts = made(&desk, &scene, &Parts::default()).0;
    let (subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
    assert!(wrong.is_empty() && subject.smokes.len() == 2, "{wrong:?}");
    let one = &subject.smokes[0];
    assert!(
        Arc::ptr_eq(&one.bricks, &subject.smokes[1].bricks),
        "both show the same one"
    );
    assert_eq!(
        (one.bricks.bricks(), one.thick, one.color),
        ([1, 2, 4], 3.0, [1.0, 0.5, 0.0])
    );
    let at = |cell: [f64; 3]| {
        one.place
            .map(|[x, y, z, at]| x * cell[0] + y * cell[1] + z * cell[2] + at)
    };
    for (cell, is) in [([0.0; 3], [2.0, 1.0, 1.0]), ([8.0, 16.0, 32.0], [0.0, 3.0, 5.0])] {
        let off = at(cell).iter().zip(is).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(off < 1e-9, "{cell:?}: {:?}, and not {is:?}", at(cell));
    }
    let views = [(Arc::new([Name::from("one")].into_iter().collect()), Tells::Lit)];
    let (_, _, results) = stage::with_looks(&desk, &scene, &parts);
    let made = stage::next(&desk, &Subjects::default(), &parts, &scene, &results, &views);
    assert_eq!(made.get(&views[0]).unwrap().smokes.len(), 1);
}

/// A shape that is bent more often than a card can follow comes from distances in tiles, not as faces. Solid waits for them, a render doesn't,
/// and its material can move it.
#[test]
fn what_is_too_much_for_steps_has_no_faces() {
    use orrastra_scene::DISPLACEMENT;
    let desk = Desk::open(|| {});
    let names: Vec<String> = (0..6).map(|i| format!("t{i}")).collect();
    let mut nodes = vec![("bar", "field_box", r#"{"size": [0.4, 0.4, 2]}"#)];
    nodes.extend(
        names
            .iter()
            .map(|name| (&**name, "field_simple_deform", r#"{"mode": "twist", "angle": 10}"#)),
    );
    let wires: Vec<String> = nodes
        .windows(2)
        .map(|two| format!("{}.field {}.field", two[0].0, two[1].0))
        .collect();
    nodes.push(("by", "look_displace", r#"{"middle": 0, "scale": 0.1, "height": 1}"#));
    let mut scene = wired(&nodes, &wires.iter().map(|wire| &**wire).collect::<Vec<_>>());
    let id = scene.objects().iter().next().unwrap().0.clone();
    scene.set_object(&id, Object::new("bar", Some("t5")));
    let wide = |subject: &orrastra_render::Subject| {
        let [form] = &subject.forms[..] else {
            panic!("{} forms", subject.forms.len())
        };
        let Kind::Recipe(written) = &form.kind else {
            panic!("faces")
        };
        f64::from(written.high[2] - written.low[2]) * written.unit
    };
    let parts = made(&desk, &scene, &Parts::default()).0;
    let subject = stage::subject(&desk, &parts, &scene, &desk.engine().results("view")).0;
    let before = wide(&subject);
    assert!((2.0..2.5).contains(&before), "{before}"); // with the tiles that say what is outside
    let hidden = Arc::new(std::collections::HashSet::new());
    let plain = stage::next(
        &desk,
        &Subjects::default(),
        &parts,
        &scene,
        &desk.engine().results("view"),
        &[(hidden.clone(), Tells::Plain)],
    );
    assert!(plain.get(&(hidden, Tells::Plain)).is_none(), "its tiles are not there");
    let mut material = Material::usual().clone();
    material.feed(DISPLACEMENT, Some(("by", "move")));
    material.set("displacement_method", "displacement".into());
    scene.set_material("m1", Some(material));
    let mut object = Object::new("bar", Some("t5"));
    object.set("material", "m1".into());
    scene.set_object(&id, object);
    let parts = made(&desk, &scene, &Parts::default()).0;
    let (subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
    assert!(wrong.is_empty(), "{wrong:?}");
    assert!(
        (before + 0.15..before + 0.4).contains(&wide(&subject)),
        "{}",
        wide(&subject)
    );
}

/// What stands in front of a light gets to the engine with it, and a light whose file is gone shines without it and says so.
#[test]
fn a_light_shines_through_what_is_in_front_of_it() {
    let desk = Desk::open(|| {});
    let light = |settings: &str| {
        let mut scene = Scene::new();
        scene.set_node("lamp", shape("light", settings));
        scene.set_object("lamp", Object::new("Key", Some("lamp")));
        let parts = made(&desk, &scene, &Parts::default()).0;
        let (subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
        (subject.lamps[0], subject.light_pictures.len(), wrong)
    };
    let spot = r#"{"kind": "spot", "spot_angle": 90, "radius": 2, "pattern": "window", "pattern_distance": 0.5, "pattern_x": 0.5, "barn_doors": true}"#;
    let (lamp, pictures, wrong) = light(spot);
    assert!(wrong.is_empty() && pictures == 1, "{wrong:?}");
    let front = lamp.front.unwrap();
    let slide = front.slide.unwrap();
    assert!(
        (slide.size[0] - 4.0).abs() < 1e-9 && (slide.middle[0] - 2.0).abs() < 1e-9,
        "as wide as the cone is there: {slide:?}"
    );
    assert_eq!(slide.focus, 1.0, "no large Radius blurs it");
    assert!(front.doors.is_some() && front.axes[2] == [0.0, 0.0, 1.0]);

    let (bare, _, _) = light(r#"{"power": 10}"#);
    let (gone, pictures, wrong) = light(r#"{"power": 10, "ies_file": "/nowhere/gone.ies"}"#);
    assert!(bare.front.is_none() && gone == bare && pictures == 0);
    assert!(
        wrong.len() == 1 && wrong[0].contains("Key shines without") && wrong[0].contains("gone.ies"),
        "{wrong:?}"
    );
}

/// The cards around a light: each does to the light on a block what it is for, and no camera sees one.
#[test]
fn cards_around_a_light_shape_what_it_lights() {
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    desk.run(
        "add_light",
        [
            ("kind", "point".into()),
            ("location", [-1.0, 0.0, 5.0].into()),
            ("power", 300.0.into()),
        ],
    );
    let mut engine = engine();
    let tracer = engine.get_or_insert_with(ready);
    let mut seen = || {
        while desk.behind() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let scene = desk.now().scene.clone();
        let parts = made(&desk, &scene, &Parts::default()).0;
        let (mut subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
        assert!(wrong.is_empty(), "{wrong:?}");
        subject.sky = [0.0; 3];
        // the top from above, and the side in the shade
        let down = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let side = [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]];
        [([0.0, 0.0, 1.0], down), ([0.5, 0.0, 0.5], side)].map(|(at, axes)| {
            let quality = Quality {
                samples: 256,
                bounces: 8,
                ..Default::default()
            };
            let view = View::plain(at, axes, 0.02);
            tracer.begin(&subject, false, &view, [8, 8], quality, None).unwrap();
            while !tracer.is_finished() {
                tracer.work().unwrap();
            }
            let light = tracer.light().unwrap();
            light.pixels().iter().map(|p| f64::from(p[1])).sum::<f64>() / 64.0
        })
    };
    let [bare, shade] = seen();
    assert!(bare > 0.1 && shade < 0.001 * bare, "{bare} {shade}");
    for (card, top) in [
        ("add_flag", 0.0..0.01),
        ("add_net", 0.47..0.53),
        ("add_diffusion", 0.02..0.6),
        ("add_bounce_card", 0.99..1.2),
    ] {
        desk.run(card, []);
        let [lit, side] = seen();
        println!("{card}: {:.3} of the light, {:.4} on the side", lit / bare, side / bare);
        assert!(top.contains(&(lit / bare)), "{card}: {lit} of {bare}");
        assert_eq!(side > 0.02 * bare, card == "add_bounce_card", "{card}: {side}");
        desk.run("undo", []);
    }
    assert_eq!(tracer.card().mistakes(), 0);
}
