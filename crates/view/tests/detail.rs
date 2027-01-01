// SPDX-License-Identifier: GPL-3.0-or-later
//! More is seen than the card has room for, or than the memory: it looks the same as if there were room, as far as pixels can show it.

mod stage;

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Camera, Desk, Preferences, Urgency};
use orrastra_gpu::{Card, Turns};
use orrastra_nodes::Time;
use orrastra_scene::{Node, Object, Value, Wire};
use orrastra_store::{CardMemory, Short};
use orrastra_view::{Parts, Shown, Surfaces, Viewer};
use stage::{in_a_job, in_a_job_at, made, of, pixels, seen, wired};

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
        assert!(used.coarse > 1.0 && used.short == Short::Limit, "{used:?}");
        assert_eq!(desk.card_memory().use_now().coarse, 1.0);
        before.push(few);
    }
    assert!(before[1] == before[3], "at rest it doesn't matter where the camera was");

    // after many others too: they left only small gaps on the card, and the view stayed coarser than it had to
    for i in 1..=18 {
        let part = |step: f64| (f64::from(i) * step).fract();
        let mut camera = Camera::FIRST;
        camera.target = [part(0.62) * 180.0 - 90.0, part(0.38) * 180.0 - 90.0, 1.0];
        camera.distance = 100.0 * 0.005f64.powf(part(0.45));
        (camera.turn, camera.tilt) = (part(0.71) * 6.0, part(0.55));
        let shown = seen(&parts, &camera);
        let after_others = pixels(1, &mut turns, &mut little, &shown, size);
        if i < 18 {
            continue;
        }
        let mut anew = Viewer::new(&card, desk.jobs(), CardMemory::new(ROOM).share()).unwrap();
        let alone = pixels(1, &mut turns, &mut anew, &shown, size);
        assert!(after_others == alone, "camera {i}");
    }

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
        ("one_mesh", "instance_realize", "{}"),
        ("all", "merge_geometry", "{}"),
    ];
    // copies, and as many loose pieces of one mesh: a third of the light of those was lost
    for crowd in ["crowd.geometry all.geometry", "one_mesh.geometry all.geometry"] {
        let wires = [
            "places.geometry crowd.points",
            "box.geometry crowd.things",
            "ground.geometry all.geometry",
            "crowd.geometry one_mesh.geometry",
            crowd,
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
                "{crowd} with {room} bytes: a part of it is {off} of 255 brighter or darker"
            );
        }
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
    let mut shown = Parts::default();
    let mut surfaces = Arc::<Surfaces>::default();
    for size in 1..6 {
        let (scene, version) = (grid(size), 1000 + u64::from(size));
        let results = worked_out(&desk, &scene, version);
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

fn worked_out(desk: &Desk, scene: &orrastra_scene::Scene, version: u64) -> Arc<orrastra_nodes::Results> {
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
}

/// Under a hand, and while it plays, levels are those of the value before, moved. At rest they are made anew.
#[test]
fn moved_levels_do_not_stay_at_rest() {
    let desk = Desk::open(|| {});
    let mut surfaces = Arc::<Surfaces>::default();
    let mut shown = Parts::default();
    for (size, urgency) in [(1, Urgency::View), (2, Urgency::Hand)] {
        let settings = format!(r#"{{"size": [{size}, 1, 0], "rows": 300, "columns": 300}}"#);
        let (scene, version) = (wired(&[("grid", "grid", &settings)], &[]), 2000 + size);
        let time = Time::first(&scene);
        let results = worked_out(&desk, &scene, version);
        let parts = |surfaces: &_, old: &_| of(&desk, &scene, version, time, &results, surfaces, old);
        shown = parts(&surfaces, &shown);
        assert!(surfaces.lack(&shown, false));
        let more = |surfaces: &Arc<Surfaces>, shown: &Parts, urgency| {
            let (old, shown) = (surfaces.clone(), shown.clone());
            Arc::new(in_a_job_at(&desk, urgency, move |bench| old.more(&shown, bench)))
        };
        surfaces = more(&surfaces, &shown, urgency);
        shown = parts(&surfaces, &shown);
        assert!(!surfaces.lack(&shown, false));
        assert_eq!(surfaces.lack(&shown, true), urgency == Urgency::Hand);
        if urgency == Urgency::Hand {
            surfaces = more(&surfaces, &shown, Urgency::View);
            let rests = parts(&surfaces, &shown);
            assert!(!Arc::ptr_eq(&rests.all[0].shape, &shown.all[0].shape), "it stays moved");
            assert!(!surfaces.lack(&rests, true));
        }
    }
}

/// While it plays each picture of the window that a frame waits for is a frame less: at 60 pictures a second, two are too many.
#[test]
fn a_frame_that_only_moves_is_ready_in_one_go() {
    let desk = Desk::open(|| {});
    let mut surfaces = Arc::<Surfaces>::default();
    let mut shown = Parts::default();
    for size in 1..=3 {
        let settings = format!(r#"{{"size": [{size}, 1, 0], "rows": 300, "columns": 300}}"#);
        let (scene, version) = (wired(&[("grid", "grid", &settings)], &[]), 3000 + size);
        let time = Time::first(&scene);
        let results = worked_out(&desk, &scene, version);
        let again = (scene.clone(), results.clone());
        let (old, made) = (shown.clone(), surfaces.clone());
        shown = in_a_job_at(&desk, Urgency::Hand, move |bench| {
            Parts::of(&scene, version, time, &results, &made, &old, bench)
        });
        // the first is made, and the second gets ready what others are moved from
        assert_eq!(surfaces.lack(&shown, false), size < 3);
        assert_eq!(shown.shows(version, time), size == 3);
        assert!(surfaces.lack(&shown, true), "it stays moved");
        let of = shown.clone();
        surfaces = Arc::new(in_a_job_at(&desk, Urgency::Hand, move |bench| {
            surfaces.more(&of, bench)
        }));
        if size == 3 {
            // who measures, as dropping does, never gets them, though it is as urgent
            let (exact, old, new) = (surfaces.exact(), shown.clone(), again.clone());
            let exact = in_a_job_at(&desk, Urgency::Hand, move |bench| {
                let parts = |surfaces: &_| Parts::of(&new.0, version, time, &new.1, surfaces, &old, bench);
                let before = parts(&exact)?;
                let more = exact.more(&before, bench)?;
                Ok((before.shows(version, time), more.lack(&parts(&more)?, true)))
            });
            assert_eq!(exact, (false, false));
        }
    }
}

/// The values of a number that is dragged, as shapes that take several pictures to get to the card: how large copies are, or
/// how many there are.
fn dragged(desk: &Desk, many: bool) -> Vec<Parts> {
    (1..=5).map(|i| value(desk, i, many)).collect()
}

fn value(desk: &Desk, i: u32, many: bool) -> Parts {
    let (size, rows) = if many { (1, 350 + 50 * i) } else { (i, 600) };
    let nodes = [
        ("box", "box_mesh", r#"{"size": [0.5, 0.5, 0.5]}"#),
        (
            "places",
            "grid",
            &format!(r#"{{"size": [600, 600, 0], "rows": {rows}, "columns": {rows}}}"#),
        ),
        (
            "crowd",
            "instance_on_points",
            &format!(r#"{{"random_size": 0.{size}}}"#),
        ),
    ];
    let wires = ["places.geometry crowd.points", "box.geometry crowd.things"];
    made(desk, &wired(&nodes, &wires), &Parts::default()).0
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
    let shown = dragged(&desk, false).into_iter().map(|parts| {
        pixels(1, &mut turns, &mut viewer, &seen(&parts, &camera), [1600, 900]);
        room.use_now().taken
    });
    let taken: Vec<u64> = shown.collect();
    // the old one is shown until the new one is there, and one before may be about to go
    assert!(taken[4] <= 2 * taken[0], "{taken:?}");
}

/// A new shape came in large blocks, or the picture was empty until it was there, also where the card is nearly full or has as much
/// to draw as it may. Each picture has to show one of the values, all of it, and none from before. With little room it may be
/// coarser than at rest, but the same everywhere.
#[test]
fn a_drag_shows_only_whole_shapes() {
    const SIZE: [u32; 2] = [800, 450];
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let mut turns = Turns::new(&card).unwrap();
    let mut picture = |viewer: &mut Viewer, shown: &Shown| {
        let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
        viewer
            .draw_quickly(&mut work, 0, shown, SIZE, ["rough", "whole"], f32::MAX)
            .unwrap();
        work.send().unwrap();
        viewer.picture(0).unwrap().read(&mut turns).unwrap()
    };
    let [sizes, counts] = [false, true].map(|many| dragged(&desk, many));
    for (values, distance, tilt, room) in [
        (&sizes, 400.0, 0.8, 1024),
        (&sizes, 30.0, 0.25, 1024),
        (&sizes, 400.0, 0.8, 32),
        (&counts, 400.0, 0.8, 20),
    ] {
        let mut camera = Camera::FIRST;
        (camera.distance, camera.tilt) = (distance, tilt);
        let all: Vec<_> = values.iter().map(|parts| seen(parts, &camera)).collect();
        let new = || Viewer::new(&card, desk.jobs(), CardMemory::new(room << 20).share()).unwrap();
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
        let mut viewer = new();
        while picture(&mut viewer, &all[0]) != whole[0] {}
        // how far each picture is off from each value
        let mut offs: Vec<Vec<u64>> = vec![];
        for (i, shown) in all.iter().enumerate() {
            // the hand is quicker than the card, and rests at the end
            while offs.len() < 2 * i || i + 1 == all.len() && viewer.waits() {
                let now = picture(&mut viewer, shown);
                offs.push(whole.iter().map(|whole| off(whole, &now, SIZE)).collect());
            }
        }
        // the same, or as much as looks the same from far away: then it can be like several values
        let most = if room == 1024 { 0 } else { 15 };
        let mut value = 0;
        for one in &offs {
            let next = (value..all.len()).find(|i| one[*i] <= most);
            value = next.unwrap_or_else(|| panic!("{distance} {room}: neither {value} nor a later one: {offs:?}"));
        }
        assert!(
            offs.last().unwrap()[all.len() - 1] <= most,
            "{distance} {room}: {offs:?}"
        );
    }
}

/// A hand that goes back and forth gives the same shape again, when the first one is long gone but for what the card has of it. That
/// was thrown away as nobody's, in the middle of a picture.
#[test]
fn a_value_that_comes_again_stays_whole() {
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let mut turns = Turns::new(&card).unwrap();
    let mut viewer = Viewer::new(&card, desk.jobs(), CardMemory::new(1 << 30).share()).unwrap();
    let mut camera = Camera::FIRST;
    (camera.distance, camera.tilt) = (400.0, 0.8);
    let mut whole: Vec<Vec<u8>> = vec![];
    let mut order = vec![];
    for (i, size) in [1, 2, 3, 1, 2, 3, 1, 4, 2, 1].into_iter().enumerate() {
        // of its own, so that nothing is left of the one before
        let one = Desk::open(|| {});
        let shown = seen(&value(&one, size, false), &camera);
        drop(one);
        loop {
            let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
            viewer
                .draw_quickly(&mut work, 0, &shown, [800, 450], ["rough", "whole"], f32::MAX)
                .unwrap();
            work.send().unwrap();
            let now = viewer.picture(0).unwrap().read(&mut turns).unwrap();
            let is = whole.iter().position(|whole| *whole == now);
            if !viewer.waits() && is.is_none() {
                whole.push(now);
            } else if i > 0 {
                order.push(is);
            }
            if !viewer.waits() {
                break;
            }
        }
    }
    assert!(whole.len() == 4 && order.iter().all(Option::is_some), "{order:?}");
}

/// The old shape stayed for a second and more while the hand went on, as little of the new one was brought for each picture.
#[test]
fn a_dragged_shape_is_there_after_a_few_pictures() {
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let mut turns = Turns::new(&card).unwrap();
    let mut viewer = Viewer::new(&card, desk.jobs(), CardMemory::new(1 << 30).share()).unwrap();
    let mut camera = Camera::FIRST;
    (camera.distance, camera.tilt) = (600.0, 0.8);
    let (mut many, mut horizon) = (vec![], vec![]);
    for i in [13, 14] {
        let mut shown = seen(&value(&desk, i, true), &camera); // a million copies
        shown.colors = false;
        many.push(0);
        while many.last() == Some(&0) || viewer.waits() {
            let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
            // only the rough one, as what the card does for the other doesn't matter here
            viewer
                .draw_quickly(&mut work, 0, &shown, [3840, 2160], ["rough", "whole"], 0.0)
                .unwrap();
            work.send().unwrap();
            *many.last_mut().unwrap() += 1;
            while !desk.jobs().now().is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        // in the rough picture and at rest: it was 16 pixels higher, and jumped
        horizon.push(top(&viewer.picture(0).unwrap().read(&mut turns).unwrap()));
        viewer.forget(0);
        horizon.push(top(&pixels(1, &mut turns, &mut viewer, &shown, [3840, 2160])));
    }
    assert!(many[1] <= 5, "{many:?}");
    // three pixels, and one of the rough picture, which is three as well
    let [.., rough, rests] = horizon[..] else { panic!() };
    assert!(rough.abs_diff(rests) <= 6, "{horizon:?}");
}

/// How far two pictures are apart where they are farthest, each seen so roughly that it doesn't matter how fine they are.
fn off(a: &[u8], b: &[u8], size: [u32; 2]) -> u64 {
    const CELL: usize = 50;
    let row = 4 * size[0] as usize;
    let mut sums = vec![[0u64; 2]; size[0] as usize / CELL * (size[1] as usize / CELL)];
    for (i, both) in a.iter().zip(b).enumerate() {
        let cell = i / row / CELL * (size[0] as usize / CELL) + i % row / 4 / CELL;
        sums[cell][0] += u64::from(*both.0);
        sums[cell][1] += u64::from(*both.1);
    }
    let off = sums.iter().map(|[a, b]| a.abs_diff(*b) / (4 * CELL * CELL) as u64);
    off.max().unwrap()
}

/// Where the shape begins in the middle of a picture at 4K, in pixels from the top.
fn top(picture: &[u8]) -> usize {
    (0..2160).find(|y| picture[(y * 3840 + 1920) * 4] > 110).unwrap()
}

/// A block that leans, so it is drawn as a mesh, gets taller while its object goes up by half of that. Its new shape, which comes some
/// versions late, was seen where the object stood before the drag.
#[test]
fn a_shape_that_comes_late_stands_where_its_object_was_then() {
    rises(0);
    rises(2);
}

/// The nodes are so many steps behind the hand.
fn rises(late: u64) {
    let desk = Desk::open(|| {});
    let (mut shown, mut surfaces) = (Parts::default(), Arc::<Surfaces>::default());
    let leaner = |step: u64| {
        let high = 1.0 + 0.5 * step as f64;
        let mut scene = orrastra_scene::Scene::new();
        let node = |kind: &str, set: &str, to: [f64; 3]| {
            let settings = [(set, Value::from(to))].into_iter().map(|(n, v)| (n.into(), v));
            Node::new(kind, settings.collect(), [0.0; 2])
        };
        scene.set_node("box", node("field_box", "size", [1.0, 1.0, high]));
        scene.set_node("leans", node("field_stretch", "shear", [0.1, 0.0, 0.0]));
        scene.add_wire(Wire::new("box", "field", "leans", "field"));
        let mut object = Object::new("leaner", Some("leans"));
        object.set("location", [0.0, 0.0, high / 2.0].into());
        scene.set_object("leaner", object);
        scene
    };
    for step in std::iter::once(1).chain(late + 2..=late + 12) {
        let (scene, of_nodes) = (leaner(step), if step == 1 { 1 } else { step - late });
        let time = Time::first(&scene);
        let engine = desk.engine();
        engine.want("view", of_nodes, &leaner(of_nodes), time, Urgency::View, move |s| {
            Parts::wants(s, time)
        });
        let results = loop {
            let results = engine.results("view");
            if results.done && results.version == of_nodes {
                break results;
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        // the first is made whole, and after it there is one round for each step of the hand
        for _ in 0..if step == 1 { 2 } else { 1 } {
            shown = of(&desk, &scene, step, time, &results, &surfaces, &shown);
            let parts = shown.clone();
            surfaces = Arc::new(in_a_job(&desk, move |bench| surfaces.more(&parts, bench)));
        }
        if let Some((low, top)) = Parts::bounds(shown.all.iter()) {
            assert!(low[2].abs() < 0.01, "at step {step} its foot is at {}", low[2]);
            let is = 1.0 + 0.5 * shown.has as f64;
            assert!(
                (top[2] - is).abs() < 0.01,
                "at step {step} the top is at {}, not {is}",
                top[2]
            );
        }
        std::thread::sleep(orrastra_view::HOLD / 4);
    }
    assert!(shown.has > 4, "it stands still at step {}", shown.has);
}
