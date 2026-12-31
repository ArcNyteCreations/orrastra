// SPDX-License-Identifier: GPL-3.0-or-later
//! Levels of a geometry whose points moved while its faces stayed the same: a frame of a simulation, a shape under a hand. Making
//! them anew takes most of its time to find out which triangles a coarse patch can do without. Each point of a coarse patch is a
//! point of the geometry, so here the patches stay and their points go along. How far such a patch is from what it stands for is
//! worked out anew, so where the shape changed much, finer ones are drawn.

use std::sync::Arc;

use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use orrastra_geometry::copies::LOST;
use orrastra_geometry::near::{Points, Triangles};
use orrastra_geometry::{Bench, ColumnKind, Geometry, Held};
use orrastra_store::Block;

use crate::make::{More, Node, Reader, is_normal, is_there, normals};
use crate::soup::{MeshPoint, NOWHERE, Soup, V3};
use crate::{Levels, Patch};

type Place = [f64; 3];

/// What tells geometries with the same faces from others. None for one that is never made by moving another.
pub(crate) fn faces(geometry: &Geometry) -> Option<[u8; 32]> {
    let is_plain = !geometry.may_have_copies() && geometry.whole.get(LOST).is_none();
    let place = geometry.points.get("P")?;
    if !is_plain || place.kind != ColumnKind::Real(3) || geometry.points.many() >= u64::from(NOWHERE) {
        return None;
    }
    let [by_corner, by_point] = normals(geometry);
    let build = &geometry.build;
    let mut key = blake3::Hasher::new();
    key.update(&[u8::from(by_corner.is_some()), u8::from(by_point.is_some())]);
    for rows in [&geometry.points, &geometry.corners, &geometry.faces] {
        key.update(&(rows.cuts.blocks() as u64).to_le_bytes());
        for i in 0..rows.cuts.blocks() {
            key.update(&rows.cuts.of(i).end.to_le_bytes());
        }
    }
    // normals of corners don't go along: nothing says which corners had the same one
    for column in [&build.point, &build.start, &build.closed].into_iter().chain(by_corner) {
        for block in column.blocks() {
            key.update(&block.sum().0);
        }
    }
    Some(*key.finalize().as_bytes())
}

/// Where a point of finer patches is on the patch above them: these points of that one, mixed so.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Hold {
    points: [u32; 3],
    weights: [f32; 3],
}

/// A geometry and its levels, ready for others with the same faces.
pub(crate) struct Base {
    of: Arc<Geometry>,
    levels: Arc<Levels>,
    /// For each patch that stands for others, a [`Hold`] for each of their points.
    holds: Vec<Option<Block>>,
}

/// The points of a geometry, row by row.
struct Rows<'a> {
    place: Reader<'a>,
    normal: Option<Reader<'a>>,
}

impl<'a> Rows<'a> {
    fn new(of: &'a Geometry) -> Result<Rows<'a>> {
        let place = of.points.get("P").context("points without a place")?;
        let [by_corner, by_point] = normals(of);
        let by_point = by_point.filter(|_| by_corner.is_none());
        Ok(Rows {
            place: Reader::new(place, &of.points.cuts),
            normal: by_point.map(|c| Reader::new(c, &of.points.cuts)),
        })
    }

    fn place(&mut self, row: u32) -> Result<V3> {
        self.place.row(u64::from(row))
    }

    /// A point of a patch at its new place, with its new normal if points have normals.
    fn point(&mut self, row: u32, was: &MeshPoint) -> Result<MeshPoint> {
        let at = self.place(row)?;
        match &mut self.normal {
            Some(normal) => {
                let normal = normal.row::<V3>(u64::from(row))?;
                Ok(MeshPoint::new(at, Some(normal).filter(is_normal)))
            }
            None => Ok(MeshPoint { at, ..*was }),
        }
    }
}

/// All its points with their rows: those of its triangles, then of its lines, then of its dots.
fn points(soup: &Soup) -> impl Iterator<Item = (Place, u32)> {
    let parts = soup.parts.iter();
    parts.flat_map(|part| {
        part.points
            .iter()
            .zip(&part.from)
            .map(|(p, row)| (p.at.map(f64::from), *row))
    })
}

fn less(a: Place, b: Place) -> Place {
    std::array::from_fn(|k| a[k] - b[k])
}

fn long(a: Place) -> f64 {
    a.iter().map(|x| x * x).sum::<f64>().sqrt()
}

/// A mix of three.
fn mixed(of: [Place; 3], weights: [f32; 3]) -> Place {
    std::array::from_fn(|k| (0..3).map(|i| of[i][k] * f64::from(weights[i])).sum())
}

/// What becomes of a patch.
enum New {
    /// Nothing comes before it: it is the geometry itself.
    Leaf(Patch, Block),
    /// How far it is from the patches right below it.
    Off(f32),
}

impl Base {
    /// None when it can't be: something in it was left out, or lost.
    pub fn new(bench: &Bench, of: Arc<Geometry>, levels: Arc<Levels>) -> Result<Option<Base>> {
        if levels.moved || levels.partly || !levels.things.is_empty() || levels.patches.is_empty() {
            return Ok(None);
        }
        let from = of.clone();
        let all_there = bench.job.share(of.points.cuts.blocks(), move |i| {
            let place = from.points.get("P").context("points without a place")?;
            place.block(i, |rows: &[f32]| rows.iter().all(|x| x.is_finite()))
        })?;
        if all_there.contains(&false) {
            return Ok(None);
        }
        let (from, job, store) = (levels.clone(), bench.job.clone(), bench.store.clone());
        let holds = bench.job.share(levels.patches.len(), move |i| {
            let hold = holds(&from, i, &|| job.check())?;
            hold.map(|hold| store.put(bytemuck::cast_slice(&hold))).transpose()
        })?;
        Ok(Some(Base { of, levels, holds }))
    }

