// SPDX-License-Identifier: GPL-3.0-or-later
//! What the view shows, and what a click picks, are the same thing at the same place.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use orrastra_core::{Camera, Desk, Urgency, hall};
use orrastra_gpu::{Card, Turns};
use orrastra_nodes::{Time, Wrong};
use orrastra_scene::{Map, Name, Node, Scene, Value, Wire};
use orrastra_view::{Eye, Parts, Shown, Viewer};

/// What a scene looks like once all of it is worked out, and how many nodes that took.
fn parts(desk: &Desk, scene: &Scene, old: &Parts) -> (Parts, usize) {
    static VERSION: AtomicU64 = AtomicU64::new(1);
    let version = VERSION.fetch_add(1, Ordering::Relaxed);
    let engine = desk.engine();
    engine.want("view", version, scene, Time::first(scene), Urgency::View, Parts::wants);
    loop {
        let results = engine.results("view");
        if results.done && results.version == version {
            return (Parts::of(scene, &results, old, || Ok(())).unwrap(), results.worked);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_click_picks_what_is_seen() {
    let (parts, _) = parts(&Desk::open(|| {}), &hall(), &Parts::default());
    assert_eq!(parts.all.len(), 2406);
    assert!(parts.all.iter().all(|p| !p.partly));
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, mut viewer) = (Turns::new(&card).unwrap(), Viewer::new(&card).unwrap());
    let size = [480, 270];
    for (distance, flat) in [(26.0, false), (3.0, false), (26.0, true)] {
        let target = [-10.0, 0.0, 1.5];
        let camera = Camera {
            target,
            distance,
            flat,
            ..Camera::FIRST
        };
        let shown = Shown {
            parts: parts.clone(),
            picked: [].into(),
            eye: Eye {
                at: camera.eye(),
                axes: camera.axes(),
                half: if flat { camera.half() } else { Camera::spread() },
                flat,
            },
            colors: true,
            grid: false,
        };
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        let image = viewer.draw(&mut work, &shown, size).unwrap();
        work.send().unwrap();
        let pixels = image.read(&mut turns).unwrap();
        let (mut all, mut same) = (0, 0);
        for y in (3..size[1]).step_by(13) {
            for x in (3..size[0]).step_by(13) {
                let [w, h] = size.map(f64::from);
                let hit = |dx: f64, dy: f64| {
                    let [x, y] = [f64::from(x) + 0.5 + dx, f64::from(y) + 0.5 + dy];
                    let [from, way] = camera.ray([x / h * 2.0 - w / h, 1.0 - y / h * 2.0]);
                    parts.hit(from, way).map(|(_, p)| p.color)
                };
                let here = hit(0.0, 0.0);
                // edges are softened, so only places inside something count
                let around = [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];
                if around.iter().any(|(dx, dy)| hit(*dx, *dy) != here) {
                    continue;
                }
                let i = (y * size[0] + x) as usize * 4;
                let light = [0, 1, 2].map(|c| (f32::from(pixels[i + c]) / 255.0).powi(2));
                // light only makes an object's color brighter or darker; what is behind everything is gray
                let color = here.unwrap_or([1.0; 3]);
                let long = |v: [f32; 3]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
                let off = [0, 1, 2].map(|c| light[c] / long(light) - color[c] / long(color));
                all += 1;
                same += usize::from(long(off) < 0.03);
            }
        }
        println!("{same} of {all} places at {distance} m");
        assert!(all > 300 && same * 100 >= all * 99, "{same} of {all} places");
    }
    assert_eq!(card.mistakes(), 0);
}

/// The hall has 5,832 nodes. Changing the box a crate starts with is work for that crate and for nothing else.
#[test]
fn a_change_is_work_for_what_hangs_on_it() {
    let desk = Desk::open(|| {});
    let mut scene = hall();
    let (first, all) = parts(&desk, &scene, &Parts::default());
    let after: HashMap<Name, Name> = scene.wires().map(|w| (w.from.clone(), w.to.clone())).collect();
    let chain = |name: &Name| std::iter::successors(Some(name), |n| after.get(*n)).count();
    let (name, node) = scene.nodes().iter().find(|(name, _)| chain(name) > 2).unwrap();
    let (name, mut node, chain) = (name.clone(), (**node).clone(), chain(name));
    node.set("size", [0.5, 0.6, 0.7].into());
    scene.set_node(&name, node);
    let (then, worked) = parts(&desk, &scene, &first);
    assert!(
        all > 5000 && worked == chain,
        "{worked} of {all} for a chain of {chain}"
    );
    let same = first.all.iter().zip(then.all.iter()).filter(|(a, b)| Arc::ptr_eq(a, b));
    assert_eq!((then.all.len(), same.count()), (2406, 2405));
}

/// Shapes of every kind, moved, turned, cut and joined, and where the old app says rays meet them (tests/old-app/shapes.py).
#[test]
fn shapes_are_where_the_old_app_has_them() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/old-app/answers/shapes.json");
    let Value::Map(all) = Value::read(&std::fs::read_to_string(file).unwrap()).unwrap() else {
        panic!("not a scene");
    };
    let list = |name| all.get(name).and_then(Value::list).unwrap();
    let mut scene = Scene::new();
    for node in list("nodes") {
        let Value::Map(node) = node else { panic!("no node") };
        let Some(Value::Map(settings)) = node.get("params") else {
            panic!("no settings")
        };
        let made = Node::new(node.text("type").unwrap(), settings.clone(), [0.0; 2]);
        scene.set_node(node.text("id").unwrap(), made);
    }
    for wire in list("wires") {
        let [from, to, into] = [0, 1, 2].map(|i| wire.list().unwrap()[i].text().unwrap());
        scene.add_wire(Wire::new(from, "field", to, into));
    }
    let desk = Desk::open(|| {});
    let (mut met, mut wrong) = (0, vec![]);
    for rays in list("rays").chunk_by(|a, b| a.list().unwrap()[0] == b.list().unwrap()[0]) {
        let name = rays[0].list().unwrap()[0].text().unwrap();
        let mut one = scene.clone();
        let mut object = Map::default();
        object.set("node", Value::Text(name.into()));
        one.set_object("thing", object);
        let (parts, _) = parts(&desk, &one, &Parts::default());
        assert!(parts.all.len() == 1 && !parts.all[0].partly, "{name} is not all there");
        for ray in rays {
            let ray = ray.list().unwrap();
            let [x, y, z, a, b, c] = ray[1].numbers().unwrap();
            let (want, ours) = (ray[2].number(), parts.hit([x, y, z], [a, b, c]).map(|h| h.0));
            met += usize::from(want.is_some());
            if want.is_some() != ours.is_some() || want.zip(ours).is_some_and(|(a, b)| (a - b).abs() > 2e-5) {
                wrong.push(format!("{name}: {want:?} there, {ours:?} here"));
            }
        }
    }
    assert!(met > 200 && wrong.is_empty(), "{met} met, wrong: {wrong:#?}");
}

/// The same for each type of shape by itself, with all its settings (tests/old-app/answers/nodes).
#[test]
fn each_type_of_shape_is_as_in_the_old_app() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/old-app/answers/nodes/");
    let read = |name: &str| std::fs::read_to_string(format!("{folder}{name}")).unwrap();
    let map = |text: &str| match Value::read(text).unwrap() {
        Value::Map(map) => map,
        _ => panic!("not a case"),
    };
    let put = |scene: &mut Scene, case: &Map| {
        for (name, node) in case.map("nodes").unwrap().iter() {
            let Value::Map(node) = node else { panic!("no node") };
            let settings = node.map("params").cloned().unwrap_or_default();
            scene.set_node(name, Node::new(node.text("type").unwrap(), settings, [0.0; 2]));
        }
        for wire in case.get("wires").and_then(Value::list).unwrap_or_default() {
            let [from, to] = [0, 1].map(|i| wire.list().unwrap()[i].text().unwrap().split_once('.').unwrap());
            scene.add_wire(Wire::new(from.0, from.1, to.0, to.1));
        }
    };
    let mut sources = Scene::new();
    put(&mut sources, &map(&read("sources.json")));
    let mut thing = Map::default();
    thing.set("node", Value::Text("it".into()));
    sources.set_object("thing", thing);

    let desk = Desk::open(|| {});
    let (mut cases, mut met, mut partly, mut wrong) = (0, 0, HashMap::new(), vec![]);
    for file in ["shapes.jsonl", "moves.jsonl", "curves-and-surfaces.jsonl"] {
        for line in read(file).lines() {
            let case = map(line);
            let of = case.text("type").unwrap();
            let it = case.map("nodes").unwrap().map("it").unwrap();
            let here = orrastra_nodes::codes().any(|code| *code.of == **of);
            let later = it.get("keys").is_some() || case.get("frame").is_some() || it.get("muted").is_some();
            let field = case.map("result").and_then(|all| all.map("field"));
            let Some(rays) = field.and_then(|field| field.get("rays")).and_then(Value::list) else {
                continue;
            };
            if !here || later {
                continue; // keys are not here yet, and crates/nodes tests what is muted
            }
            let mut scene = sources.clone();
            put(&mut scene, &case);
            let (parts, _) = parts(&desk, &scene, &Parts::default());
            let name = format!("{of}, {}", case.text("name").unwrap());
            if parts.all.iter().any(|part| part.partly) {
                *partly.entry(of.to_string()).or_insert(0) += 1;
                continue;
            }
            cases += 1;
            for ray in rays {
                let ray = ray.list().unwrap();
                let [from, way] = [0, 1].map(|i| ray[i].numbers::<3>().unwrap());
                let (want, ours) = (ray[2].number(), parts.hit(from, way).map(|h| h.0));
                met += usize::from(want.is_some());
                if want.is_some() != ours.is_some() || want.zip(ours).is_some_and(|(a, b)| (a - b).abs() > 2e-5) {
                    wrong.push(format!("{name}: {want:?} there, {ours:?} here"));
                }
            }
        }
    }
    println!("{met} rays met in {cases} cases; drawn in part and marked so: {partly:?}");
    assert!(cases > 100 && wrong.is_empty(), "{wrong:#?}");
}

