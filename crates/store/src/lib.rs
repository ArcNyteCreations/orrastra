// SPDX-License-Identifier: GPL-3.0-or-later
//! Data in blocks. A block never changes and is known by the sum of what is in it, so the same data is there once, whoever made
//! it. What was not used for longest goes to disk when memory gets short, and comes back when it is read. What took long to work
//! out is kept there for the next time, and all Orrastras that run share it.

mod budget;
mod card;
mod disk;
mod pack_file;
mod shelf;
mod system;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use anyhow::{Context, Result};

pub use budget::{Budget, NoRoom, Share, TooMuch};
pub use card::{CardMemory, CardShare, CardUse};
use disk::{Disk, Used};
pub use pack_file::{PackFile, packs};
use shelf::Kept;
pub use shelf::Shelf;
pub use system::{Drive, drive, memory};

/// Stands for data: the same data has the same, other data another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sum(pub [u8; 32]);

impl Sum {
    pub fn of(bytes: &[u8]) -> Sum {
        Sum(blake3::hash(bytes).into())
    }

    /// From how it is written in files: 64 digits.
    pub fn read(text: &str) -> Option<Sum> {
        Some(Sum(blake3::Hash::from_hex(text).ok()?.into()))
    }
}

impl std::fmt::Display for Sum {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// A block that was on the disk is gone or damaged. Whoever knows how makes it again; [`Store::put`] then heals all copies.
#[derive(Clone, Copy, Debug)]
pub struct Lost(pub Sum);

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("A result on the disk is gone or damaged")
    }
}

impl std::error::Error for Lost {}

/// Bytes in memory, which the budget counts for as long as anyone has them. They start where any number may start.
pub struct Bytes {
    words: Vec<u64>,
    long: usize,
    budget: Budget,
}

impl Bytes {
    fn new(long: usize, budget: &Budget) -> Bytes {
        budget.hold(long as u64);
        Bytes {
            words: vec![0; long.div_ceil(8)],
            long,
            budget: budget.clone(),
        }
    }

    fn as_mut(&mut self) -> &mut [u8] {
        &mut bytemuck::cast_slice_mut(&mut self.words)[..self.long]
    }
}

impl std::ops::Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &bytemuck::cast_slice(&self.words)[..self.long]
    }
}

impl Drop for Bytes {
    fn drop(&mut self) {
        self.budget.let_go(self.long as u64);
    }
}

/// Data that never changes. A copy is the same block; it is gone when the last copy is.
#[derive(Clone)]
pub struct Block(Arc<Inner>);

struct Inner {
    sum: Sum,
    long: usize,
    held: Mutex<Held>,
    used: AtomicU64, // the store's clock when it was last read
    store: Arc<Shared>,
}

/// Where the bytes are. Nowhere, when they were lost on the disk.
struct Held {
    memory: Option<Arc<Bytes>>,
    disk: Option<There>,
}

/// On which part of the disk.
enum There {
    /// The cache, where it goes at some time.
    Cache(Used),
    /// The shelf, where it stays.
    Shelf(Shelf, Kept),
}

impl There {
    /// Whether nobody else finds it any more, so it has to be written again to be kept.
    fn gone(&self) -> bool {
        matches!(self, There::Cache(used) if used.gone())
    }

    fn bad(&self) -> bool {
        matches!(self, There::Cache(used) if used.bad())
    }

    fn read(&self, disk: &Disk, sum: &Sum, into: &mut [u8]) -> Result<()> {
        match self {
            There::Cache(used) => disk.read(sum, used, into),
            There::Shelf(shelf, kept) => shelf.read(sum, kept, into),
        }
    }
}

impl Held {
    fn lost(&self) -> bool {
        self.memory.is_none() && self.disk.as_ref().is_none_or(There::bad)
    }
}

/// Where blocks are kept. Copies are the same store.
#[derive(Clone)]
pub struct Store(Arc<Shared>);

struct Shared {
    budget: Budget,
    disk: Disk,
    clock: AtomicU64,
    /// What the open scene has kept.
    shelf: Mutex<Option<Shelf>>,
    known: Mutex<HashMap<Sum, Weak<Inner>>>,
    /// What is in memory, about from the longest not used to the newest, with the time it had when it was put here.
    line: Mutex<VecDeque<(u64, Weak<Inner>)>>,
}

