// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes the levels of a geometry, from its own triangles, lines, dots and copies up to one patch for all.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use orrastra_geometry::copies::{Copy, DEEPEST, LOST, Turn, for_normals, turned, volume};
use orrastra_geometry::{Bench, Column, ColumnKind, Cuts, Geometry};
use orrastra_store::{Block, Bytes, Lost, Store};

use crate::moved::{self, Base};
use crate::record;
use crate::soup::{KINDS, MeshPoint, Soup, Traced, V3, morton, sub};
use crate::spill::{HEAP, Heap, heaps, read};
use crate::{Group, Levels, Patch, Spot};

/// So many triangles, lines or dots are in the mesh of a patch, or a little more.
const MESH: usize = 4096;
/// So many copies are in a patch, and so many triangles in the mesh that stands for them.
const COPIES: usize = 1024;
const STAND: usize = 1024;
/// As many triangles stand for one thing where many copies of it are one mesh.
const FAR: usize = 24;
/// Each patch stands for so many others at most.
const WIDE: usize = 4;
/// What took longer to make is kept on the disk for the next time.
const LONG: Duration = Duration::from_millis(200);
/// Of more copies than this it is not kept in which order they lie, as each block of them is then read by too many others.
const ORDERED: u64 = 1 << 23;
/// So many orders are known at most.
const ORDERS: usize = 4;
/// So many geometries are kept at most for others to be made from.
const BASES: usize = 8;

/// Makes levels, and knows those that someone still has.
#[derive(Default)]
pub struct Maker {
    known: Mutex<HashMap<usize, Known>>,
    /// What took long and isn't on the disk yet, by the key it is found by there.
    unkept: Mutex<Vec<([u8; 32], Weak<Levels>)>>,
    /// Of the last crowds: a hand that drags changes how copies look far more often than where they are.
    orders: Mutex<Vec<([u8; 32], Order)>>,
    /// By the faces of a geometry, see [`moved::faces`]: the last one with these that was made as fine as can be.
    made: Mutex<HashMap<[u8; 32], Known>>,
    /// What others with the same faces were made from, the last one used at the end.
    bases: Mutex<Vec<([u8; 32], Arc<Base>)>>,
    /// Those that were moved, by their geometry, as long as someone has them.
    moved: Mutex<HashMap<usize, Known>>,
}

/// Which copies lie together: the rows of each heap, those of one leaf after the other.
type Order = Arc<Vec<Block>>;

/// What levels were made of, and the levels.
type Known = (Weak<Geometry>, Weak<Levels>);

/// A branch that is made, with all patches it stands for.
pub(crate) struct Node {
    pub patch: Patch,
    pub block: Block,
    finer: Vec<Node>,
}

/// A branch, and what is shown for it, counted from where the geometry counts: a mesh, and some of the copies.
struct Branch {
    node: Node,
    soup: Soup,
    crowd: Vec<Stand>,
}

/// A copy that stands for others around it too, and is larger for that.
#[derive(Clone)]
struct Stand {
    /// A few triangles that look like its thing, and how far they are from it.
    what: Arc<(Soup, f32)>,
    turn: Turn,
    place: [f64; 3],
    /// The middle of its thing's lowest side, where it stands: it grows from there.
    foot: [f64; 3],
    /// How long it is from corner to corner.
    long: f64,
    /// No length grows more than this.
    stretch: f64,
}

/// A copy, or where one is to be.
#[derive(Clone, std::marker::Copy, Pod, Zeroable)]
#[repr(C)]
struct Placed {
    turn: [V3; 3],
    place: V3,
    thing: u32,
    empty: u32,
    id: i64,
}

/// In place of its thing, for a copy that nothing can be seen of.
const UNSEEN: u32 = u32::MAX;

/// Where a row is.
#[derive(Clone, std::marker::Copy, Pod, Zeroable)]
#[repr(C)]
struct RowAt {
    place: V3,
    empty: u32,
    row: u64,
}

fn is_known(known: &Mutex<HashMap<usize, Known>>, geometry: &Arc<Geometry>) -> Option<Arc<Levels>> {
    let known = known.lock().unwrap_or_else(PoisonError::into_inner);
    let (of, levels) = known.get(&Arc::as_ptr(geometry).addr())?;
    let levels = of.ptr_eq(&Arc::downgrade(geometry)).then(|| levels.upgrade())??;
    (!levels.is_lost()).then_some(levels)
}

impl Maker {
    pub fn new() -> Maker {
        Maker::default()
    }

    /// Whether they are there without any work.
    pub fn has(&self, geometry: &Arc<Geometry>) -> Option<Arc<Levels>> {
        is_known(&self.known, geometry)
    }

    /// Whether they are there, though maybe only moved.
    pub fn has_soon(&self, geometry: &Arc<Geometry>) -> Option<Arc<Levels>> {
        self.has(geometry).or_else(|| is_known(&self.moved, geometry))
    }

    /// The levels of a geometry and of all that it has copies of. From the disk when they were made before.
    pub fn make(&self, bench: &Bench, geometry: &Arc<Geometry>) -> Result<Arc<Levels>> {
        self.of(bench, geometry, DEEPEST)
    }

    /// Levels that are there soon, for a geometry that others follow at once: when one with the same faces was there before, its
    /// patches with their points moved. See [`Levels::moved`].
    pub fn soon(&self, bench: &Bench, geometry: &Arc<Geometry>) -> Result<Arc<Levels>> {
        match self.moved(bench, geometry, true)? {
            Some(moved) => Ok(moved),
            None => self.make(bench, geometry),
        }
    }

    /// The same when it takes no longer than to move them. None when there is nothing yet to move them from.
    pub fn at_once(&self, bench: &Bench, geometry: &Arc<Geometry>) -> Result<Option<Arc<Levels>>> {
        self.moved(bench, geometry, false)
    }

