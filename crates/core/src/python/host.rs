// SPDX-License-Identifier: GPL-3.0-or-later
//! A Python in a process of its own: it can be stopped whatever it does, and can't take the app along (docs/DESIGN.md).
//! host.py is the other end.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use orrastra_scene::{Map, Name, Value};

use super::shared::Shared;
use crate::{family, lock};

const CODE: &str = include_str!("host.py");
/// How long a script has to stop by itself before its process is ended.
const GRACE: Duration = Duration::from_secs(1);
/// So much longer than its time an AI's script gets, to say itself that it is over. Within one long sum it can't.
const LATER: Duration = Duration::from_secs(3);
/// Bytes of one message. More than this is no message but a mistake, and would fill our own memory.
const LONGEST: u64 = 64 << 20;

/// One Python. It does one thing at a time, and starts when there is something to do.
#[derive(Clone)]
pub struct Host(Arc<Inner>);

struct Inner {
    who: Name,           // for the engine: what it wants replaces what it wanted before
    addon: Mutex<Value>, // what host.py is told of it when it starts
    memory: AtomicU64,
    process: Mutex<Option<Process>>, // kept for the next thing; taken out while one is done
    family: Mutex<Option<Family>>,
    going: Mutex<Option<Going>>,
    number: Mutex<u64>,
    /// Seconds a script of an AI may think. Its Python is walled in, and starts anew for each.
    walled: Option<f64>,
    handed: Mutex<Option<Arc<Shared>>>, // what the script got last, until it surely has it open
}

struct Going {
    number: u64,
    stopped: bool,
    shown: Running,
}

/// What runs now, for whoever shows it.
#[derive(Clone, Debug)]
pub struct Running {
    pub name: Name,
    pub since: Instant,
    /// How much is done, out of how much, when the script says so.
    pub progress: Option<[f64; 2]>,
    pub text: Name,
    /// Tools it has used.
    pub tools: u64,
}

/// The process has ended, or says things that are no messages.
#[derive(Debug)]
pub(crate) struct Broken(&'static str);

impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}. Python starts again with the next script", self.0)
    }
}

impl std::error::Error for Broken {}

/// Python with every program its scripts started. All of them end when this is dropped.
struct Family {
    child: family::Whole,
    to: Arc<Mutex<ChildStdin>>,
    /// What it was told when it started. When that is no longer so, the next thing gets a new one.
    how: String,
}

struct Process {
    to: Arc<Mutex<ChildStdin>>,
    from: BufReader<ChildStdout>,
}

impl Host {
    /// `memory` in bytes is all it may have; `addon` is what host.py has to know of one.
    pub fn new(who: &str, memory: u64, addon: Value) -> Host {
        Host::of(who, memory, addon, None)
    }

    /// One for scripts of an AI, which can reach nothing but the tools (`orrastra-wall`).
    pub fn walled(memory: u64, seconds: f64) -> Host {
        Host::of("ai", memory, Value::Null, Some(seconds))
    }

    fn of(who: &str, memory: u64, addon: Value, walled: Option<f64>) -> Host {
        Host(Arc::new(Inner {
            walled,
            who: format!("script {who}").into(),
            addon: Mutex::new(addon),
            memory: AtomicU64::new(memory),
            process: Mutex::default(),
            family: Mutex::default(),
            going: Mutex::default(),
            number: Mutex::default(),
            handed: Mutex::default(),
        }))
    }

    /// From the next thing it does on.
    pub fn change(&self, memory: u64, addon: Value) {
        self.0.memory.store(memory, Ordering::Relaxed);
        *lock(&self.0.addon) = addon;
    }

    pub fn is_walled(&self) -> bool {
        self.0.walled.is_some()
    }

    pub fn who(&self) -> &str {
        &self.0.who
    }

    pub fn running(&self) -> Option<Running> {
        lock(&self.0.going).as_ref().map(|g| g.shown.clone())
    }

    pub fn stopped(&self) -> bool {
        lock(&self.0.going).as_ref().is_some_and(|g| g.stopped)
    }

    pub fn show(&self, change: impl FnOnce(&mut Running)) {
        if let Some(going) = lock(&self.0.going).as_mut() {
            change(&mut going.shown);
        }
    }

    /// Keeps this until the script asks for something else or is over.
    pub fn hand(&self, shared: Arc<Shared>) {
        *lock(&self.0.handed) = Some(shared);
    }

    /// Takes it for one thing. None when it is at another.
    pub fn take(&self, name: &str) -> Option<Turn> {
        let mut going = lock(&self.0.going);
        if going.is_some() {
            return None;
        }
        let mut number = lock(&self.0.number);
        *number += 1;
        *going = Some(Going {
            number: *number,
            stopped: false,
            shown: Running {
                name: name.into(),
                since: Instant::now(),
                progress: None,
                text: "".into(),
                tools: 0,
            },
        });
        Some(Turn(self.clone()))
    }

