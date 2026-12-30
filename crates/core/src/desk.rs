// SPDX-License-Identifier: GPL-3.0-or-later
//! The scene's own thread: the one place where the scene changes.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use orrastra_scene::{Name, Scene, Value};

use crate::commands::{Args, Run, command};
use crate::{Edit, Jobs, Python, Reading, lock, reading};

const STEPS: usize = 1000; // to undo; each costs only what it changed

/// The scene and what goes with it, at one moment. It never changes: the next one replaces it.
#[derive(Clone, Default)]
pub struct State {
    pub scene: Scene,
    /// The nodes that are picked; the last is the one whose settings show.
    pub picked: Arc<[Name]>,
    pub file: Option<PathBuf>,
    /// Counts scenes, so two states with the same number hold the same scene.
    pub version: u64,
    /// The version that is in `file`.
    pub saved: u64,
    /// Names what undo and redo would do now.
    pub undo: Option<Name>,
    pub redo: Option<Name>,
}

/// Something to tell the person, in words.
#[derive(Clone, Debug)]
pub struct Notice {
    pub text: Name,
    pub bad: bool,
    pub at: Instant,
}

impl State {
    pub fn changed(&self) -> bool {
        self.version != self.saved
    }

    pub fn name(&self) -> String {
        let name = self.file.as_ref().and_then(|f| f.file_stem());
        name.map_or("untitled".into(), |n| n.to_string_lossy().into_owned())
    }
}

/// A command on its way.
#[derive(Clone, Debug)]
pub struct Ask {
    pub id: Name,
    pub args: Args,
    /// Commands with the same number belong to one drag. Each starts from where the drag began and takes the place of the
    /// one before.
    pub drag: Option<u64>,
}

enum Message {
    Ask(Ask),
    /// Another scene, and its file.
    Put(Scene, Option<PathBuf>),
    /// A version is on disk.
    Saved(u64, PathBuf),
    /// What a script made of this state. The answer: nothing when it was put in, or the state it has to be made from anew.
    Script {
        from: Arc<State>,
        made: Box<Edit>,
        asked: Vec<(Name, Args)>,
        last: bool,
        answer: Sender<Result<Option<Arc<State>>, String>>,
    },
    Over,
}

/// The way to the scene from any thread. Nothing here waits for long.
#[derive(Clone)]
pub struct Desk {
    to: Sender<Message>,
    shared: Arc<Shared>,
}

