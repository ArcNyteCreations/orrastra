// SPDX-License-Identifier: GPL-3.0-or-later
//! Losing the graphics card on purpose, to try out what happens then.

use std::sync::Arc;
use std::time::Duration;

use orrastra_gpu::Card;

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
