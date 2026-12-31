// SPDX-License-Identifier: GPL-3.0-or-later
//! Made-up subjects, for tests and for measuring a card: an easy one, and those that are bad for rays.

use std::sync::Arc;

use anyhow::{Context, Result};
use orrastra_field::{Edge, Join, Outline, Place, Recipe, Solid, Step};

use crate::material::Material;
use crate::subject::{Form, Rows, Subject, Sun, Thing, View};

/// A block around its middle, from half its sides.
pub fn block(half: [f32; 3]) -> Solid {
    Solid {
        place: Place::on([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        outline: Outline::Box,
        half: [half[0], half[1]],
        corner: Edge::default(),
        low: -half[2],
        high: half[2],
        low_edge: Edge::default(),
        high_edge: Edge::default(),
        wall: 0.0,
        copies: 1,
        spacing: 0.0,
        block: false,
    }
}

pub fn recipe(solids: &[(Solid, Join)]) -> Recipe {
    let step = |&(solid, join): &(Solid, Join)| Step {
        solid,
        join,
        seam: Edge::default(),
    };
    Recipe {
        steps: solids.iter().map(step).collect(),
        ..Default::default()
    }
}

/// Not turned, with so many meters for each unit of the form.
pub fn upright(at: [f64; 3], size: f64) -> Rows {
    let one = |r, c| match c {
        3 => at[r],
        c if c == r => size,
        _ => 0.0,
    };
    std::array::from_fn(|r| std::array::from_fn(|c| one(r, c)))
}

/// Looks from one point to another. `half` is half the picture's height at distance 1.
pub fn look(at: [f64; 3], to: [f64; 3], half: f64) -> View {
    let unit = |v: [f64; 3]| v.map(|x| x / v.iter().map(|x| x * x).sum::<f64>().sqrt());
    let across = |a: [f64; 3], b: [f64; 3]| {
        let k = |i: usize, j: usize| a[i] * b[j] - a[j] * b[i];
        [k(1, 2), k(2, 0), k(0, 1)]
    };
    let back = unit(std::array::from_fn(|k| at[k] - to[k]));
    let right = unit(across([0.0, 0.0, 1.0], back));
    View {
        at,
        axes: [right, across(back, right), back],
        half,
        flat: None,
    }
}

const NOON: Sun = Sun {
    to: [0.5, -0.4, 0.8],
    light: [3.0, 2.9, 2.7],
    wide: 0.53,
};

fn subject(recipes: &[Recipe], things: Vec<(u32, Rows)>, sun: Sun) -> Result<Subject> {
    let forms = recipes
        .iter()
        .map(|r| Ok(Arc::new(Form::recipe(r, 12)?.context("an empty recipe")?)));
    let thing = |(id, (form, place)): (usize, (u32, Rows))| Thing {
        form,
        place,
        material: form,
        id: id as u32,
    };
    let color = |i: usize| [[0.6, 0.55, 0.5], [0.5, 0.35, 0.2], [0.3, 0.5, 0.3]][i % 3];
    Ok(Subject {
        forms: forms.collect::<Result<_>>()?,
        things: things.into_iter().enumerate().map(thing).collect(),
        materials: (0..recipes.len()).map(|i| Material::plain(color(i))).collect(),
        sun: Some(sun),
        sky: [0.4, 0.5, 0.7],
    })
}

/// A cut that goes all the way through what is `half` high.
fn hole(radius: f32, half: f32) -> Solid {
    Solid {
        outline: Outline::Circle,
        half: [radius, 0.0],
        low: -2.0 * half,
        high: 2.0 * half,
        ..block([0.0; 3])
    }
}

/// Blocks with a hole on a floor.
pub fn yard() -> Result<(Subject, View)> {
    let mut things = vec![(0, upright([0.0, 0.0, -0.1], 0.02))];
    for i in 0..40 {
        let at = [f64::from(i % 8) * 1.1 - 4.0, f64::from(i / 8) * 1.3 - 3.0, 0.3];
        things.push((1, upright(at, 0.001)));
    }
    let floor = recipe(&[(block([500.0, 500.0, 5.0]), Join::Add)]);
    let brick = recipe(&[
        (block([300.0, 200.0, 300.0]), Join::Add),
        (hole(120.0, 300.0), Join::Cut),
    ]);
    let view = look([6.0, -9.0, 5.0], [0.0; 3], 0.45);
    Ok((subject(&[floor, brick], things, NOON)?, view))
}

/// A corridor of 100 m, seen from close beside one of its walls and along it.
pub fn corridor() -> Result<(Subject, View)> {
    let inside = Solid {
        low: -14.0,
        high: 14.0,
        ..block([498.0, 9.0, 0.0])
    };
    let shell = recipe(&[
        (block([500.0, 12.0, 16.0]), Join::Add),
        (inside, Join::Cut),
        (hole(6.0, 16.0), Join::Cut),
    ]);
    let view = look([-49.0, -0.88, 0.0], [49.0, -0.895, 0.01], 0.4);
    Ok((subject(&[shell], vec![(0, upright([0.0; 3], 0.1))], NOON)?, view))
}

/// Plates on a wide floor, with the sun a twentieth of a degree above it.
pub fn low_sun() -> Result<(Subject, View)> {
    let mut things = vec![(0, upright([0.0, 0.0, -0.5], 0.1))];
    for i in 0..60 {
        let at = [f64::from(i % 10) * 7.0 - 32.0, f64::from(i / 10) * 9.0 - 20.0, 0.02];
        things.push((1, upright(at, 0.002)));
    }
    let floor = recipe(&[(block([500.0, 500.0, 5.0]), Join::Add)]);
    let plate = recipe(&[(block([400.0, 300.0, 10.0]), Join::Add), (hole(100.0, 10.0), Join::Cut)]);
    let sun = Sun {
        to: [1.0, 0.2, 0.0009],
        ..NOON
    };
    let view = look([-30.0, -38.0, 1.6], [0.0, 0.0, 0.0], 0.45);
    Ok((subject(&[floor, plate], things, sun)?, view))
}

/// So many plates one behind the other, each with a slot, and the eye looks through all the slots: rays through many boxes that hit
/// nothing.
pub fn slots(many: u32) -> Result<(Subject, View)> {
    let slot = block([15.0, 300.0, 60.0]);
    let mut steps = vec![(block([10.0, 400.0, 400.0]), Join::Add), (slot, Join::Cut)];
    // holes around it, so that there is something to work out
    for i in 0..24 {
        let turn = i as f32 * std::f32::consts::TAU / 24.0;
        let mut hole = hole(12.0, 10.0);
        hole.place = Place::on(
            [0.0, 340.0 * turn.cos(), 340.0 * turn.sin()],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        );
        steps.push((hole, Join::Cut));
    }
    let things = (0..many)
        .map(|i| (0, upright([f64::from(i) * 0.2, 0.0, 0.0], 0.001)))
        .collect();
    let view = look([-1.0, 0.0, 0.0], [100.0, 0.02, 0.01], 0.35);
    Ok((subject(&[recipe(&steps)], things, NOON)?, view))
}

/// A crown of thin leaves.
pub fn leaves(many: u32) -> Result<(Subject, View)> {
    let mut leaf = vec![(block([400.0, 150.0, 1.0]), Join::Add)];
    for side in [-1.0, 1.0] {
        let mut off = block([500.0, 100.0, 5.0]);
        off.place = Place::on([250.0 * side, 200.0, 0.0], [0.0, 0.0, 1.0], [0.8, -0.6 * side, 0.0]);
        leaf.push((off, Join::Cut));
    }
    // comes from chance, and is always the same
    let some = |i: u32| {
        let x = i.wrapping_mul(0x9E37_79B9);
        f64::from((x ^ (x >> 15)).wrapping_mul(0x85EB_CA6B) >> 8) / f64::from(1 << 24)
    };
    let things = (0..many).map(|i| {
        let at: [f64; 3] = std::array::from_fn(|k| (some(6 * i + k as u32) - 0.5) * [3.0, 3.0, 2.0][k]);
        let (a, b) = (some(6 * i + 3) * std::f64::consts::TAU, some(6 * i + 4) * 1.2);
        let ((sa, ca), (sb, cb)) = (a.sin_cos(), b.sin_cos());
        let turn = [[ca, -sa * cb, sa * sb], [sa, ca * cb, -ca * sb], [0.0, sb, cb]];
        let row = |r: usize| [turn[r][0] * 1.5e-4, turn[r][1] * 1.5e-4, turn[r][2] * 1.5e-4, at[r]];
        (0, std::array::from_fn(row))
    });
    let view = look([4.0, -4.0, 0.5], [0.0; 3], 0.35);
    Ok((subject(&[recipe(&leaf)], things.collect(), NOON)?, view))
}
