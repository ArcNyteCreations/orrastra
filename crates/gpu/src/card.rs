// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use ash::prelude::VkResult;
use ash::{ext, khr, vk};
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc};
use gpu_allocator::{AllocationSizes, MemoryLocation};
use raw_window_handle::RawDisplayHandle;

use crate::awake::Awake;
use crate::kept::Kept;
use crate::program::Reused;
use crate::table::{PLACES, Table};

const VALIDATION: &CStr = c"VK_LAYER_KHRONOS_validation";
/// The longest one work may take. Windows ends one after 2 seconds itself; a driver on a
/// busy processor has needed more than 20 for a big picture, and was not stuck.
const STUCK: Duration = Duration::from_secs(60);
/// The same for a driver that draws on the processor. It makes the machine code of a program only when that first runs, and on a slow
/// machine that alone took over a minute.
const STUCK_WITHOUT_CARD: Duration = Duration::from_secs(300);
/// Small things share blocks of the card's memory, the first ones so many bytes long and the last ones so many. One that is half empty stays
/// whole, and with the 256 MB that are usual a view took twice what was in it.
const BLOCKS: [u64; 2] = [8 << 20, 32 << 20];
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
    pub(crate) shows: bool,                                       // opened for a window system
    pub(crate) lets_go: bool, // says when a window has let go of an image (VK_EXT_swapchain_maintenance1)
    pub(crate) tells: bool,   // says when a picture is on the screen (VK_KHR_present_wait)
    pub(crate) most: u32,     // the longest side an image may have
    pub(crate) groups: [u32; 3], // the most groups of one compute step
    pub(crate) tick: Option<f32>, // nanoseconds in one step of the card's clock, where it has one
    pub(crate) rays: Option<khr::acceleration_structure::Device>, // where it has ray hardware
    pub(crate) rays_even: u64, // what the room beside a tree that is being built is lined up to
    says_room: bool,          // its driver tells how much memory is free
    memory: Mutex<Option<Allocator>>,
    pub(crate) table: Table,
    pub(crate) kept: Kept,
    pub(crate) reused: Reused,
    fresh: Mutex<Vec<Fresh>>, // beside the queue, so images come and go while someone else holds that
    life: Mutex<Life>,
    done: vk::Semaphore, // counts the works the card has finished
    name: String,
    driver: String,
    all: Vec<String>,                        // what else there is to choose from
    lost: AtomicBool, // the driver was reset, or the card is gone: nothing works any more, for good
    pub(crate) stuck: Duration, // the longest one work or one call may take
    moved: Mutex<(u64, Awake)>, // how many works were done when it last finished one, and when that was
    asking: Mutex<HashMap<ThreadId, Awake>>, // who waits for the driver to answer, and since when
    #[cfg(test)]
    pub(crate) calls: Arc<Calls>,
    pub(crate) vulkan: Vulkan, // last, so it ends after the device
}

/// What Vulkan's checker has seen, on a card and on every one that took its place. Stays when they are gone.
#[derive(Clone, Default)]
pub struct Checker(Arc<AtomicU32>);

