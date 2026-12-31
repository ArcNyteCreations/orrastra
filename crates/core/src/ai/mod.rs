// SPDX-License-Identifier: GPL-3.0-or-later
//! What an AI program can do on the open scene, and how the person sees and rules it (docs/DESIGN.md, "AI"). An AI only gets
//! at the scene through the five tools here. They use the same commands as everybody.

mod changes;
mod door;
mod paths;
mod tools;

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_scene::{Map, Name, Scene, Time, Value};

pub use changes::Changes;
pub use door::{Window, ask as ask_window, stay, windows};
use paths::{Looked, Paths};

use crate::commands::{Args, Command, Does};
use crate::python::{Host, Running, Work, contents};
use crate::rights::Rights;
use crate::{Camera, Desk, State, Who, lock};

/// Uses of tools in one script. What an AI writes in a loop by mistake ends here, in seconds.
pub(crate) const MOST: u64 = 20_000;
/// Letters one script may give to tools. They are all kept until it ends, outside of the memory it may have.
pub(crate) const LETTERS: usize = 256 << 20;
/// Objects and nodes one script may add. A loop that doubles what is there ends here, before the memory does.
pub(crate) const THINGS: usize = 500_000;
/// What an AI's script may have, and how long it may think. Time the tools and the person take is not in it.
const MEMORY: u64 = 1 << 30;
const SECONDS: f64 = 30.0;
/// How long one may take with everything, but for the person's answers.
const WHOLE: Duration = Duration::from_secs(600);
/// After this the AI gets a number to ask with, because many programs give up on a tool after a minute.
const PATIENCE: Duration = Duration::from_secs(45);
/// How long a question to the person waits. No answer is a no.
const QUESTION: Duration = Duration::from_secs(120);
/// Without a word about it, a call this long after the last one begins something new.
const GAP: Duration = Duration::from_secs(60);
/// Letters of output an AI gets.
const SAID: usize = 50_000;
/// Calls that are kept to look at, and versions of the scene an AI can compare with.
const KEPT: usize = 500;
const VERSIONS: usize = 24;
/// More objects than this are only deleted by a script that was tried out first.
const MANY: usize = 20;

/// How much an AI program may do. The person sets it for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Reads the scene and looks at pictures.
    Look,
    #[default]
    Change,
    /// Also uses the tools of add-ons, which can do whatever their add-on can.
    Addons,
}

impl Level {
    pub const ALL: [(Level, &str, &str); 3] = [
        (Level::Look, "look", "Look Only"),
        (Level::Change, "change", "Change the Scene"),
        (Level::Addons, "addons", "Also Use Add-ons"),
    ];

    fn word(self) -> &'static str {
        Level::ALL.iter().find(|l| l.0 == self).expect("all are there").1
    }
}

/// An AI program that is connected, or was since Orrastra started.
#[derive(Clone, Debug)]
pub struct Agent {
    /// What it calls itself.
    pub name: Name,
    pub level: Level,
    /// How many of it are connected now.
    pub here: usize,
    pub calls: usize,
}

/// The program AI programs start to get here. It lies beside Orrastra.
pub fn bridge() -> Result<PathBuf> {
    let name = if cfg!(windows) {
        "orrastra-mcp.exe"
    } else {
        "orrastra-mcp"
    };
    Ok(std::env::current_exe()?.with_file_name(name))
}

/// One script an AI ran.
pub struct Call {
    pub number: u64,
    pub agent: Name,
    /// Calls with the same number belong to one request of the person to the AI.
    pub turn: u64,
    /// What the person asked for, as the AI tells it.
    pub request: Name,
    pub code: Name,
    pub began: Instant,
    pub now: Mutex<CallNow>,
    once: Name,
}

impl Call {
    /// Whether the same once more would do it twice. One that failed or was only tried out did nothing.
    fn counts(&self) -> bool {
        let now = lock(&self.now);
        !now.done || (now.wrong.is_none() && !now.dry)
    }
}

/// How a call goes, or went.
#[derive(Clone, Debug, Default)]
pub struct CallNow {
    /// What the AI calls it.
    pub label: Name,
    pub done: bool,
    /// Why it failed.
    pub wrong: Option<Name>,
    /// It was only tried out.
    pub dry: bool,
    pub printed: String,
    pub changes: Changes,
    pub took: Duration,
    /// The time the person took to answer.
    waited: Duration,
}

