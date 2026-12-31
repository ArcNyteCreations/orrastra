// SPDX-License-Identifier: GPL-3.0-or-later
//! Whole pictures, on whatever card there is: Mesa's software driver will do.

mod exact;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use orrastra_field::{Join, Outline, Place, Solid};
use orrastra_gpu::{Card, Turns};
use orrastra_render::trials::{self, block, look, recipe, upright};
use orrastra_render::{
    Bend, Form, Heard, Limits, Look, Material, Order, Principled, Projection, Quality, Renderer, Saved, Shown, Subject,
    Sun, Thing, Tracer, View,
};

use exact::Exact;

const SMALL: Limits = Limits {
    paths: 1 << 14,
    in_line: 3,
    work: 4.0,
    fixed: Some([6000, 6000]),
    page: 1 << 20,
    own_walk: false,
};

/// The card of the tests, and a tracer with either walk whose programs the others use too: a software driver takes long to make them, and
/// not every one keeps them for the next card.
struct Stage {
    card: Arc<Card>,
    made: [Tracer; 2],
}

/// The tests take turns: each of them keeps all of the software driver busy. Side by side on a slow machine one of them got nothing done
/// for a minute, which counts as a lost card.
fn turn() -> MutexGuard<'static, Option<Stage>> {
    static TURN: Mutex<Option<Stage>> = Mutex::new(None);
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn stage(turn: &mut Option<Stage>) -> &Stage {
    turn.get_or_insert_with(|| {
        let card = card();
        let made = [false, true].map(|own_walk| {
            let mut tracer = Tracer::new(&card, Limits { own_walk, ..SMALL }).unwrap();
            tracer.ready().unwrap();
            tracer
        });
        Stage { card, made }
    })
}

impl Stage {
    fn tracer(&self, limits: Limits) -> Tracer {
        self.made[usize::from(limits.own_walk)].beside(limits).unwrap()
    }

    fn began(&self, limits: Limits, scene: &(Subject, View), size: [u32; 2], samples: u32) -> Tracer {
        began(self.tracer(limits), scene, size, samples)
    }
}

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

