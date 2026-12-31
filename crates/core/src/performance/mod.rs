// SPDX-License-Identifier: GPL-3.0-or-later
//! The performance log: once a second, how busy processor, card, memory and disk were, how fast the window was, what was being
//! worked on, and why the processor had nothing to do when it had not. So a slow moment can be explained afterwards.
//!
//! It is written to a file that stays on this PC. What gets into it are numbers and names that are part of the program, such as
//! those of tools and node types. Names of files, objects and scripts never do: the types here have no place for them.

mod load;

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use orrastra_jobs::Worked;

use crate::clocks::{WindowMeter, WindowSecond};
use crate::{Desk, lock};
use load::Gauges;
pub use load::Load;

const EVERY: Duration = Duration::from_secs(1);
/// While nothing happens, only so often is something written.
const RESTING: Duration = Duration::from_secs(60);
/// How many seconds are kept in memory, for reports.
const KEPT: usize = 3600;
/// A file that gets bigger is followed by a new one, and together they take no more than this many bytes.
const FILE: u64 = 10 << 20;
const FILES: u64 = 50 << 20;
/// A window that stands still for longer is a slow moment.
const SLOW: Duration = Duration::from_millis(100);
const HEAD: &str = "time,seconds,pictures,stop ms,picture gap ms,hand to picture ms,processor %,processor Orrastra %,\
                    card %,card Orrastra %,card ms for pictures,memory MB,memory free MB,card memory MB,\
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
    worked: Worked,
    threads: usize,
    ran: BTreeMap<&'static str, (u32, Duration)>,
    script: bool,
    /// What it took to find all this out.
    cost: Duration,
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
    /// About this PC, one line each, until they are written.
    facts: Mutex<Vec<String>>,
    card: Mutex<Option<[u8; 8]>>,
    /// The end of the file of the run before.
    before: Mutex<String>,
    over: Mutex<bool>,
    ends: Condvar,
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
        let run = move || keep(&desk, window.as_ref());
        // without it nothing is missing that a person needs for their work
        let _ = std::thread::Builder::new().name("performance log".into()).spawn(run);
    }
}

fn keep(desk: &Desk, window: Option<&WindowMeter>) {
    let log = desk.performance();
    let folder = desk.folders().map(|f| f.local.join("performance"));
    if let Some(folder) = &folder {
        *lock(&log.before) = last_lines(folder);
    }
    let mut file = None;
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
            worked: desk.jobs().worked(),
            threads: desk.jobs().threads(),
            ran: desk.ran(),
            script: desk.python().running().is_some(),
            cost: asked.elapsed(),
        };
        let due = written.is_none_or(|w| w.elapsed() >= RESTING) || second.busy();
        if let Some(folder) = folder
            .as_ref()
            .filter(|_| due && desk.preferences().is("performance_log"))
        {
            written = Some(now);
            let mut text = String::new();
            for fact in std::mem::take(&mut *lock(&log.facts)) {
                let _ = writeln!(text, "# {fact}");
            }
            text += &second.line();
            // a full disk is told by those whose files matter
            let _ = write(&mut file, folder, &text);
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

/// Adds to the file, and begins one where there is none or it is full. Lines go to the system at once, so those before a crash
/// are there afterwards.
fn write(file: &mut Option<File>, folder: &Path, text: &str) -> std::io::Result<()> {
    if file
        .as_ref()
        .is_some_and(|f| f.metadata().is_ok_and(|m| m.len() > FILE))
    {
        *file = None;
    }
    let file = match file {
        Some(file) => file,
        None => {
            fs::create_dir_all(folder)?;
            forget_old(folder)?;
            let [year, month, day, hour, minute, second] = load::clock();
            let id = std::process::id();
            let name = format!("{year}-{month:02}-{day:02} {hour:02}-{minute:02}-{second:02} {id}.csv");
            let mut new = File::options().create(true).append(true).open(folder.join(name))?;
            new.write_all(format!("{HEAD}\n").as_bytes())?;
            file.insert(new)
        }
    };
    file.write_all(text.as_bytes())
}

/// The files, the newest first: their names begin with their date.
fn files(folder: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
    let mut all: Vec<_> = all.filter(|p| p.extension().is_some_and(|e| e == "csv")).collect();
    all.sort_unstable_by(|a, b| b.cmp(a));
    all
}

fn forget_old(folder: &Path) -> std::io::Result<()> {
    let mut room = FILES - FILE;
    for file in files(folder) {
        let bytes = file.metadata()?.len();
        match room.checked_sub(bytes) {
            Some(left) => room = left,
            None => {
                room = 0;
                fs::remove_file(file)?;
            }
        }
    }
    Ok(())
}

/// The last seconds of the newest file there is.
fn last_lines(folder: &Path) -> String {
    let read = || {
        let mut file = File::open(files(folder).first()?).ok()?;
        let from = file.metadata().ok()?.len().saturating_sub(20_000);
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut bytes = vec![];
        file.read_to_end(&mut bytes).ok()?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let lines: Vec<&str> = text.lines().collect();
        let first = lines.len().saturating_sub(60).max(usize::from(from > 0));
        Some(lines.get(first..)?.join("\n"))
    };
    read().unwrap_or_default()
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

    pub(crate) fn end(&self) {
        *lock(&self.over) = true;
        self.ends.notify_all();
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

    /// The last minute of the run before this one.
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
            || self.workers() > 0.02
            || !self.ran.is_empty()
            || self.script
            || self.window.speeds.stop > SLOW
            || self.load.processor_ours * self.threads as f32 > 20.0 // a fifth of one processor
    }

    /// Why there is work and the processor is not busy, as far as it can be seen.
    fn why_idle(&self) -> String {
        let (busy, threads) = (self.workers(), self.threads as f32);
        if busy < 0.5 || self.load.processor > 75.0 {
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
        for (id, (times, longest)) in &self.ran {
            all.push(format!("{id} x{times} {:.1} ms", longest.as_secs_f64() * 1000.0));
        }
        for (kind, took) in self.worked.kinds.iter().take(8) {
            let took = took.as_secs_f64();
            if took >= 0.001 {
                all.push(format!("{kind} {took:.3} s"));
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
