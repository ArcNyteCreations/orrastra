// SPDX-License-Identifier: GPL-3.0-or-later
//! The scene's own thread: the one place where the scene changes.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_nodes::Engine;
use orrastra_scene::{Map, Name, Scene, Stamp, Touched, Value};
use orrastra_store::Store;

use crate::commands::{Args, Command, Run, command, switched, unknown};
use crate::events::{self, Allow, Events, SceneScript};
use crate::journal::{Done, Journal, Moment, Origin, Session};
use crate::preferences::{Drawer, PreferenceChange, Preferences};
use crate::rights::Rights;
use crate::sessions::{self, Back, Then};
use crate::{Addons, Conflict, Edit, Folders, Jobs, Python, Reading, Scripts, Urgency, lock, python, reading};

/// Dropping as many undone steps is told.
const WORTH_SAYING: usize = 4;
const PICKS: usize = 100; // to go back to
const MESSAGES: usize = 200; // to read again

/// The scene and what goes with it, at one moment. It never changes: the next one replaces it.
#[derive(Clone, Default)]
pub struct State {
    pub scene: Scene,
    /// The objects that are picked, in the order they were picked.
    pub picked: Arc<[Name]>,
    /// The one of them that others go by: its settings show, and it stays in a join. It can be one that is not picked.
    pub active: Option<Name>,
    /// The nodes that are picked in the node editor.
    pub nodes: Arc<[Name]>,
    /// The collections that are picked in the scene list. The last is the active one: what is made goes into it. None: the
    /// scene itself.
    pub collections: Arc<[Name]>,
    pub file: Option<PathBuf>,
    /// Which opened scene it is. All its versions share the file, also after undo.
    pub opened: u64,
    /// Counts scenes, so two states with the same number hold the same scene.
    pub version: u64,
    /// The version that is in `file`.
    pub saved: u64,
    /// Names what undo and redo would do now.
    pub undo: Option<Name>,
    pub redo: Option<Name>,
    /// How many undone steps the last change dropped. They can be brought back until the next one.
    pub spare: usize,
    /// The last thing done, when it can be done over with other inputs.
    pub last: Option<Arc<Last>>,
    /// Names what Repeat Last would do.
    pub repeat: Option<Name>,
}

/// A command that was done, and with what.
pub struct Last {
    pub command: &'static Command,
    pub args: Args,
    /// What was picked before it.
    pub picked: Arc<[Name]>,
    pub collections: Arc<[Name]>,
    /// The ids of what it made.
    pub made: Vec<Name>,
}

impl Last {
    fn new(command: &'static Command, args: Args, before: &State, edit: &Edit) -> Last {
        Last {
            command,
            args,
            picked: before.picked.clone(),
            collections: before.collections.clone(),
            made: edit.made.clone(),
        }
    }
}

/// Who did something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Person,
    Script,
    Addon,
}

/// The steps done, oldest first, and those undone, the next one first.
#[derive(Clone, Default)]
pub struct History {
    pub done: Vec<(Name, Who)>,
    pub undone: Vec<(Name, Who)>,
    /// What each of `done` was, where that was one command.
    pub did: Vec<Option<Arc<Last>>>,
    /// Steps before these were dropped.
    pub dropped: bool,
    /// The names under which the scene is held, to fetch it again. The oldest first.
    pub marks: Vec<Name>,
    /// What the steps hold.
    pub bytes: usize,
}

/// Something to tell the person, in words.
#[derive(Clone, Debug)]
pub struct Notice {
    pub text: Name,
    pub bad: bool,
    /// When it was said last, and how many times in a row.
    pub at: Instant,
    pub times: usize,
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

pub(crate) enum Message {
    Ask(Ask),
    /// Takes back this drag, if it is the last step.
    TakeBack(u64),
    /// Another scene, its file and what that was like, the version it was asked for in place of, and whether it is in its file
    /// as it is.
    Put(Scene, Option<(PathBuf, Option<Stamp>)>, u64, bool),
    /// A session is read back from disk. The version it was asked for in place of.
    Back(Box<Back>, u64),
    /// A version is on disk.
    Saved(Saved),
    /// What a script made of this state. The answer: nothing when it was put in, or the state it has to be made from anew.
    Script {
        from: Arc<State>,
        made: Box<Edit>,
        asked: Asked,
        name: Name,
        who: Who,
        last: bool,
        answer: Sender<Result<Option<Arc<State>>, String>>,
    },
    /// Something went wrong elsewhere, in words.
    Tell(String),
    /// Only answers.
    Here(Sender<()>),
    /// Everything before this is done.
    Over(Sender<()>),
}

pub(crate) struct Saved {
    opened: u64,
    version: u64,
    path: PathBuf,
    turn: u64,
    stamp: Option<Stamp>,
}

/// Where a script saved the scene it works on, or opened it from.
#[derive(Clone)]
pub(crate) struct OnDisk {
    pub path: Option<PathBuf>,
    pub turn: u64,
    /// What the file was like then.
    pub stamp: Option<Stamp>,
    /// It is there as it is now.
    pub newest: bool,
}

/// What is picked: the objects, the active one, the nodes.
pub(crate) type Picked = (Arc<[Name]>, Option<Name>, Arc<[Name]>);

/// And the collections: what comes back after a crash.
pub(crate) type WholePick = (Picked, Arc<[Name]>);

impl State {
    pub(crate) fn all_picked(&self) -> Picked {
        (self.picked.clone(), self.active.clone(), self.nodes.clone())
    }

    /// The same, with the collections.
    pub(crate) fn whole_pick(&self) -> WholePick {
        (self.all_picked(), self.collections.clone())
    }

    /// Picks as it was, but for what is gone.
    pub(crate) fn pick_again(&mut self, picked: &Picked) {
        let mut edit = Edit::new(std::mem::take(self));
        (edit.state.picked, edit.state.active, edit.state.nodes) = picked.clone();
        edit.pick_what_is_left();
        *self = edit.state;
    }
}

/// What a script asked for, in order, to do it again on a newer scene.
#[derive(Clone)]
pub(crate) struct Asked {
    /// What was picked when it began. A script means that, whatever the person picks meanwhile.
    pub picked: Picked,
    pub collections: Arc<[Name]>,
    /// Each command, with the ids it gives to what it makes.
    pub commands: Vec<(Name, Args)>,
    /// The place among the commands, and what the question's answer was, as a number made from it.
    pub questions: Vec<(usize, Name, Args, u64)>,
}

/// The way to the scene from any thread. Nothing here waits for long.
#[derive(Clone)]
pub struct Desk {
    to: Sender<Message>,
    pub(crate) shared: Arc<Shared>,
}

/// How Orrastra was started.
#[derive(Clone, Copy, Debug, Default)]
pub struct Start {
    /// No add-ons, and no script runs by itself.
    pub safe: bool,
    /// Add-ons can't go online, whatever the person allowed.
    pub offline: bool,
    /// Only a script runs, which can run again: what is done is not kept for after a crash.
    pub passing: bool,
}

fn of_gb(gb: f64) -> u64 {
    (gb * f64::from(1 << 30)) as u64
}

/// Saves are done one at a time, each in its turn.
#[derive(Default)]
struct Saves {
    turns: u64,
    done: HashMap<PathBuf, u64>,
    /// What each file was like when it was opened or saved here, and in which opened scene.
    stamps: HashMap<PathBuf, (u64, Stamp)>,
}

/// Whether the panels are being read, and whether there is something newer to read after that.
#[derive(Default)]
struct Reads {
    now: bool,
    again: bool,
}

pub(crate) struct Shared {
    now: Mutex<Arc<State>>,
    reading: Mutex<Arc<Reading>>,
    reads: Mutex<Reads>,
    frame: AtomicU64,                  // the one the person is at, as bits
    behind: AtomicU64,                 // what was asked for and is not done
    messages: Mutex<VecDeque<Notice>>, // the newest last
    preferences: Mutex<Arc<Preferences>>,
    drawer: Mutex<Option<Drawer>>,         // where those are on disk
    changes: Mutex<Vec<PreferenceChange>>, // of those, on their way there
    /// What windows keep in the file outside undo, and the opened scene it belongs to.
    pub kept: Mutex<(u64, Map)>,
    history: Mutex<Arc<History>>,
    slowest: Mutex<(Duration, Name)>,
    store: Store,
    jobs: Jobs,
    engine: Engine,
    python: Python,
    scripts: Scripts,
    addons: Addons,
    rights: Rights,
    events: Events,
    folders: Option<Folders>,
    safe: AtomicBool,
    over: AtomicBool,
    window: Mutex<Option<Vec<(&'static Command, Args)>>>,
    saves: Mutex<Saves>,
    used: Mutex<Sender<Box<dyn Send>>>, // what is dropped by a thread of its own
    wake: Arc<dyn Fn() + Send + Sync>,
    journal: Option<Journal>,
    pub conflict: Mutex<Option<Conflict>>,
}

impl Desk {
    /// A desk that keeps nothing of its own on disk.
    pub fn open(wake: impl Fn() + Send + Sync + 'static) -> Desk {
        Desk::open_in(None, Start::default(), wake)
    }