    /// Asks what runs to stop, and ends the process when it has not after a second. Never waits.
    pub fn stop(&self) {
        let number = {
            let mut going = lock(&self.0.going);
            let Some(going) = going.as_mut() else { return };
            going.stopped = true;
            going.number
        };
        let to = lock(&self.0.family).as_ref().map(|f| f.to.clone());
        let host = self.clone();
        std::thread::spawn(move || {
            // Writing could wait for a process that no longer reads, so the clock runs beside it.
            std::thread::spawn(move || to.map(|to| write(&to, "stop", true.into())));
            let asked = Instant::now();
            while asked.elapsed() < GRACE {
                std::thread::sleep(Duration::from_millis(10));
                if lock(&host.0.going).as_ref().is_none_or(|g| g.number != number) {
                    return;
                }
            }
            host.end();
        });
    }

    /// Ends the process, and what its scripts started. The next thing gets a fresh one.
    pub fn end(&self) {
        lock(&self.0.process).take();
        lock(&self.0.family).take();
    }

    /// The number the process ended with. Its pipe closes a moment before it is over, on Windows a long one.
    fn ended_with(&self) -> Option<i32> {
        let began = Instant::now();
        loop {
            let ended = lock(&self.0.family).as_mut()?.child.try_wait().ok()?;
            if ended.is_some() || began.elapsed() > Duration::from_secs(1) {
                return ended?.code();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn how(&self) -> String {
        let memory = self.0.memory.load(Ordering::Relaxed);
        let how = [
            ("memory".into(), (memory as i64).into()),
            ("addon".into(), lock(&self.0.addon).clone()),
            ("seconds".into(), self.0.walled.map_or(Value::Null, Value::from)),
        ];
        Value::Map(how.into_iter().collect()).write_short()
    }

    fn start(&self) -> Result<Process> {
        let walled = self.is_walled();
        let mut command = Command::new(if walled { wall()? } else { program()? });
        if walled {
            // nothing of the person's settings, which can hold keys; Windows starts nothing without its own folder
            let windows = std::env::var_os("SystemRoot");
            command.env_clear().envs(windows.map(|w| ("SystemRoot", w)));
        } else {
            // -I: nothing from the folder or the settings of the person's own Python gets in the way.
            command.args(["-I", "-u", "-X", "utf8", "-c", CODE]);
        }
        let how = self.how();
        command.arg(&how);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // no console window
        }
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = command.spawn().context("Python, which runs scripts, would not start")?;
        // behind the wall it counts for itself, to say so when it is too much. This is for when it can't
        let more = if walled { 256 << 20 } else { 0 };
        let mut child = family::Whole::of(child, self.0.memory.load(Ordering::Relaxed) + more, walled)
            .context("Python can't be kept in hand")?;
        let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            bail!("Python can't be talked to");
        };
        let to = Arc::new(Mutex::new(to));
        *lock(&self.0.family) = Some(Family {
            child,
            to: to.clone(),
            how,
        });
        Ok(Process {
            to,
            from: BufReader::new(from),
        })
    }
}

/// What a script may do with an answer of ours.
pub enum Said {
    /// Nothing to answer.
    Heard,
    Answer(Result<Value>),
}

/// The right to use a [`Host`]. It is free again when this is dropped.
pub struct Turn(Host);

impl Turn {
    pub fn host(&self) -> &Host {
        &self.0
    }

    /// Has it do one thing, and gives why that failed as host.py says it, if it did. `hear` gets all it says meanwhile.
    pub fn talk(&self, what: Map, hear: &mut dyn FnMut(&Map) -> Result<Said>) -> Result<Option<Map>> {
        let did = self.talk_on(what, hear);
        // an error of `hear` leaves it in the middle of something, one of its own has ended it
        if did.is_err() {
            self.0.end();
        }
        did
    }

