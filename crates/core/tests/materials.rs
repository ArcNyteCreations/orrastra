// SPDX-License-Identifier: GPL-3.0-or-later
//! Making, giving, changing and cleaning up materials, as a person does it.

use std::time::{Duration, Instant};

use orrastra_core::{Desk, Folders, Start, State};
use orrastra_scene::{Material, Name, Value};

const SCENE: &str = r#"{"format": {"name": "orrastra-scene", "version": 3}, "graph": {
    "nodes": {"n1": {"type": "field_box"}, "n2": {"type": "field_box"}, "n3": {"type": "field_box"}}, "links": [],
    "objects": {"a": {"label": "A", "node": "n1"}, "b": {"label": "B", "node": "n2"}, "c": {"label": "C", "node": "n3"}, "e": {"label": "Empty"}}}}"#;

struct Bench(Desk);

impl Bench {
    fn new() -> Bench {
        let desk = Desk::open_in(None::<Folders>, Start::default(), || {});
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("three.orrastra");
        std::fs::write(&path, SCENE).unwrap();
        desk.begin_here(|desk| desk.open_now(&path).unwrap());
        let bench = Bench(desk);
        bench.until(|s| s.scene.objects().get("a").is_some());
        bench
    }

    fn until(&self, there: impl Fn(&State) -> bool) {
        let start = Instant::now();
        while self.0.behind() || !there(&self.0.now()) {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "{:?}",
                self.0.notice().map(|n| n.text.clone())
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Does it, and gives what the bench says when it is done.
    fn run<const N: usize>(&self, id: &str, args: [(&str, Value); N]) {
        self.0.run(id, args);
        self.until(|_| true);
    }

    fn material(&self, object: &str) -> (Option<Name>, Material) {
        let now = self.0.now();
        let (id, material) = now.scene.material_of(now.scene.objects().get(object).unwrap());
        (id.cloned(), material.clone())
    }

    fn many(&self) -> usize {
        self.0.now().scene.materials().iter().count()
    }
}

fn names(all: &[&str]) -> Value {
    Value::List(all.iter().map(|n| Value::from(*n)).collect())
}

#[test]
fn a_material_goes_through_its_life() {
    let bench = Bench::new();
    let number = |m: &Material, path: &str| m.setting(path).unwrap().number().unwrap();
    bench.run(
        "new_material",
        [("objects", names(&["a", "b", "e"])), ("stuff", "steel".into())],
    );
    let (steel, material) = bench.material("a");
    let steel = steel.unwrap();
    assert_eq!(
        (bench.material("b").0.as_ref(), bench.material("c").0),
        (Some(&steel), None)
    );
    assert_eq!(
        (material.density(), number(&material, "principled.metallic")),
        (7850.0, 1.0)
    );
    let empty = bench.0.now().scene.objects().get("e").unwrap().material().cloned();
    assert_eq!(empty, None, "what has no shape takes none");

    // its look goes along with what it is made of until someone changes it
    let set = |param: &str, value: Value| {
        let id = Value::Text(steel.clone());
        bench.run(
            "set_material_param",
            [("material", id), ("param", param.into()), ("value", value)],
        );
        bench.material("a").1
    };
    let oak = set("made_of.stuff", "oak".into());
    assert_eq!((oak.density(), number(&oak, "principled.metallic")), (750.0, 0.0));
    assert_eq!(
        oak.label().unwrap().as_ref(),
        "Oak",
        "it was only called what it was made of"
    );
    let red = set("principled.base_color.r", 0.9.into());
    assert_eq!(
        red.setting("principled.base_color").unwrap().list().unwrap()[0],
        0.9.into()
    );
    let gold = set("made_of.stuff", "Gold".into());
    assert_eq!((gold.density(), number(&gold, "principled.metallic")), (19300.0, 0.0));
    assert_eq!(set("principled.roughness", 7.0.into()), gold, "past the end is refused");

    // a copy for one of them, and back
    bench.run("copy_material", [("objects", names(&["b"]))]);
    let own = bench.material("b");
    assert!(own.0.as_ref() != Some(&steel) && own.1.density() == 19300.0 && bench.many() == 2);
    bench.run("undo", []);
    assert_eq!((bench.many(), bench.material("b").0), (1, Some(steel.clone())));

    bench.run("set_default_material", [("material", "Gold".into())]);
    assert_eq!(bench.material("c").0, Some(steel.clone()));
    bench.run("remove_material", [("material", Value::Text(steel.clone()))]);
    assert_eq!((bench.many(), bench.material("a").0), (0, None));
    bench.run("undo", []);
    assert_eq!(bench.material("c").0, Some(steel));
}

#[test]
fn unused_ones_are_cleaned_up_and_the_same_are_found() {
    let bench = Bench::new();
    for (of, objects) in [
        ("steel", &["a", "c"][..]),
        ("oak", &["b"]),
        ("glass", &["b"]),
        ("brick", &["b"]),
    ] {
        bench.run("new_material", [("objects", names(objects)), ("stuff", of.into())]);
    }
    let oak = [
        ("material", "Oak".into()),
        ("param", "keep".into()),
        ("value", true.into()),
    ];
    bench.run("set_material_param", oak);
    bench.run("remove_unused", []);
    let now = bench.0.now();
    let mut left: Vec<String> = now
        .scene
        .materials()
        .iter()
        .map(|(_, m)| m.label().unwrap().to_string())
        .collect();
    left.sort();
    assert_eq!(
        left,
        ["Brick", "Oak", "Steel"],
        "{:?}",
        bench.0.notice().map(|n| n.text.clone())
    );
    bench.run("select", [("objects", names(&["a"]))]);
    bench.run("select_linked", [("shares", "MATERIAL".into())]);
    let mut picked = bench.0.now().picked.to_vec();
    picked.sort();
    assert_eq!(picked, ["a".into(), "c".into()] as [Name; 2]);
}
