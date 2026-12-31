// SPDX-License-Identifier: GPL-3.0-or-later
//! Trees that the card's ray hardware walks through. Only on cards that have it: [`Card::asks_rays`].

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use ash::vk;
use bytemuck::{Pod, Zeroable};

use crate::card::Gone;
use crate::{Buffer, Card, Memory, Work};

/// Vulkan never asks for more.
const EVEN: u64 = 256;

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
                aside: sizes.build_scratch_size + EVEN,
            })
        }
    }

    /// Everything `info` names lives until the work is done.
    fn build(&self, work: &mut Work, info: vk::AccelerationStructureBuildGeometryInfoKHR, many: u32) -> Result<()> {
        let rays = self.card.rays.as_ref().expect("there is a tree");
        let aside = Buffer::new(&self.card, self.aside, Memory::Card)?; // goes once the work is done
        let info = info
            .dst_acceleration_structure(self.tree)
            .scratch_data(vk::DeviceOrHostAddressKHR {
                device_address: aside.address().next_multiple_of(EVEN),
            });
        let range = [vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(many)];
        // SAFETY: the work is being recorded outside any drawing, and the tree and `aside` live until it is done.
        unsafe { rays.cmd_build_acceleration_structures(work.commands(), &[info], &[&range]) };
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
        tree.build(work, info, 1)?;
        Ok(BoxTree(tree))
    }
}

/// Where one box of a [`PlacedTree`] lies, as the hardware reads it.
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
        debug_assert!(number < 1 << 24);
        Placed {
            rows,
            number_mask: number | u32::from(mask) << 24,
            offset_flags: 0,
            tree: what.0.address,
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
        self.tree
            .build(work, info(vk::AccelerationStructureTypeKHR::TOP_LEVEL, &geometry), many)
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
