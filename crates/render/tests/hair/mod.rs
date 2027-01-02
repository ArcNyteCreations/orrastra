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

/// Hair under water, with an eye in the water and a sun over it. When the sun throws bright patterns, hair gets as much light as paths find.
#[test]
fn patterns_on_hair_are_as_bright_as_paths_find_them() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let places = [(0, upright([0.0, 0.0, -0.5], 1.0)), (1, upright([0.0, 0.0, 0.4], 1.0))];
    let shapes = [block([4.0, 4.0, 0.5]), block([1.5, 1.5, 0.6])];
    let mut subject = trials::subject(&shapes, &places, sun([0.2, 0.1, 1.0], [3.0; 3], 20.0));
    let water = Material::new(Look::Principled(Principled {
        transmission_weight: 1.0,
        roughness: 0.0,
        ior: 1.33,
        base_color: [1.0; 3],
        ..Default::default()
    }));
    let blond = hair(Lobe::HairChiang, [0.0756, 0.1311, 0.2817], [0.3, 0.3], 0.0, 1.0);
    subject.materials = vec![Material::plain([0.0; 3]), water, blond];
    let points = [-1.0f32, 1.0].map(|x| Point::ball([x, 0.0, 0.3], 0.1));
    subject
        .forms
        .push(Arc::new(Form::strands(&points, &[vec![0, 1]], &[]).unwrap().unwrap()));
    subject.things.push(Thing {
        form: subject.forms.len() as u32 - 1,
        place: upright([0.0; 3], 1.0),
        material: 2,
        id: 2,
        object: 0,
    });
    subject.objects = vec![Object::default(); 2];
    subject.sky = [0.0; 3];
    for thing in &mut subject.things {
        thing.object = u32::from(thing.material == 1);
    }
    subject.objects[1].throws = true;
    let view = look([0.0, 0.0, 0.9], [0.0, 1e-4, 0.3], 0.3);
    let mut mean = |throws| {
        subject.lamps[0].throws = throws;
        let mut tracer = stage.tracer(Limits { page: 1, ..SMALL });
        tracer
            .begin(&subject, false, &view, [32, 32], quality(256), None)
            .unwrap();
        light(&mut tracer).iter().map(|c| c[1]).sum::<f32>() / 1024.0
    };
    let (found, sent) = (mean(false), mean(true));
    assert!(found > 0.01 && (found - sent).abs() < 0.1 * found, "{found} {sent}");
}