    pub fn is_lost(&self) -> bool {
        self.levels.is_lost() || self.holds.iter().flatten().any(Block::is_lost)
    }

    /// The levels of another geometry with the same [`faces`]. None when they have to be made anew: a point is nowhere, or points
    /// that were one went apart.
    pub fn moved(self: &Arc<Base>, bench: &Bench, now: &Arc<Geometry>) -> Result<Option<Levels>> {
        let patches = &self.levels.patches;
        let (base, geometry, store) = (self.clone(), now.clone(), bench.store.clone());
        let new = bench.job.share(patches.len(), move |i| {
            let mut now = Rows::new(&geometry)?;
            if let Some(holds) = &base.holds[i] {
                return base.off(i, holds, &mut now).map(|off| Some(New::Off(off)));
            }
            let held = base.levels.read(i)?;
            let unlit = MeshPoint::new([0.0; 3], None);
            for [kept, gone] in held.merged() {
                let [kept, gone] = [now.point(*kept, &unlit)?, now.point(*gone, &unlit)?];
                if kept != gone {
                    return Ok(None);
                }
            }
            let mut soup = held.as_it_is();
            for part in &mut soup.parts {
                for (point, row) in part.points.iter_mut().zip(&part.from) {
                    *point = now.point(*row, point)?;
                    if !is_there(point.at) {
                        return Ok(None);
                    }
                }
            }
            let bounds = soup.bounds().context("a patch of nothing")?;
            let bounds = bounds.map(|end| end.map(f64::from));
            let made = Node::new(&store, soup, bounds, 0.0, More::default())?;
            Ok(Some(New::Leaf(made.patch, made.block)))
        })?;
        // from the finest up: how far each is, and the box around it
        let mut sizes = vec![([[f64::MAX; 3], [f64::MIN; 3]], 0f32); patches.len()];
        let mut done = Vec::with_capacity(patches.len());
        for (i, new) in new.into_iter().enumerate().rev() {
            let Some(new) = new else { return Ok(None) };
            let (size, leaf) = match new {
                New::Leaf(patch, block) => {
                    let end = |end: V3| -> Place { std::array::from_fn(|k| patch.middle[k] + f64::from(end[k])) };
                    (([end(patch.low), end(patch.high)], 0.0), Some((patch, block)))
                }
                New::Off(off) => {
                    let ([mut low, mut high], mut error) = sizes[i];
                    for ([a, b], finer) in &sizes[patches[i].finer()] {
                        low = std::array::from_fn(|k| low[k].min(a[k]));
                        high = std::array::from_fn(|k| high[k].max(b[k]));
                        error = error.max(*finer);
                    }
                    (([low, high], error + off), None)
                }
            };
            sizes[i] = size;
            done.push(leaf);
        }
        done.reverse();
        let (base, geometry, store) = (self.clone(), now.clone(), bench.store.clone());
        let done = Arc::new(done);
        let made = bench.job.share(patches.len(), move |i| {
            let old = &base.levels.patches[i];
            let (patch, block) = match &done[i] {
                Some(leaf) => leaf.clone(),
                None => {
                    let (mut was, mut now) = (Rows::new(&base.of)?, Rows::new(&geometry)?);
                    let mut soup = base.levels.read(i)?.as_it_is();
                    for part in &mut soup.parts {
                        for (point, row) in part.points.iter_mut().zip(&part.from) {
                            let (before, new) = (was.place(*row)?, now.point(*row, point)?);
                            // one of a crowd stands a little beside its place, as the crowd was made larger
                            let at = std::array::from_fn(|k| new.at[k] + (point.at[k] - before[k]));
                            *point = MeshPoint { at, ..new };
                        }
                    }
                    let (bounds, error) = sizes[i];
                    let node = Node::new(&store, soup, bounds, error, More::default())?;
                    (node.patch, node.block)
                }
            };
            let (first, many) = (old.first, old.many);
            Ok((Patch { first, many, ..patch }, block))
        })?;
        let (patches, blocks) = made.into_iter().unzip();
        Ok(Some(Levels {
            patches,
            blocks,
            moved: true,
            ..Levels::default()
        }))
    }

