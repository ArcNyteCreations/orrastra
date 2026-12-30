// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Mutex;

use anyhow::{Context, Result};
use ash::vk;

use crate::card::lock;

/// How many images there can be at once. Cards that allow fewer are not taken.
pub(crate) const PLACES: u32 = 16_384;
/// Bytes a program is told with each draw: what every Vulkan card has room for.
pub(crate) const TOLD: u32 = 128;

/// The one table through which every program on the card finds images, by number. `shaders/table.slang` is its other half.
/// With it all programs have the same layout, so none needs code to connect it.
pub(crate) struct Table {
    kinds: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    samplers: Vec<vk::Sampler>,
    pub(crate) set: vk::DescriptorSet,
    pub(crate) layout: vk::PipelineLayout,
    places: Mutex<Places>, // also keeps two threads from writing the set at once
}

#[derive(Default)]
struct Places {
    used: u32,
    free: Vec<u32>,
}

impl Table {
    pub(crate) fn new(d: &ash::Device) -> Result<Table> {
        let mut table = Table {
            kinds: vk::DescriptorSetLayout::null(),
            pool: vk::DescriptorPool::null(),
            samplers: vec![],
            set: vk::DescriptorSet::null(),
            layout: vk::PipelineLayout::null(),
            places: Mutex::default(),
        };
        // SAFETY: plain use of a device that is open; what is made is destroyed here when a step fails.
        unsafe {
            table
                .make(d)
                .inspect_err(|_| table.destroy(d))
                .context("the graphics card did not take our table of images")?;
        }
        Ok(table)
    }

    /// # Safety
    /// Called once.
    unsafe fn make(&mut self, d: &ash::Device) -> Result<()> {
        let (linear, nearest) = (vk::Filter::LINEAR, vk::Filter::NEAREST);
        let (edge, again) = (vk::SamplerAddressMode::CLAMP_TO_EDGE, vk::SamplerAddressMode::REPEAT);
        // SAFETY: plain use of the device, and the set is not in use yet.
        unsafe {
            for (filter, wrap) in [(linear, edge), (nearest, edge), (linear, again)] {
                let info = vk::SamplerCreateInfo::default()
                    .min_filter(filter)
                    .mag_filter(filter)
                    .address_mode_u(wrap)
                    .address_mode_v(wrap);
                self.samplers.push(d.create_sampler(&info, None)?);
            }
            let (seen, samplers, written) = (
                vk::DescriptorType::SAMPLED_IMAGE,
                vk::DescriptorType::SAMPLER,
                vk::DescriptorType::STORAGE_IMAGE,
            );
            let many = vk::DescriptorBindingFlags::PARTIALLY_BOUND
                | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND
                | vk::DescriptorBindingFlags::UPDATE_UNUSED_WHILE_PENDING;
            let kinds = [(0, seen, PLACES), (1, samplers, 3), (2, written, PLACES)];
            let bindings = kinds.map(|(place, kind, count)| {
                let b = vk::DescriptorSetLayoutBinding::default()
                    .binding(place)
                    .descriptor_type(kind)
                    .descriptor_count(count)
                    .stage_flags(vk::ShaderStageFlags::ALL);
                if place == 1 {
                    b.immutable_samplers(&self.samplers)
                } else {
                    b
                }
            });
            let flags = [many, vk::DescriptorBindingFlags::empty(), many];
            let mut flags = vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
            let info = vk::DescriptorSetLayoutCreateInfo::default()
                .flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
                .bindings(&bindings)
                .push_next(&mut flags);
            self.kinds = d.create_descriptor_set_layout(&info, None)?;
            let sizes = kinds.map(|(_, kind, count)| vk::DescriptorPoolSize {
                ty: kind,
                descriptor_count: count,
            });
            let info = vk::DescriptorPoolCreateInfo::default()
                .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
                .max_sets(1)
                .pool_sizes(&sizes);
            self.pool = d.create_descriptor_pool(&info, None)?;
            let kinds = [self.kinds];
            let info = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(self.pool)
                .set_layouts(&kinds);
            self.set = d.allocate_descriptor_sets(&info)?[0];
            let told = [vk::PushConstantRange {
                stage_flags: vk::ShaderStageFlags::ALL,
                offset: 0,
                size: TOLD,
            }];
            let info = vk::PipelineLayoutCreateInfo::default()
                .set_layouts(&kinds)
                .push_constant_ranges(&told);
            self.layout = d.create_pipeline_layout(&info, None)?;
        }
        Ok(())
    }

    /// Gives an image its number.
    pub(crate) fn place(&self, d: &ash::Device, view: vk::ImageView, writable: bool) -> Result<u32> {
        let mut places = lock(&self.places);
        let place = match places.free.pop() {
            Some(place) => place,
            None => {
                let next = places.used;
                anyhow::ensure!(next < PLACES, "too many images on the graphics card at once");
                places.used += 1;
                next
            }
        };
        let image = [vk::DescriptorImageInfo::default()
            .image_view(view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let write = |binding, kind| {
            vk::WriteDescriptorSet::default()
                .dst_set(self.set)
                .dst_binding(binding)
                .dst_array_element(place)
                .descriptor_type(kind)
                .image_info(&image)
        };
        let both = [
            write(0, vk::DescriptorType::SAMPLED_IMAGE),
            write(2, vk::DescriptorType::STORAGE_IMAGE),
        ];
        // SAFETY: the lock keeps other writers out, and no work on its way uses this place: it was never given, or came
        // back after all such work was done.
        unsafe { d.update_descriptor_sets(if writable { &both } else { &both[..1] }, &[]) };
        Ok(place)
    }

    pub(crate) fn give_back(&self, place: u32) {
        lock(&self.places).free.push(place);
    }

    /// # Safety
    /// The card no longer uses it.
    pub(crate) unsafe fn destroy(&self, d: &ash::Device) {
        // SAFETY: the caller's promise; what was never made is null, which Vulkan ignores.
        unsafe {
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_pool(self.pool, None);
            d.destroy_descriptor_set_layout(self.kinds, None);
            for sampler in &self.samplers {
                d.destroy_sampler(*sampler, None);
            }
        }
    }
}