    /// `may_begin`: also with a base that has to be made first.
    fn moved(&self, bench: &Bench, geometry: &Arc<Geometry>, may_begin: bool) -> Result<Option<Arc<Levels>>> {
        if let Some(known) = self.has_soon(geometry) {
            return Ok(Some(known));
        }
        let Some(faces) = moved::faces(geometry) else {
            return Ok(None);
        };
        let base = match self.base_there(&faces) {
            None if may_begin => self.base(bench, &faces),
            there => Ok(there),
        };
        let moved = base.and_then(|base| match base {
            Some(base) => base.moved(bench, geometry),
            None => Ok(None),
        });
        match moved {
            Ok(Some(new)) => {
                let new = Arc::new(new);
                let mut moved = self.moved.lock().unwrap_or_else(PoisonError::into_inner);
                moved.retain(|_, (of, levels)| of.strong_count() > 0 && levels.strong_count() > 0);
                let of = (Arc::downgrade(geometry), Arc::downgrade(&new));
                moved.insert(Arc::as_ptr(geometry).addr(), of);
                Ok(Some(new))
            }
            Ok(None) => Ok(None),
            // nobody makes the old one again, so it can't stand in the way of the new one
            Err(e) if e.chain().any(|e| e.is::<Lost>()) => {
                self.forget(&faces);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Nothing is made from what is known of these faces any more.
    fn forget(&self, faces: &[u8; 32]) {
        let mut bases = self.bases.lock().unwrap_or_else(PoisonError::into_inner);
        bases.retain(|(of, _)| of != faces);
        self.made.lock().unwrap_or_else(PoisonError::into_inner).remove(faces);
    }

    fn base_there(&self, faces: &[u8; 32]) -> Option<Arc<Base>> {
        let mut bases = self.bases.lock().unwrap_or_else(PoisonError::into_inner);
        let i = bases.iter().position(|(of, base)| of == faces && !base.is_lost())?;
        bases[i..].rotate_left(1);
        bases.last().map(|(_, base)| base.clone())
    }

    fn base(&self, bench: &Bench, faces: &[u8; 32]) -> Result<Option<Arc<Base>>> {
        // let go of at once: whoever makes levels of anything needs it too
        let made = {
            let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            made.get(faces).map(|(of, levels)| (of.upgrade(), levels.upgrade()))
        };
        let Some((Some(of), Some(levels))) = made else {
            return Ok(None);
        };
        let Some(base) = Base::new(bench, of, levels)?.map(Arc::new) else {
            return Ok(None);
        };
        let mut bases = self.bases.lock().unwrap_or_else(PoisonError::into_inner);
        bases.retain(|(of, _)| of != faces);
        if bases.len() == BASES {
            bases.remove(0);
        }
        bases.push((*faces, base.clone()));
        Ok(Some(base))
    }

    /// Whether [`Maker::keep`] has something to do.
    pub fn has_unkept(&self) -> bool {
        let unkept = self.unkept.lock().unwrap_or_else(PoisonError::into_inner);
        unkept.iter().any(|(_, levels)| levels.strong_count() > 0)
    }

    /// Writes what took long to make to the disk, for the next time, as far as someone still has it. For when nobody changes
    /// anything: a drag makes a lot that is gone at once.
    pub fn keep(&self, bench: &Bench) -> Result<()> {
        let next = || self.unkept.lock().unwrap_or_else(PoisonError::into_inner).pop();
        // one by one: when the job is stopped, the rest is there for the next one
        while bench.job.check().is_ok()
            && let Some((key, levels)) = next()
        {
            if let Some(levels) = levels.upgrade().filter(|_| bench.store.keeps()) {
                // a full disk only means that they are made again the next time
                let _ = bench
                    .store
                    .keep(&key, &record::write(&levels), levels.all_blocks().iter());
            }
        }
        bench.job.check()
    }

    fn of(&self, bench: &Bench, geometry: &Arc<Geometry>, deep: usize) -> Result<Arc<Levels>> {
        if let Some(known) = self.has(geometry) {
            return Ok(known);
        }
        let began = Instant::now();
        let key = record::key(geometry, deep);
        let kept = bench.store.record(&key).and_then(|r| record::read(&r, &bench.store));
        let levels = match kept {
            Some(kept) => kept,
            None => {
                let made = Arc::new(self.made(bench, geometry, deep)?);
                if began.elapsed() > LONG {
                    let mut unkept = self.unkept.lock().unwrap_or_else(PoisonError::into_inner);
                    unkept.retain(|(_, levels)| levels.strong_count() > 0);
                    unkept.push((key, Arc::downgrade(&made)));
                }
                made
            }
        };
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() > 1000 && known.len() == known.capacity() {
            known.retain(|_, (of, levels)| of.strong_count() > 0 && levels.strong_count() > 0);
        }
        let of = (Arc::downgrade(geometry), Arc::downgrade(&levels));
        known.insert(Arc::as_ptr(geometry).addr(), of.clone());
        drop(known);
        if let Some(faces) = moved::faces(geometry) {
            // the newest one is the best to move on from
            let is_old = |(of, _): &([u8; 32], _)| *of == faces;
            self.bases
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|base| !is_old(base));
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            if made.len() > 1000 && made.len() == made.capacity() {
                made.retain(|_, (of, levels)| of.strong_count() > 0 && levels.strong_count() > 0);
            }
            made.insert(faces, of);
        }
        Ok(levels)
    }

    fn made(&self, bench: &Bench, geometry: &Arc<Geometry>, deep: usize) -> Result<Levels> {
        let mut roots = vec![];
        let bounds = geometry.bounds_of_points(bench)?.unwrap_or_default();
        let faces = Faces::of(geometry);
        for kind in [3, 2] {
            if faces.has(kind)? {
                let (from, blocks) = (faces.clone(), geometry.faces.cuts.blocks());
                let many = geometry.corners.many();
                roots.extend(match kind {
                    3 => primitives::<3>(bench, blocks, many, bounds, move |i, with| from.triangles(i, with))?,
                    _ => primitives::<2>(bench, blocks, many, bounds, move |i, with| from.lines(i, with))?,
                });
            }
        }
        let copies = geometry.may_have_copies();
        let mut things = vec![];
        let mut partly = false;
        if copies && deep > 0 {
            for (thing, many) in geometry.things.iter().zip(geometry.many_copies(bench)?) {
                things.push(match many {
                    0 => Arc::new(Levels::nothing()),
                    _ => self.of(bench, thing, deep - 1)?,
                });
            }
            partly = things.iter().any(|thing| thing.partly);
        } else if copies {
            partly = true;
        }
        if geometry.points.many()
            > faces
                .used
                .iter()
                .map(|w| u64::from(w.load(Ordering::Relaxed).count_ones()))
                .sum()
        {
            let (of, used) = (geometry.clone(), faces.used.clone());
            let loose = move |i: usize, with: &mut dyn FnMut([Traced; 1])| {
                let first = of.points.cuts.of(i).start;
                let mut dot = |k: usize, at: V3| {
                    let row = first as usize + k;
                    let used = used
                        .get(row / 64)
                        .is_some_and(|w| w.load(Ordering::Relaxed) >> (row % 64) & 1 == 1);
                    if !used {
                        let point = MeshPoint::new(at, None);
                        with([Traced {
                            point,
                            from: row as u32,
                        }]);
                    }
                };
                if copies {
                    let all = of.copies_in(i)?.into_iter().enumerate();
                    let points = all.filter(|(_, copy)| copy.thing.is_none());
                    points.for_each(|(k, copy)| dot(k, copy.place.map(|x| x as f32)));
                    return Ok(());
                }
                let place = of.points.get("P").context("points without a place")?;
                place.block(i, |rows: &[f32]| {
                    rows.as_chunks::<3>().0.iter().enumerate().for_each(|(k, p)| dot(k, *p));
                })
            };
            let blocks = geometry.points.cuts.blocks();
            roots.extend(primitives::<1>(bench, blocks, geometry.points.many(), bounds, loose)?);
        }
        let mut lost = vec![];
        if things.iter().any(|thing| !thing.patches.is_empty()) {
            lost = first_lost(geometry, &things)?;
            roots.extend(self.spread(bench, geometry, &things, bounds)?);
        }
        let root = match roots.len() {
            0 | 1 => roots.pop(),
            _ => Some(above(&bench.store, roots, MESH)?),
        };
        let root = root.map(|root| coarser(&bench.store, root)).transpose()?;
        let levels = Levels::laid_out(root, things, partly);
        if let Some(name) = geometry.whole.get(LOST).filter(|c| c.kind == ColumnKind::Text) {
            let at = levels.patches.first().map_or([0.0; 3], |patch| patch.middle);
            lost.extend(name.all_texts()?.into_iter().map(|name| (name, at)));
        }
        Ok(Levels { lost, ..levels })
    }

    /// The levels of a mesh: its points in meters, and three of them for each triangle.
    pub fn of_mesh(bench: &Bench, points: &[MeshPoint], triangles: &[[u32; 3]]) -> Result<Levels> {
        let traced = |from: u32| Traced {
            point: points[from as usize],
            from,
        };
        let all: Vec<[Traced; 3]> = triangles.iter().map(|t| t.map(traced)).collect();
        let heaps = all.chunks(HEAP as usize).count();
        let root = if heaps > 1 {
            let mut bounds = [[f32::MAX; 3], [f32::MIN; 3]];
            for p in points {
                bounds[0] = std::array::from_fn(|k| bounds[0][k].min(p.at[k]));
                bounds[1] = std::array::from_fn(|k| bounds[1][k].max(p.at[k]));
            }
            let many = all.len() as u64 * 3;
            primitives::<3>(bench, heaps, many, bounds, move |i, with| {
                let from = i * HEAP as usize;
                let to = all.len().min(from + HEAP as usize);
                all[from..to].iter().for_each(|t| with(*t));
                Ok(())
            })?
        } else {
            match all.is_empty() {
                true => None,
                false => Some(grown(&bench.store, all, false, &|| bench.job.check())?),
            }
        };
        let root = root.map(|root| coarser(&bench.store, root)).transpose()?;
        Ok(Levels::laid_out(root, vec![], false))
    }
}

impl Levels {
    fn nothing() -> Levels {
        Levels::laid_out(None, vec![], false)
    }

    /// The patches of a tree one after the other, those that one stands for together.
    fn laid_out(root: Option<Branch>, things: Vec<Arc<Levels>>, partly: bool) -> Levels {
        let (mut patches, mut blocks) = (vec![], vec![]);
        let mut next: std::collections::VecDeque<Node> = root.into_iter().map(|b| b.node).collect();
        let mut first = next.len();
        while let Some(mut node) = next.pop_front() {
            (node.patch.first, node.patch.many) = (first as u32, node.finer.len() as u32);
            first += node.finer.len();
            patches.push(node.patch);
            blocks.push(node.block);
            next.extend(node.finer);
        }
        Levels {
            patches,
            blocks,
            things,
            lost: vec![],
            partly,
            far: Default::default(),
            moved: false,
        }
    }

    /// A few triangles that look like it from far away, counted as it counts, and how far they are from it.
    fn far(&self) -> Result<&Arc<(Soup, f32)>> {
        if let Some(known) = self.far.get() {
            return Ok(known);
        }
        let mut far = (Soup::default(), 0.0);
        if let Some(patch) = self.patches.first() {
            let mut crowd = vec![];
            far.0 = self.read(0)?.soup();
            far.1 = simpler(&mut far.0, &mut crowd, patch.error, FAR);
            crowd.iter().for_each(|one| far.0.add(&one.soup()));
        }
        Ok(self.far.get_or_init(|| Arc::new(far)))
    }
}

/// Reads rows here and there in a column, and has the last few blocks at hand.
pub(crate) struct Reader<'a> {
    column: &'a Column,
    cuts: &'a Cuts,
    held: Vec<(usize, u64, Arc<Bytes>)>,
    last: usize,
}

impl<'a> Reader<'a> {
    pub fn new(column: &'a Column, cuts: &'a Cuts) -> Reader<'a> {
        Reader {
            column,
            cuts,
            held: vec![],
            last: 0,
        }
    }

