// SPDX-License-Identifier: GPL-3.0-or-later
//! More is seen than the card has room for, or than the memory: it looks the same as if there were room, as far as pixels can show it.

mod stage;

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Camera, Desk, Preferences, Urgency};
use orrastra_gpu::{Card, Turns};
use orrastra_nodes::Time;
use orrastra_store::CardMemory;
use orrastra_view::{Parts, Surfaces, Viewer};
use stage::{in_a_job, made, of, pixels, seen, wired};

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

    // most of it goes to the disk, and what is seen comes back from there
    desk.prefer([Preferences::set("memory_limit", 0.5.into())]);
    let since = Instant::now();
    while desk.use_now().most_memory > 1 << 29 {
        assert!(since.elapsed().as_secs() < 20);
        std::thread::sleep(Duration::from_millis(10));
    }
    const MANY: usize = 64 << 20;
    let _others = in_a_job(&desk, |bench| {
        let blocks = (1..=8).map(|i| bench.store.put(&vec![i as u8; MANY]));
        blocks.collect::<Result<Vec<_>, _>>()
    });
    assert!(desk.use_now().disk > 1 << 20, "{:?}", desk.use_now());
    let mut anew = Viewer::new(&card, desk.jobs(), room.share()).unwrap();
    drop(little);
    let mut camera = Camera::FIRST;
    (camera.distance, camera.tilt) = views[1];
    let from_disk = pixels(1, &mut turns, &mut anew, &seen(&parts, &camera), size);
    assert!(from_disk == before[1], "the same when it comes from the disk");
    assert_eq!(card.mistakes(), 0);
}

/// Far away a crowd is drawn with a few of its copies, and larger ones: it covers as much ground, and is as bright, as all of them.
#[test]
fn a_crowd_looks_as_dense_from_far_away() {
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let nodes = [
        ("box", "box_mesh", r#"{"size": [0.5, 0.5, 0.5]}"#),
        ("ground", "grid", r#"{"size": [400, 400, 0], "rows": 9, "columns": 9}"#),
        (
            "places",
            "grid",
            r#"{"size": [400, 400, 0], "rows": 400, "columns": 400}"#,
        ),
        (
            "crowd",
            "instance_on_points",
            r#"{"random_turn": 180, "random_size": 0.5}"#,
        ),
        ("all", "merge_geometry", "{}"),
    ];
    let wires = [
        "places.geometry crowd.points",
        "box.geometry crowd.things",
        "ground.geometry all.geometry",
        "crowd.geometry all.geometry",
    ];
    let parts = made(&desk, &wired(&nodes, &wires), &Parts::default()).0;
    let mut turns = Turns::new(&card).unwrap();
    let mut camera = Camera::FIRST;
    (camera.distance, camera.tilt) = (300.0, 0.5);
    let shown = seen(&parts, &camera);
    const SMALL: [usize; 2] = [320, 180];
    // so many times as large it has all the detail; how bright each of 8 x 4 fields is
    let mut fields = |larger: usize, room: u64| -> Vec<f64> {
        let room = CardMemory::new(room);
        let mut viewer = Viewer::new(&card, desk.jobs(), room.share()).unwrap();
        let size = SMALL.map(|s| (s * larger) as u32);
        let picture = pixels(1, &mut turns, &mut viewer, &shown, size);
        let mut fields = vec![0.0; 8 * 4];
        let [wide, high] = [40 * larger, 45 * larger];
        for (i, p) in picture.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % size[0] as usize, i / size[0] as usize);
            fields[y / high * 8 + x / wide] += f64::from(p[0]) / (wide * high) as f64;
        }
        fields
    };
    let real = fields(5, 1 << 30);
    for (room, most) in [(1 << 30, 5.0), (4 << 20, 8.0)] {
        let far = fields(1, room);
        let off = real.iter().zip(&far).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(
            off < most,
            "with {room} bytes a part of it is {off} of 255 brighter or darker"
        );
    }
}

