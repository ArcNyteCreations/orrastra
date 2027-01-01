// SPDX-License-Identifier: GPL-3.0-or-later
//! Clear things that touch and reach into each other, held to how much light gets through a stack of plates, which is known, and to Cycles.

use super::*;

/// A wide plate: from where to where it goes up, its IOR, its color and its priority.
#[derive(Clone, Copy)]
struct Plate(f64, f64, f32, [f32; 3], i32);

const WHITE: [f32; 3] = [1.0; 3];
const GLASS: f32 = 1.5;
const WATER: f32 = 1.33;
const ICE: f32 = 1.31;
const UP: [f64; 3] = [0.0, 0.0, 1.0];
const AHEAD: [f64; 3] = [1.0, 0.0, 0.0];

pub(super) fn clear(ior: f32, color: [f32; 3]) -> Material {
    Material::new(Look::Principled(Principled {
        base_color: color,
        roughness: 0.0,
        ior,
        transmission_weight: 1.0,
        ..Default::default()
    }))
}

/// The plates over a sheet that glows, in the dark.
fn stack(plates: &[Plate], triangles: impl Fn(usize) -> bool) -> Subject {
    let all = plates.iter().copied().chain([Plate(-2.0, -1.9, 1.0, WHITE, 0)]);
    let (mut forms, mut things, mut materials) = (vec![], vec![], vec![]);
    for (i, Plate(low, high, ior, color, priority)) in all.enumerate() {
        let half = [400.0, 400.0, 50.0 * (high - low)];
        let (form, own) = if triangles(i) {
            let form = Arc::new(block_of_triangles(half.map(|x| x as f32)));
            (form, upright([0.0; 3], 1.0))
        } else {
            let (form, own) = Form::all_of(&block(half)).remove(0);
            (form, own[0])
        };
        things.push(Thing {
            form: i as u32,
            place: within(&upright([0.0, 0.0, 0.5 * (low + high)], 0.01), &own),
            material: i as u32,
            id: i as u32,
            object: 0,
        });
        forms.push(form);
        let mut material = clear(ior, color);
        material.priority = priority;
        materials.push(material);
    }
    materials.pop();
    materials.push(Material::new(Look::Principled(Principled {
        base_color: [0.0; 3],
        specular_ior_level: 0.0,
        emission_strength: 1.0,
        ..Default::default()
    })));
    Subject {
        forms,
        things,
        materials,
        ..Default::default()
    }
}

/// How much light comes up through what has these IORs one after the other, seen from the first of them so far aslant. Each face sends
/// back what Fresnel says, and what is between two goes back and forth.
fn gets_through(iors: &[f32], aslant: f64) -> f64 {
    let sine = f64::from(iors[0]) * aslant.sin();
    let (mut through, mut back) = (1.0, 0.0);
    for two in iors.windows(2) {
        let [a, b] = [two[0], two[1]].map(f64::from);
        let [x, y] = [a, b].map(|n| (1.0 - (sine / n).powi(2)).sqrt());
        let (s, p) = ((a * x - b * y) / (a * x + b * y), (b * x - a * y) / (b * x + a * y));
        let one = 0.5 * (s * s + p * p);
        // what this face and all above it do, seen from below
        let round = 1.0 - back * one;
        through *= (1.0 - one) / round;
        back = one + (1.0 - one).powi(2) * back / round;
    }
    through
}