    pub fn row<T: Pod>(&mut self, row: u64) -> Result<T> {
        let size = size_of::<T>();
        let there = |(_, first, bytes): &(usize, u64, Arc<Bytes>)| {
            let at = usize::try_from(row.checked_sub(*first)?).ok()? * size;
            bytes.get(at..at + size).map(|b| *bytemuck::from_bytes(b))
        };
        if let Some(found) = self.held.get(self.last).and_then(there) {
            return Ok(found);
        }
        if let Some(i) = self.held.iter().position(|held| there(held).is_some()) {
            self.last = i;
        } else {
            ensure!(row < self.cuts.rows(), "a face goes through a point that isn't there");
            let block = self.cuts.block_of(row);
            let held = (block, self.cuts.of(block).start, self.column.blocks()[block].read()?);
            if self.held.len() >= 16 {
                self.held.remove(0);
            }
            self.held.push(held);
            self.last = self.held.len() - 1;
        }
        there(&self.held[self.last]).context("a row that isn't there")
    }
}

/// The faces and curves of a geometry, block by block.
#[derive(Clone)]
struct Faces {
    of: Arc<Geometry>,
    /// Which points are part of a face or curve, a bit for each. Known once the faces and lines were gone through.
    used: Arc<Vec<AtomicU64>>,
}

impl Faces {
    fn of(geometry: &Arc<Geometry>) -> Faces {
        let words = match geometry.corners.many() {
            0 => 0,
            _ => geometry.points.many().div_ceil(64),
        };
        Faces {
            of: geometry.clone(),
            used: Arc::new((0..words).map(|_| AtomicU64::new(0)).collect()),
        }
    }

    /// Whether there are any faces (3), or curves (2). Faces of two points are lines too.
    fn has(&self, kind: usize) -> Result<bool> {
        let closed = &self.of.build.closed;
        for i in 0..closed.blocks().len() {
            if closed.block(i, |rows: &[u8]| rows.iter().any(|c| (*c != 0) == (kind == 3)))? {
                return Ok(true);
            }
        }
        if kind == 3 {
            return Ok(false);
        }
        let start = &self.of.build.start;
        let mut before = None;
        for i in 0..start.blocks().len() {
            let mut is_two = |now: i64| before.replace(now).is_some_and(|before| now - before == 2);
            if start.block(i, |rows: &[i64]| rows.iter().any(|now| is_two(*now)))? {
                return Ok(true);
            }
        }
        Ok(before.is_some_and(|last| self.of.corners.many() as i64 - last == 2))
    }

    /// Goes through faces that are `closed`, or curves: gives the points of each.
    fn each(&self, i: usize, closed: bool, with: &mut dyn FnMut(&[Traced])) -> Result<()> {
        let of = &self.of;
        let faces = &of.faces.cuts;
        let mut starts = of.build.start.block(i, |rows: &[i64]| rows.to_vec())?;
        starts.push(match i + 1 < faces.blocks() {
            true => of
                .build
                .start
                .block(i + 1, |rows: &[i64]| rows.first().copied())?
                .unwrap_or(0),
            false => of.corners.many() as i64,
        });
        let is_closed = of.build.closed.block(i, |rows: &[u8]| rows.to_vec())?;
        let [by_corner, by_point] = normals(of);
        let mut point = Reader::new(&of.build.point, &of.corners.cuts);
        let place = of.points.get("P").context("points without a place")?;
        let mut place = Reader::new(place, &of.points.cuts);
        let mut normal = match (by_corner, by_point) {
            (Some(c), _) => Some((Reader::new(c, &of.corners.cuts), true)),
            (None, c) => c.map(|c| (Reader::new(c, &of.points.cuts), false)),
        };
        let mut points = vec![];
        for (ends, _) in starts.windows(2).zip(is_closed).filter(|(_, c)| (*c != 0) == closed) {
            let (from, to) = (ends[0], ends[1]);
            ensure!(0 <= from && from <= to, "a face goes through a point that isn't there");
            points.clear();
            for corner in from as u64..to as u64 {
                let row = point.row::<i64>(corner)? as u64;
                let at = place.row::<V3>(row)?;
                let normal = match &mut normal {
                    Some((of, by_corner)) => Some(of.row::<V3>(if *by_corner { corner } else { row })?),
                    None => None,
                };
                points.push(Traced {
                    point: MeshPoint::new(at, normal.filter(is_normal)),
                    from: row as u32,
                });
                // a curve of one point is a point
                if closed || to - from > 1 {
                    self.used[row as usize / 64].fetch_or(1 << (row % 64), Ordering::Relaxed);
                }
            }
            with(&points);
        }
        Ok(())
    }

