// SPDX-License-Identifier: GPL-3.0-or-later
//! The performance log: once a second, how busy processor, card, memory and disk were, how fast the window was, what was being
//! worked on, and why the processor had nothing to do when it had not. So a slow moment can be explained afterwards.
//!
//! It is written to a file that stays on this PC. What gets into it are numbers and names that are part of the program, such as
//! those of tools and node types. Names of files, objects and scripts never do: the types here have no place for them.

mod file;
mod load;

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use orrastra_jobs::Worked;

use crate::clocks::{WindowMeter, WindowSecond};
use crate::{Desk, lock};
use file::{Run, Writer};
use load::Gauges;
pub use load::Load;
pub(crate) use load::clock;

const EVERY: Duration = Duration::from_secs(1);
/// While nothing happens, only so often is something written.
const RESTING: Duration = Duration::from_secs(60);
/// How many seconds are kept in memory, for reports.
const KEPT: usize = 3600;
/// A window that stands still for longer is a slow moment.
const SLOW: Duration = Duration::from_millis(100);
const HEAD: &str = "time,seconds,pictures,stop ms,picture gap ms,hand to picture ms,processor %,processor Orrastra %,\
                    card %,card Orrastra %,card ms for pictures,\
                    million paths/s,million rays/s,card ms for renders,longest render work ms,render waited for card ms,\
                    paths in line,slow rays in line,memory MB,memory free MB,card memory MB,\
                    card memory Orrastra MB,read MB/s,written MB/s,workers busy,workers,work waiting,log ms,why idle,doing";

/// One second.
struct Second {
    at: Instant,
    /// The time of day, and seconds since the start.
    clock: [u32; 6],
    since: f32,
    long: f32,
    load: Load,
    window: WindowSecond,
    rendered: Rendered,
    worked: Worked,
    threads: usize,
    ran: BTreeMap<&'static str, (u32, Duration)>,
    script: bool,
    simulates: bool,
    /// What it took to find all this out.
    cost: Duration,
}

/// What a render did on the card in a while.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rendered {
    /// Paths that came to their end, and all rays that were followed for them.
    pub paths: u64,
    pub rays: u64,
    /// Works, and what they took on the card, all together and the longest, in milliseconds.
    pub works: u32,
    pub took: f32,
    pub longest: f32,
    /// How long the render had to wait until the card took its next work, in milliseconds: while it does, the card has enough to do.
    pub waited: f32,
    /// How much was in line for the next work when last seen: paths, and rays that take long.
    pub ready: u32,
    pub slow: u32,
}

/// How busy the PC was over a while, and the most memory that was held.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Average {
    pub load: Load,
    /// Workers that had something to do.
    pub busy: f32,
}

#[derive(Default)]
pub struct PerformanceLog {
    seconds: Mutex<VecDeque<Second>>,
    /// About this PC, one line each. Every file has them.
    facts: Mutex<Vec<String>>,
    card: Mutex<Option<[u8; 8]>>,
    rendered: Mutex<Rendered>,
    /// The process that broke last time, if one did, and the end of its file.
    broke: Mutex<Option<u32>>,
    before: Mutex<String>,
    over: Mutex<bool>,
    ends: Condvar,
    /// Breaks off when the last line is written.
    written: Mutex<Option<Receiver<()>>>,
}

impl Desk {
    /// Begins the performance log, on a thread of its own. It ends with [`Desk::close`]. `window` is there where one is open.
    pub fn log_performance(&self, window: Option<WindowMeter>) {
        let desk = self.clone();
        let log = self.performance();
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let memory = orrastra_store::size(orrastra_store::memory());
        log.fact(&format!("Orrastra {}", env!("CARGO_PKG_VERSION")));
        log.fact(&format!("{} {}", std::env::consts::OS, std::env::consts::ARCH));
        log.fact(&format!("{cores} processors, {memory} of memory"));
        let (to, written) = channel::<()>();
        let run = move || {
            let _to = to;
            keep(&desk, window.as_ref());
        };
        *lock(&log.written) = Some(written);
        // without it nothing is missing that a person needs for their work
        let _ = std::thread::Builder::new().name("performance log".into()).spawn(run);
    }
}

