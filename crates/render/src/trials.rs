// SPDX-License-Identifier: GPL-3.0-or-later
//! Made-up subjects, for tests and for measuring a card: an easy one, and those that are bad for rays.

use std::sync::Arc;

use orrastra_field::{
    Bend, Contour, Ends, Operation, Pulled, Seam, SeamKind, Shape, ShapeKind, Spot, cross, dot, scale, sub, unit,
};

use crate::subject::{Form, Material, Rows, Subject, Sun, Thing, View};

fn shape(kind: ShapeKind) -> Arc<Shape> {
    Shape::new(kind, &"trial".into())
}

/// A block around its middle, from half its sides.
pub fn block(half: [f64; 3]) -> Arc<Shape> {
    pulled(Contour::Box, half)
}

/// A cut that goes all the way through what is `half` high.
fn hole(radius: f64, half: f64) -> Arc<Shape> {
    pulled(Contour::Circle, [radius, radius, 2.0 * half])
}

fn pulled(outline: Contour, [a, b, tall]: [f64; 3]) -> Arc<Shape> {
    shape(ShapeKind::Pulled(Pulled {
        at: [0.0; 3],
        degrees: [0.0; 3],
        outline,
        half: [a, b],
        tall,
        corner: Bend::default(),
        low: Bend::default(),
        high: Bend::default(),
        turn: 0.0,
        ends: Ends::Edged,
        wall: 0.0,
        names: vec![],
    }))
}

/// The same somewhere else, with its Z along `z` and its X as near to `x` as that allows.
fn put(of: Arc<Shape>, at: [f64; 3], z: [f64; 3], x: [f64; 3]) -> Arc<Shape> {
    let x = unit(sub(x, scale(z, dot(x, z))));
    let axes = [x, cross(z, x), z];
    shape(ShapeKind::Placed(Spot { at, size: 1.0, axes }, of))
}

/// The first without the others.
pub fn cut(a: Arc<Shape>, b: Vec<Arc<Shape>>) -> Arc<Shape> {
    shape(ShapeKind::Joined {
        a,
        b,
        how: Operation::Subtract,
        seam: Seam::SHARP,
    })
}

/// A part someone works on, about 2 m long: a plate with so many cuts, each made after the other. `moved`: how far the last one was moved.
pub fn part(cuts: u32, moved: f64) -> Arc<Shape> {
    let across = f64::from(cuts).sqrt().ceil();
    let apart = 2.0 / across;
    let mut made = block([1.0 + 0.5 * apart, 1.0 + 0.5 * apart, 0.1]);
    for i in 0..cuts {
        let [x, y] = [i % across as u32, i / across as u32].map(|k| (f64::from(k) + 0.5) * apart - 1.0);
        let at = [if i + 1 == cuts { x + moved } else { x }, y, 0.0];
        let size = [0.4, 0.3, 0.25][i as usize % 3] * apart;
        let what = if i % 2 == 0 {
            hole(size, 0.1)
        } else {
            block([size, 0.7 * size, 0.2])
        };
        // some have a seam, so that not all of them are one step
        let seam = match i % 4 {
            0 => Seam {
                kind: SeamKind::Chamfer,
                size: 0.1 * size,
                steps: 0,
            },
            1 => Seam {
                kind: SeamKind::Round,
                size: 0.2 * size,
                steps: 0,
            },
            _ => Seam::SHARP,
        };
        made = shape(ShapeKind::Joined {
            a: made,
            b: vec![put(what, at, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0])],
            how: Operation::Subtract,
            seam,
        });
    }
    made
}

