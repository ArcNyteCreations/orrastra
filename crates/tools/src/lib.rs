// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame around every tool. A tool is data: a command, and which of its numbers the hand moves in what way. All the rest is
//! here and the same for all: typed numbers, locks, round and fine steps, the arrows, cancel, one undo step, what is remembered
//! for the next time, the strip and the ring. Knows no window and no card: a test or a script has the same hand.

mod drag;
mod held;
mod ring;
mod strip;

use orrastra_core::Command;

pub use drag::{Drag, End, Guide, Hold, Input, Told};
pub use held::{Held, Let};
pub use ring::Ring;
pub use strip::{Control, Of, Strip, Turned};

/// A command that is used with the hand.
#[derive(Clone)]
pub struct Tool {
    /// Its name, help, icon and settings, and why it can't be used now, are the command's.
    pub command: &'static Command,
    /// What the hand moves, in this order: a click goes on to the next.
    pub numbers: Vec<Number>,
    /// Keys that turn a setting on while the tool runs, and which.
    pub keys: Vec<(&'static str, &'static str)>,
    /// Settings that are remembered for the next time. Never a length that the hand gave, a mirror or a pattern: these would
    /// come as a surprise.
    pub keeps: Vec<&'static str>,
}

/// A setting that the hand moves.
#[derive(Clone, Copy, Debug)]
pub struct Number {
    pub input: &'static str,
    pub follows: Follows,
    /// What it is before the hand did anything, when the tool wasn't told.
    pub from: f64,
}

/// How a number goes with the hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follows {
    /// Out of the held face, in meters.
    Out,
    /// Along one of the held axes, in meters.
    Along(usize),
    /// Both ways in the plane of the face, in meters along the first two held axes. Its setting has two numbers.
    Across,
    /// Degrees about the way out.
    Around,
    /// Meters away from the held place, as they look there.
    Away,
    /// The mouse wheel, by the step of the setting. The pointer doesn't move it.
    Wheel,
}

impl Follows {
    /// How many numbers the setting has.
    fn many(self) -> usize {
        if self == Follows::Across { 2 } else { 1 }
    }
}