fn keep(desk: &Desk, window: Option<&WindowMeter>) {
    let log = desk.performance();
    let folder = desk.folders().map(|f| f.local.join("performance"));
    let broke = *lock(&log.broke);
    if let (Some(folder), Some(process)) = (&folder, broke) {
        *lock(&log.before) = file::last_lines(folder, process).unwrap_or_default();
    }
    let run = if window.is_some() { Run::Window } else { Run::Script };
    let mut writer = folder.map(|f| Writer::new(f, run));
    let mut gauges = Gauges::new();
    let (began, mut last, mut written) = (Instant::now(), Instant::now(), None::<Instant>);
    loop {
        let over = lock(&log.over);
        let waited = log.ends.wait_timeout_while(over, EVERY, |over| !*over);
        let over = *waited.unwrap_or_else(PoisonError::into_inner).0;
        let asked = Instant::now();
        let card = *lock(&log.card); // not held while Windows is asked, which can take a while
        let load = gauges.look(card);
        let now = Instant::now();
        let second = Second {
            at: now,
            clock: load::clock(),
            since: (now - began).as_secs_f32(),
            long: (now - std::mem::replace(&mut last, now)).as_secs_f32().max(0.001),
            load,
            window: window.map(WindowMeter::take).unwrap_or_default(),
            rendered: std::mem::take(&mut *lock(&log.rendered)),
            worked: desk.jobs().worked(),
            threads: desk.jobs().threads(),
            ran: desk.ran(),
            script: desk.python().running().is_some(),
            simulates: desk.simulating().now.is_some(),
            cost: asked.elapsed(),
        };
        let due = written.is_none_or(|w| w.elapsed() >= RESTING) || second.busy();
        if let Some(writer) = writer
            .as_mut()
            .filter(|_| due && desk.preferences().is("performance_log"))
        {
            written = Some(now);
            let facts = lock(&log.facts).clone();
            // a full disk is told by those whose files matter
            let _ = writer.add(now - began, &facts, &second.line());
        }
        let mut seconds = lock(&log.seconds);
        seconds.push_back(second);
        if seconds.len() > KEPT {
            seconds.pop_front();
        }
        if over {
            return;
        }
    }
}

impl PerformanceLog {
    /// Something about this PC or this run, for its file. Nothing that names what is the person's.
    pub fn fact(&self, what: &str) {
        lock(&self.facts).push(what.into());
    }

    /// The card that draws: its name and driver, and the number Windows has for it.
    pub fn draws_on(&self, name: &str, driver: &str, number: Option<[u8; 8]>) {
        self.fact(&format!("Draws on {name}, {driver}"));
        *lock(&self.card) = number;
    }

    /// What a render did since it last told.
    pub fn rendered(&self, more: Rendered) {
        let mut all = lock(&self.rendered);
        *all = Rendered {
            paths: all.paths + more.paths,
            rays: all.rays + more.rays,
            works: all.works + more.works,
            took: all.took + more.took,
            longest: all.longest.max(more.longest),
            waited: all.waited + more.waited,
            ready: more.ready,
            slow: more.slow,
        };
    }

    /// The process in which Orrastra broke last time, for [`PerformanceLog::before`]. To be said before the log begins.
    pub fn broke_in(&self, process: u32) {
        *lock(&self.broke) = Some(process);
    }

    /// Writes the last line and waits for it, though not long: no program stays open for its log.
    pub(crate) fn end(&self) {
        *lock(&self.over) = true;
        self.ends.notify_all();
        let written = lock(&self.written).take();
        let _ = written.map(|w| w.recv_timeout(Duration::from_secs(2)));
    }

    /// The newest second. `None` before the first is over.
    pub fn now(&self) -> Option<Average> {
        lock(&self.seconds).back().map(|s| s.average())
    }

