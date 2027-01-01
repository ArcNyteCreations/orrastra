// SPDX-License-Identifier: GPL-3.0-or-later
//! What brushes did stands in a scene as strokes, and the shape that comes of it.

mod works;

use orrastra_field::Gauge;
use orrastra_nodes::{Data, Results, with_tiles};
use orrastra_scene::{Map, Name, Scene, Value};
use orrastra_strokes::{Point, Stroke};
use works::{Works, node, want, wire};

/// How high it is at these places, in meters.
fn high<const N: usize>(results: &Results, node: &str, places: [[f64; 2]; N]) -> [f64; N] {
    let outcome = &results.all[&want(node)];
    let Some([Data::Field(shape)]) = outcome.data.as_deref() else {
        panic!("{node}: {:?}", outcome.wrong)
    };
    let gauge = Gauge::new(shape);
    places.map(|[x, y]| gauge.probe().hit([x, y, 2.0], [0.0, 0.0, -1.0], 4.0).unwrap().at[2])
}

/// One along X on top of a box of 1 m, as a file has it.
fn stroke(name: &str, y: f64) -> Value {
    stroke_to(name, y, 10)
}

fn stroke_to(name: &str, y: f64, last: i32) -> Value {
    let brush = orrastra_sculpt::brushes()
        .iter()
        .find(|b| b.get("name").text() == Some(name));
    let mut stroke = Stroke::new(brush.unwrap().clone());
    let point = |i: i32| Point {
        at: [0.02 * f64::from(i), y, 0.5],
        out: [0.0, 0.0, 1.0],
        radius: 0.1,
        apart: 0.02,
        pressure: 1.0,
        tilt: [0.0; 2],
        turn: 0.0,
        time: 0.0,
    };
    stroke.points = (-10..=last).map(point).collect();
    Value::Map(stroke.write()).write_short().as_str().into()
}

#[test]
fn strokes_come_and_go_and_leave_the_same() {
    let works = Works::new(4, 1 << 30, &[]);
    let with = |strokes: &[(&str, f64)], opacity: f64| {
        let mut scene = Scene::new();
        node(&mut scene, "box", "field_box", []);
        let all = strokes.iter().map(|(name, y)| ((*name).into(), stroke(name, *y)));
        let strokes = Value::Map(all.collect::<Map>());
        let settings = [("strokes", strokes), ("opacity", opacity.into())];
        node(&mut scene, "clay", "sculpt_layer", settings);
        wire(&mut scene, "box.field", "clay.field");
        // as it comes back from its file
        let scene = Scene::read(&scene.write()).unwrap();
        high(
            &works.work(&scene, ["clay"]),
            "clay",
            [[0.0, 0.0], [0.0, 0.05], [0.0, 0.2], [0.0, 0.35]],
        )
    };
    let one = with(&[("Draw", 0.0)], 1.0);
    let more = with(&[("Draw", 0.0), ("Clay", 0.2)], 1.0);
    let flat = |high: f64| (high - 0.5).abs() < 1e-9;
    assert!(one[0] > 0.51 && flat(one[2]) && flat(one[3]), "{one:?}");
    assert!(more[..2] == one[..2] && more[2] > 0.51 && flat(more[3]), "{more:?}");
    assert_eq!(with(&[("Draw", 0.0)], 1.0), one, "undo");
    assert!(with(&[], 1.0).into_iter().all(flat));
    let half = with(&[("Draw", 0.0)], 0.5);
    assert!(
        (half[0] - 0.5 - (one[0] - 0.5) / 2.0).abs() < 2e-4,
        "{half:?} of {one:?}"
    );
}

/// Every step of a stroke stayed for good, and ten minutes of sculpting filled 16 GB.
#[test]
fn old_sculpts_dont_pile_up() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut all = vec![];
    for i in 1..=200 {
        let mut scene = Scene::new();
        node(&mut scene, "box", "field_box", []);
        let strokes = Value::Map([("Draw".into(), stroke("Draw", 0.0))].into_iter().collect::<Map>());
        let settings = [("strokes", strokes), ("opacity", (f64::from(i) / 200.0).into())];
        node(&mut scene, "clay", "sculpt_layer", settings);
        wire(&mut scene, "box.field", "clay.field");
        let results = works.work(&scene, ["clay"]);
        let Some([Data::Field(shape)]) = results.all[&want("clay")].data.as_deref() else {
            panic!("no shape")
        };
        all.push(std::sync::Arc::downgrade(shape));
    }
    let left = all.iter().filter(|shape| shape.strong_count() > 0).count();
    assert!(left < 80, "{left} of 200 are still there");
}

