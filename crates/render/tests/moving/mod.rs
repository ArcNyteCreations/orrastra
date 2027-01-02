// SPDX-License-Identifier: GPL-3.0-or-later
//! What moves while the shutter is open, held to many pictures of single moments added up.

use std::sync::LazyLock;

use super::lamps::{cross, unit};
use super::*;
use orrastra_render::{Exposure, Lines, Moves, Rolling};

const SIZE: [u32; 2] = [64, 48];

/// So many pictures of single moments stand for all of the time.
const MOMENTS: u32 = 32;

/// Turned about the axis that looks at the camera, in place.
fn turned(at: [f64; 3], angle: f64, size: f64) -> Rows {
    let (sin, cos) = angle.sin_cos();
    [
        [cos * size, 0.0, sin * size, at[0]],
        [0.0, size, 0.0, at[1]],
        [-sin * size, 0.0, cos * size, at[2]],
    ]
}

fn glows(color: [f32; 3]) -> Material {
    Material::new(Look::Principled(Principled {
        base_color: [0.0; 3],
        specular_ior_level: 0.0,
        emission_color: color,
        emission_strength: 1.0,
        ..Principled::default()
    }))
}

/// A wheel with spokes of our own kind, one of triangles and a line that goes along, over a floor under a lamp that swings, seen by a camera that
/// turns. All of it at one moment, from 0 to 1.
fn at(t: f64) -> (Subject, View) {
    let spokes = cut(
        block([300.0, 40.0, 300.0]),
        vec![put(
            block([120.0, 90.0, 500.0]),
            [180.0, 0.0, 180.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
        )],
    );
    let (ours, own) = Form::all_of(&spokes).remove(0);
    let (floor, floors) = Form::all_of(&block([500.0, 500.0, 5.0])).remove(0);
    // a clear plate with a cut that runs through it
    let hole = put(
        block([80.0, 300.0, 80.0]),
        [400.0 * t - 200.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
    );
    let (plate, plates) = Form::all_of(&cut(block([400.0, 40.0, 150.0]), vec![hole])).remove(0);
    let wing = block_of_triangles([300.0, 40.0, 60.0]);
    let bar = trials::plain(
        Kind::Lines,
        &[([-200.0, 0.0, 0.0], None), ([200.0, 0.0, 0.0], None)],
        &[[0, 1]],
    )
    .unwrap();
    let thing = |form, place, material, id| Thing {
        form,
        place,
        material,
        id,
        object: id,
    };
    let things = vec![
        thing(0, within(&upright([0.0, 0.0, -1.0], 0.1), &floors[0]), 0, 0),
        thing(1, within(&turned([-1.1, 0.0, 0.2], 1.3 * t, 0.003), &own[0]), 1, 1),
        thing(2, turned([1.0 + 0.5 * t, 0.0, 0.3], 0.3 - 2.2 * t, 0.003), 2, 2),
        thing(3, upright([0.0, 0.6 * t, 1.0 + 0.4 * t], 0.003), 1, 3),
        thing(4, within(&upright([0.2, 1.5, -0.2], 0.002), &plates[0]), 3, 4),
    ];
    let objects = things
        .iter()
        .map(|t| Object {
            place: t.place,
            ..Object::default()
        })
        .collect();
    // bars that turn in front of it, and doors that close
    let from = [-2.5 + 2.0 * t, -2.0, 2.5];
    let lamp = LampKind::Point { at: from, radius: 0.05 };
    let z = unit([from[0] - t, from[1], from[2]]);
    let x = unit(cross([0.0, 1.0, 0.0], z));
    let front = Front {
        at: from,
        axes: [x, cross(z, x), z],
        slide: Some(Slide {
            picture: 0,
            before: 0.5,
            focus: t,
            size: [0.6, 0.6],
            middle: [0.0; 2],
            turn: 30.0 * t,
            strength: 1.0,
            repeats: true,
            inverted: false,
        }),
        profile: None,
        doors: Some(Doors {
            long: 0.3,
            open: [70.0 - 30.0 * t, 60.0, 50.0, 80.0],
        }),
    };
    let subject = Subject {
        forms: [floor, ours, Arc::new(wing), Arc::new(bar), plate].into(),
        things,
        objects,
        materials: vec![
            Material::plain([0.7; 3]),
            glows([0.5, 0.2, 0.1]),
            glows([0.1, 0.3, 0.6]),
            glass::clear(1.5, [0.2, 0.05, 0.05]),
        ],
        lamps: vec![Lamp {
            front: Some(front),
            ..Lamp::new([150.0; 3], lamp)
        }],
        light_pictures: vec![BARS.clone()],
        sky: [0.05; 3],
        ..Subject::default()
    };
    (subject, look([0.3 * t, -6.0, 1.5], [0.2 * t, 0.0, 0.1], 0.45))
}

static BARS: LazyLock<Arc<LightPicture>> = LazyLock::new(|| {
    let bar = |i: usize| [0.5 - 0.5 * (f64::from(i as u32 % 16) * std::f64::consts::TAU / 16.0).cos() as f32; 4];
    let dots = (0..256).map(bar).collect();
    Arc::new(LightPicture::new(&Picture::new(16, Dots::Reals(dots)), false, 1.0))
});

/// The same while the shutter is open from `from` to `to`, known at so many moments.
fn open(from: f64, to: f64, many: u32) -> (Subject, View, Vec<View>) {
    let time = |i: u32| from + (to - from) * f64::from(i) / f64::from(many - 1);
    let all: Vec<_> = (0..many).map(|i| at(time(i))).collect();
    let (mut subject, view) = at(0.5 * (from + to));
    let plate = subject.things.pop().unwrap();
    let numbers = 1..subject.things.len() as u32;
    // one that changes its shape is another thing for each part of the time
    let mut whiles = vec![];
    subject.forms.pop();
    for i in 0..MOMENTS {
        let part = |i: u32| f64::from(i) / f64::from(MOMENTS);
        let (then, _) = at(from + (to - from) * part(i) + 0.5 * (to - from) / f64::from(MOMENTS));
        whiles.push((subject.things.len() as u32, [part(i), part(i + 1)].map(|t| t as f32)));
        subject.things.push(Thing {
            form: subject.forms.len() as u32,
            place: then.things[4].place,
            ..plate
        });
        subject.forms.push(then.forms[4].clone());
    }
    subject.moves = Moves {
        whiles,
        things: numbers
            .clone()
            .map(|i| (i, all.iter().map(|(s, _)| s.things[i as usize].place).collect()))
            .collect(),
        objects: numbers
            .map(|i| (i, all.iter().map(|(s, _)| s.objects[i as usize].place).collect()))
            .collect(),
        lamps: vec![(0, all.iter().map(|(s, _)| s.lamps[0]).collect())],
    };
    (subject, view, all.iter().map(|(_, v)| *v).collect())
}

/// The mean over blocks of 4 by 4 pixels, so that grain counts little.
pub(super) fn coarse(light: &[[f32; 3]]) -> Vec<f32> {
    let [w, h] = SIZE.map(|s| s as usize);
    let block = |x: usize, y: usize| {
        let all = (0..16).map(|i| light[(4 * y + i / 4) * w + 4 * x + i % 4]);
        all.map(|c| c.iter().sum::<f32>() / 3.0).sum::<f32>() / 16.0
    };
    (0..w * h / 16).map(|i| block(i % (w / 4), i / (w / 4))).collect()
}

/// How far two pictures are apart: in the mean, and at the worst place.
pub(super) fn apart(a: &[f32], b: &[f32]) -> [f32; 2] {
    let off = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    [off.clone().sum::<f32>() / a.len() as f32, off.fold(0.0, f32::max)]
}

pub(super) fn pictured(
    tracer: &mut Tracer,
    subject: &Subject,
    view: &View,
    exposure: Exposure,
    quality: Quality,
) -> Vec<[f32; 3]> {
    tracer.exposes(exposure);
    tracer.begin(subject, false, view, SIZE, quality, None).unwrap();
    finish(tracer);
    light(tracer)
}

#[test]
fn what_moves_is_as_many_moments_added_up() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut plain = stage.tracer(SMALL);
    let singles: Vec<(f64, Vec<f32>)> = (0..MOMENTS)
        .map(|i| {
            let t = (f64::from(i) + 0.5) / f64::from(MOMENTS);
            let (subject, view) = at(t);
            let quality = Quality { seed: i, ..quality(8) };
            let one = pictured(&mut plain, &subject, &view, Exposure::default(), quality);
            (t, coarse(&one))
        })
        .collect();
    let truth = |weight: &dyn Fn(f64) -> f64| -> Vec<f32> {
        let all: f64 = singles.iter().map(|(t, _)| weight(*t)).sum();
        let sum = |i| {
            singles
                .iter()
                .map(|(t, one)| weight(*t) * f64::from(one[i]))
                .sum::<f64>()
        };
        (0..singles[0].1.len()).map(|i| (sum(i) / all) as f32).collect()
    };
    let many = Quality {
        seed: 99,
        ..quality(128)
    };
    let wants = truth(&|_| 1.0);
    let (still, view) = at(0.5);
    let sharp = coarse(&pictured(&mut plain, &still, &view, Exposure::default(), many));
    let things: Vec<u32> = plain.given().unwrap().iter().map(|g| g.thing).collect();
    let [far, _] = apart(&sharp, &wants);

    let (subject, view, views) = open(0.0, 1.0, 33);
    let exposure = Exposure {
        views,
        ..Exposure::default()
    };
    let mut own = stage.tracer(Limits {
        own_walk: true,
        ..SMALL
    });
    for (name, tracer) in [("the card's walk", &mut plain), ("our own", &mut own)] {
        let got = coarse(&pictured(tracer, &subject, &view, exposure.clone(), many));
        let [mean, worst] = apart(&got, &wants);
        println!("{name}: {mean} in the mean and {worst} at the worst place; a sharp picture is {far} off");
        assert!(mean < 0.1 * far && worst < 0.04, "{name}: {mean} {worst} {far}");
        // what is told of the pixels is of the moment in the middle, as if nothing moved
        let given = tracer.given().unwrap();
        let same = things.iter().zip(&given).filter(|(a, b)| **a == b.thing).count();
        assert!(
            same * 100 >= things.len() * 99,
            "{name}: only {same} pixels tell of the same thing"
        );
        assert_eq!(tracer.done().bad, 0);
    }

    // a curve weighs the moments
    let closes = Exposure {
        curve: vec![[0.0, 1.0], [0.6, 0.0], [1.0, 0.0]],
        ..exposure.clone()
    };
    let got = coarse(&pictured(&mut plain, &subject, &view, closes, many));
    let [mean, worst] = apart(&got, &truth(&|t| (1.0 - t / 0.6).max(0.0)));
    println!("curve: {mean} {worst}");
    assert!(mean < 0.1 * far && worst < 0.04, "{mean} {worst}");

    // a sensor that is read line by line has another moment in each: here each has no length
    let rolling = Some(Rolling {
        from: Lines::Top,
        line: 0.0,
    });
    let got = pictured(&mut plain, &subject, &view, Exposure { rolling, ..exposure }, many);
    let (row, wide) = (SIZE[1] as usize * 5 / 8, SIZE[0] as usize);
    let (single, seen) = at((row as f64 + 0.5) / f64::from(SIZE[1]));
    let wants = pictured(&mut plain, &single, &seen, Exposure::default(), many);
    let line = row * wide..(row + 1) * wide;
    let off = line.map(|i| (got[i][0] - wants[i][0]).abs()).sum::<f32>() / wide as f32;
    println!("rolling: {off}");
    assert!(off < 0.02, "{off}");

    // what would be flat on its way stands as it does at the picture's own moment
    let mut stuck = still.clone();
    let here = stuck.things[1].place;
    let mut mirrored = here;
    mirrored[0] = mirrored[0].map(|x| -x);
    stuck.moves.things = vec![(1, vec![here, mirrored]), (2, vec![stuck.things[2].place])];
    let (_, view) = at(0.5);
    let got = pictured(&mut plain, &stuck, &view, Exposure::default(), many);
    let [mean, _] = apart(&coarse(&got), &sharp);
    assert!(mean < 1e-3, "{mean}");
    assert_eq!(stage.card.mistakes(), 0);
}