    /// Of the seconds that ended between these.
    pub fn between(&self, from: Instant, to: Instant) -> Option<Average> {
        let all = lock(&self.seconds);
        let these: Vec<Average> = all
            .iter()
            .filter(|s| s.at > from && s.at <= to)
            .map(Second::average)
            .collect();
        average(&these)
    }

    /// For a report: the slow moments of the last hour, and the last minute.
    pub fn text(&self) -> String {
        let all = lock(&self.seconds);
        let mut slow: Vec<&Second> = all.iter().filter(|s| s.slow() > SLOW).collect();
        slow.sort_by_key(|s| std::cmp::Reverse(s.slow()));
        slow.truncate(20);
        slow.sort_by_key(|s| s.at);
        let lines = |some: Vec<&Second>| some.into_iter().map(Second::line).collect::<String>();
        let last = lines(all.iter().skip(all.len().saturating_sub(60)).collect());
        let slow = match lines(slow) {
            none if none.is_empty() => "none\n".into(),
            slow => slow,
        };
        format!("{HEAD}\n\nSlow moments of the last hour:\n{slow}\nThe last minute:\n{last}")
    }

    /// The last minute of the run that broke. Empty where none did.
    pub fn before(&self) -> String {
        lock(&self.before).clone()
    }
}

fn average(these: &[Average]) -> Option<Average> {
    let count = these.len() as f32;
    if these.is_empty() {
        return None;
    }
    let mean = |of: &dyn Fn(&Average) -> f32| these.iter().map(of).sum::<f32>() / count;
    let known = |of: &dyn Fn(&Load) -> Option<f32>| {
        let all: Vec<f32> = these.iter().filter_map(|a| of(&a.load)).collect();
        (!all.is_empty()).then(|| all.iter().sum::<f32>() / all.len() as f32)
    };
    let each = |of: &dyn Fn(&Load) -> u64| these.iter().map(|a| of(&a.load)).sum::<u64>() / these.len() as u64;
    let most = |of: &dyn Fn(&Load) -> Option<u64>| these.iter().filter_map(|a| of(&a.load)).max();
    Some(Average {
        busy: mean(&|a| a.busy),
        load: Load {
            processor: mean(&|a| a.load.processor),
            processor_ours: mean(&|a| a.load.processor_ours),
            card: known(&|l| l.card),
            card_ours: known(&|l| l.card_ours),
            memory: most(&|l| Some(l.memory)).unwrap_or(0),
            memory_free: these.iter().map(|a| a.load.memory_free).min().unwrap_or(0),
            card_memory: most(&|l| l.card_memory),
            card_memory_ours: most(&|l| l.card_memory_ours),
            read: each(&|l| l.read),
            written: each(&|l| l.written),
        },
    })
}

impl Second {
    fn average(&self) -> Average {
        Average {
            load: self.load,
            busy: self.workers(),
        }
    }

    /// How many workers had something to do.
    fn workers(&self) -> f32 {
        let all: Duration = self.worked.kinds.iter().map(|k| k.1).sum();
        all.as_secs_f32() / self.long
    }

    fn slow(&self) -> Duration {
        self.window.speeds.stop.max(self.window.speeds.gap)
    }

    fn busy(&self) -> bool {
        self.window.pictures > 0
            || self.rendered.works > 0
            || self.workers() > 0.02
            || !self.ran.is_empty()
            || self.script
            || self.simulates
            || self.window.speeds.stop > SLOW
            || self.load.processor_ours * self.threads as f32 > 20.0 // a fifth of one processor
    }

