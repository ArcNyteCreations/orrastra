// SPDX-License-Identifier: GPL-3.0-or-later
//! The speed trial: what a hand does in the window, for how long, and how fast the window was meanwhile. The window
//! makes the mouse and the keys itself, through its toolkit's own way in, since only it knows where things are.

use std::fmt::Write;
use std::time::{Duration, Instant};

use crate::{Average, Clocks, PerformanceLog, Speeds, size};

/// What the hand does. With the storage hall or a scene of one's own, in the window's first size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The empty view is turned while the hall opens.
    Open,
    /// The node editor shows every node and is dragged round in circles.
    PanNodes,
    /// The view shows all of the hall and is turned.
    Turn,
    /// The same from nearby.
    Close,
    /// An object is picked, and a number of it dragged back and forth.
    Drag,
    /// An object is moved with the hand, in circles.
    Move,
    /// A number is typed, over and over, while the hall opens again in the background.
    Type,
    /// The view is turned while a script runs that never ends: `while True: pass`.
    Script,
    /// The script is stopped.
    Stop,
}

const PARTS: [(Part, &str, f32); 9] = [
    (Part::Open, "turn the view while the scene opens", 4.0),
    (Part::PanNodes, "pan over all nodes", 6.0),
    (Part::Turn, "turn the view of everything", 6.0),
    (Part::Close, "turn the view close up", 5.0),
    (Part::Drag, "drag a number", 5.0),
    (Part::Move, "move an object", 5.0),
    (Part::Type, "type while a scene opens", 4.0),
    (Part::Script, "turn the view beside an endless script", 5.0),
    (Part::Stop, "stop the script", 3.0),
];
/// Not counted: things settle after the change to the next part.
const FIRST: Duration = Duration::from_millis(500);

pub struct Trial {
    at: usize,
    /// When this part began. The first begins with the first picture, however long the program took until then.
    began: Option<Instant>,
    counts: bool,
    pictures: u32,
    report: String,
    /// How busy the PC was in each part.
    loads: String,
}

impl Trial {
    pub fn new() -> Trial {
        Trial {
            at: 0,
            began: None,
            counts: false,
            pictures: 0,
            report: "longest in ms:                               stop   gap between pictures   hand to picture   pictures/s\n".into(),
            loads: "in % (Orrastra's own):                       processor          card   workers     memory   card memory (its own)\n".into(),
        }
    }

    /// What to do now and how far it is, from 0 to 1. None at the end. Asked before each picture. A part whose work `goes_on`
    /// takes longer than planned, and goes beyond 1.
    pub fn now(&mut self, clocks: &mut Clocks, goes_on: bool, log: &PerformanceLog) -> Option<(Part, f32)> {
        let (part, name, seconds) = *PARTS.get(self.at)?;
        let began = *self.began.get_or_insert_with(Instant::now);
        let gone = began.elapsed();
        // while the hall opens, the first moment is what matters
        if !self.counts && (gone > FIRST || part == Part::Open) {
            clocks.take();
            (self.counts, self.pictures) = (true, 0);
        }
        self.pictures += 1;
        clocks.meter().doing(name);
        if gone.as_secs_f32() < seconds || goes_on {
            return Some((part, gone.as_secs_f32() / seconds));
        }
        let Speeds { stop, gap, lag } = clocks.take();
        let [stop, gap, lag] = [stop, gap, lag].map(|d| d.as_secs_f64() * 1000.0);
        let counted = gone.as_secs_f32() - if part == Part::Open { 0.0 } else { FIRST.as_secs_f32() };
        let each = self.pictures as f32 / counted;
        // a text takes it all
        let _ = if gap > 0.0 {
            writeln!(self.report, "{name:42} {stop:7.1} {gap:22.1} {lag:17.1} {each:12.0}")
        } else {
            writeln!(self.report, "{name:42} {stop:7.1}   no picture came")
        };
        // the first second that ended in this part began before it
        let load = log.between(began + Duration::from_secs(1), Instant::now());
        self.loads += &load.map_or(format!("{name:42}   not known\n"), |load| line(name, &load));
        (self.at, self.began, self.counts) = (self.at + 1, None, false);
        self.now(clocks, false, log)
    }

    /// The numbers so far, as a table.
    pub fn report(&self) -> String {
        format!("{}\n{}", self.report, self.loads)
    }
}

/// How busy the PC was in one part.
fn line(name: &str, Average { load, busy }: &Average) -> String {
    let card = |of: Option<f32>| of.map_or("?".into(), |p| format!("{p:.0}"));
    let held = |of: Option<u64>| of.map_or("?".into(), size);
    let processor = format!("{:.0} ({:.0})", load.processor, load.processor_ours);
    let cards = format!("{} ({})", card(load.card), card(load.card_ours));
    let memory = format!("{} ({})", held(load.card_memory), held(load.card_memory_ours));
    let ours = size(load.memory);
    format!("{name:42} {processor:>11} {cards:>13} {busy:>9.1} {ours:>10} {memory:>22}\n")
}

impl Default for Trial {
    fn default() -> Trial {
        Trial::new()
    }
}
