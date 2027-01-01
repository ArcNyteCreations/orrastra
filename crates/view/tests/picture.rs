// SPDX-License-Identifier: GPL-3.0-or-later
//! What the view shows, and what a click picks, are the same thing at the same place.

mod stage;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use orrastra_core::{Args, Camera, Desk, Edit, State, Urgency, change, command, hall as practice};
use orrastra_field::Gauge;
use orrastra_gpu::{Card, Turns};
use orrastra_nodes::{Data, Time, Wrong};
use orrastra_scene::{Action, Map, Matrix, Name, Node, Object, Scene, Value, Wire};
use orrastra_view::{HOLD, Parts, Region, Shown, Subjects, Surfaces, Tells, Viewer, reach, small};
use stage::{PLACES, crowd, in_a_job, made, made_at, meshed, of, pixels, scene, seen, shape, wired};

/// Draws a scene and gives the pixels.
fn drawn(turns: &mut Turns, viewer: &mut Viewer, parts: &Parts, camera: &Camera, size: [u32; 2]) -> Vec<u8> {
    in_strips(1, turns, viewer, parts, camera, size)
}

fn in_strips(
    strips: u32,
    turns: &mut Turns,
    viewer: &mut Viewer,
    parts: &Parts,
    camera: &Camera,
    size: [u32; 2],
) -> Vec<u8> {
    pixels(strips, turns, viewer, &seen(parts, camera), size)
}

/// Coming close to things the card needs long for used to hold the window up, for a tenth of a second and more: the card has
/// to notice by itself, before it draws all of them.
#[test]
fn a_picture_that_would_take_too_long_stays_rough() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut turns = Turns::new(&card).unwrap();
    let desk = Desk::open(|| {});
    for kind in ["field_box", "box_mesh"] {
        let (parts, _) = made(&desk, &scene(shape(kind, "{}"), &PLACES), &Parts::default());
        let mut camera = Camera::FIRST;
        camera.distance = 12.0;
        let size = [480, 270];
        let whole = drawn(
            &mut turns,
            &mut Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap(),
            &parts,
            &camera,
            size,
        );
        for (most, all) in [(1e-3, false), (60_000.0, true)] {
            let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
            let shown = seen(&parts, &camera);
            for _ in 0..1000 {
                let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
                viewer
                    .draw_quickly(&mut work, 0, &shown, size, ["rough", "whole"], most)
                    .unwrap();
                work.send().unwrap();
                if !viewer.waits() {
                    break;
                }
            }
            let got = viewer.picture(0).unwrap().read(&mut turns).unwrap();
            assert_eq!(got == whole, all, "{kind} with {most} ms");
            // the rough one still shows the same, as well as it can
            let off: u64 = got.iter().zip(&whole).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
            assert!(off / (got.len() as u64) < 4, "it shows something else");
        }
    }
    assert_eq!(card.mistakes(), 0);
}

/// At rest a view's edges get as smooth as if every pixel had been drawn as 64 of them, and nothing moves. A line around what
/// the mouse is on comes and goes without starting that anew.
#[test]
fn edges_are_smooth_at_rest() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let size = [240, 136];
    // more than once, as images of new viewers get the places of those that are gone, the card's first one as well
    let kinds = [("field_box", false), ("box_mesh", false), ("box_mesh", true)];
    for (kind, flat) in kinds.repeat(3) {
        let (parts, _) = made(&desk, &scene(shape(kind, "{}"), &PLACES), &Parts::default());
        let mut camera = Camera::FIRST;
        (camera.distance, camera.flat) = (12.0, flat);
        let shown = seen(&parts, &camera);
        let large = pixels(
            1,
            &mut turns,
            &mut Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap(),
            &shown,
            size.map(|s| s * 8),
        );
        let light = |x: u8| f64::from(x).powi(2);
        let best: Vec<f64> = (0..(size[0] * size[1]) as usize)
            .map(|i| {
                let (x, y) = (i % size[0] as usize * 8, i / size[0] as usize * 8);
                let all = (0..64).map(|k| light(large[((y + k / 8) * size[0] as usize * 8 + x + k % 8) * 4]));
                (all.sum::<f64>() / 64.0).sqrt()
            })
            .collect();
        // how many pixels are far off
        let off = |picture: &[u8]| {
            let all = picture.chunks(4).zip(&best).map(|(p, b)| (f64::from(p[0]) - b).abs());
            all.filter(|off| *off > 10.0).count()
        };
        let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
        let first = pixels(1, &mut turns, &mut viewer, &shown, size);
        let mut pictures = 1;
        while viewer.has_steps(0, 16) {
            for part in 0..3 {
                let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
                viewer.soften_part(&mut work, 0, part, 3).unwrap();
                work.send().unwrap();
            }
            pictures += 1;
        }
        let smooth = viewer.picture(0).unwrap().read(&mut turns).unwrap();
        let (before, after) = (off(&first), off(&smooth));
        println!("{kind}, flat {flat}: {before} off, after {pictures} pictures {after}");
        assert!(after * 5 < before, "{kind}: {before} off at first, {after} at rest");
        let hover = Shown {
            hover: Some(parts.all[0].object.clone()),
            ..shown.clone()
        };
        let lit = pixels(1, &mut turns, &mut viewer, &hover, size);
        assert!(lit != smooth && !viewer.has_steps(0, 16), "{kind}: it starts anew");
        let gone = pixels(1, &mut turns, &mut viewer, &shown, size);
        let same = gone.iter().zip(&smooth).all(|(a, b)| a.abs_diff(*b) < 2);
        assert!(same, "{kind}: the line stays");
    }
    assert_eq!(card.mistakes(), 0);
}

/// The piece of a cut lies in the face of the part it came out of, and a copy lies in the other. What is picked is seen there, without
/// holes: the line around it was torn into specks.
#[test]
fn what_is_picked_is_seen_in_the_face_of_another() {
    let (card, desk) = (Arc::new(Card::open(None).unwrap()), Desk::open(|| {}));
    let size = [960, 720];
    let text = r#"{"format": {"name": "orrastra-scene", "version": 2}, "graph": {
        "nodes": {"box": {"type": "field_box"}, "cut": {"type": "cut", "params":
            {"mode": "extract", "shape": "box", "size": [0.5, 0.4], "depth": 0.3, "center": [0, 0, 0.5]}}},
        "objects": {"part": {"node": "cut"}, "piece": {"node": "moved"}}}}"#;
    let mut scene = Scene::read(text).unwrap();
    scene.set_node("moved", Node::new("field_transform", Map::default(), [0.0; 2]));
    scene.add_wire(Wire::new("box", "field", "cut", "field"));
    scene.add_wire(Wire::new("cut", "piece", "moved", "field"));
    let parts = made(&desk, &scene, &Parts::default()).0;
    assert!(
        !Surfaces::default().lack(&parts, true),
        "the card draws the piece as it is"
    );
    let mut turns = Turns::new(&card).unwrap();
    for (flat, tilt) in [(false, 0.15), (false, 0.6), (false, 1.4), (true, 0.6)] {
        let camera = Camera {
            distance: 3.0,
            tilt,
            flat,
            ..Camera::FIRST
        };
        let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
        let shown = Shown {
            picked: [Name::from("piece")].into(),
            active: Some("piece".into()),
            ..seen(&parts, &camera)
        };
        let pixels = pixels(1, &mut turns, &mut viewer, &shown, size);
        let is_line = |x: i32, y: i32| pixels[(y * size[0] as i32 + x) as usize * 4 + 2] > 245;
        // from the middle of its face to the edge, which is at 1
        let near = |x: f64, y: f64| {
            let [x, y, _] = camera.place([0.25 * x, 0.2 * y, 0.5]);
            let half = f64::from(size[1]) / 2.0;
            let [x, y] = [f64::from(size[0]) / 2.0 + x * half, half - y * half].map(|x| x as i32);
            (-2..=2).any(|i| (-2..=2).any(|k| is_line(x + i, y + k)))
        };
        let steps = || (-20..=20).map(|i| f64::from(i) / 20.0);
        let around = steps().flat_map(|x| [[x, -1.0], [x, 1.0], [-1.0, x], [1.0, x]]);
        let missing = around.filter(|[x, y]| !near(*x, *y)).count();
        let inside = steps().flat_map(|x| steps().map(move |y| [0.7 * x, 0.7 * y]));
        let specks = inside.filter(|[x, y]| near(*x, *y)).count();
        assert_eq!([missing, specks], [0, 0], "seen from {tilt}, {flat}");
    }
    assert_eq!(card.mistakes(), 0);
}

/// In X-ray whatever is in front lets through what is behind it, recipes, triangles and lines alike and in any order.
#[test]
fn xray_shows_what_is_behind() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut camera = Camera::FIRST;
    camera.distance = 8.0;
    let size = [160, 90];
    let near = camera.eye().map(|x| x * 0.4);
    // a long line, seen without perspective, must not come nearer than it is
    let long = r#"{"origin": [0, 0, -1000], "direction": [0, 0, 1], "length": 2000}"#;
    for (front, back, args) in [
        ("field_box", "box_mesh", "{}"),
        ("box_mesh", "field_box", "{}"),
        ("box_mesh", "line", long),
    ] {
        camera.flat = back == "line";
        let mut middle = |fronts: bool, backs: bool, xray: Option<f32>| {
            let at = format!(r#"{{"location": [{}, {}, {}]}}"#, near[0], near[1], near[2]);
            let mut scene = scene(shape(front, "{}"), &[at.as_str()][..usize::from(fronts)]);
            scene.set_node("back", shape(back, args));
            if backs {
                scene.set_object("back", Object::new("back", Some("back")));
            }
            let shown = Shown {
                xray,
                ..seen(&made(&desk, &scene, &Parts::default()).0, &camera)
            };
            let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
            let pixels = pixels(1, &mut turns, &mut viewer, &shown, size);
            let i = (size[1] / 2 * size[0] + size[0] / 2) as usize * 4;
            [0, 1, 2].map(|c| i32::from(pixels[i + c]))
        };
        let off = |a: [i32; 3], b: [i32; 3]| (0..3).map(|c| (a[c] - b[c]).abs()).max().unwrap();
        assert!(
            off(middle(true, true, None), middle(true, false, None)) < 3,
            "{front} hides {back}"
        );
        let (both, alone, behind) = (
            middle(true, true, Some(0.5)),
            middle(true, false, Some(0.5)),
            middle(false, true, Some(0.5)),
        );
        assert!(
            off(both, alone) > 10,
            "{back} is seen through {front}: {both:?} {alone:?}"
        );
        assert!(off(both, behind) > 10, "{front} is still there: {both:?} {behind:?}");
    }
    assert_eq!(card.mistakes(), 0);
}