impl Store {
    /// Blocks have the memory of this budget that nobody else took, and up to `disk` bytes in this folder. With `stays` the
    /// folder is for all Orrastras and all times, else it goes with the store. `room` says how much the folder's drive has: that is
    /// [`drive`], but in a test, which must not hang on the PC it runs on.
    pub fn new(folder: PathBuf, stays: bool, budget: &Budget, disk: u64, room: fn(&Path) -> Option<Drive>) -> Store {
        system::give_back();
        Store(Arc::new(Shared {
            budget: budget.clone(),
            disk: Disk::new(folder, stays, disk, room),
            clock: AtomicU64::new(0),
            shelf: Mutex::default(),
            known: Mutex::default(),
            line: Mutex::default(),
        }))
    }

    /// Fails when memory is short and the disk takes no more.
    pub fn put(&self, bytes: &[u8]) -> Result<Block> {
        let sum = Sum::of(bytes);
        let known = lock(&self.0.known).get(&sum).and_then(Weak::upgrade);
        let block = match known {
            Some(known) => known,
            None => self.0.block(sum, bytes.len(), None),
        };
        let mut held = lock(&block.held);
        if held.lost() {
            held.disk = None;
            let mut memory = Bytes::new(bytes.len(), &self.0.budget);
            memory.as_mut().copy_from_slice(bytes);
            held.memory = Some(Arc::new(memory));
            drop(held);
            self.0.line_up(&block);
            self.make_room()?;
        } else {
            drop(held);
        }
        Ok(Block(block))
    }

    /// The block with this sum and length, if it is known here or was kept on the disk.
    pub fn find(&self, sum: Sum, long: u64) -> Option<Block> {
        let known = lock(&self.0.known).get(&sum).and_then(Weak::upgrade);
        if let Some(known) = known {
            let mut held = lock(&known.held);
            if held.lost() {
                held.disk = Some(self.there(&sum)?); // somebody wrote it anew
            }
            drop(held);
            return Some(Block(known));
        }
        let there = self.there(&sum)?;
        Some(Block(self.0.block(sum, usize::try_from(long).ok()?, Some(there))))
    }

    fn there(&self, sum: &Sum) -> Option<There> {
        match self.0.disk.find(sum) {
            Some(used) => Some(There::Cache(used)),
            None => {
                let shelf = self.shelf()?;
                let kept = shelf.find(sum)?;
                Some(There::Shelf(shelf, kept))
            }
        }
    }

    /// Where blocks are looked for as well from now on, and [`Store::shelve`] puts them.
    pub fn use_shelf(&self, shelf: Option<Shelf>) {
        *lock(&self.0.shelf) = shelf;
    }

    pub fn shelf(&self) -> Option<Shelf> {
        lock(&self.0.shelf).clone()
    }