    /// How far a patch is from those right below it now, from how each of their points and the place it had on this one moved.
    fn off(&self, i: usize, holds: &Block, now: &mut Rows) -> Result<f32> {
        let mut was = Rows::new(&self.of)?;
        let mut way =
            |row: u32| Ok::<_, anyhow::Error>(less(now.place(row)?.map(f64::from), was.place(row)?.map(f64::from)));
        let patch = &self.levels.patches[i];
        let finer = self.levels.patches[patch.finer()].iter();
        let own = f64::from(patch.error - finer.map(|finer| finer.error).fold(0.0, f32::max));
        let mut ours = vec![];
        for (at, row) in points(&self.levels.read(i)?.as_it_is()) {
            ours.push((at, way(row)?));
        }
        let bytes = holds.read()?;
        let mut holds = bytemuck::cast_slice::<u8, Hold>(&bytes).iter();
        let mut most = own.max(0.0);
        for finer in patch.finer() {
            for ((at, row), hold) in points(&self.levels.read(finer)?.as_it_is()).zip(&mut holds) {
                let on = hold.points.map(|p| ours[p as usize]);
                let before = less(at, mixed(on.map(|p| p.0), hold.weights));
                let apart = less(way(row)?, mixed(on.map(|p| p.1), hold.weights));
                let after = std::array::from_fn(|k| before[k] + apart[k]);
                most = most.max(long(after).min(own + long(apart)));
            }
        }
        // a hair more, as 32 bits have it
        Ok((most as f32).next_up())
    }
}

/// Where each point of the patches right below one is on that one. None when there are none.
fn holds(levels: &Levels, i: usize, check: &dyn Fn() -> Result<()>) -> Result<Option<Vec<Hold>>> {
    let patch = &levels.patches[i];
    if patch.finer().is_empty() {
        return Ok(None);
    }
    let soup = levels.read(i)?.as_it_is();
    let place = |kind: usize| {
        soup.parts[kind]
            .points
            .iter()
            .map(|p| p.at.map(f64::from))
            .collect::<Vec<_>>()
    };
    let many = soup.parts[0].corners.len();
    let held = Held {
        place: place(0),
        point: soup.parts[0].corners.iter().map(|c| *c as usize).collect(),
        start: (0..=many).step_by(3).collect(),
        closed: vec![true; many / 3],
    };
    let triangles = Triangles::new(&held, check)?;
    let dots = [1, 2].map(|kind| Points::new(place(kind), check));
    let mut holds = vec![];
    for finer in patch.finer() {
        check()?;
        let finer = levels.read(finer)?.as_it_is();
        for (kind, part) in finer.parts.iter().enumerate() {
            let first = soup.parts[..kind].iter().map(|part| part.points.len()).sum::<usize>();
            for p in &part.points {
                let at = p.at.map(f64::from);
                let on = match kind {
                    0 => triangles.nearest(at).map(|on| Hold {
                        points: triangles.corners[on.triangle].map(|c| held.point[c] as u32),
                        weights: on.weights.map(|x| x as f32),
                    }),
                    _ => {
                        let dots = dots[kind - 1].as_ref().map_err(|e| anyhow::anyhow!("{e:#}"))?;
                        dots.nearest(at, 1).first().map(|(_, i)| Hold {
                            points: [(first + i) as u32; 3],
                            weights: [1.0, 0.0, 0.0],
                        })
                    }
                };
                // where nothing of its kind is left, any place will do
                holds.push(on.unwrap_or(Hold {
                    points: [0; 3],
                    weights: [1.0, 0.0, 0.0],
                }));
            }
        }
    }
    Ok(Some(holds))
}