/// Faces are blue from the front and red from the back, also of what is mirrored. Stripes are dark and bright on what is round.
#[test]
fn a_surface_shows_its_sides_and_its_stripes() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let size = [160, 90];
    let mut look = |kind: &str, place: &str, distance: f64, stripes: bool| {
        let mut camera = Camera::FIRST;
        (camera.target, camera.distance) = ([0.0; 3], distance);
        let shown = Shown {
            stripes,
            sides: !stripes,
            colors: false,
            ..seen(
                &made(&desk, &scene(shape(kind, "{}"), &[place]), &Parts::default()).0,
                &camera,
            )
        };
        let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
        let pixels = pixels(1, &mut turns, &mut viewer, &shown, size);
        let row = (size[1] / 2 * size[0]) as usize;
        let row = (0..size[0] as usize).map(|x| [0, 1, 2].map(|c| i32::from(pixels[(row + x) * 4 + c])));
        row.collect::<Vec<_>>()
    };
    let (there, mirrored) = (r#"{"location": [0, 0, 0]}"#, r#"{"scale": [-1, 1, 1]}"#);
    for (kind, place, distance, front) in [
        ("field_box", there, 4.0, true),
        ("box_mesh", there, 4.0, true),
        ("box_mesh", mirrored, 4.0, true),
        ("box_mesh", there, 0.1, false),
        ("box_mesh", mirrored, 0.1, false),
    ] {
        let [red, _, blue] = look(kind, place, distance, false)[80];
        assert_eq!(blue > red + 40, front, "{kind} {place} from {distance} m: {red} {blue}");
        assert_eq!(
            red > blue + 40,
            !front,
            "{kind} {place} from {distance} m: {red} {blue}"
        );
    }
    let row = look("field_sphere", there, 2.0, true);
    let bright: Vec<bool> = row[40..120].iter().map(|c| c[1] > 110).collect();
    let turns = bright.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(turns >= 2, "{row:?}");
    assert_eq!(card.mistakes(), 0);
}

/// In numbers of the card, 100 km from the origin is no place for a part of 2 mm.
#[test]
fn a_tiny_part_far_away_is_drawn_as_well() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let pictures = [0.0, 1e5].map(|x| {
        let place = format!(r#"{{"location": [{x}, 0, 0], "rotation": [10, 20, 30], "scale": [0.002, 0.002, 0.002]}}"#);
        let (parts, _) = made(
            &desk,
            &scene(shape("field_cylinder", "{}"), &[&place]),
            &Parts::default(),
        );
        [0.01, 0.0015].map(|distance| {
            let camera = Camera {
                target: [x, 0.0, 0.0],
                distance,
                ..Camera::FIRST
            };
            let [from, way] = camera.ray([0.0; 2]);
            let far = parts.hit(from, way, [0.0; 2]).expect("it is right ahead").0;
            let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
            (drawn(&mut turns, &mut viewer, &parts, &camera, [480, 270]), far)
        })
    });
    for (near, away) in pictures[0].iter().zip(&pictures[1]) {
        assert!(
            (near.1 - away.1).abs() < 1e-9,
            "a click finds it at {} and at {}",
            near.1,
            away.1
        );
        let off = near.0.iter().zip(&away.0).filter(|(a, b)| a.abs_diff(**b) > 8).count();
        assert!(off < near.0.len() / 200, "{off} of {} values differ", near.0.len());
    }
    assert_eq!(card.mistakes(), 0);
}

