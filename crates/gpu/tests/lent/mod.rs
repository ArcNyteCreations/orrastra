// SPDX-License-Identifier: GPL-3.0-or-later
//! Cards that the tests of one program hand on to each other, for the tests of the view and of the window. A software driver takes
//! seconds to make the programs of a viewer, and nearly every such test makes one.

use std::ops::Deref;
use std::sync::{Arc, Mutex, PoisonError};

use orrastra_gpu::Card;

/// A card that nobody else has for as long as this is held. The next test gets it with the programs made on it.
pub struct Lent(Arc<Card>);

static FREE: Mutex<Vec<Arc<Card>>> = Mutex::new(vec![]);

pub fn card() -> Lent {
    let free = FREE.lock().unwrap_or_else(PoisonError::into_inner).pop();
    free.map_or_else(new_card, Lent)
}

/// One that no test had before, as a person has it after a card was lost.
pub fn new_card() -> Lent {
    let card = Card::open(None).expect("a Vulkan driver");
    card.reuse_programs();
    Lent(Arc::new(card))
}

impl Deref for Lent {
    type Target = Arc<Card>;

    fn deref(&self) -> &Arc<Card> {
        &self.0
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        // after a failed test nobody knows what is left on it
        if !std::thread::panicking() && !self.0.is_lost() {
            FREE.lock().unwrap_or_else(PoisonError::into_inner).push(self.0.clone());
        }
    }
}
