// SPDX-License-Identifier: GPL-3.0-or-later
//! Made-up subjects, for tests and for measuring a card: an easy one, and those that are bad for rays.

pub mod looks;

use std::sync::Arc;

use anyhow::{Context, Result};
use orrastra_field::{
    Bend, Contour, Ends, Lean, Operation, Pulled, Seam, SeamKind, Shape, ShapeKind, Spot, V3, cross, dot, scale, sub,
    unit,
};

use crate::View;
use crate::lights::{Lamp, LampKind};
use crate::material::Material;
use crate::plain::{Plain, Point};
use crate::subject::{Form, Kind, Rows, Subject, Thing};

fn shape(kind: ShapeKind) -> Arc<Shape> {
    Shape::new(kind, &"trial".into())
}

/// A block around its middle, from half its sides.
pub fn block(half: [f64; 3]) -> Arc<Shape> {
    pulled(Contour::Box, half, Bend::default())
}

/// A ball, as a block whose edges are all round.
pub fn round(radius: f64) -> Arc<Shape> {
    let bend = Bend {
        size: radius,
        flat: false,
    };
    let ShapeKind::Pulled(of) = &pulled(Contour::Box, [radius; 3], bend).kind else {
        unreachable!("it was made just now")
    };
    shape(ShapeKind::Pulled(Pulled {
        low: bend,
        high: bend,
        ..of.clone()
    }))
}

/// A cut that goes all the way through what is `half` high.
pub fn hole(radius: f64, half: f64) -> Arc<Shape> {
    pulled(Contour::Circle, [radius, radius, 2.0 * half], Bend::default())
}

fn pulled(outline: Contour, [a, b, tall]: [f64; 3], corner: Bend) -> Arc<Shape> {
    shape(ShapeKind::Pulled(Pulled {
        at: [0.0; 3],
        degrees: [0.0; 3],
        off: [0.0; 3],
        outline,
        half: [a, b],
        tall,
        corner,
        low: Bend::default(),
        high: Bend::default(),
        turn: 0.0,
        lean: Lean::default(),
        ends: Ends::Edged,
        wall: 0.0,
        names: vec![],
        points: vec![],
        along: 2,
    }))
}

/// The same somewhere else, with its Z along `z` and its X as near to `x` as that allows.
pub fn put(of: Arc<Shape>, at: [f64; 3], z: [f64; 3], x: [f64; 3]) -> Arc<Shape> {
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

/// Triangles, lines or dots, by the points of each. A point has a facing or none.
pub fn plain<const EACH: usize>(
    kind: fn(Plain) -> Kind,
    points: &[(V3, Option<V3>)],
    corners: &[[u32; EACH]],
) -> Result<Form> {
    let points: Vec<Point> = points.iter().map(|(at, up)| Point::new(*at, *up)).collect();
    Form::plain(kind, &points, corners)?.context("nothing of it")
}

/// A ball of triangles, `around` of them from one side to the other.
pub fn ball(radius: f32, around: u32, smooth: bool) -> Result<Form> {
    let (wide, high) = (2 * around, around);
    let mut points = vec![];
    for i in 0..=high {
        for k in 0..wide {
            let (up, turn) = (
                std::f32::consts::PI * i as f32 / high as f32,
                std::f32::consts::TAU * k as f32 / wide as f32,
            );
            let way = [up.sin() * turn.cos(), up.sin() * turn.sin(), up.cos()];
            points.push((way.map(|x| x * radius), smooth.then_some(way)));
        }
    }
    let mut corners = vec![];
    for i in 0..high {
        for k in 0..wide {
            let at = |i: u32, k: u32| i * wide + k % wide;
            // at its two ends there is only one point
            if i > 0 {
                corners.push([at(i, k), at(i + 1, k), at(i, k + 1)]);
            }
            if i + 1 < high {
                corners.push([at(i, k + 1), at(i + 1, k), at(i + 1, k + 1)]);
            }
        }
    }
    // all points at an end are the same one
    corners.iter_mut().flatten().for_each(|c| {
        if *c < wide {
            *c = 0;
        } else if *c >= high * wide {
            *c = high * wide;
        }
    });
    plain(Kind::Triangles, &points, &corners)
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
    View::plain(at, [right, across(back, right), back], half)
}

pub const NOON: Lamp = Lamp {
    light: [3.0, 2.9, 2.7],
    kind: LampKind::Sun {
        to: [0.5, -0.4, 0.8],
        wide: 0.53,
    },
};

/// So many of these shapes in their places, by their number.
pub fn subject(shapes: &[Arc<Shape>], places: &[(u32, Rows)], sun: Lamp) -> Subject {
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
                object: 0,
            }));
        }
    }
    let color = |i: usize| [[0.6, 0.55, 0.5], [0.5, 0.35, 0.2], [0.3, 0.5, 0.3]][i % 3];
    Subject {
        forms: all,
        things,
        materials: (0..shapes.len()).map(|i| Material::plain(color(i))).collect(),
        lamps: vec![sun],
        sky: [0.4, 0.5, 0.7],
        ..Default::default()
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
    let sun = Lamp {
        kind: LampKind::Sun {
            to: [1.0, 0.2, 0.0009],
            wide: 0.53,
        },
        ..NOON
    };
    let view = look([-30.0, -38.0, 1.6], [0.0, 0.0, 0.0], 0.45);
    (subject(&[floor, plate], &things, sun), view)
}

