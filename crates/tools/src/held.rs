// SPDX-License-Identifier: GPL-3.0-or-later
//! A key that is tapped switches, one that is held lends. Which it was shows only when it is let go of.

/// Held longer than this it is lent, also when nothing was done with it.
const TAP: f64 = 0.3; // seconds

/// A key that went down.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    since: f64,
    used: bool,
}

/// What a key was when it was let go of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Let {
    /// What it switched on stays.
    Tapped,
    /// What it switched on goes off again.
    Lent,
}

impl Held {
    pub fn down(now: f64) -> Held {
        Held {
            since: now,
            used: false,
        }
    }

    /// Something was done while it is down.
    pub fn used(&mut self) {
        self.used = true;
    }

    pub fn let_go(self, now: f64) -> Let {
        if self.used || now - self.since > TAP {
            Let::Lent
        } else {
            Let::Tapped
        }
    }
}
