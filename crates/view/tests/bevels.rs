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

use edges::{P3, beveled, cube, flat, joined, round};
use orrastra_core::{Camera, Desk};
use orrastra_field::{Gauge, Operation, add, dot, scale, unit};
use orrastra_gpu::{Card, Turns};
use orrastra_view::Viewer;
use stage::{parts, pixels, seen};

const SIZE: [u32; 2] = [640, 360];

/// Of parts of any size: their lengths are scaled for the card, and once the ways its walls face were too. And from so far that a pixel is
/// wider than what is cut off or filled in where a bevel begins: once dark streaks lay there, and on the walls beside it.
#[test]
fn a_bevel_is_lit_as_it_faces() {
    let card = Arc::new(Card::open(None).expect("a Vulkan driver"));
    let (mut turns, desk) = (Turns::new(&card).unwrap(), Desk::open(|| {}));
    let mut viewer = Viewer::new(&card, desk.jobs(), desk.card_memory().share()).unwrap();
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
        let mut shown = seen(&parts(&desk, shape.clone()), &camera);
        shown.colors = false;
        let picture = pixels(1, &mut turns, &mut viewer, &shown, SIZE);
        let gauge = Gauge::new(&shape);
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
        println!("{large} m: {off} of {all} are off");
        assert!(
            all > 3000 && off * 500 < all,
            "{large} m: {off} of {all} pixels are lit wrongly"
        );
    }
}
