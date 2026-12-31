// SPDX-License-Identifier: GPL-3.0-or-later
//! How much memory and disk Orrastra may use, and what it uses now.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use orrastra_scene::{Map, Value};
use orrastra_store::{Budget, Store, drive, memory, size};

use crate::{Desk, Urgency, lock};

pub use orrastra_store::Use;

const GB: u64 = 1 << 30;
/// All steps to undo may hold this much, or a quarter of the memory where that is less. It comes on top of the memory for results.
const UNDO: u64 = GB;

/// In bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub memory: u64,
    pub disk: u64,
}

impl Limits {
    /// What can be asked for on this PC.
    pub const LEAST: Limits = Limits {
        memory: GB / 2,
        disk: GB,
    };

    pub fn most() -> Limits {
        Limits {
            memory: memory().max(Limits::LEAST.memory),
            disk: 100_000 * GB,
        }
    }

    /// Half the memory, and 100 GB of the disk.
    pub fn usual() -> Limits {
        Limits {
            memory: memory() / 2,
            disk: 100 * GB,
        }
        .possible()
    }

    fn possible(self) -> Limits {
        let (least, most) = (Limits::LEAST, Limits::most());
        Limits {
            memory: self.memory.clamp(least.memory, most.memory),
            disk: self.disk.clamp(least.disk, most.disk),
        }
    }

    /// The usual ones where nobody set others, or what is there can't be read.
    fn read(file: &Path) -> Limits {
        let usual = Limits::usual();
        let text = fs::read_to_string(file).unwrap_or_default();
        let Ok(Value::Map(set)) = Value::read(&text) else {
            return usual;
        };
        let gb = |name, usual| match set.get(name).and_then(Value::number) {
            Some(gb) if gb.is_finite() => (gb * GB as f64) as u64,
            _ => usual,
        };
        Limits {
            memory: gb("memory_gb", usual.memory),
            disk: gb("disk_gb", usual.disk),
        }
        .possible()
    }

    fn write(self, file: &Path) -> Result<()> {
        let all = [("memory_gb", self.memory), ("disk_gb", self.disk)];
        let gb = |(name, bytes): (&str, u64)| (name.into(), Value::from(bytes as f64 / GB as f64));
        let set: Map = all.map(gb).into_iter().collect();
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let new = file.with_extension("new");
        fs::write(&new, Value::Map(set).write_short())?;
        Ok(fs::rename(new, file)?)
    }
}

/// The limits, and the file they are kept in, if they are.
pub(crate) struct Memory {
    pub store: Store,
    limits: Mutex<Limits>,
    file: Option<PathBuf>,
}

impl Memory {
    /// With a folder results stay there for the next time. Without one they go when Orrastra ends.
    pub fn open(folder: Option<&Path>) -> Memory {
        let file = folder.map(|f| f.join("limits.json"));
        let limits = file.as_deref().map_or_else(Limits::usual, Limits::read);
        let results = folder.map(|f| f.join("results")).unwrap_or_else(|| {
            let mut chance = [0; 8];
            getrandom::fill(&mut chance).expect("every system we run on has a source of chance");
            std::env::temp_dir().join(format!("orrastra-{:016x}", u64::from_le_bytes(chance)))
        });
        Memory {
            store: Store::new(
                results,
                folder.is_some(),
                &Budget::new(limits.memory),
                limits.disk,
                drive,
            ),
            limits: Mutex::new(limits),
            file,
        }
    }

    pub fn undo(&self) -> u64 {
        UNDO.min(self.store.budget().most() / 4)
    }
}

impl Desk {
    /// What results and those who work on them use, and how much that may be.
    pub fn use_now(&self) -> Use {
        self.memory().store.use_now()
    }

    /// What the steps to undo hold, and how much they may.
    pub fn undo_use(&self) -> [u64; 2] {
        [self.history().bytes as u64, self.memory().undo()]
    }

    /// As they were set last. They hold a moment later.
    pub fn limits(&self) -> Limits {
        *lock(&self.memory().limits)
    }

    /// From now on, and the next time Orrastra starts.
    pub fn limit(&self, limits: Limits) {
        *lock(&self.memory().limits) = limits.possible();
        let (desk, told) = (self.clone(), self.clone());
        let work = move |_: &_| {
            static ONE: Mutex<()> = Mutex::new(());
            let _one = lock(&ONE);
            let (memory, limits) = (desk.memory(), desk.limits()); // the newest, whoever asked
            let fits = memory.store.limit(limits.memory, limits.disk);
            desk.jobs().look_again();
            if let Some(file) = &memory.file {
                limits
                    .write(file)
                    .context("The limits hold only until Orrastra closes")?;
            }
            fits
        };
        self.jobs().must("Setting memory and disk", work, move |did| {
            if let Err(e) = did {
                told.tell(&format!("{e:#}"), true);
            }
            told.wake();
        });
    }

    /// Clears what is on the disk and not needed now.
    pub(crate) fn clear_cache(&self) {
        let (desk, store) = (self.clone(), self.memory().store.clone());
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
