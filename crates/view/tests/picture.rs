// SPDX-License-Identifier: GPL-3.0-or-later
//! What the view shows, and what a click picks, are the same thing at the same place.

use std::sync::Arc;
use std::time::Duration;

use orrastra_core::{Camera, hall};
use orrastra_gpu::{Card, Turns};
use orrastra_scene::{Map, Node, Scene, Value, Wire};
use orrastra_view::{Eye, Parts, Shown, Viewer};

#[test]
fn a_click_picks_what_is_seen() {
    let parts = Parts::of(&hall(), &Parts::default(), || Ok(())).unwrap();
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
                    parts.hit(from, way).map(|p| p.color)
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

/// Files can hold these; one of them once took all the memory, the other never ended.
#[test]
fn shapes_made_of_themselves_are_drawn_in_part() {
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
    for scene in [twice, ring] {
        let parts = Parts::of(&scene, &Parts::default(), || Ok(())).unwrap();
        assert!(parts.all.len() == 1 && parts.all[0].partly);
        let again = Parts::of(&scene, &parts, || Ok(())).unwrap();
        assert!(Arc::ptr_eq(&parts.all[0], &again.all[0]), "nothing changed");
    }
}
