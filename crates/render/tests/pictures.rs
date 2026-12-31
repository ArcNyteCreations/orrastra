// SPDX-License-Identifier: GPL-3.0-or-later
//! Whole pictures, on whatever card there is: Mesa's software driver will do.

mod exact;

use std::sync::Arc;

use orrastra_gpu::{Card, Turns};
use orrastra_render::trials::{self, block, look, recipe, upright};
use orrastra_render::{Form, Limits, Material, Quality, Saved, Subject, Sun, Thing, Tracer, View};

use exact::Exact;

const SMALL: Limits = Limits {
    paths: 1 << 14,
    in_line: 3,
    work: 4.0,
    at_once: 1,
    fixed: Some([6000, 6000]),
    page: 1 << 20,
    own_walk: false,
};

fn card() -> Arc<Card> {
    Arc::new(Card::open(None).unwrap())
}

fn quality(samples: u32) -> Quality {
    Quality {
        samples,
        bounces: 6,
        ..Default::default()
    }
}

fn began(card: &Arc<Card>, limits: Limits, scene: &(Subject, View), size: [u32; 2], samples: u32) -> Tracer {
    let mut tracer = Tracer::new(card, limits).unwrap();
    tracer.ready().unwrap();
    let (subject, view) = scene;
    tracer
        .begin(subject, false, view, size, quality(samples), None)
        .unwrap();
    tracer
}

/// Works until every sample is in.
fn finish(tracer: &mut Tracer) {
    for _ in 0..20_000 {
        if tracer.is_finished() {
            return;
        }
        tracer.work().unwrap();
    }
    panic!("it does not end: {:?}", tracer.done());
}

/// The sums themselves, to the last bit.
fn sums(tracer: &mut Tracer) -> Saved {
    finish(tracer);
    tracer.save();
    loop {
        tracer.work().unwrap();
        if let Some(saved) = tracer.saved() {
            return saved;
        }
    }
}

fn light(tracer: &mut Tracer) -> Vec<[f32; 3]> {
    finish(tracer);
    tracer.show().unwrap();
    let bytes = tracer.picture().unwrap().read(&mut Turns::new(tracer.card()).unwrap());
    let half = |b: &[u8]| {
        let h = u16::from_le_bytes([b[0], b[1]]);
        let (e, m) = (i32::from(h >> 10 & 31), f32::from(h & 1023) / 1024.0);
        if e == 0 {
            m * 2f32.powi(-14)
        } else {
            (1.0 + m) * 2f32.powi(e - 15)
        }
    };
    let pixel = |p: &[u8]| [half(&p[0..]), half(&p[2..]), half(&p[4..])];
    bytes.unwrap().chunks(8).map(pixel).collect()
}

/// However the work is cut up and whichever way rays are asked, not a bit of the picture changes.
#[test]
fn the_same_picture_whatever_the_works_are_like() {
    let card = card();
    for (scene, size) in [
        (trials::yard().unwrap(), [97, 61]),
        (trials::leaves(300).unwrap(), [64, 48]),
    ] {
        let first = sums(&mut began(&card, SMALL, &scene, size, 5));
        for (name, limits) in [
            ("again", SMALL),
            (
                "small works",
                Limits {
                    fixed: Some([700, 90]),
                    ..SMALL
                },
            ),
            (
                "few paths, seven works in line",
                Limits {
                    paths: 256,
                    in_line: 7,
                    ..SMALL
                },
            ),
            ("three bounces at once", Limits { at_once: 3, ..SMALL }),
            ("pages of seven things", Limits { page: 7, ..SMALL }),
            (
                "our own walk",
                Limits {
                    own_walk: true,
                    ..SMALL
                },
            ),
            ("whatever fits the time", Limits { fixed: None, ..SMALL }),
        ] {
            let other = sums(&mut began(&card, limits, &scene, size, 5));
            assert!(other == first, "{name}: another picture of {size:?}");
        }
        let mut seed = Tracer::new(&card, SMALL).unwrap();
        seed.ready().unwrap();
        let other = Quality { seed: 1, ..quality(5) };
        seed.begin(&scene.0, false, &scene.1, size, other, None).unwrap();
        assert!(sums(&mut seed) != first, "another seed gives other grain");
    }
    assert_eq!(card.mistakes(), 0);
}

