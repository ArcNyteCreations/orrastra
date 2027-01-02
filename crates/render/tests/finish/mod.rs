// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures whose parts are finished one by one, against those where every pixel gets the same.

use orrastra_render::{Curve, Finish};

use super::lamps::two_balls;
use super::*;

/// What a screen with sRGB shows.
fn curve() -> Arc<Curve> {
    Arc::new(Curve::of(shown))
}

fn shown(light: f32) -> f32 {
    let light = light.clamp(0.0, 1.0);
    if light < 0.003_130_8 {
        12.92 * light
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}

fn finish_by(limit: f32, least: u32) -> Option<Finish> {
    Some(Finish {
        limit,
        least,
        room: 0.0,
        curve: curve(),
    })
}

/// How far the tile that is furthest from the other picture is, as a screen shows both.
fn furthest(one: &[[f32; 3]], other: &[[f32; 3]], [w, h]: [u32; 2]) -> f32 {
    let mut most = 0.0_f32;
    for (y, x) in (0..h).step_by(8).flat_map(|y| (0..w).step_by(8).map(move |x| (y, x))) {
        let (mut squares, mut many) = (0.0, 0.0);
        for i in (y..(y + 8).min(h)).flat_map(|y| (x..(x + 8).min(w)).map(move |x| (y * w + x) as usize)) {
            for (a, b) in one[i].iter().zip(other[i]) {
                squares += (shown(*a) - shown(b)).powi(2);
                many += 1.0;
            }
        }
        most = most.max((squares / many).sqrt());
    }
    most
}

/// No part is further from the picture of many samples than the limit, and with one count for all it takes longer until the worst part has as
/// little grain.
#[test]
fn each_part_ends_when_it_is_clean() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let ((subject, view), size, limit) = (trials::yard(), [48, 32], 0.006);
    let mut tracer = stage.tracer(SMALL);
    let mut made = |finish: Option<Finish>, samples, seed| {
        tracer.finishes(finish);
        let quality = Quality {
            seed,
            ..quality(samples)
        };
        tracer.begin(&subject, false, &view, size, quality, None).unwrap();
        let light = light(&mut tracer);
        let done = tracer.done();
        (light, tracer.noise(&curve(), 0.0).unwrap(), done.bounces + done.shadows)
    };
    let (truth, ..) = made(None, 1024, 7);
    let (light, noise, cost) = made(finish_by(limit, 0), 1024, 1);
    assert_eq!(noise.clean, 1.0);
    let off = furthest(&light, &truth, size);
    assert!(off < limit, "{off} {noise:?}");
    let (_, _, each) = made(None, 1, 1);
    let many = (cost / each) as u32;
    let (_, even, same) = made(None, many, 1);
    assert!(
        even.worst > 1.1 * noise.worst,
        "{many} for all, {same} for {cost}: {even:?} {noise:?}"
    );
    assert_eq!(stage.card.mistakes(), 0);
}

