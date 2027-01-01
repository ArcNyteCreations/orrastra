// SPDX-License-Identifier: GPL-3.0-or-later
//! The process that simulates. It is this same program, started with [`SIMULATE`], below the others in line, with its own share of the
//! memory. So the window keeps its pace, and a solver that crashes takes nothing along. Both sides are here. What it makes goes to
//! the disk (`nodes/src/stepper.rs`); between the two go one request and short lines of news.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use orrastra_jobs::{Job, Jobs, Urgency};
use orrastra_nodes::{Engine, simulate};
use orrastra_scene::{Map, Name, Scene, Value, outside};
use orrastra_store::{Budget, Share, Shelf, Store, Sum, drive};

use crate::lock;

/// The word a program is started with to simulate. Whoever has a `main` looks for it before anything else.
pub const SIMULATE: &str = "--simulate";
/// Once it was told to stop, or its Orrastra is gone: a pass of a real solver can take longer than anybody waits.
const GRACE: Duration = Duration::from_secs(20);

/// What is to be simulated, and where that goes.
pub(crate) struct Request {
    pub scene: Scene,
    pub fps: f64,
    /// The simulation that is wanted, by its end, and the last frame that is.
    pub end: Name,
    pub until: i64,
    /// Where frames go.
    pub runs: PathBuf,
    /// Blocks there that are damaged.
    pub damaged: Vec<Sum>,
    /// Where other results go, and how much that may be. None: they go when it ends.
    pub results: Option<PathBuf>,
    pub disk: u64,
    pub memory: u64,
    pub threads: usize,
    /// These may be asked for files.
    pub servers: Vec<Name>,
}

/// What it says.
#[derive(Debug, PartialEq)]
pub(crate) enum Told {
    /// This run has this frame now.
    Frame(Name, i64),
    /// Another Orrastra simulates this. Its frames come to the same place.
    Waits,
    /// It comes no further, for this reason.
    Failed(Name),
    /// All that was asked for is there, or it stopped as it was told to. What it had is on the disk.
    Done,
}

/// The process, from outside. It ends when this is dropped.
pub(crate) struct Worker {
    child: Child,
    to: Arc<Mutex<Option<ChildStdin>>>,
    _share: Option<Share>,
}

