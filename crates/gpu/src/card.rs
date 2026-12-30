// SPDX-License-Identifier: GPL-3.0-or-later
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use anyhow::{Context, Result, bail, ensure};
use ash::prelude::VkResult;
use ash::{ext, khr, vk};
use raw_window_handle::RawDisplayHandle;

const VALIDATION: &CStr = c"VK_LAYER_KHRONOS_validation";
const NO_DRIVER: &str = "Orrastra found no Vulkan graphics driver. Install the newest driver for your graphics card, from \
                         the website of its maker (NVIDIA, AMD or Intel), then start Orrastra again";

/// The graphics card in use: one Vulkan 1.3 device with one queue that draws. Any thread may use it.
pub struct Card {
    pub(crate) physical: vk::PhysicalDevice,
    pub(crate) device: ash::Device,
    /// Vulkan lets one thread at a time use a queue, so it is only reached through the methods below.
    queue: Mutex<vk::Queue>,
    pub(crate) family: u32,
    pub(crate) shows: bool, // opened for a window system
    pub(crate) most: u32,   // the longest side a picture may have
    name: String,
    pub(crate) vulkan: Vulkan, // last, so it ends after the device
}

impl Card {
    /// Opens the best card. `display` is the window system a [`crate::Screen`] will be made on; `None` when only
    /// pictures are drawn.
    pub fn open(display: Option<RawDisplayHandle>) -> Result<Card> {
        let vulkan = Vulkan::start(display)?;
        let shows = display.is_some();
        let Some((physical, family, is)) = best(&vulkan.instance, shows)? else {
            bail!("Orrastra needs a graphics card with Vulkan 1.3. Install the newest driver for your graphics card");
        };
        let name = is
            .device_name_as_c_str()
            .unwrap_or(c"unknown card")
            .to_string_lossy()
            .into_owned();
        let wanted: &[_] = if shows { &[khr::swapchain::NAME.as_ptr()] } else { &[] };
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family)
            .queue_priorities(&[1.0])];
        let mut newer = vk::PhysicalDeviceVulkan13Features::default()
            .dynamic_rendering(true)
            .synchronization2(true);
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(wanted)
            .push_next(&mut newer);
        // SAFETY: `best` only picks cards with Vulkan 1.3, which always has these features, and with the extension.
        let device = unsafe { vulkan.instance.create_device(physical, &info, None) }
            .with_context(|| format!("{name} would not start"))?;
        // SAFETY: this queue was asked for just above.
        let queue = Mutex::new(unsafe { device.get_device_queue(family, 0) });
        Ok(Card {
            physical,
            device,
            queue,
            family,
            shows,
            most: is.limits.max_image_dimension2_d,
            name,
            vulkan,
        })
    }

    /// The card's own name, for example "NVIDIA GeForce RTX 4090".
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How many wrong uses of Vulkan its checker has seen (always 0 where the checker is not installed).
    pub fn mistakes(&self) -> u32 {
        self.vulkan.mistakes.load(Ordering::Relaxed)
    }

    /// Memory of one of the kinds in `need` that has all of `flags`.
    pub(crate) fn memory(
        &self,
        need: vk::MemoryRequirements,
        flags: vk::MemoryPropertyFlags,
    ) -> Result<vk::DeviceMemory> {
        // SAFETY: only reads what the card has.
        let has = unsafe {
            self.vulkan
                .instance
                .get_physical_device_memory_properties(self.physical)
        };
        let kind = has
            .memory_types_as_slice()
            .iter()
            .enumerate()
            .position(|(i, t)| need.memory_type_bits & (1 << i) != 0 && t.property_flags.contains(flags))
            .context("the graphics card has no memory of the kind needed")?;
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(need.size)
            .memory_type_index(kind as u32);
        // SAFETY: the kind is one the card listed.
        Ok(unsafe { self.device.allocate_memory(&info, None) }?)
    }

    /// Gives the card work; `done` is signaled when it is finished.
    ///
    /// # Safety
    /// Everything `work` names lives until `done` is signaled, and no other thread uses it or `done`.
    pub(crate) unsafe fn submit(&self, work: vk::SubmitInfo, done: vk::Fence) -> VkResult<()> {
        let queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the caller's promise, and the lock keeps other threads off the queue.
        unsafe { self.device.queue_submit(*queue, &[work], done) }
    }

    /// Hands a drawn image to its window.
    ///
    /// # Safety
    /// No other thread uses what `image` names.
    pub(crate) unsafe fn present(&self, to: &khr::swapchain::Device, image: &vk::PresentInfoKHR) -> VkResult<bool> {
        let queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the caller's promise, and the lock keeps other threads off the queue.
        unsafe { to.queue_present(*queue, image) }
    }

    /// Waits until the card has finished everything anyone gave it.
    pub(crate) fn wait_idle(&self) -> VkResult<()> {
        let _queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: this uses the queue too; the lock keeps other threads off it.
        unsafe { self.device.device_wait_idle() }
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        let _ = self.wait_idle();
        // SAFETY: whatever is made with the card borrows or shares it, so it is all gone by now.
        unsafe { self.device.destroy_device(None) };
    }
}

