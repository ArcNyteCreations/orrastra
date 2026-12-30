// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::{BTreeSet, VecDeque};
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::{Context, Result, bail, ensure};
use ash::prelude::VkResult;
use ash::{ext, khr, vk};
use gpu_allocator::MemoryLocation;
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc};
use raw_window_handle::RawDisplayHandle;

use crate::table::Table;

const VALIDATION: &CStr = c"VK_LAYER_KHRONOS_validation";
const NO_DRIVER: &str = "Orrastra found no Vulkan graphics driver. Install the newest driver for your graphics card, from \
                         the website of its maker (NVIDIA, AMD or Intel), then start Orrastra again";

/// The graphics card in use: one Vulkan 1.3 device with one queue that draws. Any thread may use it.
///
/// What is made with it ([`crate::Buffer`], [`crate::Image`], programs) may be dropped at any time: it is destroyed once
/// every [`crate::Work`] that was begun before that is done.
pub struct Card {
    pub(crate) physical: vk::PhysicalDevice,
    pub(crate) device: ash::Device,
    /// Vulkan lets one thread at a time use a queue, so it is only reached through the methods below.
    queue: Mutex<Queue>,
    pub(crate) family: u32,
    pub(crate) shows: bool,       // opened for a window system
    pub(crate) lets_go: bool,     // says when a window has let go of an image (VK_EXT_swapchain_maintenance1)
    pub(crate) most: u32,         // the longest side an image may have
    pub(crate) tick: Option<f32>, // nanoseconds in one step of the card's clock, where it has one
    memory: Mutex<Option<Allocator>>,
    pub(crate) table: Table,
    life: Mutex<Life>,
    name: String,
    pub(crate) vulkan: Vulkan, // last, so it ends after the device
}

struct Queue {
    queue: vk::Queue,
    fresh: Vec<(vk::Image, vk::ImageAspectFlags)>, // made, and not yet brought into the one layout all of ours are in
}

/// Which work is on its way, and what waits for it to be destroyed.
#[derive(Default)]
struct Life {
    next: u64,
    open: BTreeSet<u64>,
    gone: VecDeque<(u64, Gone)>, // may go when all work numbered lower is done
}

/// Something dropped that the card may still be using.
pub(crate) enum Gone {
    Buffer(vk::Buffer, Allocation),
    Image(vk::Image, vk::ImageView, Option<Allocation>, Option<u32>),
    Pipeline(vk::Pipeline),
}

