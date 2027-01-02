// SPDX-License-Identifier: GPL-3.0-or-later
//! What lamps do to a floor, held to the same worked out step by step from what a lamp is said to be.

use std::f64::consts::PI;

use super::*;

type V = [f64; 3];

const COLOR: f32 = 0.5;
/// How high the floor is.
const FLOOR: f64 = 0.5;

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: V, b: V) -> V {
    let k = |i: usize, j: usize| a[i] * b[j] - a[j] * b[i];
    [k(1, 2), k(2, 0), k(0, 1)]
}

pub(super) fn unit(v: V) -> V {
    v.map(|x| x / dot(v, v).sqrt())
}

fn floor(lamps: Vec<Lamp>) -> Subject {
    let (floor, own) = Form::all_of(&block([500.0, 500.0, 5.0])).remove(0);
    Subject {
        forms: vec![floor],
        things: vec![Thing {
            form: 0,
            place: within(&upright([0.0; 3], 0.1), &own[0]),
            material: 0,
            id: 0,
            object: 0,
        }],
        materials: vec![Material::plain([COLOR; 3])],
        lamps,
        sky: [0.0; 3],
        ..Default::default()
    }
}

/// What falls on a place that faces up, for each watt: the sum over `fine` times `fine` pieces of the lamp.
fn falls(kind: &LampKind, at: V, fine: u32) -> f64 {
    let step = |i: u32| (f64::from(i) + 0.5) / f64::from(fine);
    let pieces = (0..fine * fine).map(|i| (step(i % fine), step(i / fine)));
    // a ball, by the ways to it from the place
    let ball = |middle: V, radius: f64, soft: &dyn Fn(V) -> f64| {
        let to: V = std::array::from_fn(|k| middle[k] - at[k]);
        let far2 = dot(to, to);
        let less = if far2 > radius * radius {
            let s2 = radius * radius / far2;
            s2 / (1.0 + (1.0 - s2).sqrt())
        } else {
            2.0
        };
        let z = unit(to);
        let x = unit(cross(
            z,
            if z[2].abs() < 0.9 {
                [0.0, 0.0, 1.0]
            } else {
                [1.0, 0.0, 0.0]
            },
        ));
        let y = cross(z, x);
        let each = 2.0 * PI * less / f64::from(fine * fine);
        let one = |(a, b): (f64, f64)| {
            let up = a * less;
            let (r, turn) = ((up * (2.0 - up)).sqrt(), 2.0 * PI * b);
            let way: V = std::array::from_fn(|k| x[k] * r * turn.cos() + y[k] * r * turn.sin() + z[k] * (1.0 - up));
            way[2].max(0.0) * soft(way.map(|x| -x)) * each
        };
        pieces.clone().map(one).sum::<f64>() / (4.0 * PI * PI * radius * radius)
    };
    match *kind {
        LampKind::Sky { .. } => unreachable!("skies have a test of their own"),
        LampKind::Sun { to, .. } => unit(to)[2].max(0.0),
        LampKind::Point { at: middle, radius } => ball(middle, radius.max(1e-3), &|_| 1.0),
        LampKind::Spot {
            at: middle,
            radius,
            way,
            wide,
            blend,
        } => {
            let edge = (wide / 2.0).to_radians().cos();
            let soft = |out: V| {
                let t = ((dot(out, unit(way)) - edge) / ((1.0 - edge) * blend.max(1e-4))).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            ball(middle, radius.max(1e-3), &soft)
        }
        LampKind::Area {
            at: middle,
            axes,
            size,
            round,
            spread,
        } => {
            let way = unit(cross(axes[1], axes[0]));
            let half = (spread / 2.0).to_radians();
            let one = |(a, b): (f64, f64)| {
                let (a, b) = if round {
                    let (r, turn) = (a.sqrt() / 2.0, 2.0 * PI * b);
                    (r * turn.cos(), r * turn.sin())
                } else {
                    (a - 0.5, b - 0.5)
                };
                let out: V = std::array::from_fn(|k| {
                    at[k] - middle[k] - a * size[0] * unit(axes[0])[k] - b * size[1] * axes[1][k]
                });
                let far2 = dot(out, out);
                let ahead = dot(out, way) / far2.sqrt();
                if ahead <= 0.0 || out[2] >= 0.0 {
                    return 0.0;
                }
                let slant = (1.0 - ahead * ahead).max(0.0).sqrt() / ahead;
                let bright = (half.tan() - slant).max(0.0) / (half.tan() - half);
                bright * ahead * -out[2] / far2.sqrt() / far2
            };
            pieces.map(one).sum::<f64>() / f64::from(fine * fine) / PI
        }
    }
}

/// What each pixel has to be, row by row. The places are those in the middle of a pixel.
fn wants(lamps: &[Lamp], view: &View, size: [u32; 2], fine: u32) -> Vec<[f64; 3]> {
    let pixel = |i: u32| {
        let place = [f64::from(i % size[0]) + 0.5, f64::from(i / size[0]) + 0.5];
        let ray = view.ray(size, place).unwrap();
        let far = (FLOOR - ray.from[2]) / ray.way[2];
        let at = std::array::from_fn(|k| ray.from[k] + ray.way[k] * far);
        lamps.iter().fold([0.0; 3], |sum, lamp| {
            let all = falls(&lamp.kind, at, fine) * f64::from(COLOR) / PI;
            std::array::from_fn(|c| sum[c] + all * f64::from(lamp.light[c]))
        })
    };
    (0..size[0] * size[1]).map(pixel).collect()
}

/// How far all of its light is off, and how far one pixel is on average: both as parts of the light.
fn off(got: &[[f32; 3]], wants: &[[f64; 3]]) -> [f64; 2] {
    let all = wants.as_flattened().iter().sum::<f64>();
    let pairs = got.as_flattened().iter().zip(wants.as_flattened());
    let off = pairs.map(|(g, w)| f64::from(*g) - w);
    let (sum, each) = off.fold((0.0, 0.0), |(sum, each), x| (sum + x, each + x.abs()));
    [sum.abs() / all, each / all]
}

fn down() -> View {
    look([0.0, 0.0, 5.0], [0.0, 0.1, 0.0], 0.2)
}

#[test]
fn every_kind_of_lamp_is_as_bright_as_its_watts_say() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let point = |at, radius| LampKind::Point { at, radius };
    let spot = |radius, wide, blend| LampKind::Spot {
        at: [1.0, 0.3, 2.5],
        radius,
        way: [-0.4, 0.0, -1.0],
        wide,
        blend,
    };
    let area = |at, wide: f64, high: f64, round, spread| LampKind::Area {
        at,
        axes: [[1.0, 0.0, 0.1], [0.0, 1.0, 0.0]],
        size: [wide, high],
        round,
        spread,
    };
    let lamps = [
        ("a point without size", point([0.5, 0.2, 2.0], 0.0)),
        ("a small ball", point([0.5, 0.2, 2.0], 0.1)),
        ("a ball that touches the floor", point([0.0, 0.0, 0.9], 0.4)),
        ("a ball half in the floor", point([0.2, 0.0, FLOOR], 0.5)),
        ("a ball around everything", point([0.0, 1.0, 0.0], 30.0)),
        ("a spot", spot(0.05, 40.0, 0.3)),
        ("a wide spot with a hard edge", spot(0.0, 170.0, 0.0)),
        ("a big spot", spot(0.6, 60.0, 1.0)),
        ("a sheet", area([0.3, 0.0, 2.0], 0.8, 0.3, false, 180.0)),
        ("a sheet far away", area([0.3, 0.0, 20.0], 0.8, 0.3, false, 180.0)),
        (
            "a sheet right over the floor",
            area([0.0, 0.0, 0.7], 1.5, 1.0, false, 180.0),
        ),
        ("a disk", area([0.3, 0.0, 2.0], 0.8, 0.3, true, 180.0)),
        ("a disk far away", area([0.3, 0.0, 20.0], 0.8, 0.8, true, 180.0)),
        (
            "a disk right over the floor",
            area([0.0, 0.0, 0.7], 1.5, 1.5, true, 180.0),
        ),
        (
            "a sheet that spreads little",
            area([0.3, 0.0, 2.0], 1.5, 1.0, false, 30.0),
        ),
        ("a beam", area([0.05, 0.0, 2.0], 1.0, 0.7, false, 8.0)),
        (
            "a disk that spreads little",
            area([0.3, 0.0, 2.0], 1.2, 1.2, true, 60.0),
        ),
        ("a sheet without size", area([0.3, 0.0, 2.0], 0.0, 0.0, false, 180.0)),
        ("a line", area([0.3, 0.0, 2.0], 1.0, 0.0, false, 180.0)),
    ];
    let (view, size) = (down(), [16, 16]);
    let mut wrong = vec![];
    for (name, kind) in lamps {
        let mut lamp = Lamp::new([30.0, 20.0, 10.0], kind);
        lamp.seen = false; // some stand between the camera and the floor
        // narrow ones have edges, which only many pieces see
        let wants = wants(&[lamp], &view, size, 150);
        tracer
            .begin(&floor(vec![lamp]), false, &view, size, quality(256), None)
            .unwrap();
        let [all, each] = off(&light(&mut tracer), &wants);
        println!("{name}: {all:.4} {each:.4}");
        if all > 0.01 || each > 0.08 {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// A path finds lamps in two ways, and both have to come to the same: on shiny floors as rough as these it does both for each lamp, and is
/// held here to asking alone. In a mirror a lamp is as bright as to the camera itself, and that is its watts over its surface.
#[test]
fn a_lamp_is_as_bright_in_what_shines_as_it_is() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let metal = |roughness: f32| {
        let principled = Principled {
            base_color: [0.9, 0.7, 0.5],
            metallic: 1.0,
            roughness,
            ..Default::default()
        };
        Material::new(Look::Principled(principled))
    };
    let (view, size) = (look([0.0, -3.0, 2.5], [0.0, -0.1, FLOOR], 0.12), [20, 20]);
    let mut shown = |lamps: &[Lamp], material: &Material, samples| {
        let mut subject = floor(lamps.to_vec());
        subject.materials = vec![material.clone()];
        tracer
            .begin(&subject, false, &view, size, quality(samples), None)
            .unwrap();
        let light = light(&mut tracer);
        light.as_flattened().iter().map(|x| f64::from(*x)).sum::<f64>() / f64::from(size[0] * size[1]) / 3.0
    };
    let area = |round, spread| LampKind::Area {
        at: [0.0, 1.5, 1.6],
        axes: [[-1.0, 0.0, 0.0], [0.0, -0.6, 0.8]],
        size: [1.2, 0.8],
        round,
        spread,
    };
    let kinds = [
        (
            "ball",
            LampKind::Point {
                at: [0.0, 1.0, 1.5],
                radius: 0.3,
            },
        ),
        (
            "spot",
            LampKind::Spot {
                at: [0.0, 1.0, 1.5],
                radius: 0.2,
                way: [0.0, -0.6, -1.0],
                wide: 90.0,
                blend: 0.5,
            },
        ),
        ("sheet", area(false, 180.0)),
        ("disk of a narrow beam", area(true, 70.0)),
        (
            "sun",
            LampKind::Sun {
                to: [0.0, 0.8, 0.6],
                wide: 20.0,
            },
        ),
    ];
    let mut wrong = vec![];
    for (name, kind) in kinds {
        let strong = if name == "sun" { 3.0 } else { 60.0 };
        let mut lamp = Lamp::new([strong; 3], kind);
        lamp.seen = false;
        // so little else that it counts for nothing, but enough to be asked alone
        let asked = Lamp {
            shares: [1.0, 1.0, 1.001],
            ..lamp
        };
        for roughness in [0.2, 0.5] {
            let [both, one] = [lamp, asked].map(|l| shown(&[l], &metal(roughness), 256));
            println!("{name} {roughness}: {both:.4} {one:.4}");
            // a path starts some millimeters above this floor, and is nearer to the lamp by that
            if (both / one - 1.0).abs() > 0.02 {
                wrong.push(format!("{name} {roughness}: {both} {one}"));
            }
        }
        // what a mirror shows follows from the same ways without the mirror: the lamp under the floor
        let mirror = metal(0.0);
        let there = shown(&[lamp], &mirror, 256);
        let half = Lamp {
            shares: [1.0, 0.5, 1.0],
            ..lamp
        };
        let [dim, none] = [
            half,
            Lamp {
                shares: [1.0, 0.0, 1.0],
                ..lamp
            },
        ]
        .map(|l| shown(&[l], &mirror, 256));
        println!("{name} in a mirror: {there:.4}, {dim:.4}, {none}");
        if !(there > 0.1 && (dim / there - 0.5).abs() < 0.01 && none == 0.0) {
            wrong.push(format!("{name} in a mirror: {there} {dim} {none}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// Thousands of lamps of all kinds, near and far, strong and dim, and suns before each other: together they give what each gives alone.
#[test]
fn no_lamp_is_forgotten() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let mut lamps = trials::lamps(1500, [-12.0, -12.0, FLOOR + 0.4], [12.0, 12.0, FLOOR + 2.4]);
    lamps.extend([
        sun([0.3, 0.1, 0.8], [0.3; 3], 50.0),
        sun([0.4, 0.1, 0.8], [0.2; 3], 10.0),
        sun([0.0, 0.0, -1.0], [9.0; 3], 0.5),
    ]);
    lamps.iter_mut().for_each(|lamp| lamp.seen = false);
    let (sound, at) = (lamps.clone(), [0.0, 0.0, 2.0]);
    // and what is no lamp changes nothing
    lamps.extend(
        [
            ([0.0; 3], at, 0.1),
            ([-3.0, f32::NAN, 0.0], at, 0.1),
            ([9.0; 3], [f64::NAN; 3], 0.1),
            ([9.0; 3], at, f64::INFINITY),
            ([9.0; 3], [0.0, 0.0, 1e20], 0.1),
        ]
        .map(|(light, at, radius)| Lamp::new(light, LampKind::Point { at, radius })),
    );
    let (view, size) = (down(), [12, 12]);
    let wants = wants(&sound, &view, size, 10);
    tracer
        .begin(&floor(lamps), false, &view, size, quality(1024), None)
        .unwrap();
    let [all, each] = off(&light(&mut tracer), &wants);
    println!("{all:.4} {each:.4}");
    assert!(all < 0.005 && each < 0.03, "{all} {each}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// The camera sees a lamp as bright as its watts make its surface, or not at all; and one without shadow lights what is behind a wall.
#[test]
fn a_lamp_is_seen_and_throws_shadows_if_it_is_told_to() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let (view, size) = (down(), [16, 16]);
    let mut shown = |lamp: Lamp, view: &View, wall: bool| {
        let mut subject = floor(vec![lamp]);
        if wall {
            subject.materials.push(Material::plain([0.0; 3]));
            subject.things.push(Thing {
                place: within(&upright([0.0, 0.0, 2.0], 1.0), &subject.things[0].place),
                material: 1,
                ..subject.things[0]
            });
        }
        tracer.begin(&subject, false, view, size, quality(64), None).unwrap();
        light(&mut tracer)
    };
    // it covers the picture and shines up at the camera; the floor is dark
    let up = LampKind::Area {
        at: [0.0, 0.0, 2.0],
        axes: [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
        size: [4.0, 5.0],
        round: false,
        spread: 180.0,
    };
    let seen = Lamp::new([100.0; 3], up);
    let bright = (100.0 / PI / 20.0) as f32;
    for pixel in shown(seen, &view, false) {
        assert!((pixel[0] / bright - 1.0).abs() < 1e-3, "{pixel:?} {bright}");
    }
    assert!(
        shown(Lamp { seen: false, ..seen }, &view, false)
            .as_flattened()
            .iter()
            .all(|x| *x == 0.0)
    );

    let over = Lamp::new(
        [100.0; 3],
        LampKind::Point {
            at: [0.0, 0.0, 3.0],
            radius: 0.1,
        },
    );
    let below = look([0.0, 0.0, 1.2], [0.0, 0.1, 0.0], 0.2);
    let mut mean = |lamp, wall| shown(lamp, &below, wall).as_flattened().iter().sum::<f32>();
    assert_eq!(mean(over, true), 0.0);
    let through = mean(Lamp { shadow: false, ..over }, true) / mean(over, false);
    assert!((through - 1.0).abs() < 1e-3, "{through}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// Brighter to one side and up, with a sun of a few dots in it.
fn sky(fine: bool) -> Arc<LightPicture> {
    let [wide, high] = [256, 128];
    let dot = |i: usize, j: usize| {
        let sun = (200..203).contains(&i) && (if fine { 108..111 } else { 92..95 }).contains(&j);
        let [x, y] = [i as f32 / wide as f32, j as f32 / high as f32];
        match sun {
            true => [5000.0, 4000.0, 3000.0, 1.0],
            false => [x, 0.5 * y, 1.0 - 0.5 * x, 1.0],
        }
    };
    let dots = (0..wide * high).map(|i| dot(i % wide, i / wide)).collect();
    Arc::new(LightPicture::new(&Picture::new(wide, Dots::Reals(dots)), fine, 1.0))
}

/// A sky picture with a small sun in it lights a floor as its dots add up to, is seen where its dots are, however it is turned, and a path
/// that comes to it by itself finds the same as one that asks for it.
#[test]
fn a_sky_shines_as_its_picture_says() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    // turned about a slant
    let x = unit([0.8, 0.5, 0.2]);
    let z = unit(cross(x, [0.1, 1.0, -0.4]));
    let axes = [x, cross(z, x), z];
    let mut wrong = vec![];
    for fine in [false, true] {
        let picture = sky(fine);
        let lamp = Lamp::new([2.0, 1.0, 0.5], LampKind::Sky { picture: 0, axes });
        let from = |way: V| {
            let light = picture.at(axes.map(|axis| dot(axis, way)));
            [0, 1, 2].map(|k| f64::from(light[k] * lamp.light[k]))
        };
        let (many, mut falls) = (1500, [0.0; 3]);
        for i in 0..4 * many * many {
            let up = (f64::from(i / (4 * many)) + 0.5) / f64::from(many);
            let round = (f64::from(i % (4 * many)) + 0.5) / f64::from(4 * many) * 2.0 * PI;
            let level = (1.0 - up * up).sqrt();
            let light = from([level * round.cos(), level * round.sin(), up]);
            (0..3).for_each(|k| falls[k] += light[k] * up * 2.0 * PI / f64::from(4 * many * many));
        }
        let (view, size) = (down(), [16, 16]);
        let mut shown = |lamps: &[Lamp], material: Option<Material>, view: &View, samples| {
            let mut subject = floor(lamps.to_vec());
            subject.light_pictures = vec![picture.clone()];
            match material {
                Some(material) => subject.materials = vec![material],
                None => subject.things.clear(),
            }
            let quality = quality(samples);
            tracer.begin(&subject, false, view, size, quality, None).unwrap();
            light(&mut tracer)
        };
        let mean = |light: &[[f32; 3]]| -> V {
            let sum = |k: usize| light.iter().map(|p| f64::from(p[k])).sum::<f64>();
            [0, 1, 2].map(|k| sum(k) / light.len() as f64)
        };
        let mut same = |name: &str, got: V, wants: V, near: f64| {
            println!("{name}, {fine}: {got:.4?} {wants:.4?}");
            if (0..3).any(|k| (got[k] - wants[k]).abs() > near * wants[k] + 1e-6) {
                wrong.push(format!("{name}, {fine}: {got:?} {wants:?}"));
            }
        };
        let paper = Material::plain([COLOR; 3]);
        let lit = mean(&shown(&[lamp], Some(paper.clone()), &view, 64));
        same("floor", lit, falls.map(|x| x * f64::from(COLOR) / PI), 0.01);

        // what the camera sees of it, past the sun and right at it
        for to in [[1.0, 0.2, 0.3], [-0.2, -1.0, -0.6]] {
            let view = look([0.0; 3], to, 0.1);
            let got = shown(&[lamp], None, &view, 64);
            let wants: Vec<[f32; 3]> = (0..256u32)
                .map(|i| {
                    let middle = [f64::from(i % 16) + 0.5, f64::from(i / 16) + 0.5];
                    from(view.ray(size, middle).unwrap().way).map(|x| x as f32)
                })
                .collect();
            same("seen", mean(&got), mean(&wants), 0.01);
        }

        // on metal as rough as this a path comes to it both ways
        let metal = |roughness| {
            Material::new(Look::Principled(Principled {
                base_color: [0.9; 3],
                metallic: 1.0,
                roughness,
                ..Default::default()
            }))
        };
        let slant = look([0.0, -3.0, 2.5], [0.0, -0.1, FLOOR], 0.12);
        let asked = Lamp {
            shares: [1.0, 1.0, 1.001],
            ..lamp
        };
        for roughness in [0.3, 0.5] {
            // asked alone it needs many more to get there
            let [both, one] = [(lamp, 256), (asked, 4096)]
                .map(|(l, samples)| mean(&shown(&[l], Some(metal(roughness)), &slant, samples)));
            same("metal", both, one, 0.02);
        }

        // one to light by and another one behind it all
        let hidden = Lamp { seen: false, ..lamp };
        let behind = Lamp {
            shares: [0.0; 3],
            light: [3.0; 3],
            ..lamp
        };
        let both = [hidden, behind];
        let other = mean(&shown(&both, Some(paper), &view, 64));
        same("floor before another sky", other, lit, 0.01);
        let way = look([0.0; 3], [1.0, 0.2, 0.3], 0.1);
        let alone = Lamp {
            light: [3.0; 3],
            ..lamp
        };
        let wants = mean(&shown(&[alone], None, &way, 16));
        same("the other sky", mean(&shown(&both, None, &way, 16)), wants, 1e-3);
        let none = shown(&[hidden], None, &way, 4);
        assert!(none.iter().all(|p| *p == [0.0; 3]));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// What of a lamp's light gets from a place on it to one on the floor, worked out as pieces of card that stand in space.
fn passes(front: &Front, half: [f64; 2], pictures: &[Arc<LightPicture>], from: V, to: V) -> V {
    let add = |a: V, b: V, by: f64| -> V { std::array::from_fn(|k| a[k] + b[k] * by) };
    let (way, [x, y, z]) = (add(to, from, -1.0), front.axes);
    let bulb = add(to, front.at, -1.0);
    let mut light = front.profile.map_or([1.0; 3], |p| {
        let way = unit([x, y, z].map(|axis| dot(axis, bulb)));
        pictures[p as usize].at(way).map(f64::from)
    });
    if let Some(slide) = front.slide {
        let middle = add(
            add(add(front.at, z, -slide.before), x, slide.middle[0]),
            y,
            slide.middle[1],
        );
        let (sin, cos) = slide.turn.to_radians().sin_cos();
        let (right, up) = (add(x.map(|a| a * cos), y, sin), add(x.map(|a| a * -sin), y, cos));
        let meets = add(from, way, dot(add(middle, from, -1.0), z) / dot(way, z));
        let off = add(meets, middle, -1.0);
        let [mut u, mut v] = [
            dot(off, right) / slide.size[0] + 0.5,
            dot(off, up) / slide.size[1] + 0.5,
        ];
        let inside = (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v);
        (u, v) = (u.rem_euclid(1.0), v.rem_euclid(1.0));
        // the picture of the test has hard edges, and dots so small that what is mixed between them is nothing
        let bright = [
            ((v * 3.0) as usize).is_multiple_of(2),
            u > 0.5,
            ((v * 3.0) as usize).is_multiple_of(2),
        ];
        for (light, bright) in light.iter_mut().zip(bright) {
            let of = f64::from(u8::from(bright != slide.inverted && (inside || slide.repeats)));
            *light *= 1.0 + (of - 1.0) * slide.strength;
        }
    }
    for (i, side) in [(0, -1.0), (0, 1.0), (1, -1.0), (1, 1.0)].into_iter().enumerate() {
        let (Some(doors), (k, side)) = (front.doors, side) else {
            continue;
        };
        let (across, along) = ([x, y][k], [x, y][1 - k]);
        let (sin, cos) = doors.open[i].to_radians().sin_cos();
        let hinge = add(front.at, across, side * half[k]);
        let out = add(across.map(|a| a * side * sin), z, -cos);
        let faces = cross(out, along);
        let t = dot(add(hinge, from, -1.0), faces) / dot(way, faces);
        let on = add(add(from, way, t), hinge, -1.0);
        let is_there = (0.0..=doors.long).contains(&dot(on, out)) && dot(on, along).abs() <= half[1 - k];
        if (0.0..1.0).contains(&t) && is_there {
            return [0.0; 3];
        }
    }
    light
}

/// A slide, a profile and barn doors let through what they would as real things: sharp or soft by how large the lamp is. A lens makes it sharp.
#[test]
fn what_stands_in_front_of_a_lamp_shapes_its_light() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let (wide, high) = (600, 600);
    let dot_at = |i: usize| {
        let (u, v) = (i % wide * 2 / wide, i / wide * 3 / high);
        let on = |is: bool| f32::from(u8::from(is));
        [on(v != 1), on(u == 1), on(v != 1), 1.0]
    };
    let panes = Picture::new(wide, Dots::Reals((0..wide * high).map(dot_at).collect()));
    let pictures = [Arc::new(LightPicture::new(&panes, false, 1.0)), sky(false)];
    let at = [0.3, 0.1, 2.0];
    let z = unit([0.1, 0.05, 1.0]);
    let x = unit(cross([0.0, 1.0, 0.1], z));
    let axes = [x, cross(z, x), z];
    let bare = Front {
        at,
        axes,
        slide: None,
        profile: None,
        doors: None,
    };
    let slide = Slide {
        picture: 0,
        before: 0.5,
        focus: 0.0,
        size: [0.5, 0.4],
        middle: [0.05, -0.02],
        turn: 20.0,
        strength: 1.0,
        repeats: false,
        inverted: false,
    };
    let doors = Doors {
        long: 0.4,
        open: [0.0, 40.0, 70.0, -10.0],
    };
    let point = LampKind::Point { at, radius: 0.0 };
    let sheet = LampKind::Area {
        at,
        axes: [axes[0], axes[1]],
        size: [0.3, 0.2],
        round: false,
        spread: 180.0,
    };
    let sun = LampKind::Sun { to: z, wide: 0.01 };
    let slid = |slide| Front {
        slide: Some(slide),
        ..bare
    };
    let all = [
        ("a point behind a slide", point, slid(slide)),
        ("a sheet behind a slide", sheet, slid(slide)),
        // as sharp as from a point, which is as bright on the floor
        (
            "a large ball with its slide in focus",
            LampKind::Point { at, radius: 0.2 },
            slid(Slide { focus: 1.0, ..slide }),
        ),
        (
            "half of a slide that repeats, inverted",
            sheet,
            slid(Slide {
                strength: 0.6,
                repeats: true,
                inverted: true,
                size: [0.2, 0.2],
                ..slide
            }),
        ),
        (
            "a sun behind a slide",
            sun,
            slid(Slide {
                before: 0.0,
                size: [1.0, 1.0],
                ..slide
            }),
        ),
        (
            "a point with a profile",
            point,
            Front {
                profile: Some(1),
                ..bare
            },
        ),
        (
            "a sheet with doors",
            sheet,
            Front {
                doors: Some(doors),
                ..bare
            },
        ),
        (
            "all of it",
            sheet,
            Front {
                doors: Some(Doors {
                    open: [30.0; 4],
                    ..doors
                }),
                profile: Some(1),
                ..slid(slide)
            },
        ),
    ];
    let (view, size) = (down(), [16, 16]);
    let mut wrong = vec![];
    for (name, kind, front) in all {
        let lamp = Lamp {
            seen: false,
            front: Some(front),
            ..Lamp::new([30.0, 20.0, 10.0], kind)
        };
        // the mean of many places in each pixel: the edges are as sharp as they get
        let fine = if matches!(kind, LampKind::Area { .. }) { 12 } else { 1 };
        let wants: Vec<V> = (0..256u32)
            .map(|i| {
                let (many, mut sum) = (if fine == 1 { 24 } else { 5 }, [0.0; 3]);
                for j in 0..many * many {
                    let place = [
                        f64::from(i % 16) + (f64::from(j % many) + 0.5) / f64::from(many),
                        f64::from(i / 16) + (f64::from(j / many) + 0.5) / f64::from(many),
                    ];
                    let ray = view.ray(size, place).unwrap();
                    let far = (FLOOR - ray.from[2]) / ray.way[2];
                    let to: V = std::array::from_fn(|k| ray.from[k] + ray.way[k] * far);
                    for piece in 0..fine * fine {
                        let on = [piece % fine, piece / fine].map(|p| (f64::from(p) + 0.5) / f64::from(fine) - 0.5);
                        let (from, falls) = match kind {
                            LampKind::Sun { .. } => (std::array::from_fn(|k| to[k] + z[k] * 50.0), z[2]),
                            _ => {
                                let from: V =
                                    std::array::from_fn(|k| at[k] + x[k] * on[0] * 0.3 + axes[1][k] * on[1] * 0.2);
                                let from = if fine == 1 { at } else { from };
                                let way: V = std::array::from_fn(|k| from[k] - to[k]);
                                let (d2, up) = (dot(way, way), dot(way, [0.0, 0.0, 1.0]));
                                let lamp = if fine == 1 {
                                    1.0 / (4.0 * PI)
                                } else {
                                    dot(unit(way), z).max(0.0) / PI
                                };
                                (from, lamp * up / (d2 * d2.sqrt()))
                            }
                        };
                        let light = passes(&front, [0.15, 0.1], &pictures, from, to);
                        let by = falls * f64::from(COLOR) / PI / f64::from(many * many * fine * fine);
                        (0..3).for_each(|k| sum[k] += light[k] * by * f64::from(lamp.light[k]));
                    }
                }
                sum
            })
            .collect();
        let mut subject = floor(vec![lamp]);
        subject.light_pictures = pictures.to_vec();
        tracer.begin(&subject, false, &view, size, quality(1024), None).unwrap();
        let [all, each] = off(&light(&mut tracer), &wants);
        println!("{name}: {all:.4} {each:.4}");
        if all.is_nan() || all > 0.015 || each > 0.06 {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(stage.card.mistakes(), 0);
}

/// A ball that is a mirror and one of glass over a floor, by a small lamp that isn't seen itself.
pub(super) fn two_balls() -> Subject {
    let (ball, own) = Form::all_of(&trials::round(4.0)).remove(0);
    let (wall, wall_own) = Form::all_of(&block([500.0, 500.0, 5.0])).remove(0);
    let thing = |form: u32, place, material| Thing {
        form,
        place,
        material,
        id: material,
        object: 0,
    };
    let look_of = |metallic: f32, transmission_weight: f32| {
        Material::new(Look::Principled(Principled {
            base_color: [1.0; 3],
            roughness: 0.0,
            metallic,
            transmission_weight,
            ..Default::default()
        }))
    };
    let at = |p: V| within(&upright(p, 0.1), &own[0]);
    let mut subject = Subject {
        forms: vec![wall, ball],
        things: vec![
            thing(0, within(&upright([0.0; 3], 0.1), &wall_own[0]), 0),
            thing(1, at([-0.6, 0.0, 1.1]), 1),
            thing(1, at([0.6, 0.0, 1.1]), 2),
        ],
        materials: vec![Material::plain([0.8; 3]), look_of(1.0, 0.0), look_of(0.0, 1.0)],
        lamps: vec![Lamp::new(
            [100.0; 3],
            LampKind::Point {
                at: [0.0, 1.0, 2.5],
                radius: 0.03,
            },
        )],
        sky: [0.0; 3],
        ..Default::default()
    };
    subject.lamps[0].seen = false;
    subject
}

/// A small lamp by a mirror and a ball of glass puts specks on the floor. A limit takes them away with the light they bring, and blurred
/// mirrors keep that light.
#[test]
fn light_by_way_of_mirrors_makes_few_specks() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let mut subject = two_balls();
    let view = look([0.0, 0.0, 9.0], [0.0, 0.01, 0.0], 0.25);
    let size = [64, 64];
    let mut seen = |subject: &Subject, clamp_indirect, filter_glossy| {
        let quality = |seed| Quality {
            clamp_indirect,
            filter_glossy,
            seed,
            ..quality(128)
        };
        let [a, b] = [1, 2].map(|seed| {
            tracer.begin(subject, false, &view, size, quality(seed), None).unwrap();
            light(&mut tracer)
        });
        // the floor alone: the balls show the lamp itself
        let on_floor = |i: &usize| {
            let [x, y] = [i % 64, i / 64].map(|p| (p as f64 + 0.5 - 32.0) / 64.0 * 4.25);
            (x.abs() - 0.65).hypot(y) > 0.55
        };
        let both: Vec<[f64; 2]> = (0..a.len())
            .filter(on_floor)
            .map(|i| [a[i][1], b[i][1]].map(f64::from))
            .collect();
        let all = both.len() as f64;
        let mean = both.iter().map(|[a, b]| (a + b) / 2.0).sum::<f64>() / all;
        let off = both.iter().map(|[a, b]| (a - b).powi(2)).sum::<f64>() / all;
        (mean, off.sqrt() / mean)
    };
    let mut unseen = subject.clone();
    unseen.lamps[0].shares = [1.0, 0.0, 0.0];
    let (bare, calm) = seen(&unseen, 0.0, 0.0);
    let (_, wild) = seen(&subject, 0.0, 0.0);
    let (limited, much_calmer) = seen(&subject, 10.0, 0.0);
    let (kept, calmer) = seen(&subject, 10.0, 1.0);
    println!(
        "{calm:.3} bare, {wild:.3} as it is, {much_calmer:.3} limited, {calmer:.3} blurred too; light {bare:.4} {limited:.4} {kept:.4}"
    );
    assert!(wild > 20.0 * calm && much_calmer < 2.0 * calm && calmer < wild / 8.0);
    assert!((limited / bare - 1.0).abs() < 0.005, "{limited} {bare}");
    // off a lamp that is large enough to be found by chance, both ways bring the same
    subject.lamps[0].kind = LampKind::Point {
        at: [0.0, 1.0, 2.5],
        radius: 0.6,
    };
    let [(as_it_is, _), (blurred, _)] = [0.0, 1.0].map(|filter| seen(&subject, 0.0, filter));
    println!("a large lamp: {as_it_is:.4} as it is, {blurred:.4} blurred");
    assert!((blurred / as_it_is - 1.0).abs() < 0.02 && as_it_is > 1.02 * bare);
    assert_eq!(stage.card.mistakes(), 0);
}

/// The bright place under a ball of glass keeps most of its light in a new scene once there are samples enough, and a quick picture is calm.
#[test]
fn glass_gathers_light() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let mut subject = two_balls();
    subject.lamps[0].light = [150.0; 3];
    let mut bare = subject.clone();
    bare.lamps[0].shares = [1.0, 0.0, 0.0];
    let (view, size) = (look([4.0, -5.0, 2.5], [0.85, -0.45, 0.45], 0.28), [64, 48]);
    let mut seen = |subject: &Subject, clamp_indirect, filter_glossy, samples| {
        let quality = Quality {
            clamp_indirect,
            filter_glossy,
            ..quality(samples)
        };
        tracer.begin(subject, false, &view, size, quality, None).unwrap();
        let light = light(&mut tracer);
        let things: Vec<u32> = tracer.given().unwrap().iter().map(|g| g.thing).collect();
        (light, things)
    };
    let (bare, things) = seen(&bare, 0.0, 0.0, 256);
    let (new, _) = seen(&subject, 10.0, 1.0, 1024);
    let (quick, _) = seen(&subject, 10.0, 1.0, 64);
    // a picture of few samples has no speck, though that light is a part of it
    let on_floor = |i: &usize| things[*i] == 0;
    let strongest = (0..things.len())
        .filter(on_floor)
        .map(|i| quick[i][1] - bare[i][1])
        .fold(0.0, f32::max);
    println!("{strongest:.3} at most in a quick picture");
    assert!(strongest < 2.0, "{strongest}");
    let by_balls = |i: usize| match things[i] {
        0 => f64::from(new[i][1] - bare[i][1]),
        _ => 0.0,
    };
    let floor = things.iter().filter(|t| **t == 0).count();
    let all = (0..things.len()).map(by_balls).sum::<f64>() / floor as f64;
    let block = |at: usize| (0..36).map(|i| by_balls(at + i / 6 * 64 + i % 6)).sum::<f64>() / 36.0;
    let corners = (0..42).flat_map(|y| (0..58).map(move |x| y * 64 + x));
    let brightest = corners.map(block).fold(0.0, f64::max);
    println!("{all:.4} in the mean, {brightest:.3} at the brightest place");
    // as it is with neither limit nor blur, after two times 8192 samples
    let true_light = [0.0139, 0.78];
    assert!(all > 0.65 * true_light[0] && all < 1.02 * true_light[0], "{all}");
    assert!(
        brightest > 0.6 * true_light[1] && brightest < 1.05 * true_light[1],
        "{brightest}"
    );
    assert_eq!(stage.card.mistakes(), 0);
}
