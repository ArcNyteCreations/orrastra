// SPDX-License-Identifier: GPL-3.0-or-later
//! Expressions in settings, against what the old app gave (tests/old-app/answers/tables/expressions.jsonl), and on things of a scene,
//! where they read one another.

mod works;

use std::path::Path;

use anyhow::bail;
use orrastra_field::ShapeKind;
use orrastra_nodes::{Data, Expression, Time, at, try_at};
use orrastra_scene::{Scene, User, Value};

use works::{Works, want};

#[test]
fn expressions_give_what_the_old_app_gave() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/old-app/answers/tables/expressions.jsonl");
    let mut wrong = vec![];
    for line in std::fs::read_to_string(file).unwrap().lines() {
        let Value::Map(case) = Value::read(line).unwrap() else {
            panic!("no case")
        };
        let text = case.text("text").unwrap();
        let read = Expression::read(text);
        for (i, frame) in [0.0, 1.0, 10.5, -7.0].into_iter().enumerate() {
            let known = case.get("at").and_then(|all| all.list()?[i].number());
            let time = Time { frame, fps: 24.0 };
            let ours = read.as_ref().ok().and_then(|read| {
                let other = &mut |name: &str| match name {
                    "box.size.x" => Ok(0.75),
                    "ball.radius" => Ok(1.25),
                    _ => bail!("nothing there"),
                };
                read.at(time, 2.5, 3.0, other).ok()
            });
            let same = match (ours, known) {
                (Some(a), Some(b)) => (a - b).abs() <= 1e-9 * b.abs().max(1e-3),
                (a, b) => a == b,
            };
            if !same {
                wrong.push(format!("{text} at {frame}: {ours:?}, not {known:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Objects by name with what the file says about each.
fn scene(objects: &[(&str, &str)]) -> Scene {
    let all: Vec<String> = objects.iter().map(|(id, all)| format!("\"{id}\": {{{all}}}")).collect();
    let text = format!(
        r#"{{"format": {{"name": "orrastra-scene", "version": 2}}, "graph": {{
            "nodes": {{"ring": {{"type": "field_torus", "params": {{"major_radius": 2}}, "expr": {{"major_radius": "ch('a.location.x') / 2"}}}}}},
            "objects": {{{}}},
            "actions": {{"moving": {{"label": "moving", "channels": {{"location.x": [[0, 1], [10, 11]]}}}}}}}}}}"#,
        all.join(",")
    );
    Scene::read(&text).unwrap()
}

fn x(scene: &Scene, id: &str, frame: f64) -> f64 {
    let time = Time { frame, fps: 24.0 };
    let (name, object) = scene.objects().full(id).unwrap();
    let now = (at(time).object)(scene, name, object, time);
    now.setting("location").and_then(Value::numbers::<3>).unwrap()[0]
}

fn wrong(scene: &Scene, id: &str) -> Option<String> {
    let object = scene.objects().get(id).unwrap();
    let text = object.all().map("expr").unwrap().text("location.x").unwrap();
    let made = try_at(scene, &User::Object(id.into()), "location.x", text, Time::first(scene));
    made.err().map(|why| why.to_string())
}

fn says(text: &str) -> String {
    format!(r#""location": [7, 0, 0], "expr": {{"location.x": "{text}"}}"#)
}

#[test]
fn expressions_read_what_others_come_to() {
    let scene = scene(&[
        ("keyed", r#""action": "moving""#),
        ("twice", &says("ch('keyed.location.x') * 2")),
        (
            "more",
            &says("ch('twice.location.x') + ch('ring.major_radius') + value"),
        ),
        ("a", &says("6")),
        ("dots.x.y", &says("1.5")),
        ("dotted", &says("ch('dots.x.y.location.x')")),
    ]);
    assert_eq!([x(&scene, "keyed", 10.0), x(&scene, "twice", 10.0)], [11.0, 22.0]);
    assert_eq!(x(&scene, "more", 10.0), 22.0 + 3.0 + 7.0);
    assert_eq!(x(&scene, "dotted", 0.0), 1.5);
}

/// What is broken leaves the number as it is without, and says why, whoever is asked first.
#[test]
fn broken_expressions_leave_the_value() {
    let scene = scene(&[
        ("a", &says("ch('b.location.x') + 1")),
        ("b", &says("ch('c.location.x') + 1")),
        ("c", &says("ch('a.location.x') + 1 if F < 0 else 3")),
        ("itself", &says("ch('itself.location.x') + 1")),
        ("outside", &says("ch('a.location.x') + 1")),
        ("lost", &says("ch('gone.location.x')")),
        ("half", &says("2 +")),
        ("zero", &says("1 / F")),
        ("wide", &says("ch('a.location')")),
        ("fine", &says("F")),
    ]);
    for id in ["a", "b", "c", "itself", "lost", "half", "zero", "wide"] {
        assert_eq!(x(&scene, id, 0.0), 7.0, "{id}");
        assert!(wrong(&scene, id).is_some(), "{id}");
    }
    assert!(wrong(&scene, "b").unwrap().contains("circle"));
    assert!(wrong(&scene, "lost").unwrap().contains("gone"));
    assert_eq!(x(&scene, "outside", 0.0), 8.0);
    assert_eq!([wrong(&scene, "outside"), wrong(&scene, "fine")], [None, None]);
    assert_eq!(x(&scene, "zero", 2.0), 0.5);
}

/// Neither how long a line of them is nor how often each reads the one before takes the program down or makes it wait.
#[test]
fn long_lines_of_expressions_end() {
    let ids: Vec<String> = (0..20_000).map(|i| format!("o{i}")).collect();
    let all: Vec<String> = (0..ids.len())
        .map(|i| match i {
            0 => says("F"),
            // each reads the last one twice: 2 to the power of 20,000 ways
            _ => says(&format!(
                "ch('o{0}.location.x') / 2 + ch('o{0}.location.x') / 2 + 1",
                i - 1
            )),
        })
        .collect();
    let all: Vec<(&str, &str)> = ids.iter().zip(&all).map(|(a, b)| (&**a, &**b)).collect();
    let scene = scene(&all);
    let began = std::time::Instant::now();
    assert_eq!(x(&scene, "o19999", 5.0), 20_004.0);
    // and every one of them, as the window asks for at each picture: once that took a time that grows with the square
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(x(&scene, id, 5.0), 5.0 + i as f64);
    }
    assert!(began.elapsed().as_secs() < 10, "{:?}", began.elapsed());
    // what is kept of a scene goes with a change to it
    let mut other = scene.clone();
    let mut first = (**other.objects().get("o0").unwrap()).clone();
    first.set("expr", Value::read(r#"{"location.x": "F * 2"}"#).unwrap());
    other.set_object("o0", first);
    assert_eq!(
        [x(&other, "o19999", 5.0), x(&scene, "o19999", 5.0)],
        [20_009.0, 20_004.0]
    );
}

/// The way to a circle can be long, and the circle too.
#[test]
fn long_circles_are_found() {
    let ids: Vec<String> = (0..20_000).map(|i| format!("o{i}")).collect();
    let all: Vec<String> = (0..ids.len())
        .map(|i| says(&format!("ch('o{}.location.x') + 1", if i == 0 { 9_999 } else { i - 1 })))
        .collect();
    let all: Vec<(&str, &str)> = ids.iter().zip(&all).map(|(a, b)| (&**a, &**b)).collect();
    let scene = scene(&all);
    let began = std::time::Instant::now();
    assert_eq!(x(&scene, "o19999", 0.0), 10_007.0);
    assert_eq!(
        [x(&scene, "o0", 0.0), x(&scene, "o9999", 0.0), x(&scene, "o10000", 0.0)],
        [7.0, 7.0, 8.0]
    );
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
}

/// A node whose setting reads an object is worked out anew when that changes, or comes back.
#[test]
fn nodes_follow_the_objects_they_read() {
    let works = Works::new(2, 1 << 20, &[]);
    let radius = |scene: &Scene| {
        let results = works.ask(scene, vec![want("ring")], orrastra_jobs::Urgency::View);
        match results.all[&want("ring")].data.as_deref() {
            Some([Data::Field(shape), ..]) => match shape.kind {
                ShapeKind::Torus { size: [ring, _], .. } => ring,
                _ => panic!("no ring"),
            },
            _ => panic!("no shape"),
        }
    };
    let mut scene = scene(&[("a", r#""location": [6, 0, 0]"#)]);
    let six = radius(&scene);
    let mut object = (**scene.objects().get("a").unwrap()).clone();
    object.set("location", [8.0, 0.0, 0.0].into());
    let (gone, moved) = (scene.clone(), object.clone());
    scene.set_object("a", object);
    let eight = radius(&scene);
    assert!((eight / six - 8.0 / 6.0).abs() < 1e-5, "{six} {eight}");
    let mut without = gone;
    without.remove_object("a");
    let typed = radius(&without);
    assert!((typed / six - 2.0 / 3.0).abs() < 1e-5, "{six} {typed}");
    without.set_object("a", moved);
    assert_eq!(radius(&without), eight);
}
