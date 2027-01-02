// SPDX-License-Identifier: GPL-3.0-or-later
//! What the nodes of a material give at a surface, against Cycles. `cycles/values.json` says what is asked of both, and
//! `cycles/values.py` made the answers.

#[path = "../../render/tests/blender/plane.rs"]
mod plane;
mod stage;

use std::sync::Arc;
use std::time::Duration;

use orrastra_core::{Desk, Urgency};
use orrastra_nodes::Time;
use orrastra_render::{
    self as render, Lamp, LampKind, Limits, Look, Principled, Quality, Subject, Thing, Tracer, trials,
};
use orrastra_scene::{DISPLACEMENT, Map, Material, Node, Object, SURFACE, Scene, Value, Wire, matter};
use orrastra_view::{Parts, Subjects, Tells};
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
    let (subject, wrong) = stage::subject(desk, &parts, scene, &results);
    assert_eq!(wrong, [""; 0]);
    (parts, subject)
}

#[test]
fn nodes_give_what_cycles_gives() {
    same_values(
        include_str!("cycles/values.json"),
        include_str!("cycles/values.txt"),
        0.004,
    );
}

/// Pictures on surfaces: how they lie, what is outside, colors, alpha, tiles, and normal maps.
#[test]
fn pictures_lie_as_in_cycles() {
    let here = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cycles").replace('\\', "/");
    let told = include_str!("cycles/pictures.json").replace("HERE", &here);
    // dots are steep, so where in a pixel a ray goes shows
    same_values(&told, include_str!("cycles/pictures.txt"), 0.007);
}

/// Nodes that send rays: how open a place is, round edges, and what lies ahead.
#[test]
fn rays_find_what_they_find_in_cycles() {
    same_values(include_str!("cycles/rays.json"), include_str!("cycles/rays.txt"), 0.012);
}