impl Worker {
    /// Starts it. `told` hears what it says, and None once it is gone.
    pub fn start(
        program: &Path,
        request: &Request,
        share: Option<Share>,
        told: impl Fn(Option<Told>) + Send + 'static,
    ) -> Result<Worker> {
        let mut command = Command::new(program);
        command
            .arg(SIMULATE)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000 | 0x4000); // no console window, and below the others in line
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        // It starts no others, and sees by its input when Orrastra is gone. So nothing ends it at once then, and it can save.
        let mut child = command.spawn().context("The process that simulates can't start")?;
        let (to, from) = (child.stdin.take(), child.stdout.take().expect("it is piped"));
        let to = Arc::new(Mutex::new(to));
        let (text, mine) = (request.write(), to.clone());
        std::thread::spawn(move || {
            if let Some(to) = lock(&mine).as_mut() {
                let _ = to.write_all(text.as_bytes()).and_then(|()| to.flush()); // if it is gone, that shows below
            }
            for line in BufReader::new(from).lines() {
                match line.ok().and_then(|line| Told::read(&line)) {
                    Some(news) => told(Some(news)),
                    None => break,
                }
            }
            told(None);
        });
        Ok(Worker {
            child,
            to,
            _share: share,
        })
    }

    /// Has it save what it has and end.
    pub fn stop(&self) {
        let to = self.to.clone();
        std::thread::spawn(move || drop(lock(&to).take())); // it may still be taking in the request
    }

    pub fn process(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Request {
    /// In one line.
    fn write(&self) -> String {
        let texts = |all: Vec<String>| Value::List(all.iter().map(|t| Value::from(&**t)).collect());
        let path = |path: &Path| Value::from(&*path.to_string_lossy());
        let home = self.scene.home().map(path);
        let all = [
            ("scene", Value::from(&*orrastra_nodes::with_tiles(&self.scene).write())),
            ("home", home.unwrap_or(Value::Null)),
            ("fps", self.fps.into()),
            ("end", self.end.as_ref().into()),
            ("until", self.until.into()),
            ("runs", path(&self.runs)),
            ("damaged", texts(self.damaged.iter().map(Sum::to_string).collect())),
            ("results", self.results.as_deref().map_or(Value::Null, path)),
            ("disk", (self.disk as i64).into()),
            ("memory", (self.memory as i64).into()),
            ("threads", (self.threads as i64).into()),
            ("servers", texts(self.servers.iter().map(ToString::to_string).collect())),
        ];
        let all: Map = all.into_iter().map(|(name, value)| (name.into(), value)).collect();
        Value::Map(all).write_short() + "\n"
    }

    fn read(line: &str) -> Option<Request> {
        let Value::Map(all) = Value::read(line).ok()? else {
            return None;
        };
        let text = |name| all.get(name).and_then(Value::text);
        let number = |name| all.get(name).and_then(Value::number);
        let texts = |name| {
            let all = all.get(name).and_then(Value::list).unwrap_or_default();
            all.iter().filter_map(Value::text).map(Name::from).collect::<Vec<_>>()
        };
        let mut scene = Scene::read(text("scene")?).ok()?;
        scene.set_home(text("home").map(Path::new));
        Some(Request {
            scene,
            fps: number("fps")?,
            end: text("end")?.into(),
            until: number("until")? as i64,
            runs: text("runs")?.into(),
            damaged: texts("damaged").iter().filter_map(|s| Sum::read(s)).collect(),
            results: text("results").map(Into::into),
            disk: number("disk")? as u64,
            memory: number("memory")? as u64,
            threads: number("threads")? as usize,
            servers: texts("servers"),
        })
    }
}

impl Told {
    fn write(&self) -> String {
        let all: Vec<Value> = match self {
            Told::Frame(run, frame) => vec!["frame".into(), run.as_ref().into(), (*frame).into()],
            Told::Failed(why) => vec!["failed".into(), why.as_ref().into()],
            Told::Waits => vec!["waits".into()],
            Told::Done => vec!["done".into()],
        };
        Value::List(all.into()).write_short()
    }

    fn read(line: &str) -> Option<Told> {
        let Value::List(all) = Value::read(line).ok()? else {
            return None;
        };
        Some(
            match (
                all.first()?.text()?,
                all.get(1).and_then(Value::text),
                all.get(2).and_then(Value::number),
            ) {
                ("frame", Some(run), Some(frame)) => Told::Frame(run.into(), frame as i64),
                ("failed", Some(why), _) => Told::Failed(why.into()),
                ("waits", ..) => Told::Waits,
                ("done", ..) => Told::Done,
                _ => return None,
            },
        )
    }
}

/// All that a program started with [`SIMULATE`] does.
pub fn simulate_here() -> ExitCode {
    #[cfg(unix)]
    // SAFETY: it only changes this process's own place in line.
    unsafe {
        libc::nice(10);
    }
    let mut line = String::new();
    let mut from = io::stdin().lock();
    let request = from.read_line(&mut line).ok().and_then(|_| Request::read(&line));
    drop((from, line));
    let Some(request) = request else {
        eprintln!("Orrastra starts this by itself, to simulate");
        return ExitCode::FAILURE;
    };
    let say = |told: Told| {
        let mut to = io::stdout().lock();
        // when nobody listens any more, its input ends too
        let _ = writeln!(to, "{}", told.write()).and_then(|()| to.flush());
    };
    match work(&request, &say) {
        Ok(()) => say(Told::Done),
        Err(e) => say(Told::Failed(format!("{e:#}").into())),
    }
    ExitCode::SUCCESS
}

fn work(request: &Request, say: &dyn Fn(Told)) -> Result<()> {
    request
        .servers
        .iter()
        .for_each(|server| outside::trust(&format!("//{server}/")));
    let budget = Budget::new(request.memory);
    let (stays, results) = match &request.results {
        Some(results) => (true, results.clone()),
        None => (false, crate::memory::passing_folder()),
    };
    let store = Store::new(results, stays, &budget, request.disk, drive);
    let shelf = Shelf::new(&request.runs);
    shelf.look()?;
    request.damaged.iter().for_each(|sum| shelf.forget(*sum));
    store.use_shelf(Some(shelf.clone()));
    let jobs = Jobs::new(request.threads, &budget);
    let engine = Engine::new(&jobs, &store, &[], || {});
    let bench = engine.bench(&one_job(&jobs));
    let job = bench.job.clone();
    let stops = job.clone();
    std::thread::spawn(move || {
        // its input ends when it is told to stop, and when its Orrastra is gone, whatever ended that
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        stops.stop();
        std::thread::sleep(GRACE);
        std::process::exit(1);
    });
    let Some(_turn) = turn(request, &job, say)? else {
        return Ok(());
    };
    shelf.look()?; // what the other one made
    let (scene, fps, end, until) = (&request.scene, request.fps, &request.end, request.until);
    let made = simulate(&engine, &bench, scene, fps, end, until, |run, frame| {
        say(Told::Frame(run.clone(), frame));
        Ok(())
    });
    let made = if bench.job.stopped() { Ok(()) } else { made };
    jobs.end();
    store.close();
    made
}

/// Waits until nobody else simulates the same: a window and what renders its scene both want it, and one of them is enough. None when it
/// is told to stop first.
fn turn(request: &Request, job: &Job, say: &dyn Fn(Told)) -> Result<Option<File>> {
    std::fs::create_dir_all(&request.runs)?;
    let name = blake3::hash(request.end.as_bytes()).to_hex();
    let file = File::create(request.runs.join(format!("{}.turn", &name[..16])))?;
    let mut told: Option<Instant> = None;
    while let Err(e) = file.try_lock() {
        if let std::fs::TryLockError::Error(_) = e {
            break; // some shared drives can't lock: at worst it is worked out twice
        }
        if job.stopped() {
            return Ok(None);
        }
        if told.is_none_or(|at| at.elapsed() > Duration::from_secs(1)) {
            told = Some(Instant::now());
            say(Told::Waits);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(Some(file))
}

/// What shows the engine that all of this is one piece of work, which can be stopped.
fn one_job(jobs: &Jobs) -> Arc<Job> {
    let (to, from): (_, Receiver<Arc<Job>>) = channel();
    let work = move |job: &Arc<Job>| Ok(to.send(job.clone())?);
    jobs.start("", "Simulating", Urgency::View, work, |_| {});
    from.recv().expect("jobs were just started")
}
