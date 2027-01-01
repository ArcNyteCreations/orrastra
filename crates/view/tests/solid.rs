// SPDX-License-Identifier: GPL-3.0-or-later
mod stage;
use orrastra_core::{Camera, Desk};
use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_nodes::Results;
use orrastra_render::{Limits, Pane, Tracer};
use orrastra_scene::{Name, Object, Scene};
use orrastra_view::{Parts, Viewer};
use stage::*;
use std::sync::Arc;

fn save(name: &str, size: [u32; 2], p: &[u8]) {
    if let Some(f) = std::env::var_os("ORRASTRA_PICTURES") {
        let mut s = format!("P6 {} {} 255\n", size[0], size[1]).into_bytes();
        s.extend(p.chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
        std::fs::write(std::path::Path::new(&f).join(format!("{name}.ppm")), s).unwrap();
    }
}

#[test]
fn the_engine_draws_solid_as_before() {
    let card = Arc::new(Card::open(None).unwrap());
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let size = [480, 320];
    let mut scene = Scene::new();
    for (i, (kind, settings)) in [
        ("field_box", r#"{"size": [1, 0.6, 0.8]}"#),
        ("field_cylinder", "{}"),
        ("field_torus", "{}"),
        ("field_sphere", "{}"),
        ("box_mesh", "{}"),
        ("curve_circle", "{}"),
        ("grid", "{}"),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("t{i}");
        scene.set_node(&name, shape(kind, settings));
        let mut o = Object::new(&name, Some(&name));
        o.set(
            "location",
            [(i % 3) as f64 * 1.6 - 1.6, (i / 3) as f64 * 1.8 - 1.5, 0.3].into(),
        );
        scene.set_object(&name, o);
    }
    let parts = made(&desk, &scene, &Parts::default()).0;
    println!(
        "{} parts of {:?}",
        parts.all.len(),
        parts.all.iter().map(|p| p.shape.bodies.len()).collect::<Vec<_>>()
    );
    let subject = Arc::new(parts.subject(&Scene::new(), &Results::default()).unwrap().0);
    let mut worst = 0;
    for (name, flat, xray, picked, hover) in [
        ("plain", false, None, &[][..], None),
        ("flat", true, None, &[], None),
        ("xray", false, Some(0.7), &["t1"], Some("t4")),
        ("picked", false, None, &["t0", "t4", "t6"], Some("t3")),
        ("lines", false, None, &["t3"], Some("t5")),
    ] {
        let camera = Camera {
            target: [0.0, 0.0, 0.3],
            distance: 6.0,
            flat,
            ..Camera::FIRST
        };
        let mut shown = seen(&parts, &camera);
        (shown.grid, shown.axes, shown.xray) = (true, true, xray);
        shown.picked = picked.iter().map(|n| Name::from(*n)).collect();
        shown.active = picked.first().map(|n| Name::from(*n));
        shown.hover = hover.map(Name::from);
        viewer.forget(0);
        let old = pixels(1, &mut turns, &mut viewer, &shown, size);
        let mut pane = Pane::new(&card, size).unwrap();
        let into = Image::new(&card, size, Format::Color).unwrap();
        tracer
            .plain(&mut pane, &shown.plainly(&subject), false, None, &into)
            .unwrap();
        let new = into.read(&mut turns).unwrap();
        let other = old
            .chunks(4)
            .zip(new.chunks(4))
            .filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 24))
            .count();
        println!("{name}: {other} pixels of {}", old.len() / 4);
        worst = worst.max(other);
        save(&format!("{name}-old"), size, &old);
        save(&format!("{name}-new"), size, &new);
    }
    assert_eq!(card.mistakes(), 0);
    assert!(worst < 500, "{worst}");
}
