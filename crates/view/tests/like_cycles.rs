// SPDX-License-Identifier: GPL-3.0-or-later
//! What the nodes of a material give at a surface, against Cycles. `cycles/values.json` says what is asked of both, and
//! `cycles/values.py` made the answers.

#[path = "../../render/tests/blender/plane.rs"]
mod plane;
mod stage;

use std::sync::Arc;
use std::time::Duration;

use orrastra_core::{Desk, Urgency};
use orrastra_gpu::Card;
use orrastra_nodes::Time;
use orrastra_render::{Limits, Quality, Subject, Tracer, trials};
use orrastra_scene::{DISPLACEMENT, Map, Material, Node, Object, SURFACE, Scene, Value, Wire, matter};
use orrastra_view::Parts;
use stage::made;

fn at<'a>(map: &'a Map, name: &str) -> &'a Value {
    map.get(name).unwrap_or_else(|| panic!("no {name}"))
}

fn numbers<const N: usize>(map: &Map, name: &str) -> [f64; N] {
    at(map, name).numbers().unwrap()
}

/// Adds the node that is told of, with all that is wired into it, and gives its id and its output.
fn add(scene: &mut Scene, told: &Map) -> (String, String) {
    let id = format!("n{}", scene.nodes().len());
    let mut node = Node::new(at(told, "type").text().unwrap(), Map::default(), [0.0; 2]);
    let set = told.map("set").into_iter().flat_map(Map::iter);
    set.for_each(|(name, value)| node.set(name, value.clone()));
    scene.set_node(&id, node);
    for (into, from) in told.map("in").into_iter().flat_map(Map::iter) {
        let (from, out) = add(scene, from.map().unwrap());
        scene.add_wire(Wire::new(&from, &out, &id, into));
    }
    let out = told.text("out").map_or("shader".into(), |out| out.to_string());
    let of = scene.nodes().get(&id).unwrap();
    let has = scene.kind(of).unwrap().outputs.iter().any(|o| *o.id == *out);
    assert!(has, "{} has no {out}", of.kind);
    (id, out)
}

