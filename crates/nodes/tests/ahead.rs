// SPDX-License-Identifier: GPL-3.0-or-later
//! The short way for a drag shows exactly what the engine makes once the scene has caught up, or says that it can't.

mod works;

use std::sync::Arc;
use std::time::Instant;

use orrastra_nodes::{Ahead, Data, Time};
use orrastra_scene::{Map, Scene, Value};
use works::{Works, node, want, wire};

/// Numbers by chance, the same at every run.
struct Chance(u64);

impl Chance {
    fn below(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(0x5851_f42d_4c95_7f2d)
            .wrapping_add(0x1405_7b7e_f767_814f);
        ((self.0 >> 33) % most as u64) as usize
    }

    fn number(&mut self) -> f64 {
        0.1 + self.below(900) as f64 / 1000.0
    }

    fn place(&mut self) -> Value {
        [self.number(), self.number(), self.number()].into()
    }
}

/// A part of many steps, each on one of the last few, and for each step the name of a setting to drag.
fn part(chance: &mut Chance, steps: usize) -> (Scene, Vec<(String, &'static str)>) {
    let mut scene = Scene::new();
    let mut all: Vec<(String, &'static str)> = vec![];
    for i in 0..steps {
        let id = format!("n{i}");
        let from = all.len().saturating_sub(1 + chance.below(3));
        let from = all.get(from).map(|(id, _)| format!("{id}.field"));
        let last = all.last().map(|(id, _)| format!("{id}.field"));
        let (kind, drag) = match if i < 3 { chance.below(3) } else { chance.below(10) } {
            0 => ("field_box", "center"),
            1 => ("field_cylinder", "radius"),
            2 => ("field_sphere", "radius"),
            3 => ("field_transform", "translate"),
            4 => ("field_shell", "thickness"),
            5 => ("field_offset", "amount"),
            6 => ("field_stretch", "rotate"),
            _ => ("field_boolean", "radius"),
        };
        let value = if ["center", "translate", "rotate"].contains(&drag) {
            chance.place()
        } else {
            chance.number().into()
        };
        node(&mut scene, &id, kind, [(drag, value)]);
        match kind {
            "field_boolean" => {
                let operation = ["union", "subtract", "intersect"][chance.below(3)];
                let mut changed = (**scene.nodes().get(&id).unwrap()).clone();
                changed.set("operation", operation.into());
                scene.set_node(&id, changed);
                wire(&mut scene, &last.unwrap(), &format!("{id}.a"));
                wire(&mut scene, &from.unwrap(), &format!("{id}.b"));
            }
            "field_box" | "field_cylinder" | "field_sphere" => {}
            _ => wire(&mut scene, &last.unwrap(), &format!("{id}.field")),
        }
        all.push((id, drag));
    }
    (scene, all)
}

fn ahead(works: &Works, scene: &Scene, held: &str, shown: &str) -> Option<Ahead> {
    works.work(scene, [shown]);
    works
        .engine
        .ahead(scene, Time::first(scene), &held.into(), &shown.into())
}

fn shape(data: Option<&[Data]>) -> String {
    let Some([Data::Field(shape), ..]) = data else {
        panic!("no shape")
    };
    format!("{shape:?}")
}

/// The same in words, and numbers as near as a ray finds a wall.
fn is_alike(a: &str, b: &str, what: &str) {
    let split = |c: char| ",[]() ".contains(c);
    let (a, b): (Vec<_>, Vec<_>) = (a.split(split).collect(), b.split(split).collect());
    assert_eq!(a.len(), b.len(), "{what}");
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        let near = match (x.parse::<f64>(), y.parse::<f64>()) {
            (Ok(x), Ok(y)) => x == y || (x - y).abs() < 1e-5,
            _ => x == y,
        };
        assert!(near, "{what}: {x} and {y} after {:?}", &a[i.saturating_sub(40)..i]);
    }
}

fn change(id: &str, value: Value) -> Map {
    [(id.into(), value)].into_iter().collect()
}

#[test]
fn the_short_way_shows_what_the_engine_makes() {
    let works = Works::new(4, 1 << 30, &[]);
    let bench = works.bench();
    let mut chance = Chance(7);
    let mut tried = 0;
    for _ in 0..400 {
        let (scene, all) = part(&mut chance, 25);
        let shown = &all.last().unwrap().0;
        for _ in 0..4 {
            let (held, drag) = &all[chance.below(all.len())];
            let Some(ahead) = ahead(&works, &scene, held, shown) else {
                continue;
            };
            let old = scene.nodes().get(held).unwrap();
            let value = match old.setting(drag).unwrap() {
                Value::List(_) => chance.place(),
                _ => chance.number().into(),
            };
            let soon = ahead.shown(&change(drag, value.clone()), &bench).unwrap();
            let mut later = scene.clone();
            let mut new = (**old).clone();
            new.set(drag, value);
            later.set_node(held, new);
            let results = works.work(&later, [shown]);
            assert_eq!(
                shape(Some(&soon)),
                shape(results.all[&want(shown)].data.as_deref()),
                "{held}"
            );
            tried += 1;
        }
    }
    assert!(tried > 200, "only {tried} were on the way to what is shown");
}

/// A block with cuts, holes, screws and vents all over, and for each step a setting to drag.
fn wall(chance: &mut Chance, steps: usize) -> (Scene, Vec<(String, &'static str)>) {
    let mut scene = Scene::new();
    node(&mut scene, "n0", "field_box", [("size", [2.0, 2.0, 0.5].into())]);
    let mut all = vec![("n0".into(), "size")];
    for i in 1..steps {
        let id = format!("n{i}");
        let [x, y] = [0, 1].map(|_| 2.0 * chance.number() - 1.1);
        let (side, z, turned) = [("+z", 0.25, 0.0), ("-z", -0.25, 180.0)][chance.below(2)];
        let on = format!(
            r#"[{{"kind": "face", "of": [{{"shape": "n0", "face": "{side}"}}], "rest": [{x}, {y}, {z}], "at": [{x}, {y}, {z}]}}]"#
        );
        let place = [
            ("center", [x, y, z].into()),
            ("rotation", [turned, 0.0, 0.0].into()),
            ("on", Value::read(&on).unwrap()),
        ];
        let until = ["depth", "through", "wall"][chance.below(3)];
        let (kind, drag, own) = match chance.below(3) {
            0 => {
                let size = [chance.number(), 0.2 * chance.number()];
                let bevel = [0.0, 0.01][chance.below(2)];
                let mode = ["cut", "cut", "add", "slice"][chance.below(4)];
                (
                    "cut",
                    "depth",
                    vec![
                        ("size", size.into()),
                        ("depth", (0.3 * chance.number()).into()),
                        ("bevel", bevel.into()),
                        ("mode", mode.into()),
                        ("until", until.into()),
                    ],
                )
            }
            _ => {
                let what = ["hole", "screw", "vent", "panel"][chance.below(4)];
                (
                    "hardware",
                    ["center", "span"][chance.below(2)],
                    vec![("what", what.into()), ("until", until.into())],
                )
            }
        };
        node(&mut scene, &id, kind, place);
        let mut one = (**scene.nodes().get(&id).unwrap()).clone();
        own.into_iter().for_each(|(setting, value)| one.set(setting, value));
        scene.set_node(&id, one);
        wire(&mut scene, &format!("n{}.field", i - 1), &format!("{id}.field"));
        all.push((id, drag));
    }
    (scene, all)
}

#[test]
fn what_is_far_from_the_drag_is_not_looked_at_again_and_comes_out_the_same() {
    let works = Works::new(4, 1 << 30, &[]);
    let bench = works.bench();
    let mut chance = Chance(11);
    for _ in 0..40 {
        let (scene, all) = wall(&mut chance, 16);
        let shown = &all.last().unwrap().0;
        for _ in 0..6 {
            let (held, drag) = &all[chance.below(all.len())];
            let ahead = ahead(&works, &scene, held, shown).unwrap();
            let old = scene.nodes().get(held).unwrap();
            for _ in 0..2 {
                let value: Value = match *drag {
                    "size" => [2.0, 2.0 + chance.number(), 0.5].into(),
                    "span" => [0.2 * chance.number(), 0.2 * chance.number()].into(),
                    "center" => {
                        let Value::List(at) = old.setting("center").unwrap() else {
                            panic!()
                        };
                        let at: Vec<f64> = at.iter().map(|x| x.number().unwrap()).collect();
                        [at[0] + 0.2 * chance.number(), at[1], at[2]].into()
                    }
                    _ => (0.5 * chance.number()).into(),
                };
                let soon = ahead.shown(&change(drag, value.clone()), &bench).unwrap();
                let mut later = scene.clone();
                let mut new = (**old).clone();
                new.set(drag, value);
                later.set_node(held, new);
                let results = works.work(&later, [shown]);
                let exact = shape(results.all[&want(shown)].data.as_deref());
                is_alike(&shape(Some(&soon)), &exact, &format!("{held} {drag}"));
            }
        }
    }
}

#[test]
fn it_says_no_when_it_could_show_something_wrong() {
    let works = Works::new(4, 1 << 30, &[]);
    let bench = works.bench();
    let mut scene = Scene::new();
    node(&mut scene, "ball", "field_sphere", [("radius", 0.4.into())]);
    node(&mut scene, "moved", "field_transform", []);
    node(&mut scene, "mesh", "field_to_mesh", []);
    node(&mut scene, "beside", "field_box", []);
    wire(&mut scene, "ball.field", "moved.field");
    wire(&mut scene, "moved.field", "mesh.field");
    let radius = |x: Value| change("radius", x);
    let good = ahead(&works, &scene, "ball", "moved").unwrap();
    assert!(good.shown(&radius(0.5.into()), &bench).is_some());
    assert!(
        good.shown(&radius("wide".into()), &bench).is_none(),
        "the command refuses it as well"
    );
    assert!(good.shown(&change("no such", 1.0.into()), &bench).is_none());
    assert!(ahead(&works, &scene, "ball", "mesh").is_none(), "a mesh takes long");
    assert!(
        ahead(&works, &scene, "beside", "moved").is_none(),
        "it is not on the way"
    );

    let says = |scene: &mut Scene, on: &str, setting: &str, text: &str| {
        let mut node = (**scene.nodes().get(on).unwrap()).clone();
        node.keep("expr", Some(Value::Map(change(setting, text.into()))));
        scene.set_node(on, node);
    };
    let mut looks = scene.clone();
    says(&mut looks, "moved", "scale", "ch('ball.radius')");
    assert!(
        ahead(&works, &looks, "ball", "moved").is_none(),
        "an expression looks at it"
    );
    says(&mut scene, "ball", "radius", "1 + 1");
    let driven = ahead(&works, &scene, "ball", "moved").unwrap();
    assert!(
        driven.shown(&radius(0.5.into()), &bench).is_none(),
        "an expression says what it is"
    );
}

#[test]
#[ignore = "a measurement, not a check"]
fn how_long_the_short_way_takes() {
    let works = Works::new(4, 1 << 30, &[]);
    let bench = works.bench();
    for steps in [50, 500] {
        let mut scene = Scene::new();
        node(&mut scene, "s0", "field_box", []);
        for i in 1..=steps {
            node(&mut scene, &format!("c{i}"), "field_cylinder", [("radius", 0.1.into())]);
            node(
                &mut scene,
                &format!("s{i}"),
                "field_boolean",
                [("operation", "subtract".into())],
            );
            wire(&mut scene, &format!("s{}.field", i - 1), &format!("s{i}.a"));
            wire(&mut scene, &format!("c{i}.field"), &format!("s{i}.b"));
        }
        let shown = format!("s{steps}");
        works.work(&scene, [&shown]);
        let start = Instant::now();
        let ahead = ahead(&works, &scene, "c1", &shown).unwrap();
        println!("{steps} steps: ready in {:?}", start.elapsed());
        let mut took: Vec<_> = (0..1000)
            .map(|i| {
                let start = Instant::now();
                let made: Arc<[Data]> = ahead
                    .shown(&change("radius", (0.1 + f64::from(i) * 1e-4).into()), &bench)
                    .unwrap();
                let took = start.elapsed();
                drop(made);
                took
            })
            .collect();
        took.sort();
        println!(
            "  the first cut moved: {:?} in the middle, {:?} in 99 of 100",
            took[500], took[990]
        );
    }
}
