// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine draws of a plain view, beside the same view as `Viewer` draws it.

mod stage;

use std::sync::Arc;

use orrastra_core::{Camera, Desk};
use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_nodes::Results;
use orrastra_render::{Limits, Pane, Tracer};
use orrastra_scene::{Material, Name, Object, SURFACE, Scene, Wire, matter};
use orrastra_view::{Iris, Parts, Surfaces, Viewer};
use stage::{made, pixels, seen, shape, wired};

/// Shapes, meshes, lines and dots, their colors, what is picked and under the mouse, the grid, X-ray, stripes, fronts and backs of
/// faces, and a view without perspective: only along edges, also those of stripes, is a pixel here and there another one.
#[test]
fn the_engine_draws_solid_as_before() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let size = [480, 320];
    let mut scene = Scene::new();
    let kinds = [
        ("field_box", r#"{"size": [1, 0.6, 0.8]}"#),
        ("field_cylinder", "{}"),
        ("field_torus", "{}"),
        ("field_sphere", "{}"),
        ("box_mesh", "{}"),
        ("line", r#"{"direction": [0.2, 0.3, 1], "points": 4}"#),
        ("scatter", r#"{"count": 60}"#),
    ];
    for (i, (kind, settings)) in kinds.into_iter().enumerate() {
        let name = format!("t{i}");
        scene.set_node(&name, shape(kind, settings));
        let mut object = Object::new(&name, Some(&name));
        let at = [(i % 3) as f64 * 1.6 - 1.6, (i / 3) as f64 * 1.8 - 1.5, 0.3];
        object.set("location", at.into());
        if kind == "box_mesh" {
            object.set("scale", [-1.0, 1.0, 1.0].into());
        }
        scene.set_object(&name, object);
    }
    scene.set_node(
        "ground",
        shape("grid", r#"{"size": [1, 1, 0], "rows": 3, "columns": 3}"#),
    );
    scene.add_wire(Wire::new("ground", "geometry", "t6", "geometry"));
    let parts = made(&desk, &scene, &Parts::default()).0;
    assert_eq!(parts.all.len(), kinds.len());
    let subject = Arc::new(stage::subject(&desk, &parts, &Scene::new(), &Arc::new(Results::default())).0);
    for (name, flat, xray, picked, hover) in [
        ("plain", false, None, &[][..], None),
        ("flat", true, None, &[], None),
        ("xray", false, Some(0.7), &["t1"], Some("t4")),
        ("picked", false, None, &["t0", "t4", "t6"], Some("t3")),
        ("lines", false, None, &["t3"], Some("t5")),
        ("stripes", false, None, &[], None),
        ("sides", false, None, &["t0"], None),
        ("sides from inside", false, None, &[], None),
    ] {
        let camera = Camera {
            target: [0.0, 0.0, 0.3],
            distance: if name == "sides from inside" { 0.1 } else { 6.0 },
            flat,
            ..Camera::FIRST
        };
        let mut shown = seen(&parts, &camera);
        (shown.grid, shown.axes, shown.xray) = (true, true, xray);
        (shown.stripes, shown.sides) = (name == "stripes", name.starts_with("sides"));
        shown.picked = picked.iter().map(|n| Name::from(*n)).collect();
        shown.active = picked.first().map(|n| Name::from(*n));
        shown.hover = hover.map(Name::from);
        viewer.forget(0);
        let old = pixels(1, &mut turns, &mut viewer, &shown, size);
        let mut pane = Pane::new(&card, size).unwrap();
        let into = Image::new(&card, size, Format::Color).unwrap();
        tracer.plain(&mut pane, &shown.plainly(&subject), None, &into).unwrap();
        let new = into.read(&mut turns).unwrap();
        let differs = |(a, b): &(&[u8], &[u8])| (0..3).any(|k| a[k].abs_diff(b[k]) > 24);
        let other = old.chunks(4).zip(new.chunks(4)).filter(differs).count();
        assert!(other < 400, "{name}: {other} pixels are others");
    }
    assert_eq!(card.mistakes(), 0);
}

/// A curve with a radius is as thick as it says, and a hair stays whole where it is far thinner than a pixel.
#[test]
fn a_hair_is_never_lost() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let camera = Camera {
        target: [0.0; 3],
        distance: 6.0,
        flat: true,
        ..Camera::FIRST
    };
    let size = [240, 160];
    let mut drawn = |radius: f64| {
        let wide = format!(r#"{{"radius": {radius}}}"#);
        let line = r#"{"origin": [0, 0, -9], "length": 18, "points": 7}"#;
        let scene = wired(
            &[("line", "line", line), ("all", "curve_radius", &wide)],
            &["line.geometry all.geometry"],
        );
        let parts = made(&desk, &scene, &Parts::default()).0;
        let subject = Arc::new(stage::subject(&desk, &parts, &Scene::new(), &Arc::new(Results::default())).0);
        let mut pane = Pane::new(&card, size).unwrap();
        let into = Image::new(&card, size, Format::Color).unwrap();
        tracer
            .plain(&mut pane, &seen(&parts, &camera).plainly(&subject), None, &into)
            .unwrap();
        into.read(&mut turns).unwrap()
    };
    let none = drawn(1e-9)[..4].to_vec();
    let mut across = |radius: f64| -> Vec<usize> {
        let differs = |pixel: &&[u8]| (0..3).any(|k| pixel[k].abs_diff(none[k]) > 24);
        let all = drawn(radius);
        let rows = all.chunks(4 * size[0] as usize);
        rows.map(|row| row.chunks(4).filter(differs).count()).collect()
    };
    let hair = across(0.00004);
    assert!(hair.iter().all(|many| (1..=4).contains(many)), "{hair:?}");
    let tube = across(0.25);
    let pixels = 0.5 * f64::from(size[1]) / (2.0 * camera.half());
    assert!(
        tube.iter().all(|many| (*many as f64 - pixels).abs() < 2.5),
        "{tube:?}, not {pixels}"
    );
    assert_eq!(card.mistakes(), 0);
}

/// A picked thing that lies exactly in the face of another one has the same line around it as a little before that face.
#[test]
fn what_is_picked_wins_in_the_face_of_another() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let size = [300, 200];
    let mut amber = |before: f64| {
        let mut scene = Scene::new();
        for (name, wide, at) in [("large", 2.0, 0.0), ("small", 1.0, -0.5 - before)] {
            let node = shape("field_box", &format!(r#"{{"size": [{wide}, {wide}, {wide}]}}"#));
            scene.set_node(name, node);
            let mut object = Object::new(name, Some(name));
            object.set("location", [0.0, at, 0.0].into());
            scene.set_object(name, object);
        }
        let parts = made(&desk, &scene, &Parts::default()).0;
        let subject = stage::subject(&desk, &parts, &Scene::new(), &Arc::new(Results::default())).0;
        let camera = Camera {
            target: [0.0; 3],
            distance: 6.0,
            ..Camera::FIRST
        };
        let mut shown = seen(&parts, &camera);
        shown.picked = [Name::from("small")].into();
        let mut pane = Pane::new(&card, size).unwrap();
        let into = Image::new(&card, size, Format::Color).unwrap();
        tracer
            .plain(&mut pane, &shown.plainly(&Arc::new(subject)), None, &into)
            .unwrap();
        let dots = into.read(&mut turns).unwrap();
        dots.chunks(4)
            .map(|p| p[0] > p[2].saturating_add(40))
            .collect::<Vec<_>>()
    };
    let (tied, before) = (amber(0.0), amber(0.002));
    let line = before.iter().filter(|a| **a).count();
    let other = tied.iter().zip(&before).filter(|(a, b)| a != b).count();
    assert!(line > 200, "{line}");
    assert!(other < line / 10, "{other} pixels of {line} are others");
}

/// By material a shape has the one color of what it is made of, whoever says it: its own material, the node that gives that one's surface, the
/// shape itself, its faces, a Material Output before it, or the scene for all. Where a picture or a pattern gives the color it is gray.
#[test]
fn shapes_have_the_color_of_their_material() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut scene = Scene::new();
    scene.set_node("box", shape("field_box", "{}"));
    scene.set_node("steel", shape("field_material", r#"{"material": "steel"}"#));
    scene.add_wire(Wire::new("box", "field", "steel", "field"));
    scene.set_node("red", shape("look_surface", r#"{"colour": [0.8, 0.1, 0.05]}"#));
    scene.set_node("pattern", shape("look_surface", r#"{"colour": [0.8, 0.1, 0.05]}"#));
    scene.set_node("spots", shape("value_noise", "{}"));
    scene.add_wire(Wire::new("spots", "value", "pattern", "colour"));
    let says = r#"{"name": "material", "element": "prim", "type": "string", "text": "gold"}"#;
    scene.set_node("mesh", shape("box_mesh", "{}"));
    scene.set_node("faces", shape("attribute_create", says));
    scene.add_wire(Wire::new("mesh", "geometry", "faces", "geometry"));
    scene.set_node("output", shape("look_output", "{}"));
    scene.add_wire(Wire::new("faces", "geometry", "output", "geometry"));
    scene.add_wire(Wire::new("red", "shader", "output", "shader"));
    for (id, of, node) in [
        ("gold", "gold", None),
        ("oak", "oak", None),
        ("noded", "plastic", Some("red.shader")),
        ("spotted", "plastic", Some("pattern.shader")),
    ] {
        let mut material = Material::new(id, matter(of).unwrap());
        material.feed(SURFACE, node.and_then(|n: &str| n.split_once('.')));
        scene.set_material(id, Some(material));
    }
    scene.set_default_material(Some("oak"));
    let color = |id: &str| matter(id).unwrap().color().map(|x| x as f32);
    let wanted = [
        ("box", Some("gold"), color("gold")),
        ("steel", None, color("steel")),
        ("box", None, color("oak")),
        ("box", Some("noded"), [0.8, 0.1, 0.05]),
        ("box", Some("spotted"), [0.62, 0.62, 0.63]),
        ("faces", None, color("gold")),
        ("output", None, [0.8, 0.1, 0.05]),
    ];
    for (i, (node, material, _)) in wanted.iter().enumerate() {
        let name = format!("t{i}");
        let mut object = Object::new(&name, Some(node));
        object.set("location", [(i as f64 - 3.0) * 1.4, 0.0, 0.0].into());
        object.set("material", material.map_or(orrastra_scene::Value::Null, |m| m.into()));
        scene.set_object(&name, object);
    }
    let parts = made(&desk, &scene, &Parts::default()).0;
    let hidden = Arc::new(std::collections::HashSet::new());
    let of = (scene, hidden.clone());
    let parts = stage::in_a_job(&desk, move |bench| {
        parts.plainly(&of.0, &[of.1], &Surfaces::default(), bench)
    });
    let mut camera = Camera {
        target: [0.0; 3],
        distance: 2.0,
        flat: true,
        ..Camera::FIRST
    };
    camera.from(-90.0, 0.0);
    let mut shown = seen(&parts, &camera);
    (shown.colors, shown.by_material) = (true, true);
    let size = [800, 100];
    let (mut pane, into) = (
        Pane::new(&card, size).unwrap(),
        Image::new(&card, size, Format::Color).unwrap(),
    );
    let subject = parts.plain.get(&(hidden, orrastra_view::Tells::Plain)).unwrap();
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    tracer.plain(&mut pane, &shown.plainly(subject), None, &into).unwrap();
    let dots = into.read(&mut turns).unwrap();
    // the middle of each, from left to right
    let row: Vec<&[u8]> = dots.chunks(4).skip(50 * 800).take(800).collect();
    let things = row.chunk_by(|a, b| (*a == row[0]) == (*b == row[0]));
    let middles: Vec<_> = things.filter(|t| t[0] != row[0]).map(|t| t[t.len() / 2]).collect();
    assert_eq!(middles.len(), wanted.len());
    // all face the same way, so they get the same light: what the gray one shows of it
    let light = (f32::from(middles[4][0]) / 255.0).powi(2) / 0.62;
    for (i, (dot, (.., own))) in middles.iter().zip(&wanted).enumerate() {
        let should = own.map(|x| (x * light).sqrt() * 255.0);
        let near = (0..3).all(|k| (f32::from(dot[k]) - should[k]).abs() < 4.0);
        assert!(near, "{i}: {dot:?} should be {should:?}");
    }
    assert_eq!(card.mistakes(), 0);
}

/// A few objects never share a color, and one keeps its color when another moves.
#[test]
fn objects_have_colors_apart() {
    let desk = Desk::open(|| {});
    let mut scene = Scene::new();
    scene.set_node("box", shape("field_box", "{}"));
    for i in 0..27 {
        let name = format!("thing {i}");
        scene.set_object(&name, Object::new(&name, Some("box")));
    }
    let before = made(&desk, &scene, &Parts::default()).0;
    for (i, a) in before.all.iter().enumerate() {
        for b in &before.all[..i] {
            let apart = (0..3).map(|k| (a.color[k] - b.color[k]).abs()).fold(0.0, f32::max);
            assert!(
                apart > 0.05,
                "{} and {}: {:?} {:?}",
                a.object,
                b.object,
                a.color,
                b.color
            );
        }
    }
    let mut object = Object::new("thing 3", Some("box"));
    object.set("location", [1.0, 0.0, 0.0].into());
    scene.set_object("thing 3", object);
    let after = made(&desk, &scene, &before).0;
    assert!(after.all.iter().zip(&*before.all).all(|(a, b)| a.color == b.color));
}

/// Focus Peaking marks a floor where the lens is sharp on it, and neither nearer nor farther.
#[test]
fn what_is_sharp_is_marked() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let size = [120, 90];
    let mut scene = Scene::new();
    scene.set_node("floor", shape("field_box", r#"{"size": [20, 20, 0.2]}"#));
    scene.set_object("floor", Object::new("floor", Some("floor")));
    let parts = made(&desk, &scene, &Parts::default()).0;
    let subject = Arc::new(stage::subject(&desk, &parts, &Scene::new(), &Arc::new(Results::default())).0);
    for flat in [false, true] {
        let camera = Camera {
            target: [0.0, 0.0, 0.1],
            distance: 6.0,
            flat,
            ..Camera::FIRST
        };
        let mut rows = |focus: f64| {
            let mut shown = seen(&parts, &camera);
            shown.peaking = Some(Iris {
                radius: 1.0,
                tall: 1.0,
                focus,
                lean: [0.0; 2],
                blades: 0,
                turn: 0.0,
                curved: 0.0,
            });
            let mut pane = Pane::new(&card, size).unwrap();
            let into = Image::new(&card, size, Format::Color).unwrap();
            tracer.plain(&mut pane, &shown.plainly(&subject), None, &into).unwrap();
            let dots = into.read(&mut turns).unwrap();
            let teal = |row: usize| {
                let p = &dots[(row * 120 + 60) * 4..];
                p[1] > p[0].saturating_add(40)
            };
            (0..90).filter(|row| teal(*row)).collect::<Vec<_>>()
        };
        let (near, on, far) = (rows(5.0), rows(6.0), rows(7.0));
        // the floor goes away from the eye toward the top of the picture
        assert!(on.contains(&44) && on.len() < 12, "{flat}: {on:?}");
        assert!(
            far.iter().all(|r| *r < on[0]) && !far.is_empty(),
            "{flat}: {far:?} {on:?}"
        );
        assert!(
            near.iter().all(|r| r > on.last().unwrap()) && !near.is_empty(),
            "{flat}: {near:?} {on:?}"
        );
    }
    assert_eq!(card.mistakes(), 0);
}