/// Light comes through a hole so narrow that one in tens of thousands of the rays to the lamp gets there. After its first samples the picture is
/// black and without any grain, but it isn't done.
#[test]
fn nothing_stays_dark_behind_a_keyhole() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let shell = cut(block([2200.0, 2200.0, 1700.0]), vec![block([2000.0, 2000.0, 1500.0])]);
    let hole = put(hole(9.0, 200.0), [0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let wall = cut(block([2.0, 2100.0, 1600.0]), vec![hole]);
    let things = [(0, upright([0.0; 3], 0.001)), (1, upright([0.0; 3], 0.001))];
    let mut subject = trials::subject(&[shell, wall], &things, sun([0.0, 0.0, 1.0], [0.0; 3], 0.01));
    subject.sky = [0.0; 3];
    subject.materials = vec![Material::plain([0.5; 3])];
    subject.things.iter_mut().for_each(|t| t.material = 0);
    let lamp = LampKind::Point {
        at: [0.9, 0.0, 0.0],
        radius: 0.4,
    };
    subject.lamps = vec![Lamp::new([1e5; 3], lamp)];
    let (view, size) = (look([-0.3, 0.5, 0.0], [-2.0, 0.0, 0.0], 0.15), [16, 16]);
    let mut tracer = stage.tracer(SMALL);
    let mut bright = |finish: Option<Finish>, samples| {
        tracer.finishes(finish);
        let quality = Quality {
            bounces: 1,
            ..quality(samples)
        };
        tracer.begin(&subject, false, &view, size, quality, None).unwrap();
        let light = light(&mut tracer);
        shown(light.iter().map(|l| l[0]).sum::<f32>() / light.len() as f32)
    };
    let truth = bright(None, 4096);
    assert!(truth > 0.06, "{truth}");
    assert_eq!(bright(None, 46), 0.0);
    let made = bright(finish_by(0.03, 0), 4096);
    assert!((made - truth).abs() < 0.03, "{made} {truth}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// How a picture is cut into works, or broken off and gone on with, changes none of it. With a lamp that sends its light out itself, which falls on
/// tiles that are clean as well. And where nothing is ever clean, it is the picture without a limit.
#[test]
fn rounds_come_to_the_same_bits() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (mut subject, view) = trials::yard();
    let mut ball = two_balls();
    ball.lamps[0].throws = true;
    ball.objects = vec![Object {
        throws: true,
        ..Object::default()
    }];
    let above = look([0.0, 0.0, 9.0], [0.0, 0.01, 0.0], 0.25);
    subject.sky = [0.3; 3];
    let size = [60, 41];
    let sky = subject.clone();
    for (name, scene, limit) in [("balls", (ball, above), 0.03), ("yard", (subject, view), 0.006)] {
        let begin = |tracer: &mut Tracer, limit, saved: Option<&Saved>| {
            tracer.finishes(limit);
            tracer
                .begin(&scene.0, false, &scene.1, size, quality(40), saved)
                .unwrap();
        };
        let mut tracer = stage.tracer(SMALL);
        begin(&mut tracer, finish_by(limit, 8), None);
        let whole = sums(&mut tracer);
        let pixels = u64::from(size[0] * size[1]);
        assert!(
            (8 * pixels + 1..40 * pixels).contains(&whole.samples()),
            "{name}: {}",
            whole.samples()
        );

        let other = Limits {
            fixed: Some([700, 300]),
            ..SMALL
        };
        let (mut kept, mut times) = (None::<Saved>, 0);
        // broken off again and again, each time some works later
        for works in (9..).step_by(14) {
            let mut tracer = stage.tracer(other);
            begin(&mut tracer, finish_by(limit, 8), kept.as_ref());
            (0..works).for_each(|_| tracer.work().unwrap());
            if tracer.is_finished() {
                assert!(
                    sums(&mut tracer) == whole,
                    "{name}: another picture after {times} breaks"
                );
                break;
            }
            tracer.save();
            kept = loop {
                tracer.work().unwrap();
                if let Some(saved) = tracer.saved() {
                    break Some(saved);
                }
            };
            times += 1;
        }
        assert!(times > 2, "{name}: only {times}");

        begin(&mut tracer, finish_by(1e-9, 8), None);
        let all = sums(&mut tracer);
        begin(&mut tracer, None, None);
        let plain = sums(&mut tracer);
        let many = plain.parts().len();
        assert!(
            all.parts()[..many] == *plain.parts(),
            "{name}: rounds change the picture"
        );
    }
    // where every sample is the same there is no grain, however many there were: what counts as half of them is that
    let mut tracer = stage.tracer(SMALL);
    let up = look([0.0, 0.1, 50.0], [0.0, 0.0, 90.0], 0.3);
    for samples in [3, 23, 40] {
        tracer.begin(&sky, false, &up, [8, 8], quality(samples), None).unwrap();
        finish(&mut tracer);
        let noise = tracer.noise(&curve(), 0.0).unwrap();
        assert!(noise.worst < 1e-4, "{samples}: {noise:?}");
    }
    assert_eq!(stage.card.mistakes(), 0);
}
