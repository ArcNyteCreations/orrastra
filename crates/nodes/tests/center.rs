// SPDX-License-Identifier: GPL-3.0-or-later
//! Where shapes balance, against what is known of them.

mod works;

use orrastra_nodes::Center;
use orrastra_scene::Scene;

use works::{Works, node, want, wire};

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