impl Checker {
    /// How many wrong uses of Vulkan (always 0 where the checker is not installed).
    pub fn mistakes(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Counts what is asked of a card, so a test can lose it at any one of these.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Calls {
    pub(crate) count: AtomicU32,
    pub(crate) last: AtomicU32, // the card is lost at this one; 0 is never
}

struct Queue {
    queue: vk::Queue,
    sent: u64, // how many works were handed over
}

/// An image that was made, and not yet brought into the one layout all of ours are in.
struct Fresh {
    image: vk::Image,
    aspect: vk::ImageAspectFlags,
    last: u64, // once dropped, the last work that may name it: later ones leave it alone, as it may be gone by their time
}

/// Which work is on its way, and what waits for it to be destroyed.
#[derive(Default)]
struct Life {
    next: u64,
    open: BTreeMap<u64, Option<u64>>, // begun, and as the how-manieth it was handed over
    gone: VecDeque<(u64, Gone)>,      // may go when all work numbered lower is done
}

/// Something dropped that the card may still be using.
pub(crate) enum Gone {
    Buffer(vk::Buffer, Allocation),
    Image(vk::Image, vk::ImageView, Option<Allocation>, Option<u32>),
    Pipeline(vk::Pipeline),
    Turn(vk::CommandPool, vk::QueryPool),
    Tree(vk::AccelerationStructureKHR),
}

impl Card {
    /// Opens the best card. `display` is the window system a [`crate::Screen`] will be made on; `None` when only
    /// pictures are drawn.
    pub fn open(display: Option<RawDisplayHandle>) -> Result<Card> {
        Card::open_named(display, "")
    }

    /// The same, but the card of this name when there is one that can do the work.
    pub fn open_named(display: Option<RawDisplayHandle>, name: &str) -> Result<Card> {
        Card::open_after(display, Checker::default(), name)
    }

    /// The same, but the card of this name when there is one that can do the work, and with a checker that goes on counting.
    pub(crate) fn open_after(display: Option<RawDisplayHandle>, checker: Checker, name: &str) -> Result<Card> {
        let vulkan = Vulkan::start(display, checker)?;
        let shows = display.is_some();
        let (found, all) = best(&vulkan.instance, shows, name)?;
        let Some(Found {
            physical,
            family,
            is,
            lets_go,
            tells,
            ticks,
            asks,
            says_room,
        }) = found
        else {
            bail!("Orrastra needs a graphics card with Vulkan 1.3. Install the newest driver for your graphics card");
        };
        let name = name_of(&is);
        let stuck = match is.device_type {
            vk::PhysicalDeviceType::CPU => STUCK_WITHOUT_CARD,
            _ => STUCK,
        };
        let driver = driver_of(&vulkan.instance, physical);
        let lets_go = lets_go && vulkan.lets_go;
        let mut extensions = vec![];
        if shows {
            extensions.push(khr::swapchain::NAME.as_ptr());
        }
        if lets_go {
            extensions.push(ext::swapchain_maintenance1::NAME.as_ptr());
        }
        let tells = tells && !vulkan.plain;
        if tells {
            extensions.extend([khr::present_id::NAME, khr::present_wait::NAME].map(CStr::as_ptr));
        }
        if asks {
            extensions.extend(ASKS.map(CStr::as_ptr));
        }
        if says_room {
            extensions.push(ext::memory_budget::NAME.as_ptr());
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
        let mut numbers = vk::PhysicalDevicePresentIdFeaturesKHR::default().present_id(true);
        let mut waits = vk::PhysicalDevicePresentWaitFeaturesKHR::default().present_wait(true);
        if tells {
            features = features.push_next(&mut numbers).push_next(&mut waits);
        }
        let mut trees = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default().acceleration_structure(true);
        let mut queries = vk::PhysicalDeviceRayQueryFeaturesKHR::default().ray_query(true);
        if asks {
            features = features.push_next(&mut trees).push_next(&mut queries);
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
                allocation_sizes: AllocationSizes::new(BLOCKS[0], BLOCKS[0])
                    .with_max_device_memblock_size(BLOCKS[1])
                    .with_max_host_memblock_size(BLOCKS[1]),
            })?;
            let table = Table::new(&device)?;
            let mut counts = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
            let info = vk::SemaphoreCreateInfo::default().push_next(&mut counts);
            // SAFETY: plain use of the device.
            let done = unsafe { device.create_semaphore(&info, None) }.inspect_err(|_| {
                // SAFETY: nothing uses it yet.
                unsafe { table.destroy(&device) }
            })?;
            anyhow::Ok((memory, table, done))
        })();
        let (memory, table, done) = made.inspect_err(|_| {
            // SAFETY: nothing made with it is left.
            unsafe { device.destroy_device(None) }
        })?;
        let mut trees = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default();
        if asks {
            let mut all = vk::PhysicalDeviceProperties2::default().push_next(&mut trees);
            // SAFETY: only reads what the card can do, and it has that extension.
            unsafe { vulkan.instance.get_physical_device_properties2(physical, &mut all) };
        }
        let rays_even = u64::from(trees.min_acceleration_structure_scratch_offset_alignment.max(1));
        let rays = asks.then(|| khr::acceleration_structure::Device::new(&vulkan.instance, &device));
        // SAFETY: this queue was asked for just above.
        let queue = unsafe { device.get_device_queue(family, 0) };
        Ok(Card {
            physical,
            device,
            queue: Mutex::new(Queue { queue, sent: 0 }),
            family,
            shows,
            lets_go,
            tells,
            most: is.limits.max_image_dimension2_d,
            groups: is.limits.max_compute_work_group_count,
            tick: ticks.then_some(is.limits.timestamp_period),
            rays,
            rays_even,
            says_room,
            memory: Mutex::new(Some(memory)),
            table,
            kept: Kept::default(),
            reused: Reused::default(),
            fresh: Mutex::default(),
            life: Mutex::default(),
            done,
            name,
            driver,
            all,
            lost: AtomicBool::new(false),
            stuck,
            moved: Mutex::new((0, Awake::now())),
            asking: Mutex::default(),
            #[cfg(test)]
            calls: Arc::default(),
            vulkan,
        })
    }

