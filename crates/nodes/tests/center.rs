// SPDX-License-Identifier: GPL-3.0-or-later
//! Where shapes balance and what they weigh, against what is known of them.

mod works;

use std::sync::Arc;

use orrastra_geometry::copies::Turn;
use orrastra_geometry::{Column, Cuts, Geometry};
use orrastra_nodes::{Center, Data, Measure};
use orrastra_scene::{Material, Object, Scene, Value, matter};

use works::{Works, geometry, node, want, wire};

#[test]
fn shapes_balance_where_they_should() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    let far = [3000.0, 0.0, 0.0];
    let cone = [
        ("bottom_radius", 1.0.into()),
        ("top_radius", 0.0001.into()),
        ("height", 1.0.into()),
    ];
    node(&mut scene, "cone", "field_cone", cone);
    node(&mut scene, "far", "field_transform", [("translate", far.into())]);
    node(&mut scene, "faces", "box_mesh", [("center", [1.0, 2.0, 3.0].into())]);
    node(&mut scene, "sheet", "grid", [("size", [2.0, 1.0, 0.0].into())]);
    node(&mut scene, "line", "line", [("length", 2.0.into())]);
    node(&mut scene, "endless", "field_half_space", []);
    wire(&mut scene, "cone.field", "far.field");
    let results = works.work(&scene, ["cone", "far", "faces", "sheet", "line", "endless"]);
    let bench = works.bench();
    let of = |name: &str, center: Center| {
        let data = results.all[&want(name)].data.clone().unwrap();
        center.of(&data[0], &bench).map_err(|e| e.to_string())
    };
    // a quarter of the way up; its skin is a disk at the bottom and a mantle that is the root of 2 as big, a third of the way up
    let mantle = 2f64.sqrt() / (1.0 + 2f64.sqrt()) / 3.0;
    for (name, center, is) in [
        ("cone", Center::Volume, [0.0, 0.0, -0.25]),
        ("cone", Center::Surface, [0.0, 0.0, mantle - 0.5]),
        ("far", Center::Volume, [3000.0, 0.0, -0.25]),
        ("faces", Center::Volume, [1.0, 2.0, 3.0]),
        ("faces", Center::Median, [1.0, 2.0, 3.0]),
        ("sheet", Center::Surface, [0.0; 3]),
    ] {
        let made = of(name, center).unwrap();
        let off = (0..3).map(|k| (made[k] - is[k]).abs()).fold(0.0, f64::max);
        assert!(off < 2e-4, "{name}, {center:?}: {made:?}, not {is:?}");
    }
    // it says so instead of giving something else
    for (name, center, why) in [
        ("sheet", Center::Volume, "don't close"),
        ("line", Center::Surface, "no faces"),
        ("cone", Center::Median, "no points"),
        ("endless", Center::Volume, "without an end"),
    ] {
        let said = of(name, center).unwrap_err();
        assert!(said.contains(why), "{name}, {center:?}: {said}");
    }
}

/// Beside a corner in a swept bar the value is as good as 0 over a long stretch, and each step of a line there seemed to go through a
/// surface: such a bar took minutes, on all cores, as soon as it was picked.
#[test]
fn a_bar_around_a_corner_is_measured_quickly() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    let bar = [
        ("points", "[[0,0,0],[1,0,0],[1,1,0]]".into()),
        ("type", "poly".into()),
        ("profile", "rect".into()),
        ("width", 0.2.into()),
        ("height", 0.3.into()),
        ("round", 0.0.into()),
        ("caps", "flat".into()),
    ];
    node(&mut scene, "bar", "field_spline", bar);
    let results = works.work(&scene, ["bar"]);
    let data = results.all[&want("bar")].data.clone().unwrap();
    let began = std::time::Instant::now();
    let still = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let volume = Measure::of(&data[0], &still, &works.bench()).unwrap().volume();
    assert!(volume > 0.05 && volume < 0.15, "{volume}");
    assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    println!("{volume} in {:?}", began.elapsed());
}