/// Vulkan itself, with its checker where that is on. Ends by itself, however far the opening of a card came.
pub(crate) struct Vulkan {
    pub(crate) entry: ash::Entry,
    pub(crate) instance: ash::Instance,
    messenger: Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    mistakes: Box<AtomicU32>,
}

impl Vulkan {
    fn start(display: Option<RawDisplayHandle>) -> Result<Vulkan> {
        // SAFETY: the loader is the system's own Vulkan library.
        let entry = unsafe { ash::Entry::load() }.context(NO_DRIVER)?;
        let mut extensions: Vec<*const c_char> = match display {
            Some(d) => ash_window::enumerate_required_extensions(d)?.to_vec(),
            None => vec![],
        };
        // Vulkan's own checker, in debug builds and tests, where it is installed. The automatic build insists on it.
        // SAFETY: only asks what is installed.
        let layers = unsafe { entry.enumerate_instance_layer_properties() }?;
        let installed = layers.iter().any(|l| l.layer_name_as_c_str() == Ok(VALIDATION));
        let checked = cfg!(debug_assertions) && installed;
        ensure!(
            checked || std::env::var_os("ORRASTRA_NEED_CHECKER").is_none(),
            "ORRASTRA_NEED_CHECKER is set, but Vulkan's checker is not installed or this is not a debug build"
        );
        let layers: &[_] = if checked { &[VALIDATION.as_ptr()] } else { &[] };
        if checked {
            extensions.push(ext::debug_utils::NAME.as_ptr());
        }

        let app = vk::ApplicationInfo::default()
            .application_name(c"Orrastra")
            .api_version(vk::API_VERSION_1_3);
        let info = vk::InstanceCreateInfo::default()
            .application_info(&app)
            .enabled_layer_names(layers)
            .enabled_extension_names(&extensions);
        // SAFETY: every name above is a constant that lives as long as the program.
        let instance = unsafe { entry.create_instance(&info, None) }.map_err(|e| {
            let why = if e == vk::Result::ERROR_INCOMPATIBLE_DRIVER {
                NO_DRIVER
            } else {
                "Vulkan would not start"
            };
            anyhow::Error::new(e).context(why)
        })?;

        let mut vulkan = Vulkan {
            entry,
            instance,
            messenger: None,
            mistakes: Box::default(),
        };
        if checked {
            let debug = ext::debug_utils::Instance::new(&vulkan.entry, &vulkan.instance);
            let info = vk::DebugUtilsMessengerCreateInfoEXT::default()
                .message_severity(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR)
                .message_type(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION)
                .pfn_user_callback(Some(on_mistake))
                .user_data(std::ptr::from_ref::<AtomicU32>(&vulkan.mistakes).cast_mut().cast());
            // SAFETY: `mistakes` is boxed, so it stays in place, and `Drop` destroys the messenger before it.
            let messenger = unsafe { debug.create_debug_utils_messenger(&info, None) }?;
            vulkan.messenger = Some((debug, messenger));
        }
        Ok(vulkan)
    }
}

impl Drop for Vulkan {
    fn drop(&mut self) {
        // SAFETY: the card's device is gone: it ends before this, or was never made.
        unsafe {
            if let Some((debug, m)) = &self.messenger {
                debug.destroy_debug_utils_messenger(*m, None);
            }
            self.instance.destroy_instance(None);
        }
    }
}

type Found = (vk::PhysicalDevice, u32, vk::PhysicalDeviceProperties);

/// The best card that can draw, and draw into windows when `shows`: a real one before a built-in one before a driver
/// on the processor.
fn best(instance: &ash::Instance, shows: bool) -> Result<Option<Found>> {
    let mut found = vec![];
    // SAFETY: only reads which cards there are and what they can do.
    unsafe {
        for card in instance.enumerate_physical_devices()? {
            let is = instance.get_physical_device_properties(card);
            let families = instance.get_physical_device_queue_family_properties(card);
            let Some(family) = families
                .iter()
                .position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS))
            else {
                continue;
            };
            let can = instance.enumerate_device_extension_properties(card)?;
            let windows = can
                .iter()
                .any(|e| e.extension_name_as_c_str() == Ok(khr::swapchain::NAME));
            if is.api_version < vk::API_VERSION_1_3 || (shows && !windows) {
                continue;
            }
            found.push((card, family as u32, is));
        }
    }
    Ok(found.into_iter().min_by_key(|(_, _, is)| match is.device_type {
        vk::PhysicalDeviceType::DISCRETE_GPU => 0,
        vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
        vk::PhysicalDeviceType::CPU => 3,
        _ => 2,
    }))
}

/// Vulkan's checker found a wrong use: say it and count it, so tests can fail on it.
unsafe extern "system" fn on_mistake(
    _: vk::DebugUtilsMessageSeverityFlagsEXT,
    _: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    count: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: `count` is the counter given in `Vulkan::start`, and Vulkan passes valid text.
    unsafe {
        (*count.cast::<AtomicU32>()).fetch_add(1, Ordering::Relaxed);
        if let Some(said) = (*data).message_as_c_str() {
            eprintln!("Vulkan: {}", said.to_string_lossy());
        }
    }
    vk::FALSE
}