    /// Why there is work and the processor is not busy, as far as it can be seen.
    fn why_idle(&self) -> String {
        let (busy, threads) = (self.workers(), self.threads as f32);
        let (render, second) = (&self.rendered, self.long * 1000.0);
        if render.works > 0 && render.took < 0.5 * second {
            let part = 100.0 * render.took / second;
            let why = match render.waited > 0.5 * second {
                true => "something else had the card",
                false => "it gave the card too little or only began or ended in this second",
            };
            return format!("the render had the card for {part:.0} % of the time: {why}");
        }
        // short work between pictures is no reason for more, and with a busy card the PC is not idle
        let card = self.load.card.unwrap_or(0.0);
        if busy < 0.9 || self.load.processor > 75.0 || card > 75.0 {
            return String::new();
        }
        let used = self.load.processor_ours / 100.0 * (threads + 1.0);
        if used < busy * 0.5 {
            return match self.load.read + self.load.written > 50 << 20 {
                true => "the work waits for the disk".into(),
                false => "the work itself waits: for the disk or the card or each other".into(),
            };
        }
        if self.worked.no_room > 0 {
            return "work waits for memory".into();
        }
        match busy < threads * 0.75 {
            true => format!("only {busy:.1} of {threads} workers have something to do"),
            false => String::new(),
        }
    }

    fn doing(&self) -> String {
        let mut all: Vec<String> = self.window.doing.iter().map(|d| d.to_string()).collect();
        if self.script {
            all.push("a script runs".into());
        }
        if self.simulates {
            all.push("simulating, in a process of its own".into());
        }
        for (id, (times, longest)) in &self.ran {
            all.push(format!("{id} x{times} {:.1} ms", longest.as_secs_f64() * 1000.0));
        }
        for (kind, took) in self.worked.kinds.iter().take(8) {
            let took = took.as_secs_f64();
            if took >= 0.001 {
                all.push(format!("{kind} {took:.3} s"));
            }
        }
        let mut parts = self.window.parts.clone();
        parts.sort_by_key(|p| std::cmp::Reverse(p.2));
        for (part, times, took, most) in parts.iter().take(4) {
            let [each, most] = [*took / (*times).max(1), *most].map(|d| d.as_secs_f64() * 1000.0);
            if most >= 0.1 {
                all.push(format!("window: {part} {each:.1} ms each (at most {most:.1})"));
            }
        }
        let mut card = self.window.card.clone();
        card.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (part, took) in card.iter().take(4).filter(|c| c.1 >= 0.1) {
            all.push(format!("card: {part} {took:.1} ms"));
        }
        all.join("; ")
    }

    /// As it is in the file.
    fn line(&self) -> String {
        let ms = |d: Duration| format!("{:.0}", d.as_secs_f64() * 1000.0);
        let mb = |bytes: u64| format!("{}", bytes >> 20);
        let percent = |p: Option<f32>| p.map_or(String::new(), |p| format!("{p:.0}"));
        let (load, window, speeds) = (&self.load, &self.window, &self.window.speeds);
        let render = &self.rendered;
        let each = |many: u64| format!("{:.2}", many as f64 / f64::from(self.long) / 1e6);
        let [_, _, _, hour, minute, second] = self.clock;
        let all = [
            format!("{hour:02}:{minute:02}:{second:02}"),
            format!("{:.1}", self.since),
            window.pictures.to_string(),
            ms(speeds.stop),
            ms(speeds.gap),
            ms(speeds.lag),
            format!("{:.1}", load.processor),
            format!("{:.1}", load.processor_ours),
            percent(load.card),
            percent(load.card_ours),
            format!(
                "{:.0}",
                window.card.iter().map(|c| f64::from(c.1)).fold(0.0, |a, b| a + b)
            ),
            each(render.paths),
            each(render.rays),
            format!("{:.0}", render.took),
            format!("{:.1}", render.longest),
            format!("{:.0}", render.waited),
            render.ready.to_string(),
            render.slow.to_string(),
            mb(load.memory),
            mb(load.memory_free),
            load.card_memory.map_or(String::new(), mb),
            load.card_memory_ours.map_or(String::new(), mb),
            mb(load.read),
            mb(load.written),
            format!("{:.1}", self.workers()),
            self.threads.to_string(),
            self.worked.waiting.to_string(),
            format!("{:.1}", self.cost.as_secs_f64() * 1000.0),
            self.why_idle(),
            format!("\"{}\"", self.doing()),
        ];
        all.join(",") + "\n"
    }
}

#[cfg(test)]
mod tests;
