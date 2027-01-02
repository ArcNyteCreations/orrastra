// SPDX-License-Identifier: GPL-3.0-or-later
//! What a compositor gets beside a picture.

use std::sync::Mutex;

use orrastra_render::Shows;

use super::*;

const SIZE: [u32; 2] = [96, 32];
const SAMPLES: u32 = 24;

/// One test at a time: they use the largest programs, and four pictures with them at once took more than 15 GB. Side by side they were hardly
/// quicker.
static ONE: Mutex<()> = Mutex::new(());

/// Chalk, a mirror, glass, a lamp and a net, side by side on a table of chalk.
fn plates() -> (Subject, View) {
    let of = |change: &dyn Fn(&mut Principled)| {
        let mut p = Principled::default();
        change(&mut p);
        Material::new(Look::Principled(p))
    };
    let plates = vec![
        Material::plain([0.6, 0.3, 0.1]),
        of(&|p| {
            p.base_color = [0.9, 0.6, 0.3];
            p.metallic = 1.0;
            p.roughness = 0.0;
        }),
        of(&|p| {
            p.transmission_weight = 1.0;
            p.roughness = 0.0;
        }),
        of(&|p| {
            p.base_color = [0.0; 3];
            p.specular_ior_level = 0.0;
            p.emission_color = [1.0, 0.5, 0.25];
            p.emission_strength = 3.0;
        }),
        of(&|p| p.alpha = 0.4),
    ];
    let (mut subject, _) = trials::plates(plates);
    subject.sky = [0.2, 0.3, 0.5];
    (subject, look([0.0, -1.6, 0.35], [0.0, 0.0, 0.0], 0.85))
}

fn shows(tracer: &mut Tracer) -> Vec<Shows> {
    let mut all = vec![];
    assert!(tracer.shows(|| Ok(true), |some| all.extend_from_slice(some)).unwrap());
    all
}

fn all_of(saved: &Saved) -> std::ops::Range<usize> {
    0..saved.size().iter().product::<u32>() as usize
}