fn began(mut tracer: Tracer, scene: &(Subject, View), size: [u32; 2], samples: u32) -> Tracer {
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

/// Leaves of half a millimeter, 30 m from the point the card counts from. There its numbers are coarse against their size.
fn small_and_far() -> (Subject, View) {
    let (mut subject, mut view) = trials::leaves(300).unwrap();
    let off = [29.3, -27.1, 30.4];
    for thing in &mut subject.things {
        thing.place = std::array::from_fn(|r| thing.place[r].map(|x| x * 0.005));
        (0..3).for_each(|r| thing.place[r][3] += off[r]);
    }
    view.at = std::array::from_fn(|k| view.at[k] * 0.005 + off[k]);
    (subject, view)
}

/// Panes, glass, chalk and half open things, all with holes and standing in each other. Every second one is upright, so many of them share a
/// plane. Shadows go through several, and some rays are too much for one go in one walk and not in the other.
fn heap() -> (Subject, View) {
    let mut seed = 4_u32;
    let mut dice = |many: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % many
    };
    let form = |half: [f32; 3]| {
        let mut steps = vec![(block(half), Join::Add)];
        for k in 0..9_u8 {
            let middle = [k % 3, k / 3].map(|c| f32::from(c) - 1.0);
            let hole = Solid {
                outline: Outline::Circle,
                half: [0.25 * half[0].min(half[1]), 0.0],
                low: -900.0,
                high: 900.0,
                place: Place::on(
                    [middle[0] * half[0] * 0.65, middle[1] * half[1] * 0.65, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                ),
                ..block([0.0; 3])
            };
            steps.push((hole, Join::Cut));
        }
        Arc::new(Form::recipe(&recipe(&steps), 12).unwrap().unwrap())
    };
    let material = |change: &dyn Fn(&mut Principled)| {
        let mut p = Principled::default();
        change(&mut p);
        Material::new(Look::Principled(p))
    };
    let things = (0..40).map(|id| {
        // every second one stands askew
        let mut part = || {
            if id % 2 == 0 {
                0.0
            } else {
                f64::from(dice(1000)) / 500.0 - 1.0
            }
        };
        let (a, b, c) = (part(), part(), part());
        let long = 1.0 + a * a + b * b + c * c;
        let turned = [
            [1.0 + a * a - b * b - c * c, 2.0 * (a * b - c), 2.0 * (a * c + b)],
            [2.0 * (a * b + c), 1.0 - a * a + b * b - c * c, 2.0 * (b * c - a)],
            [2.0 * (a * c - b), 2.0 * (b * c + a), 1.0 - a * a - b * b + c * c],
        ];
        Thing {
            form: dice(3),
            place: std::array::from_fn(|r| {
                let at = (f64::from(dice(9)) - 4.0) * 0.25;
                std::array::from_fn(|c| match c {
                    3 if r == 2 && id % 2 == 0 => 0.0,
                    3 => at,
                    _ => 0.002 * turned[r][c] / long,
                })
            }),
            material: dice(4),
            id,
        }
    });
    let subject = Subject {
        things: things.collect(),
        forms: vec![
            form([125.0, 125.0, 250.0]),
            form([250.0, 125.0, 60.0]),
            form([375.0, 250.0, 3.0]),
        ],
        materials: vec![
            material(&|p| p.alpha = 0.6),
            material(&|p| {
                p.transmission_weight = 1.0;
                p.roughness = 0.2;
            }),
            material(&|p| {
                p.transmission_weight = 1.0;
                p.thin_wall = true;
                p.roughness = 0.0;
            }),
            Material::plain([0.8; 3]),
        ],
        sun: Some(Sun {
            to: [0.3, 0.5, 0.8],
            light: [2.0; 3],
            wide: 5.0,
        }),
        sky: [0.3; 3],
    };
    (subject, look([1.4, -1.9, 0.9], [0.0; 3], 0.5))
}

/// However the work is cut up and whichever way rays are asked, not a bit of the picture changes.
#[test]
fn the_same_picture_whatever_the_works_are_like() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    for (scene, size) in [
        (trials::yard().unwrap(), [97, 61]),
        (trials::leaves(300).unwrap(), [64, 48]),
        (small_and_far(), [64, 48]),
        (trials::plates(trials::looks::clear_and_shiny()).unwrap(), [96, 24]),
        (heap(), [48, 32]),
    ] {
        let first = sums(&mut stage.began(SMALL, &scene, size, 5));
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
            let other = sums(&mut stage.began(limits, &scene, size, 5));
            assert!(other == first, "{name}: another picture of {size:?}");
        }
        let mut seed = stage.tracer(SMALL);
        let other = Quality { seed: 1, ..quality(5) };
        seed.begin(&scene.0, false, &scene.1, size, other, None).unwrap();
        assert!(sums(&mut seed) != first, "another seed gives other grain");
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// Scenes that are bad for rays: along a wall, low over a floor, through many boxes in line, thin things. Every ray ends, and meets what
/// is there.
#[test]
fn every_ray_ends_and_meets_what_is_there() {
    let mut turn = turn();
    let stage = stage(&mut turn);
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
            let mut tracer = stage.began(Limits { own_walk, ..SMALL }, &scene, size, 2);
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
    assert_eq!(stage.card.mistakes(), 0);
}

/// Through every kind of camera each pixel shows what is there, and as much light arrives as the lens lets through.
#[test]
fn every_kind_of_camera_shows_what_is_there() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let size = [64, 48];
    let (subject, eye) = trials::yard().unwrap();
    let nothing = Subject {
        sky: [1.0; 3],
        ..Default::default()
    };
    let mut tracer = stage.tracer(SMALL);
    let of = |kind| View { kind, ..eye };
    let bend = Bend {
        round: [0.15, -0.03, 0.01],
        decentre: [0.01, -0.02],
        uneven: [0.05, -0.03],
    };
    let numbers = [0.0, 1.1, 0.0, -0.05, 0.0];
    let pi = std::f64::consts::PI;
    for view in [
        View {
            shift: [0.2, -0.1],
            pixel: 1.5,
            falloff: 1.0,
            bend,
            ..eye
        },
        View {
            clip: [6.0, 9.0],
            ..eye
        },
        of(Projection::Flat { half: 4.0, before: 3.0 }),
        of(Projection::Globe {
            up: [-pi / 2.0, pi / 2.0],
            round: [-pi, pi],
        }),
        of(Projection::CubeFace),
        of(Projection::MirrorBall),
        of(Projection::Fisheye { sees: 3.0 }),
        of(Projection::FisheyeLens { sees: 3.4, long: 0.6 }),
        of(Projection::FisheyeMeasured { sees: 2.0, numbers }),
        of(Projection::Cylinder {
            round: [-pi, pi],
            heights: [-1.0, 0.5],
        }),
    ] {
        tracer.begin(&subject, false, &view, size, quality(1), None).unwrap();
        finish(&mut tracer);
        let given = tracer.given().unwrap();
        let shows = given.iter().filter(|g| g.thing != u32::MAX).count();
        assert!(shows > 200, "{view:?} shows only {shows}");
        let wrong = Exact::of(&subject).wrong(&view, size, &given);
        assert!(
            wrong.is_empty(),
            "{view:?}: {} pixels are wrong: {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(5)]
        );
        tracer.begin(&nothing, false, &view, size, quality(1), None).unwrap();
        for (i, got) in light(&mut tracer).into_iter().enumerate() {
            let pixel = [i as u32 % size[0], i as u32 / size[0]];
            let wants = view.ray(size, exact::first_place(pixel)).map_or(0.0, |r| r.share);
            assert!(
                (f64::from(got[0]) - wants).abs() < 1e-3,
                "{view:?} {pixel:?}: {got:?}, not {wants}"
            );
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// What the camera shows begins at its clip start. Where that lies inside of a solid, the solid is seen from inside, where it ends, and so
/// is what is nearer than that. It never becomes a cut face, and never a hole.
#[test]
fn a_clip_start_inside_of_a_solid_shows_it_from_inside() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let size = [64, 48];
    let (yard, eye) = trials::yard().unwrap();
    // a block of 1 m, whose middle is 5 m away
    let one = Subject {
        forms: vec![Arc::new(
            Form::recipe(&recipe(&[(block([500.0; 3]), Join::Add)]), 12)
                .unwrap()
                .unwrap(),
        )],
        things: vec![Thing {
            form: 0,
            place: upright([0.0; 3], 0.001),
            material: 0,
            id: 7,
        }],
        ..yard.clone()
    };
    let straight = look([5.0, 0.0, 0.0], [0.0; 3], 0.05);
    for own_walk in [false, true] {
        let mut tracer = stage.tracer(Limits { own_walk, ..SMALL });
        let mut given = |subject: &Subject, view: &View| {
            tracer.begin(subject, false, view, size, quality(1), None).unwrap();
            finish(&mut tracer);
            assert_eq!(tracer.done().bad, 0);
            tracer.given().unwrap()
        };
        for (start, thing, depth) in [(4.0, 7, 4.5), (5.0, 7, 5.5), (5.4, 7, 5.5), (6.0, u32::MAX, 0.0)] {
            let clip = [start, 100.0];
            let all = given(&one, &View { clip, ..straight });
            let off = all.iter().find(|g| g.thing != thing || (g.depth - depth).abs() > 2e-3);
            assert!(
                off.is_none(),
                "from {start} m on, own walk {own_walk}: {:?}",
                off.map(|g| (g.thing, g.depth))
            );
        }
        // a flat view and one through a lens, among many blocks with holes
        for step in 0..8 {
            let clip = [6.0 + 0.7 * f64::from(step), 1000.0];
            let kind = Projection::Flat { half: 4.0, before: 3.0 };
            for view in [View { clip, ..eye }, View { clip, kind, ..eye }] {
                let wrong = Exact::of(&yard).wrong(&view, size, &given(&yard, &view));
                assert!(
                    wrong.is_empty(),
                    "{view:?}, own walk {own_walk}: {} pixels are wrong: {:?}",
                    wrong.len(),
                    &wrong[..wrong.len().min(5)]
                );
            }
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A picture that went on from its sums on another card is the one that was never stopped.
#[test]
fn a_picture_goes_on_on_another_card() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let scene = trials::yard().unwrap();
    let size = [90, 57];
    let whole = sums(&mut stage.began(SMALL, &scene, size, 6));
    let limits = Limits {
        fixed: Some([900, 200]),
        ..SMALL
    };
    let first = card();
    let mut tracer = Tracer::new(&first, limits).unwrap();
    tracer.ready().unwrap();
    let mut tracer = began(tracer, &scene, size, 6);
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
    let mut tracer = stage.tracer(SMALL);
    tracer
        .begin(&scene.0, false, &scene.1, size, quality(6), Some(&half))
        .unwrap();
    assert!(sums(&mut tracer) == whole, "another picture");
    assert_eq!(stage.card.mistakes(), 0);
}

/// Out of time while the sums come down: it is finished only once every path that was begun is in.
#[test]
fn what_is_finished_stays_as_it_is() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let limits = Limits {
        fixed: Some([900, 200]),
        ..SMALL
    };
    let mut tracer = stage.tracer(limits);
    let (subject, view) = trials::yard().unwrap();
    for later in 1..20 {
        tracer
            .begin(&subject, later > 1, &view, [90, 57], quality(6), None)
            .unwrap();
        (0..12).for_each(|_| tracer.work().unwrap());
        tracer.save();
        (0..later).for_each(|_| tracer.work().unwrap());
        tracer.stop();
        finish(&mut tracer);
        let samples = tracer.done().samples;
        (0..8).for_each(|_| tracer.work().unwrap());
        assert_eq!(tracer.done().samples, samples, "stopped {later} works after a save");
    }
}

/// White things under a white sky can't be told from it: light is neither lost nor made on the way. And what the sun does to a floor can
/// be worked out by hand.
#[test]
fn light_is_neither_lost_nor_made() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (mut subject, view) = trials::yard().unwrap();
    subject.sun = None;
    subject.sky = [1.0; 3];
    subject
        .materials
        .iter_mut()
        .for_each(|m| *m = Material::plain([1.0; 3]));
    let mut tracer = stage.tracer(SMALL);
    let many = Quality {
        bounces: 60,
        ..quality(32)
    };
    tracer.begin(&subject, false, &view, [48, 32], many, None).unwrap();
    let white = light(&mut tracer);
    let mean = white.iter().map(|p| p[1]).sum::<f32>() / white.len() as f32;
    assert!((mean - 1.0).abs() < 0.003, "{mean}");

    let floor = recipe(&[(block([500.0, 500.0, 5.0]), orrastra_field::Join::Add)]);
    let mut subject = Subject {
        forms: vec![Arc::new(Form::recipe(&floor, 4).unwrap().unwrap())],
        things: vec![Thing {
            form: 0,
            place: upright([0.0; 3], 0.1),
            material: 0,
            id: 7,
        }],
        materials: vec![Material::plain([0.5, 0.25, 0.0])],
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

    // A sun so wide that many paths run into it by themselves: both ways to find it together give its light once, whether a floor is asked
    // or the camera looks into it.
    let sun = subject.sun.as_mut().unwrap();
    sun.wide = 60.0;
    let to = [sun.to[0] * 10.0, 0.0, 5.0 + sun.to[2] * 10.0];
    let mean_of = |tracer: &mut Tracer, view: &View| {
        tracer
            .begin(&subject, false, view, [32, 32], quality(64), None)
            .unwrap();
        let all = light(tracer);
        all.iter().map(|p| p[0]).sum::<f32>() / all.len() as f32
    };
    let mean = mean_of(&mut tracer, &view);
    let wants = 0.5 * (2.0 * 0.8 / std::f32::consts::PI + 0.3);
    assert!((mean - wants).abs() < 0.003, "{mean}, not {wants}");
    let mean = mean_of(&mut tracer, &look([0.0, 0.0, 5.0], to, 0.2));
    let wants = 2.0 / (std::f32::consts::PI * 0.25) + 0.3;
    assert!((mean - wants).abs() < 0.003, "{mean}, not {wants}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// The same for what light goes through and what it comes off: solid glass, clear and frosted, a sheet with holes, thin panes, metal, and
/// all of it one behind the other. And the sun is as bright in a mirror as in the sky.
#[test]
fn glass_and_mirrors_neither_lose_nor_make_light() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let look_of = |change: &dyn Fn(&mut Principled)| {
        let mut p = Principled {
            base_color: [1.0; 3],
            ..Default::default()
        };
        change(&mut p);
        Material::new(Look::Principled(p))
    };
    let glass = |roughness: f32, thin_wall: bool| {
        look_of(&|p| {
            p.transmission_weight = 1.0;
            p.roughness = roughness;
            p.thin_wall = thin_wall;
        })
    };
    let metal = |roughness: f32| {
        look_of(&|p| {
            p.metallic = 1.0;
            p.roughness = roughness;
        })
    };
    let holes = look_of(&|p| p.alpha = 0.5);
    let all = vec![
        glass(0.0, false),
        glass(0.4, false),
        glass(0.0, true),
        glass(0.4, true),
        holes,
        metal(0.4),
    ];
    let (mut subject, _) = trials::plates(all).unwrap();
    subject.materials[0] = Material::plain([1.0; 3]);
    subject.sun = None;
    subject.sky = [1.0; 3];
    let mut tracer = stage.tracer(SMALL);
    let many = Quality {
        bounces: 63,
        ..quality(32)
    };
    let view = look([3.2, -1.2, 0.3], [0.0, 0.0, 0.0], 0.12);
    tracer.begin(&subject, false, &view, [48, 24], many, None).unwrap();
    let all = light(&mut tracer);
    let mean = all.iter().map(|p| p[1]).sum::<f32>() / all.len() as f32;
    assert!((mean - 1.0).abs() < 0.005, "{mean}");

    // light goes through both faces of a plate and loses a tenth at each, however large it is
    let mut plate = subject.clone();
    plate.things.truncate(2);
    plate.materials[1] = look_of(&|p| {
        p.base_color = [0.0; 3];
        p.specular_ior_level = 0.0;
        p.alpha = 0.1;
    });
    for size in [0.4e-3, 1.0e-3, 5.0e-3] {
        plate.things[1].place = upright([0.0, 0.0, 10.0], size);
        let view = look([0.1, -3.0, 10.2], [0.0, 0.0, 10.0], 0.02);
        tracer.begin(&plate, false, &view, [16, 16], quality(64), None).unwrap();
        let all = light(&mut tracer);
        let mean = all.iter().map(|p| p[1]).sum::<f32>() / all.len() as f32;
        assert!((mean - 0.81).abs() < 0.015, "{mean} through {size}");
    }

    subject.materials.iter_mut().for_each(|m| *m = metal(0.0));
    subject.sky = [0.0; 3];
    subject.sun = Some(Sun {
        to: [0.0, 0.6, 0.8],
        light: [2.0; 3],
        wide: 20.0,
    });
    let view = look([0.0, -0.7 - 0.6, -0.24 + 0.8], [0.0, -0.7, -0.24], 0.1);
    tracer
        .begin(&subject, false, &view, [16, 16], quality(16), None)
        .unwrap();
    let wants = 2.0 / (std::f32::consts::PI * 10f32.to_radians().sin().powi(2));
    for p in light(&mut tracer) {
        assert!((p[1] / wants - 1.0).abs() < 0.002, "{}, not {wants}", p[1]);
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// However heavy or wrong a material is, there is a picture, made of numbers, and the works stay cut up.
#[test]
fn no_material_stops_the_engine() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let wrong = |x: f32| {
        Material::new(Look::Principled(Principled {
            base_color: [x; 3],
            roughness: x,
            ior: x,
            metallic: 0.5,
            emission_strength: x,
            thin_film_thickness: x,
            ..Default::default()
        }))
    };
    let mut too_big = Material::plain([0.5; 3]);
    for i in 0..1000 {
        let one = too_big.instructions.number(i as f32);
        too_big.instructions.plus(one, one);
    }
    assert!(too_big.wrong().is_some());
    let all = vec![
        trials::looks::heaviest(),
        wrong(f32::NAN),
        wrong(f32::INFINITY),
        wrong(-1.0e30),
        too_big,
    ];
    let mut tracer = stage.began(
        Limits { fixed: None, ..SMALL },
        &trials::plates(all).unwrap(),
        [96, 24],
        4,
    );
    finish(&mut tracer);
    assert_eq!(tracer.done().bad, 0);
    assert_eq!(stage.card.mistakes(), 0);
}

/// There is always a picture to look at, also of nothing.
#[test]
fn a_picture_of_nothing_is_the_sky() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let nothing = Subject {
        sky: [0.25, 0.5, 1.0],
        ..Default::default()
    };
    for own_walk in [false, true] {
        let scene = (nothing.clone(), look([0.0; 3], [1.0, 0.0, 0.0], 0.5));
        let mut tracer = stage.began(Limits { own_walk, ..SMALL }, &scene, [9, 5], 3);
        assert!(light(&mut tracer).iter().all(|p| *p == [0.25, 0.5, 1.0]));
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A ray that starts on a flat plate can't meet that plate again, however thin it is, from how far away and how aslant it is seen. When one
/// does, leaves come out too dark.
#[test]
fn no_ray_meets_the_thin_plate_it_starts_on() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let size = [64, 48];
    let thin = recipe(&[(block([400.0, 150.0, 1.0]), orrastra_field::Join::Add)]);
    for own_walk in [false, true] {
        let mut tracer = stage.tracer(Limits { own_walk, ..SMALL });
        for (tilt, away) in [
            (0.0, 0.2),
            (0.4, 0.3),
            (1.2, 0.3),
            (1.5, 0.2),
            (0.7, 40.0),
            (1.45, 40.0),
        ] {
            // 12 cm long and 0.3 mm thick, as a leaf is; it lies in the plane that is turned about x
            let (sin, cos) = f64::sin_cos(tilt);
            let place = [[1.0, 0.0, 0.0, 7.0], [0.0, cos, -sin, 3.0], [0.0, sin, cos, 2.0]];
            let scale = |r: [f64; 4]| [r[0] * 1.5e-4, r[1] * 1.5e-4, r[2] * 1.5e-4, r[3]];
            let subject = Subject {
                forms: vec![Arc::new(Form::recipe(&thin, 12).unwrap().unwrap())],
                things: vec![Thing {
                    form: 0,
                    place: place.map(scale),
                    material: 0,
                    id: 0,
                }],
                materials: vec![Material::plain([0.8; 3])],
                sun: Some(Sun {
                    to: [0.3, -sin + 0.2 * cos, cos + 0.2 * sin],
                    light: [1.0; 3],
                    wide: 0.53,
                }),
                sky: [0.0; 3],
            };
            // from above it, so that the side in the sun is the one that is seen
            let eye = [
                7.0 + 0.1 * away,
                3.0 - 0.3 * away * cos - away * sin,
                2.0 - 0.3 * away * sin + away * cos,
            ];
            let view = look(eye, [7.0, 3.0, 2.0], 0.01 / away);
            tracer.begin(&subject, false, &view, size, quality(1), None).unwrap();
            let lit = light(&mut tracer).iter().filter(|l| l[0] > 0.0).count() as u64;
            let hits = tracer.given().unwrap().iter().filter(|g| g.thing == 0).count() as u64;
            assert!(hits == 64 * 48, "tilt {tilt}, from {away} m: {hits}");
            assert_eq!(
                (lit, tracer.done().bounces),
                (hits, hits),
                "tilt {tilt}, from {away} m, own walk {own_walk}"
            );
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// The engine's own thread: a picture comes, a new order takes its place, and after a lost card the same picture goes on, to the same bits
/// as one that was never disturbed. Taking a card away leaves nothing on it.
#[test]
fn the_thread_goes_on_when_the_card_is_lost() {
    let _turn = turn();
    let (tell, heard) = std::sync::mpsc::channel();
    let renderer = Renderer::start(SMALL, move |h| drop(tell.send(h))).unwrap();
    let scene = trials::yard().unwrap();
    let size = [90, 57];
    let order = |samples| Order {
        subject: Arc::new(scene.0.clone()),
        view: scene.1,
        size,
        quality: quality(samples),
        bright: 1.0,
    };
    let wait = |number: u64| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(180);
        loop {
            let left = end.saturating_duration_since(std::time::Instant::now());
            match heard.recv_timeout(left).expect("it does not come") {
                Heard::Failed(why) => panic!("{why:#}"),
                Heard::Shown => {
                    if let Some(shown) = renderer.newest().filter(|s| s.order == number && s.finished) {
                        return shown;
                    }
                }
                _ => {}
            }
        }
    };
    let pixels = |shown: &Shown, card: &Arc<Card>| shown.image.read(&mut Turns::new(card).unwrap()).unwrap();

    let first = card();
    let lent = renderer.use_card(&first);
    let whole = pixels(&wait(renderer.render(order(8))), &first);
    let few = pixels(&wait(renderer.render(order(1))), &first);
    assert!(few != whole);

    // out of time long before all its samples are in, it ends with whole ones
    let mut short = order(1 << 17);
    short.quality.time = Some(std::time::Duration::from_millis(300));
    let stopped = wait(renderer.render(short)).samples;
    assert!(stopped > 0.0 && stopped < 1e5, "{stopped}");

    // lost in the middle of it
    let number = renderer.render(order(8));
    while renderer.newest().is_none_or(|s| s.order != number) {
        heard.recv_timeout(std::time::Duration::from_secs(180)).unwrap();
    }
    first.lose();
    drop(lent);
    assert_eq!(
        Arc::strong_count(&first),
        1,
        "it still holds something on the lost card"
    );
    drop(first);
    let second = card();
    let lent = renderer.use_card(&second);
    assert!(
        pixels(&wait(number), &second) == whole,
        "another picture after the card was lost"
    );
    drop(renderer);
    drop(lent);
    assert_eq!((second.mistakes(), Arc::strong_count(&second)), (0, 1));
}

/// After a rest the subject is still on the card: only the eye has moved, and the first picture comes at once.
#[test]
fn a_rest_does_not_build_everything_anew() {
    let _turn = turn();
    let (tell, heard) = std::sync::mpsc::channel();
    let renderer = Renderer::start(SMALL, move |h| drop(tell.send(h))).unwrap();
    let card = card();
    let lent = renderer.use_card(&card);
    let (subject, mut view) = trials::leaves(50_000).unwrap();
    let mut first_after = |subject: &Arc<Subject>| {
        view.at[0] += 0.01;
        let began = std::time::Instant::now();
        let number = renderer.render(Order {
            subject: subject.clone(),
            view,
            size: [32, 24],
            quality: quality(1),
            bright: 1.0,
        });
        let mut first = None;
        loop {
            match heard.recv_timeout(std::time::Duration::from_secs(180)).unwrap() {
                Heard::Failed(why) => panic!("{why:#}"),
                Heard::Shown => {}
                _ => continue,
            }
            if let Some(shown) = renderer.newest().filter(|s| s.order == number) {
                let first = *first.get_or_insert(began.elapsed());
                if shown.finished {
                    return first;
                }
            }
        }
    };
    let held = Arc::new(subject);
    first_after(&held);
    let mut rested = vec![];
    for _ in 0..3 {
        renderer.rest();
        std::thread::sleep(std::time::Duration::from_millis(100));
        rested.push(first_after(&held));
    }
    let anew: Vec<_> = (0..3).map(|_| first_after(&Arc::new(Subject::clone(&held)))).collect();
    println!("after a rest {rested:?}, built anew {anew:?}");
    assert!(
        *rested.iter().min().unwrap() * 3 < *anew.iter().min().unwrap(),
        "{rested:?} {anew:?}"
    );
    drop(lent);
}
