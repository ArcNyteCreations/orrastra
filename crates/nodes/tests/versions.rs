// SPDX-License-Identifier: GPL-3.0-or-later
//! Results are kept by the version of the code that made them. So who changes what a type answers has to raise its version, and
//! here is noticed when they forget. `ORRASTRA_WRITE=1 cargo test -p orrastra-nodes --test versions` writes the list anew.

mod works;

use std::fmt::Write;

use orrastra_geometry::{Domain, Formula, ValueKind};
use orrastra_nodes::{CHANNELS, Data, codes};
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
        if ["extrude_faces", "move_faces", "bridge_faces"].contains(&of) {
            // without a face it answers nothing
            let [top, side] = [("+z", "[0, 0, 1]"), ("+x", "[1, 0, 0]")].map(|(face, at)| {
                format!(
                    r#"{{"kind": "face", "of": [{{"shape": "field", "face": "{face}"}}], "rest": {at}, "at": {at}}}"#
                )
            });
            let faces = match of {
                "bridge_faces" => format!("[{top}, {side}]"),
                _ => format!("[{top}]"),
            };
            settings.set("faces", Value::read(&faces).unwrap());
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
        node(&mut scene, "mask", "mask_noise", []);
        node(&mut scene, "texture", "tex_noise", [("high", [1.0, 0.5, 0.2].into())]);
        node(&mut scene, "layers", "paint_fill", []);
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
        if of == "pattern" {
            // without a step to do again it answers nothing
            let hole = [("size", [0.1, 0.1].into()), ("center", [0.2, 0.0, 1.0].into())];
            node(&mut scene, "hole", "cut", hole);
            wire(&mut scene, "field.field", "hole.field");
            wire(&mut scene, "hole.field", "it.field");
            let mut it = Node::clone(scene.nodes().get("it").unwrap());
            it.set("steps", Value::read(r#"[{"step": "hole"}]"#).unwrap());
            it.set("rows", 2.into());
            scene.set_node("it", it);
        }
        let results = works.work(&scene, ["it", "geometry"]);
        let line = works::geometry(&results, "geometry");
        let outcome = &results.all[&want("it")];
        let refused = works::refused(&results, "it").cloned();
        writeln!(text, "{refused:?}").unwrap();
        // one that failed still has what the type before it made
        let made = outcome.data.iter().filter(|_| refused.is_none());
        let sum = |formula: &Formula| {
            let made = line.set(&works.bench(), Domain::Point, &[("it", formula.clone())], None);
            made.map(|made| Sum::of(&bytes(&made))).map_err(|e| e.to_string())
        };
        for data in made.flat_map(|all| all.iter()) {
            match data {
                Data::Geometry(geometry) => writeln!(text, "{:?}", Sum::of(&bytes(geometry))),
                Data::Field(shape) => writeln!(text, "{shape:?}"),
                Data::Value(formula) => writeln!(text, "{:?}", sum(formula)),
                Data::Texture(t) => [&t.color, &t.glow, &t.number, &t.normal, &t.tangent]
                    .into_iter()
                    .try_for_each(|f| writeln!(text, "{:?}", sum(f))),
                Data::Layers(layers) => {
                    let under = CHANNELS.map(|channel| match channel {
                        "albedo" | "emission" => Formula::fixed(&[0.5, 0.25, 0.1], ValueKind::Color),
                        "normal" | "tangent" => Formula::vector([0.0, 0.6, 0.8]),
                        _ => 0.5.into(),
                    });
                    let made = layers.over(&under);
                    made.iter().flatten().try_for_each(|f| writeln!(text, "{:?}", sum(f)))
                }
                _ => Ok(()),
            }
            .unwrap();
        }
    }
    text
}
