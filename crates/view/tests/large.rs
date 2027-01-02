// SPDX-License-Identifier: GPL-3.0-or-later
//! Geometry with far more triangles than a view has pixels, drawn by the picture engine as levels of detail.

mod stage;

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Camera, Desk};
use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_render::{Limits, Looks, Pane, Plainly, Projection, Renderer, Seen, Subject, Tracer, View, Wanted};
use orrastra_scene::{Object, Scene};
use orrastra_view::{Parts, Subjects, Tells};
use stage::{made, shape, wired};

const SIZE: [u32; 2] = [240, 136];

/// Rough ground of 320,000 triangles, and 20,000 rough rocks of 7,200 on it: 145 million. Beside them a box that is one of our own.
fn rocks() -> Scene {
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
    let mut scene = wired(&nodes, &wires);
    scene.set_node("box", shape("field_box", r#"{"size": [2, 2, 8]}"#));
    scene.set_object("box", Object::new("box", Some("box")));
    scene
}

/// What is seen once nothing finer comes, and how long that took.
fn settled(tracer: &mut Tracer, pane: &mut Pane, plainly: &Plainly) -> (Vec<Seen>, Duration) {
    let began = Instant::now();
    tracer.watch([(plainly, pane.size())].into_iter()).unwrap();
    while tracer.details().0 {
        assert!(began.elapsed() < Duration::from_secs(100), "it never settles");
        std::thread::sleep(Duration::from_millis(1));
    }
    let took = began.elapsed();
    tracer.see(pane, &plainly.subject, &plainly.view, None).unwrap();
    (tracer.seen(pane).unwrap(), took)
}

fn plainly(subject: &Arc<Subject>, camera: &Camera) -> Plainly {
    let mut view = View::plain(camera.eye(), camera.axes(), camera.spread);
    if camera.flat {
        let (half, before) = (camera.half(), camera.before());
        (view.kind, view.clip[0]) = (Projection::Flat { half, before }, -before);
    }
    Plainly {
        subject: subject.clone(),
        view,
        looks: Looks::default(),
    }
}

/// From far away, close by and in between, every pixel sees what stands there, as far as a pixel tells. With little room it is coarser, and
/// nothing is missing. Flying back and forth shows something at once, and a box that is dragged beside all that is where the hand is.
#[test]
fn millions_of_triangles_look_as_they_are() {
    let desk = Desk::open(|| {});
    let mut scene = rocks();
    let plain = (Arc::default(), Tells::Plain);
    let parts = made(&desk, &scene, &Parts::default()).0;
    let none = Arc::default();
    let subjects = stage::next(
        &desk,
        &Subjects::default(),
        &parts,
        &scene,
        &none,
        std::slice::from_ref(&plain),
    );
    let subject = subjects.get(&plain).expect("it is not too large").clone();
    assert_eq!(
        (subject.larges.len(), subject.crowds.len(), subject.things.len()),
        (1, 0, 1)
    );

    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let mut pane = Pane::new(&card, SIZE).unwrap();
    let [w, h] = SIZE.map(f64::from);
    for (room, distance, tilt, flat) in [
        (1 << 30, 80.0, 1.5, false),
        (1 << 30, 3.0, 0.9, false),
        (1 << 30, 20.0, 1.0, false),
        (1 << 30, 20.0, 1.0, true),
        (4 << 20, 20.0, 1.0, false),
        (4 << 20, 80.0, 1.5, false),
    ] {
        let mut camera = Camera::FIRST;
        (camera.distance, camera.tilt, camera.flat) = (distance, tilt, flat);
        let plainly = plainly(&subject, &camera);
        tracer.room(room);
        tracer.watch([(&plainly, SIZE)].into_iter()).unwrap();
        // the very first picture doesn't wait long for it, so on a slow machine it may have none of it yet
        let began = Instant::now();
        while tracer.details().1 == 0 {
            assert!(began.elapsed() < Duration::from_secs(100), "nothing comes");
            std::thread::sleep(Duration::from_millis(1));
        }
        tracer.see(&mut pane, &subject, &plainly.view, None).unwrap();
        let first = tracer.seen(&pane).unwrap();
        let (seen, took) = settled(&mut tracer, &mut pane, &plainly);
        let (mut all, mut wrong, mut holes) = (0, 0, [0, 0]);
        for y in (3..SIZE[1] - 3).step_by(5) {
            for x in (3..SIZE[0] - 3).step_by(5) {
                let hit = |[a, b]: [f64; 2]| {
                    let [x, y] = [f64::from(x) + a, f64::from(y) + b];
                    let [from, way] = camera.ray([x / h * 2.0 - w / h, 1.0 - y / h * 2.0]);
                    parts.hit(from, way, camera.wide(0.0)).map(|(far, _)| far)
                };
                let places = [[0.5, 0.5], [-1.0, -1.0], [2.0, -1.0], [-1.0, 2.0], [2.0, 2.0]];
                let fars = places.map(hit);
                if fars.iter().any(Option::is_none) {
                    continue;
                }
                let (low, high) = fars
                    .iter()
                    .flatten()
                    .fold((f64::MAX, f64::MIN), |(l, h), d| (l.min(*d), h.max(*d)));
                let i = (y * SIZE[0] + x) as usize;
                all += 1;
                for (holes, seen) in holes.iter_mut().zip([&first, &seen]) {
                    *holes += usize::from(seen[i].id == u32::MAX);
                }
                // three pixels
                let off = 3.0 * high.max(camera.distance) * 2.0 * camera.spread / h + (high - low);
                let far = f64::from(seen[i].far);
                wrong += usize::from(far < low - off || far > high + off);
            }
        }
        let (memory, coarse) = (tracer.memory()[2] >> 20, tracer.coarse());
        println!(
            "{distance} m, room {} MB: {wrong} of {all} wrong, {memory} MB, {coarse:.1} times coarser, {took:?}",
            room >> 20
        );
        assert!(all > 800, "{all} places");
        assert_eq!(holes, [0, 0], "holes at first and at last");
        if room > 1 << 29 {
            assert!(wrong * 100 <= all && coarse <= 1.0, "{wrong} of {all} are wrong");
        } else {
            assert!(memory <= 2 * (room >> 20) + 8, "{memory} MB");
        }
    }

    // whoever turns around meets no stand-ins that are far from the real shapes
    let mut camera = Camera::FIRST;
    (camera.distance, camera.tilt) = (20.0, 0.25);
    let mut looks = plainly(&subject, &camera);
    tracer.room(1 << 30);
    settled(&mut tracer, &mut pane, &looks);
    looks.view.axes = looks.view.axes.map(|[x, y, z]| [-x, -y, z]);
    tracer.see(&mut pane, &subject, &looks.view, None).unwrap();
    let first = tracer.seen(&pane).unwrap();
    let (seen, _) = settled(&mut tracer, &mut pane, &looks);
    let is_off = |(a, b): &(&Seen, &Seen)| a.id != b.id || (a.far - b.far).abs() > 0.1 * b.far;
    let off = first.iter().zip(&seen).filter(is_off).count();
    assert!(
        off * 10 < seen.len(),
        "{off} of {} pixels are far off after a turn",
        seen.len()
    );

    // and while the view turns with little room, no picture on the way is made of coarse ones, though finer ones were there
    tracer.room(24 << 20);
    settled(&mut tracer, &mut pane, &looks);
    for _ in 0..8 {
        let (sin, cos) = 0.15_f64.sin_cos();
        looks.view.axes = looks
            .view
            .axes
            .map(|[x, y, z]| [x * cos - y * sin, x * sin + y * cos, z]);
        tracer.watch([(&looks, SIZE)].into_iter()).unwrap();
        let (mut shown, mut number) = (vec![], u64::MAX);
        loop {
            let (works, now) = tracer.details();
            if now != number {
                tracer.see(&mut pane, &subject, &looks.view, None).unwrap();
                shown.push(tracer.seen(&pane).unwrap());
                number = now;
            } else if !works {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let last = shown.last().unwrap();
        let off: Vec<_> = shown
            .iter()
            .map(|s| s.iter().zip(last).filter(is_off).count())
            .collect();
        assert!(
            off.iter().all(|off| off * 50 < last.len()),
            "{off:?} of {} pixels are far off",
            last.len()
        );
    }

    // the engine's own thread goes on by itself until all is fine, and smooth
    let mut camera = Camera::FIRST;
    (camera.distance, camera.tilt) = (3.0, 0.9);
    let close = plainly(&subject, &camera);
    let renderer = Renderer::start(Limits::default(), |_| {}).unwrap();
    let lent = renderer.use_card(&card);
    let wanted = Wanted {
        plainly: close.clone(),
        size: SIZE,
        lit: false,
        calm: Default::default(),
    };
    renderer.view(0, Some(wanted));
    let began = Instant::now();
    let drawn = loop {
        assert!(began.elapsed() < Duration::from_secs(100), "it never gets fine");
        match renderer.drawn(0).filter(|d| d.finished) {
            Some(drawn) => break drawn,
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    tracer.room(1 << 30);
    settled(&mut tracer, &mut pane, &close);
    let into = Image::new(&card, SIZE, Format::Color).unwrap();
    for number in 0..16 {
        tracer.plain(&mut pane, &close, Some(number), &into).unwrap();
    }
    let mut turns = Turns::new(&card).unwrap();
    let [one, other] = [&*drawn.image, &into].map(|image| image.read(&mut turns).unwrap());
    let far = one.iter().zip(&other).filter(|(a, b)| a.abs_diff(**b) > 24).count();
    assert!(far < 200, "{far} numbers are others");
    drop((drawn, lent));

    // a drag beside it
    (camera.distance, camera.tilt) = (80.0, 1.5);
    settled(&mut tracer, &mut pane, &plainly(&subject, &camera));
    let number = tracer.details().1;
    let mut moved = Object::new("box", Some("box"));
    moved.set("location", [0.0, 0.0, 6.0].into());
    scene.set_object("box", moved);
    let parts = made(&desk, &scene, &parts).0;
    let next = stage::next(&desk, &subjects, &parts, &scene, &none, std::slice::from_ref(&plain));
    let next = next.get(&plain).unwrap();
    assert!(next.larges == subject.larges && next.things != subject.things);
    settled(&mut tracer, &mut pane, &plainly(next, &camera));
    assert_eq!(tracer.details().1, number, "nothing of the ground is made anew");
    assert_eq!(card.mistakes(), 0);
}
