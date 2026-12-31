// SPDX-License-Identifier: GPL-3.0-or-later
//! Results are kept by the version of the code that made them. So who changes what a type answers has to raise its version, and
//! here is noticed when they forget. `ORRASTRA_WRITE=1 cargo test -p orrastra-nodes --test versions` writes the list anew.

mod works;

use std::fmt::Write;

use orrastra_geometry::Domain;
use orrastra_nodes::{Data, codes};
use orrastra_scene::{Kind, Map, Name, Node, Scene, Value, kind};
use orrastra_store::Sum;

use works::{Works, bytes, node, want, wire};

#[test]
fn who_changes_an_answer_raises_the_version() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut list = String::new();
    let mut all: Vec<_> = codes().collect();
    all.sort_by_key(|code| code.of);
    for code in all {
        let sum = Sum::of(answers(&works, code.of).as_bytes());
        let short: String = sum.0[..8].iter().map(|b| format!("{b:02x}")).collect();
        writeln!(list, "{} {} {short}", code.of, code.version).unwrap();
    }
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/versions.txt");
    if std::env::var_os("ORRASTRA_WRITE").is_some() {
        std::fs::write(file, &list).unwrap();
    }
    let before = std::fs::read_to_string(file).unwrap_or_default();
    let wrong: Vec<_> = list
        .lines()
        .filter(|line| !before.lines().any(|b| b == *line))
        .collect();
    assert!(
        wrong.is_empty(),
        "these answer otherwise: raise their version, then write the list anew: {wrong:#?}"
    );
    assert_eq!(
        list.lines().count(),
        before.lines().count(),
        "a type is gone: write the list anew"
    );
}

/// With every choice and switch of the type once, the rest as it comes.
fn answers(works: &Works, of: &str) -> String {
    let known = kind(of).unwrap();
    let mut tries = vec![Map::default()];
    for setting in &known.settings {
        let all: Vec<Value> = match &setting.kind {
            Kind::Choice(all) => all.iter().map(|c| (&**c).into()).collect(),
            Kind::Switch => vec![true.into(), false.into()],
            _ => vec![],
        };
        tries.extend(
            all.into_iter()
                .map(|value| [(setting.id.clone(), value)].into_iter().collect()),
        );
    }
    let mut text = String::new();
    for settings in tries {
        let mut settings: Map = settings;
        if of == "field_filter" {
            settings.set("cell", 0.1.into()); // with its own it takes a minute here
        }
        let mut scene = Scene::new();
        node(&mut scene, "field", "field_box", []);
        node(
            &mut scene,
            "geometry",
            "line",
            [("direction", [1.0, 2.0, 3.0].into()), ("length", 9.0.into())],
        );
        node(&mut scene, "value", "value_position", []);
        scene.set_node("it", Node::new(of, settings, [0.0; 2]));
        for input in &known.inputs {
            let out: Name = if *input.carries == *"value" {
                "position".into()
            } else {
                input.carries.clone()
            };
            wire(
                &mut scene,
                &format!("{}.{out}", input.carries),
                &format!("it.{}", input.id),
            );
        }
        let results = works.work(&scene, ["it", "geometry"]);
        let line = works::geometry(&results, "geometry");
        let outcome = &results.all[&want("it")];
        writeln!(text, "{:?}", outcome.wrong).unwrap();
        // one that failed still has what the type before it made
        let made = outcome.data.iter().filter(|_| outcome.wrong.is_none());
        for data in made.flat_map(|all| all.iter()) {
            match data {
                Data::Geometry(geometry) => writeln!(text, "{:?}", Sum::of(&bytes(geometry))),
                Data::Field(shape) => writeln!(text, "{shape:?}"),
                Data::Value(formula) => {
                    let made = line.set(&works.bench(), Domain::Point, &[("it", formula.clone())], None);
                    writeln!(
                        text,
                        "{:?}",
                        made.map(|made| Sum::of(&bytes(&made))).map_err(|e| e.to_string())
                    )
                }
                _ => Ok(()),
            }
            .unwrap();
        }
    }
    text
}
