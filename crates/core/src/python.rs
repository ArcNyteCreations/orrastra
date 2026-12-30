// SPDX-License-Identifier: GPL-3.0-or-later
//! Python in a process of its own: it can be stopped whatever it does, and can't take the app along (docs/DESIGN.md).

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use orrastra_scene::{Name, Value};

use crate::commands::{Args, Run, command};
use crate::{Desk, Edit, State, lock};

const HOST: &str = include_str!("host.py");
const LINES: usize = 2000; // of output that are kept
/// How long a script has to stop by itself before its process is ended.
const GRACE: Duration = Duration::from_secs(1);

/// Runs scripts, one at a time.
#[derive(Default, Clone)]
pub struct Python(Arc<Shared>);

#[derive(Default)]
struct Shared {
    process: Mutex<Option<Process>>, // kept for the next script; taken out while one runs
    child: Mutex<Option<(Child, Arc<Mutex<ChildStdin>>)>>,
    running: AtomicBool,
    stopped: AtomicBool,
    runs: AtomicU64,
    log: Mutex<VecDeque<Name>>,
    lines: AtomicU64, // written so far, so a window sees whether there is more
}

/// The process has ended, or says things that are no messages.
#[derive(Debug)]
struct Broken;

impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Python ended by itself. It starts again with the next script")
    }
}

impl std::error::Error for Broken {}

struct Process {
    to: Arc<Mutex<ChildStdin>>,
    from: BufReader<ChildStdout>,
}

impl Python {
    pub fn running(&self) -> bool {
        self.0.running.load(Ordering::Relaxed)
    }

    /// What scripts printed, the last lines of it, and a number that grows with every line.
    pub fn log(&self) -> (Vec<Name>, u64) {
        let log = lock(&self.0.log);
        (log.iter().cloned().collect(), self.lines())
    }

    pub fn lines(&self) -> u64 {
        self.0.lines.load(Ordering::Relaxed)
    }

    fn say(&self, text: &str) {
        let mut log = lock(&self.0.log);
        for line in text.split('\n') {
            log.push_back(line.into());
            self.0.lines.fetch_add(1, Ordering::Relaxed);
        }
        let over = log.len().saturating_sub(LINES);
        log.drain(..over);
    }

    /// Runs a script on a thread of its own. What it does to the scene is put in when it is done, as one step to undo; one
    /// that fails or is stopped leaves the scene as it was.
    pub(crate) fn run(&self, desk: &Desk, code: &str) {
        if self.0.running.swap(true, Ordering::Relaxed) {
            desk.tell("A script is still running. Stop it first", true);
            return;
        }
        self.0.stopped.store(false, Ordering::Relaxed);
        self.0.runs.fetch_add(1, Ordering::Relaxed);
        let (python, desk, code) = (self.clone(), desk.clone(), code.to_owned());
        std::thread::spawn(move || {
            let mut did = python.whole(&desk, &code);
            if python.0.stopped.load(Ordering::Relaxed) || did.as_ref().is_err_and(|e| e.is::<Broken>()) {
                // Stopped halfway through a word, or gone: the next script gets a new process.
                python.end();
            }
            if python.0.stopped.load(Ordering::Relaxed) {
                did = Err(anyhow!("Stopped"));
            }
            python.0.running.store(false, Ordering::Relaxed);
            if let Err(e) = did {
                let text = format!("{e:#}");
                python.say(&text);
                if !python.0.stopped.load(Ordering::Relaxed) {
                    desk.tell(text.lines().last().unwrap_or_default(), true);
                }
            }
            desk.wake();
        });
    }