    fn triangles(&self, i: usize, with: &mut dyn FnMut([Traced; 3])) -> Result<()> {
        self.each(i, true, &mut |points| match points.len() {
            0..3 => {}
            3 => with([points[0], points[1], points[2]]),
            _ => {
                let face = orrastra_geometry::Held {
                    place: points.iter().map(|p| p.point.at.map(f64::from)).collect(),
                    point: (0..points.len()).collect(),
                    start: vec![0, points.len()],
                    closed: vec![true],
                };
                face.triangles(0, &mut |t| with(t.map(|k| points[k])));
            }
        })?;
        Ok(())
    }

    fn lines(&self, i: usize, with: &mut dyn FnMut([Traced; 2])) -> Result<()> {
        self.each(i, false, &mut |points| {
            points.windows(2).for_each(|w| with([w[0], w[1]]))
        })?;
        // faces of two points are lines too
        self.each(i, true, &mut |points| {
            if let [a, b] = points {
                with([*a, *b]);
            }
        })
    }
}

/// The normals of a geometry by corner, and by point for where it has none of those.
pub(crate) fn normals(of: &Geometry) -> [Option<&Column>; 2] {
    [&of.corners, &of.points].map(|rows| rows.get("N").filter(|c| c.kind == ColumnKind::Real(3)))
}

pub(crate) fn is_normal(n: &V3) -> bool {
    n.iter().any(|x| *x != 0.0) && is_there(*n)
}

pub(crate) fn is_there(at: V3) -> bool {
    at.iter().all(|x| x.is_finite())
}

/// The tree of triangles, lines or dots: `N` points each. `many` is about how many corners there are.
fn primitives<const N: usize>(
    bench: &Bench,
    blocks: usize,
    many: u64,
    bounds: [V3; 2],
    each: impl Fn(usize, &mut dyn FnMut([Traced; N])) -> Result<()> + Send + Sync + 'static,
) -> Result<Option<Branch>>
where
    [Traced; N]: Pod,
{
    let store = bench.store.clone();
    let check = || bench.job.check();
    if many <= HEAP * N as u64 {
        let mut all = vec![];
        for i in 0..blocks {
            check()?;
            each(i, &mut |one| {
                if one.iter().all(|p| is_there(p.point.at)) {
                    all.push(one);
                }
            })?;
        }
        return match all.is_empty() {
            true => Ok(None),
            false => grown(&store, all, false, &check).map(Some),
        };
    }
    let heaps = heaps(bench, blocks, bounds, HEAP, move |i, with| {
        each(i, &mut |one: [Traced; N]| {
            if one.iter().all(|p| is_there(p.point.at)) {
                let middle = std::array::from_fn(|k| one.iter().map(|p| p.point.at[k] / N as f32).sum());
                with(middle, one);
            }
        })
    })?;
    let (heaps, job) = (Arc::new(heaps), bench.job.clone());
    let is_part = heaps.len() > 1;
    let roots = bench.job.share(heaps.len(), move |i| {
        let grown = grown::<N>(&store, read(&heaps[i])?, is_part, &|| job.check())?;
        Ok((grown.node, vec![])) // of thousands, the meshes would be too much
    })?;
    joined(bench, roots, MESH)
}

/// Ever fewer branches above these, until there is one. They lie together in their order.
fn joined(bench: &Bench, mut nodes: Vec<(Node, Vec<Stand>)>, most: usize) -> Result<Option<Branch>> {
    while nodes.len() > 1 {
        let many = nodes.len().div_ceil(WIDE);
        let mut left = nodes.into_iter();
        let groups = (0..many).map(|_| Mutex::new(Some(left.by_ref().take(WIDE).collect::<Vec<_>>())));
        let (groups, store) = (groups.collect::<Vec<_>>(), bench.store.clone());
        nodes = bench.job.share(many, move |i| {
            let taken = groups[i].lock().unwrap_or_else(PoisonError::into_inner).take();
            let mut finer = taken.expect("each is taken once");
            if finer.len() == 1 {
                return Ok(finer.remove(0));
            }
            let finer = finer.into_iter().map(Branch::read).collect::<Result<_>>()?;
            let above = above(&store, finer, most)?;
            // a mesh is read again, with what is loose in it
            let crowd = if above.soup.many() == 0 { above.crowd } else { vec![] };
            Ok((above.node, crowd))
        })?;
    }
    nodes.pop().map(Branch::read).transpose()
}

impl Branch {
    /// How many triangles, lines and dots.
    fn many(&self) -> usize {
        self.soup.many() + self.crowd.iter().map(Stand::many).sum::<usize>()
    }

    /// Its mesh is read again, if it is one.
    fn read((node, crowd): (Node, Vec<Stand>)) -> Result<Branch> {
        if !crowd.is_empty() {
            let soup = Soup::default();
            return Ok(Branch { node, soup, crowd });
        }
        let bytes = node.block.read()?;
        let soup = crate::Held {
            patch: node.patch,
            bytes,
        }
        .soup();
        Ok(Branch { node, soup, crowd })
    }

    /// A patch that shows this, which is `error` away from what it stands for. `bounds` holds all of that.
    fn new(
        store: &Store,
        soup: Soup,
        crowd: Vec<Stand>,
        bounds: [[f64; 3]; 2],
        error: f32,
        more: More,
    ) -> Result<Branch> {
        let mut drawn = soup.clone();
        crowd.iter().for_each(|one| drawn.add(&one.soup()));
        let node = Node::new(store, drawn, bounds, error, more)?;
        Ok(Branch { node, soup, crowd })
    }
}

impl Node {
    /// See [`Branch::new`].
    pub fn new(store: &Store, mut drawn: Soup, bounds: [[f64; 3]; 2], error: f32, more: More) -> Result<Node> {
        let [low, high] = bounds;
        let middle: [f64; 3] = std::array::from_fn(|k| (low[k] + high[k]) / 2.0);
        // a hair wider than it is as 64 bits have it
        let own = |p: [f64; 3], up: bool| -> V3 {
            std::array::from_fn(|k| {
                let x = (p[k] - middle[k]) as f32;
                if up { x.next_up() } else { x.next_down() }
            })
        };
        for p in drawn.parts.iter_mut().flat_map(|part| &mut part.points) {
            p.at = std::array::from_fn(|k| (f64::from(p.at[k]) - middle[k]) as f32);
        }
        let hem = drawn.hem(error);
        let mut patch = Patch {
            middle,
            low: own(low, false),
            high: own(high, true),
            error,
            hem,
            copies: more.copies.len() as u32,
            groups: more.groups.len() as u32,
            merged: more.merged.len() as u32,
            ..Patch::zeroed()
        };
        let points = drawn
            .parts
            .iter()
            .map(|part| 21 * part.points.len() + 4 * part.corners.len() + 16);
        let mut bytes: Vec<u8> = Vec::with_capacity(points.sum());
        for (part, counts) in drawn.parts.iter().zip(&mut patch.counts) {
            *counts = [part.points.len() as u32, part.corners.len() as u32];
            bytes.extend_from_slice(bytemuck::cast_slice(&part.points));
            bytes.extend_from_slice(bytemuck::cast_slice(&part.corners));
            bytes.resize(bytes.len().next_multiple_of(16), 0);
        }
        for (_, turn, at) in &more.copies {
            let spot: Spot = std::array::from_fn(|k| {
                let [x, y, z] = turn[k].map(|x| x as f32);
                [x, y, z, ((at[k] - middle[k]) * 1000.0) as f32]
            });
            bytes.extend_from_slice(bytemuck::cast_slice(&spot));
        }
        more.copies
            .iter()
            .for_each(|copy| bytes.extend_from_slice(&copy.0.to_le_bytes()));
        bytes.extend_from_slice(bytemuck::cast_slice(&more.groups));
        for part in &drawn.parts {
            bytes.extend_from_slice(bytemuck::cast_slice(&part.from));
        }
        bytes.extend_from_slice(bytemuck::cast_slice(&more.merged));
        for part in &drawn.parts {
            bytes.extend(part.cut.iter().map(|c| u8::from(*c)));
        }
        Ok(Node {
            patch,
            block: store.put(&bytes)?,
            finer: more.finer,
        })
    }
}