/// Something only the person can say.
#[derive(Clone, Debug)]
pub struct Question {
    pub agent: Name,
    pub what: Name,
    /// Exactly which files.
    pub names: Vec<Name>,
    pub until: Instant,
}

impl Question {
    /// It was not there a moment ago, so a click may have been meant for what stood in its place.
    pub fn is_new(&self) -> bool {
        self.until.saturating_duration_since(Instant::now()) > QUESTION - Duration::from_millis(700)
    }
}

/// What a picture for an AI is to show.
pub struct Shot {
    pub state: Arc<State>,
    /// The moment the person is at.
    pub time: Time,
    pub camera: Camera,
    /// These are put in the middle; all of them when there are none. The camera stays when `framed` is false.
    pub on: Vec<Name>,
    pub framed: bool,
    pub size: [u32; 2],
    pub colors: bool,
}

/// A picture as a PNG, and what is to be said about it.
pub struct Shown {
    pub png: Vec<u8>,
    pub about: Map,
}

type Eyes = Box<dyn Fn(&Shot) -> Result<Shown> + Send + Sync>;

/// The answer to a tool: what we say, what the scene says, and a picture.
#[derive(Default)]
struct Said {
    text: String,
    scene: Option<Value>,
    picture: Option<Vec<u8>>,
    bad: bool,
}

#[derive(Clone)]
pub struct Ai(Arc<Inner>);

struct Inner {
    rights: Rights,
    folder: Option<PathBuf>,
    door: Mutex<Option<door::Door>>,
    agents: Mutex<Vec<Agent>>,
    calls: Mutex<VecDeque<Arc<Call>>>,
    number: AtomicU64,
    /// Held while a script of an AI runs.
    busy: Mutex<Option<Arc<Call>>>,
    question: Mutex<Option<(Question, Sender<bool>)>>,
    host: Host,
    /// Versions an AI has read.
    seen: Mutex<VecDeque<Arc<State>>>,
    tried: Mutex<HashSet<String>>,
    /// Stands for this start of Orrastra: the numbers of versions begin anew with each.
    mark: String,
    eyes: Mutex<Option<Eyes>>,
    view: Mutex<(Camera, bool)>,
}

impl Ai {
    pub(crate) fn new(folder: Option<PathBuf>, rights: Rights) -> Ai {
        let mut chance = [0; 4];
        getrandom::fill(&mut chance).expect("every system we run on has a source of chance");
        Ai(Arc::new(Inner {
            rights,
            folder,
            door: Mutex::default(),
            agents: Mutex::default(),
            calls: Mutex::default(),
            number: AtomicU64::new(0),
            busy: Mutex::default(),
            question: Mutex::default(),
            host: Host::walled(MEMORY, SECONDS),
            seen: Mutex::default(),
            tried: Mutex::default(),
            mark: format!("{:x}", u32::from_le_bytes(chance)),
            eyes: Mutex::default(),
            view: Mutex::new((Camera::FIRST, true)),
        }))
    }

    /// Whether AI programs can connect. Until the person turns it on nothing listens anywhere.
    pub fn on(&self) -> bool {
        lock(&self.0.door).is_some()
    }

    /// Whether the person left it on last time.
    pub(crate) fn was_on(&self) -> bool {
        self.0.rights.ai().get("on") == Some(&Value::Bool(true))
    }

    pub fn turn(&self, desk: &Desk, on: bool) {
        let did = self.set(desk, on);
        let mut rights = self.0.rights.ai();
        rights.set("on", self.on().into());
        self.0.rights.set_ai(rights);
        if let Err(e) = did {
            desk.tell(&format!("AI access can't be turned on: {e:#}"), true);
        }
        desk.wake();
    }

    pub(crate) fn set(&self, desk: &Desk, on: bool) -> Result<()> {
        if !on {
            self.stop();
            let door = lock(&self.0.door).take();
            drop(door); // whoever is connected finds nobody there any more
            lock(&self.0.agents).iter_mut().for_each(|a| a.here = 0);
            return Ok(());
        }
        if self.on() {
            return Ok(());
        }
        let folder = self
            .0
            .folder
            .clone()
            .context("There is no folder to say where to connect")?;
        *lock(&self.0.door) = Some(door::Door::open(desk.clone(), &folder)?);
        Ok(())
    }

