// SPDX-License-Identifier: GPL-3.0-or-later
//! Geometry in levels of detail, for whoever looks at it from somewhere. All of it is a tree of patches: each has the box around
//! what it stands for, a mesh, and how far that mesh is from the real surface. The last patches of each branch are the geometry
//! itself; one above others has a mesh of about as many triangles as each of them, made from theirs. Copies are patches with a
//! list of places, and what stands there has levels of its own: so a town costs its houses and its places, not their product.
//!
//! Patches are blocks of the store. So they are in memory or on the disk as anything else, and one that makes them needs memory for
//! a few at a time, whatever the size of the geometry.

mod make;
mod moved;
mod record;
mod soup;
mod spill;
mod whole;

use std::ops::Range;
use std::sync::{Arc, OnceLock};

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_store::{Block, Bytes};

pub use make::Maker;
pub use soup::MeshPoint;
use soup::{KINDS, Soup};
pub use whole::Whole;

/// A geometry, or a mesh, as a tree of patches.
#[derive(Default)]
pub struct Levels {
    /// The first is all of it.
    pub patches: Vec<Patch>,
    blocks: Vec<Block>,
    /// What its copies are copies of.
    pub things: Vec<Arc<Levels>>,
    /// What it holds that only stands for something lost: what that was called, and where the first one is, in meters.
    pub lost: Vec<(Arc<str>, [f64; 3])>,
    /// Copies in it lie deeper in each other than is shown.
    pub partly: bool,
    /// Its patches are those of another geometry with the same faces, whose points were elsewhere. It is all right to look at, but
    /// more of it is drawn than has to be.
    pub moved: bool,
    /// A few triangles that look like it from far away, and how far they are from it.
    far: OnceLock<Arc<(Soup, f32)>>,
}

/// One branch of the tree. Lengths are in meters.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Patch {
    /// Its numbers count from here.
    pub middle: [f64; 3],
    /// The box around all it stands for, from the middle.
    pub low: [f32; 3],
    pub high: [f32; 3],
    /// How far its mesh is from what it stands for. 0: it is all there is.
    pub error: f32,
    /// The patches it stands for.
    first: u32,
    many: u32,
    /// Points and corners of its triangles, lines and dots.
    counts: [[u32; 2]; 3],
    /// Of the corners of its triangles, so many at the end are a hem: it hangs down where the patch ends, so that no gap shows to
    /// a patch that is coarser or finer.
    pub hem: u32,
    /// How many copies it lists, and of how many things.
    pub copies: u32,
    groups: u32,
    /// See [`Held::merged`].
    merged: u32,
    empty: u32,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MeshKind {
    Dots = 1,
    Lines = 2,
    Triangles = 3,
}

/// Where a mesh lies in the bytes of its patch.
#[derive(Clone, Copy, Debug)]
pub struct Mesh {
    pub kind: MeshKind,
    pub points: u64,
    pub corners: u64,
    pub many_points: u32,
    pub many_corners: u32,
}

/// Copies of one thing in a patch, one after the other.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Group {
    /// Which of [`Levels::things`].
    pub thing: u32,
    pub first: u32,
    pub many: u32,
    /// No copy of them makes a length longer than so many times.
    pub stretch: f32,
}

/// How a copy is turned and sized, by rows, and at the end of each where the middle of its thing's first patch stands from the
/// middle of the patch, in millimeters: that is what the graphics card wants.
pub type Spot = [[f32; 4]; 3];

const SPOT: u64 = size_of::<Spot>() as u64;

impl Patch {
    /// The patches it stands for, by their numbers.
    pub fn finer(&self) -> Range<usize> {
        self.first as usize..(self.first + self.many) as usize
    }

    /// Whether anything shows more than its own mesh does.
    pub fn is_all(&self) -> bool {
        self.error == 0.0
    }

    pub fn meshes(&self) -> impl Iterator<Item = Mesh> + use<> {
        let mut at = 0;
        let kinds = [MeshKind::Triangles, MeshKind::Lines, MeshKind::Dots];
        let all = kinds
            .into_iter()
            .zip(self.counts)
            .map(move |(kind, [points, corners])| {
                let mesh = Mesh {
                    kind,
                    points: at,
                    corners: at + u64::from(points) * size_of::<MeshPoint>() as u64,
                    many_points: points,
                    many_corners: corners,
                };
                at = (mesh.corners + 4 * u64::from(corners)).next_multiple_of(16);
                mesh
            });
        all.filter(|mesh| mesh.many_corners > 0)
    }

    /// Where the places of its copies are in its bytes.
    pub fn spots(&self) -> u64 {
        self.counts.iter().fold(0, |at, [points, corners]| {
            (at + u64::from(*points) * size_of::<MeshPoint>() as u64 + 4 * u64::from(*corners)).next_multiple_of(16)
        })
    }

    /// How many points its triangles, lines and dots have.
    fn points(&self) -> u64 {
        self.counts.iter().map(|[points, _]| u64::from(*points)).sum()
    }

