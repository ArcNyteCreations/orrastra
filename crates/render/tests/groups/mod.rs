// SPDX-License-Identifier: GPL-3.0-or-later
//! Light in groups, each in a layer of its own, and the same picture mixed anew.

use orrastra_render::{AS_IF, mix_for};

use super::*;

const SIZE: [u32; 2] = [48, 32];
const PIXELS: usize = (SIZE[0] * SIZE[1]) as usize;

type Rgb = [f32; 3];

fn lamp(at: [f64; 3], light: Rgb, group: Option<u32>) -> Lamp {
    Lamp {
        group,
        ..Lamp::new(light, LampKind::Point { at, radius: 0.2 })
    }
}

/// A floor with a block that glows and one that shines, under a sun (group 0), a red lamp (1), one that is off (2), and one more in no group.
/// What glows is group 3.
fn hall() -> (Arc<Subject>, View) {
    let shapes = [[500.0, 500.0, 5.0], [50.0, 50.0, 50.0]].map(|half| Form::all_of(&block(half)).remove(0));
    let thing = |form: usize, at, object| Thing {
        form: form as u32,
        place: within(&upright(at, 0.01), &shapes[form].1[0]),
        material: object,
        id: object,
        object,
    };
    let things = vec![
        thing(0, [0.0; 3], 0),
        thing(1, [-1.5, 0.0, 0.6], 1),
        thing(1, [1.2, 0.5, 0.6], 2),
    ];
    let look_of = |p: Principled| Material::new(Look::Principled(p));
    let glows = look_of(Principled {
        emission_color: [0.2, 1.0, 0.4],
        emission_strength: 0.5,
        ..Default::default()
    });
    let shines = look_of(Principled {
        metallic: 1.0,
        roughness: 0.3,
        base_color: [0.9; 3],
        ..Default::default()
    });
    let of = |group| Object {
        group,
        ..Default::default()
    };
    let subject = Subject {
        things,
        forms: shapes.into_iter().map(|(form, _)| form).collect(),
        materials: vec![Material::plain([0.6; 3]), glows, shines],
        objects: vec![of(None), of(Some(3)), of(None)],
        lamps: vec![
            Lamp {
                group: Some(0),
                ..sun([0.3, -0.5, 1.0], [0.6, 0.5, 0.4], 4.0)
            },
            lamp([2.0, -1.5, 1.5], [90.0, 0.0, 0.0], Some(1)),
            lamp([-0.5, 1.5, 2.0], [0.0; 3], Some(2)),
            lamp([0.0, -3.0, 2.5], [60.0, 50.0, 30.0], None),
        ],
        sky: [0.05; 3],
        ..Default::default()
    };
    (Arc::new(subject), look([0.0, -6.0, 4.0], [0.0, 0.0, 0.3], 0.5))
}

/// The means of 8 by 8 pixels, and how far those of two pictures are apart on the whole, as a part of their light.
fn apart(a: &[Rgb], b: &[Rgb]) -> f32 {
    let squares = |of: &[Rgb]| {
        let mut all = vec![0.0; 3 * PIXELS / 64];
        for (i, light) in of.iter().enumerate() {
            let (x, y) = (i % SIZE[0] as usize / 8, i / SIZE[0] as usize / 8);
            (0..3).for_each(|k| all[3 * (y * SIZE[0] as usize / 8 + x) + k] += light[k] / 64.0);
        }
        all
    };
    let (a, b) = (squares(a), squares(b));
    let off = a.iter().zip(&b).map(|(a, b)| (a - b).powi(2)).sum::<f32>();
    let all = b.iter().map(|b| b * b).sum::<f32>();
    (off / all).sqrt()
}

/// How far two pictures of the same may be apart.
const GRAIN: f32 = 0.03;

fn with_layers(stage: &Stage, scene: &(Arc<Subject>, View), most: usize, samples: u32) -> Tracer {
    let mut tracer = stage.tracer(SMALL);
    tracer.groups(most);
    tracer
        .begin(&scene.0, false, &scene.1, SIZE, quality(samples), None)
        .unwrap();
    tracer
}

fn plain(stage: &Stage, (subject, view): &(Arc<Subject>, View), samples: u32) -> Vec<Rgb> {
    let mut tracer = stage.tracer(SMALL);
    tracer
        .begin(subject, false, view, SIZE, quality(samples), None)
        .unwrap();
    light(&mut tracer)
}