/// What a patch holds beside its mesh: the patches it stands for, or copies, each with its id, its turn and where the middle of its
/// thing stands.
#[derive(Default)]
pub(crate) struct More {
    finer: Vec<Node>,
    copies: Vec<(i64, Turn, [f64; 3])>,
    groups: Vec<Group>,
    /// See [`crate::Held::merged`].
    pub merged: Vec<[u32; 2]>,
}

impl Stand {
    /// A piece of a mesh that hangs together with nothing else.
    fn piece(mut soup: Soup) -> Stand {
        let [low, high] = soup.bounds().expect("it has triangles");
        let place = std::array::from_fn(|k| (f64::from(low[k]) + f64::from(high[k])) / 2.0);
        for p in &mut soup.parts[0].points {
            p.at = std::array::from_fn(|k| (f64::from(p.at[k]) - place[k]) as f32);
        }
        let wide = sub(high, low).map(f64::from);
        Stand {
            what: Arc::new((soup, 0.0)),
            turn: std::array::from_fn(|r| std::array::from_fn(|c| f64::from(u8::from(r == c)))),
            place,
            foot: [0.0, 0.0, -wide[2] / 2.0],
            long: wide.iter().map(|x| x * x).sum::<f64>().sqrt(),
            stretch: 1.0,
        }
    }

    fn soup(&self) -> Soup {
        let away = for_normals(&self.turn);
        self.what.0.placed(
            |p| {
                let p = turned(&self.turn, p.map(f64::from));
                std::array::from_fn(|k| (self.place[k] + p[k]) as f32)
            },
            |n| turned(&away, n.map(f64::from)).map(|x| x as f32),
            volume(&self.turn) < 0.0,
        )
    }

    fn many(&self) -> usize {
        self.what.0.many()
    }

    /// So many times as long.
    fn grow(&mut self, much: f64) {
        let foot = turned(&self.turn, self.foot);
        self.place = std::array::from_fn(|k| self.place[k] + foot[k] * (1.0 - much));
        self.turn = self.turn.map(|row| row.map(|x| x * much));
        self.long *= much;
        self.stretch *= much;
    }
}

/// How far a crowd is from what it stands for.
fn off(crowd: &[Stand]) -> f32 {
    crowd
        .iter()
        .map(|one| one.what.1 * one.stretch as f32)
        .fold(0.0, f32::max)
}

/// Leaves out some, so that those left have at most about so many triangles, and makes those larger. Gives how far it is from
/// what it was.
fn fewer(crowd: &mut Vec<Stand>, most: usize) -> f32 {
    let sizes = crowd.iter().map(|one| Size {
        place: one.place,
        long: one.long,
        many: one.many(),
        is_solid: !one.what.0.parts[0].corners.is_empty(),
    });
    let Some((left, more)) = some_of(&sizes.collect::<Vec<_>>(), most) else {
        return off(crowd);
    };
    let grown = left.into_iter().map(|(i, much)| {
        let mut one = crowd[i].clone();
        one.grow(much);
        one
    });
    *crowd = grown.collect();
    off(crowd) + more
}

/// What it takes to know which of many can be left out.
struct Size {
    place: [f64; 3],
    /// See [`Stand::long`].
    long: f64,
    /// Triangles, lines and dots.
    many: usize,
    is_solid: bool,
}

/// Which stay so that there are at most about so many triangles, and how many times as large each is then: together they cover as
/// much as all did, in the same colors. A mesh made of all of them can't do that, as what is small and stands alone is lost
/// first. (Cook et al. 2007, Stochastic Simplification of Aggregate Detail.) And how far it is from what it was. None when all
/// can stay.
fn some_of(all: &[Size], most: usize) -> Option<(Vec<(usize, f64)>, f32)> {
    if all.iter().map(|one| one.many).sum::<usize>() <= most {
        return None;
    }
    let ends = all.iter().fold([[f64::MAX; 3], [f64::MIN; 3]], |[low, high], one| {
        [
            std::array::from_fn(|k| low[k].min(one.place[k])),
            std::array::from_fn(|k| high[k].max(one.place[k])),
        ]
    });
    let wide = (0..3).map(|k| ends[1][k] - ends[0][k]).fold(0.0, f64::max);
    // lines and dots are as thin as before when they are larger, so of them it counts how far apart they are
    let apart = wide / (all.len() as f64).sqrt();
    let area = |one: &Size| {
        let long = if one.is_solid { one.long } else { one.long.max(apart) };
        (long * long).max(1e-30)
    };
    // what is larger than the others is left out less often: each one left stands for the same area, or for itself
    let areas: Vec<[f64; 2]> = all.iter().map(|one| [area(one), one.many as f64]).collect();
    let (mut low, mut high) = (0.0, areas.iter().map(|[area, many]| area * many).sum::<f64>());
    while high > 1.01 * low {
        let each = if low > 0.0 {
            (low * high).sqrt()
        } else {
            high / most as f64
        };
        let many: f64 = areas.iter().map(|[area, many]| (area / each).min(1.0) * many).sum();
        if many > most as f64 {
            low = each;
        } else {
            high = each;
        }
    }
    // evenly over the place: along a line that visits neighbors after each other
    let key = |(one, i): (&Size, u32)| {
        let at = |k: usize| ((one.place[k] - ends[0][k]) / wide.max(f64::MIN_POSITIVE) * 2_097_151.0) as u32;
        (morton(std::array::from_fn(at)), i)
    };
    let mut line: Vec<_> = all.iter().zip(0..).map(key).collect();
    line.sort_unstable();
    let mut sum = 0.5;
    let mut left = vec![];
    for (_, i) in line {
        let area = areas[i as usize][0];
        sum += (area / high).min(1.0);
        if sum >= 1.0 {
            sum -= 1.0;
            left.push((i as usize, (high / area).max(1.0).sqrt()));
        }
    }
    if left.is_empty() {
        let largest = (0..all.len()).max_by(|a, b| areas[*a][0].total_cmp(&areas[*b][0]));
        left.push((largest.expect("there are some"), 1.0));
    }
    // where one is this large in the picture, nobody sees which one it is
    Some((left, (high.sqrt() / 4.0) as f32))
}

/// One that stands for these.
fn above(store: &Store, finer: Vec<Branch>, most: usize) -> Result<Branch> {
    let (mut soup, mut crowd) = (Soup::default(), vec![]);
    let mut bounds = [[f64::MAX; 3], [f64::MIN; 3]];
    let mut error = 0f32;
    let mut nodes = vec![];
    for branch in finer {
        let patch = &branch.node.patch;
        soup.add(&branch.soup);
        crowd.extend(branch.crowd);
        error = error.max(patch.error);
        let end = |ends: [f32; 3], k: usize| patch.middle[k] + f64::from(ends[k]);
        bounds[0] = std::array::from_fn(|k| bounds[0][k].min(end(patch.low, k)));
        bounds[1] = std::array::from_fn(|k| bounds[1][k].max(end(patch.high, k)));
        nodes.push(branch.node);
    }
    soup.tidy();
    let error = simpler(&mut soup, &mut crowd, error, most);
    let more = More {
        finer: nodes,
        ..More::default()
    };
    Branch::new(store, soup, crowd, bounds, error, more)
}