    /// Puts something on the shelf, for good: what is told about it in `record`, and the blocks that tells of.
    pub fn shelve<'a>(&self, key: &[u8; 32], record: &[u8], blocks: impl Iterator<Item = &'a Block>) -> Result<()> {
        let shelf = self.shelf().context("There is no place to keep it")?;
        for block in blocks {
            if shelf.find(&block.sum()).is_some() {
                continue;
            }
            let bytes = block.read()?;
            let kept = shelf.write(&block.sum(), &bytes)?;
            // so it isn't written to the cache as well when memory gets short
            lock(&block.0.held)
                .disk
                .get_or_insert(There::Shelf(shelf.clone(), kept));
        }
        shelf.note(key, record)
    }

    /// Lets go of blocks until the rest fits. What someone is reading stays for as long as they do. To be called by whoever took
    /// a share of the budget, and not while anybody waits. Fails when the disk takes no more.
    pub fn make_room(&self) -> Result<()> {
        self.0.make_room()
    }

    pub fn budget(&self) -> &Budget {
        &self.0.budget
    }

    /// How many bytes there may be from now on, in memory and on the disk. Clears what is too much.
    pub fn limit(&self, memory: u64, disk: u64) -> Result<()> {
        self.0.budget.set(memory);
        self.0.disk.set(disk);
        self.0.make_room()
    }

    /// How much there is now.
    pub fn use_now(&self) -> Use {
        let budget = &self.0.budget;
        Use {
            memory: budget.blocks() + budget.shares(),
            most_memory: budget.most(),
            disk: self.0.disk.used(),
            most_disk: self.0.disk.most(),
            shelf: self.shelf().map_or(0, |shelf| shelf.long()),
            short: self.0.disk.short(),
        }
    }

    /// Whether results are kept for the next time, and there is room for more of them.
    pub fn keeps(&self) -> bool {
        self.0.disk.has_room()
    }

    /// Sees that a block is on the disk.
    pub fn write(&self, block: &Block) -> Result<()> {
        block.0.write()
    }

    /// Keeps a result for the next time: what is told about it in `record`, and the blocks that tells of.
    pub fn keep<'a>(&self, key: &[u8; 32], record: &[u8], blocks: impl Iterator<Item = &'a Block>) -> Result<()> {
        for block in blocks {
            self.write(block)?;
        }
        let sum = Sum::of(record);
        let _there = self.0.disk.write(&sum, record)?;
        self.0.disk.log(key, &sum, record.len() as u64)
    }

    /// Whether a result with this key is on the disk. Takes no time.
    pub fn has(&self, key: &[u8; 32]) -> bool {
        self.0.disk.result(key).is_some()
    }

    /// What was told about a result when it was kept.
    pub fn record(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
        let (sum, long) = self.0.disk.result(key)?;
        let there = self.0.disk.find(&sum)?;
        let mut record = vec![0; usize::try_from(long).ok()?];
        self.0.disk.read(&sum, &there, &mut record).ok()?;
        Some(record)
    }

    /// A result turned out not to be there after all.
    pub fn forget(&self, key: &[u8; 32]) {
        self.0.disk.forget(key);
    }

    /// Takes in what other Orrastras kept since. Reads files, so for jobs.
    pub fn look(&self) {
        self.0.disk.look();
    }

    /// Clears everything on the disk that is not needed now. Gives how many bytes that were.
    pub fn clear(&self) -> Result<u64> {
        self.0.disk.clear()
    }

    /// Leaves the disk in order for the next time.
    pub fn close(&self) {
        self.0.disk.close();
    }
}

/// How many bytes are used, and how many may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Use {
    pub memory: u64,
    pub most_memory: u64,
    pub disk: u64,
    pub most_disk: u64,
    /// What lies on the shelf, simulated frames. No limit counts for that: it stays until a person deletes it.
    pub shelf: u64,
    /// Nothing is kept for the next time as long as less than this is free on the drive.
    pub short: Option<u64>,
}

impl Shared {
    /// The block for a sum: this one, or that of whoever was quicker.
    fn block(self: &Arc<Self>, sum: Sum, long: usize, disk: Option<There>) -> Arc<Inner> {
        let made = Arc::new(Inner {
            sum,
            long,
            held: Mutex::new(Held { memory: None, disk }),
            used: AtomicU64::new(0),
            store: self.clone(),
        });
        let mut known = lock(&self.known);
        if let Some(first) = known.get(&sum).and_then(Weak::upgrade) {
            drop(known); // `made` takes this lock when it goes
            return first;
        }
        known.insert(sum, Arc::downgrade(&made));
        made
    }

    fn line_up(&self, block: &Arc<Inner>) {
        let now = self.clock.fetch_add(1, Ordering::Relaxed) + 1;
        block.used.store(now, Ordering::Relaxed);
        let mut line = lock(&self.line);
        line.push_back((now, Arc::downgrade(block)));
        if line.len() > 1000 && line.len() == line.capacity() {
            line.retain(|(_, block)| block.strong_count() > 0); // before it grows, those that are gone make room
        }
    }

    fn make_room(&self) -> Result<()> {
        while self.budget.over() {
            let Some((when, block)) = lock(&self.line).pop_front() else {
                break;
            };
            let Some(block) = block.upgrade() else { continue };
            let used = block.used.load(Ordering::Relaxed);
            if used > when {
                lock(&self.line).push_back((used, Arc::downgrade(&block))); // it was read since
                continue;
            }
            if !Block(block.clone()).in_memory() {
                continue; // it was lost, and nobody made it again
            }
            if let Err(e) = block.write() {
                lock(&self.line).push_front((when, Arc::downgrade(&block)));
                return Err(e).context("Results no longer fit in memory, and the disk takes none");
            }
            lock(&block.held).memory = None;
        }
        Ok(())
    }
}

