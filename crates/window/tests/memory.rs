// SPDX-License-Identifier: GPL-3.0-or-later
//! Memory and disk in the window: what a person sees of them and sets.

mod stage;

use orrastra_core::{Desk, Folders, Start};
use orrastra_scene::{Map, Node, Object, Scene, Wire};
use stage::{Camera, Stage};

/// A grid of a million points that are moved, on an object, and a small one.
fn heavy() -> Scene {
    let mut scene = Scene::new();
    for (name, side) in [("Big Field", 1000), ("Small Field", 300)] {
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
    orrastra_scene::save(&heavy(), &file, orrastra_scene::How::default()).unwrap();
    let folders = Folders {
        person: folder.path().join("person"),
        local: folder.path().join("local"),
    };
    let mut s = Stage::of(Desk::open_in(Some(folders.clone()), Start::default(), || {}));
    s.window
        .desk()
        .run("load_scene", [("path", file.to_str().unwrap().into())]);
    s.until(|n| n.scene.objects().len() == 2);

    s.click_on("Memory and Disk");
    for (field, gb) in [
        ("Memory Limit", "0.75"),
        ("Disk Limit", "10 GB*2"),
        ("Graphics Card Limit", "0.5"),
    ] {
        s.click_on(field);
        s.key("Ctrl+A");
        s.write(gb);
        s.key("Return");
    }
    let limits = |desk: &Desk| (desk.use_now().most_memory, desk.use_now().most_disk);
    let desk = s.window.desk().clone();
    s.until(|_| limits(&desk) == (3 << 28, 20 << 30)); // a moment later
    let mut camera = Camera::new(&s);
    camera.take(&mut s);
    camera.save(&mut s, "memory"); // the box shows what the picture before took
    assert_eq!(desk.card_memory().use_now().most, 1 << 29);
    // a million points of twelve bytes are 11 MB
    s.click_on("Big Field: Set Position, 11 MB");
    s.until(|n| n.picked.len() == 1);
    let now = s.now();
    assert_eq!((&*now.picked[0], &*now.nodes[0]), ("Big Field", "Big Field moved"));
    s.window.desk().close();

    let next = Desk::open_in(Some(folders), Start::default(), || {});
    assert_eq!(limits(&next), (3 << 28, 20 << 30));
    next.close();
}