    /// The same with what belongs to the person. What is done goes into a session in the folders, so a crash doesn't cost it. Without
    /// folders nothing is read or written there.
    pub fn open_in(folders: Option<Folders>, start: Start, wake: impl Fn() + Send + Sync + 'static) -> Desk {
        let drawer = folders.as_ref().map(Drawer::of);
        let (preferences, wrong) = drawer.as_ref().map(Drawer::open).unwrap_or_default();
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let (to, from) = channel();
        let (used, drops) = channel::<Box<dyn Send>>();
        let first = State {
            scene: Scene::new(),
            version: 1,
            saved: 1,
            ..State::default()
        };
        let (wake, store) = (Arc::new(wake), crate::memory::open(folders.as_ref(), &preferences));
        let jobs = Jobs::new(cores - 1, store.budget()); // one stays free for the window and the scene
        let engine = Engine::new(&jobs, &store, &[], {
            let wake = wake.clone();
            move || wake()
        });
        let journal = folders.as_ref().filter(|_| !start.passing).map(|folders| {
            let wake = wake.clone();
            Journal::start(folders.local.join("sessions"), move || wake())
        });
        let failed = {
            let to = to.clone();
            move |why: String| drop(to.send(Message::Tell(why)))
        };
        let rights = folders.as_ref().map(|f| f.local.join("scripts.json"));
        let rights = Rights::open(rights, start.offline, failed.clone());
        let addons = folders.as_ref().map(|f| f.local.join("addons"));
        let desk = Desk {
            to,
            shared: Arc::new(Shared {
                now: Mutex::new(Arc::new(first)),
                reading: Mutex::default(),
                reads: Mutex::default(),
                frame: AtomicU64::new(f64::NAN.to_bits()),
                behind: AtomicU64::new(0),
                messages: Mutex::default(),
                preferences: Mutex::new(Arc::new(preferences)),
                drawer: Mutex::new(drawer),
                changes: Mutex::default(),
                kept: Mutex::default(),
                history: Mutex::default(),
                slowest: Mutex::default(),
                store,
                jobs,
                engine,
                python: Python::new(of_gb(rights.memory())),
                scripts: Scripts::open(folders.as_ref().map(|f| f.person.join("scripts")), failed),
                addons: Addons::new(addons, rights.clone()),
                rights,
                events: Events::default(),
                folders,
                safe: AtomicBool::new(start.safe),
                over: AtomicBool::new(false),
                window: Mutex::default(),
                saves: Mutex::default(),
                used: Mutex::new(used),
                wake,
                journal,
                conflict: Mutex::default(),
            }),
        };
        let mine = desk.clone();
        std::thread::spawn(move || drops.into_iter().for_each(drop));
        std::thread::Builder::new()
            .name("scene".into())
            .spawn(move || run(&mine, &from))
            .expect("a thread can start");
        wrong.iter().for_each(|w| desk.tell(w, true));
        desk
    }

    pub fn folders(&self) -> Option<&Folders> {
        self.shared.folders.as_ref()
    }

    /// What the person chose, as it is now.
    pub fn preferences(&self) -> Arc<Preferences> {
        lock(&self.shared.preferences).clone()
    }

    /// Changes preferences. They count at once, and are written down by a job.
    pub fn prefer(&self, changes: impl IntoIterator<Item = PreferenceChange>) {
        let changes: Vec<PreferenceChange> = changes.into_iter().collect();
        if changes.is_empty() {
            return;
        }
        let before = {
            let mut now = lock(&self.shared.preferences);
            let new = Arc::new(now.with(&changes));
            std::mem::replace(&mut *now, new)
        };
        self.follow_limits(&before);
        self.wake();
        let Some(drawer) = lock(&self.shared.drawer).clone() else {
            return;
        };
        lock(&self.shared.changes).extend(changes);
        let (desk, all) = (self.clone(), self.clone());
        self.jobs().must(
            "Saving preferences",
            move |_| {
                static ONE: Mutex<()> = Mutex::new(());
                let _one = lock(&ONE);
                let changes = std::mem::take(&mut *lock(&all.shared.changes));
                if changes.is_empty() {
                    return Ok(()); // the job before took them along
                }
                let did = drawer.save(&changes, &all.preferences());
                if did.is_err() {
                    lock(&all.shared.changes).splice(0..0, changes); // with the next ones
                }
                did
            },
            move |did| {
                if let Err(e) = did {
                    desk.tell(
                        &format!("Your preferences could not be saved: {e:#}. They count until you close"),
                        true,
                    );
                }
            },
        );
    }

    /// Keys are looked at again, now that there are tools of other add-ons.
    pub(crate) fn tools_changed(&self) {
        let mut now = lock(&self.shared.preferences);
        *now = Arc::new(now.with(&[]));
    }

    /// Everything as it comes with Orrastra, and nothing the person changes from here on is written down.
    pub fn use_factory(&self) {
        *lock(&self.shared.drawer) = None;
        let before = std::mem::take(&mut *lock(&self.shared.preferences));
        self.follow_limits(&before);
    }

    /// The newest state. Give one that you kept for a while to [`Desk::used`].
    pub fn now(&self) -> Arc<State> {
        lock(&self.shared.now).clone()
    }

    /// What the panels read of the newest scene that is worked out: a moment behind [`Desk::now`] after a change.
    pub fn reading(&self) -> Arc<Reading> {
        lock(&self.shared.reading).clone()
    }

    pub(crate) fn store(&self) -> &Store {
        &self.shared.store
    }

    pub fn jobs(&self) -> &Jobs {
        &self.shared.jobs
    }

    /// Works out nodes for whoever shows something.
    pub fn engine(&self) -> &Engine {
        &self.shared.engine
    }

    pub(crate) fn journal(&self) -> Option<&Journal> {
        self.shared.journal.as_ref()
    }

    pub fn python(&self) -> &Python {
        &self.shared.python
    }

    pub fn scripts(&self) -> &Scripts {
        &self.shared.scripts
    }

    pub fn addons(&self) -> &Addons {
        &self.shared.addons
    }

    /// Loads add-ons, opens this file if there is one, and runs the person's start scripts on it. All of it goes on beside the
    /// window, and can't hold it up.
    pub fn begin(&self, file: Option<PathBuf>) {
        let (desk, going, over) = (self.clone(), self.shared.events.go_on(), self.now().version);
        std::thread::spawn(move || {
            desk.begin_here(|desk| {
                let Some(file) = file else { return };
                let (open, opens) = channel::<()>();
                desk.open_file(file, over, move || drop(open));
                while !desk.over() && opens.recv_timeout(Duration::from_millis(20)) == Err(RecvTimeoutError::Timeout) {}
                desk.settle();
            });
            drop(going);
        });
    }

