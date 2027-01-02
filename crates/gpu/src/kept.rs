// SPDX-License-Identifier: GPL-3.0-or-later
//! Finished programs, kept in a file for the next start. The driver takes about a second for all of ours. It keeps them too,
//! but in one store for every program on the PC, and when that is full it starts over each time.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, PoisonError, RwLock};

use ash::prelude::VkResult;
use ash::vk;

use crate::Card;

/// What the driver made of our programs so far.
#[derive(Default)]
pub(crate) struct Kept {
    inner: RwLock<Inner>,
    /// Something was made since it was written down last.
    has_new: AtomicBool,
    /// How many were made, and how many were begun.
    made: AtomicU32,
    begun: AtomicU32,
    /// Those that are being made, each by its code and its name: whoever wants one of these waits for it.
    making: (Mutex<HashSet<(usize, String)>>, Condvar),
}

/// One program in the making. Dropping it lets those that wait for the same one go on.
pub(crate) struct Making<'a> {
    kept: &'a Kept,
    what: (usize, String),
}

impl Drop for Making<'_> {
    fn drop(&mut self) {
        let (making, over) = &self.kept.making;
        making.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.what);
        over.notify_all();
    }
}

#[derive(Default)]
struct Inner {
    cache: vk::PipelineCache, // null as long as nobody wants anything kept
    file: PathBuf,
    /// What the file belongs to.
    stamp: u64,
    /// How much of it is in the file.
    saved: AtomicUsize,
}

impl Kept {
    /// Waits while another thread makes the same program. The driver then has it at once, where two that make it side by side
    /// would both take all its time. Nothing waits where the driver's work is not kept.
    pub(crate) fn alone(&self, code: usize, entry: &str) -> Option<Making<'_>> {
        if self.inner.read().unwrap_or_else(PoisonError::into_inner).cache == vk::PipelineCache::null() {
            return None;
        }
        let what = (code, entry.to_string());
        let (making, over) = &self.making;
        let mut making = over
            .wait_while(making.lock().unwrap_or_else(PoisonError::into_inner), |m| {
                m.contains(&what)
            })
            .unwrap_or_else(PoisonError::into_inner);
        making.insert(what.clone());
        Some(Making { kept: self, what })
    }

    /// Runs `make` with what is kept, and keeps what it makes.
    pub(crate) fn with<T>(&self, make: impl FnOnce(vk::PipelineCache) -> T) -> T {
        self.begun.fetch_add(1, Ordering::AcqRel);
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        let made = make(inner.cache);
        self.made.fetch_add(1, Ordering::AcqRel);
        self.has_new.store(true, Ordering::Release); // after it is in there: `save_programs` takes the mark away before it looks
        made
    }

    /// # Safety
    /// The card is done, and nothing is made with it any more.
    pub(crate) unsafe fn destroy(&self, device: &ash::Device) {
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: promised by the caller.
        unsafe { device.destroy_pipeline_cache(std::mem::take(&mut inner.cache), None) };
    }
}

impl Card {
    /// From here on takes finished programs from a file in this folder, where there are some for this card, its driver and
    /// this build of Orrastra. Whoever makes programs calls [`Card::save_programs`] after it.
    pub fn keep_programs(&self, folder: &Path) {
        // SAFETY: only reads what the card says about itself.
        let is = unsafe { self.vulkan.instance.get_physical_device_properties(self.physical) };
        let file = folder.join(format!("programs-{:04x}-{:04x}.bin", is.vendor_id, is.device_id));
        // Another build has other programs. Starting afresh keeps the old ones from piling up.
        let build = std::env::current_exe().and_then(std::fs::metadata);
        let build = build.ok().map(|m| (m.len(), m.modified().ok()));
        let stamp = hash(&(build, is.driver_version, is.pipeline_cache_uuid));
        let there = std::fs::read(&file).unwrap_or_default(); // the first start has none
        let there = opened(&there, stamp).unwrap_or_default();

        let new = |data| {
            let info = vk::PipelineCacheCreateInfo::default().initial_data(data);
            // SAFETY: the driver made this data: `opened` found it whole, and from the same driver.
            self.ask(|d| unsafe { d.create_pipeline_cache(&info, None) })
        };
        let Ok(cache) = new(there).or_else(|_| new(&[])) else {
            return; // it goes without; a lost card is noticed by the next who asks
        };
        let mut inner = self.kept.inner.write().unwrap_or_else(PoisonError::into_inner);
        let saved = AtomicUsize::new(there.len());
        let old = std::mem::replace(
            &mut *inner,
            Inner {
                cache,
                file,
                stamp,
                saved,
            },
        );
        // SAFETY: the lock says that nobody makes programs with it.
        unsafe { self.device.destroy_pipeline_cache(old.cache, None) };
    }