/// The parts of the light are all of it in every pixel, and each is what its name says.
#[test]
fn light_comes_in_parts_that_add_up_to_it() {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut turn = turn();
    let stage = stage(&mut turn);
    let scene = plates();
    let plain = sums(&mut stage.began(SMALL, &scene, SIZE, SAMPLES));
    assert!(plain.kinds(0..1).is_none());
    let mut tracer = stage.tracer(SMALL);
    tracer.kinds(true);
    let mut tracer = began(tracer, &scene, SIZE, SAMPLES);
    let saved = sums(&mut tracer);
    let (light, kinds) = (saved.light(all_of(&saved)), saved.kinds(all_of(&saved)).unwrap());
    let shows = shows(&mut tracer);
    let mean = |all: &[[f32; 3]]| all.iter().flatten().sum::<f32>() / all.len() as f32;
    let (with, without) = (mean(&light), mean(&plain.light(all_of(&plain))));
    assert!((with / without - 1.0).abs() < 0.002, "{with}, not {without}");

    let mut seen = [0; 7];
    for ((light, kinds), shows) in light.iter().zip(&kinds).zip(&shows) {
        let parts: &[[f32; 3]; 10] = bytemuck::cast_ref(kinds);
        for c in 0..3 {
            let sum = parts.iter().map(|p| f64::from(p[c])).sum::<f64>();
            assert!(
                (sum - f64::from(light[c])).abs() < 1e-6 * sum.max(1.0),
                "{sum}, not {light:?}"
            );
        }
        assert_eq!(shows.samples, SAMPLES);
        assert_eq!(shows.many.iter().sum::<u32>(), shows.hits);
        let only = |which: &[usize]| {
            let dark = |(k, p): (usize, &[f32; 3])| which.contains(&k) || p.iter().all(|x| *x < 1e-4);
            assert!(parts.iter().enumerate().all(dark), "{which:?}: {kinds:?}");
        };
        let is = |color: [f32; 3], wants: [f32; 3]| {
            let near = (0..3).all(|c| (color[c] / SAMPLES as f32 - wants[c]).abs() < 0.01);
            assert!(near, "{color:?}, not {wants:?} times {SAMPLES}");
        };
        let whole = shows.hits == SAMPLES && shows.many[0] == SAMPLES;
        let what = if whole { shows.whose[0][1] as usize } else { 6 };
        if shows.hits == 0 {
            only(&[7]);
            assert!(
                kinds
                    .around
                    .iter()
                    .zip([0.2, 0.3, 0.5])
                    .all(|(a, b)| (a - b).abs() < 1e-4),
                "{kinds:?}"
            );
        } else if whole {
            match what {
                1 => {
                    only(&[0, 1]);
                    is(shows.scattered, [0.6, 0.3, 0.1]);
                }
                2 => {
                    only(&[2, 3]);
                    is(shows.shining, [0.9, 0.6, 0.3]);
                }
                3 => {
                    only(&[2, 3, 4, 5]);
                    assert!(kinds.passed_on.iter().flatten().sum::<f32>() > 0.2, "{kinds:?}");
                }
                4 => {
                    only(&[6]);
                    let wants = [3.0, 1.5, 0.75];
                    assert!((0..3).all(|c| (kinds.glowing[c] - wants[c]).abs() < 1e-4), "{kinds:?}");
                }
                _ => {}
            }
        }
        seen[what] += 1;
    }
    assert!(
        seen.iter().enumerate().all(|(k, many)| k == 5 || *many > 10),
        "{seen:?}"
    );

    // six rays in ten go through the net, and its back side is hidden from the camera
    let sees = |i: usize| {
        let all = shows[i].whose.iter().zip(shows[i].many);
        all.filter(|(whose, _)| whose[1] == 5)
            .map(|(_, many)| many)
            .sum::<u32>()
    };
    let (wide, many) = (SIZE[0] as usize, shows.len());
    let inner = (wide..many - wide).filter(|i| [i - wide, i - 1, *i, i + 1, i + wide].iter().all(|i| sees(*i) > 0));
    let inner: Vec<u32> = inner.map(sees).collect();
    let share = inner.iter().sum::<u32>() as f32 / (inner.len() as u32 * SAMPLES) as f32;
    assert!(
        inner.len() > 10 && (share - 0.4).abs() < 0.03,
        "{share} of {}",
        inner.len()
    );

    // what lies where a pixel says is at the height of the table, or on a plate
    let (view, given) = (&scene.1, tracer.given().unwrap());
    for (i, given) in given.iter().enumerate().filter(|(_, g)| g.thing == 0) {
        let at = view
            .place(SIZE, [i as u32 % SIZE[0], i as u32 / SIZE[0]], given)
            .unwrap();
        let on_it = at[2] < -0.239 && at[0].abs() < 3.001 && at[1].abs() < 1.001;
        assert!(on_it, "{at:?}");
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// When one thing alone gives light, and nothing gives any back, a pixel is as light as the share of its samples that saw it: edges, a lens
/// out of focus and what stands before it, all in there.
#[test]
fn the_share_of_each_thing_in_a_pixel_is_exact() {
    use orrastra_render::{Exposure, Iris};
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (mut subject, mut view) = plates();
    view.iris = Some(Iris {
        radius: 0.05,
        tall: 1.0,
        focus: 1.0,
        lean: [0.0; 2],
        blades: 0,
        turn: 0.0,
        curved: 1.0,
    });
    // partly behind the glass
    subject.things[4].place = upright([0.3, 0.4, 0.05], 0.001);
    (subject.lamps, subject.sky) = (vec![], [0.0; 3]);
    for (k, material) in subject.materials.iter_mut().enumerate() {
        let Look::Principled(p) = &mut material.look else {
            panic!()
        };
        (p.base_color, p.specular_ior_level, p.metallic, p.transmission_weight) = ([0.0; 3], 0.0, 0.0, 0.0);
        (p.emission_color, p.emission_strength) = ([1.0; 3], if k == 4 { 1.0 } else { 0.0 });
    }
    let mut tracer = stage.tracer(SMALL);
    tracer.exposes(Exposure::default());
    tracer.kinds(true);
    // where something is half open, how many samples go on is left to chance
    subject.things.pop();
    let mut tracer = began(tracer, &(subject, view), SIZE, SAMPLES);
    let saved = sums(&mut tracer);
    let (light, shows) = (saved.light(all_of(&saved)), shows(&mut tracer));
    let mut soft = 0;
    for (light, shows) in light.iter().zip(&shows) {
        let all = shows.whose.iter().zip(shows.many).filter(|(whose, _)| whose[0] == 4);
        let share = all.map(|(_, many)| many).sum::<u32>() as f32 / SAMPLES as f32;
        assert!((light[1] - share).abs() < 1e-5, "{} {share} {shows:?}", light[1]);
        soft += u32::from(share > 0.0 && share < 1.0);
    }
    assert!(soft > 30, "{soft}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// The bright patterns that glass throws are light the floor scatters, and it came over other surfaces: lamps send it, paths from the eye
/// don't.
#[test]
fn patterns_of_glass_are_in_the_parts_too() {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut turn = turn();
    let stage = stage(&mut turn);
    let floor = Material::new(Look::Principled(Principled {
        base_color: [0.6; 3],
        specular_ior_level: 0.0,
        ..Default::default()
    }));
    let places = [(0, upright([0.0, 0.0, -0.5], 1.0)), (1, upright([0.0, 0.0, 0.8], 1.0))];
    let shapes = [block([4.0, 4.0, 0.5]), trials::round(0.5)];
    let mut subject = trials::subject(&shapes, &places, sun([0.5, 0.0, 1.0], [3.0; 3], 0.5));
    subject.materials = vec![floor, glass::clear(1.5, [1.0; 3])];
    subject.objects = vec![Object::default(); 2];
    subject.sky = [0.0; 3];
    for thing in &mut subject.things {
        thing.object = thing.id;
    }
    subject.objects[1].throws = true;
    subject.lamps[0].throws = true;
    let view = look([0.0, -3.0, 2.0], [-0.3, 0.0, 0.0], 0.5);
    let mut tracer = stage.tracer(SMALL);
    tracer.kinds(true);
    let saved = sums(&mut began(tracer, &(subject, view), [48, 48], 16));
    let (light, kinds) = (saved.light(all_of(&saved)), saved.kinds(all_of(&saved)).unwrap());
    let given = saved.given();
    let mut brightest = 0.0f32;
    for ((light, kinds), given) in light.iter().zip(&kinds).zip(&given) {
        let parts: &[[f32; 3]; 10] = bytemuck::cast_ref(kinds);
        let sum: f64 = parts.iter().map(|p| f64::from(p[1])).sum();
        assert!(
            (sum - f64::from(light[1])).abs() < 1e-6 * sum.max(1.0),
            "{sum}, not {light:?}"
        );
        if given.thing == 0 && parts[2..6].iter().all(|p| p[1] == 0.0) {
            brightest = brightest.max(kinds.scattered[1][1]);
        }
    }
    // the sun alone gives 3 * 0.6 at most there, and the glass bundles it
    assert!(brightest > 2.0, "{brightest}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// What smoke scatters is light of its own: it has nothing of the color of the wall behind.
#[test]
fn smoke_has_parts_of_its_own() {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut turn = turn();
    let stage = stage(&mut turn);
    let seen = |smoke: f32, wall: f32| {
        let places = [(0, upright([0.0, 0.0, -2.0], 1.0))];
        let mut subject = trials::subject(&[block([4.0, 4.0, 0.5])], &places, sun([0.5, 0.0, 1.0], [3.0; 3], 0.5));
        subject.materials = vec![Material::plain([wall; 3])];
        subject.sky = [0.0; 3];
        let mut one = smoke::cube([0.0; 3], 1.0, 2, 2.0, |_| 1.0);
        one.color = [smoke; 3];
        subject.smokes = vec![one];
        let mut tracer = stage.tracer(SMALL);
        tracer.kinds(true);
        let view = look([0.03, 0.01, 5.0], [0.03, 0.0101, 0.0], 0.1);
        let saved = sums(&mut began(tracer, &(subject, view), [32, 32], 64));
        let (light, kinds) = (saved.light(all_of(&saved)), saved.kinds(all_of(&saved)).unwrap());
        let mut all = [0.0; 10];
        for (light, kinds) in light.iter().zip(&kinds) {
            let parts: &[[f32; 3]; 10] = bytemuck::cast_ref(kinds);
            let sum: f64 = parts.iter().map(|p| f64::from(p[1])).sum();
            assert!(
                (sum - f64::from(light[1])).abs() < 1e-6 * sum.max(1.0),
                "{sum}, not {light:?}"
            );
            (0..10).for_each(|k| all[k] += parts[k][1] / 1024.0);
        }
        all
    };
    let [white, alone, dark] = [(0.9, 0.8), (0.9, 0.0), (0.0, 0.8)].map(|(smoke, wall)| seen(smoke, wall));
    // the lamp's light in the smoke is the same with any wall, and only a white one sends it more
    assert!(
        alone[8] > 0.05 && (white[8] / alone[8] - 1.0).abs() < 0.05,
        "{white:?} {alone:?}"
    );
    assert!(alone[9] > 0.01 && white[9] > 1.05 * alone[9], "{white:?} {alone:?}");
    assert!(alone[..8].iter().all(|p| *p < 1e-3), "{alone:?}");
    // white smoke before the wall hides as much of it as black smoke does
    assert!(dark[8] + dark[9] == 0.0 && dark[0] > 0.01, "{dark:?}");
    assert!((white[0] / dark[0] - 1.0).abs() < 0.1, "{white:?} {dark:?}");
    assert_eq!(stage.card.mistakes(), 0);
}
