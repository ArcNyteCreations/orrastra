// SPDX-License-Identifier: GPL-3.0-or-later
use std::ffi::c_char;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use ash::prelude::VkResult;
use ash::{khr, vk};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

use crate::awake::Awake;
use crate::bright::{Bright, Watch};
use crate::card::{Checker, turn};
use crate::{Card, Compute, Format, Image, Work};

/// The longest to wait for the window to give an image, in nanoseconds. A hidden window may give none.
const PATIENCE: u64 = 500_000_000;
const LAST: Duration = Duration::from_nanos(PATIENCE);

/// The inside of a window, which shows finished pictures. For a window that leaves the drawing to us, as winit's
/// does. Make it on the window's thread, then give it to the thread that draws: showing waits for the screen.
pub struct Screen {
    card: Arc<Card>,
    surfaces: khr::surface::Instance,
    swapchains: khr::swapchain::Device,
    waits: Option<khr::present_wait::Device>,
    surface: vk::SurfaceKHR,
    format: vk::SurfaceFormatKHR,
    hdr: Hdr,
    mode: vk::PresentModeKHR,
    taken: Vec<(vk::Semaphore, u64)>, // says the window gave an image, and the number of the work that waited for it
    chain: Chain,
    old: Vec<Chain>, // the window may still be showing one of their images
    place: Place,    // last, so the window outlives its surface
}

/// What a window on an HDR screen needs.
struct Hdr {
    /// How the window takes 8 bits, and plain light where it can.
    usual: vk::SurfaceFormatKHR,
    light: Option<vk::SurfaceFormatKHR>,
    watch: Watch,
    now: Option<Bright>,
    /// Turns the picture into plain light, in here.
    program: Option<(Compute, Image)>,
}

/// A window to draw into, for as long as someone does, and how it is drawn into.
#[derive(Clone)]
pub struct Place {
    display: RawDisplayHandle,
    window: RawWindowHandle,
    at_once: bool,
    hdr: Arc<AtomicBool>,
    _alive: Arc<dyn Send + Sync>,
}

impl Place {
    /// Only on the window's own thread. `at_once` shows pictures without waiting for the screen's rhythm, which can tear: only
    /// for measuring.
    pub fn new<W>(window: Arc<W>, at_once: bool) -> Result<Place>
    where
        W: HasDisplayHandle + HasWindowHandle + Send + Sync + 'static,
    {
        Ok(Place {
            display: window.display_handle()?.as_raw(),
            window: window.window_handle()?.as_raw(),
            at_once,
            hdr: Arc::default(),
            _alive: window,
        })
    }
}

// SAFETY: the handles are numbers and pointers that Vulkan is given to find the window. Windows, X11 and Wayland let any
// thread do that, and `_alive` keeps the window there. (A Mac would not: there only the window's own thread may.)
unsafe impl Send for Place {}

/// What Vulkan needs for windows of this window system.
#[cfg(not(test))]
pub(crate) fn extensions(display: RawDisplayHandle) -> VkResult<&'static [*const c_char]> {
    ash_window::enumerate_required_extensions(display)
}

/// # Safety
/// The window lives as long as what this makes.
#[cfg(not(test))]
unsafe fn surface(card: &Card, place: &Place) -> VkResult<vk::SurfaceKHR> {
    let vulkan = &card.vulkan;
    // SAFETY: the caller's promise.
    unsafe { ash_window::create_surface(&vulkan.entry, &vulkan.instance, place.display, place.window, None) }
}

/// The tests in this crate have no window: Vulkan makes them one that nobody sees.
#[cfg(test)]
pub(crate) fn extensions(_: RawDisplayHandle) -> VkResult<&'static [*const c_char]> {
    const BOTH: [*const c_char; 2] = [khr::surface::NAME.as_ptr(), ash::ext::headless_surface::NAME.as_ptr()];
    Ok(&BOTH)
}

#[cfg(test)]
unsafe fn surface(card: &Card, place: &Place) -> VkResult<vk::SurfaceKHR> {
    assert!(matches!(place.window, RawWindowHandle::Web(_)), "no real window");
    let headless = ash::ext::headless_surface::Instance::new(&card.vulkan.entry, &card.vulkan.instance);
    // SAFETY: it needs nothing.
    unsafe { headless.create_headless_surface(&Default::default(), None) }
}

