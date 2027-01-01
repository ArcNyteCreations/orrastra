// SPDX-License-Identifier: GPL-3.0-or-later
//! What lives in the card's memory.

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use ash::vk;
use bytemuck::Pod;
use gpu_allocator::MemoryLocation;
use gpu_allocator::vulkan::Allocation;

use crate::Card;
use crate::card::{Gone, whole};

/// Who a [`Buffer`] is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Memory {
    /// The card alone. Fastest there; [`crate::Work::copy`] fills it.
    Card,
    /// Written here, read by the card.
    Write,
    /// Written here, and only copied from by the card. Much of it is written faster than into [`Memory::Write`], which may lie on
    /// the card.
    Bring,
    /// Written by the card, read here.
    Read,
}

/// A piece of memory that programs on the card use by its address. What is in a new one is not defined.
pub struct Buffer {
    card: Arc<Card>,
    pub(crate) buffer: vk::Buffer,
    held: Option<Allocation>, // `None` only while it is dropped
    address: u64,
    bytes: u64,
}

impl Buffer {
    pub fn new(card: &Arc<Card>, bytes: u64, memory: Memory) -> Result<Buffer> {
        ensure!(bytes > 0, "a buffer needs at least one byte");
        let rays = match card.rays {
            Some(_) => {
                vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR
                    | vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR
            }
            None => vk::BufferUsageFlags::empty(),
        };
        let info = vk::BufferCreateInfo::default().size(bytes).usage(
            rays | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
                | vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::INDIRECT_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::TRANSFER_DST,
        );
        let location = match memory {
            Memory::Card => MemoryLocation::GpuOnly,
            Memory::Write => MemoryLocation::CpuToGpu,
            Memory::Bring | Memory::Read => MemoryLocation::GpuToCpu,
        };
        // SAFETY: plain use of the card; the buffer is destroyed here when a later step fails.
        unsafe {
            let d = &card.device;
            let buffer = d.create_buffer(&info, None)?;
            let held = card
                .allocate("buffer", d.get_buffer_memory_requirements(buffer), location, true)
                .with_context(|| format!("no room on the graphics card for {bytes} more bytes"));
            let held = match held {
                Ok(held) => held,
                Err(e) => {
                    d.destroy_buffer(buffer, None);
                    return Err(e);
                }
            };
            let (memory, at) = (held.memory(), held.offset());
            // Kept from here on, so it is given back when binding fails.
            let mut made = Buffer {
                card: card.clone(),
                buffer,
                held: Some(held),
                address: 0,
                bytes,
            };
            d.bind_buffer_memory(buffer, memory, at)?;
            made.address = d.get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(buffer));
            Ok(made)
        }
    }

    /// A new buffer for the card to read, holding `what`.
    pub fn of<T: Pod>(card: &Arc<Card>, what: &[T]) -> Result<Buffer> {
        let bytes: &[u8] = bytemuck::cast_slice(what);
        let mut buffer = Buffer::new(card, bytes.len().max(1) as u64, Memory::Write)?;
        buffer.write(0, what);
        Ok(buffer)
    }

    /// Where it lies: a pointer in a program on the card, which nobody checks there (docs/DECISIONS.md). Good while the
    /// buffer lives, and for work begun before it was dropped.
    pub fn address(&self) -> u64 {
        self.address
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Writes from byte `at` on. The card may be reading: write only where no work on its way looks.
    ///
    /// # Panics
    /// When it doesn't fit, or the buffer is not [`Memory::Write`] or [`Memory::Bring`].
    pub fn write<T: Pod>(&mut self, at: u64, what: &[T]) {
        let bytes = bytemuck::cast_slice(what);
        let all = self.held.as_mut().and_then(|h| h.mapped_slice_mut());
        let all = all.expect("only a buffer made to be written can be");
        all[at as usize..][..bytes.len()].copy_from_slice(bytes);
    }

    /// What the card wrote. Meaningful once that work is done.
    ///
    /// # Panics
    /// When the buffer is not [`Memory::Read`].
    pub fn read<T: Pod>(&self) -> Vec<T> {
        let all = self.held.as_ref().and_then(|h| h.mapped_slice());
        let all = &all.expect("only a buffer made to be read can be")[..self.bytes as usize];
        bytemuck::allocation::pod_collect_to_vec(&all[..all.len() / size_of::<T>() * size_of::<T>()])
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        if let Some(held) = self.held.take() {
            self.card.drop_later(Gone::Buffer(self.buffer, held));
        }
    }
}