/// Weights against what is known: a ball, a plate, a hollow box, one that is squeezed, one of two things, and what has no inside.
#[test]
fn things_weigh_what_they_should() {
    let works = Works::new(4, 1 << 30, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "ball", "field_sphere", [("radius", 0.5.into())]);
    node(&mut scene, "plate", "field_box", [("size", [2.0, 1.0, 0.0001].into())]);
    node(
        &mut scene,
        "sheet_of_40",
        "field_box",
        [("size", [0.0005, 0.5, 0.5].into())],
    );
    let row = [("count", 40.into()), ("step", [0.025, 0.0, 0.0].into())];
    node(&mut scene, "cooler", "field_array", row);
    wire(&mut scene, "sheet_of_40.field", "cooler.field");
    node(&mut scene, "faces", "box_mesh", []);
    node(&mut scene, "sheet", "grid", [("size", [2.0, 1.0, 0.0].into())]);
    node(&mut scene, "endless", "field_half_space", []);
    for (name, stuff, x) in [("steel", "steel", 0.0), ("oak", "oak", 1.0)] {
        let cube = format!("{name}_cube");
        node(
            &mut scene,
            &cube,
            "field_box",
            [("size", [1.0; 3].into()), ("center", [x, 0.0, 0.0].into())],
        );
        node(&mut scene, name, "field_material", [("material", stuff.into())]);
        wire(&mut scene, &format!("{cube}.field"), &format!("{name}.field"));
    }
    node(&mut scene, "both", "field_boolean", [("mode", "union".into())]);
    wire(&mut scene, "steel.field", "both.a");
    wire(&mut scene, "oak.field", "both.b");
    let shapes = ["ball", "plate", "cooler", "faces", "sheet", "endless", "both"];
    let results = works.work(&scene, shapes);
    let bench = works.bench();
    scene.set_material("m", Some(Material::new("Steel", matter("steel").unwrap())));
    let weigh = |shape: &str, size: [f64; 3], settings: &[(&str, Value)]| {
        let mut object = Object::new(shape, Some(shape));
        settings
            .iter()
            .for_each(|(name, value)| object.set(name, value.clone()));
        let turn = std::array::from_fn(|r| std::array::from_fn(|c| if r == c { size[r] } else { 0.0 }));
        let measure = || {
            let data = results.all[&want(shape)].data.clone().unwrap();
            Ok(Measure::of(&data[0], &turn, &bench)?.into())
        };
        orrastra_nodes::weight(&scene, &object, measure).map_err(|e| e.to_string())
    };
    let steel = || ("material", Value::from("m"));
    let hollow = |wall: f64| vec![steel(), ("weigh", "HOLLOW".into()), ("wall", wall.into())];
    let ball = std::f64::consts::PI / 6.0;
    for (shape, size, settings, is) in [
        ("ball", [1.0; 3], vec![steel()], ball * 7850.0),
        ("ball", [2.0, -0.5, 3.0], vec![steel()], ball * 3.0 * 7850.0),
        ("ball", [1.0; 3], hollow(0.001), 6.0 * ball * 0.001 * 7850.0),
        ("ball", [1.0; 3], hollow(9.0), ball * 7850.0), // no more than solid
        ("ball", [1.0; 3], vec![], ball * 1050.0),      // the usual one: plastic
        ("plate", [1.0; 3], vec![steel()], 1.57),       // thinner than anything a grid of cells would see
        ("plate", [2.0, 1.0, 1.0], hollow(0.00001), 8.0 * 0.00001 * 7850.0),
        ("cooler", [1.0; 3], vec![steel()], 40.0 * 0.0005 * 0.25 * 7850.0), // a line through all of its walls
        ("faces", [1.0, 1.0, -2.0], vec![steel()], 15700.0),
        ("sheet", [1.0, 3.0, 1.0], hollow(0.002), 6.0 * 0.002 * 7850.0),
        (
            "sheet",
            [1.0; 3],
            vec![("weigh", "TYPED".into()), ("weight", 12.5.into())],
            12.5,
        ),
        ("both", [1.0; 3], vec![], 7850.0 + 750.0), // each part as the shape says
        ("both", [1.0; 3], vec![steel()], 7850.0 + 750.0), // also in an object with a material
    ] {
        let weight = weigh(shape, size, &settings).unwrap();
        let kg = weight.kilos;
        assert!(!weight.about, "{shape} is easy to measure");
        assert!(
            (kg / is - 1.0).abs() < 0.005,
            "{shape} {size:?} {settings:?}: {kg} kg, not {is}"
        );
    }
    assert!(weigh("sheet", [1.0; 3], &[]).unwrap_err().contains("Hollow"));
    assert!(weigh("endless", [1.0; 3], &[]).unwrap_err().contains("without an end"));
    // and it balances nearer to the steel
    let data = results.all[&want("both")].data.clone().unwrap();
    let object = Object::new("both", Some("both"));
    let middle = orrastra_nodes::balance(&scene, &object, &data[0], &bench)
        .unwrap()
        .unwrap();
    assert!((middle[0] - 750.0 / 8600.0).abs() < 0.002, "{middle:?}");
}

