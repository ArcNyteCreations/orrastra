// SPDX-License-Identifier: GPL-3.0-or-later
//! Made-up materials: two looks as the owner picked them, and costly ones to measure a card with.

use orrastra_field::V3;

use crate::material::{Instructions, Look, Material, Noise, Principled, Slot};

fn noise(scale: V3, octaves: u32, offset: f32) -> Noise {
    Noise {
        scale,
        offset: [offset; 3],
        octaves,
        roughness: 0.5,
    }
}

fn colored(i: &mut Instructions, a: V3, b: V3, share: Slot) -> [Slot; 3] {
    std::array::from_fn(|k| {
        let (a, b) = (i.number(a[k]), i.number(b[k]));
        i.mix(a, b, share)
    })
}

/// Steel brushed along x: its lines are a real relief, and only what is finer than the eye can part is a stretched shine.
pub fn brushed_steel() -> Material {
    let mut m = Material::new(Look::Principled(Principled {
        base_color: [0.60, 0.585, 0.56],
        metallic: 1.0,
        roughness: 0.22,
        anisotropic: 0.6,
        ..Default::default()
    }));
    let i = &mut m.instructions;
    let along = [1.0, 0.0, 0.0].map(|x| i.number(x));
    i.set_three(Slot::TANGENT, along);
    let place = i.place();
    for (offset, across, high) in [(1.0, 4600.0, 1.05e-5), (5.0, 1900.0, 1.4e-5), (9.0, 9000.0, 0.7e-5)] {
        i.relief(place, &noise([across * 0.012, across, across], 1, offset), high);
    }
    m
}

/// A window with paint sprayed on it: where the paint is thin more light comes through. The spray thins out away from the middle.
pub fn painted_window(color: V3) -> Material {
    let mut m = Material::new(Look::Principled(Principled {
        thin_wall: true,
        base_color: color,
        roughness: 0.35,
        subsurface_weight: 1.0,
        ..Default::default()
    }));
    let i = &mut m.instructions;
    let place = i.place();
    let around = {
        let (x, z) = (place.part(0), place.part(2));
        let (x, z) = (i.times(x, x), i.times(z, z));
        let (r2, half) = (i.plus(x, z), i.number(0.5));
        i.power(r2, half)
    };
    let cloud = i.noise(place, &noise([12.0; 3], 4, 3.0));
    let (strength, one) = (i.number(0.06), i.number(1.0));
    let cloud = i.times(cloud, strength);
    let edge = i.plus(around, cloud);
    // 1 where it is thick, 0 where there is none
    let thick = i.smooth(edge, 0.21, 0.04);
    let drops = i.noise(place, &noise([260.0; 3], 2, 8.0));
    let drops = i.smooth(drops, 0.05, 0.3);
    let some = i.smooth(edge, 0.27, 0.13);
    let drops = i.times(drops, some);
    let thick = i.most(thick, drops);
    // through it comes what is left after so much paint, color by color
    let coats = i.number(1.6);
    let deep = i.times(thick, coats);
    let mut share = one;
    let through: [Slot; 3] = std::array::from_fn(|k| {
        let less = i.number(-(0.35 + 2.6 * (1.0 - color[k])));
        let x = i.times(deep, less);
        i.exp(x)
    });
    let back = {
        let minus = i.number(-1.0);
        let x = i.times(through[0], minus);
        i.plus(one, x)
    };
    share = i.times(share, back);
    let share = i.least(share, one);
    // paint sends on half of what goes into it, and gives back the other half; the clear part is glass
    let clear = i.smooth(thick, 0.06, 0.0);
    i.set(Slot::TRANSMISSION, clear);
    let sent = i.mix(one, share, one);
    let two = i.number(-1.4);
    let x = i.times(sent, two);
    let onward = i.plus(one, x);
    i.set(Slot::SUBSURFACE_ANISOTROPY, onward);
    let far = [0.96, 0.97, 0.96].map(|x| i.number(x));
    let tinted: [Slot; 3] = std::array::from_fn(|k| {
        let paint = i.number(color[k].max(0.02));
        i.mix(paint, far[k], clear)
    });
    i.set_three(Slot::BASE_COLOR, tinted);
    let smooth = i.number(0.0);
    let rough = i.number(0.35);
    let rough = i.mix(rough, smooth, clear);
    i.set(Slot::ROUGHNESS, rough);
    m
}

