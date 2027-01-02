// SPDX-License-Identifier: GPL-3.0-or-later
//! Points, faces and curves made from nothing, or round something.

use std::f64::consts::{PI, TAU};

use anyhow::{Result, ensure};
use orrastra_field::cross;
use orrastra_geometry::vector::{dot, plus, unit};
use orrastra_geometry::{Bench, Column, Cuts, Domain, Faces, Formula, Geometry, ValueKind};

use super::P3;
use super::hull::hull;
use crate::{Call, Data};

/// Points and faces that are all in memory, `closed` for faces, not for curves.
pub(crate) fn built(bench: &Bench, place: &[P3], faces: &[impl AsRef<[usize]>], closed: bool) -> Result<Geometry> {
    let [points, corners, sides] =
        [place.len(), faces.iter().map(|f| f.as_ref().len()).sum(), faces.len()].map(|many| Cuts::even(many as u64));
    let place = Column::from_vec(bench, &points, 3, place.iter().flatten().map(|x| *x as f32).collect())?;
    let start = faces.iter().scan(0i64, |sum, face| {
        *sum += face.as_ref().len() as i64;
        Some(*sum - face.as_ref().len() as i64)
    });
    let build = Faces {
        start: Column::from_vec(bench, &sides, 1, start.collect())?,
        point: Column::from_vec(
            bench,
            &corners,
            1,
            faces.iter().flat_map(|f| f.as_ref()).map(|p| *p as i64).collect(),
        )?,
        closed: Column::from_vec(bench, &sides, 1, vec![u8::from(closed); faces.len()])?,
    };
    Ok(Geometry::points(place, points).with_faces(build, corners, sides))
}

pub(super) fn ball(call: &Call) -> Result<Vec<Data>> {
    let [rings, round] = ["rows", "columns"].map(|id| call.number(id) as u64);
    let (radius, center) = (call.number("radius"), call.numbers::<3>("center"));
    let points = (rings - 1) * round + 2;
    let way = move |i: u64| match i {
        0 => [0.0, 0.0, 1.0],
        i if i == points - 1 => [0.0, 0.0, -1.0],
        i => {
            let down = PI * ((i - 1) / round + 1) as f64 / rings as f64;
            let turn = TAU * ((i - 1) % round) as f64 / round as f64;
            [
                libm::sin(down) * libm::cos(turn),
                libm::sin(down) * libm::sin(turn),
                libm::cos(down),
            ]
        }
    };
    let cuts = Cuts::even(points);
    let column = |size: f64, center: P3| {
        Column::make(call.bench, &cuts, 3, move |all| {
            Ok(all.flat_map(|i| plus(center, way(i), size).map(|x| x as f32)).collect())
        })
    };
    let mut made = Geometry::points(column(radius, center)?, cuts.clone());
    made.points.set("N", column(1.0, [0.0; 3])?);
    // triangles at both ends, and rings of four corners between them
    let (corners, sides) = (Cuts::even((4 * (rings - 2) + 6) * round), Cuts::even(rings * round));
    let start = move |face: u64| {
        3 * face.min(round)
            + 4 * (face.clamp(round, (rings - 1) * round) - round)
            + 3 * (face.max((rings - 1) * round) - (rings - 1) * round)
    };
    let corner = move |c: u64| {
        let face = match c {
            c if c < 3 * round => c / 3,
            c if c < start((rings - 1) * round) => round + (c - 3 * round) / 4,
            c => (rings - 1) * round + (c - start((rings - 1) * round)) / 3,
        };
        let (row, j, k) = (face / round, face % round, (c - start(face)) as usize);
        let (a, b) = (
            1 + row.max(1) * round - round + j,
            1 + row.max(1) * round - round + (j + 1) % round,
        );
        match row {
            0 => [0, a, b][k],
            row if row == rings - 1 => [b, a, points - 1][k],
            _ => [a, a + round, b + round, b][k],
        }
    };
    let build = Faces {
        point: Column::make(call.bench, &corners, 1, move |all| {
            Ok(all.map(|c| corner(c) as i64).collect())
        })?,
        start: Column::make(call.bench, &sides, 1, move |all| {
            Ok(all.map(|f| start(f) as i64).collect())
        })?,
        closed: Column::make(call.bench, &sides, 1, |all| Ok(all.map(|_| 1u8).collect()))?,
    };
    Ok(vec![made.with_faces(build, corners, sides).into()])
}

/// A curve with `u`, from 0 at its start to 1 at its end.
pub(super) fn curve(call: &Call) -> Result<Vec<Data>> {
    let (many, shape) = (call.number("points") as u64, call.word("shape").to_string());
    let [outer, inner, height, turns, start] =
        ["radius", "inner", "height", "turns", "start"].map(|id| call.number(id));
    let (at, axis) = (call.numbers::<3>("position"), call.numbers::<3>("axis"));
    ensure!(dot(axis, axis) > 1e-18, "The axis can't be (0, 0, 0)");
    let z = unit(axis, axis);
    let side = if z[2].abs() < 0.999 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x = unit(cross(side, z), side);
    let y = cross(z, x);
    let tips = turns.round_ties_even().max(2.0);
    let round = if matches!(&*shape, "spiral" | "helix") {
        turns
    } else {
        1.0
    };
    let place = move |i: u64| {
        let s = i as f64 / (many - 1) as f64;
        let far = match &*shape {
            "spiral" | "helix" => outer + (inner - outer) * s,
            "star" => inner + (outer - inner) * (1.0 - 2.0 * (s * tips).fract()).abs(),
            _ => outer,
        };
        let turn = TAU * round * s + start.to_radians();
        let flat = plus(plus(at, x, far * libm::cos(turn)), y, far * libm::sin(turn));
        plus(flat, z, if shape == "helix" { height * s } else { 0.0 })
    };
    let (cuts, one) = (Cuts::even(many), Cuts::even(1));
    let points = Column::make(call.bench, &cuts, 3, move |all| {
        Ok(all.flat_map(|i| place(i).map(|x| x as f32)).collect())
    })?;
    let mut made = Geometry::points(points, cuts.clone());
    let along = Column::make(call.bench, &cuts, 1, move |all| {
        Ok(all.map(|i| (i as f64 / (many - 1) as f64) as f32).collect())
    })?;
    made.points.set("u", along);
    let build = Faces {
        point: Column::make(call.bench, &cuts, 1, |all| Ok(all.map(|i| i as i64).collect()))?,
        start: Column::from_vec(call.bench, &one, 1, vec![0i64])?,
        closed: Column::from_vec(call.bench, &one, 1, vec![0u8])?,
    };
    Ok(vec![made.with_faces(build, cuts, one).into()])
}