    /// The end of Orrastra: what the person chose stays.
    pub(crate) fn end(&self) {
        self.stop();
        let door = lock(&self.0.door).take();
        drop(door);
        self.0.host.end();
    }

    pub fn agents(&self) -> Vec<Agent> {
        lock(&self.0.agents).clone()
    }

    /// The scripts of AI programs, oldest first.
    pub fn calls(&self) -> Vec<Arc<Call>> {
        lock(&self.0.calls).iter().cloned().collect()
    }

    /// The one that runs now.
    pub fn running(&self) -> Option<Arc<Call>> {
        lock(&self.0.busy).clone()
    }

    /// How far that one is.
    pub fn at_work(&self) -> Option<Running> {
        let call = self.running()?;
        let running = self.0.host.running()?;
        let label = lock(&call.now).label.clone();
        let what = if label.is_empty() { "a script" } else { &label };
        Some(Running {
            name: format!("{}: {what}", call.agent).into(),
            ..running
        })
    }

    /// Sees whether an AI program would find this window, with the very program it would start.
    pub fn test(&self, desk: &Desk) {
        let then = desk.clone();
        let work = |_: &Arc<crate::Job>| {
            let program = bridge()?;
            let mut command = std::process::Command::new(&program);
            command.arg("--test").stdin(std::process::Stdio::null());
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // no console window
            let did = command
                .output()
                .with_context(|| format!("{} would not start", program.display()))?;
            let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
            ensure!(did.status.success(), "{}", said(&did.stderr));
            Ok(said(&did.stdout))
        };
        desk.jobs().must("Testing AI access", work, move |did| match did {
            Ok(said) => then.tell(&format!("It works. {said}"), false),
            Err(e) => then.tell(&format!("AI programs would not get through: {e:#}"), true),
        });
    }

    /// Ends the script that runs now. It leaves the scene as it was.
    pub fn stop(&self) {
        self.answer(false);
        self.0.host.stop();
    }

    /// Ends this one, and never the next. False: it is over already.
    fn stop_call(&self, call: &Arc<Call>) -> bool {
        let busy = lock(&self.0.busy); // while this is held, no other can begin
        let runs = busy.as_ref().is_some_and(|c| Arc::ptr_eq(c, call));
        if runs {
            self.stop();
        }
        runs
    }

    pub(crate) fn stopped(&self) -> bool {
        self.0.host.stopped()
    }

    pub fn question(&self) -> Option<Question> {
        lock(&self.0.question).as_ref().map(|q| q.0.clone())
    }

    pub fn answer(&self, yes: bool) {
        if let Some((_, to)) = lock(&self.0.question).take() {
            let _ = to.send(yes); // it may have waited long enough
        }
    }

    pub fn set_level(&self, agent: &str, level: Level) {
        for a in lock(&self.0.agents).iter_mut().filter(|a| *a.name == *agent) {
            a.level = level;
        }
        let mut rights = self.0.rights.ai();
        let mut levels = rights.map("levels").cloned().unwrap_or_default();
        levels.set(agent, level.word().into());
        rights.set("levels", Value::Map(levels));
        self.0.rights.set_ai(rights);
    }

    fn level(&self, agent: &str) -> Level {
        let rights = self.0.rights.ai();
        let word = rights.map("levels").and_then(|l| l.text(agent)).cloned();
        let known = Level::ALL.iter().find(|l| word.as_deref() == Some(l.1));
        known.map_or(Level::default(), |l| l.0)
    }

    /// What draws pictures for an AI, apart from the window's.
    pub fn eyes(&self, eyes: impl Fn(&Shot) -> Result<Shown> + Send + Sync + 'static) {
        *lock(&self.0.eyes) = Some(Box::new(eyes));
    }

    /// How the person looks at the scene now.
    pub fn view(&self, camera: Camera, colors: bool) {
        *lock(&self.0.view) = (camera, colors);
    }

    /// Has the scene as it was before this call, with everything AI programs did since taken back too. When the person did
    /// something since, it says so and nothing happens.
    pub fn take_back(&self, desk: &Desk, from: u64) {
        let calls = lock(&self.0.calls)
            .iter()
            .map(|c| c.number)
            .filter(|n| *n >= from)
            .collect();
        desk.take_back_calls(calls, None);
    }