/// A line wound up in so many pieces, each a sixteenth of a turn long. With many, hundreds lie in the thickness of one.
pub fn coil(many: u32) -> Result<Form> {
    let at = |i: u32| {
        let turn = i as f32 * 0.4;
        let up = 500.0 * i as f32 / many as f32 - 250.0;
        [250.0 * turn.cos(), 250.0 * turn.sin(), up]
    };
    let line: Vec<_> = (0..many).map(|i| (at(i), None)).collect();
    let ends: Vec<_> = (0..many - 1).map(|i| [i, i + 1]).collect();
    plain(Kind::Lines, &line, &ends)
}

/// Fur on a ball: so many strands of 50 short pieces.
pub fn strands(many: u32) -> Result<Form> {
    let (mut points, mut ends) = (vec![], vec![]);
    for i in 0..many {
        let up = 2.0 * some(3 * i) as f32 - 1.0;
        let (turn, wide) = (some(3 * i + 1) as f32 * std::f32::consts::TAU, (1.0 - up * up).sqrt());
        let way = [wide * turn.cos(), wide * turn.sin(), up];
        for k in 0..=50 {
            let (far, bend) = (200.0 + 2.0 * k as f32, 0.02 * (k * k) as f32);
            let mut at = way.map(|x| x * far);
            at[0] += 6.0 * (0.3 * k as f32 + turn).sin();
            at[2] -= bend;
            if k > 0 {
                ends.push([points.len() as u32 - 1, points.len() as u32]);
            }
            points.push((at, None));
        }
    }
    plain(Kind::Lines, &points, &ends)
}

/// So many dots in a block.
pub fn cloud(many: u32) -> Result<Form> {
    let at = |i| std::array::from_fn(|k| 500.0 * some(3 * i + k as u32) as f32 - 250.0);
    let points: Vec<_> = (0..many).map(|i| (at(i), None)).collect();
    plain(Kind::Dots, &points, &(0..many).map(|i| [i]).collect::<Vec<_>>())
}

/// These forms in turn, thirty in all, on a floor: turned, stretched and mirrored a little more each time.
pub fn rows(forms: Vec<Form>) -> (Subject, View) {
    let floor = block([500.0, 500.0, 5.0]);
    let mut things = vec![(0, upright([0.0, 0.0, -0.1], 0.02))];
    for i in 0..30 {
        let at = [f64::from(i % 6) * 1.4 - 3.5, f64::from(i / 6) * 1.5 - 3.0, 0.3];
        let mut place = upright(at, 0.001);
        let (sin, cos) = (f64::from(i) * 0.7).sin_cos();
        let size = 0.001 * (1.0 + 0.02 * f64::from(i)) * if i % 4 == 3 { -1.0 } else { 1.0 };
        (place[0][0], place[0][1]) = (cos * size, -sin * 0.001);
        (place[1][0], place[1][1]) = (sin * size, cos * 0.001);
        things.push((0, place));
    }
    let view = look([5.0, -7.5, 3.0], [0.0, 0.0, 0.2], 0.4);
    let mut subject = subject(&[floor], &things, NOON);
    let many = forms.len() as u32;
    for form in forms {
        subject.forms.push(Arc::new(form));
        subject.materials.push(Material::plain([0.7, 0.4, 0.3]));
    }
    for (i, thing) in subject.things[1..].iter_mut().enumerate() {
        thing.form = 1 + i as u32 % many;
        thing.material = thing.form;
    }
    (subject, view)
}

/// Triangles, lines and dots beside recipes.
pub fn mixed() -> Result<(Subject, View)> {
    let (brick, _) = Form::all_of(&block([300.0, 200.0, 300.0])).remove(0);
    Ok(rows(vec![
        Form::clone(&brick),
        ball(300.0, 9, true)?,
        ball(300.0, 9, false)?,
        coil(150)?,
        cloud(150)?,
    ]))
}

