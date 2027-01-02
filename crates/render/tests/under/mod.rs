// SPDX-License-Identifier: GPL-3.0-or-later
//! Light that goes under a surface, held to what goes in and out of a white thing, to a walk that is done here step by step, and to Cycles.

use super::glass::{Plate, stack};
use super::*;

const WHITE: [f32; 3] = [1.0; 3];

pub(super) fn wax(base_color: [f32; 3], subsurface_radius: [f32; 3], subsurface_scale: f32) -> Principled {
    Principled {
        base_color,
        roughness: 0.0,
        specular_ior_level: 0.0,
        subsurface_weight: 1.0,
        subsurface_radius,
        subsurface_scale,
        ..Default::default()
    }
}

pub(super) fn of(look: Principled) -> Material {
    Material::new(Look::Principled(look))
}

pub(super) fn mean(all: &[[f32; 3]]) -> [f64; 3] {
    [0, 1, 2].map(|k| all.iter().map(|p| f64::from(p[k])).sum::<f64>() / all.len() as f64)
}

pub(super) fn alone(shape: &Arc<Shape>, material: Material) -> Subject {
    let (form, own) = Form::all_of(shape).remove(0);
    Subject {
        forms: vec![form],
        things: vec![Thing {
            form: 0,
            place: within(&upright([0.0; 3], 0.01), &own[0]),
            material: 0,
            id: 0,
            object: 0,
        }],
        materials: vec![material],
        ..Default::default()
    }
}

/// Four shapes put together by chance, bent and joined, that reach into each other.
fn in_each_other() -> (Subject, View) {
    let places = [0, 1, 2, 3].map(|i| (i, upright([f64::from(i % 2) * 2.5, f64::from(i / 2) * 2.5, 0.0], 1.0)));
    (
        trials::subject(&chance(500, 4), &places, sun([0.5, -0.4, 0.8], [3.0; 3], 3.0)),
        look([3.0, -13.0, 9.0], [1.2, 1.2, 0.0], 0.35),
    )
}

