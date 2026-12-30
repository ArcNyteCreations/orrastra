// SPDX-License-Identifier: GPL-3.0-or-later
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Context, Result, bail};
use ash::{ext, khr, vk};
use raw_window_handle::RawDisplayHandle;

const VALIDATION: &CStr = c"VK_LAYER_KHRONOS_validation";

/// The graphics card in use: one Vulkan 1.3 device with one queue that draws.
pub struct Card {
    // dropped by hand, in `Drop`, in the order Vulkan wants
    pub(crate) entry: ash::Entry,
    pub(crate) instance: ash::Instance,
    pub(crate) physical: vk::PhysicalDevice,
    pub(crate) device: ash::Device,
    pub(crate) queue: vk::Queue,
    pub(crate) family: u32,
    pub(crate) shows: bool, // opened for a window system
    messenger: Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    mistakes: Box<AtomicU32>,
    name: String,
    software: bool,
}

impl Card {
    /// Opens the best card. `display` is the window system a [`crate::Screen`] will be made on; `None` when only
    /// pictures are drawn.
    pub fn open(display: Option<RawDisplayHandle>) -> Result<Card> {
        // SAFETY: the loader is the system's own Vulkan library.
        let entry =
            unsafe { ash::Entry::load() }.context("no Vulkan on this PC: install the graphics card's driver")?;
        let mistakes = Box::new(AtomicU32::new(0));

        let mut extensions: Vec<*const c_char> = match display {
            Some(d) => ash_window::enumerate_required_extensions(d)?.to_vec(),
            None => vec![],
        };
        // Vulkan's own checker, in debug builds and tests, where it is installed
        // SAFETY: only asks what is installed.
        let layers = unsafe { entry.enumerate_instance_layer_properties() }?;
        let checked = cfg!(debug_assertions) && layers.iter().any(|l| l.layer_name_as_c_str() == Ok(VALIDATION));
        let layers: Vec<*const c_char> = if checked { vec![VALIDATION.as_ptr()] } else { vec![] };
        if checked {
            extensions.push(ext::debug_utils::NAME.as_ptr());
        }

        let app = vk::ApplicationInfo::default()
            .application_name(c"Orrastra")
            .api_version(vk::API_VERSION_1_3);
        let info = vk::InstanceCreateInfo::default()
            .application_info(&app)
            .enabled_layer_names(&layers)
            .enabled_extension_names(&extensions);
        // SAFETY: every name above is a constant that lives as long as the program.
        let instance = unsafe { entry.create_instance(&info, None) }.context("Vulkan would not start")?;

        let messenger = checked.then(|| {
            let debug = ext::debug_utils::Instance::new(&entry, &instance);
            let info = vk::DebugUtilsMessengerCreateInfoEXT::default()
                .message_severity(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR)
                .message_type(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION)
                .pfn_user_callback(Some(on_mistake))
                .user_data(std::ptr::from_ref::<AtomicU32>(&mistakes).cast_mut().cast());
            // SAFETY: `mistakes` is boxed and outlives the messenger, which `Drop` destroys first.
            let made = unsafe { debug.create_debug_utils_messenger(&info, None) };
            made.map(|m| (debug, m))
        });
        let messenger = messenger.transpose()?;

        let Some((physical, family, name, software)) = best(&instance)? else {
            bail!("no graphics card with Vulkan 1.3: update the graphics card's driver");
        };
        let mut wanted = vec![];
        if display.is_some() {
            wanted.push(khr::swapchain::NAME.as_ptr());
        }
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family)
            .queue_priorities(&[1.0])];
        let mut newer = vk::PhysicalDeviceVulkan13Features::default()
            .dynamic_rendering(true)
            .synchronization2(true);
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&wanted)
            .push_next(&mut newer);
        // SAFETY: `best` only picks cards with Vulkan 1.3, which always has these features.
        let device = unsafe { instance.create_device(physical, &info, None) }
            .with_context(|| format!("{name} would not start"))?;
        // SAFETY: this queue was asked for just above.
        let queue = unsafe { device.get_device_queue(family, 0) };
        Ok(Card {
            entry,
            instance,
            physical,
            device,
            queue,
            family,
            shows: display.is_some(),
            messenger,
            mistakes,
            name,
            software,
        })
    }

    /// The card's own name, for example "NVIDIA GeForce RTX 4090".
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether this is a driver that draws on the processor, as the tests use, and not a real card.
    pub fn is_software(&self) -> bool {
        self.software
    }

    /// How many wrong uses of Vulkan its checker has seen (always 0 where the checker is not installed).
    pub fn mistakes(&self) -> u32 {
        self.mistakes.load(Ordering::Relaxed)
    }

    /// Memory of one of the kinds in `kinds` that has all of `flags`.
    pub(crate) fn memory(
        &self,
        need: vk::MemoryRequirements,
        flags: vk::MemoryPropertyFlags,
    ) -> Result<vk::DeviceMemory> {
        // SAFETY: only reads what the card has.
        let has = unsafe { self.instance.get_physical_device_memory_properties(self.physical) };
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
}

impl Drop for Card {
    fn drop(&mut self) {
        // SAFETY: everything made with the card borrows it, so it is all gone by now.
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_device(None);
            if let Some((debug, m)) = &self.messenger {
                debug.destroy_debug_utils_messenger(*m, None);
            }
            self.instance.destroy_instance(None);
        }
    }
}

/// The best card that can draw: a real one before a built-in one before a driver on the processor.
#[allow(clippy::type_complexity)]
fn best(instance: &ash::Instance) -> Result<Option<(vk::PhysicalDevice, u32, String, bool)>> {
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
            if is.api_version < vk::API_VERSION_1_3 {
                continue;
            }
            let rank = match is.device_type {
                vk::PhysicalDeviceType::DISCRETE_GPU => 0,
                vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
                vk::PhysicalDeviceType::CPU => 3,
                _ => 2,
            };
            let name = is
                .device_name_as_c_str()
                .unwrap_or(c"unknown card")
                .to_string_lossy()
                .into_owned();
            found.push((rank, (card, family as u32, name, rank == 3)));
        }
    }
    Ok(found.into_iter().min_by_key(|(rank, _)| *rank).map(|(_, card)| card))
}

/// Vulkan's checker found a wrong use: say it and count it, so tests can fail on it.
unsafe extern "system" fn on_mistake(
    _: vk::DebugUtilsMessageSeverityFlagsEXT,
    _: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    count: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: `count` is the card's own counter (see `Card::open`), and Vulkan passes valid text.
    unsafe {
        (*count.cast::<AtomicU32>()).fetch_add(1, Ordering::Relaxed);
        if let Some(said) = (*data).message_as_c_str() {
            eprintln!("Vulkan: {}", said.to_string_lossy());
        }
    }
    vk::FALSE
}