/// So many lamps between two corners of a box, of all kinds but suns: up to 4 watts each, most of them dim. Flat ones and spots look down
/// or aside.
pub fn lamps(many: u32, low: [f64; 3], high: [f64; 3]) -> Vec<Lamp> {
    let one = |i: u32| {
        let some = |k: u32| some(8 * i + k);
        let at = std::array::from_fn(|k| low[k] + (high[k] - low[k]) * some(k as u32));
        let (turn, up) = (some(3) * std::f64::consts::TAU, some(4) * std::f64::consts::FRAC_PI_2);
        let ((sin, cos), (up_sin, up_cos)) = (turn.sin_cos(), up.sin_cos());
        let kind = match i % 4 {
            0 => LampKind::Point {
                at,
                radius: 0.05 * some(6),
            },
            1 => LampKind::Spot {
                at,
                radius: 0.02,
                way: [cos * up_cos, sin * up_cos, -up_sin],
                wide: 60.0 + 100.0 * some(6),
                blend: 1.0,
            },
            _ => LampKind::Area {
                at,
                axes: [[-sin, cos, 0.0], [-cos * up_sin, -sin * up_sin, up_cos]],
                size: [0.2, 0.1],
                round: i % 4 == 3,
                spread: 180.0,
            },
        };
        let strong = 4.0 * some(7).powi(3) as f32;
        Lamp {
            light: [strong, 0.5 * strong, if i.is_multiple_of(7) { strong } else { 0.0 }],
            kind,
        }
    };
    (0..many).map(one).collect()
}

/// Comes from chance, and is always the same: from 0 to 1.
pub fn some(i: u32) -> f64 {
    let x = i.wrapping_mul(0x9E37_79B9);
    f64::from((x ^ (x >> 15)).wrapping_mul(0x85EB_CA6B) >> 8) / f64::from(1 << 24)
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

/// Upright plates of materials on a table, with the sun and the sky before them.
pub fn plates(materials: Vec<Material>) -> (Subject, View) {
    let many = materials.len();
    let round = Bend {
        size: 6.0,
        ..Default::default()
    };
    let plate = pulled(Contour::Box, [240.0, 8.0, 240.0], round);
    let mut things = vec![(0, upright([0.0, 0.0, -0.26], 0.001))];
    for i in 0..many {
        let x = (i as f64 - (many as f64 - 1.0) / 2.0) * 0.54;
        things.push((1, upright([x, 0.0, 0.0], 0.001)));
    }
    let mut subject = subject(&[block([3000.0, 1000.0, 20.0]), plate], &things, NOON);
    subject.materials = vec![Material::plain([0.35, 0.33, 0.3])];
    subject.materials.extend(materials);
    for thing in &mut subject.things {
        thing.material = thing.id;
    }
    let half = 0.24 * many as f64 / 1.6;
    (subject, look([0.25, -1.6, 0.35], [0.0, 0.0, -0.03], half))
}

/// A room with no way out, lit by its ceiling, and shelves of blocks in it.
pub fn closed_room(materials: Vec<Material>, blocks: u32) -> (Subject, View) {
    let shell = cut(block([2200.0, 2200.0, 1700.0]), vec![block([2000.0, 2000.0, 1500.0])]);
    let (brick, lamp) = (block([90.0; 3]), block([900.0, 900.0, 10.0]));
    let mut things = vec![(0, upright([0.0; 3], 0.001)), (2, upright([0.0, 0.0, 1.45], 0.001))];
    for i in 0..blocks {
        let (x, y, z) = (i % 14, i / 14 % 6, i / 84);
        let at = [
            f64::from(x) * 0.27 - 1.75,
            f64::from(y) * 0.45 - 0.6,
            f64::from(z) * 0.3 - 1.3,
        ];
        things.push((1, upright(at, 0.001)));
    }
    let mut subject = subject(&[shell, brick, lamp], &things, NOON);
    subject.lamps = vec![];
    let mut glows = Material::plain([0.0; 3]);
    if let crate::Look::Principled(p) = &mut glows.look {
        p.emission_strength = 4.0;
    }
    let many = materials.len() as u32;
    subject.materials = materials;
    subject.materials.push(glows);
    for thing in &mut subject.things {
        thing.material = if thing.id == 1 { many } else { thing.id % many };
    }
    (subject, look([1.7, -1.85, 0.6], [-0.4, 1.0, -1.0], 0.6))
}