/// A hand drags a number, and each value is there before what the last one gave is ready to be drawn. It still sees something.
#[test]
fn a_drag_shows_what_is_ready_so_far() {
    let desk = Desk::open(|| {});
    let grid = |size: u32| {
        let settings = format!(r#"{{"size": [{size}, 1, 0], "rows": 300, "columns": 300}}"#);
        wired(&[("grid", "grid", &settings)], &[])
    };
    let wide = |parts: &Parts| Parts::bounds(parts.all.iter()).unwrap().1[0] * 2.0;
    let results = |scene: &orrastra_scene::Scene, version: u64| {
        let (engine, time) = (desk.engine(), Time::first(scene));
        engine.want("view", version, scene, time, Urgency::View, move |scene| {
            Parts::wants(scene, time)
        });
        loop {
            let results = engine.results("view");
            if results.done && results.version == version {
                return results;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let mut shown = Parts::default();
    let mut surfaces = Arc::<Surfaces>::default();
    for size in 1..6 {
        let (scene, version) = (grid(size), 1000 + u64::from(size));
        let results = results(&scene, version);
        shown = of(&desk, &scene, version, results.time, &results, &surfaces, &shown);
        if size > 1 {
            assert_eq!(wide(&shown).round(), f64::from(size - 1), "the value before is shown");
        }
        assert!(surfaces.lack(&shown, true));
        let parts = shown.clone();
        surfaces = Arc::new(in_a_job(&desk, move |bench| surfaces.more(&parts, bench)));
        if size == 1 {
            shown = of(&desk, &scene, version, results.time, &results, &surfaces, &shown);
        }
    }
}

/// The values of a number that is dragged, as shapes that take several pictures to get to the card.
fn dragged(desk: &Desk) -> Vec<Parts> {
    let one = |size: u32| {
        let nodes = [
            ("box", "box_mesh", r#"{"size": [0.5, 0.5, 0.5]}"#),
            (
                "places",
                "grid",
                r#"{"size": [600, 600, 0], "rows": 600, "columns": 600}"#,
            ),
            (
                "crowd",
                "instance_on_points",
                &format!(r#"{{"random_size": 0.{size}}}"#),
            ),
        ];
        let wires = ["places.geometry crowd.points", "box.geometry crowd.things"];
        made(desk, &wired(&nodes, &wires), &Parts::default()).0
    };
    (1..=5).map(one).collect()
}

/// The ones before give their room on the card back.
#[test]
fn a_drag_takes_no_more_of_the_card() {
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let mut turns = Turns::new(&card).unwrap();
    let room = CardMemory::new(1 << 30);
    let mut viewer = Viewer::new(&card, desk.jobs(), room.share()).unwrap();
    let mut camera = Camera::FIRST;
    (camera.distance, camera.tilt) = (400.0, 0.8);
    let shown = dragged(&desk).into_iter().map(|parts| {
        pixels(1, &mut turns, &mut viewer, &seen(&parts, &camera), [1600, 900]);
        room.use_now().taken
    });
    let taken: Vec<u64> = shown.collect();
    // the old one is shown until the new one is there, and one before may be about to go
    assert!(taken[4] <= 2 * taken[0], "{taken:?}");
}

/// A new shape came in large blocks, over and over. Each picture has to show one of the values, all of it, and none from before.
#[test]
fn a_drag_shows_only_whole_shapes() {
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let mut turns = Turns::new(&card).unwrap();
    let mut camera = Camera::FIRST;
    (camera.distance, camera.tilt) = (400.0, 0.8);
    let all: Vec<_> = dragged(&desk).iter().map(|parts| seen(parts, &camera)).collect();
    let mut picture = |viewer: &mut Viewer, shown| {
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        let names = ["rough", "whole"];
        viewer
            .draw_quickly(&mut work, 0, shown, [800, 450], names, f32::MAX)
            .unwrap();
        work.send().unwrap();
        viewer.picture(0).unwrap().read(&mut turns).unwrap()
    };
    let new = || Viewer::new(&card, desk.jobs(), CardMemory::new(1 << 30).share()).unwrap();
    let whole = all.iter().map(|shown| {
        let mut viewer = new();
        loop {
            let picture = picture(&mut viewer, shown);
            if !viewer.waits() {
                return picture;
            }
        }
    });
    let whole: Vec<Vec<u8>> = whole.collect();
    let (mut viewer, mut order, mut pictures) = (new(), vec![], 0);
    while picture(&mut viewer, &all[0]) != whole[0] {}
    for (i, shown) in all.iter().enumerate() {
        // the hand is quicker than the card, and rests at the end
        while pictures < 2 * i || i + 1 == all.len() && viewer.waits() {
            let now = picture(&mut viewer, shown);
            let is = whole.iter().position(|whole| *whole == now);
            order.push(is.unwrap_or_else(|| panic!("picture {pictures} is none of the shapes, after {order:?}")));
            pictures += 1;
        }
    }
    assert!(order.is_sorted() && order.last() == Some(&4), "{order:?}");
}
