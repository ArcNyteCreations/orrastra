// SPDX-License-Identifier: GPL-3.0-or-later
//! Made-up materials: two looks as the owner picked them, and costly ones to measure a card with.

use orrastra_field::V3;
use orrastra_geometry::{Formula, Fractal, Math, MathTwo, RowMath, ValueKind};

use crate::material::{Look, Material, Principled, Relief, Slot};

fn place() -> Formula {
    Formula::attribute("sh_own", ValueKind::Vector, [0.0; 3])
}

fn color(c: V3) -> Formula {
    Formula::fixed(&c.map(f64::from), ValueKind::Color)
}

/// About -1 to 1, with so many waves in a meter.
fn noise(place: &Formula, scale: V3, octaves: u32, offset: f32) -> Formula {
    let at = place * Formula::vector(scale.map(f64::from)) + f64::from(offset);
    let layers = [f64::from(octaves) - 1.0, 0.5, 2.0, 0.0, 0.0, 0.0].map(Formula::number);
    let from: Vec<&Formula> = layers.iter().chain([&at]).collect();
    Formula::rows(RowMath::Noise(Fractal::Fbm, false), &from, ValueKind::Number)
}

fn relief(scale: V3, octaves: u32, offset: f32, high: f32) -> Relief {
    Relief {
        place: place(),
        scale,
        offset: [offset; 3],
        octaves,
        roughness: 0.5,
        high,
    }
}

/// From 0 at `from` to 1 at `to`, gently.
fn smooth(x: &Formula, from: f64, to: f64) -> Formula {
    let t = ((x - from) / (to - from)).max(0.0).min(1.0);
    &t * &t * (3.0 - &t * 2.0)
}

fn mix(a: impl Into<Formula>, b: impl Into<Formula>, share: &Formula) -> Formula {
    let a = a.into();
    &a + (b.into() - &a) * share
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
    m.set(Slot::TANGENT, Formula::vector([1.0, 0.0, 0.0]));
    for (offset, across, high) in [(1.0, 4600.0, 1.05e-5), (5.0, 1900.0, 1.4e-5), (9.0, 9000.0, 0.7e-5)] {
        m.reliefs
            .push(relief([across * 0.012, across, across], 1, offset, high));
    }
    m
}

/// A window with paint sprayed on it: where the paint is thin more light comes through. The spray thins out away from the middle.
pub fn painted_window(paint: V3) -> Material {
    let mut m = Material::new(Look::Principled(Principled {
        thin_wall: true,
        base_color: paint,
        roughness: 0.35,
        subsurface_weight: 1.0,
        ..Default::default()
    }));
    let place = place();
    let [x, _, z] = place.picks();
    let around = (&x * &x + &z * &z).math(Math::Root);
    let edge = around + noise(&place, [12.0; 3], 4, 3.0) * 0.06;
    // 1 where it is thick, 0 where there is none
    let drops = smooth(&noise(&place, [260.0; 3], 2, 8.0), 0.05, 0.3) * smooth(&edge, 0.27, 0.13);
    let thick = smooth(&edge, 0.21, 0.04).max(drops);
    // through it comes what is left of red after so much paint
    let through = (&thick * (-1.6 * (0.35 + 2.6 * (1.0 - f64::from(paint[0]))))).math(Math::Exponent);
    // paint sends on half of what goes into it, and gives back the other half; the clear part is glass
    let clear = smooth(&thick, 0.06, 0.0);
    m.set(Slot::SUBSURFACE_ANISOTROPY, 1.0 - (1.0 - through) * 1.4);
    m.set(
        Slot::BASE_COLOR,
        mix(color(paint.map(|c| c.max(0.02))), color([0.96, 0.97, 0.96]), &clear),
    );
    m.set(Slot::ROUGHNESS, mix(0.35, 0.0, &clear));
    m.set(Slot::TRANSMISSION, clear);
    m
}

/// Paint that rust breaks through: about as much as a graph of 60 nodes.
pub fn rust(offset: f32) -> Material {
    let mut m = Material::new(Look::Principled(Principled::default()));
    let place = place();
    let fine = noise(&place, [41.0; 3], 4, offset + 2.0);
    let grain = noise(&place, [370.0; 3], 3, offset + 4.0);
    let where_ = noise(&place, [3.0; 3], 6, offset) + &fine * 0.25;
    let rusty = smooth(&where_, 0.0, 0.12);
    let border = smooth(&where_, -0.06, 0.02);
    let paint = mix(color([0.05, 0.16, 0.22]), color([0.08, 0.22, 0.28]), &fine);
    let rust = mix(
        color([0.16, 0.05, 0.015]),
        color([0.42, 0.16, 0.05]),
        &smooth(&grain, -0.3, 0.4),
    );
    let bare = mix(color([0.35, 0.33, 0.3]), color([0.5, 0.48, 0.45]), &grain);
    let looks = mix(mix(paint, bare, &border), rust, &rusty);
    // water ran down it and left lines, and dust lies in what is deep
    let runs = smooth(&noise(&place, [24.0, 24.0, 1.1], 4, offset + 8.0), 0.1, 0.4);
    let runs = runs * smooth(&where_, -0.3, 0.0) * 0.6;
    let dust = smooth(&noise(&place, [9.0; 3], 5, offset + 10.0), 0.1, 0.6) * 0.6;
    let looks = mix(
        mix(looks, color([0.2, 0.09, 0.04]), &runs),
        color([0.32, 0.29, 0.25]),
        &dust,
    );
    m.set(Slot::BASE_COLOR, looks);
    m.set(
        Slot::ROUGHNESS,
        mix(mix(mix(0.25, 0.95, &rusty), 0.95, &dust), 0.95, &runs),
    );
    m.set(Slot::METALLIC, border * (1.0 - rusty));
    m.set(Slot::COAT, smooth(&where_, 0.02, -0.06));
    m.reliefs.push(relief([160.0; 3], 4, offset + 6.0, 0.0004));
    m
}

/// Planed wood, its rings around the x axis.
pub fn wood(offset: f32) -> Material {
    let mut m = Material::new(Look::Principled(Principled {
        roughness: 0.45,
        ..Default::default()
    }));
    let place = place();
    let [x, y, z] = place.picks();
    let ring = (&y * &y + &z * &z).with(MathTwo::Power, 0.5) + noise(&place, [0.8, 4.0, 4.0], 3, offset) * 0.03;
    let rings = noise(
        &Formula::join([x, ring, 0.0.into()]),
        [0.3, 120.0, 0.0],
        2,
        offset + 1.0,
    );
    let pores = smooth(&noise(&place, [30.0, 1100.0, 1100.0], 2, offset + 3.0), 0.15, 0.5);
    let looks = mix(
        color([0.50, 0.29, 0.13]),
        color([0.23, 0.11, 0.04]),
        &smooth(&rings, -0.2, 0.35),
    );
    m.set(Slot::BASE_COLOR, mix(looks, color([0.12, 0.05, 0.02]), &pores));
    m.reliefs.push(relief([25.0, 900.0, 900.0], 3, offset, 0.00003));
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

/// As much as a material may cost at one place: reliefs, each the finest there is.
pub fn heaviest() -> Material {
    let mut m = Material::plain([0.5; 3]);
    m.reliefs = vec![relief([3.0; 3], 8, 1.0, 1.0e-6); 980];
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
