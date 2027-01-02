// SPDX-License-Identifier: GPL-3.0-or-later
//! Bevels in the view: each pixel is lit as the shape faces there.

#[allow(dead_code)]
#[path = "../../field/tests/dice/mod.rs"]
mod dice;
#[allow(dead_code)]
#[path = "../../field/tests/edges/mod.rs"]
mod edges;
mod stage;

use std::sync::Arc;

use edges::{P3, beveled, cube, flat, joined, named, round};
use orrastra_core::{Camera, Desk};
use orrastra_field::{Gauge, Operation, Shape, ShapeKind, add, dot, scale, unit};
use orrastra_gpu::{Card, Format, Image, Turns};
use orrastra_render::{Limits, Pane, Tracer};
use orrastra_scene::Scene;
use orrastra_view::{Parts, Shown, Subjects, Tells, Viewer};
use stage::{parts, pixels, seen};

const SIZE: [u32; 2] = [640, 360];

/// Of parts of any size: their lengths are scaled for the card, and once the ways its walls face were too. And from so far that a pixel is
/// wider than what is cut off or filled in where a bevel begins: once dark streaks lay there, and on the walls beside it.
#[test]
fn a_bevel_is_lit_as_it_faces() {
    let card = Arc::new(Card::open(None).expect("a Vulkan driver"));
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    for (large, want) in [(0.3, round as fn(f64) -> _), (7.0, round), (0.3, flat)] {
        let by = |p: P3| scale(p, large);
        let plate = cube([0.0; 3], by([0.5, 0.4, 0.05]), "plate");
        let block = cube(by([-0.1, 0.0, 0.15]), by([0.2, 0.2, 0.1]), "block");
        let hole = cube(by([0.35, 0.0, 0.05]), by([0.08, 0.2, 0.06]), "hole");
        let sharp = joined(&plate, vec![block], Operation::Union, "on");
        let sharp = joined(&sharp, vec![hole], Operation::Subtract, "in");
        let edges = [
            ([0.0, -0.4, 0.05], [0.0, -0.9, 0.6]),
            ([0.0, -0.2, 0.25], [0.0, -0.9, 0.9]),
            ([0.0, -0.2, 0.05], [0.0, -0.9, 0.6]),
            ([0.1, 0.0, 0.05], [0.4, 0.0, 0.6]),
            ([0.1, -0.2, 0.15], [0.4, -0.6, 0.3]),
            ([0.27, 0.2, 0.02], [0.36, 0.05, 0.2]),
            ([0.35, 0.2, -0.01], [0.35, -0.2, 0.4]),
        ];
        let (shape, _) = beveled(
            &sharp,
            &edges.map(|(at, from)| (by(at), by(from))),
            want(0.03 * large),
            "bevel",
        );
        let camera = Camera {
            target: [0.0; 3],
            distance: 2.0 * large,
            turn: 0.6,
            tilt: 0.7,
            spread: 0.27,
            ..Camera::FIRST
        };
        let parts = parts(&desk, shape.clone());
        let mut shown = seen(&parts, &camera);
        shown.colors = false;
        let pictures = [
            ("viewer", pixels(1, &mut turns, &mut viewer, &shown, SIZE)),
            (
                "engine",
                by_engine(&desk, &card, &mut tracer, &mut turns, &parts, &shown),
            ),
        ];
        for (who, picture) in pictures {
            let (all, off) = compared(&shape, &camera, &picture, large);
            println!("{large} m, {who}: {off} of {all} are off");
            assert!(
                all > 3000 && off * 500 < all,
                "{large} m, {who}: {off} of {all} pixels are lit wrongly"
            );
        }
    }
}

