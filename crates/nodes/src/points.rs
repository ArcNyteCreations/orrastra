// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that make points, faces and curves, or change them.

use std::cmp::Ordering;
use std::sync::Arc;

use anyhow::{Result, bail, ensure};
use orrastra_geometry::{Bench, Column, Cuts, Domain, Faces, Formula, Geometry, ValueKind};

use crate::{Call, Data, NodeCode, Sort};

pub(crate) const CODES: &[NodeCode] = &[
    NodeCode {
        of: "box_mesh",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: block,
    },
    NodeCode {
        of: "grid",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: grid,
    },
    NodeCode {
        of: "line",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: line,
    },
    NodeCode {
        of: "merge_geometry",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: |call| {
            let all: Vec<Geometry> = call.geometries("geometry").cloned().collect();
            Ok(vec![Geometry::joined(call.bench, &all)?.into()])
        },
    },
    NodeCode {
        of: "shape_sort",
        version: 1,
        reads: &[],
        sort: Sort::Whole(|call| {
            let (geometry, domain) = (call.geometry("geometry")?, sorted(call)?);
            Ok(geometry.order_needs(domain) + 24 * geometry.rows(domain).many())
        }),
        work: sort,
    },
    NodeCode {
        of: "value_position_set",
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work: position_set,
    },
];

/// Moves points: to a place, and by an offset. The pattern for a node that goes row by row.
fn position_set(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let place = call.wired("position", ValueKind::Vector).unwrap_or_else(Formula::place);
    let place = place + call.vector("offset");
    let only = call.wired("where", ValueKind::Yes);
    let moved = geometry.set(call.bench, Domain::Point, &[("P", place)], only.as_ref())?;
    Ok(vec![moved.into()])
}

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

fn with_quads(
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
    const FACES: [[u64; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let (size, center) = (call.numbers::<3>("size"), call.numbers::<3>("center"));
    let cuts = Cuts::even(8);
    let place = Column::make(call.bench, &cuts, 3, move |all| {
        let corner = |i: u64| {
            std::array::from_fn::<f32, 3, _>(|k| {
                let side = if i >> k & 1 == 1 { 0.5 } else { -0.5 };
                (center[k] + side * size[k]) as f32
            })
        };
        Ok(all.flat_map(corner).collect())
    })?;
    let made = with_quads(call.bench, Geometry::points(place, cuts), 6, |f| FACES[f as usize])?;
    Ok(vec![made.into()])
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

fn sorted(call: &Call) -> Result<Domain> {
    Ok(match call.word("on") {
        "point" => Domain::Point,
        "prim" => Domain::Face,
        other => bail!("{other} have no order"),
    })
}

/// Points or faces in the order of a value, those with a lower group first. What `where` leaves out keeps its place. The
/// pattern for a node that needs all of its input at once.
fn sort(call: &Call) -> Result<Vec<Data>> {
    let (geometry, domain) = (call.geometry("geometry")?, sorted(call)?);
    let by = call.wired("by", ValueKind::Number).unwrap_or_else(Formula::index);
    let group = call.value("group").to(ValueKind::Whole);
    let only = call.wired("where", ValueKind::Yes);
    let only = only.unwrap_or_else(|| Formula::number(1.0).to(ValueKind::Yes));
    let read = [("by", by.to(ValueKind::Number)), ("group", group), ("where", only)];
    let read = geometry.set(call.bench, domain, &read, None)?;
    let read = |name| read.rows(domain).get(name).expect("just set");
    let (mut weight, group, only) = (
        read("by").all::<f32>()?,
        read("group").all::<i64>()?,
        read("where").all::<i64>()?,
    );
    if call.on("down") {
        weight.iter_mut().for_each(|x| *x = -*x);
    }
    let rows: Vec<u64> = (0..weight.len() as u64).filter(|i| only[*i as usize] != 0).collect();
    let before = Arc::new((weight, group));
    let order = in_order(call.bench, rows.clone(), move |a, b| {
        let [a, b] = [a, b].map(|i| *i as usize);
        let (weight, group) = &*before;
        let weights = weight[a].partial_cmp(&weight[b]).unwrap_or(Ordering::Equal); // so 0 and -0 are the same
        group[a].cmp(&group[b]).then(weights).then(a.cmp(&b))
    })?;
    let mut from: Vec<u64> = (0..only.len() as u64).collect();
    rows.iter().zip(order).for_each(|(at, was)| from[*at as usize] = was);
    Ok(vec![geometry.in_order(call.bench, domain, from)?.into()])
}

/// Sorts on all threads that are free, in pieces so small that it can stop at any time.
fn in_order(
    bench: &Bench,
    all: Vec<u64>,
    order: impl Fn(&u64, &u64) -> Ordering + Send + Sync + Clone + 'static,
) -> Result<Vec<u64>> {
    const PIECE: usize = 1 << 16;
    let (many, all, by) = (all.len().div_ceil(PIECE), Arc::new(all), order.clone());
    let mut runs = bench.job.share(many, move |i| {
        let mut run = all[i * PIECE..((i + 1) * PIECE).min(all.len())].to_vec();
        run.sort_unstable_by(&by);
        Ok(run)
    })?;
    while runs.len() > 1 {
        let (two, by, job) = (Arc::new(runs), order.clone(), bench.job.clone());
        runs = bench.job.share(two.len().div_ceil(2), move |i| {
            let (a, b) = (&two[2 * i], two.get(2 * i + 1).map_or(&[][..], |b| b));
            let (mut x, mut y) = (0, 0);
            let mut run = Vec::with_capacity(a.len() + b.len());
            while x < a.len() || y < b.len() {
                if run.len() % PIECE == 0 {
                    job.check()?;
                }
                if y == b.len() || x < a.len() && by(&a[x], &b[y]).is_le() {
                    run.push(a[x]);
                    x += 1;
                } else {
                    run.push(b[y]);
                    y += 1;
                }
            }
            Ok(run)
        })?;
    }
    Ok(runs.pop().unwrap_or_default())
}
