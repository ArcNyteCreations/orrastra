// SPDX-License-Identifier: GPL-3.0-or-later
//! The speed trial: what a hand does in the window, for how long, and how fast the window was meanwhile. The window
//! makes the mouse and the keys itself, through its toolkit's own way in, since only it knows where things are.

use std::fmt::Write;
use std::sync::LazyLock;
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
    /// The practice panel opens with so many cuts, crowded or not.
    Panel(usize, bool),
    /// Something is done to it, seen from there.
    Cut(Cutting, From),
}

/// What the hand does to the practice panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cutting {
    /// A cut is drawn, and given up in the end.
    Small,
    Big,
    /// The view is turned.
    Turn,
    /// A number of a cut that is there is dragged.
    Old,
}

/// Where the panel is looked at from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Whole,
    Close,
    /// Along its top: there a ray has the longest way to go.
    Flat,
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

/// The cases of the cutting trial: 57, and the openings between them.
static CUTTING: LazyLock<Vec<(Part, String, f32)>> = LazyLock::new(|| {
    let mut all = vec![];
    for (many, crowded) in [(0, false), (10, false), (25, false), (50, false), (50, true)] {
        let on = if crowded {
            "50 crowded cuts".to_owned()
        } else {
            format!("{many} cuts")
        };
        all.push((Part::Panel(many, crowded), format!("open {on}"), 1.5));
        for (from, place) in [(From::Whole, "whole"), (From::Close, "close"), (From::Flat, "flat")] {
            for (does, what) in [
                (Cutting::Small, "draw a new cut"),
                (Cutting::Big, "draw a big one"),
                (Cutting::Turn, "turn the view"),
                (Cutting::Old, "change an old one"),
            ] {
                if does != Cutting::Old || many > 0 {
                    all.push((Part::Cut(does, from), format!("{on}, {place}, {what}"), 2.0));
                }
            }
        }
    }
    all
});

/// The longest a cut may trail behind the hand and still feel held by it, in milliseconds: usually, and in 99 of 100 pictures. The
/// screen adds its own.
const HELD: [f64; 2] = [25.0, 1000.0 / 30.0];

/// Not counted: things settle after the change to the next part.
const FIRST: Duration = Duration::from_millis(500);

pub struct Trial {
    parts: Vec<(Part, &'static str, f32)>,
    /// Cases that the picture came too late in, or where nothing moved. None in the trial of the whole window.
    missed: Option<u32>,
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
            parts: PARTS.to_vec(),
            missed: None,
            at: 0,
            began: None,
            counts: false,
            pictures: 0,
            report: "longest in ms:                               stop   gap between pictures   hand to picture   pictures/s\n".into(),
            loads: "in % (Orrastra's own):                       processor          card   workers     memory   card memory (its own)\n".into(),
        }
    }

    /// How well a cut follows the hand, on a part with more and more cuts.
    pub fn of_cutting() -> Trial {
        Trial {
            parts: CUTTING
                .iter()
                .map(|(part, name, long)| (*part, &**name, *long))
                .collect(),
            missed: Some(0),
            report:
                "from the hand to the picture in ms:          middle   99 of 100    worst   longest stop   pictures/s\n"
                    .into(),
            ..Trial::new()
        }
    }

    /// What to do now and how far it is, from 0 to 1. None at the end. Asked before each picture. A part whose work `goes_on`
    /// takes longer than planned, and goes beyond 1. `moved`: what the part is about changed meanwhile.
    pub fn now(
        &mut self,
        clocks: &mut Clocks,
        goes_on: bool,
        moved: bool,
        log: &PerformanceLog,
    ) -> Option<(Part, f32)> {
        let (part, name, seconds) = *self.parts.get(self.at)?;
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
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let [middle, most] = clocks.waits().map(ms);
        let Speeds { stop, gap, lag } = clocks.take();
        let [stop, gap, lag] = [stop, gap, lag].map(ms);
        let counted = gone.as_secs_f32() - if part == Part::Open { 0.0 } else { FIRST.as_secs_f32() };
        let each = self.pictures as f32 / counted;
        // a text takes it all
        let _ = if matches!(part, Part::Panel(..)) {
            Ok(())
        } else if let Some(missed) = &mut self.missed {
            let held = lag > 0.0 && middle < HELD[0] && most < HELD[1];
            let how = match (moved, held) {
                (false, _) => "NOTHING MOVED",
                (_, true) => "keeps up",
                _ => "TOO SLOW",
            };
            *missed += u32::from(how != "keeps up");
            writeln!(
                self.report,
                "{name:42} {middle:8.1} {most:11.1} {lag:8.1} {stop:14.1} {each:12.0}   {how}"
            )
        } else if gap > 0.0 {
            writeln!(self.report, "{name:42} {stop:7.1} {gap:22.1} {lag:17.1} {each:12.0}")
        } else {
            writeln!(self.report, "{name:42} {stop:7.1}   no picture came")
        };
        // the first second that ended in this part began before it
        let load = log.between(began + Duration::from_secs(1), Instant::now());
        self.loads += &load.map_or(format!("{name:42}   not known\n"), |load| line(name, &load));
        (self.at, self.began, self.counts) = (self.at + 1, None, false);
        self.now(clocks, false, false, log)
    }

    /// The numbers so far, as a table.
    pub fn report(&self) -> String {
        let how = match self.missed {
            Some(0) => "Every case keeps up with the hand.\n".to_owned(),
            Some(n) => format!("{n} cases don't keep up with the hand.\n"),
            None => String::new(),
        };
        format!("{}{how}\n{}", self.report, self.loads)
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
