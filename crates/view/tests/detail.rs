// SPDX-License-Identifier: GPL-3.0-or-later
//! More is seen than the card has room for: it looks the same as if there were room, as far as pixels can show it.

mod stage;

use std::sync::Arc;

use orrastra_core::{Camera, Desk};
use orrastra_gpu::{Card, Turns};
use orrastra_store::CardMemory;
use orrastra_view::{Parts, Viewer};
use stage::{made, pixels, seen, wired};

/// Rough ground of 320,000 triangles, and 20,000 rough rocks of 7,200 on it: 145 million, and more in the picture than its pixels.
fn rocks() -> orrastra_scene::Scene {
    let nodes = [
        (
            "flat",
            "grid",
            r#"{"size": [200, 200, 0], "rows": 401, "columns": 401}"#,
        ),
        (
            "ground",
            "point_noise",
            r#"{"attribute": "P", "how": "add", "kind": "vector", "strength": 2, "size": 20}"#,
        ),
        ("ball", "sphere_mesh", r#"{"radius": 0.4, "rows": 61, "columns": 60}"#),
        (
            "rock",
            "point_noise",
            r#"{"attribute": "P", "how": "add", "kind": "vector", "strength": 0.1, "size": 0.5}"#,
        ),
        (
            "places",
            "grid",
            r#"{"size": [198, 198, 0], "rows": 141, "columns": 142}"#,
        ),
        (
            "rocks",
            "instance_on_points",
            r#"{"random_turn": 180, "random_size": 0.5}"#,
        ),
        ("all", "merge_geometry", "{}"),
    ];
    let wires = [
        "flat.geometry ground.geometry",
        "ball.geometry rock.geometry",
        "places.geometry rocks.points",
        "rock.geometry rocks.things",
        "ground.geometry all.geometry",
        "rocks.geometry all.geometry",
    ];
    wired(&nodes, &wires)
}

#[test]
fn it_looks_the_same_with_little_room() {
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let parts = made(&desk, &rocks(), &Parts::default()).0;
    let mut turns = Turns::new(&card).unwrap();
    let mut much = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
    const ROOM: u64 = 4 << 20;
    let room = CardMemory::new(ROOM);
    let mut little = Viewer::new(&card, desk.jobs(), room.share()).unwrap();
    let size = [480, 270];
    // from above, where the ground is behind everything
    let views = [(80.0, 1.5), (20.0, 1.0), (3.0, 0.9), (20.0, 1.0)];
    let mut before: Vec<Vec<u8>> = vec![];
    for (distance, tilt) in views {
        let mut camera = Camera::FIRST;
        (camera.distance, camera.tilt) = (distance, tilt);
        let shown = seen(&parts, &camera);
        let all = pixels(1, &mut turns, &mut much, &shown, size);
        let few = pixels(1, &mut turns, &mut little, &shown, size);
        for (name, picture) in [("much", &all), ("little", &few)] {
            // the ground is brown, what is behind it gray
            let gaps = picture
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0].abs_diff(p[2]) < 8)
                .count();
            assert_eq!(
                gaps, 0,
                "nothing shows through the ground at {distance} m with {name} room"
            );
        }
        let off = |a: &[u8; 4], b: &[u8; 4]| (0..3).any(|k| a[k].abs_diff(b[k]) > 40);
        let (a, b) = (all.as_chunks::<4>().0, few.as_chunks::<4>().0);
        let others = a.iter().zip(b).filter(|(a, b)| off(a, b)).count() as f64 / a.len() as f64;
        assert!(others < 0.005, "{others} of the picture differs at {distance} m");
        let used = room.use_now();
        assert!(used.taken <= ROOM && used.left_out == 0, "{used:?}");
        assert_eq!(desk.card_memory().use_now().coarse, 1.0);
        before.push(few);
    }
    assert!(before[1] == before[3], "at rest it doesn't matter where the camera was");
    assert_eq!(card.mistakes(), 0);
}