#[test]
fn a_saved_sculpt_opens_as_it_was_and_plays_nothing() {
    let places = [[0.0, 0.0], [0.013, 0.05], [0.1, 0.17], [0.49, 0.01], [0.3, 0.3]];
    let mut scene = Scene::new();
    node(&mut scene, "box", "field_box", []);
    let all = ["Draw", "Clay", "Smooth", "Crease"];
    let all = all
        .iter()
        .zip([0.0, 0.2, 0.25, 0.42])
        .map(|(name, y)| ((*name).into(), stroke(name, y)));
    node(
        &mut scene,
        "clay",
        "sculpt_layer",
        [("strokes", Value::Map(all.collect::<Map>()))],
    );
    wire(&mut scene, "box.field", "clay.field");
    let look = |scene: &Scene| {
        let works = Works::new(4, 1 << 30, &[]);
        let results = works.work(scene, ["clay"]);
        (high(&results, "clay", places), works)
    };
    let (was, works) = look(&scene);
    let saved = with_tiles(&scene);
    drop(works);
    let opened = |change: &dyn Fn(&mut Map)| {
        let mut scene = Scene::read(&saved.write()).unwrap();
        let mut clay = orrastra_scene::Node::clone(scene.nodes().get("clay").unwrap());
        let mut tiles = clay.setting("tiles").and_then(Value::map).unwrap().clone();
        change(&mut tiles);
        clay.set("tiles", Value::Map(tiles));
        scene.set_node("clay", clay);
        scene
    };
    assert_eq!(look(&opened(&|_| {})).0, was, "to the last digit");

    // without its pages it is flat, which shows that no stroke is played
    let empty = |tiles: &mut Map| {
        tiles.set("pages", Value::Map(Map::default()));
        tiles.set("many", 0.into());
    };
    assert!(look(&opened(&empty)).0.iter().all(|high| (high - 0.5).abs() < 1e-9));
    // but a damaged page is made again from the strokes
    let damaged = |tiles: &mut Map| {
        let pages = tiles.map("pages").unwrap().iter();
        let pages = pages.map(|(name, text)| (name.clone(), text.text().unwrap()[8..].into()));
        tiles.set("pages", Value::Map(pages.collect::<Map>()));
    };
    assert_eq!(look(&opened(&damaged)).0, was);
    // also when it is one letter, or the whole page
    for at in [20, 101, 1300] {
        let letter = |tiles: &mut Map| {
            let one = |(name, text): (&Name, &Value)| {
                let mut text = text.text().unwrap().to_owned();
                let at = at % text.len();
                let other = if text.as_bytes()[at] == b'A' { "B" } else { "A" };
                text.replace_range(at..at + 1, other);
                (name.clone(), text.as_str().into())
            };
            let pages = tiles.map("pages").unwrap().iter().map(one).collect::<Map>();
            tiles.set("pages", Value::Map(pages));
        };
        assert_eq!(look(&opened(&letter)).0, was);
    }
    let missing = |tiles: &mut Map| {
        let pages = tiles.map("pages").unwrap().iter().skip(1);
        let pages = pages.map(|(name, text)| (name.clone(), text.clone())).collect::<Map>();
        tiles.set("pages", Value::Map(pages));
    };
    assert_eq!(look(&opened(&missing)).0, was);
    // another build may write the shape below down otherwise: then it is asked, and is the same
    let other_shape = |tiles: &mut Map| tiles.set("shape", "in other words".into());
    let from_another = |tiles: &mut Map| (other_shape(tiles), tiles.set("build", "another".into())).0;
    let both = |tiles: &mut Map| (empty(tiles), from_another(tiles)).0;
    assert_eq!(look(&opened(&from_another)).0, was);
    assert!((look(&opened(&both)).0[0] - 0.5).abs() < 1e-9);
    // the same build does not, so there the strokes count, however little it is
    let changed = |tiles: &mut Map| (empty(tiles), other_shape(tiles)).0;
    assert_eq!(look(&opened(&changed)).0, was);
    // and where it is another, they do too
    let mut scene = opened(&|_| {});
    node(&mut scene, "box", "field_box", [("size", [1.0, 1.0, 1.02].into())]);
    let now = look(&scene).0;
    assert!((now[4] - 0.51).abs() < 1e-9 && now[0] > 0.512, "{now:?}");
}