#[test]
fn a_click_picks_what_is_seen() {
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, mut viewer) = (
        Turns::new(&card).unwrap(),
        Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap(),
    );
    let mut other = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
    let size = [480, 270];
    let cut = {
        let mut cut = scene(shape("field_boolean", r#"{"mode": "subtract"}"#), &PLACES);
        cut.set_node("box", shape("field_box", "{}"));
        cut.set_node("hole", shape("field_cylinder", r#"{"radius": 0.3, "height": 2}"#));
        cut.add_wire(Wire::new("box", "field", "shape", "a"));
        cut.add_wire(Wire::new("hole", "field", "shape", "b"));
        cut
    };
    let cones = scene(shape("field_cone", r#"{"top_radius": 0.1}"#), &PLACES);
    let faces = scene(shape("box_mesh", "{}"), &PLACES);
    // seen without perspective, the middle of a big triangle must not come nearer than it is
    let floor = |kind: &str, wide: f64| {
        let place = format!(r#"{{"location": [0, 0, -0.5], "scale": [{wide}, {wide}, 1]}}"#);
        let mut floor = scene(shape(kind, "{}"), &[&place]);
        floor.set_node("cube", shape("field_box", "{}"));
        for (i, [x, y]) in [[0.0, 0.0], [2.5, 1.0], [-2.0, 2.0], [1.0, -3.0]]
            .into_iter()
            .enumerate()
        {
            let mut cube = Object::new(&format!("cube {i}"), Some("cube"));
            cube.set("location", [x, y, 0.5].into());
            floor.set_object(&format!("cube{i}"), cube);
        }
        floor
    };
    let hall = ([-10.0, 0.0, 1.5], [(26.0, false), (3.0, false), (26.0, true)]);
    // and one that begins far behind the eye is there all the same
    let close = ([0.0, 0.0, 0.3], [(2.0, true), (5.0, true), (12.0, true)]);
    let few = ([0.0, 0.0, 0.3], [(8.0, false), (4.0, false), (8.0, true)]);
    for (scene, many, (target, views)) in [
        (practice(), 2406, hall),
        (cut, 5, few),
        (cones, 5, few),
        (faces, 5, few),
        (crowd(), 1, few),
        (floor("box_mesh", 100.0), 5, few),
        (floor("box_mesh", 1000.0), 5, close),
        (floor("field_box", 1000.0), 5, close),
    ] {
        let parts = made(&desk, &scene, &Parts::default()).0;
        assert_eq!(parts.all.len(), many, "what is scaled to nothing isn't seen");
        assert!(parts.all.iter().all(|p| !p.shape.partly));
        for (distance, flat) in views {
            let camera = Camera {
                target,
                distance,
                flat,
                ..Camera::FIRST
            };
            let pixels = drawn(&mut turns, &mut viewer, &parts, &camera, size);
            let strips = in_strips(9, &mut turns, &mut other, &parts, &camera, size);
            assert!(pixels == strips, "in strips it looks different");
            let (mut all, mut met, mut same) = (0, 0, 0);
            for y in (3..size[1]).step_by(13) {
                for x in (3..size[0]).step_by(13) {
                    let [w, h] = size.map(f64::from);
                    let hit = |dx: f64, dy: f64| {
                        let [x, y] = [f64::from(x) + 0.5 + dx, f64::from(y) + 0.5 + dy];
                        let [from, way] = camera.ray([x / h * 2.0 - w / h, 1.0 - y / h * 2.0]);
                        parts.hit(from, way, [0.0; 2]).map(|(_, p)| p.color)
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
                    met += usize::from(here.is_some());
                    same += usize::from(long(off) < 0.03);
                }
            }
            println!("{same} of {all} places at {distance} m, {met} on something");
            assert!(
                all > 300 && met > 20 && same * 100 >= all * 99,
                "{same} of {all} places, {met} on something"
            );
        }
    }
    assert_eq!(card.mistakes(), 0);
}

/// What is in a box goes by the shapes: the same as a ray through every spot of it finds.
#[test]
fn a_box_takes_what_rays_find_in_it() {
    let desk = Desk::open(|| {});
    let mut cut = scene(shape("field_boolean", r#"{"mode": "subtract"}"#), &PLACES);
    cut.set_node("box", shape("field_box", "{}"));
    cut.set_node("hole", shape("field_cylinder", r#"{"radius": 0.3, "height": 2}"#));
    cut.add_wire(Wire::new("box", "field", "shape", "a"));
    cut.add_wire(Wire::new("hole", "field", "shape", "b"));
    let cones = scene(shape("field_cone", r#"{"top_radius": 0.1}"#), &PLACES);
    let faces = scene(shape("box_mesh", "{}"), &PLACES);
    let leaves = [
        r#"{"rotation": [209, 197, 13], "scale": [2.57, 6.46, 0.18]}"#,
        r#"{"rotation": [21, 138, 58], "scale": [0.45, 1.11, 2.42]}"#,
    ];
    let leaves = scene(shape("field_sphere", "{}"), &leaves);
    // drawn as a mesh, and met by a ray as the shape itself
    let mut twisted = scene(
        shape("field_simple_deform", r#"{"mode": "twist", "angle": 120, "axis": "z"}"#),
        &PLACES,
    );
    twisted.set_node("box", shape("field_box", r#"{"size": [0.4, 0.4, 1]}"#));
    twisted.add_wire(Wire::new("box", "field", "shape", "field"));
    const SPOTS: usize = 24;
    let spots = |low: [f64; 2], high: [f64; 2]| {
        let on = move |i: usize, k: usize| low[i] + (high[i] - low[i]) * k as f64 / SPOTS as f64;
        (0..=SPOTS).flat_map(move |x| (0..=SPOTS).map(move |y| [on(0, x), on(1, y)]))
    };
    let (mut taken, mut left) = (0, 0);
    for scene in [cut, cones, faces, leaves, twisted, crowd()] {
        let parts = made(&desk, &scene, &Parts::default()).0;
        assert!(!parts.all.is_empty());
        for (distance, flat) in [(8.0, false), (3.0, false), (8.0, true)] {
            let camera = Camera {
                target: [0.0, 0.0, 0.3],
                distance,
                flat,
                ..Camera::FIRST
            };
            let eye = seen(&parts, &camera).eye;
            for i in 0..60 {
                let [x, y, w, h] = [0.618, 0.755, 0.57, 0.819].map(|by| (f64::from(i + 1) * by).fract());
                let low = [x * 3.0 - 1.5, y * 2.0 - 1.0];
                let long = if i % 3 == 0 { 1.0 } else { 0.3 };
                let high = [low[0] + w * long + 0.01, low[1] + h * 0.3 + 0.01];
                let region = Region::square(low, high);
                for part in parts.all.iter() {
                    let mut alone = parts.clone();
                    alone.all = vec![part.clone()].into();
                    let meets = |[x, y]: [f64; 2]| {
                        let [from, way] = camera.ray([x, y]);
                        alone.hit(from, way, [0.0; 2]).is_some()
                    };
                    let takes = region.takes(&eye, part, false, 0.002);
                    let some = spots(low, high).any(meets);
                    assert!(takes || !some, "a box leaves out what is in it");
                    // rays may miss what is thinner than the steps between them
                    let fine = |i: usize| (high[i] - low[i]) / 6.0 + 0.01;
                    let near = || spots([0, 1].map(|i| low[i] - fine(i)), [0, 1].map(|i| high[i] + fine(i))).any(meets);
                    let thin = *part.object == *"thing4";
                    assert!(!takes || some || thin || near(), "a box takes what is not in it");
                    (taken, left) = (taken + usize::from(takes), left + usize::from(!takes));
                }
            }
        }
    }
    assert!(taken > 200 && left > 200, "{taken} taken, {left} left");
}

/// Without perspective the eye is no place to stand at: zoomed in close, what lies before it is seen as well, as it is picked.
/// Such things were left out of the picture.
#[test]
fn zoomed_in_without_perspective_nothing_goes_missing() {
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, mut viewer) = (
        Turns::new(&card).unwrap(),
        Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap(),
    );
    let size = [160, 90];
    for kind in ["field_box", "box_mesh"] {
        let parts = made(&desk, &scene(shape(kind, "{}"), &["{}"]), &Parts::default()).0;
        // the same part of the scene, from far before the cube and from 2 m behind it
        let [_, _, back] = Camera::FIRST.axes();
        let looks = [(10.0, 0.036), (1.0, 0.36)].map(|(distance, spread)| Camera {
            target: back.map(|x| -3.0 * x),
            distance,
            spread,
            flat: true,
            ..Camera::FIRST
        });
        let [far, near] = looks.map(|camera| drawn(&mut turns, &mut viewer, &parts, &camera, size));
        let [from, way] = looks[1].ray([0.0, 0.0]);
        assert!(parts.hit(from, way, [0.0; 2]).is_some(), "a click finds the {kind}");
        let other = far.chunks(4).zip(near.chunks(4)).filter(|(a, b)| a != b).count();
        assert_eq!(other, 0, "the {kind} looks different from close up");
        let gray = drawn(&mut turns, &mut viewer, &Parts::default(), &looks[1], size);
        assert!(near != gray, "the {kind} is not in the picture");
    }
    assert_eq!(card.mistakes(), 0);
}

/// A flat mesh lies exactly in the sides of its box, where a ray comes in.
#[test]
fn no_click_goes_through_a_flat_mesh() {
    let desk = Desk::open(|| {});
    for (kind, top) in [("grid", 0.0), ("box_mesh", 0.5)] {
        let parts = made(&desk, &scene(shape(kind, "{}"), &PLACES[..3]), &Parts::default()).0;
        for part in parts.all.iter() {
            let mut alone = parts.clone();
            alone.all = vec![part.clone()].into();
            let up = part.place.way([0.0, 0.0, 1.0]);
            for i in 0..1000 {
                let [x, y] = [0.618, 0.755].map(|by| (f64::from(i) * by).fract() * 0.9 - 0.45);
                let to = part.place.point([x, y, top]);
                let from: [f64; 3] = std::array::from_fn(|k| to[k] + up[k] * 5.0 + [x, y, x * y][k] * 4.0);
                let way: [f64; 3] = std::array::from_fn(|k| to[k] - from[k]);
                let far = way.iter().map(|x| x * x).sum::<f64>().sqrt();
                let met = alone.hit(from, way.map(|x| x / far), [0.0; 2]).map(|(far, _)| far);
                assert!(
                    met.is_some_and(|met| (met - far).abs() < 1e-4),
                    "{kind}: {met:?}, not {far}"
                );
            }
        }
    }
}

/// A stretched box looks like a box of that size, the light on it too, and a mirrored cone like one that stands on its tip.
#[test]
fn scale_looks_like_size() {
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, mut viewer) = (
        Turns::new(&card).unwrap(),
        Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap(),
    );
    let size = [320, 240];
    let turn = r#""location": [1, 0.5, 0], "rotation": [20, 30, 40]"#;
    let bodies = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let pairs = [
        (
            "field_box",
            bodies(r#"{"size": [1, 1, 1]}"#, r#"{"size": [2, 0.5, 1.5]}"#),
            "[2, 0.5, 1.5]",
        ),
        (
            "field_cone",
            bodies(
                r#"{"bottom_radius": 0.8, "top_radius": 0.2}"#,
                r#"{"bottom_radius": 0.2, "top_radius": 0.8}"#,
            ),
            "[1, 1, -1]",
        ),
    ];
    for (kind, (plain, sized), scale) in pairs {
        for flat in [false, true] {
            let camera = Camera {
                target: [1.0, 0.5, 0.0],
                flat,
                ..Camera::FIRST
            };
            let mut picture = |settings: &str, place: String| {
                let scene = scene(shape(kind, settings), &[&place]);
                let parts = made(&desk, &scene, &Parts::default()).0;
                drawn(&mut turns, &mut viewer, &parts, &camera, size)
            };
            let scaled = picture(&plain, format!("{{{turn}, \"scale\": {scale}}}"));
            let same = picture(&sized, format!("{{{turn}}}"));
            let off = scaled.iter().zip(&same).filter(|(a, b)| a.abs_diff(**b) > 6).count();
            let seen = same.chunks(4).filter(|p| p[0].abs_diff(p[1]) > 8).count();
            assert!(seen > 2000 && off < seen / 50, "{kind}: {off} differ, {seen} seen");
        }
    }
    // faces look like the shape with the same surface
    let mut picture = |kind| {
        let parts = made(&desk, &scene(shape(kind, "{}"), &PLACES), &Parts::default()).0;
        drawn(&mut turns, &mut viewer, &parts, &Camera::FIRST, size)
    };
    let (faces, solid) = (picture("box_mesh"), picture("field_box"));
    let off = faces.iter().zip(&solid).filter(|(a, b)| a.abs_diff(**b) > 6).count();
    assert!(off < 1000, "{off} differ"); // along edges
    // and so does a mesh of a surface, sharp at its edges and with the light of a round one where it is round
    let mut picture = |nodes: &[_], wires: &[&str]| {
        let parts = made(&desk, &wired(nodes, wires), &Parts::default()).0;
        assert!(!parts.all[0].shape.partly);
        drawn(&mut turns, &mut viewer, &parts, &Camera::FIRST, size)
    };
    let solids = [
        ("box", "field_box", r#"{"round": 0.2}"#),
        ("tube", "field_cylinder", r#"{"radius": 0.3, "height": 2}"#),
    ];
    let add = ("add", "field_boolean", r#"{"mode": "union"}"#);
    // a mirror needs a mesh, and changes nothing here
    let through = ("through", "field_mirror", "{}");
    let into = ["box.field add.a", "tube.field add.b"];
    let solid = picture(&[solids[0], solids[1], add], &into);
    let mesh = picture(
        &[solids[0], solids[1], add, through],
        &[into[0], into[1], "add.field through.field"],
    );
    let off = mesh.iter().zip(&solid).filter(|(a, b)| a.abs_diff(**b) > 6).count();
    assert!(off < 1000, "{off} differ");
    // and 14 km from the middle of the world it is as steady as in it
    let mut at = |x: f64| {
        let place = format!(r#"{{"location": [{x}, {x}, 0], "rotation": [20, 30, 40], "scale": [2, 1, -1]}}"#);
        let parts = made(&desk, &scene(shape("field_box", "{}"), &[&place]), &Parts::default()).0;
        let camera = Camera {
            target: [x, x, 0.0],
            distance: 1.0,
            ..Camera::FIRST
        };
        drawn(&mut turns, &mut viewer, &parts, &camera, size)
    };
    let (near, far) = (at(0.0), at(10_000.0));
    let off = near.iter().zip(&far).filter(|(a, b)| a.abs_diff(**b) > 6).count();
    assert!(off < 100, "{off} differ far away");
    assert_eq!(card.mistakes(), 0);
}

/// Apply takes any scale into any shape, mirrored and leaning too, and nothing moves.
#[test]
fn what_is_applied_stays_where_it_is() {
    let desk = Desk::open(|| {});
    let nodes = [
        (
            "box",
            "field_box",
            r#"{"size": [1, 0.6, 0.4], "center": [0.2, 0.1, 0]}"#,
        ),
        ("ball", "field_sphere", r#"{"radius": 0.35, "center": [0, 0, 0.3]}"#),
        ("faces", "box_mesh", r#"{"size": [1, 0.6, 0.4]}"#),
        (
            "both",
            "field_boolean",
            r#"{"mode": "union", "radius": 0.1, "seam": "round"}"#,
        ),
    ];
    for (shown, slant) in [("both", [0.2, 0.4]), ("faces", [0.0; 2])] {
        let mut scene = wired(&nodes, &["box.field both.a", "ball.field both.b"]);
        let mut object = Object::new("all", Some(shown));
        let place =
            r#"{"location": [0.3, 0, 0.2], "rotation": [20, 30, 40], "scale": [2, -0.7, 0.3], "origin": [0.3, 0, 0]}"#;
        let Value::Map(place) = Value::read(place).unwrap() else {
            panic!()
        };
        place.iter().for_each(|(name, value)| object.set(name, value.clone()));
        let [a, b] = slant;
        object.set("slant", [1.0, a, 0.0, a, 1.0, b, 0.0, 0.0, 1.0].into());
        scene.set_object("all", object);
        let before = made(&desk, &scene, &Parts::default()).0;
        let mut edit = Edit::new(State {
            scene,
            picked: ["all".into()].into(),
            ..State::default()
        });
        let args = command("apply_all").unwrap().ready(&Args::default());
        change(&mut edit, "apply_all", &args).unwrap();
        let after = made(&desk, &edit.state.scene, &Parts::default()).0;
        assert_eq!(after.all[0].place.turn, Matrix::NONE.turn);
        let mut met = 0;
        for i in 0..400 {
            let [x, y] = [0.618, 0.755].map(|by| (f64::from(i) * by).fract() * 1.6 - 0.6);
            let hit = |parts: &Parts| parts.hit([x, y, 5.0], [0.0, 0.0, -1.0], [0.0; 2]).map(|hit| hit.0);
            let (was, is) = (hit(&before), hit(&after));
            met += usize::from(was.is_some() && is.is_some());
            let near = was.zip(is).is_none_or(|(a, b)| (a - b).abs() < 1e-5);
            assert!(near, "{shown}: {was:?} is {is:?} now");
        }
        assert!(met > 50, "{shown}: {met}");
    }
}

/// The hall is made of 5,032 nodes beside its lights. Changing the box a crate starts with is work for that crate and for nothing else.
#[test]
fn a_change_is_work_for_what_hangs_on_it() {
    let desk = Desk::open(|| {});
    let mut scene = practice();
    let (first, all) = made(&desk, &scene, &Parts::default());
    let after: HashMap<Name, Name> = scene.wires().map(|w| (w.from.clone(), w.to.clone())).collect();
    let chain = |name: &Name| std::iter::successors(Some(name), |n| after.get(*n)).count();
    let (name, node) = scene
        .nodes()
        .iter()
        .find(|(name, node)| *node.kind == *"field_box" && chain(name) > 1)
        .unwrap();
    let (name, mut node, chain) = (name.clone(), (**node).clone(), chain(name));
    node.set("size", [0.5, 0.6, 0.7].into());
    scene.set_node(&name, node);
    let (then, worked) = made(&desk, &scene, &first);
    assert!(
        all == 5032 && worked == chain,
        "{worked} of {all} for a chain of {chain}"
    );
    let same = first.all.iter().zip(then.all.iter()).filter(|(a, b)| Arc::ptr_eq(a, b));
    assert_eq!((then.all.len(), same.count()), (2406, 2405));
}

/// Everything that can change with the frame: by its own keys, by what it goes along with or by, by the nodes of its shape.
fn everything_moves(shapes_too: bool) -> Scene {
    let text = r#"{"format": {"name": "orrastra-scene", "version": 2}, "graph": {
        "nodes": {
            "box": {"type": "field_box"},
            "grows": {"type": "field_sphere", "action": "grow"},
            "goes": {"type": "field_move", "params": {"end": [3, 0, 0], "seconds": 1}},
            "arrives": {"type": "field_move", "params": {"end": [0, 3, 0], "start_frame": 2, "seconds": 0.1}},
            "leans": {"type": "field_stretch", "action": "lean"},
            "ring": {"type": "curve_shape"}},
        "objects": {
            "still": {"node": "box", "location": [9, 9, 9], "origin": [1, 0, 0]},
            "keyed": {"node": "box", "action": "walk", "origin": [0.5, 0, 0]},
            "child": {"node": "box", "parent": "keyed", "location": [0, 2, 0]},
            "grandchild": {"node": "box", "parent": "child", "location": [0, 2, 0]},
            "empty": {"action": "walk", "location": [0, 0, 5]},
            "of an empty": {"node": "box", "parent": "empty"},
            "still empty": {"location": [1, 2, 3]},
            "copies": {"node": "box", "constraints": [{"id": "c", "type": "copy_location", "target": "grandchild"}]},
            "copies what is still": {"node": "box", "constraints": [{"id": "c", "type": "copy_location", "target": "still"}]},
            "slides in": {"node": "box", "action": "slide", "constraints":
                [{"id": "c", "type": "copy_location", "target": "still", "influence": 0}]},
            "trails": {"node": "box", "action": "walk", "constraints": [{"id": "l", "type": "lag", "frames": 6}]},
            "flat for a while": {"node": "box", "action": "flat"},
            "comes and goes": {"node": "box", "action": "blink"},
            "hops": {"node": "box", "action": "hop"},
            "goes over": {"node": "box", "parent": "still", "parent_later": [{"frame": 5, "parent": "still empty"}]},
            "path": {"node": "ring"},
            "on the path": {"node": "box", "constraints": [{"id": "p", "type": "follow_path", "target": "path"}]}},
        "actions": {
            "walk": {"channels": {"location.x": [[0, 0, "linear"], [10, 5, "linear"]], "rotation.z": [[0, 0], [10, 90]]}},
            "slide": {"channels": {"constraints.c.influence": [[2, 0], [8, 1]]}},
            "flat": {"channels": {"scale.y": [[0, 1, "constant"], [3, 0, "constant"], [6, 1, "constant"]]}},
            "blink": {"channels": {"view": [[0, false, "constant"], [4, true, "constant"], [7, false, "constant"]]}},
            "hop": {"channels": {"location.z": [{"f": 0, "v": 0, "i": "bezier", "ht": "free", "hr": [3, 4]},
                {"f": 10, "v": 0, "i": "bezier", "ht": "free", "hl": [-3, 4]}]}},
            "lean": {"channels": {"shear.x": [[0, 0.1], [10, 1]]}},
            "grow": {"channels": {"radius": [[0, 0.5], [10, 2]]}}}}}"#;
    let mut scene = Scene::read(text).unwrap();
    scene.add_wire(Wire::new("box", "field", "goes", "field"));
    scene.add_wire(Wire::new("box", "field", "arrives", "field"));
    scene.add_wire(Wire::new("box", "field", "leans", "field"));
    if shapes_too {
        scene.set_object("grower", Object::new("grower", Some("grows")));
        scene.set_object("comer", Object::new("comer", Some("arrives")));
        scene.set_object("leaner", Object::new("leaner", Some("leans"))); // drawn as a mesh
        scene.set_object("goer", Object::new("goer", Some("goes")));
        let mut hangs = Object::new("hangs", Some("box"));
        hangs.set("parent", "goer".into());
        scene.set_object("hangs", hangs);
    }
    scene
}

/// While it plays only what can change is worked out. That must be the same as working out the whole scene at that frame.
#[test]
fn a_played_frame_is_the_same_as_one_jumped_to() {
    let desk = Desk::open(|| {});
    for shapes_too in [false, true] {
        let scene = everything_moves(shapes_too);
        let mut played = Parts::default();
        for frame in [0.0, 1.0, 2.0, 3.0, 4.0, 4.5, 5.0, 7.0, 8.0, 10.0, 0.0, 6.0] {
            let time = Time { frame, fps: 24.0 };
            let before = played.clone();
            // the version is the same all the while, as in the window
            desk.engine()
                .want("view", 1, &scene, time, Urgency::View, move |scene| {
                    Parts::wants(scene, time)
                });
            let results = loop {
                let results = desk.engine().results("view");
                if results.done && results.time == time {
                    break results;
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            let of = |version, old: &Parts| {
                meshed(&desk, false, |surfaces| {
                    of(&desk, &scene, version, time, &results, surfaces, old)
                })
            };
            played = of(1, &before);
            let jumped = of(2, &Parts::default());
            assert!(played.waits.is_none() && played.shows(1, time));
            let all = |parts: &Parts| -> Vec<_> {
                let one = |p: &Arc<orrastra_view::Part>| {
                    let bodies: Vec<_> = p.shape.bodies.iter().map(|b| b.bounds).collect();
                    (p.object.clone(), p.place, p.origin, bodies)
                };
                parts.all.iter().map(one).collect()
            };
            for (a, b) in all(&played).iter().zip(&all(&jumped)) {
                let same = a.3 == b.3;
                assert!(
                    (&a.0, a.1, a.2) == (&b.0, b.1, b.2) && same,
                    "{} or {} at frame {frame}",
                    a.0,
                    b.0
                );
                assert_eq!(played.origin(&a.0), Some(a.2));
            }
            assert_eq!(played.all.len(), jumped.all.len(), "at frame {frame}");
            let empties =
                |parts: &Parts| -> Vec<_> { parts.empties.iter().map(|e| (e.object.clone(), e.frame)).collect() };
            assert!(
                empties(&played) == empties(&jumped) && jumped.empties.len() == 2,
                "at frame {frame}"
            );
            // and what stands still is not made anew
            if frame != 0.0 {
                for id in ["still", "copies what is still"] {
                    let [a, b] = [&before, &played].map(|p| p.all[p.places[id] as usize].clone());
                    assert!(Arc::ptr_eq(&a, &b), "{id} at frame {frame}");
                }
            }
        }
    }
}

/// After a change only what it touches is worked out. That must be the same as working out the whole new scene, whatever is changed
/// and whatever goes along with it.
#[test]
fn a_changed_scene_is_the_same_as_one_just_opened() {
    let desk = Desk::open(|| {});
    let mut scene = everything_moves(true);
    let names: Vec<Name> = scene.objects().iter().map(|(id, _)| id.clone()).collect();
    let nodes = ["box", "grows", "goes", "leans", "ring"];
    // numbers that look like chance and are the same each time
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut roll = |sides: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % sides as u64) as usize
    };
    let mut time = Time { frame: 0.0, fps: 24.0 };
    let (mut shown, meshes) = (Parts::default(), RefCell::new(Arc::<Surfaces>::default()));
    let mut before = vec![scene.clone()];
    for step in 1..=300u64 {
        let id = &names[roll(names.len())];
        let mut object = scene
            .objects()
            .get(id)
            .map_or(Object::new(id, Some("box")), |o| (**o).clone());
        let what = roll(12);
        match what {
            0..=2 => object.set("location", [roll(9) as f64, roll(9) as f64, 1.0].into()),
            3 => object.set("node", nodes[roll(nodes.len())].into()),
            4 => object.set("view", (roll(2) == 0).into()),
            5 => object.set("selectable", (roll(2) == 0).into()),
            6 => object.set("scale", [1.0, roll(3) as f64, 1.0].into()),
            _ => {}
        }
        match what {
            0..=6 => scene.set_object(id, object),
            7 => scene.remove_object(id),
            8 => {
                let mut all = (**scene.nodes().get("box").unwrap()).clone();
                all.set("size", [1.0 + roll(4) as f64, 1.0, 1.0].into());
                scene.set_node("box", all);
            }
            9 => {
                // what hangs on the shape goes along, though no object is another one
                let mut goes = (**scene.nodes().get("goes").unwrap()).clone();
                goes.set("end", [roll(5) as f64, 0.0, 0.0].into());
                scene.set_node("goes", goes);
            }
            10 => time.frame = roll(11) as f64,
            _ => scene = before[roll(before.len())].clone(), // undone
        }
        before.push(scene.clone());
        // as in the window: once when the scene is there, and again when its results are
        let results = desk.engine().results("view");
        let half = of(&desk, &scene, step, time, &results, &meshes.take(), &shown);
        desk.engine()
            .want("view", step, &scene, time, Urgency::View, move |scene| {
                Parts::wants(scene, time)
            });
        let results = loop {
            let results = desk.engine().results("view");
            if results.done && results.version == step {
                break results;
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        shown = meshed(&desk, false, |surfaces| {
            of(&desk, &scene, step, time, &results, surfaces, &half)
        });
        let anew = meshed(&desk, false, |surfaces| {
            meshes.replace(surfaces.clone());
            of(&desk, &scene, step, time, &results, surfaces, &Parts::default())
        });
        assert!(shown.waits.is_none() && shown.shows(step, time));
        let all = |parts: &Parts| -> Vec<String> {
            let one = |p: &Arc<orrastra_view::Part>| {
                let bodies: Vec<_> = p.shape.bodies.iter().map(|b| b.bounds).collect();
                let at = (p.place, p.origin, p.selectable);
                format!("{} {} {at:?} {bodies:?}", p.object, p.node)
            };
            let empties = parts.empties.iter().map(|e| (e.object.clone(), e.frame, e.selectable));
            let empties = empties.map(|e| format!("{e:?}"));
            parts.all.iter().map(one).chain(empties).collect()
        };
        assert_eq!(all(&shown), all(&anew), "change {step}, of kind {what}, to {id}");
        assert_eq!(shown.less, anew.less, "change {step}, of kind {what}, to {id}");
    }
}

/// An object with keys was held back for 0.1 s at each frame, as if its shape were to change with it.
#[test]
fn only_a_shape_that_changes_with_time_is_waited_for() {
    let desk = Desk::open(|| {});
    let at = |frame| Time { frame, fps: 24.0 };
    let still = everything_moves(false);
    let mut moving = still.clone();
    let mut grower = Object::new("grower", Some("grows"));
    grower.set("action", "walk".into());
    moving.set_object("grower", grower);
    // one that moves, but not between these frames
    let mut over = still.clone();
    over.set_object("comer", Object::new("comer", Some("arrives")));
    let mut comer = Object::new("moving comer", Some("arrives"));
    comer.set("action", "walk".into());
    over.set_object("moving comer", comer);
    for (scene, waits) in [(still, false), (over, false), (moving, true)] {
        let first = made_at(&desk, &scene, at(0.0), &Parts::default(), false).0;
        // the results are still those of frame 0
        let results = desk.engine().results("view");
        let next = of(
            &desk,
            &scene,
            results.version,
            at(1.0),
            &results,
            &Arc::default(),
            &first,
        );
        assert_eq!(next.waits.is_some(), waits);
        let keyed = |parts: &Parts| parts.all[parts.places["keyed"] as usize].place;
        assert_eq!(keyed(&next) == keyed(&first), waits, "all of it waits, or nothing");
        // they come, and both change together
        let last = made_at(&desk, &scene, at(1.0), &next, false).0;
        assert!(last.waits.is_none() && last.of.1 == at(1.0));
    }
}

/// An object that is moved and gets a shape that takes long stays where it was meanwhile, and then goes where it belongs.
#[test]
fn what_waited_for_its_shape_goes_to_its_new_place() {
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    scene.set_node("box", shape("field_box", "{}"));
    scene.set_node("ball", shape("field_sphere", "{}"));
    scene.set_object("thing", Object::new("thing", Some("box")));
    let first = made(&desk, &scene, &Parts::default()).0;
    let mut thing = Object::new("thing", Some("ball"));
    thing.set("location", [5.0, 0.0, 0.0].into());
    scene.set_object("thing", thing);
    let (engine, time) = (desk.engine(), Time::first(&scene));
    let version = 1 << 40;
    let of = |old: &Parts| {
        let results = engine.results("view");
        of(&desk, &scene, version, time, &results, &Arc::default(), old)
    };
    let held = of(&first);
    assert!(held.waits.is_some());
    std::thread::sleep(HOLD);
    let late = of(&held); // its new shape is still not there
    assert_eq!(late.all[0].place, first.all[0].place);
    engine.want("view", version, &scene, time, Urgency::View, move |scene| {
        Parts::wants(scene, time)
    });
    while engine.results("view").version != version || !engine.results("view").done {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(of(&late).all[0].place.at[0], 5.0);
}

/// What stands on a face is not seen at the new place of that before the face is there.
#[test]
fn what_follows_a_part_waits_for_its_shape() {
    let desk = Desk::open(|| {});
    let of_size = |tall: f64| {
        let mut scene = Scene::new();
        let size = format!(r#"{{"size": [1, 1, {tall}], "center": [0, 0, 0]}}"#);
        scene.set_node("box", shape("field_box", &size));
        scene.set_object("plate", Object::new("plate", Some("box")));
        let mut pin = Object::new("pin", None);
        pin.set("parent", "plate".into());
        pin.set("parent_type", "PART".into());
        let top = Matrix::moved([0.0, 0.0, 0.5 * tall]).value();
        pin.set("parent_part", Value::Map([("frame".into(), top)].into_iter().collect()));
        scene.set_object("pin", pin);
        scene
    };
    let low = of_size(1.0);
    let first = made(&desk, &low, &Parts::default()).0;
    let tall = of_size(3.0);
    let (engine, time) = (desk.engine(), Time::first(&tall));
    let (version, results) = (1 << 40, engine.results("view"));
    let next = of(&desk, &tall, version, time, &results, &Arc::default(), &first);
    assert!(next.waits.is_some());
    assert_eq!(next.empties[0].frame.at[2], 0.5, "it left without the face");
    let last = made(&desk, &tall, &next).0;
    assert!(last.waits.is_none() && last.empties[0].frame.at[2] == 1.5);
}

/// A step that is not here yet is left out, and the rest still shows.
#[test]
fn a_shape_goes_through_what_is_not_here_yet() {
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    scene.set_node("box", shape("field_box", "{}"));
    scene.set_node("later", shape("field_groove", "{}"));
    scene.add_wire(Wire::new("box", "field", "later", "field"));
    scene.set_object("thing", Object::new("thing", Some("later")));
    let parts = made(&desk, &scene, &Parts::default()).0;
    assert!(parts.all[0].shape.partly);
    assert_eq!(
        parts
            .hit([0.0, 0.0, 9.0], [0.0, 0.0, -1.0], [0.0; 2])
            .map(|(far, _)| (far * 1e3).round()),
        Some(8500.0)
    );
}

/// One geometry that can't be drawn used to hold back all others, at every later change.
#[test]
fn what_cant_be_drawn_holds_nothing_back() {
    let desk = Desk::open(|| {});
    let mut scene = crowd();
    let text = r#"{"name": "instance", "type": "string", "text": "seven"}"#;
    scene.set_node("odd", shape("attribute_create", text));
    scene.add_wire(Wire::new("many", "geometry", "odd", "geometry"));
    scene.set_object("odd", Object::new("odd", Some("odd")));
    scene.set_object("box", Object::new("box", Some("box")));
    let parts = made(&desk, &scene, &Parts::default()).0;
    assert!(parts.places.contains_key("box") && !parts.places.contains_key("odd"));
    assert_eq!(parts.less, [0, 1]);
}

/// A copy scaled to nothing one way is not there, neither for the eye nor for a click, as an object is.
#[test]
fn flat_copies_are_not_there() {
    let desk = Desk::open(|| {});
    let copies = |scale: &str| {
        let scale = format!(r#"{{"scale": {scale}, "rotation": [20, 30, 40]}}"#);
        let nodes = [
            ("one", "grid", r#"{"rows": 2, "columns": 2}"#),
            ("box", "box_mesh", "{}"),
            ("all", "instance_on_points", scale.as_str()),
        ];
        let scene = wired(&nodes, &["one.geometry all.points", "box.geometry all.things"]);
        made(&desk, &scene, &Parts::default()).0.all.len()
    };
    assert_eq!([copies("[1, 1, 0]"), copies("[1, 1, 0.001]")], [0, 1]);
}

/// Shapes of every kind, moved, turned, cut and joined, and where the old app says rays meet them (tests/old-app/shapes.py).
#[test]
fn shapes_are_where_the_old_app_has_them() {
    let desk = Desk::open(|| {});
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/old-app/answers/shapes.json");
    let Value::Map(all) = Value::read(&std::fs::read_to_string(file).unwrap()).unwrap() else {
        panic!("not a scene");
    };
    let list = |name| all.get(name).and_then(Value::list).unwrap();
    let mut scene = Scene::new();
    for node in list("nodes") {
        let Value::Map(node) = node else { panic!("no node") };
        let Some(Value::Map(settings)) = node.get("params") else {
            panic!("no settings")
        };
        let made = Node::new(node.text("type").unwrap(), settings.clone(), [0.0; 2]);
        scene.set_node(node.text("id").unwrap(), made);
    }
    for wire in list("wires") {
        let [from, to, into] = [0, 1, 2].map(|i| wire.list().unwrap()[i].text().unwrap());
        scene.add_wire(Wire::new(from, "field", to, into));
    }
    let (mut met, mut wrong) = (0, vec![]);
    for rays in list("rays").chunk_by(|a, b| a.list().unwrap()[0] == b.list().unwrap()[0]) {
        let name = rays[0].list().unwrap()[0].text().unwrap();
        let mut one = scene.clone();
        one.set_object("thing", Object::new("thing", Some(name)));
        let parts = made(&desk, &one, &Parts::default()).0;
        assert!(
            parts.all.len() == 1 && !parts.all[0].shape.partly,
            "{name} is not all there"
        );
        for ray in rays {
            let ray = ray.list().unwrap();
            let [x, y, z, a, b, c] = ray[1].numbers().unwrap();
            let (want, ours) = (ray[2].number(), parts.hit([x, y, z], [a, b, c], [0.0; 2]).map(|h| h.0));
            met += usize::from(want.is_some());
            if want.is_some() != ours.is_some() || want.zip(ours).is_some_and(|(a, b)| (a - b).abs() > 2e-5) {
                wrong.push(format!("{name}: {want:?} there, {ours:?} here"));
            }
        }
    }
    assert!(met > 200 && wrong.is_empty(), "{met} met, wrong: {wrong:#?}");
}

/// Each type of shape by itself, with all its settings, is drawn where it is. That it is where the old app has it is tested in
/// crates/nodes.
#[test]
fn each_type_of_shape_is_drawn_in_full() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/old-app/answers/nodes/");
    let read = |name: &str| std::fs::read_to_string(format!("{folder}{name}")).unwrap();
    let map = |text: &str| match Value::read(text).unwrap() {
        Value::Map(map) => map,
        _ => panic!("not a case"),
    };
    let put = |scene: &mut Scene, case: &Map| {
        for (name, node) in case.map("nodes").unwrap().iter() {
            let Value::Map(node) = node else { panic!("no node") };
            let settings = node.map("params").cloned().unwrap_or_default();
            let mut made = Node::new(node.text("type").unwrap(), settings, [0.0; 2]);
            if let Some(keys) = node.map("keys") {
                let mut action = Action::new("Keys");
                for (channel, keys) in keys.iter() {
                    action.set_channel(channel, Some(keys.clone()));
                }
                scene.set_action("keys", Some(action));
                made.set_all("action", "keys".into());
            }
            scene.set_node(name, made);
        }
        for wire in case.get("wires").and_then(Value::list).unwrap_or_default() {
            let [from, to] = [0, 1].map(|i| wire.list().unwrap()[i].text().unwrap().split_once('.').unwrap());
            scene.add_wire(Wire::new(from.0, from.1, to.0, to.1));
        }
    };
    let mut sources = Scene::new();
    put(&mut sources, &map(&read("sources.json")));
    sources.set_object("thing", Object::new("thing", Some("it")));

    let desk = Desk::open(|| {});
    let (mut met, mut meshes, mut wrong) = (0, HashMap::new(), vec![]);
    let files = ["shapes.jsonl", "moves.jsonl", "curves-and-surfaces.jsonl"].map(read);
    for case in files.iter().flat_map(|file| file.lines()).map(map) {
        let field = case.map("result").and_then(|all| all.map("field"));
        let Some(rays) = field.and_then(|field| field.get("rays")).and_then(Value::list) else {
            continue;
        };
        let mut scene = sources.clone();
        put(&mut scene, &case);
        let frame = case.get("frame").and_then(Value::number).unwrap_or(0.0);
        let at = |finer| made_at(&desk, &scene, Time { frame, fps: 24.0 }, &Parts::default(), finer).0;
        let mut parts = at(false);
        let results = desk.engine().results("view");
        let outcome = results.all.values().next().unwrap();
        let Some(Data::Field(shape)) = outcome.data.as_ref().map(|all| &all[0]) else {
            continue; // painted, or of a type that is not here yet
        };
        let gauge = Gauge::new(shape);
        let name = [case.text("type"), case.text("name")].map(|name| name.unwrap().to_string());
        // a mesh takes longer than a recipe, and all are made in one way
        let meshed = meshes.entry(name[0].clone()).or_insert(0);
        *meshed += usize::from(Surfaces::default().lack(&parts, false));
        if *meshed > 2 || gauge.is_endless() {
            continue; // rays start where an endless one isn't drawn any more
        }
        let mut finer = false;
        for ray in rays {
            let ray = ray.list().unwrap();
            let [from, way] = [0, 1].map(|i| ray[i].numbers::<3>().unwrap());
            let is = gauge.probe().hit(from, way, f64::INFINITY).map(|found| found.far);
            let same = |seen: Option<f64>| {
                seen.is_some() == is.is_some() && seen.zip(is).is_none_or(|(a, b)| (a - b).abs() < 5e-5)
            };
            let seen = |parts: &Parts| parts.hit(from, way, [0.0; 2]).map(|hit| hit.0);
            if !finer && !same(seen(&parts)) {
                (parts, finer) = (at(true), true);
            }
            met += usize::from(is.is_some());
            if !same(seen(&parts)) {
                wrong.push(format!("{name:?}: {is:?}, seen {:?}", seen(&parts)));
            }
        }
    }
    println!("{met} rays met, drawn as meshes: {meshes:?}");
    assert!(met > 700 && wrong.is_empty(), "{wrong:#?}");
}

/// A plate with 2,000 holes one after the other, a hull of 200 m with a groove of 2 mm, and a screw of 2 mm.
#[test]
fn long_large_and_small_shapes_are_met_where_they_are() {
    let mut scene = Scene::new();
    let mut put = |id: &str, kind: &str, settings: &[(&str, Value)]| {
        let settings = settings
            .iter()
            .map(|(name, value)| ((*name).into(), value.clone()))
            .collect();
        scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
    };
    let cut = [("mode", "subtract".into())];
    put(
        "s0",
        "field_box",
        &[("size", [54.0, 44.0, 2.0].into()), ("center", [24.5, 19.5, 0.0].into())],
    );
    for i in 0..2000 {
        let at = [f64::from(i % 50), f64::from(i / 50), 0.0];
        put(
            &format!("h{i}"),
            "field_cylinder",
            &[("radius", 0.35.into()), ("height", 4.0.into()), ("center", at.into())],
        );
        put(&format!("s{}", i + 1), "field_boolean", &cut);
    }
    put("hull", "field_box", &[("size", [200.0, 30.0, 20.0].into())]);
    put(
        "groove",
        "field_box",
        &[
            ("size", [0.002, 40.0, 0.004].into()),
            ("center", [80.0, 0.0, 10.0].into()),
        ],
    );
    put("grooved", "field_boolean", &cut);
    put(
        "screw",
        "field_cylinder",
        &[("radius", 0.001.into()), ("height", 0.002.into())],
    );
    for i in 0..2000 {
        scene.add_wire(Wire::new(&format!("s{i}"), "field", &format!("s{}", i + 1), "a"));
        scene.add_wire(Wire::new(&format!("h{i}"), "field", &format!("s{}", i + 1), "b"));
    }
    scene.add_wire(Wire::new("hull", "field", "grooved", "a"));
    scene.add_wire(Wire::new("groove", "field", "grooved", "b"));
    let desk = Desk::open(|| {});
    let down = [0.0, 0.0, -1.0];
    for (node, high, places) in [
        (
            "s2000",
            1.0,
            vec![
                ([0.0, 0.0], None),
                ([49.0, 39.0], None),
                ([30.5, 20.5], Some(1.0)),
                ([-2.0, 7.0], Some(1.0)),
            ],
        ),
        (
            "grooved",
            10.0,
            vec![
                ([80.0, 5.0], Some(9.998)),
                ([80.0012, 5.0], Some(10.0)),
                ([79.9992, -9.0], Some(9.998)),
                ([-99.9999, 0.0], Some(10.0)),
            ],
        ),
        (
            "screw",
            0.001,
            vec![([0.0, 0.00099], Some(0.001)), ([0.0, 0.00101], None)],
        ),
    ] {
        scene.set_object("thing", Object::new("thing", Some(node)));
        let parts = made(&desk, &scene, &Parts::default()).0;
        assert!(!parts.all[0].shape.partly);
        for (at, is) in places {
            for far in [0.1, 3.0, 40.0] {
                let seen = parts
                    .hit([at[0], at[1], high + far], down, [0.0; 2])
                    .map(|hit| high + far - hit.0);
                let same = seen.is_some() == is.is_some()
                    && seen.zip(is).is_none_or(|(a, b): (f64, f64)| (a - b).abs() < 2e-5);
                assert!(same, "{node} at {at:?} from {far}: {seen:?}, not {is:?}");
            }
        }
    }
}

/// Files can hold these; one of them once took all the memory, the other never ended.
#[test]
fn shapes_made_of_themselves_do_no_harm() {
    let object = |scene: &mut Scene, node: &str| scene.set_object("thing", Object::new("thing", Some(node)));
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
    let desk = Desk::open(|| {});
    let (first, _) = made(&desk, &twice, &Parts::default());
    assert!(first.all.len() == 1 && !first.all[0].shape.partly);
    let (again, _) = made(&desk, &twice, &first);
    assert!(Arc::ptr_eq(&first.all[0], &again.all[0]), "nothing changed");
    assert!(made(&desk, &ring, &Parts::default()).0.all.is_empty());
    let why = desk.engine().results("view").wrong["a"].clone();
    assert_eq!(why, Wrong::Failed("Its wires go in a circle".into()));
}

/// Lines and points have no side to follow a ray to, so a click a few pixels beside them counts too, and none farther away.
#[test]
fn lines_and_points_are_picked_where_they_are_seen() {
    let desk = Desk::open(|| {});
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, mut viewer) = (
        Turns::new(&card).unwrap(),
        Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap(),
    );
    let blade = r#"{"origin": [0.1, 0, 0], "direction": [0.2, 0.3, 1], "length": 0.7, "points": 4}"#;
    let blades = wired(
        &[
            ("blade", "line", blade),
            ("ground", "grid", r#"{"size": [6, 6, 0], "rows": 5, "columns": 5}"#),
            (
                "all",
                "instance_on_points",
                r#"{"random_turn": 180, "random_size": 0.5}"#,
            ),
        ],
        &["ground.geometry all.points", "blade.geometry all.things"],
    );
    let points = wired(
        &[
            ("ground", "grid", r#"{"size": [6, 6, 0]}"#),
            ("all", "scatter", r#"{"count": 400}"#),
        ],
        &["ground.geometry all.geometry"],
    );
    let size = [600, 340];
    let mut found = [0; 2];
    for scene in [blades, points] {
        let parts = made(&desk, &scene, &Parts::default()).0;
        // from inside too, where some of it is behind the eye
        for (distance, flat) in [(9.0, false), (1.0, false), (9.0, true)] {
            let camera = Camera {
                target: [0.0; 3],
                distance,
                flat,
                ..Camera::FIRST
            };
            let plain = seen(&parts, &camera);
            let picture = drawn(&mut turns, &mut viewer, &parts, &camera, size);
            let (w, h) = (f64::from(size[0]), f64::from(size[1]));
            let met = |x: u32, y: u32, wide: f64| {
                let at = [f64::from(x) + 0.5, f64::from(y) + 0.5];
                let [from, way] = camera.ray([at[0] / h * 2.0 - w / h, 1.0 - at[1] / h * 2.0]);
                parts.hit(from, way, camera.wide(wide * 2.0 / h)).is_some()
            };
            let bright = |x: u32, y: u32| picture[(y * size[0] + x) as usize * 4 + 1] > 100;
            let all = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y)));
            let seen: Vec<_> = all.filter(|(x, y)| bright(*x, *y)).collect();
            assert!(seen.len() > 100, "only {} pixels", seen.len());
            let far = seen.iter().filter(|(x, y)| !met(*x, *y, 3.5)).count();
            assert_eq!(far, 0, "of {} pixels, {distance} m, flat: {flat}", seen.len());
            let on = (0..size[1])
                .step_by(2)
                .flat_map(|y| (0..size[0]).step_by(2).map(move |x| (x, y)));
            let dark = on.filter(|(x, y)| met(*x, *y, 0.4) && !bright(*x, *y)).count();
            assert_eq!(dark, 0, "{distance} m, flat: {flat}");
            // a box takes them by the same measure, down to a pixel
            let eye = &plain.eye;
            for i in 0..60 {
                let [x, y, wide, high] = [0.618, 0.755, 0.57, 0.819].map(|by| (f64::from(i + 1) * by).fract());
                let (x, y) = ((x * w) as u32, (y * h) as u32);
                let (x1, y1) = (
                    (x + 1 + (wide * 30.0) as u32).min(size[0]),
                    (y + 1 + (high * 30.0) as u32).min(size[1]),
                );
                let place = |x: u32, y: u32| [f64::from(x) / h * 2.0 - w / h, 1.0 - f64::from(y) / h * 2.0];
                let region = Region::square(place(x, y), place(x1, y1));
                let takes = region.takes(eye, &parts.all[0], false, 1.0 / h);
                let any =
                    |x0: u32, y0: u32, x1: u32, y1: u32, wide: f64| (y0..y1).any(|y| (x0..x1).any(|x| met(x, y, wide)));
                if any(x, y, x1, y1, 0.4) {
                    assert!(
                        takes,
                        "a box leaves out what is in it: {x} {y} to {x1} {y1}, {distance} m, flat: {flat}"
                    );
                }
                if !any(x.saturating_sub(2), y.saturating_sub(2), x1 + 2, y1 + 2, 1.5) {
                    assert!(
                        !takes,
                        "a box takes what is not in it: {x} {y} to {x1} {y1}, {distance} m, flat: {flat}"
                    );
                }
                found[usize::from(takes)] += 1;
            }
            let pointed = Shown {
                hover: Some(parts.all[0].object.clone()),
                ..plain
            };
            let around = pixels(1, &mut turns, &mut viewer, &pointed, size);
            let blue = |p: &[u8]| p[2] > 200 && p[0] < 150;
            assert!(
                around.as_chunks::<4>().0.iter().filter(|p| blue(&p[..])).count() > 100,
                "no line around it"
            );
        }
    }
    assert!(found[0] > 20 && found[1] > 20, "{found:?}");
    assert_eq!(card.mistakes(), 0);
}

/// A box with the name of what was deleted stands in each of its places, until something else is wired in there.
#[test]
fn what_is_lost_keeps_its_places() {
    let desk = Desk::open(|| {});
    let whole = {
        let mut whole = crowd();
        whole.set_node("tall", shape("box_mesh", r#"{"size": [0.1, 0.1, 0.9]}"#));
        whole.add_wire(Wire::new("tall", "geometry", "few", "things"));
        whole
    };
    let mut edit = Edit::new(State {
        scene: whole.clone(),
        ..State::default()
    });
    let args = |all: &[(&str, Value)]| Args(all.iter().map(|(n, v)| ((*n).into(), v.clone())).collect());
    let boxes = |parts: &Parts| -> Vec<usize> {
        let levels = parts.all[0].shape.bodies[0].levels().unwrap();
        let mut many = vec![0; levels.things.len()];
        for i in 0..levels.patches.len() {
            let held = levels.read(i).unwrap();
            held.groups()
                .iter()
                .for_each(|g| many[g.thing as usize] += g.many as usize);
        }
        many
    };
    let before = made(&desk, &whole, &Parts::default()).0;
    change(
        &mut edit,
        "delete_nodes",
        &args(&[("nodes", Value::List(vec!["box".into()].into()))]),
    )
    .unwrap();
    let lost = made(&desk, &edit.state.scene, &before).0;
    assert_eq!(
        boxes(&lost),
        boxes(&before),
        "no place is gone, and the other thing stands where it stood"
    );
    assert_eq!(lost.all[0].shape.lost[0].0.as_ref(), "Mesh Cube");
    // also after the file is closed
    let read = Scene::read(&edit.state.scene.write()).unwrap();
    assert_eq!(made(&desk, &read, &Parts::default()).0.all[0].shape.lost.len(), 1);

    edit.state
        .scene
        .set_node("new", shape("box_mesh", r#"{"size": [0.2, 0.3, 0.4]}"#));
    let ends = [
        ("source", "new"),
        ("output", "geometry"),
        ("target", "few"),
        ("input", "things"),
    ];
    change(&mut edit, "connect", &args(&ends.map(|(n, v)| (n, v.into())))).unwrap();
    let again = made(&desk, &edit.state.scene, &lost).0;
    assert!(again.all[0].shape.lost.is_empty());
    assert_eq!(Parts::bounds(again.all.iter()), Parts::bounds(before.all.iter()));

    // the same when it is there, but fails
    edit.state.scene.set_node("new", shape("line", r#"{"points": 1}"#));
    let failed = made(&desk, &edit.state.scene, &again).0;
    assert_eq!(failed.all[0].shape.lost[0].0.as_ref(), "Curve Line");
    assert_eq!(boxes(&failed), boxes(&before));
}

/// The picture on a node's card is made without the graphics card, also of what the view draws as a mesh.
#[test]
fn a_card_shows_what_is_bent_too() {
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    let size = r#"{"size": [2.0, 0.4, 0.4]}"#;
    scene.set_node("box", shape("field_box", size));
    scene.set_node(
        "bent",
        shape("field_simple_deform", r#"{"mode": "bend", "angle": 90.0}"#),
    );
    scene.add_wire(Wire::new("box", "field", "bent", "field"));
    for (node, object) in [("box", "straight"), ("bent", "round")] {
        scene.set_object(object, Object::new(object, Some(node)));
    }
    made(&desk, &scene, &Parts::default());
    let results = desk.engine().results("view");
    let pictures = ["box", "bent"].map(|node| {
        let data = results.all.iter().find(|(want, _)| *want.node == *node).unwrap().1;
        let data = data.data.as_ref().unwrap()[0].clone();
        assert!(reach(&data).is_some(), "{node} has a size");
        let small = in_a_job(&desk, move |bench| small(&data, [80, 60], &Surfaces::default(), bench));
        small.expect("there is something to see")
    });
    for picture in &pictures {
        let seen = picture.pixels.iter().flatten().count();
        assert!((400..4400).contains(&seen), "{seen} pixels");
    }
    assert!(pictures[0] != pictures[1]);
}

/// The picture engine gets for each thing the material its object names, else what its shape says of that part, else the scene's.
#[test]
fn things_go_to_the_engine_with_their_materials() {
    use orrastra_render::Look;
    use orrastra_scene::{Material, matter};
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    let mut add = |id: &str, kind: &str, settings: &[(&str, Value)]| {
        let settings = settings.iter().map(|(n, v)| ((*n).into(), v.clone())).collect();
        scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
    };
    add("left", "field_box", &[]);
    add("right", "field_box", &[("center", [5.0, 0.0, 0.0].into())]);
    add("steel", "field_material", &[("material", "steel".into())]);
    add("both", "field_boolean", &[("mode", "union".into())]);
    // a cut or a bend of a steel box and what the engine has no steps for is drawn from tiles, with the box beside it, and nothing is there twice
    add("block", "field_box", &[]);
    // more folds inside each other than the card has room for
    let folds = ["1", "2", "3", "4", "folded"];
    for (i, id) in folds.into_iter().enumerate() {
        let axis = ["x", "y", "z"][i % 3];
        add(id, "field_mirror", &[("axis", axis.into())]);
    }
    add("mixed", "field_boolean", &[("mode", "union".into())]);
    add(
        "cutter",
        "field_box",
        &[("center", [2.0, 1.0, 0.0].into()), ("size", [20.0, 0.3, 0.3].into())],
    );
    add("cut", "field_boolean", &[("mode", "subtract".into())]);
    add("far", "field_box", &[("center", [15.0, 0.0, 0.0].into())]);
    add("bend", "field_simple_deform", &[]);
    for all in ["cut_all", "bent_all"] {
        add(all, "field_boolean", &[("mode", "union".into())]);
    }
    for (from, to, into) in [
        ("left", "steel", "field"),
        ("steel", "both", "a"),
        ("right", "both", "b"),
        ("block", "1", "field"),
        ("1", "2", "field"),
        ("2", "3", "field"),
        ("3", "4", "field"),
        ("4", "folded", "field"),
        ("folded", "mixed", "a"),
        ("steel", "mixed", "b"),
        ("mixed", "cut", "a"),
        ("cutter", "cut", "b"),
        ("cut", "cut_all", "a"),
        ("far", "cut_all", "b"),
        ("mixed", "bend", "field"),
        ("bend", "bent_all", "a"),
        ("far", "bent_all", "b"),
    ] {
        scene.add_wire(Wire::new(from, "field", to, into));
    }
    for all in ["cut_all", "bent_all"] {
        scene.set_object(all, Object::new(all, Some(all)));
    }
    scene.set_material("gold", Some(Material::new("Gold", matter("gold").unwrap())));
    scene.set_material("oak", Some(Material::new("Oak", matter("oak").unwrap())));
    scene.set_default_material(Some("oak"));
    for (id, material) in [("plain", None), ("golden", Some("gold")), ("lost", Some("gone"))] {
        let mut object = Object::new(id, Some("both"));
        object.set("material", material.map_or(Value::Null, Value::from));
        scene.set_object(id, object);
    }
    // what comes as triangles too
    scene.set_node("mesh", Node::new("box_mesh", Default::default(), [0.0; 2]));
    let mut object = Object::new("mesh", Some("mesh"));
    object.set("material", "gold".into());
    scene.set_object("mesh", object);
    let (parts, _) = made(&desk, &scene, &Parts::default());
    let (subject, wrong) = stage::subject(&desk, &parts, &scene, &desk.engine().results("view"));
    assert_eq!(wrong, [""; 0]);
    let of = |object: &str| {
        let mut all: Vec<(f64, [f32; 3])> = vec![];
        for thing in &subject.things {
            if *parts.all[thing.id as usize].object == *object {
                let Look::Principled(look) = subject.materials[thing.material as usize].look else {
                    panic!()
                };
                all.push((thing.place[0][3], look.base_color));
            }
        }
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.into_iter().map(|(_, color)| color).collect::<Vec<_>>()
    };
    let color = |id: &str| matter(id).unwrap().color().map(|x| x as f32);
    let tagged = [color("steel"), color("oak")];
    assert_eq!(of("plain"), tagged);
    assert_eq!(of("golden"), [color("gold"); 2]);
    assert_eq!(of("mesh"), [color("gold")]);
    for all in ["cut_all", "bent_all"] {
        assert_eq!(
            of(all),
            [color("oak")],
            "{all}: one thing, and the box beside it is in it"
        );
        let mut things = subject.things.iter();
        let thing = things
            .find(|thing| *parts.all[thing.id as usize].object == *all)
            .unwrap();
        let form = &subject.forms[thing.form as usize];
        let end = |x: f32| thing.place[0][0] * f64::from(x) + thing.place[0][3];
        assert!(
            end(form.low[0]) < -0.49 && end(form.high[0]) > 15.49,
            "{all}: all of it"
        );
    }
    assert_eq!(of("lost"), tagged, "one that is gone counts as none");
    assert_eq!(subject.materials.len(), 3, "each once");
}

/// Nodes say how a material looks: numbers alone stay numbers, one surface needs no mixture, and what can't be drawn is told.
#[test]
fn nodes_say_how_a_material_looks() {
    use orrastra_geometry::{Formula, ValueKind};
    use orrastra_render::{Look, Slot};
    use orrastra_scene::{DISPLACEMENT, Material, SURFACE, matter};
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    let mut add = |id: &str, kind: &str, settings: &[(&str, Value)]| {
        let settings = settings.iter().map(|(n, v)| ((*n).into(), v.clone())).collect();
        scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
    };
    add("box", "field_box", &[]);
    add(
        "red",
        "look_surface",
        &[("colour", [0.5, 0.0, 0.0].into()), ("metallic", 1.0.into())],
    );
    add("glass", "look_lobe", &[("kind", "glass".into())]);
    add("half", "look_mix", &[("factor", 0.25.into())]);
    add("place", "value_position", &[]);
    add("later", "look_seen", &[("shadow_catcher", true.into())]);
    add("photo", "value_image", &[("image", "/not/there.png".into())]);
    for (from, out, to, into) in [("red", "shader", "half", "a"), ("glass", "shader", "half", "b")] {
        scene.add_wire(Wire::new(from, out, to, into));
    }
    let position = scene.kind_of("value_position").unwrap().outputs[0].id.clone();
    let mut give = |id: &str, feeds: &[(&str, &str, &str)]| {
        let mut material = Material::new(id, matter("gold").unwrap());
        feeds
            .iter()
            .for_each(|(to, node, out)| material.feed(to, Some((node, out))));
        scene.set_material(id, Some(material));
        let mut object = Object::new(id, Some("box"));
        object.set("material", id.into());
        scene.set_object(id, object);
    };
    give("one", &[(SURFACE, "red", "shader")]);
    give("two", &[(SURFACE, "half", "shader")]);
    give(
        "moved",
        &[
            (DISPLACEMENT, "place", &position),
            ("principled.roughness", "place", &position),
        ],
    );
    give("gone", &[(SURFACE, "nowhere", "shader")]);
    give("not yet", &[(SURFACE, "later", "shader")]);
    give("no picture", &[("principled.base_color", "photo", "colour")]);
    // the red one is inside of an asset
    let mut edit = Edit::new(State {
        scene,
        ..State::default()
    });
    for (id, param, value) in [("group_nodes", "nodes", "red"), ("create_asset", "name", "Red")] {
        let args: Args = [(param.into(), Value::from(value))].into_iter().collect();
        change(&mut edit, id, &command(id).unwrap().ready(&args)).unwrap();
    }
    let scene = edit.state.scene;
    assert!(scene.nodes().get("red").is_none());

    let (parts, _) = made(&desk, &scene, &Parts::default());
    let (subject, wrong, results) = stage::with_looks(&desk, &scene, &parts);
    let of = |id: &str| {
        let thing = subject.things.iter().find(|t| *parts.all[t.id as usize].object == *id);
        subject.materials[thing.unwrap().material as usize].clone()
    };
    let Look::Principled(red) = of("one").look else {
        panic!()
    };
    assert_eq!(
        (red.base_color, red.metallic, red.roughness),
        ([0.5, 0.0, 0.0], 1.0, 0.5)
    );
    assert!(of("one").given.is_empty() && of("one").mixture.is_none());
    let shares = of("two").mixture.unwrap().parts;
    let shares: Vec<_> = shares.iter().map(|p| p.much.everywhere().unwrap()[0]).collect();
    assert_eq!(shares, [0.75, 0.25 * 0.8], "the glass is a bit grey by itself");
    let moved = of("moved");
    assert_eq!(moved.given.len(), 4, "a number and a way");
    assert!(
        [Slot::ROUGHNESS, Slot::NORMAL]
            .iter()
            .all(|slot| moved.given.iter().any(|(s, _)| s == slot))
    );
    let Look::Principled(gold) = of("gone").look else {
        panic!()
    };
    assert_eq!(gold.metallic, 1.0, "a node that is gone is as if nothing was wired");
    let says = |id: &str, what: &str| {
        wrong
            .iter()
            .any(|w| w.starts_with(&format!("{id}: ")) && w.contains(what))
    };
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    assert!(
        says("not yet", "Shadow Catcher") && says("no picture", "/not/there.png is missing"),
        "{wrong:?}"
    );
    assert_eq!(of("no picture").look, orrastra_render::Material::cannot().look, "pink");

    // formulas that are made once more are the same for the engine, and others are not
    let views = [(Arc::default(), Tells::Lit)];
    let first = stage::next(&desk, &Subjects::default(), &parts, &scene, &results, &views);
    let second = stage::next(&desk, &first, &parts, &scene, &results, &views);
    assert!(Arc::ptr_eq(
        first.get(&views[0]).unwrap(),
        second.get(&views[0]).unwrap()
    ));
    assert_eq!(second.wrong, wrong);
    let rough = |k: f64| {
        let mut other = moved.clone();
        other.set(
            Slot::ROUGHNESS,
            Formula::attribute("x", ValueKind::Number, [0.0; 3]) * k,
        );
        other
    };
    assert!(rough(2.0) == rough(2.0) && rough(2.0) != rough(3.0));
}

/// Paint lies over what an object is made of, in either model and on each part of a mixture, and only on that object.
#[test]
fn paint_goes_to_the_engine_over_the_material() {
    use orrastra_render::{Look, Slot};
    use orrastra_scene::{Material, SURFACE, matter};
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    let mut add = |id: &str, kind: &str, settings: &[(&str, Value)]| {
        let settings = settings.iter().map(|(n, v)| ((*n).into(), v.clone())).collect();
        scene.set_node(id, Node::new(kind, settings, [0.0; 2]));
    };
    let blue = Value::from([0.0, 0.2, 0.6]);
    let on = Value::from(true);
    add("box", "field_box", &[]);
    add(
        "coat",
        "paint_fill",
        &[
            ("albedo", blue.clone()),
            ("opacity", 0.5.into()),
            ("set_specular", on.clone()),
            ("specular", 0.5.into()),
            ("set_emission", on.clone()),
            ("emission", [2.0, 0.0, 0.0].into()),
        ],
    );
    add("grain", "tex_noise", &[]);
    add("rough", "paint_fill", &[("set_albedo", false.into())]);
    add(
        "bumpy",
        "paint_fill",
        &[("set_albedo", false.into()), ("set_height", on), ("height", 2.0.into())],
    );
    add("data", "tex_data", &[]);
    add("unmade", "paint_fill", &[]);
    let layers: Vec<String> = (0..400).map(|i| format!("much{i}")).collect();
    for (i, layer) in layers.iter().enumerate() {
        add(layer, "paint_fill", &[("opacity", 0.7.into())]);
        add(&format!("{layer} where"), "mask_noise", &[("seed", (i as i64).into())]);
    }
    add("red", "look_surface", &[("colour", [0.5, 0.0, 0.0].into())]);
    add("glass", "look_lobe", &[("kind", "glass".into())]);
    add("half", "look_mix", &[]);
    for (from, out, to, into) in [
        ("coat", "layers", "rough", "layers"),
        ("grain", "texture", "rough", "roughness"),
        ("data", "texture", "unmade", "albedo"),
        ("red", "shader", "half", "a"),
        ("glass", "shader", "half", "b"),
    ] {
        scene.add_wire(Wire::new(from, out, to, into));
    }
    for (i, layer) in layers.iter().enumerate() {
        scene.add_wire(Wire::new(&format!("{layer} where"), "mask", layer, "mask"));
        if i > 0 {
            scene.add_wire(Wire::new(&layers[i - 1], "layers", layer, "layers"));
        }
    }
    let gold = matter("gold").unwrap();
    let mut open = Material::new("Open", gold);
    open.set("look.model", "openpbr".into());
    open.set("openpbr.base_color", [0.8, 0.4, 0.0].into());
    open.set("openpbr.base_weight", 0.5.into());
    let mut mixed = Material::new("Mixed", gold);
    mixed.feed(SURFACE, Some(("half", "shader")));
    for (id, material) in [("gold", Material::new("Gold", gold)), ("open", open), ("mixed", mixed)] {
        scene.set_material(id, Some(material));
    }
    for (id, material, paint) in [
        ("bare", "gold", None),
        ("coated", "gold", Some("coat")),
        ("opened", "open", Some("coat")),
        ("roughened", "gold", Some("rough")),
        ("raised", "gold", Some("bumpy")),
        ("parted", "mixed", Some("coat")),
        ("wrong", "gold", Some("unmade")),
        ("lost", "gold", Some("gone")),
        ("heavy", "gold", Some(&**layers.last().unwrap())),
    ] {
        let mut object = Object::new(id, Some("box"));
        object.set("material", material.into());
        object.set("paint", paint.map_or(Value::Null, Value::from));
        scene.set_object(id, object);
    }
    let (parts, _) = made(&desk, &scene, &Parts::default());
    let (subject, wrong, _) = stage::with_looks(&desk, &scene, &parts);
    let of = |id: &str| {
        let thing = subject.things.iter().find(|t| *parts.all[t.id as usize].object == *id);
        subject.materials[thing.unwrap().material as usize].clone()
    };
    let near = |a: [f32; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (f64::from(*a) - b).abs() < 1e-6);
    let half = |a: [f64; 3], b: [f64; 3]| std::array::from_fn(|k| (a[k] + b[k]) / 2.0);

    let Look::Principled(coated) = of("coated").look else {
        panic!()
    };
    assert!(of("coated").given.is_empty(), "the same everywhere is plain numbers");
    let blue = blue.numbers().unwrap();
    assert!(near(coated.base_color, half(gold.color(), blue)), "{coated:?}");
    assert_eq!(
        (coated.emission_color, coated.emission_strength),
        ([1.0, 0.0, 0.0], 1.0)
    );
    let Look::OpenPbr(open) = of("opened").look else {
        panic!()
    };
    assert!(
        near(open.base_color, half([0.4, 0.2, 0.0], blue)) && open.base_weight == 1.0,
        "{open:?}"
    );
    assert_eq!(open.specular_weight, 1.0, "half in the one model is 1 in the other");
    assert_eq!(
        (open.emission_color, open.emission_luminance),
        ([1.0, 0.0, 0.0], 1000.0)
    );
    for part in of("parted").mixture.unwrap().parts {
        let Look::Principled(part) = part.of.look else { panic!() };
        assert!(part.base_color[2] >= 0.3, "{part:?}");
    }
    let given = |id: &str| of(id).given.iter().map(|(slot, _)| *slot).collect::<Vec<_>>();
    assert_eq!(given("roughened"), [Slot::ROUGHNESS]);
    assert_eq!(given("raised"), [0, 1, 2].map(|k| Slot::NORMAL.part(k)));
    let bare = format!("{:?}", of("bare"));
    for id in ["wrong", "lost", "heavy"] {
        assert_eq!(format!("{:?}", of(id)), bare, "{id}: seen without its paint");
    }
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    assert!(wrong.iter().all(|why| why.starts_with("Paint: ")), "{wrong:?}");
}
