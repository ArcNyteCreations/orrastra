// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the middle of a shape is, for its origin.

use std::sync::Arc;

use anyhow::{Result, bail, ensure};
use orrastra_field::{Gauge, Mesher, add, cross, dot, long, scale, sub};
use orrastra_geometry::{Bench, Geometry};

use crate::Data;

type P3 = [f64; 3];

/// The box around a shape, in its own space. None when there is nothing in it, or it has no end.
pub fn bounds(data: &Data, bench: &Bench) -> Result<Option<[P3; 2]>> {
    Ok(match data {
        Data::Geometry(geometry) => geometry.bounds(bench)?.map(|ends| ends.map(|p| p.map(f64::from))),
        Data::Field(shape) => {
            let gauge = Gauge::new(shape);
            let ends = (!gauge.is_endless()).then(|| gauge.bounds());
            ends.filter(|[low, high]| (0..3).all(|k| low[k] <= high[k]))
        }
        _ => None,
    })
}

/// Which middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Center {
    /// Where it balances when it is solid all through.
    Volume,
    /// Where it balances when it is only a skin.
    Surface,
    /// The average of its points.
    Median,
}

/// Cells along the longest side of a shape that is measured.
const CELLS: u32 = 160;

impl Center {
    /// Where it is, in the shape's own space. The error says why there is none.
    pub fn of(self, data: &Data, bench: &Bench) -> Result<P3> {
        let triangles = match data {
            Data::Geometry(geometry) => self.of_faces(geometry, bench)?,
            Data::Field(_) if self == Center::Median => bail!("it is solid and has no points. Use Center of Mass"),
            Data::Field(shape) => {
                let gauge = Arc::new(Gauge::new(shape));
                ensure!(!gauge.is_endless(), "it goes on without an end");
                let [low, high] = gauge.whole();
                ensure!((0..3).all(|k| low[k] <= high[k]), "there is nothing in it");
                let size = sub(high, low).into_iter().fold(0.0, f64::max) / f64::from(CELLS);
                let mesher = Mesher::new([low.map(|x| x - 1.7 * size), high.map(|x| x + 2.0 * size)], CELLS)?;
                let pieces = bench.job.share(mesher.pieces(), move |i| {
                    let mut probe = gauge.probe();
                    let piece = mesher.piece(i, &mut probe);
                    probe.check()?;
                    Ok(piece)
                })?;
                let made = mesher.join(pieces, true);
                let corner = |(face, k): (u32, u8)| made.place[made.faces[face as usize][usize::from(k)] as usize];
                made.triangles().into_iter().map(|t| t.map(corner)).collect()
            }
            _ => bail!("it has no shape"),
        };
        let Some(first) = triangles.first().map(|t: &[P3; 3]| t[0]) else {
            bail!("it has no faces. Use Median Point");
        };
        // seen from one of its points, so nothing gets lost far out
        let (mut sum, mut whole, mut most) = ([0.0; 3], 0.0, 0.0);
        for t in triangles {
            let [a, b, c] = t.map(|p| sub(p, first));
            let (weight, middle) = match self {
                Center::Volume => (dot(a, cross(b, c)), scale(add(a, add(b, c)), 0.25)),
                _ => (long(cross(sub(b, a), sub(c, a))), scale(add(a, add(b, c)), 1.0 / 3.0)),
            };
            (sum, whole, most) = (add(sum, scale(middle, weight)), whole + weight, most + weight.abs());
        }
        ensure!(
            whole.abs() > 1e-9 * most,
            "it has no volume. Use Center of Mass (Surface)"
        );
        Ok(add(first, scale(sum, 1.0 / whole)))
    }

    /// The triangles of its faces, all copies among them. For the median its points, each as a triangle of the same size.
    fn of_faces(self, geometry: &Geometry, bench: &Bench) -> Result<Vec<[P3; 3]>> {
        let held = geometry.real(bench)?.held(bench)?;
        if self == Center::Median {
            let corners = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-1.0, -1.0, 0.0]];
            return Ok(held.place.iter().map(|p| corners.map(|c| add(*p, c))).collect());
        }
        if self == Center::Volume {
            let edges = held.edges();
            let mut around = vec![0; edges.ends.len()];
            let faces = edges.sides.iter().filter(|[_, face]| held.closed[*face]);
            faces.for_each(|[edge, _]| around[*edge] += 1);
            ensure!(
                around.iter().all(|many| many % 2 == 0),
                "its faces don't close, so it has no volume. Use Center of Mass (Surface)"
            );
        }
        let mut all = vec![];
        for face in 0..held.faces() {
            held.triangles(face, &mut |corners| {
                all.push(corners.map(|c| held.place[held.point[c]]))
            });
        }
        Ok(all)
    }
}
