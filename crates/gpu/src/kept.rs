// SPDX-License-Identifier: GPL-3.0-or-later
//! Finished programs, kept in a file for the next start. The driver takes about a second for all of ours. It keeps them too,
//! but in one store for every program on the PC, and when that is full it starts over each time.

use std::collections::{BTreeSet, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};
use std::time::Duration;

use anyhow::Result;
use ash::prelude::VkResult;
use ash::vk;

use crate::card::lock;
use crate::{Card, Code, Compute};

/// How often it is looked whether another process is done.
const LOOKS: Duration = Duration::from_millis(20);

/// What the driver made of our programs so far.
#[derive(Default)]
pub(crate) struct Kept {
    inner: RwLock<Inner>,
    /// Something was made since it was written down last.
    has_new: AtomicBool,
    /// How many were made, and how many were begun.
    made: AtomicU32,
    begun: AtomicU32,
    /// Those that are being made, each by its name: whoever wants one of these waits for it.
    making: (Mutex<HashSet<String>>, Condvar),
    /// Those that somebody wanted here, by name.
    wanted: Mutex<BTreeSet<String>>,
    /// Those of them that were made here and are in `cache`. Nothing gets in before it is made, or a file would promise what it doesn't have.
    here: Mutex<BTreeSet<String>>,
    /// Those that another process made for this one. They are in the file, and not in `cache`.
    elsewhere: Mutex<HashSet<String>>,
    /// This is that other process, and wants none of them itself.
    for_another: AtomicBool,
}

/// One program in the making. Dropping it lets those that wait for the same one go on.
pub(crate) struct Making<'a> {
    kept: &'a Kept,
    what: String,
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
    /// The names of those that `cache` had from the file at the start.
    loaded: BTreeSet<String>,
}

/// What a file holds.
#[derive(Default)]
struct There {
    /// Of the programs in `data`, a line each.
    names: String,
    data: Vec<u8>,
}

impl There {
    fn has(&self, name: &str) -> bool {
        self.names.lines().any(|n| n == name)
    }
}

impl Inner {
    /// What is there right now. Nothing when the file is damaged, or of another build or driver.
    fn in_file(&self) -> There {
        let file = std::fs::read(&self.file).unwrap_or_default(); // the first start has none
        opened(&file, self.stamp).unwrap_or_default()
    }

    /// Where the names of all programs are that were ever wanted on this PC. Unlike the programs themselves they outlive an update.
    fn wanted(&self) -> PathBuf {
        self.file.with_extension("txt")
    }
}