/// What Project did goes along with the shape that it goes onto, is saved, and stays when that shape is gone.
#[test]
fn what_was_projected_is_saved_and_outlives_its_target() {
    let scene = |up: f64, is_there: bool| {
        let mut scene = Scene::new();
        node(&mut scene, "box", "field_box", []);
        let all = Value::Map([("one".into(), stroke("Project", 0.0))].into_iter().collect::<Map>());
        node(&mut scene, "clay", "sculpt_layer", [("strokes", all)]);
        wire(&mut scene, "box.field", "clay.field");
        if is_there {
            node(&mut scene, "other", "field_box", [("center", [0.0, 0.0, up].into())]);
            wire(&mut scene, "other.field", "clay.onto");
        }
        scene
    };
    let look = |works: &Works, scene: &Scene| high(&works.work(scene, ["clay"]), "clay", [[0.0, 0.0]])[0];
    let same = |is: f64, should: f64| assert!((is - should).abs() < 2e-4, "{is}, not {should}");
    let works = Works::new(4, 1 << 30, &[]);
    same(look(&works, &scene(0.02, true)), 0.52);
    let whole = scene(0.03, true);
    let was = look(&works, &whole);
    same(was, 0.53);
    let tiles = with_tiles(&whole)
        .nodes()
        .get("clay")
        .unwrap()
        .setting("tiles")
        .unwrap()
        .clone();
    same(look(&works, &scene(0.0, false)), 0.53);
    drop(works);

    let opened = |up: f64, is_there: bool, tiles: &Value| {
        // another id, as what is kept of the one above is still there
        let text = scene(up, is_there).write().replace("clay", "clay2");
        let mut scene = Scene::read(&text).unwrap();
        let mut clay = orrastra_scene::Node::clone(scene.nodes().get("clay2").unwrap());
        clay.set("tiles", tiles.clone());
        scene.set_node("clay2", clay);
        let works = Works::new(4, 1 << 30, &[]);
        high(&works.work(&scene, ["clay2"]), "clay2", [[0.0, 0.0]])[0]
    };
    assert_eq!(opened(0.0, false, &tiles), was);
    assert_eq!(opened(0.03, true, &tiles), was);
    same(opened(0.02, true, &tiles), 0.52);
}

/// A stroke that goes on past a box meets nothing there. When a second box is joined, it does.
#[test]
fn a_saved_sculpt_goes_by_the_shape_it_lies_on() {
    let places = [[0.0, 0.0], [1.3, 0.0], [1.6, 0.0]];
    let along = Value::Map(
        [("one".into(), stroke_to("Draw", 0.0, 90))]
            .into_iter()
            .collect::<Map>(),
    );
    let mut scene = Scene::new();
    node(&mut scene, "box", "field_box", []);
    node(&mut scene, "second", "field_box", [("center", [1.5, 0.0, 0.0].into())]);
    node(&mut scene, "both", "field_boolean", []);
    wire(&mut scene, "box.field", "both.a");
    wire(&mut scene, "second.field", "both.b");
    for (id, on) in [("more", "both"), ("less", "box")] {
        node(&mut scene, id, "sculpt_layer", [("strokes", along.clone())]);
        wire(&mut scene, &format!("{on}.field"), &format!("{id}.field"));
    }
    let look = |scene: &Scene| {
        let works = Works::new(4, 1 << 30, &[]);
        let more = high(&works.work(scene, ["more"]), "more", places);
        let less = high(&works.work(scene, ["less"]), "less", [places[0]]);
        (more, less, works)
    };
    let (more, less, works) = look(&scene);
    assert!(more.iter().all(|high| *high > 0.51), "{more:?}");
    // two with the same strokes on other shapes
    let saved = Scene::read(&with_tiles(&scene).write()).unwrap();
    drop(works);
    let (is_more, is_less, works) = look(&saved);
    assert_eq!((is_more, is_less), (more, less));
    drop(works);
    // the one on the first box gets the second too
    let mut joined = saved.clone();
    let tiles = |scene: &Scene, id: &str| scene.nodes().get(id).unwrap().setting("tiles").unwrap().clone();
    let mut node = orrastra_scene::Node::clone(joined.nodes().get("more").unwrap());
    assert!(tiles(&saved, "less") != tiles(&saved, "more"));
    node.set("tiles", tiles(&saved, "less"));
    joined.set_node("more", node);
    assert_eq!(look(&joined).0, more);
    // and without strokes nothing is left of them in the file
    let mut none = saved;
    let mut node = orrastra_scene::Node::clone(none.nodes().get("more").unwrap());
    node.set("strokes", Value::Map(Map::default()));
    none.set_node("more", node);
    let none = with_tiles(&none);
    assert!(tiles(&none, "more").map().unwrap().iter().next().is_none());
}

/// A dab of the old app lifts the surface by 0.04 of its radius, times strength and falloff.
#[test]
fn a_sculpt_of_the_old_app_has_its_old_shape() {
    let scene = include_str!("../../../tests/old-app/answers/scenes/sculpted.scene.json");
    let scene = Scene::read(scene).unwrap();
    let works = Works::new(4, 1 << 30, &[]);
    let results = works.work(&scene, ["ball_sculpt1", "ball"]);
    let places = [[0.0, 0.0], [0.005, 0.0], [0.01, 0.0], [0.0, 0.015], [-0.02, 0.0]];
    let (was, is) = (high(&results, "ball", places), high(&results, "ball_sculpt1", places));
    for (k, [x, y]) in places.into_iter().enumerate() {
        let from = |dab: f64| {
            let far = ((x - dab).powi(2) + y * y + (was[k] - 0.1).powi(2)).sqrt() / 0.03;
            1.0 - far * far * (3.0 - 2.0 * far)
        };
        let old = 0.04 * 0.03 * 0.8 * (from(0.0) + from(0.01));
        assert!(
            (is[k] - was[k] - old).abs() < 1e-4,
            "{} instead of {old}",
            is[k] - was[k]
        );
    }
}