impl Card {
    /// Opens the best card. `display` is the window system a [`crate::Screen`] will be made on; `None` when only
    /// pictures are drawn.
    pub fn open(display: Option<RawDisplayHandle>) -> Result<Card> {
        let vulkan = Vulkan::start(display)?;
        let shows = display.is_some();
        let Some(Found {
            physical,
            family,
            is,
            lets_go,
            ticks,
        }) = best(&vulkan.instance, shows)?
        else {
            bail!("Orrastra needs a graphics card with Vulkan 1.3. Install the newest driver for your graphics card");
        };
        let name = is
            .device_name_as_c_str()
            .unwrap_or(c"unknown card")
            .to_string_lossy()
            .into_owned();
        let lets_go = lets_go && vulkan.lets_go;
        let mut extensions = vec![];
        if shows {
            extensions.push(khr::swapchain::NAME.as_ptr());
        }
        if lets_go {
            extensions.push(ext::swapchain_maintenance1::NAME.as_ptr());
        }
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family)
            .queue_priorities(&[1.0])];
        let (plain, mut v11, mut v12, mut v13) = wanted();
        let mut features = vk::PhysicalDeviceFeatures2::default()
            .features(plain)
            .push_next(&mut v11)
            .push_next(&mut v12)
            .push_next(&mut v13);
        let mut swaps = vk::PhysicalDeviceSwapchainMaintenance1FeaturesEXT::default().swapchain_maintenance1(true);
        if lets_go {
            features = features.push_next(&mut swaps);
        }
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&extensions)
            .push_next(&mut features);
        // SAFETY: `best` only picks cards that have these features and extensions.
        let device = unsafe { vulkan.instance.create_device(physical, &info, None) }
            .with_context(|| format!("{name} would not start"))?;
        let made = (|| {
            let memory = Allocator::new(&AllocatorCreateDesc {
                instance: vulkan.instance.clone(),
                device: device.clone(),
                physical_device: physical,
                debug_settings: Default::default(),
                buffer_device_address: true,
                allocation_sizes: Default::default(),
            })?;
            anyhow::Ok((memory, Table::new(&device)?))
        })();
        let (memory, table) = made.inspect_err(|_| {
            // SAFETY: nothing made with it is left.
            unsafe { device.destroy_device(None) }
        })?;
        // SAFETY: this queue was asked for just above.
        let queue = unsafe { device.get_device_queue(family, 0) };
        Ok(Card {
            physical,
            device,
            queue: Mutex::new(Queue { queue, fresh: vec![] }),
            family,
            shows,
            lets_go,
            most: is.limits.max_image_dimension2_d,
            tick: ticks.then_some(is.limits.timestamp_period),
            memory: Mutex::new(Some(memory)),
            table,
            life: Mutex::default(),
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

    pub(crate) fn allocate(
        &self,
        name: &str,
        requirements: vk::MemoryRequirements,
        location: MemoryLocation,
        linear: bool,
    ) -> Result<Allocation> {
        let mut memory = lock(&self.memory);
        let memory = memory.as_mut().context("the card is closing")?;
        Ok(memory.allocate(&AllocationCreateDesc {
            name,
            requirements,
            location,
            linear,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        })?)
    }

    /// Bytes of memory the card holds for us now.
    pub fn memory_used(&self) -> u64 {
        let memory = lock(&self.memory);
        memory.as_ref().map_or(0, |m| m.generate_report().total_allocated_bytes)
    }

    /// An image that was just made, to be brought into its layout before the next work starts.
    pub(crate) fn fresh(&self, image: vk::Image, aspect: vk::ImageAspectFlags) {
        lock(&self.queue).fresh.push((image, aspect));
    }

    /// Gives the card work; `done` is signaled when it is finished. `first` is an empty command buffer that runs before
    /// it and readies new images.
    ///
    /// # Safety
    /// Everything `commands` names lives until `done` is signaled, and no other thread uses it, `first`, `wait`,
    /// `signal` or `done`.
    pub(crate) unsafe fn submit(
        &self,
        first: vk::CommandBuffer,
        commands: vk::CommandBuffer,
        wait: &[vk::Semaphore],
        signal: &[vk::Semaphore],
        done: vk::Fence,
    ) -> VkResult<()> {
        let mut queue = lock(&self.queue);
        let ready: Vec<_> = queue
            .fresh
            .iter()
            .map(|(image, aspect)| {
                turn(*image, vk::ImageLayout::UNDEFINED, vk::ImageLayout::GENERAL).subresource_range(whole(*aspect))
            })
            .collect();
        // SAFETY: the caller's promise, and the lock keeps other threads off the queue. An image can't be used by work
        // handed over before it was made, so readying it here is early enough.
        unsafe {
            let once = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            self.device.begin_command_buffer(first, &once)?;
            if !ready.is_empty() {
                let all = vk::DependencyInfo::default().image_memory_barriers(&ready);
                self.device.cmd_pipeline_barrier2(first, &all);
            }
            self.device.end_command_buffer(first)?;
            let both = [first, commands];
            let stages = vec![vk::PipelineStageFlags::ALL_COMMANDS; wait.len()];
            let work = vk::SubmitInfo::default()
                .wait_semaphores(wait)
                .wait_dst_stage_mask(&stages)
                .command_buffers(&both)
                .signal_semaphores(signal);
            self.device.queue_submit(queue.queue, &[work], done)?;
        }
        queue.fresh.clear();
        Ok(())
    }

    /// Hands a drawn image to its window.
    ///
    /// # Safety
    /// No other thread uses what `image` names.
    pub(crate) unsafe fn present(&self, to: &khr::swapchain::Device, image: &vk::PresentInfoKHR) -> VkResult<bool> {
        let queue = lock(&self.queue);
        // SAFETY: the caller's promise, and the lock keeps other threads off the queue.
        unsafe { to.queue_present(queue.queue, image) }
    }

    /// Waits until the card has finished everything anyone gave it.
    pub(crate) fn wait_idle(&self) -> VkResult<()> {
        let _queue = lock(&self.queue);
        // SAFETY: this uses the queue too; the lock keeps other threads off it.
        unsafe { self.device.device_wait_idle() }
    }

    /// A number for work that starts now. Whatever is dropped from here on stays until [`Card::over`].
    pub(crate) fn begin(&self) -> u64 {
        let mut life = lock(&self.life);
        life.next += 1;
        let number = life.next;
        life.open.insert(number);
        number
    }

    /// True when the card is done with the work of this number.
    pub(crate) fn is_over(&self, number: u64) -> bool {
        !lock(&self.life).open.contains(&number)
    }

    /// The card is done with this work, or never got it.
    pub(crate) fn over(&self, number: u64) {
        let mut life = lock(&self.life);
        life.open.remove(&number);
        self.clear(life);
    }

    /// Destroys this as soon as no work can be using it.
    pub(crate) fn drop_later(&self, what: Gone) {
        let mut life = lock(&self.life);
        let next = life.next + 1;
        life.gone.push_back((next, what));
        self.clear(life);
    }

    fn clear(&self, mut life: MutexGuard<Life>) {
        let oldest = life.open.first().copied().unwrap_or(u64::MAX);
        let free = life.gone.iter().take_while(|(before, _)| *before <= oldest).count();
        let gone: Vec<_> = life.gone.drain(..free).collect();
        drop(life);
        for (_, what) in gone {
            self.destroy(what);
        }
    }

    fn destroy(&self, what: Gone) {
        let mut memory = lock(&self.memory);
        // SAFETY: nobody else has these handles any more, and all work that could use them is done.
        let freed = unsafe {
            match what {
                Gone::Buffer(buffer, held) => {
                    self.device.destroy_buffer(buffer, None);
                    Some(held)
                }
                Gone::Image(image, view, held, place) => {
                    lock(&self.queue).fresh.retain(|(i, _)| *i != image);
                    self.device.destroy_image_view(view, None);
                    self.device.destroy_image(image, None);
                    if let Some(place) = place {
                        self.table.give_back(place);
                    }
                    held
                }
                Gone::Pipeline(pipeline) => {
                    self.device.destroy_pipeline(pipeline, None);
                    None
                }
            }
        };
        if let (Some(held), Some(memory)) = (freed, memory.as_mut()) {
            let _ = memory.free(held); // fails only for memory that isn't this allocator's
        }
    }
}

/// A thread that panicked while it held a lock doesn't take the others with it.
pub(crate) fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Moves an image from one layout to another, waiting for everything before it.
pub(crate) fn turn(image: vk::Image, from: vk::ImageLayout, to: vk::ImageLayout) -> vk::ImageMemoryBarrier2<'static> {
    vk::ImageMemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE)
        .old_layout(from)
        .new_layout(to)
        .image(image)
        .subresource_range(whole(vk::ImageAspectFlags::COLOR))
}