/// Of white wax all light comes out again, so in a white room nobody sees it: also in thin plates, sharp corners and holes, however far
/// light goes in it. What a walk loses at an edge, or takes along to the outside, would show.
#[test]
fn white_wax_loses_no_light() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let sliver = put(
        block([60.0, 60.0, 60.0]),
        [60.0, 0.0, 42.0],
        [0.6, 0.0, 0.8],
        [0.8, 0.0, -0.6],
    );
    let shapes = [
        ("ball", trials::round(50.0)),
        ("thin plate", block([50.0, 50.0, 0.5])),
        ("with a hole", cut(block([50.0, 50.0, 30.0]), vec![hole(20.0, 40.0)])),
        ("sharp", cut(block([50.0, 50.0, 30.0]), vec![sliver])),
    ];
    let mut tracer = stage.tracer(SMALL);
    let many = Quality {
        bounces: 60,
        ..quality(32)
    };
    let near = look([0.9, -2.2, 1.1], [0.0; 3], 0.25);
    let mut check = |name: &str, view: &View, subject: &mut Subject, radius: [f32; 3], leans: f32, off: f64| {
        subject.sky = WHITE;
        subject.lamps.clear();
        let white = of(Principled {
            subsurface_anisotropy: leans,
            ..wax(WHITE, radius, 0.01)
        });
        if name == "in each other" {
            subject.materials.fill(white);
        } else {
            subject.materials[0] = white;
        }
        tracer.begin(subject, false, view, [48, 48], many, None).unwrap();
        let is = mean(&light(&mut tracer));
        println!("{name}, {radius:?}, {leans}: {is:?}");
        for x in is {
            assert!((x - 1.0).abs() < off, "{name}, {radius:?}, {leans}: {is:?}");
        }
    };
    for (k, (name, shape)) in shapes.iter().enumerate() {
        let (radius, leans) = [([0.3, 1.0, 3.0], 0.0), ([10.0, 30.0, 100.0], 0.7)][k % 2];
        check(
            name,
            &near,
            &mut alone(shape, Material::plain(WHITE)),
            radius,
            leans,
            0.01,
        );
    }
    let mut triangles = alone(&shapes[0].1, Material::plain(WHITE));
    triangles.forms[0] = Arc::new(block_of_triangles([50.0, 40.0, 1.0]));
    triangles.things[0].place = upright([0.0; 3], 0.01);
    check("triangles", &near, &mut triangles, [0.3, 2.0, 50.0], 0.0, 0.01);
    // where it touches something white, or reaches into it, the light goes back in
    let (mut each_other, all_of_them) = in_each_other();
    check(
        "in each other",
        &all_of_them,
        &mut each_other,
        [2.0, 10.0, 50.0],
        0.0,
        0.01,
    );
    let (floor, floors) = Form::all_of(&block([500.0, 500.0, 10.0])).remove(0);
    let above = look([0.9, -2.2, 3.1], [0.0; 3], 0.25);
    let mut stands = alone(&shapes[2].1, Material::plain(WHITE));
    stands.forms.push(floor);
    stands.things.push(Thing {
        form: 1,
        place: within(&upright([0.0, 0.0, -0.4], 0.01), &floors[0]),
        material: 1,
        ..stands.things[0]
    });
    stands.materials.push(Material::plain(WHITE));
    check("on a floor", &near, &mut stands, [1.0, 10.0, 30.0], 0.0, 0.01);
    // also under water, which reaches into the floor; some light is still in the water when its bounces are used up
    let (water, own) = Form::all_of(&block([400.0, 400.0, 100.0])).remove(0);
    stands.forms.push(water);
    stands.things[1].place = within(&upright([0.0, 0.0, -0.35], 0.01), &floors[0]);
    stands.things.push(Thing {
        form: 2,
        place: within(&upright([0.0, 0.0, 0.65], 0.01), &own[0]),
        material: 2,
        ..stands.things[0]
    });
    stands.materials.push(super::glass::clear(1.33, WHITE));
    check("under water", &above, &mut stands, [3.0, 10.0, 30.0], 0.0, 0.03);
    // but in a closed room it is only in there
    let mut room = alone(&shapes[0].1, Material::plain(WHITE));
    room.forms.push(Arc::new(block_of_triangles([5.0; 3])));
    room.things.push(Thing {
        form: 1,
        place: upright([0.0; 3], 1.0),
        material: 1,
        ..room.things[0]
    });
    room.materials.push(of(Principled {
        base_color: [0.0; 3],
        specular_ior_level: 0.0,
        emission_strength: 1.0,
        ..Default::default()
    }));
    check("in a room", &near, &mut room, [1.0, 5.0, 30.0], 0.0, 0.01);
    assert_eq!(stage.card.mistakes(), 0);
}

/// How much of the light that comes straight down into a plate comes out below, by the plainest walk there is. `thick` counts in ways that
/// light goes on the mean.
fn walks_through(thick: f64, again: f64, leans: f64) -> f64 {
    let mut seed = 7_u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 33) as f64 + 0.5) / (1_u64 << 31) as f64
    };
    let (mut through, many) = (0, 200_000);
    for _ in 0..many {
        let (mut deep, mut down) = (0.0, 1.0_f64);
        loop {
            deep -= next().ln() * down;
            if deep >= thick {
                through += 1;
            }
            if deep >= thick || deep <= 0.0 || next() > again {
                break;
            }
            let c = if leans == 0.0 {
                1.0 - 2.0 * next()
            } else {
                let a = (1.0 - leans * leans) / (1.0 - leans + 2.0 * leans * next());
                (1.0 + leans * leans - a * a) / (2.0 * leans)
            };
            let round = (std::f64::consts::TAU * next()).cos();
            down = down * c + ((1.0 - down * down) * (1.0 - c * c)).max(0.0).sqrt() * round;
        }
    }
    f64::from(through) / f64::from(many)
}