    /// How many programs were made with this card so far, and how many were begun. The first ones of a kind can take a driver long.
    pub fn programs(&self) -> [u32; 2] {
        // in this order there are never more made than begun
        let made = self.kept.made.load(Ordering::Acquire);
        [made, self.kept.begun.load(Ordering::Acquire)]
    }

    /// Whether [`Card::save_programs`] has something to do. Asking takes no time.
    pub fn has_new_programs(&self) -> bool {
        self.kept.has_new.load(Ordering::Acquire)
    }

    /// Whether a program that is made and let go of again comes at once the next time.
    pub fn keeps_programs(&self) -> bool {
        let inner = self.kept.inner.read().unwrap_or_else(PoisonError::into_inner);
        inner.cache != vk::PipelineCache::null()
    }

    /// Writes the programs made by now into the file, if there are new ones. When that fails, the next start is slower and
    /// tries again: nothing to trouble the person with.
    pub fn save_programs(&self) {
        // each window has a card of its own, and they start side by side
        static WRITES: Mutex<()> = Mutex::new(());
        let _writes = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        let (data, file, stamp) = {
            // as others who make programs do, so nobody waits for anybody
            let inner = self.kept.inner.read().unwrap_or_else(PoisonError::into_inner);
            if !self.kept.has_new.swap(false, Ordering::AcqRel) || inner.cache == vk::PipelineCache::null() {
                return;
            }
            let cache = inner.cache;
            // SAFETY: the cache lives as long as the lock is held, and Vulkan lets others use it meanwhile.
            let data: VkResult<Vec<u8>> = self.ask(|d| unsafe { d.get_pipeline_cache_data(cache) });
            let Ok(data) = data else { return };
            if data.len() <= inner.saved.load(Ordering::Acquire) {
                return;
            }
            (data, inner.file.clone(), inner.stamp)
        };
        // another Orrastra may read the file right now, or write its own
        let new = file.with_extension(format!("{}.new", std::process::id()));
        let written = file.parent().map_or(Ok(()), std::fs::create_dir_all);
        let written = written
            .and_then(|()| std::fs::write(&new, closed(&data, stamp)))
            .and_then(|()| std::fs::rename(&new, &file));
        match written {
            Ok(()) => {
                let inner = self.kept.inner.read().unwrap_or_else(PoisonError::into_inner);
                inner.saved.store(data.len(), Ordering::Release);
            }
            Err(_) => drop(std::fs::remove_file(&new)),
        }
    }
}

fn hash(what: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish()
}

/// The data as it is in the file: after a number that only fits these bytes and this stamp. Drivers trust what they are given.
fn closed(data: &[u8], stamp: u64) -> Vec<u8> {
    [&hash(&(stamp, data)).to_le_bytes(), data].concat()
}

/// The data of a file, if it is whole and has this stamp.
fn opened(file: &[u8], stamp: u64) -> Option<&[u8]> {
    let (number, data) = file.split_first_chunk()?;
    (hash(&(stamp, data)) == u64::from_le_bytes(*number)).then_some(data)
}
