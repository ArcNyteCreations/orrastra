// SPDX-License-Identifier: GPL-3.0-or-later
//! Clear things that touch and reach into each other, held to how much light gets through a stack of plates, which is known, and to Cycles.

use super::*;
use orrastra_render::{Doors, Front, GlassShadow, Iris, OpenPbr};

/// A wide plate: from where to where it goes up, its IOR, its color and its priority.
#[derive(Clone, Copy)]
pub(super) struct Plate(pub f64, pub f64, pub f32, pub [f32; 3], pub i32);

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
pub(super) fn stack(plates: &[Plate], triangles: impl Fn(usize) -> bool) -> Subject {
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
    // what is clear is found in all pages alike
    for (own_walk, page) in [(false, 2), (true, SMALL.page)] {
        let mut tracer = stage.tracer(Limits {
            own_walk,
            page,
            ..SMALL
        });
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

/// So much is left of white light as its color says after its depth, and with each meter more the same part again. The old app told it by the
/// meter: what is left is e to the power of less its absorption.
#[test]
fn color_comes_with_the_way_through() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let color = [0.8, 0.4, 0.1_f32];
    let deep = |depth: f32, open: bool, scatter: f32| {
        let (weight, scatter) = (1.0, [scatter; 3]);
        Material::new(if open {
            Look::OpenPbr(OpenPbr {
                specular_roughness: 0.0,
                transmission_weight: weight,
                transmission_color: color,
                transmission_depth: depth,
                transmission_scatter: scatter,
                ..Default::default()
            })
        } else {
            Look::Principled(Principled {
                base_color: color,
                roughness: 0.0,
                transmission_weight: weight,
                transmission_depth: depth,
                transmission_scatter: scatter,
                ..Default::default()
            })
        })
    };
    // straight down through 1 m, and from half way down in it
    let plate = [Plate(0.0, 1.0, GLASS, WHITE, 0)];
    for (name, depth, open, triangles, high) in [
        ("as deep as told", 1.0, false, false, 3.0),
        ("half as deep", 2.0, false, true, 3.0),
        ("OpenPBR", 0.5, true, false, 3.0),
        ("eye inside", 1.0, false, false, 0.5),
    ] {
        let mut subject = stack(&plate, |_| triangles);
        subject.materials[0] = deep(depth, open, 0.0);
        let mut tracer = stage.tracer(SMALL);
        let view = look([0.0, 0.0, high], [0.0, 1e-4, high - 1.0], 1e-3);
        tracer
            .begin(&subject, false, &view, [12, 12], quality(256), None)
            .unwrap();
        let all = light(&mut tracer);
        let (far, one) = (if high < 1.0 { high } else { 1.0 }, 0.04_f64);
        for k in 0..3 {
            let mean = all.iter().map(|p| f64::from(p[k])).sum::<f64>() / all.len() as f64;
            let left = |far: f64| f64::from(color[k]).powf(far / f64::from(depth));
            // back and forth in the plate: each time some of it gets out, below the sheet glows and above there is nothing
            let round = 1.0 - (one * left(1.0)).powi(2);
            let is = (1.0 - one) * left(far) / round * if high < 1.0 { 1.0 } else { 1.0 - one };
            assert!((mean - is).abs() < 0.01, "{name}: {mean} and not {is}");
        }
    }
    // in a white room nothing is darker for light that only changes its way
    for leans in [0.0, 0.8, -0.5] {
        let mut subject = stack(&plate, |_| false);
        (subject.sky, subject.things, subject.forms) =
            ([1.0; 3], subject.things[..1].into(), subject.forms[..1].into());
        subject.materials[0] = Material::new(Look::Principled(Principled {
            base_color: WHITE,
            roughness: 0.0,
            transmission_weight: 1.0,
            transmission_depth: 0.3,
            transmission_scatter: [1.0, 0.5, 0.2],
            transmission_scatter_anisotropy: leans,
            ..Default::default()
        }));
        // so that light gets out at its sides too
        subject.things[0].place = upright([0.0; 3], 0.002);
        let mut tracer = stage.tracer(SMALL);
        let view = look([0.0, -3.0, 1.0], [0.0; 3], 0.2);
        let many = Quality {
            bounces: 62,
            ..quality(64)
        };
        tracer.begin(&subject, false, &view, [24, 24], many, None).unwrap();
        let all = light(&mut tracer);
        // red is scattered alone, of the others some is lost too. A little of it goes round in there for longer than it is followed
        let red = all.iter().map(|p| p[0]).sum::<f32>() / all.len() as f32;
        assert!((0.985..1.004).contains(&red), "{leans}: {red}");
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A floor under a wide pane of glass in the sun, seen from in between. Light that goes straight through brings as much as that which is bent,
/// since a plate only moves it aside, and it comes once: by the shadow ray, and not again by a path that runs into the sun.
#[test]
fn glass_throws_the_shadow_it_is_told_to() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let color = [0.9, 0.6, 0.3];
    let lit = |pane: Option<(GlassShadow, f32, f32)>, triangles: bool, own_walk: bool| {
        let mut subject = stack(&[Plate(1.0, 1.5, GLASS, color, 0)], |i| triangles && i == 0);
        subject.materials[1] = Material::plain([0.5; 3]);
        subject.lamps = vec![sun([0.3, 0.0, 1.0], [2.0; 3], 40.0)];
        match pane {
            Some((shadow, roughness, depth)) => {
                subject.materials[0] = Material::new(Look::Principled(Principled {
                    base_color: color,
                    roughness,
                    transmission_weight: 1.0,
                    transmission_depth: depth,
                    ..Default::default()
                }));
                subject.materials[0].glass_shadow = shadow;
            }
            None => drop(subject.things.remove(0)),
        }
        let mut tracer = stage.tracer(Limits { own_walk, ..SMALL });
        let view = look([0.0, 0.0, 0.0], [0.5, 0.0, -1.9], 0.05);
        // light that is bent goes round between floor and pane by more bounces
        let many = Quality {
            bounces: 14,
            ..quality(1024)
        };
        tracer.begin(&subject, false, &view, [16, 16], many, None).unwrap();
        let all = light(&mut tracer);
        [0, 1, 2].map(|k| all.iter().map(|p| f64::from(p[k])).sum::<f64>() / all.len() as f64)
    };
    let bare = lit(None, false, false)[0];
    let (caustic, straight) = (GlassShadow::Caustic, GlassShadow::Straight);
    for (name, pane, triangles, own_walk) in [
        ("bent", (caustic, 0.0, 0.0), false, false),
        ("straight", (straight, 0.0, 0.0), false, false),
        ("straight, our own walk", (straight, 0.0, 0.0), false, true),
        ("straight, triangles", (straight, 0.0, 0.0), true, false),
        ("straight and rough", (straight, 0.4, 0.0), false, false),
        ("bent, by depth", (caustic, 0.0, 0.5), false, false),
        ("straight, by depth", (straight, 0.0, 0.5), false, false),
        ("straight, by depth, our own walk", (straight, 0.0, 0.5), true, true),
    ] {
        let now = lit(Some(pane), triangles, own_walk).map(|x| x / bare);
        // of the light 0.065 is lost at the two faces, less what goes round between them and the floor. By depth each way through the glass
        // counts, which a pane half a meter thick makes longer for light that comes slanting, and by more where it isn't bent
        for (k, now) in now.into_iter().enumerate() {
            let (mut all, mut left) = (0.0, 0.0);
            for (ring, side) in (0..1600).map(|i| (i / 40, i % 40)) {
                let (off, turn) = (
                    (f64::from(ring) + 0.5) / 40.0,
                    (f64::from(side) + 0.5) / 40.0 * std::f64::consts::TAU,
                );
                let off = 1.0 - off * (1.0 - 20_f64.to_radians().cos());
                let down = off * 0.3_f64.atan().cos() - (1.0 - off * off).sqrt() * 0.3_f64.atan().sin() * turn.cos();
                let in_glass = if pane.0 == caustic {
                    (1.0 - (1.0 - down * down) / 2.25).sqrt()
                } else {
                    down
                };
                all += down;
                left += down * f64::from(color[k]).powf(if pane.2 > 0.0 { 1.0 / in_glass } else { 1.0 });
            }
            let is = 0.933 * left / all;
            assert!((now / is - 1.0).abs() < 0.015, "{name}: {now}, and not {is}");
        }
    }
    let dark = lit(Some((GlassShadow::Dark, 0.0, 0.0)), false, false)[0];
    assert!(dark < 0.002, "{dark}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// A prism of glass before a white wall that ends, seen from so near the edge that only some colors of light still come from the wall. Each
/// channel ends where light of its color does, by the law of Snell and the IOR that the Abbe number gives; and white stays white.
#[test]
fn a_prism_splits_light_into_its_colors() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let abbe = 20.0;
    // for a wavelength in micrometers
    let ior = |long: f64| {
        let by = |x: f64| 1.0 / (x * x);
        1.5 + 0.5 / abbe * (by(long) - by(0.5876)) / (by(0.4861) - by(0.6563))
    };
    // the prism has sides of 1 m and lies along y, its edge up. Where light comes to on the wall 10 m behind, by its height before the prism
    let high = 0.75_f64.sqrt();
    let least = 2.0 * (1.5 * 0.5_f64).asin() - 60_f64.to_radians();
    let eye = [-1.0 / 3.0 - 2.0 * (0.5 * least).cos(), -2.0 * (0.5 * least).sin()];
    let lands = |up: f64, long: f64| {
        let n = ior(long);
        let lean = 30_f64.to_radians(); // of each side
        let way = 0.5 * least + up;
        // the left side goes through (-1/3, 0)
        let far = (-1.0 / 3.0 - eye[0] + eye[1] * lean.tan()) / (way.cos() - way.sin() * lean.tan());
        let at = [eye[0] + far * way.cos(), eye[1] + far * way.sin()];
        let inside = ((way + lean).sin() / n).asin() - lean;
        let far = (1.0 / 3.0 - at[0] - at[1] * lean.tan()) / (inside.cos() + inside.sin() * lean.tan());
        let at = [at[0] + far * inside.cos(), at[1] + far * inside.sin()];
        let out = ((inside - lean).sin() * n).asin() + lean;
        at[1] + (10.0 - at[0]) * out.tan()
    };
    let edge = lands(0.0, 0.5876);
    let (top, below) = (high * 1000.0 * 2.0 / 3.0, high * 1000.0 / 3.0);
    let corner = |x: f64, y: f64, z: f64| ([x as f32, y as f32, z as f32], None);
    let points: Vec<_> = [-3000.0, 3000.0]
        .into_iter()
        .flat_map(|y| [corner(-500.0, y, -below), corner(500.0, y, -below), corner(0.0, y, top)])
        .collect();
    let prism = trials::plain(
        Kind::Triangles,
        &points,
        &[
            [0, 1, 2],
            [3, 5, 4],
            [0, 3, 1],
            [1, 3, 4],
            [1, 4, 2],
            [2, 4, 5],
            [2, 5, 0],
            [0, 5, 3],
        ],
    )
    .unwrap();
    // of triangles: a ray takes our own shapes for wider by a part of a pixel. And thin, so its upper side shows nothing
    let wall = block_of_triangles([0.1, 20_000.0, 10_000.0]);
    let thing = |form, place| Thing {
        form,
        place,
        material: form,
        id: form,
        object: 0,
    };
    let glass = Material::new(Look::Principled(Principled {
        base_color: WHITE,
        roughness: 0.0,
        ior: 1.5,
        transmission_weight: 1.0,
        transmission_dispersion_scale: 1.0,
        transmission_dispersion_abbe_number: abbe as f32,
        ..Default::default()
    }));
    let glows = Material::new(Look::Principled(Principled {
        base_color: [0.0; 3],
        specular_ior_level: 0.0,
        emission_strength: 1.0,
        ..Default::default()
    }));
    let subject = Subject {
        forms: vec![Arc::new(prism), Arc::new(wall)],
        things: vec![
            // the light goes level through the prism at z = 0, where it is 2/3 m wide
            thing(0, upright([0.0; 3], 0.001)),
            thing(1, upright([10.0, 0.0, edge - 10.0], 0.001)),
        ],
        materials: vec![glass, glows],
        ..Default::default()
    };
    let mut tracer = stage.tracer(SMALL);
    let half = 0.1;
    let size = [8, 64];
    let view = look([eye[0], 0.0, eye[1]], [-1.0 / 3.0, 0.0, 0.0], half);
    tracer.begin(&subject, false, &view, size, quality(1024), None).unwrap();
    let all = light(&mut tracer);
    let rows: Vec<[f32; 3]> = all
        .chunks(8)
        .map(|row| std::array::from_fn(|k| row.iter().map(|p| p[k]).sum::<f32>() / 8.0))
        .collect();
    for (k, from, to) in [(0, 0.58, 0.63), (1, 0.52, 0.56), (2, 0.44, 0.48)] {
        let all: f64 = rows.iter().map(|row| f64::from(row[k])).sum();
        let white = rows[40..60].iter().map(|row| f64::from(row[k])).sum::<f64>() / 20.0;
        assert!(
            (white - 0.885).abs() < 0.01,
            "what the two faces let through of white: {white}"
        );
        // where this channel ends, as the way that the eye looks there
        let ends = 64.0 - all / white;
        let up = (half * (1.0 - ends / 32.0)).atan();
        // less lands lower on the wall: light of shorter waves is bent more
        assert!(
            lands(up, from) < edge && edge < lands(up, to),
            "channel {k} ends at row {ends}"
        );
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// A glass ball and a block of gold over a floor. What lamps send through them by themselves is the light that paths also find when they run
/// into those lamps, only with much less grain: in mirrors and for the eye, for a lens, and for every kind of lamp.
#[test]
fn bright_patterns_are_the_light_that_paths_find() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let of = |look| Material::new(Look::Principled(look));
    let materials = vec![
        of(Principled {
            base_color: [0.6; 3],
            specular_ior_level: 0.0,
            ..Default::default()
        }),
        clear(GLASS, [0.9, 1.0, 0.9]),
        of(Principled {
            base_color: [1.0, 0.8, 0.4],
            metallic: 1.0,
            roughness: 0.0,
            ..Default::default()
        }),
    ];
    let mut subject = Subject {
        materials,
        objects: vec![Object::default(), Object::default()],
        ..Default::default()
    };
    subject.objects[1].throws = true;
    let shapes = [
        put(block([20.0, 20.0, 0.5]), [0.0, 0.0, -0.5], UP, AHEAD),
        put(trials::round(0.5), [-0.7, 0.0, 0.8], UP, AHEAD),
        put(block([0.1, 0.6, 0.5]), [1.1, 0.2, 0.5], UP, AHEAD),
        put(block([3.0, 0.1, 1.5]), [0.0, 1.5, 1.0], UP, AHEAD), // a wall that the patterns light up
    ];
    for (i, shape) in [0, 1, 2, 0].into_iter().zip(&shapes) {
        for (form, places) in Form::all_of(shape) {
            subject.things.extend(places.into_iter().map(|place| Thing {
                form: subject.forms.len() as u32,
                place,
                material: i,
                id: i,
                object: i.min(1),
            }));
            subject.forms.push(form);
        }
    }
    let at = [-1.0, -1.0, 3.0];
    let down = LampKind::Area {
        at,
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        size: [0.8, 0.5],
        round: true,
        spread: 150.0,
    };
    let small = Lamp::new([200.0; 3], LampKind::Point { at, radius: 0.05 });
    let eye = look([0.0, -4.0, 3.0], [0.1, 0.0, 0.2], 0.4);
    let lens = View {
        iris: Some(Iris {
            radius: 0.1,
            tall: 1.0,
            focus: 4.0,
            lean: [0.0, 0.1],
            blades: 0,
            turn: 0.0,
            curved: 0.0,
        }),
        ..eye
    };
    let mut limited = |lamp: Lamp, view: &View, limits, samples, seed, clamp_indirect| {
        subject.lamps = vec![lamp];
        let mut tracer = stage.tracer(limits);
        let quality = Quality {
            seed,
            clamp_indirect,
            ..quality(samples)
        };
        tracer.begin(&subject, false, view, [96, 96], quality, None).unwrap();
        light(&mut tracer)
    };
    let sends = |lamp: Lamp| Lamp { throws: true, ..lamp };
    // one of its doors keeps part of the light off the ball
    let mut doors = Lamp::new([70.0; 3], down);
    doors.front = Some(Front {
        at,
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        slide: None,
        profile: None,
        doors: Some(Doors {
            long: 0.4,
            open: [60.0, 5.0, 60.0, 60.0],
        }),
    });
    let mut lit = |lamp, view: &View, limits, samples, seed| limited(lamp, view, limits, samples, seed, 0.0);
    for (lamp, view) in [
        (Lamp::new([200.0; 3], LampKind::Point { at, radius: 0.3 }), eye),
        (doors, lens),
        (sun([-0.3, -0.3, 1.0], [3.0; 3], 10.0), eye),
    ] {
        let (found, sent) = (lit(lamp, &view, SMALL, 96, 0), lit(sends(lamp), &view, SMALL, 32, 0));
        let other = Limits {
            fixed: Some([1000, 300]),
            own_walk: true,
            page: 2,
            ..SMALL
        };
        if view.iris.is_some() {
            assert!(sent == lit(sends(lamp), &view, other, 32, 0), "the other walk");
        }
        // squares of 12 by 12 pixels, so that grain counts for little
        let squares = |all: &[[f32; 3]]| {
            let mut squares = vec![0.0; 64];
            all.iter()
                .enumerate()
                .for_each(|(at, c)| squares[at / 96 / 12 * 8 + at % 96 / 12] += c[1] / 144.0);
            squares
        };
        let (found, sent) = (squares(&found), squares(&sent));
        let mean = |all: &[f32]| all.iter().sum::<f32>() / 64.0;
        let far = found
            .iter()
            .zip(&sent)
            .fold(0.0, |far: f32, (a, b)| far.max((a - b).abs()));
        let [a, b] = [mean(&found), mean(&sent)];
        assert!(
            far < 0.25 * a && (a - b).abs() < 0.01 * a,
            "{:?}: {far} of {a}, {b}",
            lamp.kind
        );
    }
    // where the patterns are seen on the floor itself: below the ball and up to the gold
    let there = || (44..54).flat_map(|y| (18..64).map(move |x| y * 96 + x));
    // what a lamp sends is no speck, so the limit on those leaves it alone
    let [all, held] = [0.0, 0.3].map(|most| {
        let seen = limited(sends(small), &eye, SMALL, 32, 2, most);
        there().map(|at| seen[at][1]).sum::<f32>()
    });
    println!("{all} {held}");
    assert!((all - held).abs() < 0.02 * all, "{all} {held}");
    let mut lit = |lamp, view: &View, limits, samples, seed| limited(lamp, view, limits, samples, seed, 0.0);
    // a lamp so small that hardly any path runs into it: how far a quick picture is from a long one
    let long = lit(sends(small), &eye, SMALL, 64, 1);
    let mut off = |lamp| {
        let quick = lit(lamp, &eye, SMALL, 16, 2);
        let all = there().map(|at| (quick[at][1] - long[at][1]).powi(2));
        (all.sum::<f32>() / 460.0).sqrt()
    };
    let [without, with] = [off(small), off(sends(small))];
    println!("{without} {with}");
    assert!(with < 0.25 * without, "{without} {with}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// A floor under water, with an eye in the water, and a lamp over it. Light is bundled closer in water, and paths from the eye leave that out.
#[test]
fn patterns_under_water_are_as_bright_as_paths_find_them() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let floor = Material::new(Look::Principled(Principled {
        base_color: [0.6; 3],
        specular_ior_level: 0.0,
        ..Default::default()
    }));
    let places = [(0, upright([0.0, 0.0, -0.5], 1.0)), (1, upright([0.0, 0.0, 0.4], 1.0))];
    let shapes = [block([4.0, 4.0, 0.5]), block([1.5, 1.5, 0.6])];
    let mut subject = trials::subject(&shapes, &places, sun([0.2, 0.1, 1.0], [3.0; 3], 20.0));
    subject.materials = vec![floor, clear(WATER, WHITE)];
    subject.objects = vec![Object::default(); 2];
    subject.sky = [0.0; 3];
    for thing in &mut subject.things {
        thing.object = thing.id;
    }
    subject.objects[1].throws = true;
    let view = look([0.0, 0.0, 0.9], [0.0, 1e-4, 0.0], 0.4);
    let mut mean = |throws, samples| {
        subject.lamps[0].throws = throws;
        // the light of a sun starts before every page
        let mut tracer = stage.tracer(Limits { page: 1, ..SMALL });
        tracer
            .begin(&subject, false, &view, [48, 48], quality(samples), None)
            .unwrap();
        light(&mut tracer).iter().map(|c| c[1]).sum::<f32>() / 2304.0
    };
    let (found, sent) = (mean(false, 64), mean(true, 64));
    assert!((found - sent).abs() < 0.12 * found, "{found} {sent}");
}

/// A picture says when its glass is darker than it should be for want of bounces, and when a path is in more clear things than it can keep.
#[test]
fn glass_that_is_cut_short_is_told() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let mut seen = |plates: &[Plate], bounces| {
        let quality = Quality { bounces, ..quality(16) };
        let view = look([0.0, 0.0, 3.0], [0.0, 1e-4, 2.0], 1e-3);
        let subject = stack(plates, |_| false);
        tracer.begin(&subject, false, &view, [12, 12], quality, None).unwrap();
        finish(&mut tracer);
        let done = tracer.done();
        [done.cut, done.crowded].map(|many| many * 100 / done.samples)
    };
    let one = [Plate(0.0, 0.5, GLASS, WHITE, 0)];
    let [cut, crowded] = seen(&one, 1);
    assert!(cut > 90 && crowded == 0, "{cut} {crowded}");
    assert_eq!(seen(&one, 40), [0, 0]);
    let nested: [Plate; 5] =
        std::array::from_fn(|i| Plate(0.1 * i as f64, 1.0 - 0.1 * i as f64, GLASS, WHITE, i as i32));
    assert_eq!(seen(&nested[..4], 40)[1], 0);
    assert!(seen(&nested, 40)[1] > 90);
}

/// What one clear ball costs in a set of ten thousand blocks, and one that light goes into. On the graphics card of the PC:
/// `cargo test --release --workspace --test pictures how_long_glass -- --ignored --nocapture`. ORRASTRA_SMALL makes it quick, to try it.
#[test]
#[ignore = "a measurement, not a check"]
fn how_long_glass_takes() {
    let small = std::env::var_os("ORRASTRA_SMALL").is_some();
    let (size, samples) = if small { ([96, 54], 4) } else { ([3840, 2160], 64) };
    let (_, view) = trials::yard();
    let brick = cut(block([300.0, 200.0, 300.0]), vec![hole(120.0, 300.0)]);
    let mut things = vec![
        (0, upright([0.0, 0.0, -0.1], 0.02)),
        (2, upright([1.0, -4.6, 0.8], 1.0)),
    ];
    for i in 0..10_000 {
        let at = [f64::from(i % 100) * 1.1 - 60.0, f64::from(i / 100) * 1.3 - 3.0, 0.3];
        things.push((1, upright(at, 0.001)));
    }
    let noon = sun([0.5, -0.3, 0.8], [3.0; 3], 0.53);
    let shapes = [block([5000.0, 5000.0, 5.0]), brick, trials::round(0.8)];
    let mut subject = trials::subject(&shapes, &things, noon);
    let solid = subject.materials[2].clone();
    let drop = subject.things.iter().position(|thing| thing.material == 2).unwrap();
    subject.objects = vec![Object::default(); 2];
    subject.things[drop].object = 1;
    let mut tracer = Tracer::new(&card(), Limits::default()).unwrap();
    tracer.ready().unwrap();
    for (name, material, throws) in [
        ("solid", solid, false),
        ("clear", clear(GLASS, WHITE), false),
        ("clear, with a bright pattern", clear(GLASS, WHITE), true),
        (
            "wax",
            under::of(under::wax([0.9, 0.6, 0.3], [1.0, 0.3, 0.1], 0.1)),
            false,
        ),
        (
            "white marble",
            under::of(under::wax([0.95; 3], [1.0, 0.8, 0.6], 0.01)),
            false,
        ),
    ] {
        subject.materials[2] = material;
        subject.objects[1].throws = throws;
        subject.lamps[0].throws = throws;
        // once to make the programs, which is not what is measured
        for (size, samples) in [([96, 54], 4), (size, samples)] {
            tracer
                .begin(&subject, false, &view, size, quality(samples), None)
                .unwrap();
            let began = Instant::now();
            finish(&mut tracer);
            let took = began.elapsed().as_secs_f32();
            println!("{name}: {took:.2} s for {samples} samples at {size:?}");
        }
    }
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
