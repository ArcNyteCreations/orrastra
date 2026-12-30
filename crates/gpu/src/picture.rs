// SPDX-License-Identifier: GPL-3.0-or-later
use anyhow::{Context, Result, ensure};
use ash::vk;

use crate::drawing::{WHOLE, turn};
use crate::{Card, Drawing};

const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

/// A picture drawn without a window, read back from the card.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue and alpha of every pixel, row by row from the top.
    pub pixels: Vec<u8>,
}

impl Picture {
    /// Waits until the picture is done, so this is not for the window's thread.
    pub fn draw(card: &Card, drawing: &Drawing, width: u32, height: u32) -> Result<Picture> {
        let fits = 1..=card.most;
        ensure!(
            fits.contains(&width) && fits.contains(&height),
            "a picture of {width} x {height} can't be drawn: {} takes 1 to {} pixels a side",
            card.name(),
            card.most
        );
        let size = vk::Extent2D { width, height };
        let mut made = Made::default();
        // SAFETY: `make` waits for the card before it returns, also when it fails, so nothing is in use any more.
        let pixels = unsafe {
            let pixels = make(card, drawing, size, &mut made);
            made.destroy(card);
            pixels?
        };
        Ok(Picture { width, height, pixels })
    }

    /// Red, green and blue of one pixel.
    pub fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2]]
    }
}

/// Everything made for one picture, so it is destroyed however far the making came. Unmade ones are null, which
/// Vulkan ignores.
#[derive(Default)]
struct Made {
    image: vk::Image,
    image_memory: vk::DeviceMemory,
    view: vk::ImageView,
    buffer: vk::Buffer,
    buffer_memory: vk::DeviceMemory,
    pool: vk::CommandPool,
    done: vk::Fence,
}

impl Made {
    /// # Safety
    /// The card no longer uses any of it.
    unsafe fn destroy(&self, card: &Card) {
        // SAFETY: the caller's promise.
        unsafe {
            card.device.destroy_fence(self.done, None);
            card.device.destroy_command_pool(self.pool, None);
            card.device.destroy_buffer(self.buffer, None);
            card.device.free_memory(self.buffer_memory, None);
            card.device.destroy_image_view(self.view, None);
            card.device.destroy_image(self.image, None);
            card.device.free_memory(self.image_memory, None);
        }
    }
}

/// # Safety
/// `made` is destroyed by the caller afterward, and by nobody else.
unsafe fn make(card: &Card, drawing: &Drawing, size: vk::Extent2D, made: &mut Made) -> Result<Vec<u8>> {
    let d = &card.device;
    let bytes = u64::from(size.width) * u64::from(size.height) * 4;
    // SAFETY: plain use of handles made right here, each kept in `made`.
    unsafe {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(FORMAT)
            .extent(size.into())
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC);
        made.image = d
            .create_image(&info, None)
            .context("no room for the picture on the graphics card")?;
        made.image_memory = card.memory(
            d.get_image_memory_requirements(made.image),
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )?;
        d.bind_image_memory(made.image, made.image_memory, 0)?;
        let info = vk::ImageViewCreateInfo::default()
            .image(made.image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(FORMAT)
            .subresource_range(WHOLE);
        made.view = d.create_image_view(&info, None)?;

        let info = vk::BufferCreateInfo::default()
            .size(bytes)
            .usage(vk::BufferUsageFlags::TRANSFER_DST);
        made.buffer = d.create_buffer(&info, None)?;
        made.buffer_memory = card.memory(
            d.get_buffer_memory_requirements(made.buffer),
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        d.bind_buffer_memory(made.buffer, made.buffer_memory, 0)?;

        made.pool = d.create_command_pool(
            &vk::CommandPoolCreateInfo::default().queue_family_index(card.family),
            None,
        )?;
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(made.pool)
            .command_buffer_count(1);
        let commands = d.allocate_command_buffers(&info)?[0];
        d.begin_command_buffer(commands, &vk::CommandBufferBeginInfo::default())?;
        turn(
            card,
            commands,
            made.image,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        );
        drawing.record(card, commands, made.view, size);
        let (from, to) = (
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
        );
        turn(card, commands, made.image, from, to);
        let all = vk::BufferImageCopy::default()
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(WHOLE.aspect_mask)
                    .layer_count(1),
            )
            .image_extent(size.into());
        d.cmd_copy_image_to_buffer(commands, made.image, to, made.buffer, &[all]);
        let read = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        d.cmd_pipeline_barrier2(commands, &vk::DependencyInfo::default().memory_barriers(&read));
        d.end_command_buffer(commands)?;

        made.done = d.create_fence(&vk::FenceCreateInfo::default(), None)?;
        card.submit(vk::SubmitInfo::default().command_buffers(&[commands]), made.done)?;
        d.wait_for_fences(&[made.done], true, u64::MAX)?;

        let from = d.map_memory(made.buffer_memory, 0, bytes, vk::MemoryMapFlags::empty())?;
        let pixels = std::slice::from_raw_parts(from.cast::<u8>(), bytes as usize).to_vec();
        d.unmap_memory(made.buffer_memory);
        Ok(pixels)
    }
}