/// Files can hold these; one of them once took all the memory, the other never ended.
#[test]
fn shapes_made_of_themselves_do_no_harm() {
    let object = |scene: &mut Scene, node: &str| {
        let mut o = Map::default();
        o.set("node", Value::Text(node.into()));
        scene.set_object("thing", o);
    };
    let boolean = || Node::new("field_boolean", Map::default(), [0.0; 2]);
    // Each is the one before it, twice.
    let mut twice = Scene::new();
    twice.set_node("n0", Node::new("field_box", Map::default(), [0.0; 2]));
    for i in 1..60 {
        let (from, to) = (format!("n{}", i - 1), format!("n{i}"));
        twice.set_node(&to, boolean());
        twice.add_wire(Wire::new(&from, "field", &to, "a"));
        twice.add_wire(Wire::new(&from, "field", &to, "b"));
    }
    object(&mut twice, "n59");
    let mut ring = Scene::new();
    ring.set_node("box", Node::new("field_box", Map::default(), [0.0; 2]));
    ring.set_node("a", boolean());
    ring.set_node("b", boolean());
    for (from, to, into) in [("box", "a", "a"), ("b", "a", "b"), ("a", "b", "a")] {
        ring.add_wire(Wire::new(from, "field", to, into));
    }
    object(&mut ring, "a");
    let desk = Desk::open(|| {});
    let (first, _) = parts(&desk, &twice, &Parts::default());
    assert!(first.all.len() == 1 && first.all[0].partly);
    let (again, _) = parts(&desk, &twice, &first);
    assert!(Arc::ptr_eq(&first.all[0], &again.all[0]), "nothing changed");
    assert!(parts(&desk, &ring, &Parts::default()).0.all.is_empty());
    let why = desk.engine().results("view").wrong["a"].clone();
    assert_eq!(why, Wrong::Failed("Its wires go in a circle".into()));
}
