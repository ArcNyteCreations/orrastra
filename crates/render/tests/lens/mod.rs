// SPDX-License-Identifier: GPL-3.0-or-later
//! A lens that is sharp at one distance, held to many pictures through a pinhole at each place in its opening.

use super::moving::{apart, coarse, pictured};
use super::*;
use orrastra_render::{Exposure, Iris};

const SIZE: [u32; 2] = [64, 48];

const IRIS: Iris = Iris {
    radius: 2.0,
    tall: 1.5,
    focus: 10.0,
    lean: [0.0; 2],
    blades: 3,
    turn: 0.3,
    curved: 0.3,
};

/// Whether a place from -1 to 1 lies in the opening of [`IRIS`], before that is made slim.
fn is_open([x, y]: [f64; 2]) -> bool {
    let half = std::f64::consts::PI / f64::from(IRIS.blades);
    let angle = (y.atan2(x) - IRIS.turn + half).rem_euclid(2.0 * half) - half;
    x.hypot(y) < (1.0 - IRIS.curved) * half.cos() / angle.cos() + IRIS.curved
}

#[test]
fn a_lens_is_as_many_pinholes_added_up() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (subject, view) = trials::yard();
    let Projection::Eye { half } = view.kind else {
        panic!("not an eye")
    };
    let mut tracer = stage.tracer(SMALL);
    let mut picture = |view: &View, samples: u32, seed: u32| {
        let quality = Quality {
            seed,
            ..quality(samples)
        };
        coarse(&pictured(&mut tracer, &subject, view, Exposure::default(), quality))
    };
    // evenly spread, and no grid that would show
    let places = (1..).map(|i| [0.754_877_666, 0.569_840_291].map(|step| (f64::from(i) * step).fract() * 2.0 - 1.0));
    let high = f64::from(SIZE[1]) / f64::from(SIZE[0]);
    let all: Vec<Vec<f32>> = places
        .filter(|place| is_open(*place))
        .take(128)
        .enumerate()
        .map(|(i, [x, y])| {
            // the picture is moved back, so that what is 10 m ahead stays where it was
            let off = [x * IRIS.radius / IRIS.tall, y * IRIS.radius];
            let [right, up, _] = view.axes;
            let one = View {
                at: std::array::from_fn(|k| view.at[k] + right[k] * off[0] + up[k] * off[1]),
                shift: off.map(|o| -o / IRIS.focus * high / (2.0 * half)),
                ..view
            };
            picture(&one, 4, i as u32)
        })
        .collect();
    let wants: Vec<f32> = (0..all[0].len())
        .map(|i| all.iter().map(|one| one[i]).sum::<f32>() / all.len() as f32)
        .collect();
    let sharp = picture(&view, 128, 99);
    let got = picture(
        &View {
            iris: Some(IRIS),
            ..view
        },
        512,
        99,
    );
    let ([far, _], [mean, worst]) = (apart(&sharp, &wants), apart(&got, &wants));
    println!("{mean} in the mean and {worst} at the worst place; a sharp picture is {far} off");
    assert!(mean < 0.12 * far, "{mean} {worst} {far}");
}

/// Tiles on a plane that leans, and behind them nothing: a lens that is sharp on that plane shows them as a pinhole does, to their rims.
#[test]
fn what_lies_on_the_sharp_plane_is_sharp() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let (focus, lean) = (6.0, [0.5, -0.3]);
    let one = |v: [f64; 3]| {
        let long = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        v.map(|x| x / long)
    };
    // the camera looks along y, its right is x
    let side = one([1.0, lean[0], 0.0]);
    let out = one([lean[0], -1.0, lean[1]]);
    let up = [
        out[1] * side[2] - out[2] * side[1],
        out[2] * side[0] - out[0] * side[2],
        out[0] * side[1] - out[1] * side[0],
    ];
    let tiles: Vec<(u32, Rows)> = (0..49)
        .map(|i| {
            let [x, z] = [i % 7, i / 7].map(|k| f64::from(k) * 0.9 - 2.7);
            let at = [x, focus + lean[0] * x + lean[1] * z, z];
            (
                0,
                std::array::from_fn(|k| [side[k] * 0.001, up[k] * 0.001, out[k] * 0.001, at[k]]),
            )
        })
        .collect();
    let subject = trials::subject(&[block([450.0, 450.0, 2.0])], &tiles, trials::NOON);
    let eye = trials::look([0.0; 3], [0.0, 1.0, 0.0], 0.4);
    let flat = Projection::Flat { half: 2.4, before: 0.0 };
    let mut tracer = stage.tracer(SMALL);
    for view in [eye, View { kind: flat, ..eye }] {
        let mut picture = |lean: Option<[f64; 2]>| {
            let iris = lean.map(|lean| Iris { focus, lean, ..IRIS });
            let view = View { iris, ..view };
            pictured(&mut tracer, &subject, &view, Exposure::default(), quality(64))
        };
        let flat = |light: Vec<[f32; 3]>| light.concat();
        let sharp = flat(picture(None));
        let [[on, _], [off, _]] = [lean, [0.0; 2]].map(|lean| apart(&flat(picture(Some(lean))), &sharp));
        println!("{on} on the plane, {off} when it doesn't lean");
        assert!(on < 0.1 * off, "{:?}: {on} {off}", view.kind);
    }
}