/// A place that is seen from another.
pub fn within(place: &Rows, of: &Rows) -> Rows {
    std::array::from_fn(|r| {
        std::array::from_fn(|c| {
            (0..3).map(|k| place[r][k] * of[k][c]).sum::<f64>() + if c == 3 { place[r][3] } else { 0.0 }
        })
    })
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

pub const NOON: Sun = Sun {
    to: [0.5, -0.4, 0.8],
    light: [3.0, 2.9, 2.7],
    wide: 0.53,
};

/// So many of these shapes in their places, by their number.
pub fn subject(shapes: &[Arc<Shape>], places: &[(u32, Rows)], sun: Sun) -> Subject {
    let (mut all, mut things) = (vec![], vec![]);
    let shapes: Vec<Vec<_>> = shapes
        .iter()
        .map(|shape| {
            let one = |(form, places)| {
                all.push(form);
                (all.len() as u32 - 1, places)
            };
            Form::all_of(shape).into_iter().map(one).collect()
        })
        .collect();
    for (id, (shape, place)) in places.iter().enumerate() {
        for (form, own) in &shapes[*shape as usize] {
            things.extend(own.iter().map(|own| Thing {
                form: *form,
                place: within(place, own),
                material: *shape,
                id: id as u32,
            }));
        }
    }
    let color = |i: usize| [[0.6, 0.55, 0.5], [0.5, 0.35, 0.2], [0.3, 0.5, 0.3]][i % 3];
    Subject {
        forms: all,
        things,
        materials: (0..shapes.len()).map(|i| Material { color: color(i) }).collect(),
        sun: Some(sun),
        sky: [0.4, 0.5, 0.7],
    }
}

/// Blocks with a hole on a floor.
pub fn yard() -> (Subject, View) {
    let mut things = vec![(0, upright([0.0, 0.0, -0.1], 0.02))];
    for i in 0..40 {
        let at = [f64::from(i % 8) * 1.1 - 4.0, f64::from(i / 8) * 1.3 - 3.0, 0.3];
        things.push((1, upright(at, 0.001)));
    }
    let floor = block([500.0, 500.0, 5.0]);
    let brick = cut(block([300.0, 200.0, 300.0]), vec![hole(120.0, 300.0)]);
    let view = look([6.0, -9.0, 5.0], [0.0; 3], 0.45);
    (subject(&[floor, brick], &things, NOON), view)
}

/// A corridor of 100 m, seen from close beside one of its walls and along it.
pub fn corridor() -> (Subject, View) {
    let shell = cut(
        block([500.0, 12.0, 16.0]),
        vec![block([498.0, 9.0, 14.0]), hole(6.0, 16.0)],
    );
    let view = look([-49.0, -0.88, 0.0], [49.0, -0.895, 0.01], 0.4);
    (subject(&[shell], &[(0, upright([0.0; 3], 0.1))], NOON), view)
}

/// Plates on a wide floor, with the sun a twentieth of a degree above it.
pub fn low_sun() -> (Subject, View) {
    let mut things = vec![(0, upright([0.0, 0.0, -0.5], 0.1))];
    for i in 0..60 {
        let at = [f64::from(i % 10) * 7.0 - 32.0, f64::from(i / 10) * 9.0 - 20.0, 0.02];
        things.push((1, upright(at, 0.002)));
    }
    let floor = block([500.0, 500.0, 5.0]);
    let plate = cut(block([400.0, 300.0, 10.0]), vec![hole(100.0, 10.0)]);
    let sun = Sun {
        to: [1.0, 0.2, 0.0009],
        ..NOON
    };
    let view = look([-30.0, -38.0, 1.6], [0.0, 0.0, 0.0], 0.45);
    (subject(&[floor, plate], &things, sun), view)
}

/// So many plates one behind the other, each with a slot, and the eye looks through all the slots: rays through many boxes that hit
/// nothing.
pub fn slots(many: u32) -> (Subject, View) {
    let mut cuts = vec![block([15.0, 300.0, 60.0])];
    // holes around it, so that there is something to work out
    for i in 0..24 {
        let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / 24.0).sin_cos();
        let at = [0.0, 340.0 * cos, 340.0 * sin];
        cuts.push(put(hole(12.0, 10.0), at, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
    }
    let plate = cut(block([10.0, 400.0, 400.0]), cuts);
    let things: Vec<_> = (0..many)
        .map(|i| (0, upright([f64::from(i) * 0.2, 0.0, 0.0], 0.001)))
        .collect();
    let view = look([-1.0, 0.0, 0.0], [100.0, 0.02, 0.01], 0.35);
    (subject(&[plate], &things, NOON), view)
}

/// A crown of thin leaves.
pub fn leaves(many: u32) -> (Subject, View) {
    let off = |side: f64| {
        let at = [250.0 * side, 200.0, 0.0];
        put(block([500.0, 100.0, 5.0]), at, [0.0, 0.0, 1.0], [0.8, -0.6 * side, 0.0])
    };
    let leaf = cut(block([400.0, 150.0, 1.0]), vec![off(-1.0), off(1.0)]);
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
    (subject(&[leaf], &things.collect::<Vec<_>>(), NOON), view)
}
