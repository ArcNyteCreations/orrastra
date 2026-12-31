// SPDX-License-Identifier: GPL-3.0-or-later
//! The ring: up to eight commands around the pointer, always in the same places, so the hand learns the way. What was used last
//! is in a row of its own, and never moves the eight.

/// As many as fit in the row.
const LAST: usize = 6;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ring {
    /// Commands by their ids: up first, then round to the right.
    pub places: [Option<&'static str>; 8],
    /// The newest first.
    pub last: Vec<&'static str>,
}

impl Ring {
    /// Which place the pointer has gone toward from the middle, `y` up. None when it hasn't gone `far`, or nothing is there.
    pub fn toward(&self, [x, y]: [f64; 2], far: f64) -> Option<usize> {
        if x.hypot(y) < far {
            return None;
        }
        let turn = x.atan2(y) / std::f64::consts::FRAC_PI_4;
        let place = (turn.round() as i32).rem_euclid(8) as usize;
        self.places[place].map(|_| place)
    }

    pub fn used(&mut self, command: &'static str) {
        self.last.retain(|c| *c != command);
        self.last.insert(0, command);
        self.last.truncate(LAST);
    }
}