    fn agent(&self, name: &str) -> Agent {
        let mut all = lock(&self.0.agents);
        if let Some(agent) = all.iter().find(|a| *a.name == *name) {
            return agent.clone();
        }
        let agent = Agent {
            name: name.into(),
            level: self.level(name),
            here: 0,
            calls: 0,
        };
        all.push(agent.clone());
        agent
    }

    /// One more or one less of it is connected.
    fn came(&self, name: &str, more: bool) {
        self.agent(name);
        for a in lock(&self.0.agents).iter_mut().filter(|a| *a.name == *name) {
            a.here = if more { a.here + 1 } else { a.here.saturating_sub(1) };
        }
    }

    /// What an AI calls a version. It holds the start of Orrastra and the opened scene, so a late call never meets another one.
    fn version(&self, state: &Arc<State>) -> String {
        let mut seen = lock(&self.0.seen);
        if !seen
            .iter()
            .any(|s| s.version == state.version && s.opened == state.opened)
        {
            seen.push_back(state.clone());
            if seen.len() > VERSIONS {
                seen.pop_front();
            }
        }
        format!("{}.{}.{}", self.0.mark, state.opened, state.version)
    }

    /// The scene of a version an AI has read.
    fn seen(&self, desk: &Desk, version: &str) -> Result<Arc<State>> {
        let now = desk.now();
        let same = version.starts_with(&format!("{}.{}.", self.0.mark, now.opened));
        ensure!(
            same,
            "Version {version} is of another scene. The person has {} open now: read it first",
            now.name()
        );
        let number = version.rsplit('.').next().and_then(|n| n.parse::<u64>().ok());
        if number == Some(now.version) {
            return Ok(now);
        }
        let seen = lock(&self.0.seen);
        let found = seen
            .iter()
            .find(|s| Some(s.version) == number && s.opened == now.opened);
        found
            .cloned()
            .ok_or_else(|| anyhow!("Version {version} was too long ago. Read the scene again"))
    }

    /// Asks the person, and waits. Closing the question, no answer and turning AI off are a no.
    fn ask(&self, desk: &Desk, call: &Call, what: &str, names: Vec<Name>) -> Result<()> {
        let (to, answer): (_, Receiver<bool>) = channel();
        let began = Instant::now();
        let question = Question {
            agent: call.agent.clone(),
            what: what.into(),
            names,
            until: began + QUESTION,
        };
        *lock(&self.0.question) = Some((question, to));
        desk.wake();
        let yes = loop {
            match answer.recv_timeout(Duration::from_millis(50)) {
                Ok(yes) => break Some(yes),
                Err(RecvTimeoutError::Disconnected) => break Some(false),
                Err(RecvTimeoutError::Timeout) if self.0.host.stopped() => break Some(false),
                Err(RecvTimeoutError::Timeout) if began.elapsed() > QUESTION => break None,
                Err(RecvTimeoutError::Timeout) => {}
            }
        };
        lock(&call.now).waited += began.elapsed(); // before the question goes: the clock of the script looks at both
        lock(&self.0.question).take();
        desk.wake();
        match yes {
            Some(true) => Ok(()),
            Some(false) => bail!("The person said no to this: {what}"),
            None => bail!("The person did not answer, which is a no: {what}"),
        }
    }