/// The exact numbers of each pixel: all of its light, and that of each layer.
fn numbers(saved: &Saved) -> (Vec<[u64; 3]>, Vec<Vec<[u64; 3]>>) {
    let read = |part: &[u8], each: usize| -> Vec<[u64; 3]> {
        let one = |i: usize, k: usize| u64::from_le_bytes(part[i * each + 8 * k..][..8].try_into().unwrap());
        (0..PIXELS).map(|i| [0, 1, 2].map(|k| one(i, k))).collect()
    };
    let parts = saved.parts();
    let sums = [&parts[0], &parts[1]].map(|part| read(part, 48));
    let all = sums[0].iter().zip(&sums[1]);
    let all = all.map(|(a, b)| [0, 1, 2].map(|k| a[k] + b[k])).collect();
    let layers = parts[parts.len() - saved.layers()..].iter();
    (all, layers.map(|part| read(part, 24)).collect())
}

#[test]
fn the_layers_of_all_groups_add_up_to_the_picture() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let scene = hall();
    let mut tracer = with_layers(stage, &scene, 8, 64);
    assert_eq!(
        tracer.neutral(),
        [[1.0; 3], [1.0, 0.0, 0.0], [0.0; 3], [1.0; 3]],
        "what only would shine"
    );
    let saved = sums(&mut tracer);
    assert_eq!(saved.layers(), 4);
    let (all, layers) = numbers(&saved);
    let neutral = tracer.neutral();
    let others: Vec<Rgb> = (0..PIXELS)
        .map(|i| {
            [0, 1, 2].map(|k| {
                let of = |g: usize| if neutral[g][k] > 0.0 { layers[g][i][k] } else { 0 };
                let left = all[i][k].checked_sub((0..4).map(of).sum());
                left.expect("no layer has light that the picture has not") as f32 / 64.0 / 1_048_576.0
            })
        })
        .collect();
    // what is left is what the lamp without a group and the sky give alone
    let mut alone = (*scene.0).clone();
    alone.lamps.drain(..3);
    alone.materials[1] = Material::new(Look::Principled(Principled::default()));
    let off = apart(&others, &plain(stage, &(Arc::new(alone), scene.1), 64));
    assert!(off < GRAIN, "without the groups: {off}");
    // and with layers it is the picture that it is without them
    let off = apart(&light(&mut tracer), &plain(stage, &scene, 64));
    assert!(off < GRAIN, "with and without layers: {off}");
    assert_eq!(stage.card.mistakes(), 0);
}

#[test]
fn mixing_is_the_picture_of_a_new_render_and_begins_none() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let scene = hall();
    let mut tracer = with_layers(stage, &scene, 8, 64);
    let before = light(&mut tracer);
    let (done, saved) = (tracer.done(), sums(&mut tracer));

    // the sun dimmer and blue, the red lamp green, and the one that was off is on
    let mut new = (*scene.0).clone();
    for (lamp, light) in new
        .lamps
        .iter_mut()
        .zip([[0.12, 0.25, 0.8], [0.0, 45.0, 0.0], [30.0, 20.0, 50.0]])
    {
        lamp.light = light;
    }
    let new = (Arc::new(new), scene.1);
    let mix = mix_for(&scene.0, &new.0, 8).expect("only light of groups is another");
    assert!((mix[1][1] - 0.5).abs() < 1e-5 && mix[1][0] == 0.0, "{mix:?}");
    assert!((mix[2][2] - 50.0 / AS_IF).abs() < 1e-5, "{mix:?}");
    tracer.mix(Some(mix));
    tracer.show().unwrap();
    let mixed = light(&mut tracer);
    let off = apart(&mixed, &plain(stage, &new, 64));
    assert!(off < GRAIN, "mixed and rendered: {off}");
    assert!(apart(&mixed, &before) > 0.3, "it looks like another one");
    assert_eq!(tracer.done(), done, "no path was sent for it");
    assert!(sums(&mut tracer) == saved, "and nothing that was rendered is gone");

    // all the way back, to the last bit
    let back = mix_for(&scene.0, &scene.0, 8).unwrap();
    tracer.mix(Some(back));
    tracer.show().unwrap();
    assert!(light(&mut tracer) == before);

    // in the middle of a render as well: it goes on, and ends as the same picture
    let mut tracer = with_layers(stage, &scene, 8, 64);
    while tracer.done().samples < 8 * PIXELS as u64 {
        tracer.work().unwrap();
    }
    let early = tracer.done().samples;
    tracer.mix(mix_for(&scene.0, &new.0, 8));
    tracer.show().unwrap();
    assert!(tracer.done().samples >= early);
    finish(&mut tracer);
    tracer.show().unwrap();
    assert!(light(&mut tracer) == mixed);
    assert!(tracer.done().samples == 64 * PIXELS as u64);
    assert_eq!(stage.card.mistakes(), 0);

    // what has to be rendered
    let differs = |change: &dyn Fn(&mut Subject)| {
        let mut other = (*scene.0).clone();
        change(&mut other);
        mix_for(&scene.0, &other, 8).is_none()
    };
    assert!(differs(&|s| s.lamps[3].light[0] = 1.0), "a lamp in no group");
    assert!(differs(&|s| s.lamps[1].shadow = false));
    assert!(differs(&|s| s.lamps[1].group = Some(0)));
    assert!(differs(&|s| s.sky = [0.0; 3]));
    assert!(mix_for(&scene.0, &new.0, 1).is_none(), "groups without a layer");
}

