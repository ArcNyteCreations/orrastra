// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use ash::{khr, vk};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::drawing::{WHOLE, turn};
use crate::{Card, Drawing};

/// The longest one wait may hold up the window's thread, in nanoseconds: two of them stay under 0.1 s.
const PATIENCE: u64 = 40_000_000;

/// The inside of a window, which the card draws into. For a window that leaves the drawing
/// to us, as winit's does.
pub struct Screen<W> {
    card: Arc<Card>,
    surfaces: khr::surface::Instance,
    swapchains: khr::swapchain::Device,
    surface: vk::SurfaceKHR,
    format: vk::SurfaceFormatKHR,
    pool: vk::CommandPool,
    commands: vk::CommandBuffer,
    taken: vk::Semaphore, // the window gave an image to draw into
    done: vk::Fence,      // the card finished the last drawing
    chain: Chain,
    _window: Arc<W>, // last, so the window outlives its surface
}

/// The images the window shows in turn. They fit one window size and are made again when it changes.
#[derive(Default)]
struct Chain {
    chain: vk::SwapchainKHR,
    size: vk::Extent2D,
    asked: vk::Extent2D, // the size `draw` was told; the window system may differ for a moment
    images: Vec<(vk::Image, vk::ImageView, vk::Semaphore)>, // the last says this image is drawn
    stale: bool,
}

impl<W: HasDisplayHandle + HasWindowHandle> Screen<W> {
    pub fn new(card: Arc<Card>, window: Arc<W>) -> Result<Screen<W>> {
        ensure!(card.shows, "this card was opened without a window system");
        let (display, handle) = (window.display_handle()?.as_raw(), window.window_handle()?.as_raw());
        let surfaces = khr::surface::Instance::new(&card.vulkan.entry, &card.vulkan.instance);
        let swapchains = khr::swapchain::Device::new(&card.vulkan.instance, &card.device);
        // SAFETY: the window is kept in `_window` for as long as the surface lives.
        let surface =
            unsafe { ash_window::create_surface(&card.vulkan.entry, &card.vulkan.instance, display, handle, None) }?;
        // Kept from here on, so whatever is made below is cleaned up when a later step fails.
        let mut screen = Screen {
            card,
            surfaces,
            swapchains,
            surface,
            format: vk::SurfaceFormatKHR::default(),
            pool: vk::CommandPool::null(),
            commands: vk::CommandBuffer::null(),
            taken: vk::Semaphore::null(),
            done: vk::Fence::null(),
            chain: Chain {
                stale: true,
                ..Chain::default()
            },
            _window: window,
        };
        let card = &screen.card;
        // SAFETY: plain use of the card's own handles.
        unsafe {
            ensure!(
                screen
                    .surfaces
                    .get_physical_device_surface_support(card.physical, card.family, surface)?,
                "{} can't draw into a window",
                card.name()
            );
            let formats = screen
                .surfaces
                .get_physical_device_surface_formats(card.physical, surface)?;
            let plain = [vk::Format::B8G8R8A8_UNORM, vk::Format::R8G8B8A8_UNORM];
            screen.format = *formats
                .iter()
                .find(|f| plain.contains(&f.format) && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR)
                .context("the window takes no ordinary 8-bit colors")?;
            let info = vk::CommandPoolCreateInfo::default()
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                .queue_family_index(card.family);
            screen.pool = card.device.create_command_pool(&info, None)?;
            let info = vk::CommandBufferAllocateInfo::default()
                .command_pool(screen.pool)
                .command_buffer_count(1);
            screen.commands = card.device.allocate_command_buffers(&info)?[0];
            screen.taken = card
                .device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?;
            let ready = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
            screen.done = card.device.create_fence(&ready, None)?;
        }
        Ok(screen)
    }

