// SPDX-License-Identifier: GPL-3.0-or-later
//! Trees that the card's ray hardware walks through. Only on cards that have it: [`Card::asks_rays`].

use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, ensure};
use ash::vk;
use bytemuck::{Pod, Zeroable};

use crate::card::Gone;
use crate::{Buffer, Card, Memory, Work};

/// Held while the driver is told to build trees. Mesa makes its programs for that when they are first asked for, and its list of them
/// (`vk_meta.c`, 25.2) is read without a lock just when another thread may let it grow: a step then has a program that isn't there.
static TELLING: Mutex<()> = Mutex::new(());

struct Tree {
    card: Arc<Card>,
    tree: vk::AccelerationStructureKHR,
    address: u64,
    room: Buffer,
    /// What building it needs beside it.
    aside: u64,
}

impl Tree {
    fn new(
        card: &Arc<Card>,
        info: &vk::AccelerationStructureBuildGeometryInfoKHR,
        kind: vk::AccelerationStructureTypeKHR,
        most: u32,
    ) -> Result<Tree> {
        let rays = card
            .rays
            .as_ref()
            .context("this graphics card has no hardware for rays")?;
        // SAFETY: plain use of the card; the tree is destroyed when a later step fails.
        unsafe {
            let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
            let how = vk::AccelerationStructureBuildTypeKHR::DEVICE;
            rays.get_acceleration_structure_build_sizes(how, info, &[most], &mut sizes);
            let room = Buffer::new(card, sizes.acceleration_structure_size, Memory::Card)?;
            let info = vk::AccelerationStructureCreateInfoKHR::default()
                .buffer(room.buffer)
                .size(sizes.acceleration_structure_size)
                .ty(kind);
            let tree = rays.create_acceleration_structure(&info, None)?;
            let info = vk::AccelerationStructureDeviceAddressInfoKHR::default().acceleration_structure(tree);
            Ok(Tree {
                card: card.clone(),
                tree,
                address: rays.get_acceleration_structure_device_address(&info),
                room,
                aside: sizes.build_scratch_size + card.rays_even,
            })
        }
    }

    /// Builds trees over so many things each, all at once. Everything the `info`s name lives until the work is done.
    fn build_all<'a>(
        work: &mut Work,
        all: impl Iterator<Item = (&'a Tree, vk::AccelerationStructureBuildGeometryInfoKHR<'a>, u32)>,
    ) -> Result<()> {
        let all: Vec<_> = all.collect();
        let Some((first, ..)) = all.first() else { return Ok(()) };
        let card = &first.card;
        let rays = card.rays.as_ref().expect("there is a tree");
        let even = card.rays_even;
        let bytes = all.iter().map(|(tree, ..)| tree.aside.next_multiple_of(even)).sum();
        let aside = Buffer::new(card, bytes, Memory::Card)?; // goes once the work is done
        let mut at = aside.address().next_multiple_of(even);
        let infos = all.iter().map(|(tree, info, _)| {
            let scratch = vk::DeviceOrHostAddressKHR { device_address: at };
            at += (tree.aside - even).next_multiple_of(even);
            info.dst_acceleration_structure(tree.tree).scratch_data(scratch)
        });
        let infos: Vec<_> = infos.collect();
        let range = |many: u32| [vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(many)];
        let ranges: Vec<_> = all.iter().map(|(.., many)| range(*many)).collect();
        let ranges: Vec<&[_]> = ranges.iter().map(|r| &r[..]).collect();
        let _one = TELLING.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the work is being recorded outside any drawing, and the trees and `aside` live until it is done.
        unsafe { rays.cmd_build_acceleration_structures(work.commands(), &infos, &ranges) };
        work.settle();
        Ok(())
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.card.drop_later(Gone::Tree(self.tree));
    }
}

/// One box from 0 to 1 each way. Placed so that it lies around something, it stands for that in the ray hardware: a program then
/// looks for itself what a ray meets in there. So a shape that changes needs nothing built but the [`PlacedTree`].
pub struct BoxTree(Tree);

fn one_box(at: u64) -> [vk::AccelerationStructureGeometryKHR<'static>; 1] {
    let data = vk::AccelerationStructureGeometryAabbsDataKHR::default()
        .data(vk::DeviceOrHostAddressConstKHR { device_address: at })
        .stride(size_of::<vk::AabbPositionsKHR>() as u64);
    [vk::AccelerationStructureGeometryKHR::default()
        .geometry_type(vk::GeometryTypeKHR::AABBS)
        .geometry(vk::AccelerationStructureGeometryDataKHR { aabbs: data })]
}

impl BoxTree {
    pub fn new(card: &Arc<Card>, work: &mut Work) -> Result<BoxTree> {
        let corners = work.put(&[0.0f32, 0.0, 0.0, 1.0, 1.0, 1.0])?;
        let geometry = one_box(corners);
        let info = info(vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL, &geometry);
        let tree = Tree::new(card, &info, vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL, 1)?;
        Tree::build_all(work, [(&tree, info, 1)].into_iter())?;
        Ok(BoxTree(tree))
    }
}

/// Triangles between points in the card's memory.
#[derive(Clone, Copy, Debug)]
pub struct Triangles {
    /// Where the points lie: 16 bytes each, their place first.
    pub points: u64,
    pub many_points: u32,
    /// Where the numbers of their points lie, three for each triangle.
    pub corners: u64,
    pub many: u32,
}

/// Triangles that the hardware meets by itself, from both sides.
pub struct TriangleTree(Tree);