impl Kept {
    /// Waits while another thread makes the same program. The driver then has it at once, where two that make it side by side
    /// would both take all its time. Nothing waits where the driver's work is not kept.
    pub(crate) fn alone(&self, name: &str) -> Option<Making<'_>> {
        if self.inner.read().unwrap_or_else(PoisonError::into_inner).cache == vk::PipelineCache::null() {
            return None;
        }
        let what = name.to_string();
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
        // Each program that draws has a file of its own: to one the other would be another build, and they would throw out each other's.
        let who = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.file_stem()?.to_string_lossy().replace('.', "-")));
        let who = who.unwrap_or_default();
        let file = folder.join(format!("programs-{:04x}-{:04x}-{who}.bin", is.vendor_id, is.device_id));
        // Another build has other programs. Starting afresh keeps the old ones from piling up.
        let build = std::env::current_exe().and_then(std::fs::metadata);
        let build = build.ok().map(|m| (m.len(), m.modified().ok()));
        let stamp = hash(&(build, is.driver_version, is.pipeline_cache_uuid));
        let mut new = Inner {
            cache: vk::PipelineCache::null(),
            file,
            stamp,
            loaded: BTreeSet::new(),
        };
        let there = new.in_file();
        new.cache = if let Ok(cache) = self.cache_of(&there.data) {
            new.loaded = there.names.lines().map(Into::into).collect();
            cache
        } else if let Ok(cache) = self.cache_of(&[]) {
            cache
        } else {
            return; // it goes without; a lost card is noticed by the next who asks
        };
        let mut inner = self.kept.inner.write().unwrap_or_else(PoisonError::into_inner);
        lock(&self.kept.here).clear(); // they are not in this one
        lock(&self.kept.elsewhere).clear();
        let old = std::mem::replace(&mut *inner, new);
        // SAFETY: the lock says that nobody makes programs with it.
        unsafe { self.device.destroy_pipeline_cache(old.cache, None) };
    }

    /// `data` has to be from `Inner::in_file`, or empty.
    fn cache_of(&self, data: &[u8]) -> VkResult<vk::PipelineCache> {
        let info = vk::PipelineCacheCreateInfo::default().initial_data(data);
        // SAFETY: the driver made this data: `opened` found it whole, and from the same driver.
        self.ask(|d| unsafe { d.create_pipeline_cache(&info, None) })
    }

    /// Runs `make` for the program of this name, and keeps what it makes. One that another process made comes from the file.
    pub(crate) fn with_kept<T>(&self, name: &str, make: impl FnOnce(vk::PipelineCache) -> VkResult<T>) -> VkResult<T> {
        lock(&self.kept.wanted).insert(name.to_string());
        let is_elsewhere = lock(&self.kept.elsewhere).contains(name);
        let there = is_elsewhere.then(|| {
            let inner = self.kept.inner.read().unwrap_or_else(PoisonError::into_inner);
            inner.in_file().data
        });
        // only for this one: what else is in there nobody may ever want, and it would be held in memory
        let Some(Ok(there)) = there.map(|data| self.cache_of(&data)) else {
            return self.kept.with(|kept| {
                let made = make(kept)?;
                lock(&self.kept.here).insert(name.to_string());
                Ok(made)
            });
        };
        let made = self.kept.with(|_| make(there));
        // SAFETY: `make` is done with it, and nobody else knows it.
        unsafe { self.device.destroy_pipeline_cache(there, None) };
        made
    }

    /// Has another process make a program and keep it in the file, so that it comes at once when somebody wants it here. A driver holds on to
    /// memory of the card for each program it made, whether that is still there or not, and gives it back only when the process ends.
    ///
    /// `command` ends up in [`make_for_another`]. Who wants the program meanwhile waits for it. `goes_on` is asked all the time: once it says
    /// no, the process is ended. Gives whether the program is there.
    pub fn make_elsewhere(&self, code: Code, entry: &str, command: &mut Command, goes_on: impl Fn() -> bool) -> bool {
        let name = code.name_of(entry);
        let Some(_making) = self.kept.alone(&name) else {
            return false; // nothing is kept, so it would be for nothing
        };
        let has = |inner: &Inner| inner.loaded.contains(&name) || lock(&self.kept.here).contains(&name);
        if has(&self.kept.inner.read().unwrap_or_else(PoisonError::into_inner)) {
            return true;
        }
        let is_there = || {
            let inner = self.kept.inner.read().unwrap_or_else(PoisonError::into_inner);
            inner.in_file().has(&name)
        };
        if !is_there() {
            let Ok(mut child) = command.spawn() else { return false };
            while !matches!(child.try_wait(), Ok(Some(_))) {
                if !goes_on() {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                std::thread::sleep(LOOKS);
            }
        }
        let made = is_there();
        if made {
            lock(&self.kept.elsewhere).insert(name);
        }
        made
    }

    /// Where [`Card::keep_programs`] keeps them.
    pub fn programs_folder(&self) -> Option<PathBuf> {
        let inner = self.kept.inner.read().unwrap_or_else(PoisonError::into_inner);
        inner.file.parent().map(Into::into)
    }

    /// Whether this program was ever wanted on this PC, by this build of Orrastra or one before.
    pub fn wanted_before(&self) -> impl Fn(Code, &str) -> bool + use<> {
        let inner = self.kept.inner.read().unwrap_or_else(PoisonError::into_inner);
        let all = std::fs::read_to_string(inner.wanted()).unwrap_or_default();
        let all: HashSet<String> = all.lines().map(Into::into).collect();
        move |code, entry| all.contains(&code.name_of(entry))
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

    /// Writes the programs made by now into the file, if there are new ones, beside those that other processes put there. When that
    /// fails, the next start is slower and tries again: nothing to trouble the person with.
    pub fn save_programs(&self) {
        // each window has a card of its own, and they start side by side
        static WRITES: Mutex<()> = Mutex::new(());
        let _writes = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        // as others who make programs do, so nobody waits for anybody
        let inner = self.kept.inner.read().unwrap_or_else(PoisonError::into_inner);
        if !self.kept.has_new.swap(false, Ordering::AcqRel) || inner.cache == vk::PipelineCache::null() {
            return;
        }
        let _ = inner.file.parent().map_or(Ok(()), std::fs::create_dir_all);
        // The same between processes. It is let go of with the file, also when a process is ended.
        let door = inner.file.with_extension("lock");
        let door = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(door);
        let _held = door.and_then(|d| d.lock().map(|()| d));
        let here = lock(&self.kept.here).clone();
        if !self.kept.for_another.load(Ordering::Acquire) {
            let wanted = lock(&self.kept.wanted).clone();
            let file = inner.wanted();
            let before = std::fs::read_to_string(&file).unwrap_or_default();
            let all: BTreeSet<&str> = before.lines().chain(wanted.iter().map(|n| &**n)).collect();
            let all = lines(&all);
            if all != before {
                let _ = std::fs::write(file, all); // without it the first picture after an update takes longer
            }
        }
        let there = inner.in_file();
        let Ok(all) = self.cache_of(&there.data).or_else(|_| self.cache_of(&[])) else {
            return;
        };
        // SAFETY: both live as long as `inner` is held, Vulkan lets others use the one that is only read meanwhile, and `all` is known here alone.
        let data: VkResult<Vec<u8>> = self.ask(|d| unsafe {
            let data = d.merge_pipeline_caches(all, &[inner.cache]);
            let data = data.and_then(|()| d.get_pipeline_cache_data(all));
            d.destroy_pipeline_cache(all, None);
            data
        });
        let Ok(data) = data else { return };
        let names = there
            .names
            .lines()
            .chain(inner.loaded.iter().chain(&here).map(|n| &**n))
            .collect();
        let now = There {
            names: lines(&names),
            data,
        };
        if now.data.len() <= there.data.len() && now.names == there.names {
            return;
        }
        drop_unfinished(&inner.file);
        // another Orrastra may read the file right now
        let new = inner.file.with_extension(format!("{}.new", std::process::id()));
        let written = std::fs::write(&new, closed(&now, inner.stamp)).and_then(|()| std::fs::rename(&new, &inner.file));
        if written.is_err() {
            let _ = std::fs::remove_file(&new);
        }
    }
}

/// Takes away what a process left that was ended while it wrote this file. Only who holds the lock may ask, as nobody else writes then.
fn drop_unfinished(file: &Path) {
    let name = file.file_stem().and_then(|n| n.to_str()).map(|n| format!("{n}."));
    let (Some(folder), Some(name)) = (file.parent(), name) else {
        return;
    };
    for old in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = old.path();
        let is_ours = old
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(&name));
        if is_ours && old.extension().is_some_and(|e| e == "new") {
            let _ = std::fs::remove_file(old);
        }
    }
}