impl Inner {
    /// Sees that it is on the disk.
    fn write(&self) -> Result<()> {
        let mut held = lock(&self.held);
        let Held { memory, disk } = &mut *held;
        if disk.as_ref().is_some_and(|there| !there.gone()) {
            return Ok(());
        }
        let bytes = match (memory, &disk) {
            (Some(bytes), _) => bytes.clone(),
            (None, Some(there)) => {
                let mut bytes = Bytes::new(self.long, &self.store.budget);
                let read = there.read(&self.store.disk, &self.sum, bytes.as_mut());
                read.map_err(|_| Lost(self.sum))?;
                Arc::new(bytes)
            }
            (None, None) => return Err(Lost(self.sum).into()),
        };
        *disk = Some(There::Cache(self.store.disk.write(&self.sum, &bytes)?));
        Ok(())
    }
}

/// Tells whether a block is still held by anyone, without holding it.
pub struct Watch(Weak<Inner>);

impl Watch {
    pub fn is_gone(&self) -> bool {
        self.0.strong_count() == 0
    }
}

impl Block {
    pub fn watch(&self) -> Watch {
        Watch(Arc::downgrade(&self.0))
    }

    pub fn sum(&self) -> Sum {
        self.0.sum
    }

    pub fn len(&self) -> usize {
        self.0.long
    }

    pub fn is_empty(&self) -> bool {
        self.0.long == 0
    }

    pub fn in_memory(&self) -> bool {
        lock(&self.0.held).memory.is_some()
    }

    /// Whether it is gone from the disk, or was in a file there that turned out to be damaged.
    pub fn is_lost(&self) -> bool {
        lock(&self.0.held).lost()
    }

    /// What is in it, when that is in memory.
    pub fn at_hand(&self) -> Option<Arc<Bytes>> {
        let bytes = lock(&self.0.held).memory.clone()?;
        let now = self.0.store.clock.fetch_add(1, Ordering::Relaxed) + 1;
        self.0.used.store(now, Ordering::Relaxed);
        Some(bytes)
    }

    /// What is in it, from the disk when it is not in memory. Fails with [`Lost`] when it is not there any more.
    pub fn read(&self) -> Result<Arc<Bytes>> {
        let store = &self.0.store;
        let bytes = {
            let mut held = lock(&self.0.held);
            if let Some(bytes) = &held.memory {
                let now = store.clock.fetch_add(1, Ordering::Relaxed) + 1;
                self.0.used.store(now, Ordering::Relaxed);
                return Ok(bytes.clone());
            }
            let mut bytes = Bytes::new(self.0.long, &store.budget);
            let there = held.disk.as_ref().ok_or(Lost(self.0.sum))?;
            if there.read(&store.disk, &self.0.sum, bytes.as_mut()).is_err() {
                held.disk = None;
                return Err(Lost(self.0.sum).into());
            }
            let bytes = Arc::new(bytes);
            held.memory = Some(bytes.clone());
            bytes
        };
        store.line_up(&self.0);
        let _ = store.make_room(); // the block is here; whoever makes a new one hears that the disk is full
        Ok(bytes)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let mut known = lock(&self.store.known);
        // the same data may have been put anew since
        if known.get(&self.sum).is_some_and(|b| b.strong_count() == 0) {
            known.remove(&self.sum);
        }
    }
}

/// So many bytes, in words. Counted as Windows does.
pub fn size(bytes: u64) -> String {
    const MB: f64 = (1 << 20) as f64;
    match bytes as f64 / MB {
        mb if mb < 1.0 => format!("{:.0} KB", (mb * 1024.0).ceil()),
        mb if mb < 1023.5 => format!("{mb:.0} MB"),
        mb => format!("{:.1} GB", mb / 1024.0),
    }
}

/// Takes a lock, also after a thread broke while it held it: what is kept under ours is whole at every step.
fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}