    /// The card's own name, for example "NVIDIA GeForce RTX 4090".
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its driver and which version, for error reports.
    pub fn driver(&self) -> &str {
        &self.driver
    }

    /// The number Windows knows it by until the PC is started again, to find it among Windows' own counters.
    pub fn number(&self) -> Option<[u8; 8]> {
        let mut ids = vk::PhysicalDeviceIDProperties::default();
        let mut all = vk::PhysicalDeviceProperties2::default().push_next(&mut ids);
        // SAFETY: only reads what the card is called, which every Vulkan 1.1 has.
        unsafe {
            self.vulkan
                .instance
                .get_physical_device_properties2(self.physical, &mut all)
        };
        (ids.device_luid_valid == vk::TRUE).then_some(ids.device_luid)
    }

    /// Whether it has hardware for rays: [`crate::PlacedTree`] and ray queries in programs.
    pub fn asks_rays(&self) -> bool {
        self.rays.is_some()
    }

    /// The names of all cards in this PC that Orrastra can work with, the best first.
    pub fn all(&self) -> &[String] {
        &self.all
    }

    /// How many wrong uses of Vulkan its checker has seen (always 0 where the checker is not installed).
    pub fn mistakes(&self) -> u32 {
        self.checker().mistakes()
    }

    /// To ask for mistakes when this card is gone: letting go of it can be one too.
    pub fn checker(&self) -> Checker {
        self.vulkan.checker.clone()
    }

    /// How many works it was given and how many of them it finished, for whoever watches that none takes too long. `None` when the
    /// driver keeps someone else waiting right now, or the card is lost.
    pub fn works(&self) -> Option<[u64; 2]> {
        let sent = self.queue.try_lock().ok()?.sent;
        // SAFETY: only reads our own semaphore.
        let done = self.ask(|d| unsafe { d.get_semaphore_counter_value(self.done) }).ok()?;
        Some([sent, done])
    }

    /// Nothing can be made or done with it any more.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// From here on the card answers as if its driver had been reset. For trying out what happens then.
    pub fn lose(&self) {
        self.lost.store(true, Ordering::Release);
    }