struct Shared {
    now: Mutex<Arc<State>>,
    reading: Mutex<Arc<Reading>>,
    query: Mutex<Name>,
    notice: Mutex<Option<Notice>>,
    slowest: Mutex<(Duration, Name)>,
    jobs: Jobs,
    python: Python,
    used: Mutex<Sender<Box<dyn Send>>>, // what is dropped by a thread of its own
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Desk {
    /// `wake` is called from other threads whenever there is something new to see.
    pub fn open(wake: impl Fn() + Send + Sync + 'static) -> Desk {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let (to, from) = channel();
        let (used, drops) = channel::<Box<dyn Send>>();
        let first = State {
            scene: Scene::new(),
            version: 1,
            saved: 1,
            ..State::default()
        };
        let desk = Desk {
            to,
            shared: Arc::new(Shared {
                now: Mutex::new(Arc::new(first)),
                reading: Mutex::default(),
                query: Mutex::new("".into()),
                notice: Mutex::default(),
                slowest: Mutex::default(),
                jobs: Jobs::new(cores - 1), // one stays free for the window and the scene
                python: Python::default(),
                used: Mutex::new(used),
                wake: Box::new(wake),
            }),
        };
        let mine = desk.clone();
        std::thread::spawn(move || drops.into_iter().for_each(drop));
        std::thread::Builder::new()
            .name("scene".into())
            .spawn(move || run(&mine, &from))
            .expect("a thread can start");
        desk
    }

    /// The newest state. Give one that you kept for a while to [`Desk::used`].
    pub fn now(&self) -> Arc<State> {
        lock(&self.shared.now).clone()
    }

    /// What the panels read of the newest scene that is worked out: a moment behind [`Desk::now`] after a change.
    pub fn reading(&self) -> Arc<Reading> {
        lock(&self.shared.reading).clone()
    }

    pub fn jobs(&self) -> &Jobs {
        &self.shared.jobs
    }

    pub fn python(&self) -> &Python {
        &self.shared.python
    }

    /// Drops this on another thread. The last to hold an old scene frees all of it, which can take long.
    pub fn used(&self, what: impl Send + 'static) {
        let _ = lock(&self.shared.used).send(Box::new(what));
    }

    /// Runs a command, from a button, a key or a menu. Inputs that are left out get their defaults.
    pub fn ask(&self, ask: Ask) {
        let _ = self.to.send(Message::Ask(ask)); // fails only while closing
    }

    /// The simple form of [`Desk::ask`].
    pub fn run<const N: usize>(&self, id: &str, args: [(&str, Value); N]) {
        self.ask(Ask {
            id: id.into(),
            args: args.into_iter().map(|(n, v)| (n.into(), v)).collect(),
            drag: None,
        });
    }

    /// Shows only objects whose name has this in it.
    pub fn filter(&self, query: &str) {
        *lock(&self.shared.query) = query.into();
        self.read_again();
    }

    pub fn notice(&self) -> Option<Notice> {
        lock(&self.shared.notice).clone()
    }

    /// Tells the person something.
    pub fn tell(&self, text: &str, bad: bool) {
        *lock(&self.shared.notice) = Some(Notice {
            text: text.into(),
            bad,
            at: Instant::now(),
        });
        self.wake();
    }

    /// The longest any command has kept the scene's thread, and which.
    pub fn slowest(&self) -> (Duration, Name) {
        lock(&self.shared.slowest).clone()
    }

    /// Ends jobs and scripts. Waits until what is being saved is on disk, so not for the window's thread.
    pub fn close(&self) {
        let _ = self.to.send(Message::Over);
        self.python().end();
        self.jobs().end();
    }

    pub(crate) fn wake(&self) {
        (self.shared.wake)();
    }

    pub(crate) fn put(&self, scene: Scene, file: Option<PathBuf>) {
        let _ = self.to.send(Message::Put(scene, file));
    }

    /// Opens a scene in a job. What is open now stays until the new one is there.
    pub(crate) fn open_file(&self, path: PathBuf) {
        let (desk, from) = (self.clone(), path.clone());
        let name = format!("Opening {}", file_name(&path));
        self.jobs().start(
            "open",
            &name,
            move |_| orrastra_scene::open(&from),
            move |scene| match scene {
                Ok(scene) => {
                    if let Some(format) = scene.newer() {
                        let text = format!(
                            "{} was saved by a newer Orrastra (format {format}). What this one doesn't know is kept, but not shown",
                            file_name(&path)
                        );
                        desk.tell(&text, true);
                    }
                    desk.put(scene, Some(path));
                }
                Err(e) => desk.tell(&format!("{e:#}"), true),
            },
        );
    }

    /// Saves the scene of this state in a job.
    pub(crate) fn save_file(&self, state: &State, path: PathBuf) {
        let (desk, to, from) = (self.clone(), path.clone(), state.file.clone());
        let (scene, version, name) = (state.scene.clone(), state.version, file_name(&path));
        self.jobs().must(
            &format!("Saving {name}"),
            move |_| {
                static ONE: Mutex<()> = Mutex::new(()); // two at once could end in the wrong order
                let _one = lock(&ONE);
                orrastra_scene::save(&scene, &to, from.as_deref())
            },
            move |did| match did {
                Ok(()) => {
                    let _ = desk.to.send(Message::Saved(version, path));
                    desk.tell(&format!("Saved {name}"), false);
                }
                Err(e) => desk.tell(&format!("{e:#}"), true),
            },
        );
    }

    /// Puts in what a script made. When the scene has changed since, everything it asked for is done again on the newer one.
    pub(crate) fn put_script(&self, mut from: Arc<State>, mut made: Edit, asked: Vec<(Name, Args)>) -> Result<()> {
        for round in 1.. {
            let (answer, put) = channel();
            let _ = self.to.send(Message::Script {
                from,
                made: Box::new(made),
                asked: asked.clone(),
                last: round == 5, // someone keeps dragging: the scene's thread does it, and they wait a moment
                answer,
            });
            let Some(newer) = put.recv()?.map_err(|e| anyhow!(e))? else {
                break;
            };
            made = again(&newer, &asked)?;
            from = newer;
        }
        Ok(())
    }

    fn read_again(&self) {
        let (state, old, desk) = (self.now(), self.reading(), self.clone());
        let query = lock(&self.shared.query).clone();
        let work = move |job: &crate::Job| reading::read(&state, &old, &query, job);
        self.jobs().start("reading", "Panels", work, move |read| {
            if let Ok(read) = read {
                let old = std::mem::replace(&mut *lock(&desk.shared.reading), Arc::new(read));
                desk.used(old);
                desk.wake();
            }
        });
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Does what a command says to a state: the same command on the same state always gives the same. Only for those that
/// change the scene or what is picked.
pub fn change(edit: &mut Edit, id: &str, args: &Args) -> Result<()> {
    let command = command(id).ok_or_else(|| anyhow!("There is no command {id}"))?;
    let args = command.fill(args)?;
    if let Some(why) = (command.refuses)(&edit.state)
        && !args.0.iter().any(|(n, v)| &**n == "nodes" && v.text() != Some(""))
    {
        bail!(why);
    }
    match command.run {
        Run::Change(run) => run(edit, &args),
        _ => bail!("{} changes nothing in the scene", command.name),
    }
}

fn again(state: &State, asked: &[(Name, Args)]) -> Result<Edit> {
    let mut edit = Edit::new(state.clone());
    for (id, args) in asked {
        change(&mut edit, id, args)?;
    }
    Ok(edit)
}

struct Step {
    name: Name,
    drag: Option<u64>,
    before: Arc<State>,
}

/// What only the scene's thread has.
struct Now {
    state: Arc<State>,
    versions: u64,
    undo: VecDeque<Step>,
    redo: VecDeque<Step>,
}

fn run(desk: &Desk, from: &Receiver<Message>) {
    let state = desk.now();
    let mut now = Now {
        versions: state.version,
        state,
        undo: VecDeque::new(),
        redo: VecDeque::new(),
    };
    let mut line = VecDeque::new();
    desk.read_again();
    loop {
        if line.is_empty() {
            let Ok(message) = from.recv() else { return };
            line.push_back(message);
        }
        line.extend(from.try_iter());
        let message = line.pop_front().expect("one was just put in");
        // In a drag only the newest counts, so those that waited too long are left out.
        if let (Message::Ask(a), Some(Message::Ask(b))) = (&message, line.front())
            && a.drag.is_some()
            && a.drag == b.drag
            && a.id == b.id
        {
            continue;
        }
        let began = Instant::now();
        let last = now.state.clone();
        let (id, did) = match message {
            Message::Over => return,
            Message::Ask(ask) => {
                // It works on a copy: when it fails or breaks, nothing has happened.
                let did = catch_unwind(AssertUnwindSafe(|| now.ask(desk, &ask)));
                let did = did.unwrap_or_else(|_| Err(anyhow!("Something in Orrastra broke; the scene is as it was")));
                (ask.id, did)
            }
            Message::Put(scene, file) => {
                let mut edit = Edit::new(State::clone(&now.state));
                *edit.scene() = scene;
                edit.pick(vec![]);
                edit.state.file = file;
                now.take(desk, edit, "Open", None); // what was open comes back with undo
                let state = Arc::make_mut(&mut now.state);
                state.saved = state.version;
                ("open".into(), Ok(()))
            }
            Message::Saved(version, path) => {
                let state = Arc::make_mut(&mut now.state);
                (state.saved, state.file) = (version, Some(path));
                ("saved".into(), Ok(()))
            }
            Message::Script {
                from,
                made,
                asked,
                last,
                answer,
            } => {
                let made = match (Arc::ptr_eq(&from, &now.state), last) {
                    (true, _) => Ok(Some(*made)),
                    (_, true) => again(&now.state, &asked).map(Some),
                    _ => Ok(None),
                };
                let said = match made {
                    Ok(Some(edit)) => {
                        now.take(desk, edit, "Script", None);
                        Ok(None)
                    }
                    Ok(None) => Ok(Some(now.state.clone())),
                    Err(e) => Err(format!("{e:#}")),
                };
                let _ = answer.send(said); // the script may be gone
                ("script".into(), Ok(()))
            }
        };
        if let Err(e) = did {
            desk.tell(&format!("{e:#}"), true);
        }
        let took = began.elapsed();
        {
            let mut slowest = lock(&desk.shared.slowest);
            if took > slowest.0 {
                *slowest = (took, id);
            }
        }
        if !Arc::ptr_eq(&last, &now.state) {
            let (undo, redo) = (now.undo.back(), now.redo.back());
            let names = (undo.map(|s| s.name.clone()), redo.map(|s| s.name.clone()));
            let state = Arc::make_mut(&mut now.state);
            (state.undo, state.redo) = names;
            let old = std::mem::replace(&mut *lock(&desk.shared.now), now.state.clone());
            desk.used(old);
            if last.version != now.state.version {
                desk.read_again();
            }
            desk.wake();
        }
        desk.used(last);
    }
}

impl Now {
    fn ask(&mut self, desk: &Desk, ask: &Ask) -> Result<()> {
        let command = command(&ask.id).ok_or_else(|| anyhow!("There is no command {}", ask.id))?;
        if let Run::Outside(run) = command.run {
            if let Some(why) = (command.refuses)(&self.state) {
                bail!(why);
            }
            match command.id {
                "undo" => self.back(desk, true),
                "redo" => self.back(desk, false),
                _ => run(desk, &self.state, &command.fill(&ask.args)?)?,
            }
            return Ok(());
        }
        let goes_on = ask.drag.is_some() && self.undo.back().is_some_and(|s| s.drag == ask.drag);
        let from = match self.undo.back() {
            Some(step) if goes_on => &step.before,
            _ => &self.state,
        };
        let mut edit = Edit::new(State::clone(from));
        change(&mut edit, &ask.id, &ask.args)?;
        if goes_on && let Some(step) = self.undo.pop_back() {
            desk.used(std::mem::replace(&mut self.state, step.before));
        }
        self.take(desk, edit, command.name, ask.drag);
        Ok(())
    }

    /// Makes this the newest state, and a step to undo when the scene changed.
    fn take(&mut self, desk: &Desk, mut edit: Edit, name: &str, drag: Option<u64>) {
        if edit.changed {
            self.undo.push_back(Step {
                name: name.into(),
                drag,
                before: self.state.clone(),
            });
            if self.undo.len() > STEPS {
                desk.used(self.undo.pop_front().map(|s| s.before));
            }
            desk.used(self.redo.drain(..).map(|s| s.before).collect::<Vec<_>>());
            self.versions += 1;
            edit.state.version = self.versions;
        }
        self.state = Arc::new(edit.state);
    }

    fn back(&mut self, desk: &Desk, undo: bool) {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(step) = from.pop_back() else { return };
        to.push_back(Step {
            name: step.name,
            drag: None,
            before: self.state.clone(),
        });
        let mut state = State::clone(&step.before);
        if state.file == self.state.file {
            state.saved = self.state.saved; // saving is not undone
        }
        self.state = Arc::new(state);
        desk.used(step.before);
    }
}
