// SPDX-License-Identifier: GPL-3.0-or-later
//! Losing the graphics card on purpose, to try out what happens then.

use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use orrastra_gpu::Card;

/// When a card is lost.
pub enum When {
    After(Duration),
    /// Once this file is there.
    Asked(PathBuf),
}

/// From `ORRASTRA_LOSE_CARD`, such as "3 1": the first card is lost 3 seconds after its first picture, the one after it 1 second after
/// its own. The path of a file in place of a number waits for that file.
pub fn losses() -> impl Iterator<Item = When> + Send + 'static {
    let all = std::env::var("ORRASTRA_LOSE_CARD").unwrap_or_default();
    let one = |word: &str| match word.parse() {
        Ok(seconds) => When::After(Duration::from_secs(seconds)),
        Err(_) => When::Asked(word.into()),
    };
    all.split_whitespace().map(one).collect::<Vec<_>>().into_iter()
}

/// One loss to come, of one card.
pub struct Loss {
    card: Weak<Card>,
    when: Option<When>,
    drawn: bool,
}

impl Loss {
    pub fn new(card: &Arc<Card>, when: When) -> Loss {
        Loss {
            card: Arc::downgrade(card),
            when: Some(when),
            drawn: false,
        }
    }

    /// To be told before each picture. The wait begins with the second one: the card is done with the first then. A card that is
    /// lost before it has shown anything counts as the one before still being away, so on a slow machine the third loss would not
    /// count, and Orrastra would go on. True once there is nothing left to tell.
    pub fn drawing(&mut self) -> bool {
        if !std::mem::replace(&mut self.drawn, true) {
            return false;
        }
        if let Some(when) = self.when.take() {
            lose(self.card.clone(), when);
        }
        true
    }
}

fn lose(card: Weak<Card>, when: When) {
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