    /// Runs a script for an AI. `beat` is called several times a second and says whether the AI still waits.
    fn run(&self, desk: &Desk, agent: &Agent, args: &Map, beat: &mut dyn FnMut(&Map) -> bool) -> Result<Said> {
        let text = |name| args.text(name).cloned().unwrap_or_default();
        let (code, once) = (text("code"), text("once"));
        ensure!(
            !code.trim().is_empty(),
            "There is no script. Give it as code; the scene is app"
        );
        ensure!(code.len() <= 200_000, "A script may have 200,000 letters at most");
        if let Some(did) = lock(&self.0.calls)
            .iter()
            .find(|c| !once.is_empty() && c.once == once && c.agent == agent.name && c.counts())
        {
            let mut said = self.tell(desk, did);
            said.text = format!("You sent this already, so it is not done twice.\n{}", said.text);
            return Ok(said);
        }
        let planned = match args.text("planned_on").filter(|v| !v.is_empty()) {
            Some(version) => Some(self.seen(desk, version)?),
            None => None,
        };
        let call = {
            let mut busy = lock(&self.0.busy);
            if let Some(other) = &*busy {
                bail!(
                    "A script of {} is at work, number {}. Only one runs at a time: try again in a moment",
                    other.agent,
                    other.number
                );
            }
            let call = self.begin(agent, &text("request"), code, once);
            {
                let mut now = lock(&call.now);
                now.label = text("label")
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(80)
                    .collect::<String>()
                    .trim()
                    .into();
                now.dry = args.get("dry_run") == Some(&Value::Bool(true));
            }
            *busy = Some(call.clone());
            call
        };
        desk.wake();
        let (ai, its, mine) = (self.clone(), desk.clone(), call.clone());
        let work = std::thread::spawn(move || {
            let _free = Free(&ai, &its);
            let clock = ai.clone().limit(mine.clone());
            let did = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ai.work(&its, &mine, planned)));
            let did = did.unwrap_or_else(|_| Err(anyhow!("Something in Orrastra broke; the scene is as it was")));
            let did = match clock.over() {
                true if did.is_err() => Err(anyhow!("It took longer than the 10 minutes an AI's script may take")),
                _ => did,
            };
            let mut now = lock(&mine.now);
            now.took = mine.began.elapsed();
            now.wrong = did.err().map(|e| Name::from(format!("{e:#}")));
            now.done = true;
        });
        let mut late = false;
        while !work.is_finished() {
            std::thread::sleep(Duration::from_millis(if call.began.elapsed().as_millis() < 300 {
                2
            } else {
                100
            }));
            if !beat(&self.progress()) {
                self.stop_call(&call);
                let _ = work.join();
                break;
            }
            if call.began.elapsed() > PATIENCE {
                late = true;
                break;
            }
        }
        if late {
            return Ok(Said {
                text: format!(
                    "It is still at work, as number {0}. Ask how it went with read_scene(what=\"call\", call={0}), or end it with \
                     take_back(call={0})",
                    call.number
                ),
                ..Said::default()
            });
        }
        Ok(self.tell(desk, &call))
    }

    /// Ends this script when it has run for `WHOLE`, whether the AI still waits for it or not.
    fn limit(self, call: Arc<Call>) -> Limit {
        let (stays, over) = channel::<()>();
        let watch = std::thread::spawn(move || {
            while over.recv_timeout(Duration::from_millis(500)) == Err(RecvTimeoutError::Timeout) {
                let asks = self.question().is_some();
                if !asks && call.began.elapsed() > WHOLE + lock(&call.now).waited {
                    return self.stop_call(&call);
                }
            }
            false
        });
        Limit(stays, watch)
    }

    fn progress(&self) -> Map {
        let Some(running) = self.0.host.running() else {
            return Map::default();
        };
        let mut said = Map::default();
        if let Some(done) = running.progress {
            said.set("progress", done.into());
        }
        let asks = self.question().is_some();
        let text = if asks {
            "Waiting for the person to answer a question".into()
        } else {
            running.text
        };
        said.set("text", Value::Text(text));
        said
    }

    fn begin(&self, agent: &Agent, request: &str, code: Name, once: Name) -> Arc<Call> {
        let mut calls = lock(&self.0.calls);
        let number = self.0.number.fetch_add(1, Ordering::Relaxed) + 1;
        let last = calls.iter().rev().find(|c| c.agent == agent.name).filter(|last| {
            let quiet = (last.began + lock(&last.now).took).elapsed();
            if request.is_empty() {
                quiet < GAP
            } else {
                *last.request == *request
            }
        });
        let call = Arc::new(Call {
            number,
            agent: agent.name.clone(),
            turn: last.map_or(number, |l| l.turn),
            request: match last {
                Some(last) if request.is_empty() => last.request.clone(),
                _ => request.chars().take(500).collect::<String>().into(),
            },
            code,
            began: Instant::now(),
            now: Mutex::default(),
            once,
        });
        calls.push_back(call.clone());
        if calls.len() > KEPT {
            calls.pop_front();
        }
        for a in lock(&self.0.agents).iter_mut().filter(|a| a.name == agent.name) {
            a.calls += 1;
        }
        call
    }

    /// Does all of it, on a thread of its own.
    fn work(&self, desk: &Desk, call: &Arc<Call>, planned: Option<Arc<State>>) -> Result<()> {
        let turn = self.0.host.take("AI").context("Another script is at work")?;
        let looked = Looked::default().at(&desk.now().scene);
        let watch = Watch {
            ai: self.clone(),
            call: call.clone(),
            paths: Paths::new(desk.now().source()),
            looked,
            allowed: HashSet::new(),
        };
        let mut work = Work::of_ai(desk, watch);
        let what = [("run", Value::Text(call.code.clone())), ("name", "script".into())];
        let failed = work.run(&turn, what.into_iter().map(|(n, v)| (n.into(), v)).collect());
        ensure!(!self.0.host.stopped(), "It was stopped");
        if let Some(why) = failed? {
            let text = |name| why.text(name).cloned().unwrap_or_default();
            let trace = text("trace");
            bail!("{}{}{trace}", text("say"), if trace.is_empty() { "" } else { "\n" });
        }
        let (from, made) = work.scenes()?;
        let changes = Changes::between(&from, &made);
        if let Some(planned) = planned {
            let meet = Changes::between(&planned.scene, &from).both(&changes);
            ensure!(
                meet.is_empty(),
                "What it changes was changed by somebody else since that version: {}. Read it again and plan anew",
                meet.iter().take(20).map(|n| &**n).collect::<Vec<_>>().join(", ")
            );
        }
        let dry = {
            let mut now = lock(&call.now);
            if now.label.is_empty() {
                now.label = work.label();
            }
            now.changes = changes.clone();
            now.dry
        };
        let known = contents(&call.code);
        if dry {
            lock(&self.0.tried).insert(known);
            return Ok(());
        }
        ensure!(
            changes.deleted.len() <= MANY || lock(&self.0.tried).contains(&known),
            "It would delete {} objects. Run the same script with dry_run first, look at what goes, and then run it",
            changes.deleted.len()
        );
        let label = lock(&call.now).label.clone();
        work.put(&format!("AI: {label}"), Who::Ai(call.number))
    }

    /// How a call went, for the AI.
    fn tell(&self, desk: &Desk, call: &Call) -> Said {
        let now = lock(&call.now).clone();
        let state = desk.now();
        let mut said = Map::default();
        if !now.printed.is_empty() {
            said.set("printed", now.printed.as_str().into());
        }
        let mut text = match (&now.wrong, now.done) {
            (_, false) => format!("Number {} is still at work.", call.number),
            (Some(why), _) => {
                said.set("why", Value::Text(why.clone()));
                format!("Number {} failed, and the scene is as it was.", call.number)
            }
            (None, _) if now.dry => format!("Number {} was only tried out: nothing was changed.", call.number),
            (None, _) if now.changes.is_empty() => format!("Number {} is done and changed nothing.", call.number),
            (None, _) => format!("Number {} is done, one step to take back.", call.number),
        };
        if !now.changes.is_empty() {
            let name = if now.dry { "it would have" } else { "it has" };
            said.set(name, now.changes.value());
        }
        text += &format!(" The scene is at version {}.", self.version(&state));
        Said {
            text,
            scene: (!said.is_empty()).then_some(Value::Map(said)),
            picture: None,
            bad: now.wrong.is_some(),
        }
    }

    /// Takes back what an AI did last: a step, or all of its last request.
    fn back(&self, desk: &Desk, agent: &Agent, args: &Map) -> Result<Said> {
        if let Some(number) = args.get("call").and_then(Value::number) {
            let running = self
                .running()
                .filter(|c| c.agent == agent.name && c.number as f64 == number);
            ensure!(
                running.is_some_and(|c| self.stop_call(&c)),
                "Number {number} does not run any more. Without call it takes back your last step"
            );
            return Ok(Said {
                text: format!("Number {number} ends now, and leaves the scene as it was."),
                ..Said::default()
            });
        }
        let history = desk.history();
        let done: HashSet<u64> = history.done.iter().filter_map(|(_, who)| who.call()).collect();
        let calls = self.calls();
        let mine = calls
            .iter()
            .filter(|c| c.agent == agent.name && done.contains(&c.number));
        let last = mine
            .clone()
            .next_back()
            .ok_or_else(|| anyhow!("There is no step of yours to take back"))?;
        let turn = args.text("what").is_some_and(|w| **w == *"request");
        let which: Vec<u64> = mine
            .filter(|c| {
                if turn {
                    c.turn == last.turn
                } else {
                    c.number == last.number
                }
            })
            .map(|c| c.number)
            .collect();
        let (to, did) = channel();
        desk.take_back_calls(which, Some(to));
        let names = did.recv()?.map_err(|e| anyhow!(e))?;
        Ok(Said {
            text: format!("Taken back. The scene is at version {}.", self.version(&desk.now())),
            scene: Some(Value::Map(
                [(
                    "taken back".into(),
                    Value::List(names.into_iter().map(Value::Text).collect()),
                )]
                .into_iter()
                .collect(),
            )),
            ..Said::default()
        })
    }
}

