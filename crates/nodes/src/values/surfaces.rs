// SPDX-License-Identifier: GPL-3.0-or-later
//! Values that faces and copies have: where a flat map runs, which material, where each copy is.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::copies::AXES;
use orrastra_geometry::near::Triangles;
use orrastra_geometry::vector::{Vector, dot, less, plus, times, unit};
use orrastra_geometry::{Compare, Domain, Formula, Here, ValueKind, copies};

use super::texts::materials;
use super::{near, quick, taken_apart};
use crate::{Call, Data, Matrix, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("instance_info", copy),
    quick("material_info", material),
    quick("uv_tangent", tangent),
];

/// The direction in which u grows at each corner, square to the normals: the mean of the triangles round the point that share its
/// place on the map and which way round they lie, by their angle there (as in MikkTSpace).
fn tangent(call: &Call) -> Result<Vec<Data>> {
    let uv = call.wired("uv", ValueKind::Vector);
    let [along, _] = tangents(&uv.unwrap_or_else(|| Formula::attribute("uv", ValueKind::Vector, [0.0; 3])));
    super::values([along])
}

/// The same for a map, and 1 where the map lies on the surface the right way round, -1 where it is mirrored.
pub fn tangents(uv: &Formula) -> [Formula; 2] {
    let look = |here: &Here, asks: &[Formula]| {
        let corners = here.on(Domain::Corner);
        let (uv, up) = (near::places(&corners, &asks[0])?, near::places(&corners, &asks[1])?);
        let held = here.geometry.held(here.bench)?;
        let round = |x: f64, by: f64| (x * by).round_ties_even() as i64;
        // corners that meet: the same point, place on the map and normal, and the same way round
        let meet = |c: usize, way: bool| {
            let normal = up[c].map(|x| round(x, 1e4));
            (held.point[c], [0, 1].map(|k| round(uv[c][k], 1e6)), normal, way)
        };
        let (mut sums, mut ways) = (HashMap::new(), vec![false; uv.len()]);
        for corners in Triangles::new(&held, &|| here.bench.job.check())?.corners {
            let [a, b, c] = corners.map(|c| held.place[held.point[c]]);
            let [ua, ub, uc] = corners.map(|c| uv[c]);
            let (s, t) = (less(ub, ua), less(uc, ua));
            let size = s[0] * t[1] - s[1] * t[0];
            let along = plus(times(less(b, a), t[1]), less(c, a), -s[1]);
            let (way, along) = (size >= 0.0, if size < 0.0 { times(along, -1.0) } else { along });
            for k in 0..3 {
                let [p, q, r] = [0, 1, 2].map(|j| held.place[held.point[corners[(k + j) % 3]]]);
                let normal = up[corners[k]];
                let flat = |v: Vector| unit(plus(v, normal, -dot(v, normal)), [0.0; 3]);
                let angle = dot(flat(less(q, p)), flat(less(r, p))).clamp(-1.0, 1.0).acos();
                let much = if size.abs() > 1e-20 { angle } else { 0.0 };
                let sum = sums.entry(meet(corners[k], way)).or_insert([0.0; 3]);
                *sum = plus(*sum, flat(unit(along, [0.0; 3])), much);
                ways[corners[k]] = way;
            }
        }
        let of = |c: usize| sums.get(&meet(c, ways[c])).map_or([0.0; 3], |sum| unit(*sum, [0.0; 3]));
        let made = (0..uv.len()).map(|c| of(c).map(|x| x as f32)).collect();
        let sides = ways.iter().map(|way| if *way { 1.0 } else { -1.0 }).collect();
        let carried = |made| here.geometry.carried(here.bench, &made, Domain::Corner, here.domain);
        Ok(vec![
            carried(corners.from_rows(made)?)?,
            carried(corners.column(sides, 1)?)?,
        ])
    };
    let up = Formula::attribute("N", ValueKind::Vector, [0.0, 0.0, 1.0]);
    Formula::look(look, vec![uv.clone(), up], [ValueKind::Vector, ValueKind::Number])
}

fn material(call: &Call) -> Result<Vec<Data>> {
    let wanted: Arc<str> = call.text("material").trim().into();
    let look = move |here: &Here, _: &[Formula]| {
        let names = materials(here.bench, here.geometry)?;
        let number = |name: &Arc<str>| names.iter().position(|n| n == name);
        let of = match names.is_empty() {
            true => vec![None; here.on(Domain::Face).many()],
            false => {
                let column = here.geometry.faces.get("material").expect("it has names");
                let all = column.all_texts()?;
                all.iter().map(number).collect()
            }
        };
        let wanted = number(&wanted);
        let is_it = |k: &Option<usize>| if k.is_some() && *k == wanted { 1.0 } else { 0.0 };
        let faces = here.on(Domain::Face);
        let carried = |all: Vec<f32>| {
            let column = faces.column(all, 1)?;
            here.geometry.carried(here.bench, &column, Domain::Face, here.domain)
        };
        Ok(vec![
            carried(of.iter().map(is_it).collect())?,
            carried(of.iter().map(|k| k.map_or(-1.0, |k| k as f32)).collect())?,
        ])
    };
    let [is_it, which] = Formula::look(look, vec![], [ValueKind::Number, ValueKind::Whole]);
    super::values([is_it.is(Compare::Greater, 0.5), which])
}

/// Where each copy is, and the box round it: in the scene, and before it was placed.
fn copy(_: &Call) -> Result<Vec<Data>> {
    let place = Formula::place();
    let row = |k: usize| {
        let mut none = [0.0; 3];
        none[k] = 1.0;
        let axis = Formula::attribute(AXES[k], ValueKind::Vector, none);
        [axis.pick(0), axis.pick(1), axis.pick(2), place.pick(k)]
    };
    let last = [0.0, 0.0, 0.0, 1.0].map(Formula::number);
    let matrix: Matrix = [row(0), row(1), row(2), last];
    let look = |here: &Here, _: &[Formula]| {
        let things = here.geometry.things.iter().map(|thing| thing.bounds(here.bench));
        let things = things.collect::<Result<Vec<_>>>()?;
        let mut made = [(); 4].map(|()| vec![]);
        for copy in here.geometry.copies(here.bench)? {
            let own = copy.thing.map(|thing| things[thing].unwrap_or_default());
            let [low, high] = own.map_or([copy.place; 2], |own| copy.around(own));
            let own = own.unwrap_or_default().map(|p| p.map(f64::from));
            let all = made.iter_mut().zip([low, high, own[0], own[1]]);
            all.for_each(|(all, p)| all.push(p.map(|x| x as f32)));
        }
        let carried = |all| {
            let column = here.on(Domain::Point).from_rows(all)?;
            here.geometry.carried(here.bench, &column, Domain::Point, here.domain)
        };
        made.into_iter().map(carried).collect()
    };
    let boxes = Formula::look(look, vec![], [ValueKind::Vector; 4]);
    let thing = Formula::attribute(copies::WHICH, ValueKind::Whole, [-1.0; 3]);
    let mut all = vec![Data::Matrix(matrix.clone().into())];
    let rest = taken_apart(&matrix).into_iter().chain([thing]).chain(boxes);
    all.extend(rest.map(Data::Value));
    Ok(all)
}