/// The scene as the picture engine gets it, and which part each thing is.
fn subject(desk: &Desk, scene: &Scene) -> (Parts, Subject) {
    let (parts, _) = made(desk, scene, &Parts::default());
    let (engine, time) = (desk.engine(), Time::first(scene));
    engine.want("picture", 1, scene, time, Urgency::View, move |scene| {
        Parts::default().looks(scene, time)
    });
    let results = loop {
        let results = engine.results("picture");
        if results.done && results.version == 1 {
            break results;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let (subject, wrong) = parts.subject(scene, &results).unwrap();
    assert_eq!(wrong, [""; 0]);
    (parts, subject)
}

/// Every case is a box of its own that glows as its node says, and all are in one picture.
#[test]
fn nodes_give_what_cycles_gives() {
    let told = Value::read(include_str!("cycles/values.json")).unwrap();
    let told = told.map().unwrap();
    let mut scene = Scene::new();
    let mut size = Node::new("field_box", Map::default(), [0.0; 2]);
    size.set("size", [2.0, 2.0, 0.2].into());
    scene.set_node("box", size);
    let across = at(told, "across").number().unwrap() as usize;
    let list = |name: &str| at(told, name).list().unwrap();
    let cases = list("cases");
    for (i, case) in cases.iter().enumerate() {
        let (case, id) = (case.map().unwrap(), format!("o{i}"));
        let (from, out) = add(&mut scene, at(case, "ours").map().unwrap());
        let mut shown = Node::new("value_vector_math", Map::default(), [0.0; 2]);
        let times = case.get("times").and_then(Value::number).unwrap_or(0.25);
        shown.set("operation", "multiply_add".into());
        shown.set("b", [times; 3].into());
        shown.set("c", [0.5; 3].into());
        scene.set_node(&format!("shown {i}"), shown);
        let mut glow = Node::new("look_lobe", Map::default(), [0.0; 2]);
        glow.set("kind", "glow".into());
        scene.set_node(&format!("glow {i}"), glow);
        scene.add_wire(Wire::new(&from, &out, &format!("shown {i}"), "a"));
        scene.add_wire(Wire::new(
            &format!("shown {i}"),
            "value",
            &format!("glow {i}"),
            "colour",
        ));

        let mut material = Material::new(&id, matter("plastic").unwrap());
        material.feed(SURFACE, Some((&format!("glow {i}"), "shader")));
        if let Some(moved) = case.map("moved") {
            let (from, out) = add(&mut scene, at(moved, "ours").map().unwrap());
            material.feed(DISPLACEMENT, Some((&from, &out)));
        }
        scene.set_material(&id, Some(material));
        let mut object = Object::new(&id, Some("box"));
        let cell = [(i % across) as f64, -((i / across) as f64)].map(|x| 2.6 * x);
        object.set("location", [cell[0], cell[1], 0.1 * (i % 3) as f64].into());
        let (turns, scales) = (list("turn"), list("scale"));
        object.set("rotation", turns[i % turns.len()].clone());
        object.set("scale", [scales[i % scales.len()].number().unwrap(); 3].into());
        object.set("material", id.as_str().into());
        scene.set_object(&id, object);
    }

    let desk = Desk::open(|| {});
    let subject = Subject {
        lamps: vec![],
        sky: [0.0; 3],
        ..subject(&desk, &scene).1
    };
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    tracer.ready().unwrap();
    let view = trials::look(
        numbers(told, "from"),
        numbers(told, "to"),
        at(told, "half").number().unwrap(),
    );
    let size = numbers::<2>(told, "size").map(|x| x as u32);
    let quality = Quality {
        samples: 4,
        bounces: 1,
        ..Quality::default()
    };
    tracer.begin(&subject, false, &view, size, quality, None).unwrap();
    while !tracer.is_finished() {
        tracer.work().unwrap();
    }
    let light = tracer.light().unwrap();
    let mut off = vec![];
    for (line, number) in include_str!("cycles/values.txt").lines().zip(0..) {
        let [name, spot, theirs] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!()
        };
        assert_eq!(cases[number / 4].map().unwrap().text("name").unwrap().as_ref(), name);
        let read = |all: &str| -> Vec<f32> { all.split(' ').map(|x| x.parse().unwrap()).collect() };
        let (spot, theirs) = (read(spot), read(theirs));
        let [x, y] = [spot[0], spot[1]].map(|x| x as usize);
        let near = (y - 4..y + 5).flat_map(|y| (x - 4..x + 5).map(move |x| y * size[0] as usize + x));
        let near: Vec<[f32; 3]> = near.map(|i| light.pixels()[i]).collect();
        let ours: [f32; 3] = std::array::from_fn(|k| near.iter().map(|p| p[k]).sum::<f32>() / near.len() as f32);
        let apart = (0..3).map(|k| (ours[k] - theirs[k]).abs()).fold(0.0, f32::max);
        if apart > 0.004 {
            off.push(format!("{name} at {x} {y}: {ours:.3?}, Cycles {theirs:.3?}"));
        }
    }
    assert!(off.is_empty(), "{}", off.join("\n"));
}

/// What each kind of shader makes of light, mixed, added and one in the other, is the picture Cycles makes.
/// Where a case has `limits` of its own, it says why.
#[test]
fn shaders_look_as_in_cycles() {
    let cases = Value::read(include_str!("cycles/lobes.json")).unwrap();
    let cases: Vec<&Map> = cases.list().unwrap().iter().map(|c| c.map().unwrap()).collect();
    let mut scene = Scene::new();
    scene.set_node("box", Node::new("field_box", Map::default(), [0.0; 2]));
    for case in &cases {
        let id = at(case, "name").text().unwrap();
        let (from, out) = add(&mut scene, at(case, "ours").map().unwrap());
        let mut material = Material::new(id, matter("plastic").unwrap());
        material.feed(SURFACE, Some((&from, &out)));
        scene.set_material(id, Some(material));
        let mut object = Object::new(id, Some("box"));
        object.set("material", id.into());
        scene.set_object(id, object);
    }
    let desk = Desk::open(|| {});
    let (parts, subject) = subject(&desk, &scene);
    let theirs = include_bytes!("cycles/lobes.bin");
    assert_eq!(theirs.len(), cases.len() * plane::NUMBERS * 2);
    let mut off = vec![];
    for (case, theirs) in cases.iter().zip(theirs.chunks(plane::NUMBERS * 2)) {
        let name = at(case, "name").text().unwrap();
        let thing = subject
            .things
            .iter()
            .find(|t| *parts.all[t.id as usize].object == *name);
        let material = &subject.materials[thing.unwrap().material as usize];
        let front = at(case, "side").text().is_some_and(|s| s == "front");
        let [mean, most] = plane::apart(name, material, front, theirs);
        let limits = case.get("limits").map_or([2.4, 10.0], |l| l.numbers().unwrap());
        if mean > limits[0] || most > limits[1] {
            off.push(name.to_string());
        }
    }
    assert!(off.is_empty(), "not the same picture: {off:?}");
}