/// The clock beside a script of an AI.
struct Limit(Sender<()>, std::thread::JoinHandle<bool>);

impl Limit {
    /// The script is over. True: the clock ended it.
    fn over(self) -> bool {
        drop(self.0);
        self.1.join().unwrap_or(false)
    }
}

/// Lets the next script of an AI in, however this one ended.
struct Free<'a>(&'a Ai, &'a Desk);

impl Drop for Free<'_> {
    fn drop(&mut self) {
        lock(&self.0.0.busy).take();
        self.1.wake();
    }
}

/// Stands beside a script of an AI and looks at everything it does.
pub(crate) struct Watch {
    ai: Ai,
    call: Arc<Call>,
    paths: Paths,
    /// The scene as it was when it was last looked at for paths.
    looked: Looked,
    /// Files the person said yes to, for this script.
    allowed: HashSet<Name>,
}

impl Watch {
    /// Whether it may use this tool, with what its person set, now.
    pub fn may(&mut self, desk: &Desk, command: &Command, args: &Args) -> Result<()> {
        let level = self.ai.agent(&self.call.agent).level;
        let needs = |least: Level| {
            let name = Level::ALL.iter().find(|l| l.0 == least).expect("all are there").2;
            ensure!(
                level >= least,
                "{} needs the right \"{name}\". Only the person can give it, in the AI panel",
                command.name
            );
            Ok(())
        };
        match command.does() {
            Does::Reads => Ok(()),
            Does::Changes => {
                needs(Level::Change)?;
                let owner = args.0.get("owner").is_some_and(|o| *o != Value::Null);
                ensure!(!owner, "What an add-on keeps in the scene is for the add-on alone");
                Ok(())
            }
            Does::Addon => {
                needs(Level::Addons)?;
                let names = self.paths.in_inputs(&args.0);
                self.ask(desk, &format!("use {} with these files", command.name), names)
            }
            Does::Shows => bail!(
                "{} changes what the person sees, which is theirs. To see something yourself, use the tool look",
                command.name
            ),
            Does::Beyond if command.id == "undo" => Ok(()), // inside a script it only takes back its own
            Does::Beyond => bail!(
                "An AI can't use {}: it does more than change the open scene. The person can, in the window",
                command.name
            ),
        }
    }