/// Both together have at most about so many triangles then. They were `error` away. Gives how far it is now.
fn simpler(soup: &mut Soup, crowd: &mut Vec<Stand>, error: f32, most: usize) -> f32 {
    let own = soup.many();
    let all = own + crowd.iter().map(Stand::many).sum::<usize>();
    if all <= most {
        return error;
    }
    let share = (own * most / all).max(1);
    let before = soup.clone();
    let soft = error + soup.fewer(share);
    // small pieces, such as the leaves of a tree, are lost with that: they are a crowd too
    if soup.area() < 0.9 * before.area() {
        let mut rest = before;
        let mut loose: Vec<_> = rest.loose(FAR).into_iter().map(Stand::piece).collect();
        if !loose.is_empty() {
            *soup = rest;
            let own = soup.many();
            let share = own * most / all;
            let soft = error + if own > 0 { soup.fewer(share.max(1)) } else { 0.0 };
            loose.append(crowd);
            *crowd = loose;
            return soft.max(error + fewer(crowd, most - share.min(most - 1)));
        }
    }
    // those of a crowd were not moved, however many times some were left out
    soft.max(fewer(crowd, most - share.min(most - 1)))
}

/// With ever coarser ones above it, for where it is only a few pixels wide.
fn coarser(store: &Store, mut root: Branch) -> Result<Branch> {
    loop {
        let patch = &root.node.patch;
        let size = (0..3)
            .map(|k| (patch.high[k] - patch.low[k]).powi(2))
            .sum::<f32>()
            .sqrt();
        let many = root.many();
        if many <= FAR || root.crowd.is_empty() && patch.error > size / 8.0 {
            return Ok(root);
        }
        let (mut soup, mut crowd) = (root.soup.clone(), root.crowd.clone());
        let error = simpler(&mut soup, &mut crowd, patch.error, (many / WIDE).max(FAR));
        let kinds = |soup: &Soup, crowd: &[Stand]| {
            let all = || crowd.iter().map(|one| &one.what.0).chain([soup]);
            [0, 1, 2].map(|kind| all().all(|soup| soup.parts[kind].corners.is_empty()))
        };
        let left = soup.many() + crowd.iter().map(Stand::many).sum::<usize>();
        if 4 * left > 3 * many || kinds(&soup, &crowd) != kinds(&root.soup, &root.crowd) {
            return Ok(root); // it doesn't get any simpler
        }
        let end = |end: V3| -> [f64; 3] { std::array::from_fn(|k| patch.middle[k] + f64::from(end[k])) };
        let bounds = [end(patch.low), end(patch.high)];
        let more = More {
            finer: vec![root.node],
            ..More::default()
        };
        root = Branch::new(store, soup, crowd, bounds, error, more)?;
    }
}

/// How things in order are cut into branches.
enum Split {
    Leaf(Range<usize>),
    Many(Vec<Split>),
}

/// Puts `order` so that what lies together follows each other, at most `most` in a leaf.
fn split(order: &mut [u32], middles: &[V3], most: usize) -> Split {
    parted(0..order.len(), most, &mut |range, at| {
        let order = &mut order[range];
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for i in order.iter() {
            let p = middles[*i as usize];
            low = std::array::from_fn(|k| low[k].min(p[k]));
            high = std::array::from_fn(|k| high[k].max(p[k]));
        }
        // across the longest side
        let side = |k: &usize| high[*k] - low[*k];
        let axis = (0..3).max_by(|a, b| side(a).total_cmp(&side(b))).expect("three");
        order.select_nth_unstable_by(at, |a, b| {
            let [p, q] = [a, b].map(|i| middles[*i as usize][axis]);
            p.total_cmp(&q).then(a.cmp(b))
        });
    })
}

/// So many in leaves of at most `most`, which depends on nothing else. `cut` puts a range in order so that its first `at` lie
/// beside the rest.
fn parted(range: Range<usize>, most: usize, cut: &mut dyn FnMut(Range<usize>, usize)) -> Split {
    let many = range.len();
    if many <= most {
        return Split::Leaf(range);
    }
    // so many in each branch that all leaves are as full as can be
    let mut full = most;
    while full * WIDE < many {
        full *= WIDE;
    }
    let mut parts = vec![];
    halves(range, many.div_ceil(full), cut, &mut parts);
    Split::Many(parts.into_iter().map(|part| parted(part, most, cut)).collect())
}

/// Cuts in two until there are so many parts.
fn halves(range: Range<usize>, parts: usize, cut: &mut dyn FnMut(Range<usize>, usize), all: &mut Vec<Range<usize>>) {
    if parts <= 1 {
        return all.push(range);
    }
    let first = parts.div_ceil(2);
    let at = (range.len() * first).div_ceil(parts).min(range.len() - 1);
    cut(range.clone(), at);
    let middle = range.start + at;
    halves(range.start..middle, first, cut, all);
    halves(middle..range.end, parts - first, cut, all);
}

/// The tree of these triangles, lines or dots. With `is_part` there are others beside them.
fn grown<const N: usize>(
    store: &Store,
    all: Vec<[Traced; N]>,
    is_part: bool,
    check: &dyn Fn() -> Result<()>,
) -> Result<Branch> {
    let kind = KINDS.len() - N;
    let middle = |one: &[Traced; N]| std::array::from_fn(|k| one.iter().map(|p| p.point.at[k] / N as f32).sum());
    let middles: Vec<V3> = all.iter().map(middle).collect();
    let mut soup = Soup::default();
    all.iter().for_each(|one| soup.push(kind, one));
    drop(all);
    if N == 1 && middles.len() <= MESH {
        // points on top of each other stay as many as they are
        let bounds = soup.bounds().expect("there are some").map(|end| end.map(f64::from));
        return Branch::new(store, soup, vec![], bounds, 0.0, More::default());
    }
    if N > 1 {
        soup.tidy();
        soup.parts[kind].merged.sort_unstable();
        soup.parts[kind].merged.dedup();
    }
    let mut order: Vec<u32> = (0..middles.len() as u32).collect();
    let tree = split(&mut order, &middles, MESH);
    if N == 3 {
        cuts(&mut soup, &tree, &order, is_part);
    }
    check()?;
    let from = Growing {
        store,
        soup: &soup,
        kind,
        order: &order,
        check,
    };
    from.branch(&tree)
}

/// Marks the points through which the tree cuts the surface.
fn cuts(soup: &mut Soup, tree: &Split, order: &[u32], is_part: bool) {
    fn leaves(tree: &Split, with: &mut dyn FnMut(Range<usize>)) {
        match tree {
            Split::Leaf(range) => with(range.clone()),
            Split::Many(all) => all.iter().for_each(|one| leaves(one, with)),
        }
    }
    let part = &mut soup.parts[0];
    let mut leaf = vec![0u32; part.points.len()];
    let mut number = 0;
    leaves(tree, &mut |range| {
        number += 1;
        for one in &order[range] {
            for corner in &part.corners[3 * *one as usize..][..3] {
                let i = *corner as usize;
                part.cut[i] |= leaf[i] != 0 && leaf[i] != number;
                leaf[i] = number;
            }
        }
    });
    if is_part {
        let triangles = part.corners.as_chunks::<3>().0.iter();
        let sides = triangles.flat_map(|[a, b, c]| [[a, b], [b, c], [c, a]]);
        let mut sides: Vec<[u32; 2]> = sides.map(|[a, b]| [*a.min(b), *a.max(b)]).collect();
        sides.sort_unstable();
        for side in sides.chunk_by(|a, b| a == b).filter(|same| same.len() == 1) {
            side[0].iter().for_each(|i| part.cut[*i as usize] = true);
        }
    }
}

