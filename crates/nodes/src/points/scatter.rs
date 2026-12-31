// SPDX-License-Identifier: GPL-3.0-or-later
//! Points by chance on faces.

use anyhow::{Result, ensure};
use orrastra_geometry::random::Random;
use orrastra_geometry::vector::{Vector, cross, less, long, plus, times};
use orrastra_geometry::{Column, ColumnKind, Cuts, Domain, Geometry, Ids, mixed_id};

use super::{code, group};
use crate::{Call, Data, NodeCode, Sort};

pub(super) const CODES: &[NodeCode] = &[code("scatter", Sort::Whole(needs), scatter)];

fn needs(call: &Call) -> Result<u64> {
    let one = call.geometries("geometry").next();
    Ok(one.map_or(0, |g| g.held_needs(0) + 40 * g.corners.many()))
}

/// Spread evenly over the area. Each block draws its own numbers from the seed, so the first points stay where they are when
/// more are wanted.
fn scatter(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let picked = match group(call, &geometry, Domain::Face)? {
        Some(group) => Some(group.bits(call.bench)?),
        None => None,
    };
    let count = call.number("count") as u64;
    let held = geometry.held(call.bench)?;
    // smaller faces first, and of each size the first triangle of every face before the second: the order the old app
    // draws from
    let mut sizes: Vec<(usize, Vec<usize>)> = vec![];
    for face in 0..held.faces() {
        let size = held.face(face).len();
        if held.closed[face] && size > 2 && picked.as_ref().is_none_or(|p| p.get(face as u64)) {
            match sizes.binary_search_by_key(&size, |(size, _)| *size) {
                Ok(i) => sizes[i].1.push(face),
                Err(i) => sizes.insert(i, (size, vec![face])),
            }
        }
    }
    let (mut triangles, mut until) = (vec![], vec![]);
    let mut total = 0.0;
    for (size, faces) in &sizes {
        for j in 1..size - 1 {
            for face in faces {
                let points = held.points(*face);
                let [a, b, c] = [0, j, j + 1].map(|k| held.place[points[k]]);
                total += long(cross(less(b, a), less(c, a))) / 2.0;
                triangles.push((*face, j));
                until.push(total);
            }
        }
    }
    if count == 0 {
        return Ok(vec![Geometry::empty().into()]);
    }
    ensure!(!triangles.is_empty(), "There are no faces to scatter points on");
    ensure!(total > 0.0, "The faces have no area to scatter points on");
    let seed = call.number("seed") as u64;
    let cuts = Cuts::even(count);
    let kinds = [
        ColumnKind::Real(3),
        ColumnKind::Real(3),
        ColumnKind::Whole,
        ColumnKind::Whole,
    ];
    let [place, normal, from, ids] = Column::several(call.bench, &cuts, kinds, vec![], move |i, rows, _| {
        let mut random = Random::new(&[seed, i as u64]);
        let many = (rows.end - rows.start) as usize;
        let mut draw = || -> Vec<f64> { (0..many).map(|_| random.number()).collect() };
        let (which, one, two) = (draw(), draw(), draw());
        let (mut place, mut normal, mut from) = (vec![], vec![], vec![]);
        for k in 0..many {
            let triangle = until.partition_point(|u| *u <= which[k] * total);
            let (face, j) = triangles[triangle.min(triangles.len() - 1)];
            let points = held.points(face);
            let [a, b, c] = [0, j, j + 1].map(|k| held.place[points[k]]);
            let far = one[k].sqrt();
            let p: Vector = plus(plus(times(a, 1.0 - far), b, far * (1.0 - two[k])), c, far * two[k]);
            let up = cross(less(b, a), less(c, a));
            let size = long(up);
            let up = times(up, if size > 0.0 { 1.0 / size } else { 1.0 });
            place.extend(p.map(|x| x as f32));
            normal.extend(up.map(|x| x as f32));
            from.push(face as i64);
        }
        let ids: Vec<i64> = rows.map(|row| mixed_id(row as i64, seed)).collect();
        let bytes = |numbers: &[i64]| bytemuck::cast_slice(numbers).to_vec();
        Ok([
            bytemuck::cast_slice(&place).to_vec(),
            bytemuck::cast_slice(&normal).to_vec(),
            bytes(&from),
            bytes(&ids),
        ])
    })?;
    let mut new = Geometry::points(place, cuts);
    new.points.set("N", normal);
    new.points.set("sourceprim", from);
    new.points.ids = Ids::Kept(ids);
    Ok(vec![new.into()])
}
