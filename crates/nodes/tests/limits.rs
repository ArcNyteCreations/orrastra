// SPDX-License-Identifier: GPL-3.0-or-later
//! What asks for far too much is refused in words, soon. It ended the program, or took all the memory of the computer.

mod works;

use orrastra_nodes::Wrong;
use orrastra_scene::Scene;
use works::{Works, node, want, wire};

#[test]
fn far_too_much_is_said_in_words() {
    let works = Works::new(4, 1 << 28, &[]);
    let mut scene = Scene::new();
    for (name, size) in [("tiny", 1e-9), ("none", 0.0)] {
        node(&mut scene, name, "value_number", [("number", size.into())]);
    }
    for (name, setting, by, size) in [
        ("offset", "thicker", 1000.0, "tiny"),
        ("bevel", "edge", 1000.0, "tiny"),
        ("shear", "slant", 1e12, ""),
        ("size", "deep", 0.1, "none"),
    ] {
        let settings = [("text", "Orrastra".into()), (setting, by.into())];
        node(&mut scene, name, "text_shape", settings);
        if !size.is_empty() {
            wire(&mut scene, &format!("{size}.value"), &format!("{name}.size"));
        }
    }
    // much more surface than the box around it has
    node(&mut scene, "lattice", "field_lattice", []);
    let bounds = [("bounds_min", [-1.0; 3].into()), ("bounds_max", [1.0; 3].into())];
    let [low, high] = bounds;
    let settings = [("resolution", 256.0.into()), ("bounds", "box".into()), low, high];
    node(&mut scene, "mesh", "field_to_mesh", settings);
    let settings = [("filter", "fillet".into()), ("radius", 0.05.into())];
    node(&mut scene, "fillet", "field_filter", settings);
    wire(&mut scene, "lattice.field", "mesh.field");
    wire(&mut scene, "lattice.field", "fillet.field");
    // a curve carried along itself
    node(&mut scene, "curve", "line", [("points", 100_000.into())]);
    node(&mut scene, "tube", "curve_tube", []);
    wire(&mut scene, "curve.geometry", "tube.geometry");
    wire(&mut scene, "curve.geometry", "tube.outline");

    let all = ["offset", "bevel", "shear", "size", "mesh", "fillet", "tube"];
    let results = works.work(&scene, all);
    for (name, words) in all.into_iter().zip([
        "Offset is far too big",
        "Bevel Depth is far too big",
        "Shear is far too big",
        "needs one above 0",
        "of memory at once",
        "of memory at once",
        "10000000000 points",
    ]) {
        let wrong = &results.all[&want(name)].wrong;
        assert!(
            matches!(wrong, Some(Wrong::Failed(why)) if why.contains(words)),
            "{name}: {wrong:?}"
        );
    }
}

#[test]
fn a_count_that_nobody_can_type_is_refused() {
    let works = Works::new(4, 1 << 28, &[]);
    let mut scene = Scene::new();
    node(&mut scene, "most", "sphere_mesh", [("rows", i64::MAX.into())]);
    node(&mut scene, "least", "sphere_mesh", [("rows", i64::MIN.into())]);
    let results = works.work(&scene, ["most", "least"]);
    for (name, words) in [("most", "at most"), ("least", "at least")] {
        let wrong = &results.all[&want(name)].wrong;
        assert!(
            matches!(wrong, Some(Wrong::Failed(why)) if why.contains(words)),
            "{name}: {wrong:?}"
        );
    }
}
