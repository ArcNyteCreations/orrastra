// SPDX-License-Identifier: GPL-3.0-or-later
//! The geometry itself in one piece again, for whoever can't do with a mesh for each patch.

use std::collections::HashMap;

use anyhow::Result;

use crate::{Levels, MeshKind, MeshPoint};

/// All triangles, lines or dots of a geometry.
pub struct Whole {
    pub kind: MeshKind,
    pub points: Vec<MeshPoint>,
    pub corners: Vec<u32>,
}

impl Levels {
    /// How many corners [`Levels::whole`] gives, without reading any.
    pub fn whole_corners(&self) -> u64 {
        let own = self.patches.iter().filter(|p| p.finer().is_empty() && p.copies == 0);
        let corners = own.map(|p| p.counts.iter().map(|c| u64::from(c[1])).sum::<u64>() - u64::from(p.hem));
        corners.sum()
    }

    /// Its own triangles, lines and dots, as fine as they are, and not those of its copies. Counted from the middle of the first patch.
    /// Patches are read from the disk where they have to be: for jobs only.
    pub fn whole(&self) -> Result<Vec<Whole>> {
        let kinds = [MeshKind::Triangles, MeshKind::Lines, MeshKind::Dots];
        let mut all = kinds.map(|kind| Whole {
            kind,
            points: vec![],
            corners: vec![],
        });
        let own = |i: &usize| self.patches[*i].finer().is_empty() && self.patches[*i].copies == 0;
        let long = |i: usize| {
            let patch = &self.patches[i];
            (0..3).map(|k| patch.high[k] - patch.low[k]).fold(0.0, f32::max)
        };
        let mut own: Vec<(usize, f32)> = (0..self.patches.len()).filter(own).map(|i| (i, long(i))).collect();
        // the small ones know their places best
        own.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut places = Places::default();
        for (i, long) in own {
            let held = self.read(i)?;
            places.next(long.into());
            for mesh in held.patch.meshes() {
                let whole = &mut all[kinds.len() - mesh.kind as usize];
                let first = whole.points.len() as u32;
                whole.points.extend(held.points(&mesh).iter().map(|p| {
                    let at = places.one(held.patch.middle, p.at);
                    let mut point = *p;
                    point.at = std::array::from_fn(|k| (at[k] - self.patches[0].middle[k]) as f32);
                    point
                }));
                whole.corners.extend(held.surface(&mesh).iter().map(|c| first + c));
            }
        }
        Ok(all.into_iter().filter(|whole| !whole.corners.is_empty()).collect())
    }
}

/// Each patch rounds its points on its own, so where two meet they have the same place a little apart, and light would come through
/// between them. Here such places are one again. Two of the same patch never become one, however close they are.
#[derive(Default)]
struct Places {
    known: Vec<Known>,
    /// So many of them are in `cells`. The others are of the patch that is asked about now.
    before: usize,
    cells: HashMap<[i64; 3], Vec<u32>>,
    /// How wide a cell is.
    wide: f64,
}

#[derive(Clone, Copy)]
struct Known {
    at: [f64; 3],
    /// So far from its true place it can be.
    off: [f64; 3],
}

impl Places {
    /// A number of 32 bits is off by 2^-24 of itself at the most. The rest is for the 64 bits it is worked out in.
    const OFF: f64 = 1.01 / (1u64 << 24) as f64;

    /// Begins with a patch that is so long, and no shorter than those before.
    fn next(&mut self, long: f64) {
        // no place of it is farther off than half of this, and seldom one is near the side of a cell
        let least = (16.0 * long * Places::OFF).max(1e-12);
        if least > self.wide {
            self.wide = 4.0 * least;
            self.cells.clear();
            self.before = 0;
        }
        for i in self.before..self.known.len() {
            let cell = self.cell(self.known[i].at);
            self.cells.entry(cell).or_default().push(i as u32);
        }
        self.before = self.known.len();
    }

    fn cell(&self, at: [f64; 3]) -> [i64; 3] {
        at.map(|x| (x / self.wide).floor() as i64)
    }

    /// The place of a point that lies so far from the middle of the patch.
    fn one(&mut self, middle: [f64; 3], from: [f32; 3]) -> [f64; 3] {
        let at = std::array::from_fn(|k| middle[k] + f64::from(from[k]));
        let off = from.map(|x| f64::from(x.abs()) * Places::OFF);
        // what is known already is off by no more than the longest side of this patch allows
        let most = self.wide / 16.0;
        let (low, high) = (self.cell(at.map(|x| x - most)), self.cell(at.map(|x| x + most)));
        let mut best = (f64::MAX, None);
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    for i in self.cells.get(&[x, y, z]).into_iter().flatten() {
                        let known = &self.known[*i as usize];
                        let apart: [f64; 3] = std::array::from_fn(|k| (known.at[k] - at[k]).abs());
                        let far = apart.iter().fold(0.0, |a: f64, b| a.max(*b));
                        if far < best.0 && (0..3).all(|k| apart[k] <= known.off[k] + off[k]) {
                            best = (far, Some(known.at));
                        }
                    }
                }
            }
        }
        best.1.unwrap_or_else(|| {
            self.known.push(Known { at, off });
            at
        })
    }
}