    /// Asks something of the card that fails once it is lost. After the first such answer it is not asked again: drivers
    /// differ in what they say then, and some wait.
    pub(crate) fn ask<T>(&self, what: impl FnOnce(&ash::Device) -> VkResult<T>) -> VkResult<T> {
        #[cfg(test)]
        if self.calls.count.fetch_add(1, Ordering::Relaxed) + 1 == self.calls.last.load(Ordering::Relaxed) {
            self.lose();
        }
        if self.lost.load(Ordering::Acquire) {
            return Err(vk::Result::ERROR_DEVICE_LOST);
        }
        let me = std::thread::current().id();
        lock(&self.asking).insert(me, Awake::now());
        let got = what(&self.device);
        lock(&self.asking).remove(&me);
        if matches!(got, Err(vk::Result::ERROR_DEVICE_LOST)) {
            self.lose();
        }
        got
    }

    /// How long the driver has not answered by now, to the thread that has waited longest.
    pub(crate) fn silent(&self) -> Duration {
        let asking = lock(&self.asking);
        asking.values().map(Awake::elapsed).max().unwrap_or_default()
    }

    /// Fails when the card is lost, also one that has nothing to do: that one gets an empty work, and is asked whether it came
    /// through. Never waits long.
    pub(crate) fn look(&self) -> VkResult<()> {
        let sent = {
            let mut queue = lock(&self.queue);
            // SAFETY: only reads our own semaphore.
            let done = self.ask(|d| unsafe { d.get_semaphore_counter_value(self.done) })?;
            if done < queue.sent {
                return self.moves();
            }
            *lock(&self.moved) = (done, Awake::now());
            let count = [vk::SemaphoreSubmitInfo::default()
                .semaphore(self.done)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .value(queue.sent + 1)];
            let work = [vk::SubmitInfo2::default().signal_semaphore_infos(&count)];
            // SAFETY: it does nothing but count, and the lock keeps other threads off the queue.
            self.ask(|d| unsafe { d.queue_submit2(queue.queue, &work, vk::Fence::null()) })?;
            queue.sent += 1;
            queue.sent
        };
        self.reach(sent, Duration::from_millis(100)).map(drop) // what is not there yet is seen the next time
    }

    /// The card has work. When it has finished none of it for `stuck`, it is lost, whatever its driver says.
    fn moves(&self) -> VkResult<()> {
        // SAFETY: only reads our own semaphore.
        let done = self.ask(|d| unsafe { d.get_semaphore_counter_value(self.done) })?;
        let mut moved = lock(&self.moved);
        if moved.0 != done {
            *moved = (done, Awake::now());
        } else if moved.1.elapsed() > self.stuck {
            self.lose();
            return Err(vk::Result::ERROR_DEVICE_LOST);
        }
        Ok(())
    }

    /// Waits until so many works are done, for `patience` at most. A second at a time: another thread may find out meanwhile that
    /// the card is lost, and a driver may never say so.
    fn reach(&self, sent: u64, patience: Duration) -> VkResult<bool> {
        const PIECE: Duration = Duration::from_secs(1);
        let end = Instant::now().checked_add(patience);
        loop {
            let left = end.map_or(PIECE, |e| e.saturating_duration_since(Instant::now()).min(PIECE));
            let (done, values) = ([self.done], [sent]);
            let info = vk::SemaphoreWaitInfo::default().semaphores(&done).values(&values);
            // SAFETY: our own semaphore, which lives as long as the card.
            match self.ask(|d| unsafe { d.wait_semaphores(&info, left.as_nanos() as u64) }) {
                Err(vk::Result::TIMEOUT) => self.moves()?,
                did => return did.map(|()| true),
            }
            if end.is_some_and(|e| e <= Instant::now()) {
                return Ok(false);
            }
        }
    }

    pub(crate) fn allocate(
        &self,
        name: &str,
        requirements: vk::MemoryRequirements,
        location: MemoryLocation,
        linear: bool,
    ) -> Result<Allocation> {
        self.ask(|_| Ok(()))?;
        let allocate = || {
            let mut memory = lock(&self.memory);
            let memory = memory.as_mut().context("the card is closing")?;
            anyhow::Ok(memory.allocate(&AllocationCreateDesc {
                name,
                requirements,
                location,
                linear,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })?)
        };
        allocate().or_else(|_| {
            self.clear(); // what was dropped may have been finished with since
            allocate()
        })
    }

