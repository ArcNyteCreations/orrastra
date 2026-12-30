// SPDX-License-Identifier: GPL-3.0-or-later
//! When Orrastra has to close by itself, the person's work is put in a file. And losing the graphics card on purpose, to try
//! out what happens then.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use orrastra_core::State;
use orrastra_gpu::Card;

/// Saves the scene beside its file, or among the person's documents, under a name that is free. Their own file stays as they
/// saved it.
pub fn rescue(state: &State) -> Result<PathBuf> {
    let beside = state.file.as_deref().and_then(Path::parent).map(Path::to_owned);
    let home = std::env::home_dir().map(|h| {
        if h.join("Documents").is_dir() {
            h.join("Documents")
        } else {
            h
        }
    });
    let mut did = Err(anyhow::anyhow!("there is no folder for them"));
    for folder in [beside, home, Some(std::env::temp_dir())].into_iter().flatten() {
        let name = |i| match i {
            1 => format!("{}-rescued.orrastra", state.name()),
            _ => format!("{}-rescued-{i}.orrastra", state.name()),
        };
        let free = (1..).map(|i| folder.join(name(i))).find(|p| !p.exists());
        let path = free.expect("one is free");
        let how = orrastra_scene::How {
            from: state.file.as_deref(),
            older: 0,
        };
        did = orrastra_scene::save(&state.scene, &path, how).map(|()| path);
        if did.is_ok() {
            break;
        }
    }
    did
}

/// From `ORRASTRA_LOSE_CARD`, such as "3 1": the first card is lost after 3 seconds, the one after it 1 second later.
pub fn losses() -> impl Iterator<Item = Duration> + Send + 'static {
    let all = std::env::var("ORRASTRA_LOSE_CARD").unwrap_or_default();
    let all: Vec<_> = all.split_whitespace().filter_map(|s| s.parse().ok()).collect();
    all.into_iter().map(Duration::from_secs)
}

pub fn lose(card: &Arc<Card>, after: Duration) {
    let card = Arc::downgrade(card);
    std::thread::spawn(move || {
        std::thread::sleep(after);
        if let Some(card) = card.upgrade() {
            card.lose();
            eprintln!("the graphics card is lost on purpose");
        }
    });
}