    /// Draws into a window that is `width` by `height` pixels inside. False when the window or the card was not ready:
    /// nothing changed on screen, and the caller asks for another redraw. Nothing to do while it is minimized.
    pub fn draw(&mut self, drawing: &Drawing, width: u32, height: u32) -> Result<bool> {
        if width == 0 || height == 0 {
            return Ok(true);
        }
        // SAFETY: only waits for our own fence.
        match unsafe { self.card.device.wait_for_fences(&[self.done], true, PATIENCE) } {
            Ok(()) => {}
            Err(vk::Result::TIMEOUT) => return Ok(false),
            Err(e) => return Err(e).context("the graphics card stopped answering"),
        }
        let wanted = vk::Extent2D { width, height };
        if (self.chain.stale || self.chain.asked != wanted) && !self.remake(wanted)? {
            return Ok(true);
        }
        // SAFETY: the fence says the card is done with `taken` from the last drawing.
        let taken = unsafe {
            self.swapchains
                .acquire_next_image(self.chain.chain, PATIENCE, self.taken, vk::Fence::null())
        };
        match taken {
            Ok((index, changed)) => {
                self.chain.stale = changed;
                self.show(drawing, index)?;
                Ok(true)
            }
            Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => Ok(false),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                self.chain.stale = true; // the window changed size since the last step
                Ok(false)
            }
            Err(e) => Err(e).context("the window gave nothing to draw into"),
        }
    }

    /// Draws into image `index` and hands it to the window.
    fn show(&mut self, drawing: &Drawing, index: u32) -> Result<()> {
        let (image, view, drawn) = self.chain.images[index as usize];
        let (card, d) = (&*self.card, &self.card.device);
        // SAFETY: the card is done with everything of the last drawing (see `draw`), and image `index` is ours.
        unsafe {
            let once = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            d.begin_command_buffer(self.commands, &once)?;
            let on = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
            turn(card, self.commands, image, vk::ImageLayout::UNDEFINED, on);
            drawing.record(card, self.commands, view, self.chain.size);
            turn(card, self.commands, image, on, vk::ImageLayout::PRESENT_SRC_KHR);
            d.end_command_buffer(self.commands)?;
            let (taken, commands, drawn) = ([self.taken], [self.commands], [drawn]);
            let work = vk::SubmitInfo::default()
                .wait_semaphores(&taken)
                .wait_dst_stage_mask(&[vk::PipelineStageFlags::ALL_COMMANDS])
                .command_buffers(&commands)
                .signal_semaphores(&drawn);
            d.reset_fences(&[self.done])?;
            card.submit(work, self.done)?;
            let (chains, indices) = ([self.chain.chain], [index]);
            let give = vk::PresentInfoKHR::default()
                .wait_semaphores(&drawn)
                .swapchains(&chains)
                .image_indices(&indices);
            match card.present(&self.swapchains, &give) {
                Ok(changed) => self.chain.stale |= changed,
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.chain.stale = true,
                Err(e) => return Err(e).context("the window did not take the drawing"),
            }
        }
        Ok(())
    }

    /// Makes the images again for the window's size. False while the window has no inside to draw into.
    fn remake(&mut self, wanted: vk::Extent2D) -> Result<bool> {
        let (card, d) = (&self.card, &self.card.device);
        // SAFETY: the old images are let go only once the card is done with them.
        unsafe {
            let can = self
                .surfaces
                .get_physical_device_surface_capabilities(card.physical, self.surface)?;
            // the window system knows its size better than the caller, except where it leaves the choice (Wayland)
            let size = if can.current_extent.width == u32::MAX {
                wanted
            } else {
                can.current_extent
            };
            if size.width == 0 || size.height == 0 {
                return Ok(false);
            }
            let most = if can.max_image_count == 0 {
                u32::MAX
            } else {
                can.max_image_count
            };
            let alpha = [vk::CompositeAlphaFlagsKHR::OPAQUE, vk::CompositeAlphaFlagsKHR::INHERIT];
            let alpha = alpha.into_iter().find(|a| can.supported_composite_alpha.contains(*a));
            let alpha = alpha.context("the window can only be see-through")?;
            // The last drawing is done, but only this says that the window has let go of it too. It waits for all work
            // on the card, so it has to go before anything long runs there (docs/DECISIONS.md, "Which thread draws").
            card.wait_idle()?;
            let old = std::mem::take(&mut self.chain);
            let info = vk::SwapchainCreateInfoKHR::default()
                .surface(self.surface)
                .min_image_count((can.min_image_count + 1).min(most))
                .image_format(self.format.format)
                .image_color_space(self.format.color_space)
                .image_extent(size)
                .image_array_layers(1)
                .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
                .pre_transform(can.current_transform)
                .composite_alpha(alpha)
                .present_mode(vk::PresentModeKHR::FIFO)
                .clipped(true)
                .old_swapchain(old.chain);
            let made = self.swapchains.create_swapchain(&info, None);
            self.free(old);
            self.chain.chain = made.context("the window can't be drawn into")?;
            (self.chain.size, self.chain.asked) = (size, wanted);
            for image in self.swapchains.get_swapchain_images(self.chain.chain)? {
                let info = vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(self.format.format)
                    .subresource_range(WHOLE);
                let view = d.create_image_view(&info, None)?;
                self.chain.images.push((image, view, vk::Semaphore::null()));
                let drawn = d.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?;
                self.chain.images.last_mut().expect("just added").2 = drawn;
            }
        }
        Ok(true)
    }
}

impl<W> Screen<W> {
    /// # Safety
    /// The card no longer uses the chain.
    unsafe fn free(&self, chain: Chain) {
        // SAFETY: the caller's promise.
        unsafe {
            for (_, view, drawn) in chain.images {
                self.card.device.destroy_image_view(view, None);
                self.card.device.destroy_semaphore(drawn, None);
            }
            self.swapchains.destroy_swapchain(chain.chain, None);
        }
    }
}

impl<W> Drop for Screen<W> {
    fn drop(&mut self) {
        let chain = std::mem::take(&mut self.chain);
        // SAFETY: waits until the card is done; what was never made is null, which Vulkan ignores.
        unsafe {
            let d = &self.card.device;
            let _ = self.card.wait_idle();
            self.free(chain);
            d.destroy_fence(self.done, None);
            d.destroy_semaphore(self.taken, None);
            d.destroy_command_pool(self.pool, None);
            self.surfaces.destroy_surface(self.surface, None);
        }
    }
}