    /// Bytes of memory the card holds for us now.
    pub fn memory_used(&self) -> u64 {
        self.clear();
        let memory = lock(&self.memory);
        memory.as_ref().map_or(0, |m| m.generate_report().total_allocated_bytes)
    }

    /// Bytes that still fit on the card, as its driver sees it: it knows what other programs hold. Without such a driver, what is
    /// left when nobody else has any.
    pub fn memory_free(&self) -> u64 {
        let mut now = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
        let mut all = vk::PhysicalDeviceMemoryProperties2::default();
        if self.says_room {
            all = all.push_next(&mut now);
        }
        // SAFETY: only asks; the driver has the extension when `now` is asked for.
        unsafe { (self.vulkan.instance).get_physical_device_memory_properties2(self.physical, &mut all) };
        let heaps = all.memory_properties.memory_heaps_as_slice().to_vec();
        let own = heaps.iter().enumerate();
        let own = own.filter(|(_, heap)| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL));
        let Some((i, heap)) = own.max_by_key(|(_, heap)| heap.size) else {
            return 0;
        };
        match self.says_room {
            true => now.heap_budget[i].min(heap.size).saturating_sub(now.heap_usage[i]),
            false => heap.size.saturating_sub(self.memory_used()),
        }
    }

    /// An image that was just made, to be brought into its layout before the next work starts.
    pub(crate) fn fresh(&self, image: vk::Image, aspect: vk::ImageAspectFlags) {
        let last = u64::MAX;
        lock(&self.fresh).push(Fresh { image, aspect, last });
    }

    /// Gives the card the work of this number. `first` is an empty command buffer that runs before it and readies new
    /// images.
    ///
    /// # Safety
    /// Everything `commands` names lives until the work is over, and no other thread uses it, `first`, `wait` or
    /// `signal`.
    pub(crate) unsafe fn submit(
        &self,
        number: u64,
        first: vk::CommandBuffer,
        commands: vk::CommandBuffer,
        wait: &[vk::Semaphore],
        signal: &[vk::Semaphore],
    ) -> VkResult<()> {
        let mut queue = lock(&self.queue);
        let mut fresh = lock(&self.fresh);
        let ready: Vec<_> = fresh
            .iter()
            .filter(|f| number <= f.last)
            .map(|f| {
                turn(f.image, vk::ImageLayout::UNDEFINED, vk::ImageLayout::GENERAL).subresource_range(whole(f.aspect))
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
            let both = [first, commands].map(|c| vk::CommandBufferSubmitInfo::default().command_buffer(c));
            let all = |s: &vk::Semaphore| {
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(*s)
                    .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            };
            let wait: Vec<_> = wait.iter().map(all).collect();
            let count = all(&self.done).value(queue.sent + 1);
            let signal: Vec<_> = signal.iter().map(all).chain([count]).collect();
            let work = vk::SubmitInfo2::default()
                .wait_semaphore_infos(&wait)
                .command_buffer_infos(&both)
                .signal_semaphore_infos(&signal);
            if self.device.get_semaphore_counter_value(self.done) == Ok(queue.sent) {
                *lock(&self.moved) = (queue.sent, Awake::now()); // it rested until now
            }
            self.ask(|d| d.queue_submit2(queue.queue, &[work], vk::Fence::null()))?;
        }
        queue.sent += 1;
        fresh.retain(|f| number > f.last);
        lock(&self.life).open.insert(number, Some(queue.sent));
        Ok(())
    }

    /// Hands a drawn image to its window.
    ///
    /// # Safety
    /// No other thread uses what `image` names.
    pub(crate) unsafe fn present(&self, to: &khr::swapchain::Device, image: &vk::PresentInfoKHR) -> VkResult<bool> {
        let queue = lock(&self.queue);
        // SAFETY: the caller's promise, and the lock keeps other threads off the queue.
        self.ask(|_| unsafe { to.queue_present(queue.queue, image) })
    }

    /// Waits until the card has finished everything anyone gave it so far.
    pub(crate) fn finish(&self) -> VkResult<()> {
        let sent = lock(&self.queue).sent;
        self.reach(sent, Duration::MAX)?;
        self.wait_idle()
    }

    /// Waits until the card uses nothing any more. Asks the driver itself, also when the card is lost, and has no limit: only for
    /// letting go of everything, where nobody waits for it.
    pub(crate) fn wait_idle(&self) -> VkResult<()> {
        let _queue = lock(&self.queue);
        // SAFETY: this uses the queue too; the lock keeps other threads off it.
        unsafe { self.device.device_wait_idle() }
    }

    /// A number for work that starts now. Whatever is dropped from here on stays until that work is over.
    pub(crate) fn begin(&self) -> u64 {
        self.clear();
        let mut life = lock(&self.life);
        life.next += 1;
        let number = life.next;
        life.open.insert(number, None);
        number
    }

    /// True when the card is done with the work of this number, or never got it.
    pub(crate) fn is_over(&self, number: u64) -> bool {
        self.clear();
        !lock(&self.life).open.contains_key(&number)
    }

    /// Waits until the work of this number ([`crate::Work::number`]) is over, for `patience` at most. False when it is not. Any thread
    /// can, except the window's.
    pub fn wait(&self, number: u64, patience: Duration) -> VkResult<bool> {
        let Some(sent) = lock(&self.life).open.get(&number).copied() else {
            return Ok(true);
        };
        let Some(sent) = sent else { return Ok(false) };
        let over = self.reach(sent, patience)?;
        if over {
            self.clear();
        }
        Ok(over)
    }

    /// This work will never be handed over.
    pub(crate) fn forget(&self, number: u64) {
        lock(&self.life).open.remove(&number);
        self.clear();
    }

    /// Destroys this as soon as no work can be using it.
    pub(crate) fn drop_later(&self, what: Gone) {
        if let Gone::Image(image, ..) = &what {
            // Only work begun by now can name it. The two locks are never held together this way round.
            let last = lock(&self.life).next;
            if let Some(fresh) = lock(&self.fresh).iter_mut().find(|f| f.image == *image) {
                fresh.last = last;
            }
        }
        let mut life = lock(&self.life);
        let next = life.next + 1;
        life.gone.push_back((next, what));
        drop(life);
        self.clear();
    }

    /// Looks what the card has finished, and destroys what was only waiting for that. Any thread's call does it for all,
    /// so nothing waits for one that rests.
    fn clear(&self) {
        let mut life = lock(&self.life);
        // SAFETY: only reads our own semaphore. It fails only when the card is lost, and then nothing more is freed.
        let done = unsafe { self.device.get_semaphore_counter_value(self.done) }.unwrap_or(0);
        life.open.retain(|_, sent| sent.is_none_or(|sent| sent > done));
        let oldest = life.open.keys().next().copied().unwrap_or(u64::MAX);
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
                    lock(&self.fresh).retain(|f| f.image != image); // never drawn: no work is left that may name it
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
                Gone::Tree(tree) => {
                    if let Some(rays) = &self.rays {
                        rays.destroy_acceleration_structure(tree, None);
                    }
                    None
                }
                Gone::Turn(pool, clock) => {
                    self.device.destroy_query_pool(clock, None); // what was never made is null, which Vulkan ignores
                    self.device.destroy_command_pool(pool, None);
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
            self.kept.destroy(&self.device);
            self.reused.destroy(&self.device);
            self.device.destroy_semaphore(self.done, None);
            self.device.destroy_device(None);
        }
    }
}

