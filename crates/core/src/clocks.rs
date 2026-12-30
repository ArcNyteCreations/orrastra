// SPDX-License-Identifier: GPL-3.0-or-later
//! The three clocks a window is judged by, the same for every toolkit: how long it stands still, how long between two
//! pictures while something moves, and how long from the hand to the picture that shows it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::Pulse;

/// The worst of each since the last look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Speeds {
    pub stop: Duration,
    pub gap: Duration,
    pub lag: Duration,
}

#[derive(Clone)]
struct Asked {
    /// When the first thing happened that this picture shows.
    why: Instant,
    /// The same for a key or the mouse.
    hand: Option<Instant>,
}

/// Belongs to the window's thread.
pub struct Clocks {
    pulse: Pulse,
    next: Option<Asked>,
    drawing: VecDeque<Asked>,
    last: Option<Instant>,
    worst: Speeds,
}

impl Clocks {
    /// `ask` wakes the window's thread the way its toolkit does; it then calls [`Clocks::beat`].
    pub fn start(ask: impl Fn() + Send + 'static) -> Clocks {
        Clocks {
            pulse: Pulse::start(ask),
            next: None,
            drawing: VecDeque::new(),
            last: None,
            worst: Speeds::default(),
        }
    }

    pub fn beat(&self) {
        self.pulse.beat();
    }

    /// Something happened that needs a new picture.
    pub fn happened(&mut self, by_hand: bool) {
        let now = Instant::now();
        let next = self.next.get_or_insert(Asked { why: now, hand: None });
        if by_hand {
            next.hand.get_or_insert(now);
        }
    }

    /// A picture of everything so far goes to be drawn. Every one of these is shown in the end.
    pub fn sent(&mut self) {
        let now = Instant::now();
        self.drawing
            .push_back(self.next.take().unwrap_or(Asked { why: now, hand: None }));
    }

    /// The card finished the oldest picture that was sent, at `at`. The screen adds up to one refresh to that, which no window
    /// can see.
    pub fn shown(&mut self, at: Instant) {
        let Some(asked) = self.drawing.pop_front() else { return };
        // The person has waited since the last picture, or since there was a reason for a new one.
        let from = self.last.map_or(asked.why, |l| l.max(asked.why));
        self.worst.gap = self.worst.gap.max(at.saturating_duration_since(from));
        if let Some(hand) = asked.hand {
            self.worst.lag = self.worst.lag.max(at.saturating_duration_since(hand));
        }
        if self.last.is_none() {
            // The window has only now appeared: nobody waited for an answer in it before.
            self.drawing
                .iter_mut()
                .chain(&mut self.next)
                .for_each(|a| a.hand = None);
        }
        self.last = Some(at);
    }

    /// Whether a picture was ever shown. Until then the program still starts, which no trial is about.
    pub fn started(&self) -> bool {
        self.last.is_some()
    }

    /// The worst since the last call.
    pub fn take(&mut self) -> Speeds {
        Speeds {
            stop: self.pulse.longest(),
            ..std::mem::take(&mut self.worst)
        }
    }
}

impl Drop for Clocks {
    fn drop(&mut self) {
        self.pulse.stop();
    }
}