/// A drink in its glass, ice in the drink, and plates that only just touch: between two of them there is one surface, and where they reach
/// into each other the one that stands above counts.
#[test]
fn clear_things_in_each_other_have_one_surface_between_them() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (red, blue) = ([0.81, 0.49, 0.36], [0.25, 0.36, 0.64]);
    let both = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|k| a[k] * b[k]);
    let none = |_: usize| false;
    let first = |i: usize| i == 0;
    let every = |i: usize| i < 9;
    // in the glass, 0.1 deep; touching it; and the other way round where the drink stands above
    let reaches = [Plate(0.0, 0.5, GLASS, WHITE, 0), Plate(0.4, 1.0, WATER, WHITE, 0)];
    let touches = [Plate(0.0, 0.5, GLASS, WHITE, 0), Plate(0.5, 1.0, WATER, WHITE, 0)];
    let above = [Plate(0.0, 0.5, GLASS, WHITE, 0), Plate(0.4, 1.0, WATER, WHITE, 1)];
    let colored = [Plate(0.0, 0.5, GLASS, red, 0), Plate(0.4, 1.0, WATER, blue, 0)];
    let colors_touch = [Plate(0.0, 0.5, GLASS, red, 0), Plate(0.5, 1.0, WATER, blue, 0)];
    let ice = [Plate(0.0, 1.0, WATER, WHITE, 0), Plate(0.3, 0.6, ICE, WHITE, 1)];
    let bubble = [Plate(0.0, 1.0, GLASS, WHITE, 0), Plate(0.3, 0.6, 1.0, WHITE, 1)];
    let hidden = [Plate(0.0, 1.0, GLASS, WHITE, 0), Plate(0.3, 0.6, WATER, red, 0)];
    let same = [Plate(0.0, 0.6, GLASS, WHITE, 0), Plate(0.4, 1.0, GLASS, WHITE, 0)];
    let two = [1.0, WATER, GLASS, 1.0];
    // the name, the plates, which of them are triangles, how high the eye is, the IORs on the way down from it, and the color
    type Case<'a> = (
        &'a str,
        &'a [Plate],
        &'a dyn Fn(usize) -> bool,
        f64,
        &'a [f32],
        [f32; 3],
    );
    let cases: [Case; 20] = [
        ("drink in glass", &reaches, &none, 3.0, &two, WHITE),
        ("drink at glass", &touches, &none, 3.0, &two, WHITE),
        ("drink over glass", &above, &none, 3.0, &two, WHITE),
        ("triangles", &reaches, &every, 3.0, &two, WHITE),
        ("triangles over glass", &above, &every, 3.0, &two, WHITE),
        ("triangles and a shape", &reaches, &first, 3.0, &two, WHITE),
        ("colors", &colored, &none, 3.0, &two, both(red, blue)),
        ("colors at each other", &colors_touch, &none, 3.0, &two, both(red, blue)),
        ("colors of triangles", &colored, &every, 3.0, &two, both(red, blue)),
        ("ice", &ice, &none, 3.0, &[1.0, WATER, ICE, WATER, 1.0], WHITE),
        ("bubble", &bubble, &none, 3.0, &[1.0, GLASS, 1.0, GLASS, 1.0], WHITE),
        (
            "bubble of triangles",
            &bubble,
            &every,
            3.0,
            &[1.0, GLASS, 1.0, GLASS, 1.0],
            WHITE,
        ),
        ("hidden drink", &hidden, &none, 3.0, &[1.0, GLASS, 1.0], WHITE),
        ("glass in glass", &same, &none, 3.0, &[1.0, GLASS, 1.0], WHITE),
        // the eye is in the drink, in the ice in it, and in the glass where the drink reaches into it
        ("eye in the drink", &reaches, &none, 0.9, &[WATER, GLASS, 1.0], WHITE),
        (
            "eye in a drink of triangles",
            &reaches,
            &every,
            0.9,
            &[WATER, GLASS, 1.0],
            WHITE,
        ),
        ("eye in the ice", &ice, &none, 0.45, &[ICE, WATER, 1.0], WHITE),
        ("eye in ice of triangles", &ice, &every, 0.45, &[ICE, WATER, 1.0], WHITE),
        ("eye in both", &reaches, &none, 0.45, &[GLASS, 1.0], WHITE),
        ("eye in both of triangles", &reaches, &every, 0.45, &[GLASS, 1.0], WHITE),
    ];
    for own_walk in [false, true] {
        let mut tracer = stage.tracer(Limits { own_walk, ..SMALL });
        for (name, plates, triangles, high, iors, color) in &cases {
            // straight down and aslant, but not so far that no light gets out
            for aslant in [0.0, 0.6_f64] {
                if own_walk && aslant == 0.0 {
                    continue; // the other walk has shown that, and this test is long
                }
                let ahead = aslant.tan() + 1e-4;
                let view = look([0.0, 0.0, *high], [0.0, ahead, high - 1.0], 1e-3);
                let many = Quality {
                    bounces: 40,
                    ..quality(256)
                };
                let subject = stack(plates, triangles);
                tracer.begin(&subject, false, &view, [12, 12], many, None).unwrap();
                let all = light(&mut tracer);
                // light that comes back up from inside meets a color more than once; that is a small part
                for k in 0..3 {
                    let mean = all.iter().map(|p| f64::from(p[k])).sum::<f64>() / all.len() as f64;
                    let is = f64::from(color[k]) * gets_through(iors, aslant);
                    assert!(
                        (mean - is).abs() < 0.006,
                        "{name}, aslant {aslant}, own walk {own_walk}: {mean} and not {is}"
                    );
                }
            }
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A shape that changes while the shutter is open is another thing for each part of the time. Here the eye is in a clear one for half of it,
/// and for the other half in the air over a colored one.
#[test]
fn what_is_gone_is_not_around_a_path() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let plates = [Plate(0.1, 1.5, GLASS, WHITE, 0), Plate(0.0, 0.3, GLASS, [0.25; 3], 0)];
    let mut subject = stack(&plates, |_| false);
    subject.moves.whiles = vec![(0, [0.0, 0.5]), (1, [0.5, 1.0])];
    let mut tracer = stage.tracer(SMALL);
    tracer.exposes(orrastra_render::Exposure::default());
    let view = look([0.0, 0.0, 0.9], [0.0, 1e-4, -0.1], 1e-3);
    tracer
        .begin(&subject, false, &view, [12, 12], quality(256), None)
        .unwrap();
    let all = light(&mut tracer);
    let mean = all.iter().map(|p| f64::from(p[0])).sum::<f64>() / all.len() as f64;
    let is = 0.5 * gets_through(&[GLASS, 1.0], 0.0) + 0.5 * 0.25 * gets_through(&[1.0, GLASS, 1.0], 0.0);
    assert!((mean - is).abs() < 0.006, "{mean} and not {is}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// Seen from outside and from in the water, and an empty one. Cycles has each face between two things as a surface of its own (render.py); here there are
/// only a glass, water that reaches into its wall, and ice.
#[test]
fn a_glass_of_water_is_as_in_cycles() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let from = |low: f64, high: f64, radius| {
        put(
            hole(radius, 0.25 * (high - low)),
            [0.0, 0.0, 0.5 * (low + high)],
            UP,
            AHEAD,
        )
    };
    let brick = |low: [f64; 3], high: [f64; 3], x| {
        let [middle, half] = [0.5, -0.5].map(|b| std::array::from_fn(|k| 0.5 * high[k] + b * low[k]));
        put(block(half), middle, UP, x)
    };
    let chalk = |base_color| {
        Material::new(Look::Principled(Principled {
            base_color,
            specular_ior_level: 0.0,
            ..Default::default()
        }))
    };
    let mut ice = clear(ICE, WHITE);
    ice.priority = 1;
    let all = [
        (brick([-20.0, -20.0, -1.0], [20.0, 20.0, 0.0], AHEAD), chalk([0.6; 3])),
        (
            brick([-0.9, 0.9, 0.0], [-0.1, 1.1, 0.9], AHEAD),
            chalk([0.8, 0.1, 0.05]),
        ),
        (brick([0.1, 0.9, 0.0], [0.9, 1.1, 0.5], AHEAD), chalk([0.05, 0.3, 0.8])),
        (
            cut(from(0.01, 1.0, 0.35), vec![from(0.11, 1.2, 0.31)]),
            clear(GLASS, WHITE),
        ),
        (from(0.06, 0.75, 0.33), clear(WATER, WHITE)),
        (
            brick(
                [-0.12, -0.2, 0.45],
                [0.12, 0.04, 0.69],
                [0.5_f64.cos(), 0.5_f64.sin(), 0.0],
            ),
            ice,
        ),
    ];
    let mut subject = Subject {
        sky: [0.5, 0.7, 1.0],
        ..Default::default()
    };
    for (i, (shape, material)) in all.into_iter().enumerate() {
        for (form, places) in Form::all_of(&shape) {
            for place in places {
                subject.things.push(Thing {
                    form: subject.forms.len() as u32,
                    place,
                    material: i as u32,
                    id: i as u32,
                    object: 0,
                });
            }
            subject.forms.push(form);
        }
        subject.materials.push(material);
    }
    let reference: Vec<f32> = include_bytes!("pictures.bin")
        .chunks_exact(2)
        .map(|h| from_half(u16::from_le_bytes([h[0], h[1]])))
        .collect();
    let views = [
        look([0.3, -2.6, 1.2], [0.0, 0.0, 0.5], 0.27),
        look([0.05, 0.22, 0.3], [-0.02, -0.1, 0.6], 1.2),
    ];
    let mut empty = subject.clone();
    empty.things.truncate(4);
    let pictures = [(&subject, views[0]), (&subject, views[1]), (&empty, views[0])];
    for (i, ((subject, view), theirs)) in pictures
        .iter()
        .zip(reference.as_chunks::<{ 48 * 48 * 3 }>().0)
        .enumerate()
    {
        let mut tracer = stage.tracer(SMALL);
        let many = Quality {
            bounces: 62,
            ..quality(16)
        };
        // rays start a part of a pixel from what they leave, and in large pixels that would be more than the glass is thick
        tracer.begin(subject, false, view, [192, 192], many, None).unwrap();
        // the light of squares of 4 by 4 of its pixels, so that grain counts for nothing
        let mut off = vec![0.0; 12 * 12 * 3];
        for (at, light) in light(&mut tracer).iter().enumerate() {
            let square = at / 192 / 16 * 12 + at % 192 / 16;
            (0..3).for_each(|k| off[3 * square + k] += light[k] / 256.0);
        }
        for (at, light) in theirs.iter().enumerate() {
            let pixel = at / 3;
            off[3 * (pixel / 48 / 4 * 12 + pixel % 48 / 4) + at % 3] -= light / 16.0;
        }
        let far = off.iter().fold(0.0, |far: f32, x| far.max(x.abs()));
        // the most is where light goes round in the glass for longer than either follows it
        assert!(far < 0.12, "picture {i}: {far}");
    }
    assert_eq!(stage.card.mistakes(), 0);
}
