// SPDX-License-Identifier: GPL-3.0-or-later
//! Data in blocks. A block never changes and is known by the sum of what is in it, so the same data is there once, whoever made
//! it. What was not used for longest goes to disk when memory gets short, and comes back when it is read.

mod pack;
mod pack_file;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use anyhow::{Context, Result};

use pack::{Packer, Place};
pub use pack_file::{PackFile, packs};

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

/// Bytes in memory, which the store counts for as long as anyone has them. They start where any number may start.
pub struct Bytes {
    words: Vec<u64>,
    long: usize,
    count: Arc<Count>,
}

impl Bytes {
    fn new(long: usize, count: &Arc<Count>) -> Bytes {
        let now = count.now.fetch_add(long as u64, Ordering::Relaxed) + long as u64;
        count.most.fetch_max(now, Ordering::Relaxed);
        Bytes {
            words: vec![0; long.div_ceil(8)],
            long,
            count: count.clone(),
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
        self.count.now.fetch_sub(self.long as u64, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Count {
    now: AtomicU64,
    most: AtomicU64,
}

/// Data that never changes. A copy is the same block; it is gone when the last copy is.
#[derive(Clone)]
pub struct Block(Arc<Inner>);

struct Inner {
    sum: Sum,
    long: usize,
    held: Mutex<Option<Arc<Bytes>>>,
    place: OnceLock<Place>,
    used: AtomicU64, // the store's clock when it was last read
    store: Arc<Shared>,
}

/// Where blocks are kept. Copies are the same store.
#[derive(Clone)]
pub struct Store(Arc<Shared>);

struct Shared {
    folder: PathBuf,
    hold: u64,
    count: Arc<Count>,
    clock: AtomicU64,
    known: Mutex<HashMap<Sum, Weak<Inner>>>,
    /// What is in memory, about from the longest not used to the newest, with the time it had when it was put here.
    line: Mutex<VecDeque<(u64, Weak<Inner>)>>,
    packer: Mutex<Packer>,
}

impl Store {
    /// Keeps up to `hold` bytes in memory, and the rest in files of its own in this folder.
    pub fn new(folder: PathBuf, hold: u64) -> Store {
        Store(Arc::new(Shared {
            folder,
            hold,
            count: Arc::default(),
            clock: AtomicU64::new(0),
            known: Mutex::default(),
            line: Mutex::default(),
            packer: Mutex::default(),
        }))
    }

    /// Fails when memory is short and the disk takes no more.
    pub fn put(&self, bytes: &[u8]) -> Result<Block> {
        let sum = Sum::of(bytes);
        if let Some(known) = lock(&self.0.known).get(&sum).and_then(Weak::upgrade) {
            return Ok(Block(known));
        }
        let mut held = Bytes::new(bytes.len(), &self.0.count);
        held.as_mut().copy_from_slice(bytes);
        let made = Arc::new(Inner {
            sum,
            long: bytes.len(),
            held: Mutex::new(Some(Arc::new(held))),
            place: OnceLock::new(),
            used: AtomicU64::new(0),
            store: self.0.clone(),
        });
        let first = {
            let mut known = lock(&self.0.known);
            match known.get(&sum).and_then(Weak::upgrade) {
                Some(first) => first, // another thread was quicker
                None => {
                    known.insert(sum, Arc::downgrade(&made));
                    made.clone()
                }
            }
        };
        if Arc::ptr_eq(&first, &made) {
            self.0.line_up(&made);
        }
        self.0.make_room()?;
        Ok(Block(first))
    }

    /// How many bytes it may keep in memory.
    pub fn hold(&self) -> u64 {
        self.0.hold
    }

    /// How many bytes are in memory now, and the most there ever were.
    pub fn held(&self) -> [u64; 2] {
        [&self.0.count.now, &self.0.count.most].map(|n| n.load(Ordering::Relaxed))
    }
}

impl Shared {
    fn line_up(&self, block: &Arc<Inner>) {
        let now = self.clock.fetch_add(1, Ordering::Relaxed) + 1;
        block.used.store(now, Ordering::Relaxed);
        let mut line = lock(&self.line);
        line.push_back((now, Arc::downgrade(block)));
        if line.len() > 1000 && line.len() == line.capacity() {
            line.retain(|(_, block)| block.strong_count() > 0); // before it grows, those that are gone make room
        }
    }

    /// Lets go of blocks until the rest fits. What someone is reading stays for as long as they do.
    fn make_room(&self) -> Result<()> {
        while self.count.now.load(Ordering::Relaxed) > self.hold {
            let Some((when, block)) = lock(&self.line).pop_front() else {
                break;
            };
            let Some(block) = block.upgrade() else { continue };
            let used = block.used.load(Ordering::Relaxed);
            if used > when {
                lock(&self.line).push_back((used, Arc::downgrade(&block))); // it was read since
                continue;
            }
            let mut held = lock(&block.held);
            if let (Some(bytes), None) = (&*held, block.place.get()) {
                let place = lock(&self.packer).write(&self.folder, &block.sum, bytes);
                match place {
                    Ok(place) => {
                        let _ = block.place.set(place); // nobody else sets it: this thread has `held`
                    }
                    Err(e) => {
                        drop(held);
                        lock(&self.line).push_front((when, Arc::downgrade(&block)));
                        return Err(e).context("Results no longer fit in memory, and the disk takes none");
                    }
                }
            }
            *held = None;
        }
        Ok(())
    }
}

impl Block {
    pub fn sum(&self) -> Sum {
        self.0.sum
    }

    pub fn len(&self) -> usize {
        self.0.long
    }

    pub fn is_empty(&self) -> bool {
        self.0.long == 0
    }

    /// What is in it, from the disk when it is not in memory.
    pub fn read(&self) -> Result<Arc<Bytes>> {
        let store = &self.0.store;
        let bytes = {
            let mut held = lock(&self.0.held);
            if let Some(bytes) = &*held {
                let now = store.clock.fetch_add(1, Ordering::Relaxed) + 1;
                self.0.used.store(now, Ordering::Relaxed);
                return Ok(bytes.clone());
            }
            let place = self.0.place.get().expect("it leaves memory only when it is on disk");
            let bytes = Arc::new(place.read(&self.0.sum, Bytes::new(self.0.long, &store.count))?);
            *held = Some(bytes.clone());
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

/// Takes a lock, also after a thread broke while it held it: what is kept under ours is whole at every step.
fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}