    fn whole(&self, desk: &Desk, code: &str) -> Result<()> {
        let kept = lock(&self.0.process).take();
        let mut process = match kept {
            Some(process) => process,
            None => self.start()?,
        };
        let from = desk.now();
        let mut edit = Edit::new(State::clone(&from));
        let mut asked = vec![];
        write(&process.to, "run", Value::Text(code.into()))?;
        let mut shown = Instant::now();
        loop {
            let mut line = String::new();
            if process.from.read_line(&mut line).unwrap_or(0) == 0 {
                bail!(Broken);
            }
            let Ok(Value::Map(said)) = Value::read(&line) else {
                bail!(Broken)
            };
            if let Some(text) = said.text("print") {
                self.say(text);
                if shown.elapsed() > Duration::from_millis(30) {
                    shown = Instant::now();
                    desk.wake();
                }
            } else if let (Some(id), Some(args)) = (said.text("call"), said.map("args")) {
                let args = Args(args.clone());
                match call(&mut edit, id, &args, &mut asked) {
                    Ok(answer) => write(&process.to, "ok", answer)?,
                    Err(e) => write(&process.to, "error", format!("{e:#}").as_str().into())?,
                }
            } else if let Some(failed) = said.get("done") {
                *lock(&self.0.process) = Some(process);
                if let Some(why) = failed.text() {
                    bail!(why.to_owned());
                }
                if !asked.is_empty() {
                    desk.put_script(from, edit, asked)
                        .context("What the script did no longer fits the scene")?;
                }
                return Ok(());
            }
        }
    }

    /// Asks the running script to stop, and ends its process when it has not after a second. Never waits.
    pub fn stop(&self) {
        let child = lock(&self.0.child);
        let Some((_, to)) = child.as_ref() else { return };
        let to = to.clone();
        drop(child);
        self.0.stopped.store(true, Ordering::Relaxed);
        let (python, run) = (self.clone(), self.0.runs.load(Ordering::Relaxed));
        std::thread::spawn(move || {
            // Writing could wait for a process that no longer reads, so the clock runs beside it.
            std::thread::spawn(move || write(&to, "stop", true.into()));
            let asked = Instant::now();
            while asked.elapsed() < GRACE {
                if !python.running() || python.0.runs.load(Ordering::Relaxed) != run {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            python.end();
        });
    }

    pub(crate) fn end(&self) {
        lock(&self.0.process).take();
        if let Some((mut child, _)) = lock(&self.0.child).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn start(&self) -> Result<Process> {
        let mut command = Command::new(program());
        // -I: nothing from the folder or the settings of the person's own Python gets in the way.
        command.args(["-I", "-u", "-X", "utf8", "-c", HOST]);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // no console window
        }
        let mut child = command.spawn().context("Python, which runs scripts, would not start")?;
        let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            bail!("Python can't be talked to");
        };
        let to = Arc::new(Mutex::new(to));
        *lock(&self.0.child) = Some((child, to.clone()));
        Ok(Process {
            to,
            from: BufReader::new(from),
        })
    }
}

fn write(to: &Mutex<ChildStdin>, name: &str, what: Value) -> Result<()> {
    let line = Value::Map([(name.into(), what)].into_iter().collect()).write_short() + "\n";
    lock(to).write_all(line.as_bytes()).map_err(|_| Broken.into())
}

/// One call of a script, on its own version of the scene.
fn call(edit: &mut Edit, id: &Name, args: &Args, asked: &mut Vec<(Name, Args)>) -> Result<Value> {
    let command = command(id).ok_or_else(|| anyhow!("There is no command {id}"))?;
    match command.run {
        Run::Answer(answer) => answer(&edit.state, &command.fill(args)?),
        Run::Change(_) => {
            let before = edit.state.clone();
            if let Err(e) = crate::change(edit, id, args) {
                edit.state = before;
                return Err(e);
            }
            asked.push((id.clone(), args.clone()));
            let picked = edit
                .state
                .picked
                .last()
                .filter(|_| !Arc::ptr_eq(&before.picked, &edit.state.picked));
            Ok(picked.map_or(Value::Null, |n| Value::Text(n.clone())))
        }
        Run::Outside(_) | Run::Window(_) => bail!("{} is for the window, not for scripts", command.name),
    }
}

/// The Python beside the app; for work on Orrastra itself, the one of `ORRASTRA_PYTHON` or the system's.
fn program() -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|exe| {
        let name = if cfg!(windows) {
            "python/python.exe"
        } else {
            "python/bin/python3"
        };
        Some(exe.parent()?.join(name)).filter(|p| p.is_file())
    });
    let own = std::env::var_os("ORRASTRA_PYTHON").map(PathBuf::from);
    let system = if cfg!(windows) { "python" } else { "python3" };
    own.or(beside).unwrap_or_else(|| system.into())
}