    /// The same here and now, with a way of its own to open something.
    pub fn begin_here(&self, open: impl FnOnce(&Desk)) {
        match self.folders() {
            Some(folders) => events::start(self, folders, open),
            None => open(self),
        }
        self.wake();
    }

    /// Whether this start goes without add-ons and without scripts that run by themselves.
    pub fn safe(&self) -> bool {
        self.shared.safe.load(Ordering::Acquire)
    }

    pub(crate) fn be_safe(&self) {
        self.shared.safe.store(true, Ordering::Release);
    }

    /// Whether Orrastra closes. Nothing new begins then.
    pub(crate) fn over(&self) -> bool {
        self.shared.over.load(Ordering::Acquire)
    }

    /// The scripts of the scene that would run by themselves, and wait for the person's word.
    pub fn waiting(&self) -> Arc<[SceneScript]> {
        self.shared.events.waiting()
    }

    pub fn allow(&self, how: Allow) {
        self.shared.events.allow(self, &self.shared.rights, how);
    }

    /// Waits for the scripts that run by themselves.
    pub fn wait_for_events(&self) {
        while self.shared.events.going() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn happened(&self, event: &'static str) {
        if !self.safe() {
            self.shared.events.happened(self, &self.shared.rights, event);
        }
    }

    /// What a script and each add-on may have, in GB. 0 sets no limit.
    pub(crate) fn set_memory(&self, gb: f64) {
        self.shared.rights.set_memory(gb);
        self.python().host().change(of_gb(gb), Value::Null);
        self.addons().set_memory(self);
    }

    /// Drops this on another thread. The last to hold an old scene frees all of it, which can take long.
    pub fn used(&self, what: impl Send + 'static) {
        let _ = lock(&self.shared.used).send(Box::new(what));
    }

    /// Runs a command, from a button, a key or a menu. Inputs that are left out get their defaults.
    pub fn ask(&self, mut ask: Ask) {
        ask.args = ask.args.at(self.frame());
        self.tell_scene(Message::Ask(ask));
    }

    /// The frame the person is at now. Commands work on the scene as it is then.
    pub fn go_to(&self, frame: f64) {
        self.shared.frame.store(frame.to_bits(), Ordering::Release);
    }

    pub(crate) fn frame(&self) -> Option<f64> {
        let frame = f64::from_bits(self.shared.frame.load(Ordering::Acquire));
        frame.is_finite().then_some(frame)
    }

    /// Takes back all of a drag that was given up. Nothing happens when something else was done since.
    pub fn take_back(&self, drag: u64) {
        self.tell_scene(Message::TakeBack(drag));
    }

    pub(crate) fn tell_scene(&self, what: Message) {
        self.shared.behind.fetch_add(1, Ordering::AcqRel);
        let _ = self.to.send(what); // fails only while closing
    }

    /// Whether [`Desk::now`] lacks something that was already asked for. It is there in a moment.
    pub fn behind(&self) -> bool {
        self.shared.behind.load(Ordering::Acquire) > 0
    }

    /// The simple form of [`Desk::ask`].
    pub fn run<const N: usize>(&self, id: &str, args: [(&str, Value); N]) {
        self.ask(Ask {
            id: id.into(),
            args: args.into_iter().map(|(n, v)| (n.into(), v)).collect(),
            drag: None,
        });
    }

    /// Keeps something about how this scene is shown, such as which rows are open. It goes into the file with the next save, and
    /// is no change of the scene: nothing to undo, and no reason to save. [`Desk::kept`] gives it back.
    pub fn keep(&self, opened: u64, name: &str, value: Value) {
        let mut kept = lock(&self.shared.kept);
        if opened < kept.0 || opened == kept.0 && kept.1.get(name) == Some(&value) {
            return; // of the scene before, which this window still showed, or said already
        }
        if kept.0 != opened {
            *kept = (opened, Map::default());
        }
        kept.1.set(name, value);
        drop(kept);
        self.tell_view();
    }

    /// What windows kept about how this scene is shown: from its file, or as it was when a crash ended it.
    pub fn kept(&self, state: &State, name: &str) -> Option<Value> {
        let kept = lock(&self.shared.kept);
        let since = kept.1.get(name).filter(|_| kept.0 == state.opened);
        let saved = || match state.scene.top("window") {
            Some(Value::Map(window)) => window.get(name),
            _ => None,
        };
        since.or_else(saved).cloned()
    }

    /// The steps there are to undo and redo.
    pub fn history(&self) -> Arc<History> {
        lock(&self.shared.history).clone()
    }

    /// What the person was told last.
    pub fn notice(&self) -> Option<Notice> {
        lock(&self.shared.messages).back().cloned()
    }

    /// What the person was told, the newest last.
    pub fn messages(&self) -> Vec<Notice> {
        lock(&self.shared.messages).iter().cloned().collect()
    }

    /// Tells the person something.
    pub fn tell(&self, text: &str, bad: bool) {
        {
            let mut all = lock(&self.shared.messages);
            let again = all.pop_back_if(|last| *last.text == *text && last.bad == bad);
            all.push_back(Notice {
                text: text.into(),
                bad,
                at: Instant::now(),
                times: again.map_or(1, |last| last.times + 1),
            });
            if all.len() > MESSAGES {
                all.pop_front();
            }
        }
        self.wake();
    }

    /// The longest any command has kept the scene's thread, and which.
    pub fn slowest(&self) -> (Duration, Name) {
        lock(&self.shared.slowest).clone()
    }

    /// Ends jobs and scripts, when the person is done. Waits until what is being saved is on disk, so not for the window's thread.
    pub fn close(&self) {
        self.finish(true);
    }

    /// Ends it all. `done` says that the person needs what is not saved no more. False when the journal is not on disk.
    pub(crate) fn finish(&self, done: bool) -> bool {
        let (over, ended) = channel();
        if self.to.send(Message::Over(over)).is_ok() {
            let _ = ended.recv(); // a save that was just asked for is a job by now
        }
        self.shared.over.store(true, Ordering::Release);
        self.python().host().end();
        self.jobs().end();
        let kept = self.journal().is_none_or(|j| j.end(done));
        self.addons().end();
        // One that was just about to begin is ended too, and the start takes its mark away.
        let until = Instant::now() + Duration::from_secs(2);
        while self.shared.events.going() && Instant::now() < until {
            self.python().host().end();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.scripts().flush();
        self.shared.rights.flush();
        self.store().close();
        kept
    }

    /// Asks the window for another picture, from any thread.
    pub fn wake(&self) {
        (self.shared.wake)();
    }

    /// `over` is the version that was open when this was asked for. What was changed since is not taken away.
    pub(crate) fn put(&self, scene: Scene, file: Option<(PathBuf, Option<Stamp>)>, over: u64, saved: bool) {
        let _ = self.to.send(Message::Put(scene, file, over, saved));
    }

    /// Opens a scene in a job. What is open now stays until the new one is there. `then` is dropped when that is over, however it
    /// went, and called when it was not stopped.
    pub(crate) fn open_file(&self, path: PathBuf, over: u64, then: impl FnOnce() + Send + 'static) {
        let path = std::path::absolute(&path).unwrap_or(path); // it has to be found after a crash, wherever that start is from
        let (desk, from) = (self.clone(), path.clone());
        let (folders, mine) = (self.folders().cloned(), self.session());
        let name = format!("Opening {}", file_name(&path));
        self.jobs().start(
            "open",
            &name,
            Urgency::Hand,
            move |_| {
                let stamp = Stamp::of(&from).ok(); // first: what is changed while it is read counts as changed
                let scene = orrastra_scene::open(&from)?;
                let twice = folders.is_some_and(|f| sessions::others(&f.local.join("sessions"), &from, mine.as_deref()));
                Ok((scene, stamp, twice))
            },
            move |did| {
                match did {
                Ok((scene, stamp, twice)) => {
                    if let Some(format) = scene.newer() {
                        let text = format!(
                            "{} was saved by a newer Orrastra (format {format}). What this one doesn't know is kept, but not shown",
                            file_name(&path)
                        );
                        desk.tell(&text, true);
                    }
                    if twice {
                        let text = format!(
                            "{} is also open in another Orrastra. Whoever saves second is asked first",
                            file_name(&path)
                        );
                        desk.tell(&text, true);
                    }
                    desk.put(scene, Some((path, stamp)), over, true);
                }
                Err(e) => desk.tell(&format!("{e:#}"), true),
                }
                then();
            },
        );
    }

    /// Opens a scene and waits until it is there, for a program without a window.
    pub fn open_now(&self, path: &Path) -> Result<()> {
        let stamp = Stamp::of(path).ok();
        let scene = orrastra_scene::open(path)?;
        self.put(scene, Some((path.into(), stamp)), self.now().version, true);
        self.settle();
        ensure!(
            self.now().file.as_deref() == Some(path),
            "{} was not opened",
            file_name(path)
        );
        Ok(())
    }

    /// Saves the scene to its file and waits for it.
    pub fn save_now(&self) -> Result<()> {
        let now = self.now();
        let path = now
            .file
            .clone()
            .ok_or_else(|| anyhow!("The scene has no file to save it to"))?;
        let (opened, version) = (now.opened, now.version);
        let (turn, stamp) = self.write_file(&self.whole(&now), &path, Some(&path), Some(opened))?;
        let _ = self.to.send(Message::Saved(Saved {
            opened,
            version,
            path,
            turn,
            stamp,
        }));
        self.settle();
        Ok(())
    }

    /// Waits until the scene's thread has done everything it was told so far.
    fn settle(&self) {
        let (done, wait) = channel();
        if self.to.send(Message::Here(done)).is_ok() {
            let _ = wait.recv();
        }
    }

    /// Saves the scene of this state in a job. When someone else changed the file since it was opened, the person is asked first,
    /// and with `replace` theirs is kept beside it.
    pub(crate) fn save_file(&self, state: &State, path: PathBuf, replace: bool) {
        let path = std::path::absolute(&path).unwrap_or(path);
        *lock(&self.shared.conflict) = None;
        let (desk, to, from) = (self.clone(), path.clone(), state.file.clone());
        let (scene, version, opened, name) = (self.whole(state), state.version, state.opened, file_name(&path));
        let (turn, all) = (self.turn(), self.clone());
        self.jobs().must(
            &format!("Saving {name}"),
            move |_| all.write(&scene, &to, from.as_deref(), Some(opened), turn, replace),
            move |did| match did {
                Ok(stamp) => {
                    let _ = desk.to.send(Message::Saved(Saved {
                        stamp,
                        opened,
                        version,
                        path,
                        turn,
                    }));
                    desk.tell(&format!("Saved {name}"), false);
                }
                Err(e) if e.is::<Conflict>() => {
                    *lock(&desk.shared.conflict) = e.downcast().ok();
                    desk.wake();
                }
                Err(e) => desk.tell(&format!("{e:#}"), true),
            },
        );
    }

    /// The scene of this state with what the window keeps in its file.
    pub(crate) fn whole(&self, state: &State) -> Scene {
        let mut scene = state.scene.clone();
        let kept = lock(&self.shared.kept).clone();
        if kept.0 == state.opened && !kept.1.is_empty() {
            let mut window = match scene.top("window") {
                Some(Value::Map(window)) => window.clone(),
                _ => Map::default(),
            };
            kept.1.iter().for_each(|(name, value)| window.set(name, value.clone()));
            scene.set_top("window", Value::Map(window));
        }
        scene
    }

    /// The place of a save among all of them.
    fn turn(&self) -> u64 {
        let mut saves = lock(&self.shared.saves);
        saves.turns += 1;
        saves.turns
    }

    /// Writes a scene to a file, one at a time, and says what the file is like then. `opened` is the scene the file was opened as,
    /// if it was: when someone else changed it since, this fails with [`Conflict`], or with `replace` keeps theirs beside it.
    fn write(
        &self,
        scene: &Scene,
        to: &Path,
        from: Option<&Path>,
        opened: Option<u64>,
        turn: u64,
        replace: bool,
    ) -> Result<Option<Stamp>> {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = lock(&ONE);
        let (newest, known) = {
            let saves = lock(&self.shared.saves);
            (saves.done.get(to).copied(), saves.stamps.get(to).cloned())
        };
        if newest.is_some_and(|n| n > turn) {
            return Ok(known.map(|(_, stamp)| stamp)); // a later save is there already
        }
        if let Some((_, stamp)) = known.filter(|(of, _)| Some(*of) == opened)
            && to.exists()
            && !stamp.still(to)?
        {
            if !replace {
                let theirs = Stamp::of(to)?;
                bail!(Conflict {
                    file: to.into(),
                    bytes: theirs.bytes,
                    written: theirs.written,
                });
            }
            keep_theirs(to)?;
        }
        if let Some(journal) = self.journal() {
            journal.whole(); // it may still start from the file as it was opened, and this is about to be another
        }
        orrastra_scene::save(scene, to, from)?;
        let stamp = Stamp::of(to).ok();
        let mut saves = lock(&self.shared.saves);
        saves.done.insert(to.into(), turn);
        match (&stamp, opened) {
            (Some(stamp), Some(opened)) => drop(saves.stamps.insert(to.into(), (opened, stamp.clone()))),
            (None, Some(_)) => drop(saves.stamps.remove(to)),
            (_, None) => {}
        }
        Ok(stamp)
    }

    /// Saves a scene here and now, for a script. Gives its place among all saves.
    pub(crate) fn write_file(
        &self,
        scene: &Scene,
        to: &Path,
        from: Option<&Path>,
        opened: Option<u64>,
    ) -> Result<(u64, Option<Stamp>)> {
        let turn = self.turn();
        let stamp = self.write(scene, to, from, opened, turn, false)?;
        Ok((turn, stamp))
    }

    /// Has the window do something of its own for a script, with its next picture.
    pub(crate) fn ask_window(&self, command: &'static Command, args: Args) -> Result<()> {
        let mut asked = lock(&self.shared.window);
        let line = asked.as_mut();
        line.ok_or_else(|| anyhow!("{} needs a window, and there is none", command.name))?
            .push((command, args));
        self.wake();
        Ok(())
    }

    /// What scripts asked the window for since it last looked. Whoever calls this is the window.
    pub fn for_window(&self) -> Vec<(&'static Command, Args)> {
        lock(&self.shared.window).replace(vec![]).unwrap_or_default()
    }

    /// Puts in what a script made. When the scene has changed since, everything it asked for is done again on the newer one.
    pub(crate) fn put_script(
        &self,
        mut from: Arc<State>,
        mut made: Edit,
        asked: Asked,
        name: &str,
        who: Who,
    ) -> Result<()> {
        let saved = made.saved.clone();
        for round in 1.. {
            let (answer, put) = channel();
            let _ = self.to.send(Message::Script {
                from,
                made: Box::new(made),
                asked: asked.clone(),
                name: name.into(),
                who,
                last: round == 5, // someone keeps dragging: the scene's thread does it, and they wait a moment
                answer,
            });
            let Some(newer) = put.recv()?.map_err(|e| anyhow!(e))? else {
                break;
            };
            made = again(self, &newer, &asked)?;
            made.saved = saved.clone().map(|s| OnDisk { newest: false, ..s });
            from = newer;
        }
        Ok(())
    }

    /// Has the panels read the newest scene. What is being read gets done first: in a drag there is always a newer one, and
    /// stopping for each would show none of them.
    fn read_again(&self) {
        {
            let mut reads = lock(&self.shared.reads);
            if std::mem::replace(&mut reads.now, true) {
                reads.again = true;
                return;
            }
        }
        let ends = ReadEnds(self.clone());
        let (state, old, desk) = (self.now(), self.reading(), self.clone());
        let work = move |job: &Arc<crate::Job>| reading::read(&state, &old, job);
        self.jobs()
            .start("reading", "Panels", Urgency::Window, work, move |read| {
                let _ends = ends;
                if let Ok(read) = read {
                    let old = std::mem::replace(&mut *lock(&desk.shared.reading), Arc::new(read));
                    desk.used(old);
                    desk.wake();
                }
            });
    }
}

/// Goes when a reading is over, also one that was stopped.
struct ReadEnds(Desk);

impl Drop for ReadEnds {
    fn drop(&mut self) {
        let again = {
            let mut reads = lock(&self.0.shared.reads);
            reads.now = false;
            std::mem::take(&mut reads.again)
        };
        if again {
            self.0.read_again();
        }
    }
}

/// Copies a file that is about to be replaced to `shot (theirs).orrastra`.
fn keep_theirs(path: &std::path::Path) -> Result<()> {
    let part = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ending) = (part(path.file_stem()), part(path.extension()));
    let name = |i| match i {
        1 => format!("{stem} (theirs).{ending}"),
        _ => format!("{stem} (theirs {i}).{ending}"),
    };
    let free = (1..).map(|i| path.with_file_name(name(i))).find(|p| !p.exists());
    std::fs::copy(path, free.expect("one is free")).context("The other file can't be kept, so nothing was saved")?;
    Ok(())
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Does what a command says to a state: the same command on the same state always gives the same. Only for those that
/// change the scene or what is picked. One that makes something needs an id for it ([`Command::ready`]).
pub fn change(edit: &mut Edit, id: &str, args: &Args) -> Result<()> {
    let command = command(id).ok_or_else(|| unknown(id))?;
    let args = command.inputs(&edit.state, args)?;
    run_change(edit, command, &args)
}

/// The same with inputs that are complete.
fn run_change(edit: &mut Edit, command: &Command, args: &Args) -> Result<()> {
    if command.makes() {
        edit.begin(args.text("new"))?;
    }
    edit.frame = args.frame();
    let Run::Change(run) = command.run else {
        bail!("{} changes nothing in the scene", command.name)
    };
    run(edit, args)?;
    edit.failed.take().map_or(Ok(()), |why| Err(anyhow!(why)))
}

/// Does what a script asked for on another scene. What it makes has the same ids there. What it read has to be the same,
/// because nobody knows what it made of the answers.
fn again(desk: &Desk, state: &State, asked: &Asked) -> Result<Edit> {
    let mut edit = Edit::new(state.clone());
    edit.state.collections = asked.collections.clone();
    edit.state.pick_again(&asked.picked);
    let start = edit.state.all_picked();
    let mut questions = asked.questions.iter().peekable();
    for (i, (id, args)) in asked.commands.iter().enumerate() {
        while let Some((_, id, args, before)) = questions.next_if(|q| q.0 <= i) {
            ensure!(
                seen(desk, &edit.state, id, args)? == *before,
                "The scene changed while the script ran, and it had read what changed. Run it again"
            );
        }
        change(&mut edit, id, args).with_context(|| {
            format!("You changed the scene while the script ran, and app.{id} no longer fits it. Run it again")
        })?;
    }
    if start == edit.state.all_picked() {
        edit.state.pick_again(&state.all_picked()); // it picked nothing, so the person's choice stays
    }
    if edit.state.collections == asked.collections {
        edit.state.collections = state.collections.clone();
        edit.pick_what_is_left();
    }
    Ok(edit)
}

/// The answer to a script's question.
pub(crate) fn answer(state: &State, id: &str, args: &Args) -> Result<Value> {
    let command = command(id).ok_or_else(|| unknown(id))?;
    match command.run {
        Run::Answer(answer) => answer(state, &command.inputs(state, args)?),
        _ => bail!("{} is no question", command.name),
    }
}

/// Stands for what a script would find out now.
fn seen(desk: &Desk, state: &State, id: &str, args: &Args) -> Result<u64> {
    match command(id).map(|c| c.run) {
        Some(Run::Data(_)) => python::sum(desk, &state.scene, args),
        _ => Ok(number(&answer(state, id, args)?)),
    }
}

/// Stands for an answer, which can be big, to see whether another one is the same.
pub(crate) fn number(answer: &Value) -> u64 {
    let mut hash = DefaultHasher::new();
    answer.write_short().hash(&mut hash);
    hash.finish()
}

#[derive(Clone)]
struct Step {
    name: Name,
    who: Who,
    before: Arc<State>,
    /// What was done, where that was one command.
    did: Option<Arc<Last>>,
    bytes: usize,
}

/// A drag that goes on. Every ask of it starts from where it began.
struct Going {
    number: u64,
    before: Arc<State>,
    /// It has a step already, the last one.
    stepped: bool,
    /// What could be redone when it began: there again when the drag comes to nothing.
    redo: VecDeque<Step>,
    /// Something else changed the scene since. What the drag says then no longer counts.
    over: bool,
}

/// Where an opened scene is on disk, and which version of it.
struct File {
    path: Option<PathBuf>,
    version: u64,
    turn: u64,
    stamp: Option<Stamp>,
}

/// Undone steps that a change dropped. They come back with one command until the next change.
struct Spare {
    /// The version it can be done at.
    at: u64,
    steps: VecDeque<Step>,
    /// The change that dropped them goes when they come back, and is the spare then.
    after_step: bool,
}

/// What only the scene's thread has.
struct Now {
    state: Arc<State>,
    versions: u64,
    files: Vec<File>, // of every scene opened so far
    undo: VecDeque<Step>,
    redo: VecDeque<Step>,
    dropped: bool,
    drag: Option<Going>, // the last one that began
    /// What was picked before, and after going back there.
    earlier: VecDeque<Picked>,
    later: Vec<Picked>,
    repeat: Option<Arc<Last>>,
    spare: Option<Spare>,
    marks: Vec<(Name, Arc<State>)>,
    /// What the last change touched, for the journal.
    touched: Option<Touched>,
}

fn run(desk: &Desk, from: &Receiver<Message>) {
    let state = desk.now();
    let mut now = Now {
        versions: state.version,
        files: vec![File {
            path: None,
            version: state.saved,
            turn: 0,
            stamp: None,
        }],
        state,
        undo: VecDeque::new(),
        redo: VecDeque::new(),
        dropped: false,
        drag: None,
        earlier: VecDeque::new(),
        later: vec![],
        repeat: None,
        spare: None,
        marks: vec![],
        touched: None,
    };
    if let Some(journal) = desk.journal() {
        journal.scene(Origin::New, now.moment(), None);
    }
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
            desk.shared.behind.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let began = Instant::now();
        let last = now.state.clone();
        let (mut tell, mut origin, mut happened) = (None, None, None);
        let asked = matches!(message, Message::Ask(_) | Message::TakeBack(_));
        let (id, did) = match message {
            Message::Tell(why) => ("".into(), Err(anyhow!(why))),
            Message::Here(done) => {
                let _ = done.send(());
                continue;
            }
            Message::Over(done) => {
                let _ = done.send(());
                return;
            }
            Message::Ask(ask) => {
                // It works on a copy: when it fails or breaks, nothing has happened.
                let did = catch_unwind(AssertUnwindSafe(|| now.ask(desk, &ask)));
                let did = did.unwrap_or_else(|_| Err(anyhow!("Something in Orrastra broke; the scene is as it was")));
                (ask.id, did)
            }
            Message::TakeBack(drag) => {
                now.take_back(desk, drag);
                ("undo".into(), Ok(()))
            }
            Message::Put(_, file, over, _) if now.state.changed() && now.state.version != over => {
                let name = file.map_or("The other scene".into(), |(f, _)| file_name(&f));
                let why = anyhow!("{name} was not opened, because you changed this scene meanwhile. Open it again");
                ("open".into(), Err(why))
            }
            Message::Put(scene, file, _, saved) => {
                let mut edit = Edit::new(State::clone(&now.state));
                *edit.scene() = scene;
                edit.pick(vec![]);
                edit.state.collections = Arc::default();
                edit.state.opened = now.files.len() as u64;
                now.open(desk, edit);
                let (path, stamp) = file.unzip();
                now.opened(desk, path, stamp.flatten(), if saved { now.state.version } else { 0 });
                origin = Some(Origin::New);
                happened = Some("opened");
                ("open".into(), Ok(()))
            }
            Message::Back(_, over) if now.state.changed() && now.state.version != over => {
                let why =
                    anyhow!("Nothing was brought back, because you changed this scene meanwhile. Ask for it again");
                desk.shared.behind.fetch_sub(1, Ordering::AcqRel);
                ("recover".into(), Err(why))
            }
            Message::Back(back, _) => {
                origin = Some(now.bring_back(desk, *back));
                desk.shared.behind.fetch_sub(1, Ordering::AcqRel);
                ("recover".into(), Ok(()))
            }
            Message::Saved(s) => {
                happened = Some("saved");
                let file = &mut now.files[s.opened as usize];
                if s.turn > file.turn {
                    *file = File {
                        path: Some(s.path),
                        version: s.version,
                        turn: s.turn,
                        stamp: s.stamp,
                    };
                }
                ("saved".into(), Ok(()))
            }
            Message::Script {
                from,
                made,
                asked,
                name,
                who,
                last,
                answer,
            } => {
                let saved = made.saved.clone();
                let fits = Arc::ptr_eq(&from, &now.state);
                let made = match (fits, last) {
                    (true, _) => Ok(Some(*made)),
                    (_, true) => again(desk, &now.state, &asked).map(Some),
                    _ => Ok(None),
                };
                let said = match made {
                    Ok(Some(edit)) => {
                        // one tool is said as that tool, not as a script nobody can see into
                        let did = match &asked.commands[..] {
                            [(id, args)] => command(id).map(|c| Last::new(c, args.clone(), &now.state, &edit)),
                            _ => None,
                        };
                        now.take(desk, edit, name, who, did);
                        let file = &mut now.files[now.state.opened as usize];
                        if let Some(s) = saved.filter(|s| s.turn > file.turn) {
                            *file = File {
                                path: s.path,
                                version: if s.newest && fits { now.state.version } else { 0 },
                                turn: s.turn,
                                stamp: s.stamp,
                            };
                        }
                        Ok(None)
                    }
                    Ok(None) => Ok(Some(now.state.clone())),
                    Err(e) => Err(format!("{e:#}")),
                };
                tell = Some((answer, said));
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
        let file = &now.files[now.state.opened as usize];
        if now.state.file != file.path || now.state.saved != file.version {
            let state = Arc::make_mut(&mut now.state);
            (state.file, state.saved) = (file.path.clone(), file.version);
        }
        let moved = !Arc::ptr_eq(&last, &now.state);
        if moved {
            now.tell_history(desk);
            let old = std::mem::replace(&mut *lock(&desk.shared.now), now.state.clone());
            desk.used(old);
            if last.version != now.state.version {
                desk.read_again();
            }
            desk.wake();
        }
        if let Some(journal) = desk.journal()
            && (moved || origin.is_some())
        {
            let (moment, stamp) = (now.moment(), now.files[now.state.opened as usize].stamp.clone());
            match origin {
                Some(origin) => journal.scene(origin, moment, stamp),
                None => desk.used(journal.now(moment, stamp)),
            }
        }
        if asked {
            desk.shared.behind.fetch_sub(1, Ordering::AcqRel);
        }
        // Only now, so that whoever hears it also sees it.
        if let Some(event) = happened {
            desk.happened(event);
        }
        if let Some((answer, said)) = tell {
            let _ = answer.send(said); // the script may be gone
        }
        desk.used(last);
    }
}

impl Now {
    fn ask(&mut self, desk: &Desk, ask: &Ask) -> Result<()> {
        let command = command(&ask.id).ok_or_else(|| unknown(&ask.id))?;
        if let Run::Outside(run) = command.run {
            if let Some(why) = (command.refuses)(&self.state) {
                bail!(why);
            }
            let args = command.fill(&ask.args)?;
            match command.id {
                "undo" => self.back(desk, 1, true),
                "redo" => self.back(desk, 1, false),
                "go_to_step" => {
                    let to = args.0.get("step").and_then(Value::number).unwrap_or(0.0) as usize;
                    let done = self.undo.len();
                    self.back(desk, done.abs_diff(to), to < done);
                }
                "select_previous" => self.pick_back(true)?,
                "select_next" => self.pick_back(false)?,
                "adjust_last" => return self.adjust(desk, args.0.get("inputs")),
                "repeat_last" => return self.repeat(desk),
                "restore_undone" => self.restore_undone(desk)?,
                "hold" => self.hold(desk, args.text("mark")),
                "fetch" => self.fetch(desk, args.text("mark"))?,
                _ => run(desk, &self.state, &args)?,
            }
            return Ok(());
        }
        if let Run::Addon(addon) = command.run {
            let args = command.inputs(&self.state, &ask.args)?;
            return desk.addons().start(desk, addon, command, args);
        }
        let Some(number) = ask.drag else {
            let args = command.inputs(&self.state, &command.ready(&ask.args))?;
            return self.run(desk, command, args);
        };
        match &self.drag {
            Some(d) if d.number == number && d.over => return Ok(()),
            Some(d) if d.number == number => {}
            _ => {
                self.drag = Some(Going {
                    number,
                    before: self.state.clone(),
                    stepped: false,
                    redo: VecDeque::new(),
                    over: false,
                })
            }
        }
        let going = self.drag.as_ref().expect("just put there");
        let (before, stepped) = (going.before.clone(), going.stepped);
        // what it makes keeps its id for the whole drag
        let mut args = ask.args.clone();
        if let Some(did) = self
            .undo
            .back()
            .and_then(|s| s.did.as_ref())
            .filter(|_| stepped && command.makes())
        {
            args.0.set("new", did.args.0.get("new").cloned().unwrap_or(Value::Null));
        }
        let args = command.inputs(&before, &command.ready(&args))?;
        let name = named(command, &args, &before);
        let mut edit = Edit::new(State::clone(&before));
        run_change(&mut edit, command, &args)?;
        if stepped {
            self.undo.pop_back();
        } else if let Some(said) = &edit.said {
            desk.tell(said, false); // once is enough for a drag
        }
        desk.used(std::mem::replace(&mut self.state, before));
        let changed = edit.changed;
        let mut going = self.drag.take().expect("it goes on");
        if changed {
            if !stepped {
                going.redo = std::mem::take(&mut self.redo);
            }
            let did = Last::new(command, args, &self.state, &edit);
            self.take(desk, edit, name, Who::Person, Some(did));
            self.drops(desk, going.redo.clone(), !stepped);
        } else if stepped {
            self.redo = std::mem::take(&mut going.redo); // back where it began: as if nothing had been
        }
        going.stepped = changed;
        self.drag = Some(going);
        Ok(())
    }

    /// Runs a command on the newest state, with inputs that are complete.
    fn run(&mut self, desk: &Desk, command: &'static Command, args: Args) -> Result<()> {
        let mut edit = Edit::new(State::clone(&self.state));
        run_change(&mut edit, command, &args)?;
        if let Some(said) = &edit.said {
            desk.tell(said, false);
        }
        let name = named(command, &args, &self.state);
        let did = Last::new(command, args, &self.state, &edit);
        self.take(desk, edit, name, Who::Person, Some(did));
        Ok(())
    }

    /// Makes this the newest state, and a step to undo when the scene changed.
    fn take(&mut self, desk: &Desk, mut edit: Edit, name: Name, who: Who, did: Option<Last>) {
        edit.state.last = None;
        if edit.changed {
            let did = did.map(Arc::new);
            self.touched = Some(edit.state.scene.take_touched());
            if let Some(drag) = &mut self.drag {
                drag.over = true;
            }
            self.undo.push_back(Step {
                name,
                who,
                before: self.state.clone(),
                did: did.clone(),
                bytes: edit.bytes,
            });
            // the newest can always be undone, however big it is
            let [steps, most] = desk.undo_limits();
            while self.undo.len() > steps || self.undo.len() > 1 && bytes(&self.undo) > most {
                desk.used(self.undo.pop_front().map(|s| s.before));
                if !std::mem::replace(&mut self.dropped, true) {
                    desk.tell("The oldest steps can no longer be undone, to save memory", false);
                }
            }
            self.versions += 1;
            let redo = std::mem::take(&mut self.redo);
            self.drops(desk, redo, true);
            edit.state.version = self.versions;
            let did = did.filter(|_| who == Who::Person); // to repeat and adjust is for what the hand did
            if did.is_some() {
                self.repeat.clone_from(&did);
            }
            edit.state.last = did.filter(|d| !d.command.inputs.is_empty());
        } else {
            let (old, new) = (self.state.all_picked(), edit.state.all_picked());
            if old != new {
                self.later.clear();
                self.earlier.push_back(old);
                if self.earlier.len() > PICKS {
                    self.earlier.pop_front();
                }
            } else {
                edit.state.last.clone_from(&self.state.last); // nothing happened
            }
        }
        self.state = Arc::new(edit.state);
    }

    /// The change just made drops these undone steps. They stay until the next one.
    fn drops(&mut self, desk: &Desk, steps: VecDeque<Step>, tell: bool) {
        let count = steps.len();
        let new = (count > 0).then_some(Spare {
            at: self.versions,
            steps,
            after_step: true,
        });
        desk.used(std::mem::replace(&mut self.spare, new).map(|s| s.steps));
        if tell && count >= WORTH_SAYING {
            let text = format!(
                "{count} undone steps were dropped. Edit > Bring Back Undone Steps returns them, until the next change"
            );
            desk.tell(&text, false);
        }
    }

    /// Brings back the undone steps that the last change dropped, to be redone. Done again, it brings back that change.
    fn restore_undone(&mut self, desk: &Desk) -> Result<()> {
        let spare = self.spare.take_if(|s| s.at == self.state.version);
        let spare = spare.ok_or_else(|| anyhow!("No undone steps were dropped by the last change"))?;
        let mut gone = std::mem::replace(&mut self.redo, spare.steps);
        if spare.after_step
            && let Some(step) = self.undo.pop_back()
        {
            let before = self.state.clone();
            self.state = step.before.clone();
            gone = VecDeque::from([Step { before, ..step }]);
        }
        self.spare = Some(Spare {
            at: self.state.version,
            steps: gone,
            after_step: false,
        });
        if let Some(drag) = &mut self.drag {
            drag.over = true;
        }
        self.state = Arc::new(State {
            last: None,
            ..State::clone(&self.state)
        });
        desk.tell(
            &format!("{} undone steps are back. Redo does them", self.redo.len()),
            false,
        );
        Ok(())
    }

    /// Keeps the scene as it is now under a name, whatever undo forgets.
    fn hold(&mut self, desk: &Desk, name: &str) {
        let name = match name.trim() {
            "" => (1..)
                .map(|i| format!("Mark {i}"))
                .find(|n| self.marks.iter().all(|m| *m.0 != **n)),
            name => Some(name.to_owned()),
        };
        let name = Name::from(name.expect("one is free"));
        self.marks.retain(|m| m.0 != name);
        self.marks.push((name.clone(), self.state.clone()));
        self.state = Arc::new(State::clone(&self.state)); // so that whoever looks sees it
        desk.tell(
            &format!("Held as {name}. Edit > Fetch brings the scene back to it"),
            false,
        );
    }

    /// Brings the scene back to a mark, as one step.
    fn fetch(&mut self, desk: &Desk, name: &str) -> Result<()> {
        let mark = match name.trim() {
            "" => self.marks.last(),
            name => self.marks.iter().find(|m| *m.0 == *name),
        };
        let (name, held) = mark.ok_or_else(|| match name {
            "" => anyhow!("Nothing is held yet"),
            _ => anyhow!("Nothing is held as {name}"),
        })?;
        ensure!(held.version != self.state.version, "The scene is as it was at {name}");
        let mut edit = Edit::new(State::clone(&self.state));
        let new = self.state.scene.replaced_by(&held.scene);
        edit.bytes = (new.nodes().len() + new.objects().len()) * 64;
        *edit.scene() = new;
        edit.state.pick_again(&held.all_picked());
        let name = format!("Fetch {name}");
        self.take(desk, edit, name.into(), Who::Person, None);
        Ok(())
    }

    /// Another scene is open: where it is on disk, and what that file was like.
    fn opened(&mut self, desk: &Desk, path: Option<PathBuf>, stamp: Option<Stamp>, version: u64) {
        if let (Some(path), Some(stamp)) = (&path, &stamp) {
            let known = (self.files.len() as u64, stamp.clone());
            lock(&desk.shared.saves).stamps.insert(path.clone(), known);
        }
        self.files.push(File {
            path,
            version,
            turn: 0,
            stamp,
        });
    }

    /// Goes on with a session from disk. Its versions get numbers no other scene had here.
    fn bring_back(&mut self, desk: &Desk, back: Back) -> Origin {
        let shift = self.versions;
        let found = &back.found;
        let opened = self.files.len() as u64;
        let saved = if found.saved == 0 { 0 } else { found.saved + shift };
        let state = |then: Then| {
            let mut state = State {
                scene: then.scene,
                file: found.file.clone(),
                opened,
                version: then.version + shift,
                saved,
                ..State::default()
            };
            state.collections = then.picked.1;
            state.pick_again(&then.picked.0);
            Arc::new(state)
        };
        let step = |step: sessions::Undoable| Step {
            name: step.name,
            who: step.who,
            before: state(step.to),
            did: None,
            bytes: step.bytes,
        };
        let new = Now {
            versions: shift + found.steps.keys().copied().max().unwrap_or(0).max(found.at),
            files: std::mem::take(&mut self.files),
            state: state(back.now),
            undo: back.undo.into_iter().map(step).collect(),
            redo: back.redo.into_iter().rev().map(step).collect(),
            dropped: back.dropped,
            drag: None,
            earlier: VecDeque::new(),
            later: vec![],
            repeat: None,
            spare: None,
            marks: back.marks.into_iter().map(|(name, then)| (name, state(then))).collect(),
            touched: None,
        };
        let old = std::mem::replace(self, new);
        desk.used((old.state, old.undo.into_iter().map(|s| s.before).collect::<Vec<_>>()));
        self.opened(desk, found.file.clone(), found.stamp.clone(), saved);
        if let Some(Value::Map(view)) = &found.view {
            *lock(&desk.shared.kept) = (opened, view.map("window").cloned().unwrap_or_default());
        }
        let text = back.short.clone().unwrap_or_else(|| match self.undo.len() {
            0 => "Your work is back".into(),
            1 => "Your work is back, with the last step to undo".into(),
            many => format!("Your work is back, with {many} steps to undo"),
        });
        desk.tell(&text, back.short.is_some());
        if found.format < orrastra_scene::FORMAT {
            let _ = std::fs::File::create(back.folder.join("closed")); // a session holds one format: a new one begins
            return Origin::New;
        }
        Origin::Back(Box::new(Session::of(back.folder, back.lock, found, shift)))
    }

    /// How things stand, for the journal.
    fn moment(&mut self) -> Moment {
        let version = |s: Option<&Step>| s.map(|s| s.before.version);
        let step = self.touched.take().and_then(|touched| {
            let step = self.undo.back()?;
            let goes_on = self.drag.as_ref().filter(|d| d.stepped && !d.over);
            Some(Done {
                before: step.before.clone(),
                name: step.name.clone(),
                who: step.who,
                touched,
                drag: goes_on.map(|d| d.number),
            })
        });
        Moment {
            step,
            tip: version(self.redo.front()).unwrap_or(self.state.version),
            marks: self.marks.iter().map(|(name, s)| (name.clone(), s.version)).collect(),
            spare: self.spare.as_ref().and_then(|s| version(s.steps.front())),
            undo: self.undo.len(),
            oldest: version(self.undo.front()).unwrap_or(self.state.version),
            state: self.state.clone(),
        }
    }

    /// Another scene was opened. Undo stops here: it never brings back the scene of another file.
    fn open(&mut self, desk: &Desk, edit: Edit) {
        self.take(desk, edit, "Open".into(), Who::Person, None);
        desk.used(self.undo.drain(..).map(|s| s.before).collect::<Vec<_>>());
        self.dropped = false;
        self.earlier.clear();
        self.later.clear();
        self.repeat = None;
        self.drag = None;
        self.spare = None;
        self.marks.clear();
        self.touched = None;
    }

    /// Does the last step over with other inputs. It stays one step.
    fn adjust(&mut self, desk: &Desk, inputs: Option<&Value>) -> Result<()> {
        let last = self
            .state
            .last
            .clone()
            .ok_or_else(|| anyhow!("The last thing done has nothing to adjust"))?;
        let given = match inputs {
            Some(Value::Map(given)) => given.clone(),
            Some(Value::Text(t)) => match Value::read(t) {
                Ok(Value::Map(given)) => given,
                _ => bail!("Inputs are written as {{\"by\": [1, 0, 0]}}"),
            },
            _ => bail!("Which inputs?"),
        };
        let mut args = last.args.clone();
        for (name, value) in given.iter() {
            args.0.set(name, value.clone());
        }
        let step = self.undo.back().ok_or_else(|| anyhow!("There is nothing to adjust"))?;
        let before = step.before.clone();
        let args = last.command.inputs(&before, &args)?;
        let mut edit = Edit::new(State::clone(&before));
        run_change(&mut edit, last.command, &args)?;
        // also when it now changes nothing: the step stays, to adjust it further
        edit.changed = true;
        self.undo.pop_back();
        desk.used(std::mem::replace(&mut self.state, before));
        let name = named(last.command, &args, &self.state);
        let did = Last::new(last.command, args, &self.state, &edit);
        self.take(desk, edit, name, Who::Person, Some(did));
        Ok(())
    }

    /// Does the last command again, with what is picked now.
    fn repeat(&mut self, desk: &Desk) -> Result<()> {
        let last = self.repeat.clone().ok_or_else(|| anyhow!("Nothing was done yet"))?;
        let mut args = last.args.clone();
        for input in ["objects", "nodes", "collections", "new", "frame"] {
            args.0.take(input);
        }
        if let Some(before) = args.0.get("object") {
            let active = self.state.active.clone().ok_or_else(|| anyhow!("Nothing is picked"))?;
            let picked = self.state.picked.iter().cloned().map(Value::Text);
            let again = match before {
                Value::List(l) if l.len() > 1 && picked.len() > 0 => Value::List(picked.collect()),
                _ => Value::Text(active),
            };
            args.0.set("object", again);
        }
        if let Some(shown) = last.command.in_view(&self.state, |_| true)? {
            args.0
                .set("objects", Value::List(shown.into_iter().map(Value::Text).collect()));
        }
        let args = last
            .command
            .inputs(&self.state, &last.command.ready(&args.at(desk.frame())))?;
        self.run(desk, last.command, args)
    }

    fn take_back(&mut self, desk: &Desk, drag: u64) {
        let Some(going) = self.drag.take_if(|d| d.number == drag) else {
            return;
        };
        if !going.stepped {
            return;
        }
        if going.over {
            let why = "What you had dragged so far stays, because something else changed the scene since. Undo goes back further";
            desk.tell(why, false);
            return;
        }
        self.undo.pop_back();
        self.redo = going.redo;
        desk.used(std::mem::replace(&mut self.state, going.before));
    }

    fn back(&mut self, desk: &Desk, steps: usize, undo: bool) {
        let mut last = None;
        for _ in 0..steps {
            let (from, to) = if undo {
                (&mut self.undo, &mut self.redo)
            } else {
                (&mut self.redo, &mut self.undo)
            };
            let Some(step) = from.pop_back() else { break };
            last = Some(step.name.clone());
            to.push_back(Step {
                before: self.state.clone(),
                ..step
            });
            self.state = step.before;
        }
        let Some(name) = last else { return };
        if let Some(drag) = &mut self.drag {
            drag.over = true;
        }
        let what = if undo { "Undid" } else { "Redid" };
        desk.tell(
            &match steps {
                1 => format!("{what} {name}"),
                many => format!("{what} {many} steps"),
            },
            false,
        );
        Arc::make_mut(&mut self.state).last = None;
    }

    fn pick_back(&mut self, back: bool) -> Result<()> {
        let next = if back {
            self.earlier.pop_back()
        } else {
            self.later.pop()
        };
        let next = next.ok_or_else(|| anyhow!("There is no {} selection", if back { "previous" } else { "next" }))?;
        let now = self.state.all_picked();
        if back {
            self.later.push(now);
        } else {
            self.earlier.push_back(now);
        }
        let state = Arc::make_mut(&mut self.state);
        state.pick_again(&next);
        state.last = None;
        Ok(())
    }

    /// Writes down what undo and redo would do now.
    fn tell_history(&mut self, desk: &Desk) {
        let names = |s: Option<&Step>| s.map(|s| s.name.clone());
        let (undo, redo) = (names(self.undo.back()), names(self.redo.back()));
        let repeat = self.repeat.as_ref().map(|r| r.command.name.into());
        let state = Arc::make_mut(&mut self.state);
        (state.undo, state.redo, state.repeat) = (undo, redo, repeat);
        state.spare = self
            .spare
            .as_ref()
            .filter(|s| s.at == state.version)
            .map_or(0, |s| s.steps.len());
        let all = |s: &VecDeque<Step>| s.iter().map(|s| (s.name.clone(), s.who)).collect::<Vec<_>>();
        let mut undone = all(&self.redo);
        undone.reverse();
        *lock(&desk.shared.history) = Arc::new(History {
            done: all(&self.undo),
            did: self.undo.iter().map(|s| s.did.clone()).collect(),
            undone,
            dropped: self.dropped,
            marks: self.marks.iter().map(|m| m.0.clone()).collect(),
            bytes: bytes(&self.undo) + bytes(&self.redo),
        });
    }
}

fn bytes(steps: &VecDeque<Step>) -> usize {
    steps.iter().map(|s| s.bytes).sum()
}

/// What a step is called: the tool, and what it worked on.
fn named(command: &Command, args: &Args, before: &State) -> Name {
    let name = match command.id {
        "set_switch" => switched(args),
        _ => command.name.trim_end_matches("..."),
    };
    let label = |id: &Name| before.scene.collections().get(id)?.label().cloned();
    if command.menu.is_some_and(|m| m.0 == "Add") {
        return format!("Add {name}").into();
    }
    if let Some(name) = crate::commands::set_name(command, args, before) {
        return name.into();
    }
    let sets = args.0.get("collections").and_then(Value::list).unwrap_or_default();
    if let [Value::Text(one)] = sets
        && let Some(label) = label(one)
    {
        return format!("{name} {label}").into();
    }
    let on = match args.objects(before) {
        Ok(all) if args.0.get("objects").is_some() => all,
        _ => return name.into(),
    };
    match &on[..] {
        [one] => match before.scene.objects().get(one).and_then(|o| o.label()) {
            Some(label) => format!("{name} {label}").into(),
            None => name.into(),
        },
        all if all.len() > 1 => format!("{name} {} objects", all.len()).into(),
        _ => name.into(),
    }
}