/// Four corners flat on the ground, as a closed curve or a face.
pub(super) fn four(call: &Call) -> Result<Vec<Data>> {
    let [w, h, t] = ["width", "height", "top"].map(|id| call.number(id) / 2.0);
    let along = call.number("offset");
    let corners = match call.word("shape") {
        "parallelogram" => {
            let o = along / 2.0;
            [[w + o, h], [-w + o, h], [-w - o, -h], [w - o, -h]]
        }
        "trapezoid" => [[t + along, h], [-t + along, h], [-w, -h], [w, -h]],
        "kite" => [[0.0, 2.0 * t], [-w, 0.0], [0.0, -2.0 * h], [w, 0.0]],
        _ => [[w, h], [-w, h], [-w, -h], [w, -h]],
    };
    let place = corners.map(|[x, y]| [x, y, 0.0]);
    let filled = call.on("filled");
    let line: &[usize] = if filled { &[0, 1, 2, 3] } else { &[0, 1, 2, 3, 0] };
    Ok(vec![built(call.bench, &place, &[line], filled)?.into()])
}

/// The box round everything, and its two far corners.
pub(super) fn around(call: &Call) -> Result<Vec<Data>> {
    let of = call.with_copies("geometry")?;
    let vector = |p: P3| Data::Value(Formula::vector(p));
    let Some(found) = of.bounds(call.bench)? else {
        return Ok(vec![Geometry::empty().into(), vector([0.0; 3]), vector([0.0; 3])]);
    };
    let [mut low, mut high] = found.map(|p| p.map(f64::from));
    if call.on("radius") && of.points.get("pscale").is_some() {
        let read = |name: &str, kind| Formula::attribute(name, kind, [0.0; 3]);
        let columns = [read("P", ValueKind::Vector), read("pscale", ValueKind::Number)];
        let boxes = of.worked_out(call.bench, Domain::Point, &columns, |_, made| {
            let balls = made[0].as_chunks::<3>().0.iter().zip(&made[1]);
            Ok(balls.fold([[f32::MAX; 3], [f32::MIN; 3]], |[low, high], (p, size)| {
                [
                    std::array::from_fn(|k| low[k].min(p[k] - size)),
                    std::array::from_fn(|k| high[k].max(p[k] + size)),
                ]
            }))
        })?;
        for around in boxes {
            low = std::array::from_fn(|k| low[k].min(f64::from(around[0][k])));
            high = std::array::from_fn(|k| high[k].max(f64::from(around[1][k])));
        }
    }
    let corner = |i: usize| [i >> 2 & 1, i >> 1 & 1, i & 1];
    let place: Vec<P3> = (0..8)
        .map(|i| {
            let side = corner(i);
            std::array::from_fn(|k| if side[k] == 1 { high[k] } else { low[k] })
        })
        .collect();
    const FACES: [[usize; 4]; 6] = [
        [0, 1, 3, 2],
        [4, 6, 7, 5],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 5, 7, 3],
    ];
    Ok(vec![
        built(call.bench, &place, &FACES, true)?.into(),
        vector(low),
        vector(high),
    ])
}

pub(super) fn wrap(call: &Call) -> Result<Vec<Data>> {
    let of = call.geometry("geometry")?;
    let place = of.points.get("P").expect("points have a place");
    call.bench.needs(4 * place.bytes())?;
    let all = place.all::<f32>()?;
    let mut place: Vec<P3> = all.as_chunks::<3>().0.iter().map(|p| p.map(f64::from)).collect();
    place.sort_by(|a, b| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.total_cmp(b))
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    place.dedup();
    if place.len() < 3 {
        return Ok(vec![built(call.bench, &place, &[[0usize; 0]; 0], true)?.into()]);
    }
    let sides = hull(&place);
    // only the points it uses, in their order
    let mut new = vec![usize::MAX; place.len()];
    sides.iter().flatten().for_each(|p| new[*p] = 0);
    let used: Vec<usize> = (0..place.len()).filter(|p| new[*p] == 0).collect();
    used.iter().enumerate().for_each(|(i, p)| new[*p] = i);
    let sides: Vec<Vec<usize>> = sides
        .iter()
        .map(|side| side.iter().map(|p| new[*p]).collect())
        .collect();
    let place: Vec<P3> = used.iter().map(|p| place[*p]).collect();
    let closed = sides[0].len() > 2;
    Ok(vec![built(call.bench, &place, &sides, closed)?.into()])
}