/// Vulkan itself, with its checker where that is on. Ends by itself, however far the opening of a card came.
pub(crate) struct Vulkan {
    pub(crate) entry: ash::Entry,
    pub(crate) instance: ash::Instance,
    lets_go: bool, // the half of VK_EXT_swapchain_maintenance1 that is Vulkan's, not the card's
    plain: bool,   // without what not every driver has, to try that way too (ci/see-window.sh)
    messenger: Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    checker: Checker,
}

impl Vulkan {
    fn start(display: Option<RawDisplayHandle>, checker: Checker) -> Result<Vulkan> {
        // SAFETY: the loader is the system's own Vulkan library.
        let entry = unsafe { ash::Entry::load() }.context(NO_DRIVER)?;
        let mut extensions: Vec<*const c_char> = match display {
            Some(d) => crate::screen::extensions(d)?.to_vec(),
            None => vec![],
        };
        // SAFETY: only asks what is installed.
        let has = unsafe { entry.enumerate_instance_extension_properties(None) }?;
        let both = [ext::surface_maintenance1::NAME, khr::get_surface_capabilities2::NAME];
        let plain = std::env::var_os("ORRASTRA_PLAIN_WINDOW").is_some();
        let lets_go = display.is_some()
            && !plain
            && both
                .iter()
                .all(|n| has.iter().any(|e| e.extension_name_as_c_str() == Ok(*n)));
        if lets_go {
            extensions.extend(both.map(CStr::as_ptr));
        }
        // the colors of an HDR screen
        let colors = ext::swapchain_colorspace::NAME;
        if display.is_some() && !plain && has.iter().any(|e| e.extension_name_as_c_str() == Ok(colors)) {
            extensions.push(colors.as_ptr());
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
            plain,
            messenger: None,
            checker,
        };
        if checked {
            let debug = ext::debug_utils::Instance::new(&vulkan.entry, &vulkan.instance);
            let info = vk::DebugUtilsMessengerCreateInfoEXT::default()
                .message_severity(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR)
                .message_type(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION)
                .pfn_user_callback(Some(on_mistake))
                .user_data(Arc::as_ptr(&vulkan.checker.0).cast_mut().cast());
            // SAFETY: the counter is shared, so it stays in place, and `Drop` destroys the messenger before it.
            let messenger = unsafe { debug.create_debug_utils_messenger(&info, None) }?;
            vulkan.messenger = Some((debug, messenger));
        }
        Ok(vulkan)
    }
}