fn hash(what: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish()
}

/// A line each.
fn lines(all: &BTreeSet<&str>) -> String {
    all.iter().flat_map(|n| [n, "\n"]).collect()
}

/// As it is in the file: after a number that only fits these bytes and this stamp. Drivers trust what they are given.
fn closed(what: &There, stamp: u64) -> Vec<u8> {
    let names = what.names.as_bytes();
    let all = [&(names.len() as u64).to_le_bytes(), names, &what.data].concat();
    [&hash(&(stamp, &all[..])).to_le_bytes(), &all[..]].concat()
}

/// What a file holds, if it is whole and has this stamp.
fn opened(file: &[u8], stamp: u64) -> Option<There> {
    let (number, all) = file.split_first_chunk()?;
    if hash(&(stamp, all)) != u64::from_le_bytes(*number) {
        return None;
    }
    let (many, all) = all.split_first_chunk()?;
    let (names, data) = all.split_at_checked(u64::from_le_bytes(*many) as usize)?;
    Some(There {
        names: String::from_utf8(names.to_vec()).ok()?,
        data: data.to_vec(),
    })
}

/// What the other process does for [`Card::make_elsewhere`]: makes this program on the card of this name, and keeps it in that folder.
pub fn make_for_another(folder: &Path, card: &str, code: Code, entry: &str) -> Result<()> {
    let card = Arc::new(Card::open_named(None, card)?);
    card.kept.for_another.store(true, Ordering::Release);
    card.keep_programs(folder);
    Compute::new(&card, code, entry)?;
    card.save_programs();
    Ok(())
}

/// A file that names a program which isn't in it would keep everybody from making that one ahead, at each start.
#[test]
fn only_what_was_made_is_in_the_file() {
    let folder = std::env::temp_dir().join(format!("orrastra-made-{}", std::process::id()));
    let card = Card::open_named(None, "").unwrap();
    card.keep_programs(&folder);
    card.with_kept("made", |_| Ok(())).unwrap();
    let refused = card.with_kept("refused", |_| {
        card.save_programs(); // somebody else does, while the driver works
        Err::<(), _>(vk::Result::ERROR_UNKNOWN)
    });
    assert!(refused.is_err());
    card.save_programs();
    let names = card.kept.inner.read().unwrap().in_file().names;
    assert_eq!(names, "made\n");
    std::fs::remove_dir_all(&folder).unwrap();
}
