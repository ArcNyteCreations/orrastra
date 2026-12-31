// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Result;

use crate::{lock, size};

/// The memory there may be for results and for those who work on them. Copies are the same budget. Whoever is about to hold
/// much takes a share first; blocks have what is left, and go to the disk to make room. Nobody ever waits in here: who can't have
/// a share is told so.
#[derive(Clone)]
pub struct Budget(Arc<Inner>);

struct Inner {
    most: AtomicU64,
    shares: Mutex<u64>,
    /// What blocks hold now, and the most they ever did.
    blocks: AtomicU64,
    peak: AtomicU64,
    /// What the program holds beside blocks and shares, when it was looked at last.
    beside: AtomicU64,
    /// All that was ever given back.
    gone: AtomicU64,
}

/// Memory that somebody was given. It goes back when this is dropped.
pub struct Share {
    of: Budget,
    bytes: u64,
}

/// There is no room for a share of this size now. There may be once others have given theirs back.
#[derive(Debug)]
pub struct NoRoom(pub u64);

impl std::fmt::Display for NoRoom {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "there is no room for {} of memory at the moment", size(self.0))
    }
}

impl std::error::Error for NoRoom {}

/// Somebody needs more memory at once than there ever is.
#[derive(Debug)]
pub struct TooMuch {
    needs: u64,
    most: u64,
}

impl std::fmt::Display for TooMuch {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (needs, most) = (size(self.needs), size(self.most));
        let more = if needs == most { "a little more than " } else { "" };
        write!(
            f,
            "it needs {more}{needs} of memory at once, and Orrastra may use {most}. Edit > Memory and Disk can give it more"
        )
    }
}

impl std::error::Error for TooMuch {}

impl Budget {
    pub fn new(most: u64) -> Budget {
        Budget(Arc::new(Inner {
            most: AtomicU64::new(most),
            shares: Mutex::new(0),
            blocks: AtomicU64::new(0),
            peak: AtomicU64::new(0),
            beside: AtomicU64::new(0),
            gone: AtomicU64::new(0),
        }))
    }

    pub fn most(&self) -> u64 {
        self.0.most.load(Ordering::Relaxed)
    }

    /// What is taken stays taken, so with less it can be over for a while.
    pub(crate) fn set(&self, most: u64) {
        self.0.most.store(most, Ordering::Relaxed);
    }

    /// Fails when there never is so much.
    pub fn may(&self, bytes: u64) -> Result<(), TooMuch> {
        let most = self.most();
        match bytes <= most {
            true => Ok(()),
            false => Err(TooMuch { needs: bytes, most }),
        }
    }

    /// A share of this many bytes, if there is room.
    pub fn take(&self, bytes: u64) -> Result<Share, NoRoom> {
        let mut share = Share {
            of: self.clone(),
            bytes: 0,
        };
        share.grow(bytes)?;
        Ok(share)
    }

    pub fn shares(&self) -> u64 {
        *lock(&self.0.shares)
    }

    pub(crate) fn blocks(&self) -> u64 {
        self.0.blocks.load(Ordering::Relaxed)
    }

    /// The most that blocks ever held.
    pub fn peak(&self) -> u64 {
        self.0.peak.load(Ordering::Relaxed)
    }

    /// So many bytes were given back since the start, by blocks and shares.
    pub fn gone(&self) -> u64 {
        self.0.gone.load(Ordering::Relaxed)
    }

    /// All that is held: by blocks, by those with a share, and beside them.
    pub fn held(&self) -> u64 {
        self.blocks() + self.shares() + self.beside()
    }

    fn beside(&self) -> u64 {
        self.0.beside.load(Ordering::Relaxed)
    }

    /// Tells how much the whole program holds. What is more than blocks and shares know of takes room from the blocks. A few megabytes
    /// come and go all the time, and with them the number that a person sees, so they don't count.
    pub fn say_held(&self, all: u64) {
        const FEW: u64 = 4 << 20;
        let beside = all.saturating_sub(self.blocks() + self.shares());
        if beside.abs_diff(self.beside()) > FEW {
            self.0.beside.store(beside, Ordering::Relaxed);
        }
    }

    /// Whether blocks have to give memory back. A quarter of what shares leave is theirs whatever else is held: with less, work would
    /// only wait for the disk.
    pub(crate) fn over(&self) -> bool {
        let left = self.most().saturating_sub(self.shares());
        self.blocks() > left.saturating_sub(self.beside()).max(left / 4)
    }

    pub(crate) fn hold(&self, bytes: u64) {
        let now = self.0.blocks.fetch_add(bytes, Ordering::Relaxed) + bytes;
        self.0.peak.fetch_max(now, Ordering::Relaxed);
    }

    pub(crate) fn let_go(&self, bytes: u64) {
        self.0.blocks.fetch_sub(bytes, Ordering::Relaxed);
        self.0.gone.fetch_add(bytes, Ordering::Relaxed);
    }
}

impl Share {
    /// Makes it this big, if there is room, and never smaller.
    pub fn grow(&mut self, bytes: u64) -> Result<(), NoRoom> {
        let mut shares = lock(&self.of.0.shares);
        let more = bytes.saturating_sub(self.bytes);
        if more > 0 && *shares + more > self.of.most() {
            return Err(NoRoom(bytes));
        }
        *shares += more;
        self.bytes += more;
        Ok(())
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        *lock(&self.of.0.shares) -= self.bytes;
        self.of.0.gone.fetch_add(self.bytes, Ordering::Relaxed);
    }
}