struct Growing<'a> {
    store: &'a Store,
    soup: &'a Soup,
    kind: usize,
    order: &'a [u32],
    check: &'a dyn Fn() -> Result<()>,
}

impl Growing<'_> {
    fn branch(&self, tree: &Split) -> Result<Branch> {
        let leaf = match tree {
            Split::Many(finer) => {
                let finer = finer.iter().map(|one| self.branch(one)).collect::<Result<_>>()?;
                return above(self.store, finer, MESH);
            }
            Split::Leaf(range) => &self.order[range.clone()],
        };
        (self.check)()?;
        let from = &self.soup.parts[self.kind];
        let mut soup = Soup::default();
        let part = &mut soup.parts[self.kind];
        let many = KINDS[self.kind];
        let (mut now, mut merged) = (HashMap::with_capacity(leaf.len()), vec![]);
        for one in leaf {
            for corner in &from.corners[many * *one as usize..][..many] {
                let i = *corner as usize;
                part.corners.push(*now.entry(i).or_insert_with(|| {
                    let gone = &from.merged[from.merged.partition_point(|[to, _]| *to < *corner)..];
                    let gone = gone.iter().take_while(|[to, _]| to == corner);
                    merged.extend(gone.map(|[_, gone]| [from.from[i], *gone]));
                    part.points.push(from.points[i]);
                    part.from.push(from.from[i]);
                    part.cut.push(from.cut[i]);
                    part.points.len() as u32 - 1
                }));
            }
        }
        let bounds = soup.bounds().expect("a leaf is not empty");
        let bounds = bounds.map(|end| end.map(f64::from));
        let more = More {
            merged,
            ..More::default()
        };
        Branch::new(self.store, soup, vec![], bounds, 0.0, more)
    }
}

/// So flat that there is nothing to see of it, as with an object.
fn is_flat(turn: &Turn) -> bool {
    let long = |k: usize| turn.iter().map(|row| row[k] * row[k]).sum::<f64>().sqrt();
    // as 32 bits have it, something flat and turned is a little thick
    volume(turn).abs() <= (1e-6 * long(0) * long(1) * long(2)).max(1e-60)
}

impl Maker {
    /// The tree of all copies.
    fn spread(
        &self,
        bench: &Bench,
        geometry: &Arc<Geometry>,
        things: &[Arc<Levels>],
        bounds: [V3; 2],
    ) -> Result<Option<Branch>> {
        let mut far = vec![];
        for thing in things {
            // the patch that is all of it, if there is one
            let mut i = 0;
            while thing.patches.get(i).is_some_and(|patch| patch.many == 1) {
                i = thing.patches[i].first as usize;
            }
            let small = |patch: &&Patch| patch.counts.iter().map(|c| c[1]).sum::<u32>() < 3 * STAND as u32;
            let whole = match thing.patches.get(i).filter(|patch| patch.is_all()).filter(small) {
                Some(_) => Some(Arc::new((thing.read(i)?.soup(), 0.0))),
                None => None,
            };
            thing.far()?;
            far.push(whole);
        }
        let from = Arc::new(Spreading {
            store: bench.store.clone(),
            things: things.to_vec(),
            whole: far,
        });
        let check = {
            let job = bench.job.clone();
            move || job.check()
        };
        if (HEAP + 1..=ORDERED).contains(&geometry.points.many()) {
            let order = self.order(bench, geometry, bounds)?;
            let (of, heaps) = (geometry.clone(), order.clone());
            let roots = bench.job.share(order.len(), move |i| {
                let bytes = heaps[i].read()?;
                let rows: &[u64] = bytemuck::cast_slice(&bytes);
                let all = from.placed(&of, rows)?;
                let order: Vec<u32> = (0..all.len() as u32).collect();
                let grown = from.branch(&all, &order, &parted(0..all.len(), COPIES, &mut |_, _| {}), &check)?;
                Ok(grown.map(|grown| (grown.node, grown.crowd)))
            })?;
            return joined(bench, roots.into_iter().flatten().collect(), STAND);
        }
        let (of, there) = (geometry.clone(), from.clone());
        let each = move |i: usize, with: &mut dyn FnMut(V3, Placed)| -> Result<()> {
            let ids = of.points.ids.block(&of.points.cuts, i)?;
            for (copy, id) in of.copies_in(i)?.into_iter().zip(ids) {
                let one = there.one(&copy, id);
                if one.thing != UNSEEN {
                    with(one.place, one);
                }
            }
            Ok(())
        };
        let blocks = geometry.points.cuts.blocks();
        if geometry.points.many() <= HEAP {
            let mut all = vec![];
            for i in 0..blocks {
                each(i, &mut |_, one| all.push(one))?;
            }
            return match all.is_empty() {
                true => Ok(None),
                false => from.grown(&all, &check),
            };
        }
        // enough of them to keep all threads busy, for a hand that drags
        let most = (geometry.points.many() / 64).clamp(16 * COPIES as u64, HEAP);
        let heaps: Arc<Vec<Heap>> = Arc::new(heaps(bench, blocks, bounds, most, each)?);
        let roots = bench.job.share(heaps.len(), move |i| {
            let grown = from.grown(&read(&heaps[i])?, &check)?;
            Ok(grown.map(|grown| (grown.node, grown.crowd)))
        })?;
        joined(bench, roots.into_iter().flatten().collect(), STAND)
    }

    /// Which copies lie together, from where they are alone.
    fn order(&self, bench: &Bench, geometry: &Arc<Geometry>, bounds: [V3; 2]) -> Result<Order> {
        let points = &geometry.points;
        let place = points.get("P").context("points without a place")?;
        let mut key = blake3::Hasher::new();
        for (i, block) in place.blocks().iter().enumerate() {
            key.update(&points.cuts.of(i).end.to_le_bytes());
            key.update(&block.sum().0);
        }
        let key = *key.finalize().as_bytes();
        let orders = || self.orders.lock().unwrap_or_else(PoisonError::into_inner);
        let is_there = |order: &Order| order.iter().all(|block| !block.is_lost());
        if let Some((_, order)) = orders().iter().find(|(of, order)| *of == key && is_there(order)) {
            return Ok(order.clone());
        }
        let of = geometry.clone();
        let each = move |i: usize, with: &mut dyn FnMut(V3, RowAt)| -> Result<()> {
            let first = of.points.cuts.of(i).start;
            let place = of.points.get("P").context("points without a place")?;
            place.block(i, |rows: &[f32]| {
                let there = rows.as_chunks::<3>().0.iter().zip(first..);
                for (place, row) in there.filter(|(place, _)| self::is_there(**place)) {
                    let one = RowAt {
                        place: *place,
                        empty: 0,
                        row,
                    };
                    with(*place, one);
                }
            })
        };
        // enough of them to keep all threads busy, for a hand that drags
        let most = (points.many() / 64).clamp(16 * COPIES as u64, HEAP);
        let heaps = heaps(bench, points.cuts.blocks(), bounds, most, each)?;
        let store = bench.store.clone();
        let order = bench.job.share(heaps.len(), move |i| {
            let all: Vec<RowAt> = read(&heaps[i])?;
            let middles: Vec<V3> = all.iter().map(|one| one.place).collect();
            let mut order: Vec<u32> = (0..all.len() as u32).collect();
            split(&mut order, &middles, COPIES);
            let rows: Vec<u64> = order.iter().map(|k| all[*k as usize].row).collect();
            store.put(bytemuck::cast_slice(&rows))
        })?;
        let order = Arc::new(order);
        let mut orders = orders();
        orders.retain(|(of, _)| *of != key);
        if orders.len() == ORDERS {
            orders.remove(0);
        }
        orders.push((key, order.clone()));
        Ok(order)
    }
}

