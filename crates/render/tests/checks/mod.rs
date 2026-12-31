// SPDX-License-Identifier: GPL-3.0-or-later
//! The picture checks of the automatic build: a small picture is held to a long reference of the same scene, `NAME.exr` beside this file.
//!
//! When a picture is meant to change, look at the new one, then make the references anew, and say in the pull request why they changed:
//! `cargo test --workspace --test pictures make_the_references -- --ignored`

use std::path::PathBuf;

use orrastra_render::judge::{Limits, Picture, flip};
use orrastra_render::reference;

use super::*;

const SIZE: [u32; 2] = [64, 48];
/// Of each pixel, in both halves of a reference at most. Only where light comes over many ways does it take thousands.
const LONG: u32 = 1 << 14;

struct Check {
    name: &'static str,
    scene: (Subject, View),
    samples: u32,
    /// How many times what a shortcut may, for a picture with more grain than others.
    looks: f32,
}

fn checks() -> [Check; 5] {
    let check = |name, scene, samples, looks| Check {
        name,
        scene,
        samples,
        looks,
    };
    [
        check("yard", trials::yard(), 256, 0.5),
        check("leaves", trials::leaves(300), 256, 0.5),
        check("scratched", scratched(true), 256, 0.5),
        check("surfaces", surfaces(), 256, 2.0),
        check("room", room(), 128, 2.0),
    ]
}

/// What differs too much, in words. All the light together has far less grain than one pixel, so light that is lost or made up shows there
/// long before anyone could see it.
fn wrong(reference: &Picture, test: &Picture, looks: f32) -> Vec<String> {
    let score = flip(reference, test).unwrap().score();
    let light = |p: &Picture, c: usize| p.pixels().iter().map(|p| f64::from(p[c])).sum::<f64>();
    let light: [f64; 3] = std::array::from_fn(|c| light(test, c) / light(reference, c));
    println!("{score:?}, light {light:.4?}");
    let mut wrong = Limits::SHORTCUT.times(looks).broken_by(&score);
    if light.iter().any(|l| (l - 1.0).abs() > 0.005) {
        wrong.push(format!("its red, green and blue are {light:.4?} times what they were"));
    }
    wrong
}

fn file(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/checks/{name}.exr"))
}

fn render(stage: &Stage, scene: &(Subject, View), samples: u32) -> Picture {
    let mut tracer = stage.began(SMALL, scene, SIZE, samples);
    finish(&mut tracer);
    tracer.light().unwrap()
}