/// A mesh of copies is measured without making them real. Made real it has to come to the same: mirrored, stretched, squeezed all
/// together, copies of copies, and with one that is open.
#[test]
fn copies_weigh_what_they_would_as_one_mesh() {
    let works = Works::new(4, 1 << 30, &[]);
    let bench = works.bench();
    let mut scene = Scene::new();
    node(&mut scene, "box", "box_mesh", [("size", [1.0, 0.5, 2.0].into())]);
    node(&mut scene, "sheet", "grid", [("size", [2.0, 1.0, 0.0].into())]);
    let results = works.work(&scene, ["box", "sheet"]);
    let thing = |name: &str| geometry(&results, name).clone();
    let copies = |things: Vec<Arc<Geometry>>, turns: &[Turn]| {
        let many = turns.len();
        let cuts = Cuts::even(many as u64);
        let place = (0..3 * many).map(|i| (i * i % 11) as f32).collect();
        let points = Geometry::points(Column::from_vec(&bench, &cuts, 3, place).unwrap(), cuts);
        let which = (0..many).map(|i| (i % things.len()) as i64).collect();
        Arc::new(points.standing_for(&bench, things, which, turns).unwrap())
    };
    let turned = [[0.0, -2.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]];
    let mirrored = [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let stretched = [[1.0, 0.3, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, -0.5]];
    let inner = copies(vec![thing("box")], &[turned, mirrored, stretched]);
    let deep = copies(vec![inner.clone(), thing("box")], &[mirrored, stretched, turned]);
    let open = copies(vec![inner.clone(), thing("sheet")], &[turned, turned]);
    let squeezed = [[1.0, 0.0, 0.0], [0.0, -4.0, 0.0], [0.0, 0.5, 1.0]];
    for (geometry, is_open) in [(inner, false), (deep, false), (open, true)] {
        let real = Arc::new(geometry.real(&bench).unwrap());
        for turn in [turned, squeezed] {
            let [a, b] = [&geometry, &real].map(|g| Measure::of(&Data::Geometry(g.clone()), &turn, &bench).unwrap());
            assert_eq!((a.open.is_some(), b.open.is_some()), (is_open, is_open));
            let near = |a: f64, b: f64| (a - b).abs() < 1e-4 * (1.0 + b.abs());
            assert!(near(a.area(), b.area()), "{a:?} {b:?}");
            // what is open has no volume
            let same = |k: usize| near(a.portions[0].moment[k], b.portions[0].moment[k]);
            assert!(
                is_open || near(a.volume(), b.volume()) && (0..3).all(same),
                "{a:?} {b:?}"
            );
            assert!(is_open || b.volume() > 1.0);
        }
    }
}