/// What one pixel of an [`Image`] holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// Red, green, blue and alpha, 0 to 255 as on screen.
    Color,
    /// Red, green, blue and alpha as light, 16-bit floats.
    Light,
    /// One 32-bit float.
    Number,
    /// One byte, 0 to 1 when read.
    Gray,
    /// How far away what is drawn there is. Only for [`crate::Work::paint`] to sort by; programs can look, not write.
    Depth,
}

impl Format {
    pub(crate) fn vulkan(self) -> vk::Format {
        match self {
            Format::Color => vk::Format::R8G8B8A8_UNORM,
            Format::Light => vk::Format::R16G16B16A16_SFLOAT,
            Format::Number => vk::Format::R32_SFLOAT,
            Format::Gray => vk::Format::R8_UNORM,
            Format::Depth => vk::Format::D32_SFLOAT,
        }
    }

    pub(crate) fn aspect(self) -> vk::ImageAspectFlags {
        match self {
            Format::Depth => vk::ImageAspectFlags::DEPTH,
            _ => vk::ImageAspectFlags::COLOR,
        }
    }

    pub(crate) fn bytes(self) -> u64 {
        match self {
            Format::Color | Format::Number | Format::Depth => 4,
            Format::Light => 8,
            Format::Gray => 1,
        }
    }
}

/// A picture on the card. Programs find it by its [`number`](Image::number).
pub struct Image {
    card: Arc<Card>,
    pub(crate) image: vk::Image,
    pub(crate) view: vk::ImageView,
    held: Option<Allocation>,
    number: Option<u32>,
    pub(crate) format: Format,
    size: [u32; 2],
}

impl Image {
    pub fn new(card: &Arc<Card>, size: [u32; 2], format: Format) -> Result<Image> {
        let [width, height] = size;
        let fits = 1..=card.most;
        ensure!(
            fits.contains(&width) && fits.contains(&height),
            "an image of {width} x {height} can't be made: {} takes 1 to {} pixels a side",
            card.name(),
            card.most
        );
        let use_ = match format {
            Format::Depth => vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            _ => vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::STORAGE,
        };
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format.vulkan())
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(
                use_ | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_SRC
                    | vk::ImageUsageFlags::TRANSFER_DST,
            );
        let d = &card.device;
        // SAFETY: plain use of the card. `made` cleans up when a later step fails.
        unsafe {
            let mut made = Image {
                card: card.clone(),
                image: d.create_image(&info, None)?,
                view: vk::ImageView::null(),
                held: None,
                number: None,
                format,
                size,
            };
            let need = d.get_image_memory_requirements(made.image);
            let held = card
                .allocate("image", need, MemoryLocation::GpuOnly, false)
                .with_context(|| format!("no room on the graphics card for an image of {width} x {height}"))?;
            let (memory, at) = (held.memory(), held.offset());
            made.held = Some(held);
            d.bind_image_memory(made.image, memory, at)?;
            let info = vk::ImageViewCreateInfo::default()
                .image(made.image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format.vulkan())
                .subresource_range(whole(format.aspect()));
            made.view = d.create_image_view(&info, None)?;
            made.number = Some(card.table.place(d, made.view, format != Format::Depth)?);
            card.fresh(made.image, format.aspect());
            Ok(made)
        }
    }

    /// Its place in the card's table of images (`shaders/table.slang`).
    pub fn number(&self) -> u32 {
        self.number.expect("every finished image has one")
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn format(&self) -> Format {
        self.format
    }

    pub fn bytes(&self) -> u64 {
        u64::from(self.size[0]) * u64::from(self.size[1]) * self.format.bytes()
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        let gone = Gone::Image(self.image, self.view, self.held.take(), self.number);
        self.card.drop_later(gone);
    }
}
