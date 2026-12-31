// SPDX-License-Identifier: GPL-3.0-or-later
//! Python in a process of its own: it can be stopped whatever it does, and can't take the app along (docs/DESIGN.md).

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use orrastra_scene::{Name, Value};

use crate::commands::{Args, Run, command};
use crate::desk::{Asked, answer, number};
use crate::{Desk, Edit, State, family, lock};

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
    family: Mutex<Option<Family>>,
    run: Mutex<Going>,
    log: Mutex<VecDeque<Name>>,
    lines: AtomicU64, // written so far, so a window sees whether there is more
}

#[derive(Default)]
struct Going {
    on: bool,
    stopped: bool,
    number: u64,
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

/// Python with every program its scripts started. All of them end when this is dropped.
struct Family {
    child: family::Whole,
    to: Arc<Mutex<ChildStdin>>,
}

struct Process {
    to: Arc<Mutex<ChildStdin>>,
    from: BufReader<ChildStdout>,
}

impl Python {
    pub fn running(&self) -> bool {
        lock(&self.0.run).on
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
        {
            let mut run = lock(&self.0.run);
            if run.on {
                desk.tell("A script is still running. Stop it first", true);
                return;
            }
            *run = Going {
                on: true,
                stopped: false,
                number: run.number + 1,
            };
        }
        let (python, desk, code) = (self.clone(), desk.clone(), code.to_owned());
        std::thread::spawn(move || {
            let did = python.whole(&desk, &code);
            if did.as_ref().is_err_and(|e| e.is::<Broken>()) {
                python.end();
            }
            let stopped = lock(&python.0.run).stopped;
            if let Err(e) = did {
                let text = if stopped { "Stopped".into() } else { format!("{e:#}") };
                python.say(&text);
                if !stopped {
                    desk.tell(text.lines().last().unwrap_or_default(), true);
                }
            }
            loop {
                let mut run = lock(&python.0.run);
                if !run.stopped || lock(&python.0.family).is_none() {
                    run.on = false; // from here on Stop does nothing
                    break;
                }
                drop(run);
                python.end(); // stopped halfway through a word: the next script gets a new process
            }
            desk.wake();
        });
    }

    fn whole(&self, desk: &Desk, code: &str) -> Result<()> {
        let kept = lock(&self.0.process).take();
        let lives = |f: &mut Family| matches!(f.child.try_wait(), Ok(None));
        let kept = kept.filter(|_| lock(&self.0.family).as_mut().is_some_and(lives));
        let mut process = match kept {
            Some(process) => process,
            None => self.start()?,
        };
        let from = desk.now();
        let mut edit = Edit::new(State::clone(&from));
        edit.frame = desk.frame();
        let mut asked = Asked {
            picked: from.all_picked(),
            commands: vec![],
            questions: vec![],
        };
        write(&process.to, "run", Value::Text(code.into()))?;
        let mut shown = Instant::now();
        loop {
            let mut line = String::new();
            if process.from.read_line(&mut line).unwrap_or(0) == 0 {
                bail!(Broken);
            }
            let said = match Value::read(&line) {
                Ok(Value::Map(said)) => said,
                Ok(_) => bail!(Broken),
                // Only a command can have something in it that JSON has and we don't, such as a number with 400 digits.
                Err(e) => {
                    write(&process.to, "error", format!("{e:#}").as_str().into())?;
                    continue;
                }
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
                if lock(&self.0.run).stopped {
                    bail!("Stopped"); // also when the script caught it and went on to its end
                }
                if let Some(why) = failed.text() {
                    bail!(why.to_owned());
                }
                if !asked.commands.is_empty() {
                    desk.put_script(from, edit, asked)
                        .context("What the script did no longer fits the scene")?;
                }
                return Ok(());
            }
        }
    }

    /// Asks the running script to stop, and ends its process when it has not after a second. Never waits.
    pub fn stop(&self) {
        let number = {
            let mut run = lock(&self.0.run);
            if !run.on {
                return;
            }
            run.stopped = true;
            run.number
        };
        let to = lock(&self.0.family).as_ref().map(|f| f.to.clone());
        let python = self.clone();
        std::thread::spawn(move || {
            // Writing could wait for a process that no longer reads, so the clock runs beside it.
            std::thread::spawn(move || to.map(|to| write(&to, "stop", true.into())));
            let asked = Instant::now();
            while asked.elapsed() < GRACE {
                std::thread::sleep(Duration::from_millis(10));
                let run = lock(&python.0.run);
                if !run.on || run.number != number {
                    return;
                }
            }
            python.end();
        });
    }

    pub(crate) fn end(&self) {
        lock(&self.0.process).take();
        lock(&self.0.family).take();
    }

    fn start(&self) -> Result<Process> {
        let mut command = Command::new(program()?);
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
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = command.spawn().context("Python, which runs scripts, would not start")?;
        let mut child = family::Whole::of(child).context("Python can't be kept in hand")?;
        let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            bail!("Python can't be talked to");
        };
        let to = Arc::new(Mutex::new(to));
        *lock(&self.0.family) = Some(Family { child, to: to.clone() });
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
fn call(edit: &mut Edit, id: &Name, args: &Args, asked: &mut Asked) -> Result<Value> {
    let command = command(id).ok_or_else(|| anyhow!("There is no command {id}"))?;
    match command.run {
        Run::Answer(_) => {
            let args = &args.clone().at(edit.frame);
            let said = answer(&edit.state, id, args)?;
            asked
                .questions
                .push((asked.commands.len(), id.clone(), args.clone(), number(&said)));
            Ok(said)
        }
        Run::Change(_) => {
            let args = command.ready(args).at(edit.frame);
            let mut next = Edit::new(edit.state.clone());
            crate::change(&mut next, id, &args)?;
            let picked = !Arc::ptr_eq(&edit.state.picked, &next.state.picked);
            let made = args.0.get("new").cloned();
            next.changed |= edit.changed;
            next.bytes += edit.bytes;
            next.frame = edit.frame;
            *edit = next;
            asked.commands.push((id.clone(), args));
            let last = |all: &[Name]| all.last().map_or(Value::Null, |n| Value::Text(n.clone()));
            Ok(match made {
                Some(made) if edit.state.scene.nodes().get(made.text().unwrap_or_default()).is_some() => made,
                _ if picked => last(&edit.state.picked),
                _ => Value::Null,
            })
        }
        Run::Outside(_) | Run::Window(_) => bail!("{} is for the window, not for scripts", command.name),
    }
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