impl TriangleTree {
    /// One for each, all built at once. Points and corners may go once the work is done.
    pub fn all(card: &Arc<Card>, work: &mut Work, of: &[Triangles]) -> Result<Vec<TriangleTree>> {
        let kind = vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL;
        let geometries = of.iter().map(|t| {
            let at = |device_address| vk::DeviceOrHostAddressConstKHR { device_address };
            let data = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
                .vertex_format(vk::Format::R32G32B32_SFLOAT)
                .vertex_data(at(t.points))
                .vertex_stride(16)
                .max_vertex(t.many_points.saturating_sub(1))
                .index_type(vk::IndexType::UINT32)
                .index_data(at(t.corners));
            [vk::AccelerationStructureGeometryKHR::default()
                .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
                .geometry(vk::AccelerationStructureGeometryDataKHR { triangles: data })
                .flags(vk::GeometryFlagsKHR::OPAQUE)]
        });
        let geometries: Vec<_> = geometries.collect();
        let trees = geometries
            .iter()
            .zip(of)
            .map(|(geometry, t)| Tree::new(card, &info(kind, geometry), kind, t.many));
        let trees: Vec<Tree> = trees.collect::<Result<_>>()?;
        Tree::build_all(
            work,
            trees
                .iter()
                .zip(&geometries)
                .zip(of)
                .map(|((tree, g), t)| (tree, info(kind, g), t.many)),
        )?;
        Ok(trees.into_iter().map(TriangleTree).collect())
    }

    pub fn bytes(&self) -> u64 {
        self.0.room.bytes()
    }
}

/// Where one box of a [`PlacedTree`] lies, or triangles, as the hardware reads it.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Placed {
    rows: [[f32; 4]; 3],
    number_mask: u32,
    offset_flags: u32,
    tree: u64,
}

impl Placed {
    /// `rows` brings the box from 0 to 1 to where it lies. A program finds `number` (24 bits) when a ray meets the box, and a ray
    /// meets it only when one of the bits of `mask` is among its own.
    pub fn new(rows: [[f32; 4]; 3], number: u32, mask: u8, what: &BoxTree) -> Placed {
        Placed::of(rows, number, mask, &what.0)
    }

    /// The same for triangles, which `rows` brings from their own space to where they are. Those that are not `solid` a program can look at
    /// one by one.
    pub fn triangles(rows: [[f32; 4]; 3], number: u32, mask: u8, solid: bool, what: &TriangleTree) -> Placed {
        let flag = vk::GeometryInstanceFlagsKHR::FORCE_NO_OPAQUE.as_raw() << 24;
        Placed {
            offset_flags: if solid { 0 } else { flag },
            ..Placed::of(rows, number, mask, &what.0)
        }
    }

    fn of(rows: [[f32; 4]; 3], number: u32, mask: u8, what: &Tree) -> Placed {
        debug_assert!(number < 1 << 24);
        Placed {
            rows,
            number_mask: number | u32::from(mask) << 24,
            offset_flags: 0,
            tree: what.address,
        }
    }
}

/// Many boxes in their places, for one ray query.
pub struct PlacedTree {
    tree: Tree,
    most: u32,
}

fn all_placed(at: u64) -> [vk::AccelerationStructureGeometryKHR<'static>; 1] {
    let data = vk::AccelerationStructureGeometryInstancesDataKHR::default()
        .data(vk::DeviceOrHostAddressConstKHR { device_address: at });
    [vk::AccelerationStructureGeometryKHR::default()
        .geometry_type(vk::GeometryTypeKHR::INSTANCES)
        .geometry(vk::AccelerationStructureGeometryDataKHR { instances: data })]
}

impl PlacedTree {
    /// With room for `most` of them.
    pub fn new(card: &Arc<Card>, most: u32) -> Result<PlacedTree> {
        ensure!(
            most < 1 << 24,
            "the ray hardware takes 16.7 million things at once, not {most}"
        );
        let geometry = all_placed(0);
        let info = info(vk::AccelerationStructureTypeKHR::TOP_LEVEL, &geometry);
        let tree = Tree::new(card, &info, vk::AccelerationStructureTypeKHR::TOP_LEVEL, most)?;
        Ok(PlacedTree { tree, most })
    }

    /// Builds it over the first `many` [`Placed`] in `from`. What they stand for has to live as long as this.
    ///
    /// # Panics
    /// When there is no room for so many.
    pub fn build(&self, work: &mut Work, from: &Buffer, many: u32) -> Result<()> {
        assert!(many <= self.most && u64::from(many) * size_of::<Placed>() as u64 <= from.bytes());
        let geometry = all_placed(from.address());
        let info = info(vk::AccelerationStructureTypeKHR::TOP_LEVEL, &geometry);
        Tree::build_all(work, [(&self.tree, info, many)].into_iter())
    }

    /// What a program makes a `RaytracingAccelerationStructure` of. Good as long as this lives.
    pub fn address(&self) -> u64 {
        self.tree.address
    }

    pub fn bytes(&self) -> u64 {
        self.tree.room.bytes()
    }
}

fn info<'a>(
    kind: vk::AccelerationStructureTypeKHR,
    geometry: &'a [vk::AccelerationStructureGeometryKHR<'a>],
) -> vk::AccelerationStructureBuildGeometryInfoKHR<'a> {
    vk::AccelerationStructureBuildGeometryInfoKHR::default()
        .ty(kind)
        .flags(vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE)
        .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
        .geometries(geometry)
}