impl Vulkan {
    pub(crate) fn checked(&self) -> bool {
        self.messenger.is_some()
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

/// What the ray hardware needs. Cards without it are taken too, and walk through boxes in a program of their own.
const ASKS: [&CStr; 3] = [
    khr::acceleration_structure::NAME,
    khr::ray_query::NAME,
    khr::deferred_host_operations::NAME,
];

struct Found {
    physical: vk::PhysicalDevice,
    family: u32,
    is: vk::PhysicalDeviceProperties,
    lets_go: bool,
    tells: bool,
    ticks: bool,
    asks: bool,
    says_room: bool,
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
        .shader_storage_image_extended_formats(true) // for Format::Gray
        .shader_int64(true);
    let v11 = vk::PhysicalDeviceVulkan11Features::default().shader_draw_parameters(true);
    let v12 = vk::PhysicalDeviceVulkan12Features::default()
        .buffer_device_address(true)
        .scalar_block_layout(true)
        .host_query_reset(true)
        .timeline_semaphore(true)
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
    let mut most = vk::PhysicalDeviceVulkan12Properties::default();
    let mut is = vk::PhysicalDeviceProperties2::default().push_next(&mut most);
    // SAFETY: as above.
    unsafe { instance.get_physical_device_properties2(card, &mut is) };
    let room = [
        most.max_descriptor_set_update_after_bind_sampled_images,
        most.max_descriptor_set_update_after_bind_storage_images,
        most.max_per_stage_descriptor_update_after_bind_sampled_images,
        most.max_per_stage_descriptor_update_after_bind_storage_images,
        most.max_per_stage_update_after_bind_resources / 2,
        most.max_update_after_bind_descriptors_in_all_pools / 2,
    ];
    let plain = has.features;
    let can = [
        plain.shader_storage_image_read_without_format,
        plain.shader_storage_image_write_without_format,
        plain.shader_storage_image_extended_formats,
        plain.shader_int64,
        v11.shader_draw_parameters,
        v12.buffer_device_address,
        v12.scalar_block_layout,
        v12.host_query_reset,
        v12.timeline_semaphore,
        v12.runtime_descriptor_array,
        v12.descriptor_binding_partially_bound,
        v12.descriptor_binding_update_unused_while_pending,
        v12.descriptor_binding_sampled_image_update_after_bind,
        v12.descriptor_binding_storage_image_update_after_bind,
        v12.shader_sampled_image_array_non_uniform_indexing,
        v13.dynamic_rendering,
        v13.synchronization2,
    ];
    can.iter().all(|f| *f == vk::TRUE) && room.iter().all(|r| *r > PLACES)
}

fn name_of(is: &vk::PhysicalDeviceProperties) -> String {
    let name = is.device_name_as_c_str().unwrap_or(c"unknown card");
    name.to_string_lossy().into_owned()
}

fn driver_of(instance: &ash::Instance, card: vk::PhysicalDevice) -> String {
    let mut driver = vk::PhysicalDeviceDriverProperties::default();
    let mut all = vk::PhysicalDeviceProperties2::default().push_next(&mut driver);
    // SAFETY: only reads what the driver says about itself, which Vulkan 1.2 has.
    unsafe { instance.get_physical_device_properties2(card, &mut all) };
    let texts = [driver.driver_name_as_c_str(), driver.driver_info_as_c_str()];
    let texts = texts.map(|t| t.unwrap_or_default().to_string_lossy().into_owned());
    texts.join(" ").trim().to_owned()
}

/// The best card that can draw, and draw into windows when `shows`: the one called `wanted`, then a real one before a built-in
/// one before a driver on the processor. And the names of all that can, the best first.
fn best(instance: &ash::Instance, shows: bool, wanted: &str) -> Result<(Option<Found>, Vec<String>)> {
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
            let mut numbers = vk::PhysicalDevicePresentIdFeaturesKHR::default();
            let mut waits = vk::PhysicalDevicePresentWaitFeaturesKHR::default();
            let mut both = vk::PhysicalDeviceFeatures2::default()
                .push_next(&mut numbers)
                .push_next(&mut waits);
            let known = shows && has(khr::present_id::NAME) && has(khr::present_wait::NAME);
            if known {
                instance.get_physical_device_features2(card, &mut both);
            }
            let mut trees = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default();
            let mut queries = vk::PhysicalDeviceRayQueryFeaturesKHR::default();
            let mut two = vk::PhysicalDeviceFeatures2::default()
                .push_next(&mut trees)
                .push_next(&mut queries);
            let asks = ASKS.into_iter().all(has);
            if asks {
                instance.get_physical_device_features2(card, &mut two);
            }
            found.push(Found {
                physical: card,
                family: family as u32,
                is,
                lets_go: shows && has(ext::swapchain_maintenance1::NAME),
                tells: known && numbers.present_id == vk::TRUE && waits.present_wait == vk::TRUE,
                ticks: families[family].timestamp_valid_bits > 0,
                asks: asks && trees.acceleration_structure == vk::TRUE && queries.ray_query == vk::TRUE,
                says_room: has(ext::memory_budget::NAME),
            });
        }
    }
    found.sort_by_key(|f| match f.is.device_type {
        vk::PhysicalDeviceType::DISCRETE_GPU => 0,
        vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
        vk::PhysicalDeviceType::CPU => 3,
        _ => 2,
    });
    let mut names: Vec<String> = found.iter().map(|f| name_of(&f.is)).collect();
    let at = names.iter().position(|n| n == wanted).unwrap_or(0);
    names.dedup();
    Ok((found.into_iter().nth(at), names))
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
