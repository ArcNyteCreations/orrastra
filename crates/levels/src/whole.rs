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
        let own: Vec<usize> = (0..self.patches.len()).filter(own).collect();
        let long = own.iter().flat_map(|i| {
            let patch = &self.patches[*i];
            (0..3).map(|k| f64::from(patch.high[k] - patch.low[k]))
        });
        let mut places = Places::new(long.fold(0.0, f64::max));
        for i in &own {
            let held = self.read(*i)?;
            for mesh in held.patch.meshes() {
                let whole = &mut all[kinds.len() - mesh.kind as usize];
                let first = whole.points.len() as u32;
                whole.points.extend(held.points(&mesh).iter().map(|p| {
                    let at = std::array::from_fn(|k| held.patch.middle[k] + f64::from(p.at[k]));
                    let at = if own.len() > 1 { places.one(at) } else { at };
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
/// between them. Here such places are one again.
struct Places {
    /// So far apart they can be.
    off: f64,
    known: HashMap<[i64; 3], Vec<[f64; 3]>>,
}

impl Places {
    /// So many times [`Places::off`] a cell is wide. Then a place is seldom near the side of one.
    const CELL: f64 = 64.0;

    /// For patches that are at most so long.
    fn new(long: f64) -> Places {
        Places {
            // a number of 32 bits is off by 2^-25 of itself at the most, and it is half as long as the patch
            off: (long * f64::from(f32::EPSILON)).max(f64::MIN_POSITIVE),
            known: HashMap::new(),
        }
    }

    fn one(&mut self, at: [f64; 3]) -> [f64; 3] {
        let cell = |more: f64| at.map(|x| ((x + more) / (Places::CELL * self.off)).floor() as i64);
        let (low, high) = (cell(-self.off), cell(self.off));
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    let mut known = self.known.get(&[x, y, z]).into_iter().flatten();
                    if let Some(same) = known.find(|p| (0..3).all(|k| (p[k] - at[k]).abs() <= self.off)) {
                        return *same;
                    }
                }
            }
        }
        self.known.entry(cell(0.0)).or_default().push(at);
        at
    }
}
