// SPDX-License-Identifier: GPL-3.0-or-later
//! Losing the graphics card on purpose, to try out what happens then.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use orrastra_gpu::Card;

/// When a card is lost.
pub enum When {
    After(Duration),
    /// Once this file is there.
    Asked(PathBuf),
}

/// From `ORRASTRA_LOSE_CARD`, such as "3 1": the first card is lost after 3 seconds, the one after it 1 second later. The path of a
/// file in place of a number waits for that file.
pub fn losses() -> impl Iterator<Item = When> + Send + 'static {
    let all = std::env::var("ORRASTRA_LOSE_CARD").unwrap_or_default();
    let one = |word: &str| match word.parse() {
        Ok(seconds) => When::After(Duration::from_secs(seconds)),
        Err(_) => When::Asked(word.into()),
    };
    all.split_whitespace().map(one).collect::<Vec<_>>().into_iter()
}

pub fn lose(card: &Arc<Card>, when: When) {
    let card = Arc::downgrade(card);
    std::thread::spawn(move || {
        match when {
            When::After(long) => std::thread::sleep(long),
            When::Asked(file) => {
                while !file.exists() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        if let Some(card) = card.upgrade() {
            card.lose();
            eprintln!("the graphics card is lost on purpose");
        }
    });
}