    /// Looks for files that came into the scene since it last looked, before any of them can be read.
    pub fn look(&mut self, desk: &Desk, scene: &Scene) -> Result<()> {
        let now = self.looked.at(scene);
        if let Some(node) = paths::shut(&self.looked.scene, &now.scene) {
            bail!(
                "{} is an asset that can't be opened, so what it reads can't be looked at. An AI can't add or change one like that",
                scene.title(&node)
            );
        }
        if let Some(node) = paths::by_wire(&self.looked, &now) {
            bail!(
                "{} reads a file whose name comes in by a wire, and an AI can't choose a file that way. Put the whole path into \
                 the setting",
                now.scene.all().title(&node)
            );
        }
        let names = self.paths.new_ones(&self.looked.scene, &now.scene);
        self.ask(desk, "name these files in the scene, which reads or writes them", names)?;
        self.looked = now;
        Ok(())
    }

    fn ask(&mut self, desk: &Desk, what: &str, mut names: Vec<Name>) -> Result<()> {
        names.retain(|n| !self.allowed.contains(n));
        if names.is_empty() {
            return Ok(());
        }
        let first: Vec<&str> = names.iter().take(5).map(|n| &**n).collect();
        let list = first.join(", ");
        self.ai
            .ask(desk, &self.call, what, names.clone())
            .with_context(|| format!("Without asking, an AI can only name files in the scene's folder, or what the same setting names in the scene already. This is neither: {list}"))?;
        self.allowed.extend(names);
        Ok(())
    }

    pub fn print(&self, text: &str) {
        let printed = &mut lock(&self.call.now).printed;
        if printed.len() < SAID {
            let room = SAID - printed.len();
            printed.extend(text.chars().take(room));
            if text.len() > room {
                printed.push_str("\n... and more, which was left out. Print less, or what matters most first");
            }
        }
    }
}
