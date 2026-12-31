// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window says of simulations: how far the one is that runs, which frames are there, and what can be done with them.

use std::time::Duration;

use orrastra_core::{Args, Desk, Going, command};
use orrastra_nodes::BAKED;
use orrastra_scene::{Name, Scene, Value};
use orrastra_ui::{Color, Face, Rect, Ui, rect, theme as t};

use crate::Inside;
use crate::messages::time;
use crate::side::Line;

/// The frames of what runs together, or of one that is baked.
pub(crate) struct Simulation {
    /// The starts and ends in it.
    pub nodes: Vec<Name>,
    pub first: i64,
    /// Those that are there, from one to another.
    pub there: Vec<[i64; 2]>,
    /// An older Orrastra made some of them, whose simulations went another way.
    pub older: bool,
    pub baked: bool,
    /// It can't be simulated from this frame on.
    failed: Option<i64>,
    args: Args,
}

/// The simulations that the view shows. Goes through their frames, so it is for a job.
pub(crate) fn simulations(scene: &Scene, desk: &Desk) -> Vec<Simulation> {
    let one = |ends: &[Name], first, there, older, baked, failed| {
        let starts = ends.iter().flat_map(|end| scene.wires_in(end)).map(|wire| &wire.from);
        let starts = starts.filter(|node| scene.nodes().get(node).is_some_and(|n| *n.kind == *"sim_begin"));
        let mut nodes: Vec<Name> = ends.iter().chain(starts).cloned().collect();
        nodes.sort();
        nodes.dedup();
        let named = Value::List(ends.iter().map(|end| Value::Text(end.clone())).collect());
        Simulation {
            nodes,
            first,
            there,
            older,
            baked,
            failed,
            args: [("nodes".into(), named)].into_iter().collect(),
        }
    };
    let runs = desk.engine().runs_of("view").into_iter().map(|run| {
        let frames = desk.frames_of(&run);
        let failed = desk.engine().runs().failure(&run).map(|(frame, _)| frame);
        one(&run.parts, run.first, frames.there, frames.older, false, failed)
    });
    let ends = scene.nodes().iter().filter(|(_, node)| node.all().get(BAKED).is_some());
    let baked = ends.filter_map(|(end, node)| {
        let [first, last] = desk.frames_of_bake(node)?;
        Some(one(
            std::slice::from_ref(end),
            first,
            vec![[first, last]],
            false,
            true,
            None,
        ))
    });
    runs.chain(baked).collect()
}

impl Simulation {
    fn has(&self, frame: i64) -> bool {
        frame <= self.first
            || self.failed.is_some_and(|failed| frame >= failed)
            || self.there.iter().any(|[from, to]| (*from..=*to).contains(&frame))
    }

    fn color(&self) -> Color {
        match () {
            () if self.baked => t::VALUE,
            () if self.older => t::WARNING,
            () => t::CYAN,
        }
    }

    /// What is said under the name of its start and its end.
    pub fn lines(&self) -> Vec<Line<'_>> {
        let mut said = match &self.there[..] {
            _ if self.baked => format!("Baked, {}", frames(&self.there)),
            [] => "No frame is simulated yet".to_owned(),
            there => format!("Simulated: {}", frames(there)),
        };
        if self.older {
            said += ", some by an older Orrastra";
        }
        let does = if self.baked { "free_bake" } else { "bake_simulation" };
        let does = command(does).expect("it is one of ours");
        vec![Line::Note(said), Line::Tool(does, &self.args)]
    }
}

fn frames(all: &[[i64; 2]]) -> String {
    let one = |[from, to]: &[i64; 2]| {
        if from == to {
            format!("{from}")
        } else {
            format!("{from} to {to}")
        }
    };
    let more = if all.len() > 3 { " and more" } else { "" };
    let all: Vec<String> = all.iter().take(3).map(one).collect();
    let word = if all.len() == 1 && !all[0].contains(' ') {
        "frame"
    } else {
        "frames"
    };
    format!("{word} {}{more}", all.join(", "))
}

impl Inside {
    /// Whether what is told is of the scene that is open now. Until then nobody knows if anything in it has to be simulated, so
    /// playing does not begin. An undo can go back to before the first version that was here.
    pub(crate) fn knows_simulations(&self) -> bool {
        let version = self.told.get().version;
        version >= self.clock.since || version == self.now.version
    }

    /// Playing goes no further than to the first frame that is not simulated yet, which asks for that one, and on as they come. When a
    /// person stopped simulating or it failed, none come.
    pub(crate) fn as_far_as_simulated(&self, frame: f64) -> f64 {
        if self.desk.simulating().stopped {
            return frame;
        }
        let told = self.told.get();
        let first = self.now.scene.frames()[0];
        let mut to = frame;
        while to > first && !told.simulations.iter().all(|s| s.baked || s.has(to.floor() as i64 - 1)) {
            to -= 1.0;
        }
        to
    }

    /// Which frames are there: a line for each simulation, at the bottom of the bar for time.
    pub(crate) fn simulated_frames(&self, ui: &mut Ui, r: Rect, x: impl Fn(f64) -> f32) {
        const LINE: f32 = 3.0;
        const MOST: usize = 4;
        let told = self.told.get();
        for (i, one) in told.simulations.iter().take(MOST).enumerate() {
            let y = r.bottom() - LINE * (i + 1) as f32;
            for [from, to] in &one.there {
                let (from, to) = (x(*from as f64), x(*to as f64 + 1.0).min(r.right()));
                ui.fill(rect(from, y, (to - from).max(1.0), LINE - 1.0), one.color(), 0.0);
            }
        }
    }

    /// In the bar at the bottom: what is simulated now, with a way to stop it. Says whether there is anything.
    pub(crate) fn simulating_now(&mut self, ui: &mut Ui, left: &mut Rect) -> bool {
        let going = self.desk.simulating();
        match going.now {
            Some(now) if now.since.elapsed() > Duration::from_millis(300) || now.frame.is_some() => {
                // before the text, which gets longer and shorter with every frame: a button that moves can't be clicked
                self.tool_button(ui, left.left(28.0).center(26.0, 26.0), "stop_simulating", "cancel");
                self.busy_mark(ui, left, &said(&now), t::CYAN);
            }
            None if going.stopped && self.told.get().waits_for_frames => {
                ui.label(
                    left.left(130.0),
                    "Simulating is stopped",
                    Face::Plain,
                    t::SMALL,
                    t::TEXT_SOFT,
                );
                self.tool_button(ui, left.left(28.0).center(26.0, 26.0), "simulate", "play");
            }
            _ => return false,
        }
        left.left(10.0);
        true
    }
}

/// Simulating Balls  frame 34 of 240  12 s
fn said(now: &Going) -> String {
    let at = now
        .frame
        .map_or(String::new(), |frame| format!("  frame {frame} of {}", now.run.last()));
    format!("{}{at}  {}", name(now), time(now.since.elapsed()))
}

pub(crate) fn name(now: &Going) -> String {
    let does = if now.bakes { "Baking" } else { "Simulating" };
    now.title
        .as_ref()
        .map_or(does.to_owned(), |title| format!("{does} {title}"))
}