    fn talk_on(&self, what: Map, hear: &mut dyn FnMut(&Map) -> Result<Said>) -> Result<Option<Map>> {
        let shared = &self.0.0;
        let kept = lock(&shared.process).take();
        let how = self.0.how();
        let lives = |f: &mut Family| f.how == how && matches!(f.child.try_wait(), Ok(None));
        let kept = kept.filter(|_| lock(&shared.family).as_mut().is_some_and(lives));
        let mut process = match kept {
            Some(process) => process,
            None => {
                self.0.end();
                self.0.start()?
            }
        };
        let clock = self.0.0.walled.map(|seconds| Clock::start(self.0.clone(), seconds));
        send(&process.to, Value::Map(what))?;
        loop {
            let mut line = String::new();
            let read = (&mut process.from).take(LONGEST).read_line(&mut line).unwrap_or(0);
            if clock.as_ref().is_some_and(Clock::rest) {
                let seconds = self.0.0.walled.unwrap_or_default();
                bail!("It took longer than the {seconds} s an AI's script may take");
            }
            if read as u64 == LONGEST {
                bail!(Broken("The script handed over more than 64 MB at once"));
            }
            if !line.ends_with('\n') {
                if self.0.is_walled() && self.0.ended_with() == Some(65) {
                    bail!("It needed more memory than an AI's script may have"); // `OOM_EXIT_CODE` of monty
                }
                bail!(Broken("Python ended by itself"));
            }
            let said = match Value::read(&line) {
                Ok(Value::Map(said)) => said,
                Ok(_) => bail!(Broken("Python says things that make no sense")),
                // Only a tool can have something in it that JSON has and we don't, such as a number with 400 digits.
                Err(e) => {
                    if let Some(clock) = &clock {
                        clock.go_on();
                    }
                    write(&process.to, "error", format!("{e:#}").as_str().into())?;
                    continue;
                }
            };
            if said.get("call").is_some() {
                lock(&shared.handed).take(); // host.py has opened it before it asks for more
            }
            if let Some(failed) = said.get("done") {
                if !self.0.is_walled() {
                    *lock(&shared.process) = Some(process);
                }
                return Ok(match failed {
                    Value::Map(failed) => Some(failed.clone()),
                    _ => None,
                });
            }
            let heard = hear(&said)?;
            if let Some(clock) = &clock {
                clock.go_on();
            }
            match heard {
                Said::Heard => {}
                Said::Answer(Ok(answer)) => write(&process.to, "ok", answer)?,
                Said::Answer(Err(e)) => write(&process.to, "error", format!("{e:#}").as_str().into())?,
            }
        }
    }
}

/// Counts the time a script takes for itself, not that of the tools it uses, and ends its process when it is too much.
struct Clock(Arc<(Mutex<Spent>, Condvar)>);

struct Spent {
    left: Duration,
    /// Since when it has been thinking. None: it waits for an answer.
    since: Option<Instant>,
    /// Its process was ended for it.
    out: bool,
    over: bool,
}

impl Clock {
    fn start(host: Host, seconds: f64) -> Clock {
        let spent = Spent {
            left: Duration::from_secs_f64(seconds) + LATER,
            since: Some(Instant::now()),
            out: false,
            over: false,
        };
        let clock = Arc::new((Mutex::new(spent), Condvar::new()));
        let beside = clock.clone();
        std::thread::spawn(move || {
            let (spent, news) = &*beside;
            let mut spent = lock(spent);
            while !spent.over {
                let left = spent.since.map(|s| spent.left.saturating_sub(s.elapsed()));
                if left.is_some_and(|l| l.is_zero()) {
                    spent.out = true;
                    host.end(); // under the lock, so it can't be the process of the next script
                    return;
                }
                let wait = left.unwrap_or(Duration::MAX);
                spent = news.wait_timeout(spent, wait).unwrap_or_else(PoisonError::into_inner).0;
            }
        });
        Clock(clock)
    }

    /// It has said something. True: too late, its process is gone.
    fn rest(&self) -> bool {
        let mut spent = lock(&self.0.0);
        if let Some(since) = spent.since.take() {
            spent.left = spent.left.saturating_sub(since.elapsed());
        }
        spent.out
    }

    fn go_on(&self) {
        lock(&self.0.0).since = Some(Instant::now());
        self.0.1.notify_all();
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        lock(&self.0.0).over = true;
        self.0.1.notify_all();
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        lock(&self.0.0.handed).take();
        loop {
            let mut going = lock(&self.0.0.going);
            let stopped = going.as_ref().is_some_and(|g| g.stopped);
            if !stopped || lock(&self.0.0.family).is_none() {
                *going = None; // from here on Stop does nothing
                return;
            }
            drop(going);
            self.0.end(); // stopped halfway through a word: the next script gets a new process
        }
    }
}

fn write(to: &Mutex<ChildStdin>, name: &str, what: Value) -> Result<()> {
    send(to, Value::Map([(name.into(), what)].into_iter().collect()))
}

fn send(to: &Mutex<ChildStdin>, what: Value) -> Result<()> {
    let line = what.write_short() + "\n";
    let sent = lock(to).write_all(line.as_bytes());
    sent.map_err(|_| Broken("Python ended by itself").into())
}

/// What runs the scripts of an AI. It lies beside the app; a test says where it is.
fn wall() -> Result<PathBuf> {
    if let Some(wall) = WALL.get() {
        return Ok(wall.clone());
    }
    let name = format!("orrastra-wall{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe()?.with_file_name(name);
    anyhow::ensure!(
        beside.is_file(),
        "{} is missing. Without it no script of an AI runs",
        beside.display()
    );
    Ok(beside)
}

static WALL: OnceLock<PathBuf> = OnceLock::new();

/// Where `orrastra-wall` is when it is not beside the program.
pub fn wall_is_at(path: &Path) {
    let _ = WALL.set(path.into()); // the first word counts
}

/// The Python beside the app; for work on Orrastra itself, the one of `ORRASTRA_PYTHON` or Linux's own.
fn program() -> Result<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|exe| {
        let name = if cfg!(windows) {
            "python/python.exe"
        } else {
            "python/bin/python3"
        };
        Some(exe.parent()?.join(name)).filter(|p| p.is_file())
    });
    let own = std::env::var_os("ORRASTRA_PYTHON").map(PathBuf::from);
    match own.or(beside) {
        Some(python) => Ok(python),
        // On Windows that name can be anything: without Python it opens the Microsoft Store.
        None if cfg!(windows) => bail!("Python is not in this build yet. ORRASTRA_PYTHON can say where one is"),
        None => Ok("python3".into()),
    }
}
