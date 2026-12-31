// SPDX-License-Identifier: GPL-3.0-or-later
//! How much memory and disk Orrastra may use, and what it uses now.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use orrastra_store::{Budget, Store, drive, memory, size};

use crate::{Desk, Folders, Job, Preferences, Urgency};

pub use orrastra_store::Use;

/// For every program that uses this crate. Results are large and come and go many times a second: the allocator of Windows gives each
/// back to the system and asks for it anew, and all workers wait for each other there. This one keeps some for the next, see
/// [`tidy`]. `.cargo/config.toml` says in which steps it gives memory out.
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

const GB: f64 = (1u64 << 30) as f64;

/// Half the memory of this PC, in GB. That much results may take until the person sets something else.
pub(crate) fn usual_memory() -> f64 {
    (memory() as f64 / GB / 2.0 * 4.0).round().max(2.0) / 4.0
}

/// How many bytes results may take in memory and on the disk. No more than the PC has: the preferences may come from another.
pub(crate) fn limits(of: &Preferences) -> [u64; 2] {
    let [hold, disk] = ["memory_limit", "disk_limit"].map(|id| (of.number(id) * GB) as u64);
    [hold.min(memory()), disk]
}

/// How many bytes of the graphics card's memory the 3D view may take. 0: what the card can spare.
pub(crate) fn card_limit(of: &Preferences) -> u64 {
    (of.number("card_limit") * GB) as u64
}

/// Where results stay for the next time.
pub(crate) fn results(folders: &Folders) -> PathBuf {
    folders.local.join("results")
}

/// A name for a folder that nobody has. Whoever makes it takes it away.
pub(crate) fn passing_folder() -> PathBuf {
    let mut chance = [0; 8];
    getrandom::fill(&mut chance).expect("every system we run on has a source of chance");
    std::env::temp_dir().join(format!("orrastra-{:016x}", u64::from_le_bytes(chance)))
}

/// Where results go. With folders they stay there for the next time. Without, they go when Orrastra ends.
pub(crate) fn open(folders: Option<&Folders>, preferences: &Preferences, most: Option<[u64; 2]>) -> Store {
    let results = folders.map(results).unwrap_or_else(passing_folder);
    let [hold, disk] = most.unwrap_or_else(|| limits(preferences));
    Store::new(results, folders.is_some(), &Budget::new(hold), disk, drive)
}

/// What the program holds of the memory of this PC, as the allocator knows it: with what is lost between the pieces and what it keeps
/// for the next one, and without the driver of the graphics card.
fn held() -> Option<u64> {
    let says = mimalloc::stats_json()?;
    let (_, says) = says.split_once("\"committed\"")?;
    let (_, says) = says.split_once("\"current\":")?;
    let digits = says.trim_start().split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse().ok()
}

/// Looks ten times a second what the program holds, so that the budget counts all of it and not only what blocks and shares know of.
/// `look` gives the results and what the steps to undo hold, which has a limit of its own, or nothing when it is over. And gives
/// memory that is free back to the system: soon after nothing more comes free, and before that each time that a small part of the
/// budget did or the limit is reached.
pub(crate) fn tidy(look: impl Fn() -> Option<(Store, u64)>) {
    const LOOKS: Duration = Duration::from_millis(100);
    let (mut last, mut tidied) = (0, 0);
    loop {
        std::thread::sleep(LOOKS);
        let Some((store, undo)) = look() else { return };
        let budget = store.budget();
        let own = || held().map(|held| held.saturating_sub(undo));
        let now = budget.gone();
        let is_full = || own().is_some_and(|own| own > budget.most());
        if now != tidied && (now == last || now - tidied > budget.most() / 8 || is_full()) {
            mimalloc::collect(true);
            tidied = now;
        }
        last = now;
        if let Some(own) = own() {
            budget.say_held(own);
            let _ = store.make_room(); // whoever makes the next block hears that the disk is full
        }
    }
}

impl Desk {
    /// What results, those who work on them and all else but the steps to undo use, and how much that may be.
    pub fn use_now(&self) -> Use {
        self.store().use_now()
    }

    /// What the steps to undo hold, and how much they may. It comes on top of the memory for results.
    pub fn undo_use(&self) -> [u64; 2] {
        let most = self.preferences().number("undo_memory") * GB;
        [self.history().bytes as u64, most as u64]
    }

    /// How many steps can be undone at most, and what they may hold together.
    pub(crate) fn undo_limits(&self) -> [usize; 2] {
        [
            self.preferences().number("undo_steps") as usize,
            self.undo_use()[1] as usize,
        ]
    }

    /// Has the limits of the newest preferences hold, if they are others than before. It waits until they rest for a moment, or
    /// a drag past little would empty the memory.
    pub(crate) fn follow_limits(&self, before: &Preferences) {
        self.card_memory().limit(card_limit(&self.preferences()));
        if limits(before) == limits(&self.preferences()) {
            return;
        }
        let (desk, told) = (self.clone(), self.clone());
        let work = move |job: &Arc<Job>| {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(10));
                job.check()?;
            }
            let [hold, disk] = limits(&desk.preferences());
            let fits = desk.store().limit(hold, disk);
            desk.jobs().look_again();
            fits
        };
        let after = move |did| {
            if let Err(e) = did {
                told.tell(&format!("{e:#}"), true);
            }
            told.wake();
        };
        let name = "Setting memory and disk";
        self.jobs().start("limits", name, Urgency::Hand, work, after);
    }

    /// Clears what is on the disk and not needed now.
    pub(crate) fn clear_cache(&self) {
        let (desk, store) = (self.clone(), self.store().clone());
        let work = move |_: &_| store.clear();
        self.jobs().start(
            "clear cache",
            "Clearing the cache",
            Urgency::Hand,
            work,
            move |did| match did {
                Ok(bytes) => desk.tell(
                    &format!("Cleared {}. What the open scene needs stays", size(bytes)),
                    false,
                ),
                Err(e) => desk.tell(&format!("{e:#}"), true),
            },
        );
    }
}
