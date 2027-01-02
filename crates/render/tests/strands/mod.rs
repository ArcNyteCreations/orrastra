// SPDX-License-Identifier: GPL-3.0-or-later
//! Hair, fur and tubes as whole pictures: how wide they are, how steady, and how they are lit.

use super::*;
use orrastra_render::Strands;

const SIZE: [u32; 2] = [160, 48];
/// Meters of a pixel.
const PIXEL: f64 = 1.0 / 16.0;
/// From a meter to a sixteenth of a pixel.
const WIDE: [f64; 5] = [1.0, 0.2, 0.05, 0.0125, 0.004];

/// Upright strands beside each other, each with its own part of the picture. They bend, but only to the eye and away from it, and begin and end
/// outside of the picture.
fn beside(strands: Strands, material: Material, lamps: Vec<Lamp>, sky: [f32; 3]) -> Subject {
    let (mut points, mut all) = (vec![], vec![]);
    for (i, wide) in WIDE.iter().enumerate() {
        let x = 2000.0 * (i as f32 - 2.0);
        let first = points.len() as u32;
        for k in 0..14u32 {
            let y = 300.0 * (k as f32 * 1.3 + i as f32).sin();
            points.push(Point::ball([x, y, 500.0 * k as f32 - 3250.0], 500.0 * *wide as f32));
        }
        all.push((first..first + 14).collect());
    }
    Subject {
        forms: vec![Arc::new(Form::strands(&points, &all, &[]).unwrap().unwrap())],
        things: vec![Thing {
            form: 0,
            place: upright([0.0; 3], 0.001),
            material: 0,
            id: 0,
            object: 0,
        }],
        materials: vec![material],
        lamps,
        sky,
        strands,
        ..Default::default()
    }
}

fn glows() -> Material {
    Material::new(Look::Principled(Principled {
        base_color: [0.0; 3],
        specular_ior_level: 0.0,
        emission_strength: 1.0,
        ..Principled::default()
    }))
}

/// The light of each, in pixels of white across.
fn across(tracer: &mut Tracer, subject: &Subject, aside: f64, samples: u32) -> [f64; 5] {
    let mut view = look([aside, -10.0, 0.0], [aside, 0.0, 0.0], 1.0);
    view.kind = Projection::Flat {
        half: 0.5 * f64::from(SIZE[1]) * PIXEL,
        before: 0.0,
    };
    let quality = Quality {
        seed: (aside * 1e4) as u32,
        ..quality(samples)
    };
    tracer.begin(subject, false, &view, SIZE, quality, None).unwrap();
    let light = light(tracer);
    let band = SIZE[0] as usize / 5;
    std::array::from_fn(|i| {
        let of_band = light
            .iter()
            .enumerate()
            .filter(|(k, _)| k % SIZE[0] as usize / band == i);
        of_band.map(|(_, l)| f64::from(l[1])).sum::<f64>() / f64::from(SIZE[1])
    })
}

/// A strand is as wide as it says, from a meter to a small part of a pixel, in each of the three shapes. And it stays so when the
/// picture moves by parts of a pixel: nothing of it goes out and comes back.
#[test]
fn strands_are_as_wide_as_they_are() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    const SAMPLES: u32 = 128;
    let mut tracer = stage.tracer(SMALL);
    for strands in [Strands::Round, Strands::Straight, Strands::Ribbons] {
        let subject = beside(strands, glows(), vec![], [0.0; 3]);
        for moved in 0..4 {
            let wide = across(&mut tracer, &subject, 0.23 * PIXEL * f64::from(moved), SAMPLES);
            println!("{strands:?}, moved {moved}: {wide:.4?}");
            for (is, should) in wide.iter().zip(WIDE.map(|w| w / PIXEL)) {
                // what chance does to so many rays, of which that part meets it
                let chance = (should.min(1.0) / f64::from(SIZE[1] * SAMPLES)).sqrt();
                assert!((is - should).abs() < 4.0 * chance + 2e-3 * should, "{is}, not {should}");
            }
        }
    }
}

/// Flat ones that turn to who looks are lit as round ones are. Those wider than a pixel or two are no hair.
#[test]
fn flat_strands_are_lit_as_if_they_were_round() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(SMALL);
    let lamps = vec![sun([0.8, -0.5, 0.2], [3.0; 3], 0.5)];
    let [round, flat] = [Strands::Round, Strands::Ribbons].map(|strands| {
        let subject = beside(strands, Material::plain([0.6; 3]), lamps.clone(), [0.3; 3]);
        let light = across(&mut tracer, &subject, 0.0, 128);
        // without the sky beside them
        let band = f64::from(SIZE[0]) / 5.0;
        std::array::from_fn::<_, 5, _>(|i| light[i] - 0.3 * (band - WIDE[i] / PIXEL))
    });
    println!("round {round:.3?}, flat {flat:.3?}");
    for (a, b) in round.iter().zip(flat).skip(1).take(2) {
        assert!((a - b).abs() < 0.05 * a, "{round:?}, {flat:?}");
    }
}