/// The bright pattern under a glass ball, which the lamp sends there itself, goes with its group like all else the lamp does.
#[test]
fn what_a_lamp_throws_through_glass_is_in_its_layer() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let places = [(0, upright([0.0, 0.0, -0.5], 1.0)), (1, upright([0.0, 0.0, 0.8], 1.0))];
    let noon = sun([0.0, 0.0, 1.0], [0.0; 3], 1.0);
    let mut scene = trials::subject(&[block([4.0, 4.0, 0.5]), trials::round(0.5)], &places, noon);
    let glass = Look::Principled(Principled {
        transmission_weight: 1.0,
        roughness: 0.0,
        ..Default::default()
    });
    scene.materials = vec![Material::plain([0.6; 3]), Material::new(glass)];
    scene.objects = vec![Object::default(); 2];
    scene.objects[1].throws = true;
    for thing in &mut scene.things {
        thing.object = thing.id;
    }
    scene.sky = [0.0; 3];
    let eye = look([0.0, -4.0, 2.5], [0.0, 0.0, 0.0], 0.5);
    let with = |watts: f32| {
        let mut scene = scene.clone();
        let kind = LampKind::Point {
            at: [0.0, 0.0, 3.0],
            radius: 0.01,
        };
        scene.lamps = vec![Lamp {
            throws: true,
            group: Some(0),
            ..Lamp::new([watts; 3], kind)
        }];
        (Arc::new(scene), eye)
    };
    let (off, on) = (with(0.0), with(AS_IF));
    let mut tracer = with_layers(stage, &on, 8, 16);
    let lit = light(&mut tracer);
    let most = lit.iter().fold(0.0, |most: f32, c| most.max(c[1]));
    let mean = lit.iter().map(|c| c[1]).sum::<f32>() / PIXELS as f32;
    assert!(most > 5.0 * mean, "the lamp makes a pattern: {most} {mean}");

    // all of it goes out with the lamp
    tracer.mix(mix_for(&on.0, &off.0, 8));
    tracer.show().unwrap();
    assert!(light(&mut tracer).iter().all(|c| *c == [0.0; 3]));

    // and comes with one that was off
    let mut tracer = with_layers(stage, &off, 8, 16);
    assert!(light(&mut tracer).iter().all(|c| *c == [0.0; 3]));
    tracer.mix(mix_for(&off.0, &on.0, 8));
    tracer.show().unwrap();
    assert!(light(&mut tracer) == lit);
    assert_eq!(stage.card.mistakes(), 0);
}

/// Only what was asked for is there, and it goes with the picture.
#[test]
fn layers_take_the_memory_they_say() {
    let mut turn = turn();
    let stage = stage(&mut turn);
    let scene = hall();
    let mut tracer = stage.tracer(SMALL);
    let mut bytes = |most| {
        tracer.groups(most);
        tracer.begin(&scene.0, true, &scene.1, SIZE, quality(1), None).unwrap();
        (tracer.layers_bytes(), tracer.memory()[1])
    };
    let none = bytes(0);
    assert_eq!(none.0, 0);
    for (most, there) in [(2, 2), (16, 4), (1, 1), (0, 0)] {
        let (layers, all) = bytes(most);
        assert_eq!(layers, there * 24 * PIXELS as u64);
        assert_eq!(all, none.1 + layers);
    }
}
