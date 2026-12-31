// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that make points, faces and curves from nothing.

use anyhow::{Result, ensure};
use orrastra_geometry::{Bench, Column, Cuts, Faces, Geometry};

use super::code;
use crate::{Call, Data, NodeCode, Sort};

pub(super) const CODES: &[NodeCode] = &[
    code("box_mesh", Sort::Rows, block),
    code("grid", Sort::Rows, grid),
    code("line", Sort::Rows, line),
];

fn grid(call: &Call) -> Result<Vec<Data>> {
    let ([wide, deep, _], center) = (call.numbers::<3>("size"), call.numbers::<3>("center"));
    let [rows, columns] = ["rows", "columns"].map(|id| call.number(id) as u64);
    ensure!(wide > 0.0 && deep > 0.0, "the grid needs a width and depth above 0");
    ensure!(
        rows >= 2 && columns >= 2,
        "the grid needs at least 2 rows and 2 columns"
    );
    let (a, b, up) = match call.word("plane") {
        "XZ" => (0, 2, 1),
        "YZ" => (1, 2, 0),
        _ => (0, 1, 2),
    };
    let uv = move |i: u64| [even(i % columns, columns, 1.0), even(i / columns, rows, 1.0)];
    let cuts = Cuts::even(rows * columns);
    let place = Column::make(call.bench, &cuts, 3, move |all| {
        let place = |i| {
            let ([u, v], mut p) = (uv(i), center);
            p[a] += (u - 0.5) * wide;
            p[b] += (v - 0.5) * deep;
            p.map(|x| x as f32)
        };
        Ok(all.flat_map(place).collect())
    })?;
    let mut made = Geometry::points(place, cuts.clone());
    let faces = move |i: u64| {
        let at = i / (columns - 1) * columns + i % (columns - 1);
        [at, at + 1, at + columns + 1, at + columns]
    };
    made = with_quads(call.bench, made, (rows - 1) * (columns - 1), faces)?;
    let normal: [f32; 3] = std::array::from_fn(|k| if k == up { 1.0 } else { 0.0 });
    let normal = Column::make(call.bench, &cuts, 3, move |all| Ok(all.flat_map(|_| normal).collect()))?;
    let uv = Column::make(call.bench, &cuts, 2, move |all| {
        Ok(all.flat_map(uv).map(|x| x as f32).collect())
    })?;
    made.points.set("N", normal);
    made.points.set("uv", uv);
    Ok(vec![made.into()])
}

/// The `i`th of `many` numbers from 0 to `end`.
fn even(i: u64, many: u64, end: f64) -> f64 {
    if i + 1 == many {
        end
    } else {
        i as f64 * (end / (many - 1) as f64)
    }
}

pub(super) fn with_quads(
    bench: &Bench,
    points: Geometry,
    many: u64,
    face: impl Fn(u64) -> [u64; 4] + Send + Sync + 'static,
) -> Result<Geometry> {
    let (corners, faces) = (Cuts::even(4 * many), Cuts::even(many));
    let build = Faces {
        point: Column::make(bench, &corners, 1, move |all| {
            Ok(all.map(|c| face(c / 4)[(c % 4) as usize] as i64).collect())
        })?,
        start: Column::make(bench, &faces, 1, |all| Ok(all.map(|f| 4 * f as i64).collect()))?,
        closed: Column::make(bench, &faces, 1, |all| Ok(all.map(|_| 1u8).collect()))?,
    };
    Ok(points.with_faces(build, corners, faces))
}

fn block(call: &Call) -> Result<Vec<Data>> {
    Ok(vec![
        cube(call.bench, call.numbers("size"), call.numbers("center"))?.into(),
    ])
}

/// A box of six faces.
pub(super) fn cube(bench: &Bench, size: [f64; 3], center: [f64; 3]) -> Result<Geometry> {
    const FACES: [[u64; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let cuts = Cuts::even(8);
    let place = Column::make(bench, &cuts, 3, move |all| {
        let corner = |i: u64| {
            std::array::from_fn::<f32, 3, _>(|k| {
                let side = if i >> k & 1 == 1 { 0.5 } else { -0.5 };
                (center[k] + side * size[k]) as f32
            })
        };
        Ok(all.flat_map(corner).collect())
    })?;
    with_quads(bench, Geometry::points(place, cuts), 6, |f| FACES[f as usize])
}

fn line(call: &Call) -> Result<Vec<Data>> {
    let (from, way) = (call.numbers::<3>("origin"), call.numbers::<3>("direction"));
    let (length, many) = (call.number("length"), call.number("points") as u64);
    let long = way.iter().map(|x| x * x).sum::<f64>().sqrt();
    ensure!(long > 0.0, "the direction can't be (0, 0, 0)");
    ensure!(many >= 2, "a line needs at least 2 points");
    let (cuts, one) = (Cuts::even(many), Cuts::even(1));
    let place = Column::make(call.bench, &cuts, 3, move |all| {
        let place = |i| {
            let far = even(i, many, length);
            std::array::from_fn::<f32, 3, _>(|k| (from[k] + far * way[k] / long) as f32)
        };
        Ok(all.flat_map(place).collect())
    })?;
    let build = Faces {
        point: Column::make(call.bench, &cuts, 1, |all| Ok(all.map(|c| c as i64).collect()))?,
        start: Column::make(call.bench, &one, 1, |_| Ok(vec![0i64]))?,
        closed: Column::make(call.bench, &one, 1, |_| Ok(vec![0u8]))?,
    };
    let made = Geometry::points(place, cuts.clone()).with_faces(build, cuts, one);
    Ok(vec![made.into()])
}
