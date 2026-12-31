// SPDX-License-Identifier: GPL-3.0-or-later
//! The surface of a shape as points and faces.

use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_field::{Bend, Contour, Gauge, Mesher, Operation, Pulled, Seam, ShapeKind, add, scale, sub};
use orrastra_geometry::{Column, Cuts};

use super::meshes::built;
use super::{P3, shape, straight, weighed};
use crate::{Call, Data};

/// Questions asked at a time.
const PIECE: usize = 1024;
/// Bytes for each point while a mesh is made, measured.
const HEAVY: usize = 400;

pub(super) fn needs(call: &Call) -> Result<u64> {
    // the six sides of a box full of cells, twice over; what has more surface asks again when it is seen
    Ok(12 * HEAVY as u64 * (call.number("resolution") as u64).pow(2))
}

pub(super) fn to_mesh(call: &Call) -> Result<Vec<Data>> {
    let mut of = call.shape("field")?;
    let cells = call.number("resolution");
    let boxed = call.word("bounds") == "box";
    let bounds = if boxed {
        let [low, high] = ["bounds_min", "bounds_max"].map(|id| call.numbers::<3>(id));
        ensure!((0..3).all(|k| high[k] > low[k]), "Max has to be above Min each way");
        let size = scale(sub(high, low), 0.5);
        let block = Pulled {
            at: scale(add(low, high), 0.5),
            ..straight(
                Contour::Box,
                [size[0], size[1]],
                size[2],
                Bend { size: 0.0, flat: false },
            )
        };
        of = shape(
            call,
            ShapeKind::Joined {
                a: of,
                b: vec![shape(call, ShapeKind::Pulled(block))],
                how: Operation::Intersect,
                seam: Seam::SHARP,
            },
        );
        [low, high]
    } else {
        let gauge = Gauge::new(&of);
        let [low, high] = gauge.bounds();
        let long = (0..3).map(|k| high[k] - low[k]).fold(f64::NEG_INFINITY, f64::max);
        if long < 0.0 {
            return Ok(vec![built(call.bench, &[], &[[0usize; 4]; 0], true)?.into()]);
        }
        ensure!(
            !gauge.is_endless(),
            "The shape has no end (a half space?). Set Bounds to box, and give Min and Max"
        );
        let room = 2.0 * long / cells;
        [low.map(|x| x - room), high.map(|x| x + room)]
    };
    let gauge = Arc::new(Gauge::new(&of));
    let mesher = Mesher::new(bounds, cells as u32)?;
    let of = gauge.clone();
    let heavy = |made: &Vec<_>| HEAVY * made.len();
    let pieces = weighed(call, mesher.pieces(), heavy, move |i| {
        let mut probe = of.probe();
        let made = mesher.piece(i, &mut probe);
        probe.check()?;
        Ok(made)
    })?;
    let meshed = Arc::new(mesher.join(pieces, call.on("sharp")));
    let quads = call.word("faces") == "quads";
    let mut made = if quads {
        let all: Vec<_> = meshed.faces.iter().map(|f| f.map(|p| p as usize)).collect();
        built(call.bench, &meshed.place, &all, true)?
    } else {
        let point = |(face, k): (u32, u8)| meshed.faces[face as usize][usize::from(k)] as usize;
        let all: Vec<_> = meshed.triangles().into_iter().map(|t| t.map(point)).collect();
        built(call.bench, &meshed.place, &all, true)?
    };
    if meshed.place.is_empty() {
        return Ok(vec![made.into()]);
    }
    let normals = meshed.normal.iter().flatten().map(|x| *x as f32).collect();
    let points = made.points.cuts.clone();
    made.points.set("N", Column::from_vec(call.bench, &points, 3, normals)?);
    // whoever made the middle of a face made the face
    let (of, on) = (gauge.clone(), meshed.clone());
    let owners = call.bench.job.share(meshed.faces.len().div_ceil(PIECE), move |i| {
        let mut probe = of.probe();
        let all = &on.faces[i * PIECE..((i + 1) * PIECE).min(on.faces.len())];
        let owner = |face: &[u32; 4]| {
            let corners = face.map(|p| on.place[p as usize]);
            let (_, who) = probe.owner(scale(corners.into_iter().fold([0.0; 3], add), 0.25));
            (who.leaf, who.material)
        };
        Ok(all.iter().map(owner).collect::<Vec<_>>())
    })?;
    let owners: Arc<Vec<(u32, Option<u32>)>> = Arc::new(owners.concat());
    let each = if quads { 1 } else { 2 };
    let faces: Cuts = made.faces.cuts.clone();
    let ids = owners
        .iter()
        .flat_map(|(leaf, _)| [i64::from(*leaf); 2].into_iter().take(each))
        .collect();
    made.faces
        .set("shape_id", Column::from_vec(call.bench, &faces, 1, ids)?);
    let texts = |of: Vec<Arc<str>>, pick: fn((u32, Option<u32>)) -> Option<u32>| {
        let owners = owners.clone();
        Column::texts(call.bench, &faces, move |rows| {
            let text =
                |row: u64| pick(owners[row as usize / each]).map_or_else(|| "".into(), |i| of[i as usize].clone());
            Ok(rows.map(text).collect())
        })
    };
    made.faces
        .set("shape", texts(gauge.leaves().to_vec(), |(leaf, _)| Some(leaf))?);
    if !gauge.materials().is_empty() {
        let names =
            |name: fn(&orrastra_field::Material) -> &str| gauge.materials().iter().map(|m| name(m).into()).collect();
        made.faces
            .set("part", texts(names(|m| &m.by), |(_, material)| material)?);
        made.faces
            .set("material", texts(names(|m| &m.name), |(_, material)| material)?);
    }
    if gauge.has_rings() {
        let (of, on) = (gauge.clone(), meshed.clone());
        let rings = Column::make(call.bench, &points, 1, move |rows| {
            let mut probe = of.probe();
            let ring = |p: &P3| probe.owner(*p).1.ring.unwrap_or(0.0) as f32;
            Ok(on.place[rows.start as usize..rows.end as usize]
                .iter()
                .map(ring)
                .collect())
        })?;
        made.points.set("inside", rings);
    }
    Ok(vec![made.into()])
}