/// Paint that rust breaks through: about as many instructions as a graph of 60 nodes.
pub fn rust(offset: f32) -> Material {
    let mut m = Material::new(Look::Principled(Principled::default()));
    let i = &mut m.instructions;
    let place = i.place();
    let patches = i.noise(place, &noise([3.0; 3], 6, offset));
    let fine = i.noise(place, &noise([41.0; 3], 4, offset + 2.0));
    let grain = i.noise(place, &noise([370.0; 3], 3, offset + 4.0));
    let bend = i.number(0.25);
    let bent = i.times(fine, bend);
    let where_ = i.plus(patches, bent);
    let rusty = i.smooth(where_, 0.0, 0.12);
    let border = i.smooth(where_, -0.06, 0.02);
    let paint = colored(i, [0.05, 0.16, 0.22], [0.08, 0.22, 0.28], fine);
    let deep = i.smooth(grain, -0.3, 0.4);
    let rust = colored(i, [0.16, 0.05, 0.015], [0.42, 0.16, 0.05], deep);
    let bare = colored(i, [0.35, 0.33, 0.3], [0.5, 0.48, 0.45], grain);
    let color: [Slot; 3] = std::array::from_fn(|k| {
        let x = i.mix(paint[k], bare[k], border);
        i.mix(x, rust[k], rusty)
    });
    // water ran down it and left lines, and dust lies in what is deep
    let runs = i.noise(place, &noise([24.0, 24.0, 1.1], 4, offset + 8.0));
    let runs = i.smooth(runs, 0.1, 0.4);
    let (near, some) = (i.smooth(where_, -0.3, 0.0), i.number(0.6));
    let runs = i.times(runs, near);
    let runs = i.times(runs, some);
    let dust = i.noise(place, &noise([9.0; 3], 5, offset + 10.0));
    let dust = i.smooth(dust, 0.1, 0.6);
    let dust = i.times(dust, some);
    let color: [Slot; 3] = std::array::from_fn(|k| {
        let (stain, gray) = (i.number([0.2, 0.09, 0.04][k]), i.number([0.32, 0.29, 0.25][k]));
        let x = i.mix(color[k], stain, runs);
        i.mix(x, gray, dust)
    });
    i.set_three(Slot::BASE_COLOR, color);
    let (smooth, rough) = (i.number(0.25), i.number(0.95));
    let r = i.mix(smooth, rough, rusty);
    let r = i.mix(r, rough, dust);
    let r = i.mix(r, rough, runs);
    i.set(Slot::ROUGHNESS, r);
    let (one, minus) = (i.number(1.0), i.number(-1.0));
    let not = i.times(rusty, minus);
    let clean = i.plus(one, not);
    let metal = i.times(border, clean);
    i.set(Slot::METALLIC, metal);
    let paint = i.smooth(where_, 0.02, -0.06);
    i.set(Slot::COAT, paint);
    i.relief(place, &noise([160.0; 3], 4, offset + 6.0), 0.0004);
    m
}

/// Planed wood, its rings around the x axis.
pub fn wood(offset: f32) -> Material {
    let mut m = Material::new(Look::Principled(Principled {
        roughness: 0.45,
        ..Default::default()
    }));
    let i = &mut m.instructions;
    let place = i.place();
    let wave = i.noise(place, &noise([0.8, 4.0, 4.0], 3, offset));
    let (y, z) = (
        i.times(place.part(1), place.part(1)),
        i.times(place.part(2), place.part(2)),
    );
    let (far, half, much) = (i.plus(y, z), i.number(0.5), i.number(0.03));
    let far = i.power(far, half);
    let wave = i.times(wave, much);
    let ring = i.plus(far, wave);
    let at = i.place();
    i.set(at.part(1), ring);
    let nothing = i.number(0.0);
    i.set(at.part(2), nothing);
    let rings = i.noise(at, &noise([0.3, 120.0, 0.0], 2, offset + 1.0));
    let dark = i.smooth(rings, -0.2, 0.35);
    let pores = i.noise(place, &noise([30.0, 1100.0, 1100.0], 2, offset + 3.0));
    let pores = i.smooth(pores, 0.15, 0.5);
    let color = colored(i, [0.50, 0.29, 0.13], [0.23, 0.11, 0.04], dark);
    let color: [Slot; 3] = std::array::from_fn(|k| {
        let less = i.number([0.12, 0.05, 0.02][k]);
        i.mix(color[k], less, pores)
    });
    i.set_three(Slot::BASE_COLOR, color);
    i.relief(place, &noise([25.0, 900.0, 900.0], 3, offset), 0.00003);
    m
}

/// One of each kind that rays go through or come off in a single way: glass, frosted glass, a sheet half of which is not there, a painted
/// window and steel.
pub fn clear_and_shiny() -> Vec<Material> {
    let glass = |roughness: f32| {
        Material::new(Look::Principled(Principled {
            transmission_weight: 1.0,
            base_color: [0.9, 0.97, 0.93],
            roughness,
            ..Default::default()
        }))
    };
    let half_there = Material::new(Look::Principled(Principled {
        base_color: [0.7, 0.5, 0.1],
        alpha: 0.5,
        ..Default::default()
    }));
    vec![
        glass(0.0),
        glass(0.3),
        half_there,
        painted_window([0.75, 0.08, 0.05]),
        brushed_steel(),
    ]
}

/// As much as a material can hold: 255 reliefs, each the finest there is.
pub fn heaviest() -> Material {
    let mut m = Material::plain([0.5; 3]);
    let place = m.instructions.place();
    for _ in 0..255 {
        m.instructions.relief(place, &noise([3.0; 3], 8, 1.0), 1.0e-6);
    }
    m
}

/// So many, each another one: chalk, plastic, metal, wood and rust in turn.
pub fn many(count: u32) -> Vec<Material> {
    let part = |i: u32, k: u32| ((i * 7919 + k * 104_729) % 997) as f32 / 997.0;
    let color = |i: u32| std::array::from_fn(|k| 0.1 + 0.7 * part(i, k as u32));
    let one = |i: u32| match i % 5 {
        0 => Material::plain(color(i)),
        1 => Material::new(Look::Principled(Principled {
            base_color: color(i),
            roughness: part(i, 5),
            coat_weight: part(i, 6).round(),
            ..Default::default()
        })),
        2 => Material::new(Look::Principled(Principled {
            base_color: color(i),
            metallic: 1.0,
            roughness: part(i, 5) * 0.6,
            anisotropic: part(i, 6).round() * 0.7,
            ..Default::default()
        })),
        3 => wood(part(i, 7) * 50.0),
        _ => rust(part(i, 7) * 50.0),
    };
    (0..count).map(one).collect()
}