struct Spreading {
    store: Store,
    things: Vec<Arc<Levels>>,
    /// Each thing itself, if it is small.
    whole: Vec<Option<Arc<(Soup, f32)>>>,
}

impl Spreading {
    fn one(&self, copy: &Copy, id: i64) -> Placed {
        let there = |thing: &usize| !self.things[*thing].patches.is_empty();
        let place = copy.place.map(|x| x as f32);
        let is_seen = is_there(place) && copy.turn.iter().flatten().all(|x| x.is_finite()) && !is_flat(&copy.turn);
        Placed {
            turn: copy.turn.map(|row| row.map(|x| x as f32)),
            place,
            thing: copy
                .thing
                .filter(there)
                .filter(|_| is_seen)
                .map_or(UNSEEN, |thing| thing as u32),
            empty: 0,
            id,
        }
    }

    /// The copies of these rows, in their order.
    fn placed(&self, of: &Geometry, rows: &[u64]) -> Result<Vec<Placed>> {
        let cuts = &of.points.cuts;
        // block by block
        let mut order: Vec<(u64, u32)> = rows.iter().copied().zip(0..).collect();
        order.sort_unstable();
        let mut all = vec![Placed::zeroed(); rows.len()];
        let mut left = &order[..];
        while let Some((row, _)) = left.first() {
            let block = cuts.block_of(*row);
            let range = cuts.of(block);
            let (now, rest) = left.split_at(left.partition_point(|(row, _)| *row < range.end));
            left = rest;
            let own = now.iter().map(|(row, _)| (row - range.start) as usize);
            let ids = of.points.ids.some(cuts, block, own.clone())?;
            for ((copy, id), (_, to)) in of.some_copies(block, own)?.iter().zip(ids).zip(now) {
                all[*to as usize] = self.one(copy, id);
            }
        }
        Ok(all)
    }

    fn grown(&self, all: &[Placed], check: &dyn Fn() -> Result<()>) -> Result<Option<Branch>> {
        let middles: Vec<V3> = all.iter().map(|one| one.place).collect();
        let mut order: Vec<u32> = (0..all.len() as u32).collect();
        let tree = split(&mut order, &middles, COPIES);
        self.branch(all, &order, &tree, check)
    }

    /// None when nothing of it can be seen.
    fn branch(
        &self,
        all: &[Placed],
        order: &[u32],
        tree: &Split,
        check: &dyn Fn() -> Result<()>,
    ) -> Result<Option<Branch>> {
        let leaf = match tree {
            Split::Many(finer) => {
                let finer = finer
                    .iter()
                    .filter_map(|one| self.branch(all, order, one, check).transpose());
                let mut finer = finer.collect::<Result<Vec<_>>>()?;
                return match finer.len() {
                    0 | 1 => Ok(finer.pop()),
                    _ => above(&self.store, finer, STAND).map(Some),
                };
            }
            Split::Leaf(range) => &order[range.clone()],
        };
        check()?;
        let mut leaf: Vec<&Placed> = leaf.iter().map(|i| &all[*i as usize]).collect();
        leaf.retain(|one| one.thing != UNSEEN);
        if leaf.is_empty() {
            return Ok(None);
        }
        leaf.sort_by_key(|one| one.thing);
        let many = |one: &&Placed| {
            let whole = self.whole[one.thing as usize].as_ref();
            whole.map_or(usize::MAX / COPIES, |whole| whole.0.many())
        };
        // a few small things are one mesh as they are
        let as_it_is = leaf.iter().map(many).sum::<usize>() <= STAND;
        let mut more = More::default();
        let mut bounds = [[f64::MAX; 3], [f64::MIN; 3]];
        let (mut sizes, mut stands) = (Vec::with_capacity(leaf.len()), vec![]);
        for same in leaf.chunk_by(|a, b| a.thing == b.thing) {
            let number = same[0].thing;
            let thing = &self.things[number as usize];
            let what = match &self.whole[number as usize] {
                Some(whole) if as_it_is => whole,
                _ => thing.far()?,
            };
            let (many, is_solid) = (what.0.many(), !what.0.parts[0].corners.is_empty());
            let patch = &thing.patches[0];
            let own = |ends: V3| -> [f64; 3] { std::array::from_fn(|k| patch.middle[k] + f64::from(ends[k])) };
            let [low, high] = [own(patch.low), own(patch.high)];
            let middle: [f64; 3] = std::array::from_fn(|k| (low[k] + high[k]) / 2.0);
            let size: [f64; 3] = std::array::from_fn(|k| high[k] - low[k]);
            stands.push((what, [middle[0], middle[1], low[2]]));
            more.groups.push(Group {
                thing: number,
                first: more.copies.len() as u32,
                many: same.len() as u32,
                stretch: 0.0,
            });
            for one in same {
                let turn: Turn = one.turn.map(|row| row.map(f64::from));
                let place = one.place.map(f64::from);
                let there = |p: [f64; 3]| -> [f64; 3] {
                    let p = turned(&turn, p);
                    std::array::from_fn(|k| place[k] + p[k])
                };
                let at = there(middle);
                for k in 0..3 {
                    let half = (0..3).map(|i| turn[k][i].abs() * size[i]).sum::<f64>() / 2.0;
                    bounds[0][k] = bounds[0][k].min(at[k] - half);
                    bounds[1][k] = bounds[1][k].max(at[k] + half);
                }
                sizes.push(Size {
                    place,
                    long: turned(&turn, size).iter().map(|x| x * x).sum::<f64>().sqrt(),
                    many,
                    is_solid,
                });
                let group = more.groups.last_mut().expect("it was just put there");
                group.stretch = group.stretch.max(stretch(&turn) as f32);
                more.copies.push((one.id, turn, there(patch.middle)));
            }
        }
        let some = some_of(&sizes, STAND);
        let (left, error) = some.unwrap_or_else(|| ((0..leaf.len()).map(|i| (i, 1.0)).collect(), 0.0));
        let stand = |(i, much): (usize, f64)| {
            let group = more.groups.partition_point(|group| group.first as usize <= i) - 1;
            let ((what, foot), turn) = (stands[group], more.copies[i].1);
            let mut one = Stand {
                what: what.clone(),
                turn,
                place: sizes[i].place,
                foot,
                long: sizes[i].long,
                stretch: stretch(&turn),
            };
            one.grow(much);
            one
        };
        let crowd: Vec<Stand> = left.into_iter().map(stand).collect();
        let error = off(&crowd) + error;
        Branch::new(&self.store, Soup::default(), crowd, bounds, error, more).map(Some)
    }
}

/// No length grows more than this.
fn stretch(turn: &Turn) -> f64 {
    turn.iter().flatten().map(|x| x * x).sum::<f64>().sqrt()
}

/// Where the first copy of each lost thing stands.
fn first_lost(geometry: &Geometry, things: &[Arc<Levels>]) -> Result<Vec<(Arc<str>, [f64; 3])>> {
    let mut left: Vec<usize> = (0..things.len()).filter(|i| !things[*i].lost.is_empty()).collect();
    let mut all = vec![];
    for i in 0..geometry.points.cuts.blocks() {
        if left.is_empty() {
            break;
        }
        for copy in geometry.copies_in(i)? {
            let Some(at) = left.iter().position(|thing| Some(*thing) == copy.thing) else {
                continue;
            };
            for (name, place) in &things[left.swap_remove(at)].lost {
                let place = turned(&copy.turn, *place);
                all.push((name.clone(), std::array::from_fn(|k| copy.place[k] + place[k])));
            }
        }
    }
    Ok(all)
}