/// Scenes that are bad for rays: along a wall, low over a floor, through many boxes in line, thin things. Every ray ends, and meets what
/// is there.
#[test]
fn every_ray_ends_and_meets_what_is_there() {
    let card = card();
    let size = [96, 64];
    for (name, scene) in [
        ("corridor", trials::corridor().unwrap()),
        ("low sun", trials::low_sun().unwrap()),
        ("slots", trials::slots(500).unwrap()),
        ("leaves", trials::leaves(500).unwrap()),
        ("yard", trials::yard().unwrap()),
    ] {
        let mut first = None;
        for own_walk in [false, true] {
            let mut tracer = began(&card, Limits { own_walk, ..SMALL }, &scene, size, 2);
            finish(&mut tracer);
            let done = tracer.done();
            println!("{name}, own walk {own_walk}: {done:?}");
            assert_eq!((done.bad, done.capped), (0, 0), "{name}");
            let given = tracer.given().unwrap();
            if let Some(first) = &first {
                assert!(
                    *first == given,
                    "{name}: our own walk meets something else than the ray hardware"
                );
                continue;
            }
            let wrong = Exact::of(&scene.0).wrong(&scene.1, size, &given);
            first = Some(given);
            assert!(
                wrong.is_empty(),
                "{name}: {} pixels are wrong: {:?}",
                wrong.len(),
                &wrong[..wrong.len().min(5)]
            );
        }
    }
    assert_eq!(card.mistakes(), 0);
}

/// A picture that went on from its sums on another card is the one that was never stopped.
#[test]
fn a_picture_goes_on_on_another_card() {
    let scene = trials::yard().unwrap();
    let size = [90, 57];
    let first = card();
    let whole = sums(&mut began(&first, SMALL, &scene, size, 6));
    let limits = Limits {
        fixed: Some([900, 200]),
        ..SMALL
    };
    let mut tracer = began(&first, limits, &scene, size, 6);
    let mut half = None;
    for i in 0..10_000 {
        tracer.work().unwrap();
        if i == 11 {
            tracer.save();
        }
        half = tracer.saved();
        if half.is_some() {
            break;
        }
    }
    let half = half.expect("the sums come down while paths go on");
    let all = u64::from(size[0] * size[1] * 6);
    assert!(
        (1..all).contains(&half.samples()),
        "{} of {all} samples",
        half.samples()
    );
    // what was left on the first card after that is lost with it
    first.lose();
    drop(tracer);
    let second = card();
    let mut tracer = Tracer::new(&second, SMALL).unwrap();
    tracer.ready().unwrap();
    tracer
        .begin(&scene.0, false, &scene.1, size, quality(6), Some(&half))
        .unwrap();
    assert!(sums(&mut tracer) == whole, "another picture");
    assert_eq!(second.mistakes(), 0);
}

/// White things under a white sky can't be told from it: light is neither lost nor made on the way. And what the sun does to a floor can
/// be worked out by hand.
#[test]
fn light_is_neither_lost_nor_made() {
    let card = card();
    let (mut subject, view) = trials::yard().unwrap();
    subject.sun = None;
    subject.sky = [1.0; 3];
    subject.materials.iter_mut().for_each(|m| m.color = [1.0; 3]);
    let mut tracer = Tracer::new(&card, SMALL).unwrap();
    tracer.ready().unwrap();
    let many = Quality {
        bounces: 60,
        ..quality(32)
    };
    tracer.begin(&subject, false, &view, [48, 32], many, None).unwrap();
    let white = light(&mut tracer);
    let mean = white.iter().map(|p| p[1]).sum::<f32>() / white.len() as f32;
    assert!((mean - 1.0).abs() < 0.003, "{mean}");

    let floor = recipe(&[(block([500.0, 500.0, 5.0]), orrastra_field::Join::Add)]);
    let subject = Subject {
        forms: vec![Arc::new(Form::recipe(&floor, 4).unwrap().unwrap())],
        things: vec![Thing {
            form: 0,
            place: upright([0.0; 3], 0.1),
            material: 0,
            id: 7,
        }],
        materials: vec![Material {
            color: [0.5, 0.25, 0.0],
        }],
        sun: Some(Sun {
            to: [0.6, 0.0, 0.8],
            light: [2.0; 3],
            wide: 0.53,
        }),
        sky: [0.3; 3],
    };
    let view = look([0.0, 0.0, 5.0], [0.0, 0.1, 0.0], 0.2);
    tracer
        .begin(&subject, false, &view, [16, 16], quality(4), None)
        .unwrap();
    for p in light(&mut tracer) {
        for (got, color) in p.into_iter().zip([0.5, 0.25, 0.0]) {
            let wants = color * (2.0 * 0.8 / std::f32::consts::PI + 0.3);
            assert!((got - wants).abs() < 0.002, "{got}, not {wants}");
        }
    }
    assert!(
        tracer
            .given()
            .unwrap()
            .iter()
            .all(|g| g.thing == 7 && (g.depth - 4.5).abs() < 0.1)
    );
    assert_eq!(card.mistakes(), 0);
}

/// There is always a picture to look at, also of nothing.
#[test]
fn a_picture_of_nothing_is_the_sky() {
    let card = card();
    let nothing = Subject {
        sky: [0.25, 0.5, 1.0],
        ..Default::default()
    };
    for own_walk in [false, true] {
        let scene = (nothing.clone(), look([0.0; 3], [1.0, 0.0, 0.0], 0.5));
        let mut tracer = began(&card, Limits { own_walk, ..SMALL }, &scene, [9, 5], 3);
        assert!(light(&mut tracer).iter().all(|p| *p == [0.25, 0.5, 1.0]));
    }
    assert_eq!(card.mistakes(), 0);
}