/// The images the window shows in turn. They fit one window size and are made again when it changes.
#[derive(Default)]
struct Chain {
    chain: vk::SwapchainKHR,
    size: vk::Extent2D,
    asked: [u32; 2], // the size `show` was told; the window system may differ for a moment
    images: Vec<Shown>,
    given: u64, // how many pictures went to the window
    stale: bool,
}

#[derive(Clone, Copy, Default)]
struct Shown {
    image: vk::Image,
    drawn: vk::Semaphore, // the picture is in it
    let_go: vk::Fence,    // the window is done with `drawn`, where the card can say so
}

impl Screen {
    /// `at_once` shows pictures without waiting for the screen's rhythm, which can tear: only for measuring.
    pub fn new<W>(card: &Arc<Card>, window: Arc<W>, at_once: bool) -> Result<Screen>
    where
        W: HasDisplayHandle + HasWindowHandle + Send + Sync + 'static,
    {
        Screen::at(card, Place::new(window, at_once)?)
    }

    /// The window, to open it on another card with [`Screen::open`] once this is dropped: a window takes one at a time.
    pub(crate) fn place(&self) -> Place {
        self.place.clone()
    }

    /// Opens a card of its own for this window, on any thread: it can take a while. The one of this name if it is there, else the
    /// best. `checker` goes on counting its mistakes. Also for a window whose last card was lost.
    pub fn open(place: Place, checker: Checker, name: &str) -> Result<Screen> {
        let card = Card::open_after(Some(place.display), checker, name)?;
        Screen::at(&Arc::new(card), place)
    }

    pub fn card(&self) -> &Arc<Card> {
        &self.card
    }

    fn at(card: &Arc<Card>, place: Place) -> Result<Screen> {
        ensure!(card.shows, "this card was opened without a window system");
        let at_once = place.at_once;
        let surfaces = khr::surface::Instance::new(&card.vulkan.entry, &card.vulkan.instance);
        let swapchains = khr::swapchain::Device::new(&card.vulkan.instance, &card.device);
        let waits = card
            .tells
            .then_some(())
            .filter(|_| !at_once)
            .map(|_| khr::present_wait::Device::new(&card.vulkan.instance, &card.device));
        // SAFETY: the window is kept in `place` for as long as the surface lives.
        let surface = unsafe { surface(card, &place) }?;
        // Kept from here on, so whatever is made below is cleaned up when a later step fails.
        let mut screen = Screen {
            card: card.clone(),
            surfaces,
            swapchains,
            waits,
            surface,
            format: vk::SurfaceFormatKHR::default(),
            hdr: Hdr {
                usual: vk::SurfaceFormatKHR::default(),
                light: None,
                watch: Watch::new(place.window),
                now: None,
                program: None,
            },
            mode: vk::PresentModeKHR::FIFO,
            taken: vec![],
            chain: Chain {
                stale: true,
                ..Chain::default()
            },
            old: vec![],
            place,
        };
        // SAFETY: only asks what the window can do.
        unsafe {
            let s = &screen.surfaces;
            ensure!(
                s.get_physical_device_surface_support(card.physical, card.family, surface)?,
                "{} can't draw into a window",
                card.name()
            );
            let formats = s.get_physical_device_surface_formats(card.physical, surface)?;
            let plain = [vk::Format::B8G8R8A8_UNORM, vk::Format::R8G8B8A8_UNORM];
            let modes = s.get_physical_device_surface_present_modes(card.physical, surface)?;
            screen.format = *formats
                .iter()
                .find(|f| plain.contains(&f.format) && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR)
                .context("the window takes no ordinary 8-bit colors")?;
            screen.hdr.usual = screen.format;
            screen.hdr.light = formats.into_iter().find(|f| {
                let light = vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT;
                // the window of the tests has only 8 bits: any other of its formats stands in
                f.format == vk::Format::R16G16B16A16_SFLOAT && f.color_space == light
                    || cfg!(test) && *f != screen.format
            });
            if at_once && modes.contains(&vk::PresentModeKHR::IMMEDIATE) {
                screen.mode = vk::PresentModeKHR::IMMEDIATE;
            }
        }
        Ok(screen)
    }