pub(crate) fn whole(aspect: vk::ImageAspectFlags) -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(aspect)
        .level_count(1)
        .layer_count(1)
}

impl Drop for Card {
    fn drop(&mut self) {
        let _ = self.wait_idle();
        let gone = std::mem::take(&mut lock(&self.life).gone);
        for (_, what) in gone {
            self.destroy(what);
        }
        *lock(&self.memory) = None; // gives its memory back while the device is there
        // SAFETY: whatever is made with the card shares it, so it is all gone by now, and the card is done.
        unsafe {
            self.table.destroy(&self.device);
            self.device.destroy_device(None);
        }
    }
}

/// Vulkan itself, with its checker where that is on. Ends by itself, however far the opening of a card came.
pub(crate) struct Vulkan {
    pub(crate) entry: ash::Entry,
    pub(crate) instance: ash::Instance,
    lets_go: bool, // the half of VK_EXT_swapchain_maintenance1 that is Vulkan's, not the card's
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
        // SAFETY: only asks what is installed.
        let has = unsafe { entry.enumerate_instance_extension_properties(None) }?;
        let both = [ext::surface_maintenance1::NAME, khr::get_surface_capabilities2::NAME];
        let lets_go = display.is_some()
            && both
                .iter()
                .all(|n| has.iter().any(|e| e.extension_name_as_c_str() == Ok(*n)));
        if lets_go {
            extensions.extend(both.map(CStr::as_ptr));
        }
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
            lets_go,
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

struct Found {
    physical: vk::PhysicalDevice,
    family: u32,
    is: vk::PhysicalDeviceProperties,
    lets_go: bool,
    ticks: bool,
}

type Features = (
    vk::PhysicalDeviceFeatures,
    vk::PhysicalDeviceVulkan11Features<'static>,
    vk::PhysicalDeviceVulkan12Features<'static>,
    vk::PhysicalDeviceVulkan13Features<'static>,
);

/// What the card has to be able to do. Every desktop card with a Vulkan 1.3 driver of the last years can. [`able`] checks
/// the same list.
fn wanted() -> Features {
    let plain = vk::PhysicalDeviceFeatures::default()
        .shader_storage_image_read_without_format(true)
        .shader_storage_image_write_without_format(true)
        .shader_int64(true);
    let v11 = vk::PhysicalDeviceVulkan11Features::default().shader_draw_parameters(true);
    let v12 = vk::PhysicalDeviceVulkan12Features::default()
        .buffer_device_address(true)
        .scalar_block_layout(true)
        .host_query_reset(true)
        .runtime_descriptor_array(true)
        .descriptor_binding_partially_bound(true)
        .descriptor_binding_update_unused_while_pending(true)
        .descriptor_binding_sampled_image_update_after_bind(true)
        .descriptor_binding_storage_image_update_after_bind(true)
        .shader_sampled_image_array_non_uniform_indexing(true);
    let v13 = vk::PhysicalDeviceVulkan13Features::default()
        .dynamic_rendering(true)
        .synchronization2(true);
    (plain, v11, v12, v13)
}

fn able(instance: &ash::Instance, card: vk::PhysicalDevice) -> bool {
    let mut v11 = vk::PhysicalDeviceVulkan11Features::default();
    let mut v12 = vk::PhysicalDeviceVulkan12Features::default();
    let mut v13 = vk::PhysicalDeviceVulkan13Features::default();
    let mut has = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut v11)
        .push_next(&mut v12)
        .push_next(&mut v13);
    // SAFETY: only asks what the card can do; cards older than 1.3 were left out before.
    unsafe { instance.get_physical_device_features2(card, &mut has) };
    let plain = has.features;
    [
        plain.shader_storage_image_read_without_format,
        plain.shader_storage_image_write_without_format,
        plain.shader_int64,
        v11.shader_draw_parameters,
        v12.buffer_device_address,
        v12.scalar_block_layout,
        v12.host_query_reset,
        v12.runtime_descriptor_array,
        v12.descriptor_binding_partially_bound,
        v12.descriptor_binding_update_unused_while_pending,
        v12.descriptor_binding_sampled_image_update_after_bind,
        v12.descriptor_binding_storage_image_update_after_bind,
        v12.shader_sampled_image_array_non_uniform_indexing,
        v13.dynamic_rendering,
        v13.synchronization2,
    ]
    .iter()
    .all(|f| *f == vk::TRUE)
}

/// The best card that can draw, and draw into windows when `shows`: a real one before a built-in one before a driver
/// on the processor.
fn best(instance: &ash::Instance, shows: bool) -> Result<Option<Found>> {
    let mut found = vec![];
    // SAFETY: only reads which cards there are and what they can do.
    unsafe {
        for card in instance.enumerate_physical_devices()? {
            let is = instance.get_physical_device_properties(card);
            let families = instance.get_physical_device_queue_family_properties(card);
            let both = vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE; // Vulkan promises one that has both
            let Some(family) = families.iter().position(|f| f.queue_flags.contains(both)) else {
                continue;
            };
            let can = instance.enumerate_device_extension_properties(card)?;
            let has = |name| can.iter().any(|e| e.extension_name_as_c_str() == Ok(name));
            if is.api_version < vk::API_VERSION_1_3 || (shows && !has(khr::swapchain::NAME)) || !able(instance, card) {
                continue;
            }
            found.push(Found {
                physical: card,
                family: family as u32,
                is,
                lets_go: shows && has(ext::swapchain_maintenance1::NAME),
                ticks: families[family].timestamp_valid_bits > 0,
            });
        }
    }
    Ok(found.into_iter().min_by_key(|f| match f.is.device_type {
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
