// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame around every tool. A tool is data: a command, and which of its numbers the hand moves in what way. All the rest is
//! here and the same for all: typed numbers, locks, round and fine steps, the arrows, cancel, one undo step, what is remembered
//! for the next time, the strip and the ring. Knows no window and no card: a test or a script has the same hand.

mod drag;
mod gizmo;
mod held;
mod pick;
pub mod plane;
mod ring;
mod snap;
mod strip;
mod vectors;

use std::sync::{Arc, LazyLock};

use orrastra_core::{Command, command};

pub use drag::{Around, Drag, End, Guide, Hold, Input, Lock, Speaks, Told};
pub use gizmo::{Grip, Shown, TRANSFORM, grip_at, grips};
pub use held::{Held, Let};
pub use pick::PART_KEYS;
pub use ring::Ring;
pub use snap::{Found, Landing, Plane, Search, eye_in};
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
    /// What it makes is made at once and stays when the tool is given up, where it was made.
    pub leaves: bool,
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
    /// Three numbers, with the hand wherever it goes or along locked axes.
    Place,
    /// Degrees about three axes, of which one counts: the locked one, or that which points most toward the person.
    Turn,
    /// How many times the size along the three held axes.
    Times,
    /// The mouse wheel, by the step of the setting. The pointer doesn't move it.
    Wheel,
}

impl Follows {
    /// How many numbers the setting has.
    fn many(self) -> usize {
        match self {
            Follows::Place | Follows::Turn | Follows::Times => 3,
            Follows::Across => 2,
            _ => 1,
        }
    }
}

/// Every tool there is, in the order they are shown.
static TOOLS: LazyLock<Vec<Arc<Tool>>> = LazyLock::new(|| {
    let of_objects = |id: &str, follows: Follows, from: f64| Tool {
        command: command(id).expect("it is in the list"),
        numbers: vec![Number {
            input: "by",
            follows,
            from,
        }],
        keys: vec![],
        keeps: vec![],
        leaves: false,
    };
    let copies = |id: &str| {
        let mut tool = of_objects(id, Follows::Place, 0.0);
        tool.numbers.push(Number {
            input: "count",
            follows: Follows::Wheel,
            from: 1.0,
        });
        tool.leaves = true;
        tool
    };
    let all = [
        of_objects("move", Follows::Place, 0.0),
        of_objects("rotate", Follows::Turn, 0.0),
        of_objects("scale", Follows::Times, 1.0),
        of_objects("move_origin", Follows::Place, 0.0),
        of_objects("rotate_origin", Follows::Turn, 0.0),
        copies("duplicate"),
        copies("duplicate_linked"),
    ];
    all.map(Arc::new).into()
});

/// The tool that gives this command, if a hand can use it.
pub fn tool(id: &str) -> Option<Arc<Tool>> {
    TOOLS.iter().find(|t| t.command.id == id).cloned()
}