/// A plate over a sheet that glows lets through what it should, by color, whether it is a shape of ours or triangles. And light never gets
/// out into what touches it: over something black it stays dark, though the sheet glows below that.
#[test]
fn as_much_light_comes_through_as_by_the_plainest_walk() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (color, radius) = ([0.9, 0.6, 0.8_f32], [0.1, 0.05, 0.025_f32]);
    let again = |k: usize, leans: f64| {
        let c = f64::from(color[k]);
        let s = (4.09712 + 4.20863 * c - (9.59217 + 41.6808 * c + 17.7126 * c * c).sqrt()).powi(2);
        (1.0 - s) / (1.0 - leans * s)
    };
    for (triangles, leans, own_walk) in [(false, 0.0, false), (true, -0.4, false), (false, 0.6, true)] {
        let see = |plates: &[Plate], dark: bool| {
            let mut subject = stack(plates, |i| triangles && i == 0);
            subject.materials[0] = of(Principled {
                subsurface_anisotropy: leans,
                ..wax(color, radius, 1.0)
            });
            if dark {
                subject.materials[1] = of(Principled {
                    base_color: [0.0; 3],
                    specular_ior_level: 0.0,
                    ..Default::default()
                });
            }
            let view = look([0.0, 0.0, 3.0], [0.0, 1e-4, 2.0], 1e-3);
            let mut tracer = stage.tracer(Limits { own_walk, ..SMALL });
            tracer
                .begin(&subject, false, &view, [32, 32], quality(64), None)
                .unwrap();
            mean(&light(&mut tracer))
        };
        // close to the sheet, or some of the light would go past it
        let plate = Plate(-1.88, -1.68, 1.5, WHITE, 0);
        let is = see(&[plate], false);
        for k in 0..3 {
            let wants = walks_through(0.2 / f64::from(radius[k]), again(k, leans.into()), leans.into());
            println!("{triangles} {leans} {k}: {} {wants}", is[k]);
            assert!(
                (is[k] - wants).abs() < 0.008,
                "{triangles} {leans}, color {k}: {} and not {wants}",
                is[k]
            );
        }
        {
            let below = if own_walk { 0.05 } else { 0.0 };
            let dark = see(&[plate, Plate(-1.89, -1.88 + below, 1.5, WHITE, 0)], true);
            assert!(
                dark.iter().all(|x| *x < 1e-4),
                "{triangles} {leans}, touching at {below}: {dark:?}"
            );
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}

/// Parts of one thing that are made of the same are one body: as much light comes through them as through one that was never parted, whether
/// they only touch or reach into each other.
#[test]
fn light_goes_from_one_part_into_the_next() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let mut see = |plates: &[Plate], triangles: bool, one_thing: bool| {
        let mut subject = stack(plates, |_| triangles);
        subject.materials[0] = of(wax([0.9, 0.6, 0.8], [0.1, 0.05, 0.1], 1.0));
        for (i, thing) in subject.things.iter_mut().enumerate().take(plates.len()) {
            thing.material = 0;
            thing.object = if one_thing { 0 } else { i as u32 };
        }
        subject.objects = vec![Default::default(); subject.things.len()];
        let view = look([0.0, 0.0, 3.0], [0.0, 1e-4, 2.0], 1e-3);
        tracer
            .begin(&subject, false, &view, [32, 32], quality(64), None)
            .unwrap();
        mean(&light(&mut tracer))
    };
    let plate = |from: f64, to: f64| Plate(from, to, 1.5, WHITE, 0);
    let whole = see(&[plate(-1.88, -1.68)], false, true);
    let parted = [plate(-1.88, -1.8), plate(-1.8, -1.68)];
    let crossed = [plate(-1.88, -1.76), plate(-1.82, -1.68)];
    for (name, plates, triangles) in [
        ("touching", &parted, false),
        ("in each other", &crossed, false),
        ("triangles", &crossed, true),
    ] {
        let is = see(plates, triangles, true);
        println!("{name}: {is:?}, in one piece {whole:?}");
        assert!(
            (0..3).all(|k| (is[k] - whole[k]).abs() < 0.01),
            "{name}: {is:?}, not {whole:?}"
        );
    }
    // things of their own keep their light
    let apart = see(&crossed, false, false);
    assert!(apart[0] < 0.2 * whole[0], "{apart:?} beside {whole:?}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// A block of wax and a leaf on a floor, the sun low behind them: the same as in `render.py`.
fn wax_and_leaf() -> (Subject, View) {
    let chalk = Principled {
        base_color: [0.5; 3],
        specular_ior_level: 0.0,
        ..Default::default()
    };
    let block_of_wax = Principled {
        base_color: [0.9, 0.7, 0.4],
        roughness: 0.4,
        subsurface_weight: 1.0,
        subsurface_radius: [1.0, 0.4, 0.15],
        subsurface_scale: 0.25,
        ..Default::default()
    };
    let leaf = Principled {
        base_color: [0.3, 0.7, 0.2],
        roughness: 0.3,
        subsurface_weight: 0.8,
        subsurface_radius: [0.6, 1.0, 0.3],
        subsurface_scale: 0.05,
        subsurface_anisotropy: 0.6,
        ..Default::default()
    };
    let mut subject = Subject {
        lamps: vec![sun([-0.3, 1.0, 0.6], [3.0; 3], 10.0)],
        sky: [0.2, 0.25, 0.3],
        ..Default::default()
    };
    let turned = |by: f64| [by.cos(), by.sin(), 0.0];
    for (i, (half, at, by, look)) in [
        ([20.0, 20.0, 0.5], [0.0, 0.0, -0.5], 0.0, chalk),
        ([0.4, 0.4, 0.4], [-0.45, 0.0, 0.42], 0.5, block_of_wax),
        ([0.35, 0.03, 0.5], [0.55, 0.0, 0.52], -0.3, leaf),
    ]
    .into_iter()
    .enumerate()
    {
        let (form, own) = Form::all_of(&put(block(half), at, [0.0, 0.0, 1.0], turned(by))).remove(0);
        subject.forms.push(form);
        subject.things.push(Thing {
            form: i as u32,
            place: own[0],
            material: i as u32,
            id: i as u32,
            object: 0,
        });
        subject.materials.push(of(look));
    }
    (subject, look([0.3, -4.0, 1.4], [0.0, 0.0, 0.45], 0.25))
}

#[test]
fn wax_is_as_in_cycles() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let theirs: Vec<f32> = include_bytes!("pictures.bin")
        .chunks_exact(2)
        .map(|h| from_half(u16::from_le_bytes([h[0], h[1]])))
        .collect();
    let scene = wax_and_leaf();
    let mut tracer = stage.began(SMALL, &scene, [192, 192], 16);
    let mut off: Vec<f32> = theirs.iter().map(|x| -x).collect();
    for (at, light) in light(&mut tracer).iter().enumerate() {
        let square = at / 192 / 16 * 12 + at % 192 / 16;
        (0..3).for_each(|k| off[3 * square + k] += light[k] / 256.0);
    }
    let (worst, far) = off.iter().enumerate().fold(
        (0, 0.0),
        |far: (usize, f32), (i, x)| if x.abs() > far.1.abs() { (i, *x) } else { far },
    );
    println!("{far} at {worst}, where theirs is {}", theirs[worst]);
    assert!(far.abs() < 0.035, "{far} at {worst}, where theirs is {}", theirs[worst]);
    assert_eq!(stage.card.mistakes(), 0);
}

/// A walk that has to wait on its way goes on as if it had not, so the picture stays the same to the bit: in shapes of ours, also of many
/// pieces, and in triangles.
#[test]
fn the_same_light_however_its_way_is_cut() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut all = [in_each_other(), wax_and_leaf()];
    for (k, m) in all[0].0.materials.iter_mut().enumerate() {
        *m = of(wax([0.9, 0.95, 0.5], [1.0, 0.3, 0.1], [0.5, 0.05][k % 2]));
    }
    let triangles = &mut all[1].0;
    triangles.forms[2] = Arc::new(block_of_triangles([0.35, 0.03, 0.5]));
    for (scene, own_walk) in all.iter().zip([true, false]) {
        let whole = Limits { own_walk, ..SMALL };
        let first = sums(&mut stage.began(whole, scene, [32, 24], 4));
        for (paths, fixed) in [(1 << 14, [150, 40]), (256, [6000, 6000])] {
            let limits = Limits {
                paths,
                fixed: Some(fixed),
                ..whole
            };
            let other = sums(&mut stage.began(limits, scene, [32, 24], 4));
            assert!(other == first, "another picture with {limits:?}");
        }
    }
    assert_eq!(stage.card.mistakes(), 0);
}
