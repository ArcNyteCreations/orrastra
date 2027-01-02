// SPDX-License-Identifier: GPL-3.0-or-later
//! What hair does with light, held to Blender's own pictures: see render.py beside this.

use super::*;
use orrastra_render::Lobe;

const BAND: usize = 16;
const HIGH: usize = 8;

/// A kind of hair: how much light dies away in it, how rough it is along and around, its coat and how flat it is.
fn hair(lobe: Lobe, sigma: [f32; 3], rough: [f32; 2], coat: f32, flat: f32) -> Material {
    let mut material = Material::new(Look::Principled(Principled {
        base_color: sigma,
        roughness: rough[0],
        coat_roughness: rough[1],
        coat_weight: coat,
        ior: 1.55,
        anisotropic_rotation: 2f32.to_radians(),
        sheen_roughness: flat,
        ..Default::default()
    }));
    material.lobe = lobe;
    material
}

fn older(lobe: Lobe) -> Mixed {
    let mut of = hair(lobe, [0.0; 3], [0.2, 0.4], 0.0, 1.0);
    of.set(Slot::ANISOTROPIC_ROTATION, 0.05);
    Mixed {
        much: Formula::fixed(&[0.8, 0.5, 0.2], ValueKind::Color),
        of,
    }
}

#[test]
fn hair_is_as_in_cycles() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let mut tracer = stage.tracer(Limits {
        own_walk: true,
        ..SMALL
    });
    let mut materials = vec![
        // colors and melanin of render.py, as Blender makes them into what dies away
        hair(Lobe::HairChiang, [0.014549, 0.058195, 0.160549], [0.3, 0.4], 0.2, 1.0),
        hair(Lobe::HairChiang, [0.316838, 0.560479, 1.202125], [0.15, 0.3], 0.0, 1.0),
        hair(Lobe::HairChiang, [0.0; 3], [0.5, 0.5], 0.0, 1.0),
        hair(Lobe::HairHuang, [0.1, 0.3, 0.9], [0.3, 0.3], 0.0, 1.0),
        hair(Lobe::HairHuang, [0.191866, 0.385469, 0.955142], [0.4, 0.4], 0.0, 0.7),
    ];
    materials.extend([Lobe::HairReflection, Lobe::HairTransmission].map(|lobe| {
        let mut made = Material::plain([0.0; 3]);
        made.mixture = Some(Mixture {
            parts: vec![older(lobe)],
            ..Default::default()
        });
        made
    }));
    // half of it, and light goes straight on through the rest
    let mut half = Material::plain([0.0; 3]);
    half.mixture = Some(Mixture {
        parts: vec![Mixed {
            much: 0.5.into(),
            of: materials[3].clone(),
        }],
        open: Some(0.5.into()),
        ..Default::default()
    });
    materials.push(half);
    let many = materials.len();
    let theirs: Vec<f32> = include_bytes!("pictures.bin")
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    let mut theirs = theirs.chunks_exact(many * BAND * 3);
    let size = [(many * BAND) as u32, HIGH as u32];
    let middle = 0.5 * many as f64;
    let mut view = look([middle, -20.0, 0.0], [middle, 0.0, 0.0], 1.0);
    view.kind = Projection::Flat {
        half: 0.5 * HIGH as f64 / BAND as f64,
        before: 0.0,
    };
    let mut wrong: Vec<String> = vec![];
    for to in [[0.8, -0.6, 0.4], [-0.3, 0.9, 0.3]] {
        for radius in [200.0, 10.0] {
            let forms = (0..many).map(|i| {
                let at = |k: u32| {
                    [
                        1000.0 * i as f32 + 500.0,
                        350.0 * (k as f32 - 3.5),
                        1000.0 * (k as f32 - 3.5),
                    ]
                };
                let points: Vec<_> = (0..8).map(|k| Point::ball(at(k), radius)).collect();
                Arc::new(Form::strands(&points, &[(0..8).collect()], &[]).unwrap().unwrap())
            });
            let things = (0..many as u32).map(|i| Thing {
                form: i,
                place: upright([0.0; 3], 0.001),
                material: i,
                id: i,
                object: 0,
            });
            let subject = Subject {
                forms: forms.collect(),
                things: things.collect(),
                materials: materials.clone(),
                lamps: vec![sun(to, [3.0; 3], 5.0)],
                sky: [0.25; 3],
                ..Default::default()
            };
            // a thin one is missed by most rays, and its limit is ten times as narrow
            let samples = if radius > 100.0 { 256 } else { 640 };
            tracer
                .begin(&subject, false, &view, size, quality(samples), None)
                .unwrap();
            let light = light(&mut tracer);
            let theirs = theirs.next().unwrap();
            for i in 0..many {
                let of = |x: usize, k: usize| {
                    let all = (0..HIGH).map(|y| f64::from(light[y * many * BAND + i * BAND + x][k]));
                    all.sum::<f64>() / HIGH as f64
                };
                let all = (0..BAND).flat_map(|x| (0..3).map(move |k| (x, k)));
                let off: f64 = all
                    .map(|(x, k)| (of(x, k) - f64::from(theirs[3 * (i * BAND + x) + k])).abs())
                    .sum();
                // thin or not, a hundredth or two of the light of the brightest
                let most = if radius > 100.0 { 0.25 } else { 0.025 };
                if off > most {
                    wrong.push(format!("look {i}, {radius} mm, sun at {to:?}: off by {off:.3}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