    /// Whether this window may use an HDR screen when it is on one, to switch at any time. At first it may not, and looks there as on any
    /// other. It stays with the window when the card is lost.
    pub fn may_be_bright(&self) -> Arc<AtomicBool> {
        self.place.hdr.clone()
    }

    /// The HDR screen the window is on now, if it may use one and the card can. A picture for it goes on past 1, which is the white of
    /// everything else there; only a [`Format::Light`] holds that. To be asked before each picture: what it says goes for [`Screen::show`].
    pub fn bright(&mut self) -> Option<Bright> {
        let may = self.hdr.light.is_some() && self.place.hdr.load(Ordering::Relaxed);
        self.hdr.now = self.hdr.watch.now().filter(|_| may);
        let format = self
            .hdr
            .light
            .filter(|_| self.hdr.now.is_some())
            .unwrap_or(self.hdr.usual);
        if format != self.format {
            self.format = format;
            self.chain.stale = true;
        }
        if self.hdr.now.is_none() {
            self.hdr.program = None; // as large as the window
        }
        self.hdr.now
    }

    /// Hands `work` to the card and shows `picture`, which it draws, in a window that is `size` pixels inside. The work is
    /// always done. False when the picture did not get on screen, because the window changed or was not ready: draw
    /// again.
    ///
    /// # Panics
    /// When the picture is a [`Format::Depth`].
    pub fn show(&mut self, mut work: Work, picture: &Image, size: [u32; 2]) -> Result<bool> {
        assert_ne!(picture.format, Format::Depth, "a window shows colors");
        self.forget_old()?;
        if size.contains(&0) || ((self.chain.stale || self.chain.asked != size) && !self.remake(size)?) {
            work.send()?;
            return Ok(true); // minimized: there is nothing to show it in
        }
        work.part("show");
        let taken = self.free_semaphore()?;
        // SAFETY: no work waits for `taken` any more.
        let got = unsafe {
            let none = vk::Fence::null();
            self.card.ask(|_| {
                self.swapchains
                    .acquire_next_image(self.chain.chain, PATIENCE, self.taken[taken].0, none)
            })
        };
        let index = match got {
            Ok((index, changed)) => {
                self.chain.stale = changed;
                index
            }
            Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => {
                work.send()?;
                return Ok(false);
            }
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                self.chain.stale = true; // the window changed size since the last step
                work.send()?;
                return Ok(false);
            }
            Err(e) => return Err(e).context("the window gave nothing to draw into"),
        };
        let to = self.chain.images[index as usize];
        let from = match self.hdr.now {
            Some(bright) => self.light(&mut work, picture, bright)?,
            None => picture.image,
        };
        // SAFETY: the image is ours until it is presented, and its last trip through the window is over, which
        // `let_go` tells where the card can.
        unsafe {
            if to.let_go != vk::Fence::null() {
                let began = Awake::now();
                while let Err(e) = self.card.ask(|d| d.wait_for_fences(&[to.let_go], true, PATIENCE)) {
                    if e != vk::Result::TIMEOUT || began.elapsed() > self.card.stuck {
                        return Err(e).context("the window does not let go of its image");
                    }
                }
                self.card.device.reset_fences(&[to.let_go])?;
            }
            self.record(&work, from, picture.size(), to.image);
            self.taken[taken].1 = work.number();
            work.submit(&[self.taken[taken].0], &[to.drawn])?;
            let (chains, indices, drawn, let_go) = ([self.chain.chain], [index], [to.drawn], [to.let_go]);
            let mut fences = vk::SwapchainPresentFenceInfoEXT::default().fences(&let_go);
            let mut give = vk::PresentInfoKHR::default()
                .wait_semaphores(&drawn)
                .swapchains(&chains)
                .image_indices(&indices);
            if self.card.lets_go {
                give = give.push_next(&mut fences);
            }
            let ids = [self.chain.given + 1];
            let mut ids = vk::PresentIdKHR::default().present_ids(&ids);
            if self.waits.is_some() {
                give = give.push_next(&mut ids);
            }
            match self.card.present(&self.swapchains, &give) {
                Ok(changed) => {
                    self.chain.given += 1;
                    self.chain.stale |= changed;
                }
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                    self.chain.stale = true;
                    return Ok(false);
                }
                Err(e) => return Err(e).context("the window did not take the drawing"),
            }
        }
        Ok(true)
    }

    /// Waits until the last picture is on the screen, for `patience` at most: a covered window may never show it. Nothing
    /// to wait for where the driver can't tell.
    pub fn seen(&self, patience: Duration) {
        let Some(waits) = self.waits.as_ref().filter(|_| self.chain.given > 0) else {
            return;
        };
        // SAFETY: the chain is there and only this thread uses it. When this fails, the next `show` finds out why.
        let _ = unsafe { waits.wait_for_present(self.chain.chain, self.chain.given, patience.as_nanos() as u64) };
    }

    /// Whether no picture waits in a line for the screen: [`Screen::seen`] can tell, or they are shown at once.
    pub fn no_line(&self) -> bool {
        self.waits.is_some() || self.mode == vk::PresentModeKHR::IMMEDIATE
    }

    /// The picture as plain light, which 1 is 80 cd/m² of.
    fn light(&mut self, work: &mut Work, picture: &Image, bright: Bright) -> Result<vk::Image> {
        let size = picture.size();
        if self.hdr.program.as_ref().is_none_or(|(_, i)| i.size() != size) {
            let into = Image::new(&self.card, size, Format::Light)?;
            let program = match self.hdr.program.take() {
                Some((program, _)) => program,
                None => Compute::new(&self.card, crate::code!("bright"), "bright")?,
            };
            self.hdr.program = Some((program, into));
        }
        let (program, into) = self.hdr.program.as_ref().expect("just made");
        let white = (bright.white / 80.0).to_bits();
        let told = [picture.number(), into.number(), size[0], size[1], white];
        work.compute(program, &told, [size[0].div_ceil(8), size[1].div_ceil(8), 1]);
        Ok(into.image)
    }

    /// Copies the picture into the window's image, stretched if the sizes differ for a moment.
    ///
    /// # Safety
    /// The image was just taken from the window.
    unsafe fn record(&self, work: &Work, picture: vk::Image, whole: [u32; 2], to: vk::Image) {
        let corner = |[x, y]: [u32; 2]| vk::Offset3D {
            x: x as i32,
            y: y as i32,
            z: 1,
        };
        let all = vk::ImageSubresourceLayers::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .layer_count(1);
        let zero = vk::Offset3D::default();
        let size = [self.chain.size.width, self.chain.size.height];
        let what = [vk::ImageBlit::default()
            .src_subresource(all)
            .src_offsets([zero, corner(whole)])
            .dst_subresource(all)
            .dst_offsets([zero, corner(size)])];
        let (from, into) = (vk::ImageLayout::GENERAL, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
        let before = [turn(to, vk::ImageLayout::UNDEFINED, into)];
        let after = [turn(to, into, vk::ImageLayout::PRESENT_SRC_KHR)];
        let (d, c) = (&self.card.device, work.commands());
        // SAFETY: `commands` is being recorded, and both images live until it is done.
        unsafe {
            d.cmd_pipeline_barrier2(c, &vk::DependencyInfo::default().image_memory_barriers(&before));
            d.cmd_blit_image(c, picture, from, to, into, &what, vk::Filter::NEAREST);
            d.cmd_pipeline_barrier2(c, &vk::DependencyInfo::default().image_memory_barriers(&after));
        }
    }

    /// The place in `taken` of a semaphore no work waits for.
    fn free_semaphore(&mut self) -> Result<usize> {
        if let Some(free) = self.taken.iter().position(|(_, number)| self.card.is_over(*number)) {
            return Ok(free);
        }
        // SAFETY: plain use of the card.
        let new = unsafe {
            self.card
                .device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?
        };
        self.taken.push((new, 0));
        Ok(self.taken.len() - 1)
    }

    /// Makes the images again for the window's size. False while the window has no inside to draw into.
    fn remake(&mut self, wanted: [u32; 2]) -> Result<bool> {
        let (card, d) = (&self.card, &self.card.device);
        // SAFETY: plain use of the card and the window. The old images are let go in `forget_old` or after waiting.
        unsafe {
            let can = self
                .surfaces
                .get_physical_device_surface_capabilities(card.physical, self.surface)?;
            // the window system knows its size better than the caller, except where it leaves the choice (Wayland)
            let size = if can.current_extent.width == u32::MAX {
                vk::Extent2D {
                    width: wanted[0],
                    height: wanted[1],
                }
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
            let info = vk::SwapchainCreateInfoKHR::default()
                .surface(self.surface)
                .min_image_count((can.min_image_count + 1).min(most))
                .image_format(self.format.format)
                .image_color_space(self.format.color_space)
                .image_extent(size)
                .image_array_layers(1)
                .image_usage(vk::ImageUsageFlags::TRANSFER_DST)
                .pre_transform(can.current_transform)
                .composite_alpha(alpha)
                .present_mode(self.mode)
                .clipped(true)
                .old_swapchain(self.chain.chain);
            let made = card.ask(|_| self.swapchains.create_swapchain(&info, None));
            let old = std::mem::take(&mut self.chain);
            if card.lets_go {
                self.old.push(old);
            } else {
                card.finish()?; // the only way left to know that the window has let go of them
                self.free(old);
            }
            self.chain.chain = made.context("the window can't be drawn into")?;
            (self.chain.size, self.chain.asked) = (size, wanted);
            for image in self.swapchains.get_swapchain_images(self.chain.chain)? {
                self.chain.images.push(Shown {
                    image,
                    ..Shown::default()
                });
                let new = self.chain.images.last_mut().expect("just added");
                new.drawn = d.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?;
                if card.lets_go {
                    let free = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
                    new.let_go = d.create_fence(&free, None)?;
                }
            }
        }
        Ok(true)
    }

    /// Destroys the images of earlier sizes that the window has let go of.
    fn forget_old(&mut self) -> Result<()> {
        let mut i = 0;
        while i < self.old.len() {
            let mut free = true;
            for shown in &self.old[i].images {
                // SAFETY: only looks at our own fence.
                free &= self.card.ask(|d| unsafe { d.get_fence_status(shown.let_go) })?;
            }
            if free {
                let old = self.old.swap_remove(i);
                // SAFETY: the window is done with all of its images, so the card is too: it drew them first.
                unsafe { self.free(old) };
            } else {
                i += 1;
            }
        }
        Ok(())
    }

    /// # Safety
    /// Neither the card nor the window uses the chain any more.
    unsafe fn free(&self, chain: Chain) {
        let d = &self.card.device;
        // SAFETY: the caller's promise; what was never made is null, which Vulkan ignores.
        unsafe {
            for shown in chain.images {
                d.destroy_semaphore(shown.drawn, None);
                d.destroy_fence(shown.let_go, None);
            }
            self.swapchains.destroy_swapchain(chain.chain, None);
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let last = std::mem::take(&mut self.chain);
        let all: Vec<_> = self.old.drain(..).chain([last]).collect();
        // SAFETY: waits until the card, and where it can tell also the window, is done with what is ours.
        unsafe {
            let d = &self.card.device;
            let fences: Vec<_> = all.iter().flat_map(|c| &c.images).map(|s| s.let_go).collect();
            if !self.taken.iter().all(|(_, n)| self.card.wait(*n, LAST) == Ok(true)) {
                let _ = self.card.wait_idle(); // the card is lost, or very slow
            }
            let told = self.card.lets_go
                && !fences.contains(&vk::Fence::null())
                && (fences.is_empty() || d.wait_for_fences(&fences, true, PATIENCE).is_ok());
            // Vulkan's checker before 2024 doesn't know what a present fence says, and calls `drawn` still in use.
            if !told || self.card.vulkan.checked() {
                let _ = self.card.wait_idle();
            }
            for chain in all {
                self.free(chain);
            }
            for (taken, _) in &self.taken {
                d.destroy_semaphore(*taken, None);
            }
            self.surfaces.destroy_surface(self.surface, None);
        }
    }
}