/// The top of a block is tilted. Drawn as a mesh the bevel of a pocket's rim had teeth there, and notches at its corners.
#[test]
fn a_small_bevel_on_a_tilted_top_is_smooth() {
    let card = Arc::new(Card::open(None).expect("a Vulkan driver"));
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let way = [0.2588, 0.0, 0.9659];
    let sharp = joined(
        &cube([0.0; 3], [0.7, 0.5, 0.4], "block"),
        vec![named(
            ShapeKind::HalfSpace {
                normal: way,
                offset: 0.25,
            },
            "top",
        )],
        Operation::Intersect,
        "tilt",
    );
    let sharp = joined(
        &sharp,
        vec![cube([0.0, 0.0, 0.5], [0.2, 0.2, 0.35], "pocket")],
        Operation::Subtract,
        "in",
    );
    let top = |x: f64, y: f64| [x, y, (0.25 - way[0] * x) / way[2]];
    let edges = [[0.2, 0.05], [-0.2, 0.05], [0.05, 0.2], [0.05, -0.2]]
        .map(|[x, y]| (top(x, y), add(top(0.5 * x, 0.5 * y), [0.0, 0.0, 0.5])));
    let (shape, _) = beveled(&sharp, &edges, round(0.015), "bevel");
    let parts = parts(&desk, shape.clone());
    let camera = Camera {
        target: top(0.2, 0.2),
        distance: 0.4,
        turn: 0.4,
        tilt: 0.9,
        spread: 0.27,
        ..Camera::FIRST
    };
    let mut shown = seen(&parts, &camera);
    shown.colors = false;
    let picture = by_engine(&desk, &card, &mut tracer, &mut turns, &parts, &shown);
    let (all, off) = compared(&shape, &camera, &picture, 0.3);
    assert!(all > 3000 && off * 1500 < all, "{off} of {all} pixels are lit wrongly");
}

/// What the picture engine shows of it.
fn by_engine(
    desk: &Desk,
    card: &Arc<Card>,
    tracer: &mut Tracer,
    turns: &mut Turns,
    parts: &Parts,
    shown: &Shown,
) -> Vec<u8> {
    let views = [(Arc::default(), Tells::Plain)];
    let (scene, none) = (Scene::new(), Arc::default());
    let subjects = stage::next(desk, &Subjects::default(), parts, &scene, &none, &views);
    let subject = subjects.get(&views[0]).expect("the engine draws it");
    let mut pane = Pane::new(card, SIZE).unwrap();
    let into = Image::new(card, SIZE, Format::Color).unwrap();
    tracer.plain(&mut pane, &shown.plainly(subject), None, &into).unwrap();
    into.read(turns).unwrap()
}

/// How many pixels were looked at, and how many of them are not lit as the shape faces there. `large`: about how large it is.
fn compared(shape: &Arc<Shape>, camera: &Camera, picture: &[u8], large: f64) -> (usize, usize) {
    let gauge = Gauge::new(shape);
    let (mut probe, eye, axes) = (gauge.probe(), camera.eye(), camera.axes());
    let (mut all, mut off) = (0, 0);
    for y in (1..SIZE[1]).step_by(3) {
        for x in (1..SIZE[0]).step_by(3) {
            let on = [f64::from(x) + 0.5 - 320.0, 180.0 - f64::from(y) - 0.5].map(|x| x * camera.spread / 180.0);
            let way = unit(add(
                add(scale(axes[0], on[0]), scale(axes[1], on[1])),
                scale(axes[2], -1.0),
            ));
            let mut far = 0.0;
            let value = loop {
                let v = probe.value(add(eye, scale(way, far)));
                if v < 1e-6 * large || far > 4.0 * large {
                    break v;
                }
                far += 0.33 * v;
            };
            let p = add(eye, scale(way, far));
            // the same way for more than a pixel around, or edges and softening tell the color
            let wide = 4.0 * far * camera.spread / 180.0;
            let mut face = |p: P3| probe.normal(p, 1e-5 * large);
            let n = face(p);
            let same = [axes[0], axes[1]].iter().all(|a| {
                [wide, -wide].iter().all(|w| {
                    let q = add(p, scale(*a, *w));
                    dot(face(q), n) > 0.995
                })
            });
            if value > 1e-6 * large || !same {
                continue;
            }
            let [right, up, back] = [0, 1, 2].map(|i| dot(n, axes[i]));
            let lamp = |l: P3| dot([right, up, back], unit(l)).max(0.0);
            let light: f64 =
                0.30 + 0.52 * lamp([-0.4, 0.75, 0.55]) + 0.16 * lamp([0.8, 0.1, 0.5]) + 0.10 * n[2].max(0.0);
            let want = 255.0 * (158.0 / 255.0 * light).min(1.0).sqrt();
            let is = f64::from(picture[((y * SIZE[0] + x) * 4) as usize]);
            all += 1;
            off += usize::from((is - want).abs() > 12.0);
        }
    }
    (all, off)
}
