// SPDX-License-Identifier: GPL-3.0-or-later
//! Memory and disk in the window: what a person sees of them and sets.

#[allow(dead_code)] // it is made for the other tests
mod stage;

use orrastra_core::Desk;
use orrastra_scene::{Map, Node, Object, Scene, Wire};
use stage::{Camera, Stage};

/// A grid of four million points that are moved, on an object, and a small one.
fn heavy() -> Scene {
    let mut scene = Scene::new();
    for (name, side) in [("Big Field", 2000), ("Small Field", 300)] {
        let grid: Map = [("rows".into(), side.into()), ("columns".into(), side.into())]
            .into_iter()
            .collect();
        let move_by: Map = [("offset".into(), [0.0, 0.0, 1.0].into())].into_iter().collect();
        let (from, to) = (format!("{name} grid"), format!("{name} moved"));
        scene.set_node(&from, Node::new("grid", grid, [0.0; 2]));
        scene.set_node(&to, Node::new("value_position_set", move_by, [200.0, 0.0]));
        scene.add_wire(Wire::new(&from, "geometry", &to, "geometry"));
        scene.set_object(name, Object::new(name, Some(&to)));
    }
    scene
}

#[test]
fn a_person_sees_what_takes_the_most_and_sets_how_much_there_may_be() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("heavy.orrastra");
    orrastra_scene::save(&heavy(), &file, None).unwrap();
    let local = folder.path().join("local");
    let mut s = Stage::of(Desk::open_in(Some(&local), || {}));
    s.window
        .desk()
        .run("load_scene", [("path", file.to_str().unwrap().into())]);
    s.until(|n| n.scene.objects().len() == 2);

    s.click_on("Memory and Disk");
    for (field, gb) in [("Memory limit", "0.75"), ("Disk limit", "20")] {
        s.click_on(field);
        s.key("Ctrl+A");
        s.write(gb);
        s.key("Return");
    }
    s.until(|_| true);
    let used = s.window.desk().use_now();
    assert_eq!((used.most_memory, used.most_disk), (3 << 28, 20 << 30));
    let mut camera = Camera::new(&s);
    camera.save(&mut s, "memory");
    // four million points of twelve bytes are 46 MB
    s.click_on("Big Field: Set Position, 46 MB");
    s.until(|n| n.picked.len() == 1);
    let now = s.now();
    assert_eq!((&*now.picked[0], &*now.nodes[0]), ("Big Field", "Big Field moved"));
    s.window.desk().close();

    let next = Desk::open_in(Some(&local), || {});
    assert_eq!((next.limits().memory, next.limits().disk), (3 << 28, 20 << 30));
    next.close();
}
