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

fn cross(a: V, b: V) -> V {
    let k = |i: usize, j: usize| a[i] * b[j] - a[j] * b[i];
    [k(1, 2), k(2, 0), k(0, 1)]
}

fn unit(v: V) -> V {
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