    /// How many of its bytes, from the first on, a graphics card needs. The rest says which copy is which.
    pub fn drawn(&self) -> u64 {
        self.spots() + SPOT * u64::from(self.copies)
    }
}

impl Levels {
    pub fn block(&self, patch: usize) -> &Block {
        &self.blocks[patch]
    }

    pub fn read(&self, patch: usize) -> Result<Held> {
        let bytes = self.blocks[patch].read()?;
        let patch = self.patches[patch];
        Ok(Held { patch, bytes })
    }

    /// The box around all of it, in meters. None when there is nothing in it.
    pub fn bounds(&self) -> Option<[[f64; 3]; 2]> {
        let patch = self.patches.first()?;
        Some([patch.low, patch.high].map(|end| std::array::from_fn(|k| patch.middle[k] + f64::from(end[k]))))
    }

    /// All bytes of its own patches, and how many there are when everything it holds is counted once.
    pub fn bytes(&self) -> u64 {
        self.blocks.iter().map(|b| b.len() as u64).sum()
    }

    /// Something of it was on the disk and is not there any more.
    pub fn is_lost(&self) -> bool {
        self.blocks.iter().any(Block::is_lost) || self.things.iter().any(|thing| thing.is_lost())
    }
}

/// A patch in memory.
#[derive(Clone)]
pub struct Held {
    pub patch: Patch,
    pub bytes: Arc<Bytes>,
}

impl Held {
    pub fn points(&self, mesh: &Mesh) -> &[MeshPoint] {
        self.many(mesh.points, u64::from(mesh.many_points))
    }

    pub fn corners(&self, mesh: &Mesh) -> &[u32] {
        self.many(mesh.corners, u64::from(mesh.many_corners))
    }

    /// The corners of its triangles without the hem.
    pub fn surface(&self, mesh: &Mesh) -> &[u32] {
        let hem = if mesh.kind == MeshKind::Triangles {
            self.patch.hem
        } else {
            0
        };
        let all = self.corners(mesh);
        &all[..all.len() - hem as usize]
    }

    pub fn spots(&self) -> &[Spot] {
        self.many(self.patch.spots(), u64::from(self.patch.copies))
    }

    /// Of each copy the id it keeps for life, as its point has it.
    pub fn ids(&self) -> &[i64] {
        self.many(self.patch.drawn(), u64::from(self.patch.copies))
    }

    pub fn groups(&self) -> &[Group] {
        let ids = 8 * u64::from(self.patch.copies);
        self.many(self.patch.drawn() + ids, u64::from(self.patch.groups))
    }

    /// Where that starts which only this crate reads.
    fn own(&self) -> u64 {
        let ids = 8 * u64::from(self.patch.copies);
        self.patch.drawn() + ids + (size_of::<Group>() * self.patch.groups as usize) as u64
    }

    /// Which row of the geometry's points each point is, those of its triangles first, then of its lines, then of its dots.
    fn from(&self) -> &[u32] {
        self.many(self.own(), self.patch.points())
    }

    /// Of the geometry itself: rows that have the same place as another one, which stands here for both.
    fn merged(&self) -> &[[u32; 2]] {
        self.many(self.own() + 4 * self.patch.points(), u64::from(self.patch.merged))
    }

    fn cut(&self) -> &[u8] {
        let at = self.own() + 4 * self.patch.points() + 8 * u64::from(self.patch.merged);
        &self.bytes[at as usize..]
    }

    fn many<T: Pod>(&self, at: u64, many: u64) -> &[T] {
        bytemuck::cast_slice(&self.bytes[at as usize..][..many as usize * size_of::<T>()])
    }

    /// Its mesh without the hem, counted from where the geometry counts.
    fn soup(&self) -> Soup {
        let mut soup = self.as_it_is();
        soup.tidy();
        soup
    }

    /// The same with each point where it is in the patch, whether something needs it or not.
    fn as_it_is(&self) -> Soup {
        let mut soup = Soup::default();
        let mut cut = self.cut().iter().map(|c| *c != 0);
        let mut from = self.from();
        for mesh in self.patch.meshes() {
            let part = &mut soup.parts[KINDS.len() - mesh.kind as usize];
            part.points = self.points(&mesh).to_vec();
            for p in &mut part.points {
                p.at = std::array::from_fn(|k| (self.patch.middle[k] + f64::from(p.at[k])) as f32);
            }
            part.cut = cut.by_ref().take(part.points.len()).collect();
            part.from = from.split_off(..part.points.len()).expect("one for each").to_vec();
            part.corners = self.surface(&mesh).to_vec();
            // each side of the hem has four points and six corners, and they are the last ones
            let hem = (mesh.many_corners as usize - part.corners.len()) / 6 * 4;
            let own = part.points.len() - hem;
            part.points.truncate(own);
            part.from.truncate(own);
            part.cut.truncate(own);
        }
        soup
    }
}