#[test]
fn pictures_stay_as_they_are() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut all = vec![];
    for check in checks() {
        let picture = render(stage, &check.scene, check.samples);
        let wrong = wrong(&Picture::read(&file(check.name)).unwrap(), &picture, check.looks);
        if !wrong.is_empty() {
            let now = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{}.exr", check.name));
            picture.write(&now).unwrap();
            all.push(format!("{}: {}. See {}", check.name, wrong.join("; "), now.display()));
        }
    }
    assert!(all.is_empty(), "{}", all.join("\n"));
    // and that a scratch as wide as a pixel is gone would be seen, by the limit it has above
    let lost = render(stage, &scratched(false), 256);
    let lost = wrong(&Picture::read(&file("scratched")).unwrap(), &lost, 0.5).join("; ");
    assert!(lost.contains("the worst tile"), "{lost}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// It is made in rounds, each of which goes on from the one before, and comes out as the mean of two plain renders. In its file too.
#[test]
fn a_reference_is_two_plain_renders() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (subject, view) = scratched(true);
    let mut rounds = vec![];
    let done = reference(&mut stage.tracer(SMALL), &subject, &view, SIZE, quality(100), |now| {
        rounds.push(now.samples);
        Ok(true)
    });
    assert_eq!(rounds, [64, 100]);
    let halves = [0, 1].map(|seed| {
        let mut tracer = stage.tracer(SMALL);
        let quality = Quality { seed, ..quality(100) };
        tracer.begin(&subject, false, &view, SIZE, quality, None).unwrap();
        finish(&mut tracer);
        tracer.light().unwrap()
    });
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("reference.exr");
    done.unwrap().picture.write(&file).unwrap();
    let written = Picture::read(&file).unwrap();
    for (i, light) in written.pixels().iter().enumerate() {
        let [a, b] = [&halves[0], &halves[1]].map(|h| h.pixels()[i]);
        assert_eq!(*light, std::array::from_fn(|c| 0.5 * (a[c] + b[c])));
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// With other seeds than the check has. Each is two long renders with different grain, which have to differ by less than any shortcut may.
#[test]
#[ignore = "it makes what the check above reads"]
fn make_the_references() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    for check in checks() {
        let long = Quality {
            seed: 1,
            ..quality(LONG)
        };
        let (subject, view) = &check.scene;
        let done = reference(&mut stage.tracer(SMALL), subject, view, SIZE, long, |now| {
            println!("{}: {} samples, {:?}", check.name, now.samples, now.score);
            Ok(now.samples < 16 * check.samples || !now.is_sure())
        });
        let done = done.unwrap();
        assert!(done.is_sure(), "{} needs more samples", check.name);
        done.picture.write(&file(check.name)).unwrap();
    }
}

const UP: [f64; 3] = [0.0, 0.0, 1.0];

/// Each in the middle, and of a material of its own.
fn subject(shapes: &[Arc<Shape>]) -> Subject {
    let places: Vec<_> = (0..shapes.len() as u32)
        .map(|i| (i, upright([0.0; 3], 0.005)))
        .collect();
    trials::subject(shapes, &places, trials::NOON)
}

/// Mostly lit by light that came over its walls: the sun falls in at one side, which is open.
fn room() -> (Subject, View) {
    let opening = put(block([380.0, 60.0, 180.0]), [0.0, -300.0, 0.0], UP, [1.0, 0.0, 0.0]);
    let shell = cut(
        block([400.0, 300.0, 200.0]),
        vec![block([380.0, 280.0, 180.0]), opening],
    );
    let chest = put(block([70.0; 3]), [100.0, 60.0, -110.0], UP, [0.8, 0.6, 0.0]);
    let subject = Subject {
        materials: vec![Material::plain([0.5; 3]), Material::plain([0.6, 0.2, 0.1])],
        ..subject(&[shell, chest])
    };
    (subject, look([-1.6, -0.9, 0.2], [0.6, 0.6, -0.3], 0.6))
}

/// Blocks of metal, varnished paint, frosted glass and cloth on a floor of chalk.
fn surfaces() -> (Subject, View) {
    let mut shapes = vec![put(block([400.0, 400.0, 5.0]), [0.0, 0.0, -55.0], UP, [1.0, 0.0, 0.0])];
    for i in 0..4 {
        let [x, y] = [i % 2, i / 2].map(|k| 130.0 * f64::from(k) - 65.0);
        shapes.push(put(block([40.0, 40.0, 50.0]), [x, y, 0.0], UP, [0.96, 0.28, 0.0]));
    }
    let look_of = |principled| Material::new(Look::Principled(principled));
    let subject = Subject {
        materials: vec![
            Material::plain([0.5; 3]),
            look_of(Principled {
                base_color: [0.9, 0.6, 0.3],
                metallic: 1.0,
                roughness: 0.4,
                ..Default::default()
            }),
            look_of(Principled {
                base_color: [0.1, 0.2, 0.6],
                coat_weight: 1.0,
                coat_roughness: 0.3,
                ..Default::default()
            }),
            look_of(Principled {
                base_color: [0.9, 1.0, 0.9],
                transmission_weight: 1.0,
                roughness: 0.4,
                ..Default::default()
            }),
            look_of(Principled {
                base_color: [0.4, 0.1, 0.1],
                sheen_weight: 1.0,
                ..Default::default()
            }),
        ],
        ..subject(&shapes)
    };
    (subject, look([0.7, -2.0, 1.3], [0.0, 0.0, -0.1], 0.45))
}

/// A plate with a scratch as wide as a pixel, or without it.
fn scratched(scratch: bool) -> (Subject, View) {
    let line = put(block([30.0, 1.6, 2.0]), [0.0, 0.0, 4.0], UP, [0.9, 0.436, 0.0]);
    let plate = cut(block([80.0, 60.0, 4.0]), if scratch { vec![line] } else { vec![] });
    (subject(&[plate]), look([0.3, -0.7, 0.6], [0.0; 3], 0.4))
}