/// Every case is a box or a ball of its own that glows as its node says, and all are in one picture.
fn same_values(told: &str, answers: &str, limit: f32) {
    let told = Value::read(told).unwrap();
    let told = told.map().unwrap();
    let mut scene = Scene::new();
    let mut size = Node::new("field_box", Map::default(), [0.0; 2]);
    size.set("size", [2.0, 2.0, 0.2].into());
    scene.set_node("box", size);
    let mut ball = Node::new("field_sphere", Map::default(), [0.0; 2]);
    ball.set("radius", 1.0.into());
    scene.set_node("ball", ball);
    // a slab with a block on it, as one thing and as two
    for (id, size, middle) in [
        ("slab", [2.0, 2.0, 0.2], [0.0; 3]),
        ("block", [1.0, 2.0, 0.5], [0.5, 0.0, 0.25]),
        ("above", [1.0, 2.0, 0.4], [0.5, 0.0, 0.35]),
    ] {
        let mut node = Node::new("field_box", Map::default(), [0.0; 2]);
        node.set("size", size.into());
        node.set("center", middle.into());
        scene.set_node(id, node);
    }
    scene.set_node("step", Node::new("field_boolean", Map::default(), [0.0; 2]));
    scene.add_wire(Wire::new("slab", "field", "step", "a"));
    scene.add_wire(Wire::new("block", "field", "step", "b"));
    // four faces that lie flat, with a map that is mirrored on two of them, and what each point says
    let mut add_node = |id: &str, kind: &str, set: &[(&str, Value)]| {
        let set = set.iter().map(|(n, v)| ((*n).into(), v.clone())).collect();
        scene.set_node(id, Node::new(kind, set, [0.0; 2]));
    };
    add_node(
        "grid",
        "grid",
        &[
            ("rows", 3.into()),
            ("columns", 3.into()),
            ("center", [0.0, 0.0, 0.1].into()),
        ],
    );
    add_node("mesh", "box_mesh", &[("size", [2.0, 2.0, 0.2].into())]);
    add_node("place", "value_position", &[]);
    add_node(
        "wide",
        "value_vector_math",
        &[("operation", "multiply".into()), ("b", [0.45, 0.3, 0.0].into())],
    );
    add_node("map", "value_vector_math", &[("operation", "absolute".into())]);
    add_node("with map", "value_store", &[("name", "uv".into())]);
    add_node("mapped", "value_store", &[("name", "wear".into())]);
    for [from, out, to, into] in [
        ["place", "position", "wide", "a"],
        ["wide", "value", "map", "a"],
        ["grid", "geometry", "with map", "geometry"],
        ["map", "value", "with map", "value"],
        ["with map", "geometry", "mapped", "geometry"],
        ["place", "position", "mapped", "value"],
    ] {
        scene.add_wire(Wire::new(from, out, to, into));
    }
    let around = told.get("around").and_then(Value::number).unwrap_or(4.0) as usize;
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
        let shape = case.text("shape").map_or("box", |s| s);
        let mut object = Object::new(&id, Some(if shape == "apart" { "slab" } else { shape }));
        let cell = [(i % across) as f64, -((i / across) as f64)].map(|x| 2.6 * x);
        object.set("location", [cell[0], cell[1], 0.1 * (i % 3) as f64].into());
        let (turns, scales) = (list("turn"), list("scale"));
        object.set("rotation", turns[i % turns.len()].clone());
        object.set("scale", [scales[i % scales.len()].number().unwrap(); 3].into());
        if shape == "apart" {
            let mut other = Object::new(&format!("other {i}"), Some("above"));
            for name in ["location", "rotation", "scale"] {
                other.set(name, object.setting(name).unwrap().clone());
            }
            scene.set_object(&format!("other {i}"), other);
        }
        object.set("material", id.as_str().into());
        scene.set_object(&id, object);
    }

    let desk = Desk::open(|| {});
    let subject = Subject {
        lamps: vec![],
        sky: [0.0; 3],
        ..subject(&desk, &scene).1
    };
    let card = stage::card();
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    tracer.ready().unwrap();
    let view = trials::look(
        numbers(told, "from"),
        numbers(told, "to"),
        at(told, "half").number().unwrap(),
    );
    let size = numbers::<2>(told, "size").map(|x| x as u32);
    let quality = Quality {
        samples: told.get("samples").and_then(Value::number).unwrap_or(4.0) as u32,
        bounces: 1,
        ..Quality::default()
    };
    tracer.begin(&subject, false, &view, size, quality, None).unwrap();
    while !tracer.is_finished() {
        tracer.work().unwrap();
    }
    let light = tracer.light().unwrap();
    let mut off = vec![];
    for (line, number) in answers.lines().zip(0..) {
        let [name, spot, theirs] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!()
        };
        assert_eq!(cases[number / 4].map().unwrap().text("name").unwrap().as_ref(), name);
        let read = |all: &str| -> Vec<f32> { all.split(' ').map(|x| x.parse().unwrap()).collect() };
        let (spot, theirs) = (read(spot), read(theirs));
        let [x, y] = [spot[0], spot[1]].map(|x| x as usize);
        let near =
            (y - around..=y + around).flat_map(|y| (x - around..=x + around).map(move |x| y * size[0] as usize + x));
        let near: Vec<[f32; 3]> = near.map(|i| light.pixels()[i]).collect();
        let ours: [f32; 3] = std::array::from_fn(|k| near.iter().map(|p| p[k]).sum::<f32>() / near.len() as f32);
        let apart = (0..3).map(|k| (ours[k] - theirs[k]).abs()).fold(0.0, f32::max);
        if apart > limit {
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

/// Cel shading, drawn lines, things that some rays don't see, and a room behind a wall, side by side on a floor in the sun.
#[test]
fn drawn_looks_show_what_they_say() {
    let mut scene = Scene::new();
    let mut add = |id: &str, kind: &str, set: &[(&str, Value)]| {
        let set = set.iter().map(|(n, v)| ((*n).into(), v.clone())).collect();
        scene.set_node(id, Node::new(kind, set, [0.0; 2]));
    };
    add("box", "field_box", &[]);
    add("floor", "field_box", &[("size", [20.0, 20.0, 0.2].into())]);
    add("wall", "field_box", &[("size", [12.0, 0.2, 2.8].into())]);
    let two = [("colour", [0.8, 0.4, 0.2].into()), ("shade", [0.1, 0.2, 0.4].into())];
    add("cel", "look_cel", &two);
    add("white", "look_lobe", &[("colour", [0.8; 3].into())]);
    add(
        "lines",
        "look_lines",
        &[("colour", [1.0, 0.0, 0.0].into()), ("width", 30.0.into())],
    );
    add("hidden", "look_seen", &[("ray_camera", false.into())]);
    add("no shadow", "look_seen", &[("ray_shadow", false.into())]);
    add("rooms", "look_room", &[("lit", 1.0.into())]);
    add("room", "look_lobe", &[("kind", "glow".into())]);
    for to in ["lines", "hidden", "no shadow"] {
        scene.add_wire(Wire::new("white", "shader", to, "shader"));
    }
    scene.add_wire(Wire::new("rooms", "light", "room", "colour"));
    scene.set_top("settings", Value::read(r#"{"exposure": 1.0}"#).unwrap());
    let boxes = ["cel", "lines", "hidden", "no shadow"].iter().enumerate();
    let mut all: Vec<_> = boxes
        .map(|(i, look)| (*look, "box", [3.0 * i as f64 - 4.5, 0.0, 0.5]))
        .collect();
    all.extend([("white", "floor", [0.0, 0.0, -0.1]), ("room", "wall", [0.0, 5.0, 1.4])]);
    for (look, shape, at) in all {
        let mut material = Material::new(look, matter("plastic").unwrap());
        material.feed(SURFACE, Some((look, "shader")));
        scene.set_material(look, Some(material));
        let mut object = Object::new(look, Some(shape));
        object.set("location", at.into());
        object.set("material", look.into());
        scene.set_object(look, object);
    }
    let desk = Desk::open(|| {});
    let sun = |to, light| Lamp::new([light; 3], LampKind::Sun { to, wide: 0.01 });
    let one = Subject {
        sky: [0.0; 3],
        lamps: vec![sun([-0.6, -0.48, 0.64], 3.0)],
        ..subject(&desk, &scene).1
    };
    let card = stage::card();
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    tracer.ready().unwrap();
    let view = trials::look([0.0, -14.0, 6.0], [0.0, 0.0, 0.5], 0.2);
    let quality = Quality {
        samples: 4,
        bounces: 1,
        ..Quality::default()
    };
    let size = [240, 80];
    let mut drawn = |subject: &Subject| {
        tracer.begin(subject, false, &view, size, quality, None).unwrap();
        while !tracer.is_finished() {
            tracer.work().unwrap();
        }
        tracer.light().unwrap()
    };
    let light = drawn(&one);
    let at = |x: usize, y: usize| light.pixels()[y * 240 + x];
    let near = |x, y, to: [f32; 3]| (0..3).all(|k| (at(x, y)[k] - to[k]).abs() < 0.02);
    assert!(
        near(58, 41, [0.4, 0.2, 0.1]),
        "one stop is on top of it: {:?}",
        at(58, 41)
    );
    assert!(near(66, 40, [0.05, 0.1, 0.2]), "its shade: {:?}", at(66, 40));
    let lined = |x: usize, y: usize| {
        [(x, y), (x - 1, y), (x, y - 1)]
            .iter()
            .any(|&(x, y)| near(x, y, [0.5, 0.0, 0.0]))
    };
    assert!(
        lined(94, 41) && lined(100, 48) && lined(106, 41),
        "at its sides and on the floor"
    );
    assert!(at(100, 41)[1] > 0.2, "white within its lines");
    let dark = |x, y| at(x, y).iter().sum::<f32>() < 0.3;
    assert!(
        dark(73, 42) && dark(138, 46),
        "a shadow, also from what the camera doesn't see"
    );
    assert!(!dark(195, 42), "and none from what gives none");
    let room: Vec<_> = (60..180).map(|x| at(x, 14)[0]).collect();
    let (least, most) = room.iter().fold((f32::MAX, 0.0f32), |(a, b), &x| (a.min(x), b.max(x)));
    assert!(least > 0.02 && most > 3.0 * least, "sofas and walls: {least} to {most}");

    // clear things need programs of their own, and change nothing where nobody sees them
    let mut clear = one.clone();
    let far = clear.things[0]
        .place
        .map(|row| [row[0], row[1], row[2], row[3] + 500.0]);
    let glass = Principled {
        transmission_weight: 1.0,
        ..Default::default()
    };
    for color in [[1.0; 3], [0.5; 3]] {
        clear.things.push(Thing {
            place: far,
            material: clear.materials.len() as u32,
            ..clear.things[0]
        });
        let glass = Principled {
            base_color: color,
            ..glass
        };
        clear.materials.push(render::Material::new(Look::Principled(glass)));
    }
    let beside = drawn(&clear);
    let both = beside.pixels().iter().zip(light.pixels());
    let differ: Vec<_> = both.filter(|(a, b)| a != b).collect();
    // another program may round another way, and right at an edge a ray then meets what is beside it
    assert!(differ.len() < 10, "glass far away changed {differ:?}");

    // by the light of all lamps: two weak suns in one place are a strong one, and a second one from the other side lights the shade
    let mut all = Node::new("look_cel", Map::default(), [0.0; 2]);
    let set = two.into_iter().chain([("light", "all lamps".into())]);
    set.for_each(|(id, value)| all.set(id, value));
    scene.set_node("cel", all);
    let desk = Desk::open(|| {});
    let by = |lamps: Vec<Lamp>| Subject {
        sky: [0.0; 3],
        lamps,
        ..subject(&desk, &scene).1
    };
    let [first, other] = [[-0.6, -0.48, 0.64], [0.6, -0.48, 0.64]];
    let sides = [
        vec![sun(first, 3.0)], // too weak for the step
        vec![sun(first, 3.0), sun(first, 3.0)],
        vec![sun(first, 6.0), sun(other, 6.0)],
    ]
    .map(|lamps| {
        let light = drawn(&by(lamps));
        [(58, 41), (66, 40)].map(|(x, y)| light.pixels()[y * 240 + x][0])
    });
    let (lit, shade) = (0.4, 0.05);
    let wants = [[shade, shade], [lit, shade], [lit, lit]];
    let off = |(a, b): (&f32, &f32)| (a - b).abs() > 0.02;
    assert!(
        !sides.as_flattened().iter().zip(wants.as_flattened()).any(off),
        "{sides:?}"
    );
}

/// A copied thing that has what its material reads was said to lack it.
#[test]
fn copies_lack_nothing_that_they_have() {
    let mut scene = Scene::new();
    for (id, kind) in [
        ("ground", "grid"),
        ("thing", "box_mesh"),
        ("place", "value_position"),
        ("worn", "value_store"),
        ("copies", "instance_on_points"),
        ("look", "look_lobe"),
        ("wear", "value_attribute"),
    ] {
        let mut node = Node::new(kind, Map::default(), [0.0; 2]);
        if kind == "value_store" || kind == "value_attribute" {
            node.set("name", "wear".into());
        }
        scene.set_node(id, node);
    }
    let read = scene.kind_of("value_attribute").unwrap().outputs[0].id.clone();
    for (from, out, to, into) in [
        ("thing", "geometry", "worn", "geometry"),
        ("place", "position", "worn", "value"),
        ("ground", "geometry", "copies", "points"),
        ("worn", "geometry", "copies", "things"),
        ("wear", &*read, "look", "colour"),
    ] {
        scene.add_wire(Wire::new(from, out, to, into));
    }
    let mut material = Material::new("worn", matter("plastic").unwrap());
    material.feed(SURFACE, Some(("look", "shader")));
    scene.set_material("worn", Some(material));
    let mut object = Object::new("copies", Some("copies"));
    object.set("material", "worn".into());
    scene.set_object("copies", object);
    // it fails when anything is said
    let desk = Desk::open(|| {});
    let (parts, subject) = subject(&desk, &scene);
    assert!(subject.things.len() > 1);

    // and made once more it is the same for the engine, or a view would begin its picture anew
    let (results, views) = (desk.engine().results("picture"), [(Arc::default(), Tells::Lit)]);
    let first = stage::next(&desk, &Subjects::default(), &parts, &scene, &results, &views);
    let second = stage::next(&desk, &first, &parts, &scene, &results, &views);
    let [first, second] = [first, second].map(|s| s.get(&views[0]).unwrap().clone());
    assert!(Arc::ptr_eq(&first, &second));
}
