// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts: what runs them, and what they said.

pub(crate) mod data;
mod host;
mod log;
mod shared;
mod work;

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use orrastra_scene::{Map, Name, Value};

pub(crate) use data::{get_data, lacks, list_data, measure, sum, weigh, worked_out};
pub(crate) use host::{Host, Turn};
pub use host::{Running, wall_is_at};
pub use log::{Line, LineKind};
pub(crate) use work::Work;

use crate::{Desk, Who, lock};

/// Stands for a text, to know it again.
pub(crate) fn contents(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// What the console calls itself. It keeps its variables, and its lines get no heading.
pub const CONSOLE: &str = "Console";

/// Runs scripts, one at a time, and keeps what they and add-ons print.
#[derive(Clone)]
pub struct Python(Arc<Shared>);

struct Shared {
    host: Host,
    log: Mutex<log::Log>,
    wrong: Mutex<Option<Arc<Mistake>>>,
    hears: Mutex<Option<Sender<Line>>>,
}

/// Where the last script failed.
#[derive(Debug)]
pub struct Mistake {
    /// The script's name, or a file it uses.
    pub file: Name,
    /// The first is 1. 0 when nobody knows.
    pub line: usize,
    pub why: Name,
}

/// Something to run.
#[derive(Clone, Debug, Default)]
pub struct Script {
    pub name: String,
    pub code: String,
    /// With the variables of the console, which stay for the next one.
    pub kept: bool,
    /// What it finds in `sys.argv`, behind its name.
    pub given: Vec<String>,
    /// It runs because something happened, not because somebody said so.
    pub event: bool,
}

impl Python {
    pub(crate) fn new(memory: u64) -> Python {
        Python(Arc::new(Shared {
            host: Host::new("", memory, Value::Null),
            log: Mutex::default(),
            wrong: Mutex::default(),
            hears: Mutex::default(),
        }))
    }

    pub(crate) fn host(&self) -> &Host {
        &self.0.host
    }

    /// What runs now.
    pub fn running(&self) -> Option<Running> {
        self.0.host.running()
    }

    /// Everything that was printed: the lines that are kept, and how many there were before them.
    pub fn log(&self) -> (Vec<Line>, u64) {
        let log = lock(&self.0.log);
        (log.lines(), log.left_out)
    }

    /// All of it as one text.
    pub fn output(&self) -> String {
        let (lines, left_out) = self.log();
        let mut all = match left_out {
            0 => String::new(),
            many => format!("({many} older lines are gone)\n"),
        };
        for line in lines {
            all += &line.text;
            all.push('\n');
        }
        all
    }

    /// Another number means the log has changed.
    pub fn changes(&self) -> u64 {
        lock(&self.0.log).changes
    }

    pub fn mistake(&self) -> Option<Arc<Mistake>> {
        lock(&self.0.wrong).clone()
    }

    pub(crate) fn clear(&self, desk: &Desk) {
        lock(&self.0.log).clear();
        desk.wake();
    }

    /// Gives everything that is printed from now on, as it was: with its line breaks.
    pub fn hear(&self) -> Receiver<Line> {
        let (to, from) = channel();
        *lock(&self.0.hears) = Some(to);
        from
    }

    /// Ends what [`Python::hear`] gives.
    pub fn quiet(&self) {
        lock(&self.0.hears).take();
    }

    fn tell(&self, text: &str, kind: LineKind) {
        if let Some(to) = &*lock(&self.0.hears) {
            let _ = to.send(Line {
                text: text.into(),
                kind,
            }); // nobody has to listen on
        }
    }

    fn print(&self, desk: &Desk, text: &str, kind: LineKind) {
        lock(&self.0.log).print(text, kind);
        self.tell(text, kind);
        desk.wake();
    }

    pub(crate) fn say(&self, desk: &Desk, text: &str, kind: LineKind) {
        lock(&self.0.log).say(text, kind);
        self.tell(&format!("{text}\n"), kind);
        desk.wake();
    }

    /// Runs a script on a thread of its own. What it does to the scene is put in when it is done, as one step to undo; one
    /// that fails or is stopped leaves the scene as it was.
    pub(crate) fn run(&self, desk: &Desk, script: Script) {
        match self.0.host.take(&script.name) {
            None => desk.tell("A script is still running. Stop it first", true),
            Some(turn) => {
                let (python, desk) = (self.clone(), desk.clone());
                std::thread::spawn(move || python.do_it(&desk, &turn, script));
            }
        }
    }

    /// Runs it here and now, once what runs already is over. Tells whether it went well.
    pub fn wait(&self, desk: &Desk, script: Script) -> bool {
        while !desk.over() {
            if let Some(turn) = self.0.host.take(&script.name) {
                return self.do_it(desk, &turn, script);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn do_it(&self, desk: &Desk, turn: &Turn, script: Script) -> bool {
        if script.name == CONSOLE {
            let line = format!(">>> {}", script.code.trim_end().replace('\n', "\n... "));
            self.say(desk, &line, LineKind::Begin);
        }
        *lock(&self.0.wrong) = None;
        let what = [
            ("run", Value::from(&*script.code)),
            ("name", (&*script.name).into()),
            ("kept", script.kept.into()),
            (
                "argv",
                Value::List(script.given.iter().map(|a| (&**a).into()).collect()),
            ),
        ];
        let what = what.into_iter().map(|(n, v)| (n.into(), v)).collect();
        self.finish(desk, turn, what, &script.name, Who::Script, script.event)
    }

    /// Has a Python do something for the scene, puts that in, and writes down how it went.
    pub(crate) fn finish(&self, desk: &Desk, turn: &Turn, what: Map, name: &str, who: Who, event: bool) -> bool {
        let mut work = Work::new(desk, who, event);
        let did = work.run(turn, what);
        let took = turn.host().running().map_or(0.0, |r| r.since.elapsed().as_secs_f64());
        let wrote = work.wrote();
        let stopped = turn.host().stopped(); // also when the script caught it and went on to its end
        if stopped {
            work.stop_renders();
        }
        if stopped || !matches!(did, Ok(None)) {
            work.say_head();
        }
        let mut why = None;
        let good = match did {
            _ if stopped => {
                self.say(desk, &format!("Stopped after {took:.1} s"), LineKind::Bad);
                false
            }
            Ok(None) => match work.put(name, who) {
                Ok(()) => true,
                Err(e) => {
                    why = Some((format!("{e:#}"), String::new()));
                    false
                }
            },
            Ok(Some(failed)) => {
                let text = |name| failed.text(name).cloned().unwrap_or_default();
                *lock(&self.0.wrong) = Some(Arc::new(Mistake {
                    file: text("file"),
                    line: failed.get("line").and_then(Value::number).unwrap_or(0.0) as usize,
                    why: text("say"),
                }));
                why = Some((text("say").to_string(), text("trace").to_string()));
                false
            }
            Err(e) => {
                why = Some((format!("{e:#}"), String::new()));
                false
            }
        };
        if let Some((why, trace)) = why {
            self.say(desk, &why, LineKind::Bad);
            if !trace.is_empty() {
                self.say(desk, &trace, LineKind::Printed);
            }
            desk.tell(&format!("{name}: {}", why.lines().next().unwrap_or_default()), true);
        }
        if !good {
            let files = wrote
                .map(|w| format!(". It had saved {w}, and that stays"))
                .unwrap_or_default();
            self.say(desk, &format!("The scene is as it was{files}"), LineKind::Note);
        } else if name != CONSOLE && who == Who::Script {
            self.say(desk, &format!("Done in {took:.1} s"), LineKind::Note);
        }
        good
    }

    /// Asks the running script to stop, and ends its process when it has not after a second. Never waits.
    pub fn stop(&self) {
        self.0.host.stop();
    }

    /// Forgets the variables of the console.
    pub(crate) fn reset(&self) {
        self.0.host.end();
    }
}
