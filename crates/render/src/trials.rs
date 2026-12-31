// SPDX-License-Identifier: GPL-3.0-or-later
//! Made-up subjects, for tests and for measuring a card: an easy one, and those that are bad for rays.

use std::sync::Arc;

use anyhow::{Context, Result};
use orrastra_field::{Edge, Join, Outline, Place, Recipe, Solid, Step, Tree, V3};

use crate::plain::{Plain, Point};
use crate::subject::{Form, Kind, Material, Rows, Subject, Sun, Thing, View};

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

/// Triangles, lines or dots, by the points of each. A point has a facing or none.
pub fn plain<const EACH: usize>(
    kind: fn(Plain) -> Kind,
    points: &[(V3, Option<V3>)],
    corners: &[[u32; EACH]],
) -> Result<Form> {
    let points: Vec<Point> = points.iter().map(|(at, up)| Point::new(*at, *up)).collect();
    let boxes = corners.iter().map(|all| {
        let all = all.iter().map(|c| points[*c as usize].at);
        all.fold([[f32::MAX; 3], [f32::MIN; 3]], |[low, high], p| {
            [
                std::array::from_fn(|k| low[k].min(p[k])),
                std::array::from_fn(|k| high[k].max(p[k])),
            ]
        })
    });
    let tree = Tree::new(&boxes.collect::<Vec<_>>(), &|| Ok(()))?;
    Form::plain(kind, &points, corners.as_flattened(), &tree)?.context("nothing of it")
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
        materials: (0..recipes.len()).map(|i| Material { color: color(i) }).collect(),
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
pub fn rows(forms: Vec<Form>) -> Result<(Subject, View)> {
    let floor = recipe(&[(block([500.0, 500.0, 5.0]), Join::Add)]);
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
    let mut subject = subject(&[floor], things, NOON)?;
    let many = forms.len() as u32;
    for form in forms {
        subject.forms.push(Arc::new(form));
        subject.materials.push(Material { color: [0.7, 0.4, 0.3] });
    }
    for (i, thing) in subject.things[1..].iter_mut().enumerate() {
        thing.form = 1 + i as u32 % many;
        thing.material = thing.form;
    }
    Ok((subject, view))
}

/// Triangles, lines and dots beside recipes.
pub fn mixed() -> Result<(Subject, View)> {
    let brick = recipe(&[(block([300.0, 200.0, 300.0]), Join::Add)]);
    rows(vec![
        Form::recipe(&brick, 4)?.context("nothing of it")?,
        ball(300.0, 9, true)?,
        ball(300.0, 9, false)?,
        coil(150)?,
        cloud(150)?,
    ])
}

/// Comes from chance, and is always the same: from 0 to 1.
pub fn some(i: u32) -> f64 {
    let x = i.wrapping_mul(0x9E37_79B9);
    f64::from((x ^ (x >> 15)).wrapping_mul(0x85EB_CA6B) >> 8) / f64::from(1 << 24)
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
