// SPDX-License-Identifier: GPL-3.0-or-later
//! What each pixel sees first, for plain views. The programs of light are not made for this.

#[path = "../../field/tests/dice/mod.rs"]
mod dice;
mod exact;

use std::sync::Arc;

use bytemuck::Zeroable;
use orrastra_field::{Gauge, Shape};
use orrastra_gpu::Card;
use orrastra_render::trials::{self, look, upright};
use orrastra_render::{Given, Limits, Pane, Part, Projection, Seen, Subject, Sun, Tracer, View};

use exact::Exact;

const NOTHING: u32 = u32::MAX;

/// As deep as [`Exact`] asks for it: along the way the camera looks.
fn given(view: &View, size: [u32; 2], seen: &[Seen]) -> Vec<Given> {
    let deep = |(i, seen): (usize, &Seen)| {
        let place = middle([i as u32 % size[0], i as u32 / size[0]]);
        let ray = view.ray(size, place).unwrap();
        let ahead = -(0..3).map(|k| ray.way[k] * view.axes[2][k]).sum::<f64>();
        let before = match view.kind {
            Projection::Flat { before, .. } => before,
            _ => 0.0,
        };
        Given {
            depth: if seen.id == NOTHING {
                0.0
            } else {
                (f64::from(seen.far) * ahead - before) as f32
            },
            thing: seen.id,
            ..Given::zeroed()
        }
    };
    seen.iter().enumerate().map(deep).collect()
}

fn middle(pixel: [u32; 2]) -> [f64; 2] {
    std::array::from_fn(|k| f64::from(pixel[k]) + 0.5)
}

/// Every pixel sees what is there, by both walks, also where one go is not enough for a ray.
#[test]
fn every_pixel_sees_what_is_there() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracers = [false, true].map(|own_walk| {
        Tracer::new(
            &card,
            Limits {
                own_walk,
                ..Limits::default()
            },
        )
        .unwrap()
    });
    let size = [150, 100];
    let pane = Pane::new(&card, size).unwrap();
    let flat = |half: f64, (subject, mut view): (Subject, View)| {
        view.kind = Projection::Flat { half, before: 500.0 };
        view.clip[0] = -500.0;
        (subject, view)
    };
    for (name, (subject, view)) in [
        ("corridor", trials::corridor()),
        ("low sun", trials::low_sun()),
        ("slots", trials::slots(500)),
        ("leaves", trials::leaves(500)),
        ("yard", trials::yard()),
        ("yard, flat", flat(6.0, trials::yard())),
        ("slots, flat", flat(1.0, trials::slots(500))),
    ] {
        let seen = tracers.each_mut().map(|tracer| {
            tracer.see(&pane, &subject, false, &view, None).unwrap();
            tracer.seen(&pane).unwrap()
        });
        let things = seen[0].iter().filter(|s| s.id != NOTHING).count();
        println!("{name}: {things} pixels see a thing");
        assert!(things > 300, "{name}: {things}");
        for seen in seen {
            let given = given(&view, size, &seen);
            let wrong = Exact::of(&subject).wrong(&view, size, &given, middle);
            assert!(
                wrong.is_empty(),
                "{name}: {} pixels: {:?}",
                wrong.len(),
                &wrong[..wrong.len().min(5)]
            );
        }
    }
    assert_eq!(card.mistakes(), 0);
}

/// Pixels go through empty space in blocks. Where those lie changes nothing, whatever the shapes are like: a part of the picture that begins
/// elsewhere has other blocks and the same pixels.
#[test]
fn blocks_of_pixels_pass_nothing() {
    let card = Arc::new(Card::open(None).unwrap());
    let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
    let is_small = |shape: &Arc<Shape>| {
        let [low, high] = Gauge::new(shape).size();
        (0..3).all(|k| low[k] > -5.0 && high[k] < 5.0)
    };
    let shapes = (100..).map(|i| dice::Dice(i).recipe(2)).filter(is_small);
    let shapes: Vec<_> = shapes.take(40).collect();
    let at = |i: u32| [f64::from(i % 8) * 6.0 - 21.0, f64::from(i / 8) * 6.0 - 12.0, 0.0];
    let places: Vec<_> = (0..40)
        .map(|i| (i, upright(at(i), 0.5 + f64::from(i % 5) * 0.4)))
        .collect();
    let sun = Sun {
        to: [0.5, -0.4, 0.8],
        light: [3.0; 3],
        wide: 0.5,
    };
    let subject = trials::subject(&shapes, &places, sun);
    let whole = [200, 140];
    for eye in [[5.0, -30.0, 25.0], [-14.0, -14.0, 2.0]] {
        let mut view = look(eye, [0.0; 3], 0.5);
        let pane = Pane::new(&card, whole).unwrap();
        tracer.see(&pane, &subject, false, &view, None).unwrap();
        let all = tracer.seen(&pane).unwrap();
        for begin in [[5, 11], [9, 3]] {
            view.part = Some(Part { whole, begin });
            let size = [180, 120];
            let pane = Pane::new(&card, size).unwrap();
            tracer.see(&pane, &subject, true, &view, None).unwrap();
            let part = tracer.seen(&pane).unwrap();
            let other = part.iter().enumerate().filter(|(i, seen)| {
                let [x, y] = [*i as i32 % 180 + begin[0], *i as i32 / 180 + begin[1]];
                let there = all[(y * 200 + x) as usize];
                there.id != seen.id || (there.far - seen.far).abs() > 2e-3 + 1e-3 * there.far
            });
            let other = other.count();
            // a march that begins elsewhere ends a hair elsewhere, so an edge may fall on the pixel beside it
            assert!(other < 12, "{other} pixels see something else");
        }
    }
    assert_eq!(card.mistakes(), 0);
}
