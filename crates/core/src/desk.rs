// SPDX-License-Identifier: GPL-3.0-or-later
//! The scene's own thread: the one place where the scene changes.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_jobs::JobName;
use orrastra_nodes::{Anchor, Engine};
use orrastra_scene::{Map, Name, Scene, Stamp, Time, Touched, V3, Value, one_file};
use orrastra_store::{CardMemory, Store};

use crate::ai::Ai;
use crate::check::Report;
use crate::commands::drops::{self, FinishedShapes, Landed, Underway};
use crate::commands::{
    Args, Command, HIDE_OTHERS, Run, command, hidden_as_written, own_commands, pick_by, pick_these, read_hidden,
    switched, these, unknown,
};
use crate::events::{self, Allow, Events, SceneScript};
use crate::finals::{Final, Finals, FinalsShown};
use crate::journal::{Done, Journal, Moment, Origin, Session};
use crate::picks::same;
use crate::preferences::{Drawer, PreferenceChange, Preferences};
use crate::rights::Rights;
use crate::sessions::{self, Back, Then};
use crate::simulations::Simulations;
use crate::{
    Addons, Conflict, Edit, Folders, Home, Job, Jobs, Nets, On, PerformanceLog, Python, Scripts, Urgency, home, lock,
    python,
};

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
    /// The points, edges and faces that are picked, each of an object that is picked. The last is the active one. One whose place is gone
    /// stays: undo brings it back.
    pub parts: Arc<[Anchor]>,
    /// The nodes that are picked in the node editor.
    pub nodes: Arc<[Name]>,
    /// The collections that are picked in the scene list. The last is the active one: what is made goes into it. None: the
    /// scene itself.
    pub collections: Arc<[Name]>,
    pub file: Option<PathBuf>,
    /// Where it was read from, when it is no file to save to: an older version, or the startup scene. What lies beside that one
    /// belongs to it.
    pub beside: Option<PathBuf>,
    /// It is an older version of a scene.
    pub older: bool,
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
    /// The objects that the last undo or redo changed.
    pub undone: Arc<[Name]>,
    /// The copies that were made last.
    pub copies: Option<Arc<Copies>>,
}

/// Copies, each with what it was copied from, for as long as they are what is picked.
#[derive(Debug)]
pub struct Copies {
    pub pairs: Vec<(Name, Name)>,
    pub linked: bool,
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
    /// The points, edges and faces that were picked before a rule picked others.
    pub began: Option<Arc<[Anchor]>>,
}

impl Last {
    fn new(command: &'static Command, args: Args, before: &State, edit: &Edit) -> Last {
        Last {
            command,
            args,
            picked: before.picked.clone(),
            collections: before.collections.clone(),
            made: edit.made.clone(),
            began: None,
        }
    }
}

/// Who did something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Person,
    Script,
    Addon,
    /// An AI, with this one of its scripts.
    Ai(u64),
}

impl Who {
    pub fn call(self) -> Option<u64> {
        match self {
            Who::Ai(call) => Some(call),
            _ => None,
        }
    }

    /// As the journal has it.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Who::Person => "person",
            Who::Script => "script",
            Who::Addon => "addon",
            Who::Ai(_) => "ai",
        }
    }

    /// The scripts of an AI are counted from 1 in each run, so one of an earlier run is number 0: nobody can ask to take it back.
    pub(crate) fn read(word: &str) -> Who {
        match word {
            "script" => Who::Script,
            "addon" => Who::Addon,
            "ai" => Who::Ai(0),
            _ => Who::Person,
        }
    }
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
    /// Something to know, about what did not happen or not as asked. Nothing was done, and nothing is broken.
    pub note: bool,
    /// When it was said last, and how many times in a row.
    pub at: Instant,
    pub times: usize,
}

impl State {
    pub fn changed(&self) -> bool {
        self.version != self.saved
    }

    pub fn name(&self) -> String {
        let stem = |f: &PathBuf| Some(f.file_stem()?.to_string_lossy().into_owned());
        let older = || {
            Some(format!(
                "{} (older version)",
                stem(self.beside.as_ref().filter(|_| self.older)?)?
            ))
        };
        self.file
            .as_ref()
            .and_then(stem)
            .or_else(older)
            .unwrap_or("untitled".into())
    }

    /// The file on disk that a person knows it by: its own, or the older version that was opened.
    pub fn place(&self) -> Option<&Path> {
        self.file.as_deref().or(self.beside.as_deref().filter(|_| self.older))
    }

    /// What its own data lies beside.
    pub fn source(&self) -> Option<&Path> {
        self.file.as_deref().or(self.beside.as_deref())
    }
}

/// Parts that were found beside the window, to be picked. The command `select_parts` does the same with what a script wrote.
pub struct PickParts {
    /// Each once.
    pub parts: Arc<[Anchor]>,
    pub how: &'static str,
    /// The objects that are picked stay so.
    pub stay: bool,
    /// The scene they were found in. Nothing is picked on a shape that is another one by the time they come.
    pub from: Arc<State>,
    /// The shapes they are on, where a part that has its name with others can be among them. Without: a name is a part.
    pub on: On,
    /// What a person should know about it.
    pub note: Option<String>,
    /// What found them.
    pub(crate) rule: Option<ByRule>,
}

impl PickParts {
    pub fn new(parts: Arc<[Anchor]>, how: &'static str, stay: bool, from: Arc<State>) -> PickParts {
        PickParts {
            parts,
            how,
            stay,
            from,
            on: vec![],
            note: None,
            rule: None,
        }
    }
}

/// A rule that picked parts, so that its settings can be changed afterwards.
pub(crate) struct ByRule {
    pub command: &'static Command,
    pub args: Args,
    /// What was picked when it was first asked.
    pub began: Arc<[Anchor]>,
    /// Which one it is, as they were asked.
    pub number: u64,
}

/// Goes with the job of a rule. However that ends, the next rule can begin then.
pub(crate) struct Under(Desk, pub u64);

impl Drop for Under {
    fn drop(&mut self) {
        self.0.tell_scene(Message::RuleOver(self.1));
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

impl Ask {
    /// The scene as this command leaves it, when nothing else happens.
    pub fn on(&self, state: &State) -> Result<Scene> {
        let command = command(&self.id).ok_or_else(|| unknown(&self.id))?;
        let args = command.inputs(state, &command.ready(&self.args))?;
        let mut edit = Edit::new(state.clone());
        run_change(&mut edit, command, &args)?;
        Ok(edit.state.scene)
    }
}

/// What a hand drags now. The scene follows it a moment later.
pub struct Dragged {
    /// The same number for the whole drag.
    pub number: u64,
    /// The newest of its commands, and which one it is of all that was ever asked for.
    pub ask: Ask,
    pub asked: u64,
    /// What it began with, and each of its commands works on. None before the scene's thread has come to the first of them, and
    /// when the scene was changed by something else since.
    pub from: Option<Arc<State>>,
}

pub(crate) enum Message {
    Ask(Ask),
    Pick(PickParts),
    /// The job of this rule has ended.
    RuleOver(u64),
    /// Takes back this drag, if it is the last step.
    TakeBack(u64),
    /// Takes back these scripts of an AI, if they are the last steps. The answer: what the steps were called.
    TakeBackCalls(Vec<u64>, Option<Sender<Result<Vec<Name>, String>>>),
    /// Another scene, and the version it was asked for in place of.
    Put(Put, u64),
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
    /// Where dropped objects come to rest.
    Landed(Box<Landed>),
    /// Only answers.
    Here(Sender<()>),
    /// Everything before this is done.
    Over(Sender<()>),
}

/// A scene to work on from now on.
pub(crate) struct Put {
    pub scene: Scene,
    pub file: Option<PathBuf>,
    /// What the file was like.
    pub stamp: Option<Stamp>,
    pub beside: Option<PathBuf>,
    pub older: bool,
    /// It is in its file as it is.
    pub saved: bool,
}

/// Held while scene files are written: two at the same file would get in each other's way.
static WRITES: Mutex<()> = Mutex::new(());

impl Put {
    /// One that has no file.
    pub fn new(scene: Scene) -> Put {
        Put::like(scene, None)
    }

    /// The same, read from the startup scene.
    pub fn like(scene: Scene, startup: Option<PathBuf>) -> Put {
        Put {
            scene,
            file: None,
            stamp: None,
            beside: startup,
            older: false,
            saved: true,
        }
    }
}

/// A file that could not be opened.
#[derive(Clone, Debug)]
pub struct Broken {
    pub path: PathBuf,
    pub why: String,
    /// Versions of the scene that were kept from before, the newest first.
    pub older: Vec<PathBuf>,
}

/// The turn of a save, until that is over.
struct Turn(Desk, u64);

impl Drop for Turn {
    fn drop(&mut self) {
        lock(&self.0.shared.saves).going.remove(&self.1);
    }
}

/// How a scene is saved.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Save {
    /// To its own file. When someone else changed that since, the person is asked first.
    Own,
    /// The same, and what someone else wrote there is kept beside it.
    Over,
    /// Only a file is made: the scene goes on with its own.
    Copy,
}

/// A file that was written.
pub(crate) struct Wrote {
    /// What is known of the scene's outside files now.
    files: Option<Value>,
    /// What it is like.
    pub stamp: Option<Stamp>,
}

pub(crate) struct Saved {
    opened: u64,
    version: u64,
    path: PathBuf,
    turn: u64,
    wrote: Wrote,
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

/// What is picked, but for the collections.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Picked {
    pub objects: Arc<[Name]>,
    pub active: Option<Name>,
    pub nodes: Arc<[Name]>,
    pub parts: Arc<[Anchor]>,
}

/// And the collections: what comes back after a crash.
pub(crate) type WholePick = (Picked, Arc<[Name]>);

impl State {
    /// What is picked, as the file has it.
    fn write_picked(&self, to: &mut Map) {
        let list = |all: &[Name]| Value::List(all.iter().cloned().map(Value::Text).collect());
        to.set("picked", list(&self.picked));
        to.set("active", self.active.clone().map_or(Value::Null, Value::Text));
        to.set("nodes", list(&self.nodes));
        to.set("collections", list(&self.collections));
        to.set("parts", sessions::write_parts(&self.parts));
    }

    /// Picks what the scene's file says, as far as it is there.
    fn read_picked(&mut self) {
        let mut edit = Edit::new(std::mem::take(self));
        let window = edit
            .state
            .scene
            .top("window")
            .and_then(Value::map)
            .cloned()
            .unwrap_or_default();
        let list = |name: &str| -> Arc<[Name]> {
            let all = window.get(name).and_then(Value::list).unwrap_or_default();
            all.iter().filter_map(Value::text).map(Name::from).collect()
        };
        (edit.state.picked, edit.state.nodes, edit.state.collections) =
            (list("picked"), list("nodes"), list("collections"));
        edit.state.active = window.text("active").cloned();
        edit.state.parts = window.get("parts").map(sessions::read_parts).unwrap_or_default();
        edit.pick_what_is_left();
        *self = edit.state;
    }

    pub(crate) fn all_picked(&self) -> Picked {
        Picked {
            objects: self.picked.clone(),
            active: self.active.clone(),
            nodes: self.nodes.clone(),
            parts: self.parts.clone(),
        }
    }

    /// The same, with the collections.
    pub(crate) fn whole_pick(&self) -> WholePick {
        (self.all_picked(), self.collections.clone())
    }

    /// Picks as it was, but for what is gone.
    pub(crate) fn pick_again(&mut self, picked: &Picked) {
        let mut edit = Edit::new(std::mem::take(self));
        let Picked {
            objects,
            active,
            nodes,
            parts,
        } = picked.clone();
        (edit.state.picked, edit.state.active) = (objects, active);
        (edit.state.nodes, edit.state.parts) = (nodes, parts);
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

/// The way to a [`Desk`] for whoever may outlive it: it keeps nothing of it open.
#[derive(Clone)]
pub struct LooseDesk {
    to: Sender<Message>,
    shared: Weak<Shared>,
}

impl LooseDesk {
    /// None once everyone else has let go of it.
    pub fn desk(&self) -> Option<Desk> {
        let shared = self.shared.upgrade()?;
        Some(Desk {
            to: self.to.clone(),
            shared,
        })
    }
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
    /// For a process that renders: how many bytes results may take in memory and on the disk. It asks for no renders itself.
    pub limits: Option<[u64; 2]>,
}

fn of_gb(gb: f64) -> u64 {
    (gb * f64::from(1 << 30)) as u64
}

/// Saves are done one at a time, each in its turn.
#[derive(Default)]
struct Saves {
    turns: u64,
    /// The turns of those that are asked for and not over.
    going: BTreeSet<u64>,
    done: HashMap<PathBuf, u64>,
    /// What each file was like when it was opened or saved here, and in which opened scene.
    stamps: HashMap<PathBuf, (u64, Stamp)>,
    /// When each opened scene was made, in seconds since 1970.
    made: HashMap<u64, i64>,
}

/// For the clipboard: a piece of a scene, and the names of what is in it for programs that only know text.
pub struct Copied {
    pub piece: String,
    pub names: String,
}

pub(crate) struct Shared {
    now: Mutex<Arc<State>>,
    frame: AtomicU64,  // the one the person is at, as bits
    behind: AtomicU64, // what was asked for and is not done
    asked: AtomicU64,  // how much ever was
    dragged: Mutex<Option<Arc<Dragged>>>,
    refused: Mutex<Option<Ask>>,
    messages: Mutex<VecDeque<Notice>>, // the newest last
    preferences: Mutex<Arc<Preferences>>,
    drawer: Mutex<Option<Drawer>>,         // where those are on disk
    changes: Mutex<Vec<PreferenceChange>>, // of those, on their way there
    /// What windows keep in the file outside undo, and the opened scene it belongs to.
    pub kept: Mutex<(u64, Map)>,
    copied: Mutex<Option<Copied>>,
    broken: Mutex<Option<Broken>>,
    several: Mutex<BTreeMap<Name, Vec<Name>>>,
    history: Mutex<Arc<History>>,
    slowest: Mutex<(Duration, Name)>,
    /// The commands since the performance log asked last: how often each ran, and its longest time.
    ran: Mutex<BTreeMap<&'static str, (u32, Duration)>>,
    performance: PerformanceLog,
    store: Store,
    card_memory: Arc<CardMemory>,
    jobs: Jobs,
    engine: Engine,
    nets: Arc<Nets>,
    report: Mutex<Option<Arc<Report>>>,
    /// The person has something in hand, and nobody else may change the scene under it.
    held: AtomicBool,
    ai: Ai,
    python: Python,
    scripts: Scripts,
    addons: Addons,
    rights: Rights,
    events: Events,
    /// Works out where things land. Set by who knows how things look.
    pub drops: OnceLock<Box<dyn FinishedShapes>>,
    folders: Option<Folders>,
    safe: AtomicBool,
    over: AtomicBool,
    window: Mutex<Option<Vec<(&'static Command, Args)>>>,
    saves: Mutex<Saves>,
    recent: Mutex<HashMap<PathBuf, u64>>, // the latest turn of each file noted for Open Recent
    used: Mutex<Sender<Box<dyn Send>>>,   // what is dropped by a thread of its own
    wake: Arc<dyn Fn() + Send + Sync>,
    journal: Option<Journal>,
    pub conflict: Mutex<Option<Conflict>>,
    pub simulations: Simulations,
    pub finals: FinalsShown,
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
        let (wake, store) = (
            Arc::new(wake),
            crate::memory::open(folders.as_ref(), &preferences, start.limits),
        );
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
        let (simulations, begin) = Simulations::new();
        let own = folders
            .as_ref()
            .filter(|_| start.limits.is_none())
            .map(|f| f.local.clone());
        let (finals, begin_finals) = FinalsShown::new(own);
        let desk = Desk {
            to,
            shared: Arc::new(Shared {
                now: Mutex::new(Arc::new(first)),
                frame: AtomicU64::new(f64::NAN.to_bits()),
                behind: AtomicU64::new(0),
                asked: AtomicU64::new(0),
                dragged: Mutex::default(),
                refused: Mutex::default(),
                messages: Mutex::default(),
                card_memory: CardMemory::new(crate::memory::card_limit(&preferences)),
                preferences: Mutex::new(Arc::new(preferences)),
                drawer: Mutex::new(drawer),
                changes: Mutex::default(),
                kept: Mutex::default(),
                copied: Mutex::default(),
                broken: Mutex::default(),
                several: Mutex::default(),
                history: Mutex::default(),
                slowest: Mutex::default(),
                ran: Mutex::default(),
                performance: PerformanceLog::default(),
                store,
                jobs,
                engine,
                nets: Arc::default(),
                report: Mutex::default(),
                held: AtomicBool::new(false),
                ai: Ai::new(folders.as_ref().map(|f| f.local.join("ai")), rights.clone()),
                python: Python::new(of_gb(rights.memory())),
                scripts: Scripts::open(folders.as_ref().map(|f| f.person.join("scripts")), failed),
                addons: Addons::new(addons, rights.clone()),
                rights,
                events: Events::default(),
                drops: OnceLock::new(),
                folders,
                safe: AtomicBool::new(start.safe),
                over: AtomicBool::new(false),
                window: Mutex::default(),
                saves: Mutex::default(),
                recent: Mutex::default(),
                used: Mutex::new(used),
                wake,
                journal,
                conflict: Mutex::default(),
                simulations,
                finals,
            }),
        };
        let mine = desk.clone();
        std::thread::spawn(move || drops.into_iter().for_each(drop));
        let still = Arc::downgrade(&desk.shared);
        std::thread::spawn(move || {
            crate::memory::tidy(|| {
                let shared = still.upgrade()?;
                let undo = lock(&shared.history).bytes as u64;
                Some((shared.store.clone(), undo))
            })
        });
        std::thread::Builder::new()
            .name("scene".into())
            .spawn(move || run(&mine, &from))
            .expect("a thread can start");
        begin(desk.clone());
        begin_finals(desk.clone());
        wrong.iter().for_each(|w| desk.tell(w, true));
        for server in desk.preferences().text("servers").split(',').map(str::trim) {
            orrastra_scene::outside::trust(&format!("//{server}/"));
        }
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

    pub(crate) fn store(&self) -> &Store {
        &self.shared.store
    }

    /// For whoever may outlive it, as what draws the window does.
    pub fn loose(&self) -> LooseDesk {
        LooseDesk {
            to: self.to.clone(),
            shared: Arc::downgrade(&self.shared),
        }
    }

    /// The memory of the graphics card that the 3D views may take.
    pub fn card_memory(&self) -> &Arc<CardMemory> {
        &self.shared.card_memory
    }

    pub fn jobs(&self) -> &Jobs {
        &self.shared.jobs
    }

    /// Works out nodes for whoever shows something.
    pub fn engine(&self) -> &Engine {
        &self.shared.engine
    }

    /// All points, edges and faces of the shapes that were asked last.
    pub fn nets(&self) -> &Arc<Nets> {
        &self.shared.nets
    }

    /// What the last check of shapes found, until it is sent away.
    pub fn report(&self) -> Option<Arc<Report>> {
        lock(&self.shared.report).clone()
    }

    pub fn put_report(&self, report: Option<Arc<Report>>) {
        let old = std::mem::replace(&mut *lock(&self.shared.report), report);
        self.used(old);
        self.wake();
    }

    pub(crate) fn journal(&self) -> Option<&Journal> {
        self.shared.journal.as_ref()
    }

    pub fn python(&self) -> &Python {
        &self.shared.python
    }

    pub fn ai(&self) -> &Ai {
        &self.shared.ai
    }

    /// Whether the person is in the middle of a drag. What an AI did waits for its end.
    pub fn hold(&self, held: bool) {
        self.shared.held.store(held, Ordering::Release);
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
                let Some(file) = file else {
                    desk.put_first(over); // the person's own, if they made one
                    return desk.settle();
                };
                let (open, opens) = channel::<()>();
                desk.open_file(file, false, over, move || drop(open));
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
        if !self.safe()
            && self.ai().was_on()
            && let Err(e) = self.ai().set(self, true)
        {
            self.tell(&format!("AI programs can't connect: {e:#}"), true);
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
        let Some(number) = ask.drag else {
            return self.tell_scene(Message::Ask(ask));
        };
        let mut dragged = lock(&self.shared.dragged);
        let goes_on = dragged.as_ref().filter(|d| d.number == number);
        let from = goes_on.and_then(|d| d.from.clone());
        self.tell_scene(Message::Ask(ask.clone()));
        let asked = self.asked();
        let new = Dragged {
            number,
            ask,
            asked,
            from,
        };
        let old = dragged.replace(Arc::new(new));
        drop(dragged);
        self.used(old);
    }

    /// Picks points, edges and faces, however many.
    pub fn pick(&self, what: PickParts) {
        self.tell_scene(Message::Pick(what));
    }

    /// The last command a person asked for, not in a drag, that said why it can't. Whoever asked for it takes it.
    pub fn take_refused(&self) -> Option<Ask> {
        lock(&self.shared.refused).take()
    }

    /// The last drag, also after its end.
    pub fn dragged(&self) -> Option<Arc<Dragged>> {
        lock(&self.shared.dragged).clone()
    }

    /// The scene's thread has come to its first command, which works on this.
    fn drag_begins(&self, number: u64, from: &Arc<State>) {
        let mut dragged = lock(&self.shared.dragged);
        if let Some(d) = dragged.as_mut().filter(|d| d.number == number) {
            *d = Arc::new(Dragged {
                number,
                ask: d.ask.clone(),
                asked: d.asked,
                from: Some(from.clone()),
            });
        }
    }

    /// From now on its commands say nothing about the scene as it is.
    fn drag_is_over(&self) {
        let mut dragged = lock(&self.shared.dragged);
        let old = dragged.take_if(|d| d.from.is_some());
        *dragged = match &old {
            Some(old) => Some(Arc::new(Dragged {
                number: old.number,
                ask: old.ask.clone(),
                asked: old.asked,
                from: None,
            })),
            None => dragged.take(),
        };
        drop(dragged);
        self.used(old);
    }

    /// How many commands were asked for since the start, and how many of them [`Desk::now`] has at least.
    pub fn asked(&self) -> u64 {
        self.shared.asked.load(Ordering::Acquire)
    }

    pub fn done(&self) -> u64 {
        let asked = self.asked(); // first, so what is asked for meanwhile counts as not done
        asked.saturating_sub(self.shared.behind.load(Ordering::Acquire))
    }

    /// The moment the person is at, in this scene.
    pub fn time(&self, scene: &Scene) -> Time {
        let first = Time::first(scene);
        Time {
            frame: self.frame().unwrap_or(first.frame),
            ..first
        }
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
        self.drag_is_over();
        self.tell_scene(Message::TakeBack(drag));
    }

    /// Without someone who waits for the answer the person is told.
    pub(crate) fn take_back_calls(&self, calls: Vec<u64>, answer: Option<Sender<Result<Vec<Name>, String>>>) {
        self.tell_scene(Message::TakeBackCalls(calls, answer));
    }

    /// Who knows the finished shapes.
    pub fn knows(&self, shapes: impl FinishedShapes + 'static) {
        let _ = self.shared.drops.set(Box::new(shapes)); // the first one does
    }

    pub(crate) fn finished(&self) -> Result<&dyn FinishedShapes> {
        let shapes = self.shared.drops.get().map(|l| &**l);
        shapes.ok_or_else(|| anyhow!("Nothing here can work out where things land and end"))
    }

    pub(crate) fn tell_scene(&self, what: Message) {
        self.shared.behind.fetch_add(1, Ordering::AcqRel);
        self.shared.asked.fetch_add(1, Ordering::AcqRel);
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

    /// Has the clipboard take a piece of the scene.
    pub(crate) fn copied(&self, piece: String, names: String) {
        *lock(&self.shared.copied) = Some(Copied { piece, names });
        self.wake();
    }

    /// What goes to the clipboard now. Whoever has the clipboard takes it.
    pub fn take_copied(&self) -> Option<Copied> {
        lock(&self.shared.copied).take()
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
        self.say(text, bad, false);
    }

    /// Tells the person something that is neither done nor broken: why a key does nothing here, or what was left alone.
    pub fn note(&self, text: &str) {
        self.say(text, false, true);
    }

    /// What was told last is no longer so.
    fn unsay(&self, text: &str) {
        lock(&self.shared.messages).pop_back_if(|last| *last.text == *text);
    }

    fn say(&self, text: &str, bad: bool, note: bool) {
        {
            let mut all = lock(&self.shared.messages);
            let again = all.pop_back_if(|last| *last.text == *text && last.bad == bad && last.note == note);
            all.push_back(Notice {
                text: text.into(),
                bad,
                note,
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

    /// How busy the PC and this program were, second by second, once [`Desk::log_performance`] began it.
    pub fn performance(&self) -> &PerformanceLog {
        &self.shared.performance
    }

    /// Counts a command for the performance log. A tool of an add-on goes by a name that someone else gave it, so it has none there.
    pub(crate) fn has_run(&self, id: &str, took: Duration) {
        let own = own_commands().iter().find(|c| c.id == id);
        let id = own.map_or("add-on tool", |c| c.id);
        let mut ran = lock(&self.shared.ran);
        let (times, longest) = ran.entry(id).or_default();
        (*times, *longest) = (*times + 1, took.max(*longest));
    }

    /// What ran since this was asked last, by hand or by a script: each command, how often, and its longest time.
    pub(crate) fn ran(&self) -> BTreeMap<&'static str, (u32, Duration)> {
        std::mem::take(&mut *lock(&self.shared.ran))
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
        self.shared.finals.look();
        self.ai().end();
        self.python().host().end();
        self.shared.simulations.end();
        self.jobs().end();
        self.scripts().end(); // after the jobs: one may be saving a page, and the page then says so
        let kept = self.journal().is_none_or(|j| j.end(done));
        self.addons().end();
        // One that was just about to begin is ended too, and the start takes its mark away.
        let until = Instant::now() + Duration::from_secs(2);
        while self.shared.events.going() && Instant::now() < until {
            self.python().host().end();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.shared.rights.flush();
        self.performance().end(); // after the last work, so that it is in there
        self.store().close();
        kept
    }

    /// Asks the window for another picture, from any thread.
    pub fn wake(&self) {
        (self.shared.wake)();
    }

    /// `over` is the version that was open when this was asked for. What was changed since is not taken away.
    pub(crate) fn put(&self, put: Put, over: u64) {
        let _ = self.to.send(Message::Put(put, over));
    }

    /// Puts in the scene that New starts with. Reads files, so not on the window's thread.
    pub(crate) fn put_first(&self, over: u64) {
        let first = self.home().map(|h| h.first());
        let (put, said) = first.unwrap_or_else(|| (Put::new(Scene::new()), None));
        self.put(put, over);
        if let Some(said) = said {
            self.tell(&said, true);
        }
    }

    /// Opens a scene in a job. What is open now stays until the new one is there. An `older` version gets no file of its own.
    /// `then` is dropped when that is over, however it went, and called when it was not stopped.
    pub(crate) fn open_file(&self, path: PathBuf, older: bool, over: u64, then: impl FnOnce() + Send + 'static) {
        let path = std::path::absolute(&path).unwrap_or(path); // it has to be found after a crash, wherever that start is from
        let (desk, from) = (self.clone(), path.clone());
        let name = file_name(&path);
        let (folders, mine) = (self.folders().cloned(), self.session());
        let work = {
            let desk = desk.clone();
            move |job: &Arc<Job>| {
                desk.after_saves(|| job.check())?;
                let (scene, from, stamp) = open_any(&from, |part| job.is_at(part))?;
                let twice =
                    folders.is_some_and(|f| sessions::others(&f.local.join("sessions"), &from, mine.as_deref()));
                Ok((scene, from, stamp, twice))
            }
        };
        let after = move |did: Result<(Scene, PathBuf, Option<Stamp>, bool)>| {
            match did {
                Ok((scene, from, stamp, twice)) => {
                    if let Some(format) = scene.newer() {
                        let text = format!(
                            "{} was saved by a newer Orrastra (format {format}). What this one doesn't know is kept, but not shown",
                            file_name(&path)
                        );
                        desk.tell(&text, true);
                    } else if from != path {
                        let folder = from.parent().unwrap_or(&from).display();
                        desk.tell(&format!("Unpacked into {folder}"), false);
                    }
                    if twice && !older {
                        let text = format!(
                            "{} is also open in another Orrastra. Whoever saves second is asked first",
                            file_name(&from)
                        );
                        desk.tell(&text, true);
                    }
                    let objects = scene.objects().len();
                    let (file, beside) = if older { (None, Some(from)) } else { (Some(from), None) };
                    if let Some(file) = &file {
                        desk.remember(file, objects, desk.turn());
                    }
                    let put = Put {
                        scene,
                        file,
                        stamp,
                        beside,
                        older,
                        saved: true,
                    };
                    desk.put(put, over);
                }
                Err(e) => {
                    let why = format!("{e:#}");
                    desk.tell(&why, true);
                    let older = if older { vec![] } else { orrastra_scene::older(&path) };
                    *lock(&desk.shared.broken) = Some(Broken { path, why, older });
                    desk.wake();
                }
            }
            then();
        };
        self.jobs()
            .start("open", ("Opening", &*name), Urgency::Hand, work, after);
    }

    /// The file that could not be opened just now. Whoever asks shows it.
    pub fn take_broken(&self) -> Option<Broken> {
        lock(&self.shared.broken).take()
    }

    /// The person's files of before and their startup scene. None are read or written without folders, or after
    /// [`Desk::use_factory`].
    pub fn home(&self) -> Option<Home> {
        let theirs = lock(&self.shared.drawer).is_some();
        let many = self.preferences().number("recent_files") as usize;
        self.folders().filter(|_| theirs).cloned().map(|f| Home(f, many))
    }

    /// Has files on this server looked at, now and whenever Orrastra runs. For when the person said so.
    pub fn trust(&self, server: &str) {
        orrastra_scene::outside::trust(&format!("//{server}/"));
        let known = self.preferences().text("servers");
        let known = if known.trim().is_empty() {
            "".into()
        } else {
            format!("{known}, ")
        };
        self.prefer([Preferences::set("servers", format!("{known}{server}").as_str().into())]);
    }

    /// Notes an opened or saved file for Open Recent.
    fn remember(&self, file: &Path, objects: usize, turn: u64) {
        let file = file.to_owned();
        self.quietly(move |desk| {
            let mut turns = lock(&desk.shared.recent);
            desk.home()
                .map_or(Ok(()), |home| home.remember(&file, objects, turn, &mut turns))
        });
    }

    /// Does something small outside the scene, on another thread. Only an error is told.
    pub(crate) fn quietly(&self, what: impl FnOnce(&Desk) -> Result<()> + Send + 'static) {
        let desk = self.clone();
        self.jobs().must(
            "Files",
            {
                let desk = desk.clone();
                move |_| what(&desk)
            },
            move |did| {
                if let Err(e) = did {
                    desk.tell(&format!("{e:#}"), true);
                }
                desk.wake();
            },
        );
    }

    /// Outside files that were found in several places: the person chooses.
    pub fn several(&self) -> BTreeMap<Name, Vec<Name>> {
        lock(&self.shared.several).clone()
    }

    pub(crate) fn found_several(&self, found: BTreeMap<Name, Vec<Name>>) {
        *lock(&self.shared.several) = found;
    }

    /// Saves the scene of this state in a job.
    pub(crate) fn save_file(&self, state: &State, path: PathBuf, how: Save) {
        let path = std::path::absolute(&path).unwrap_or(path);
        self.save_to(state, move || path, how);
    }

    /// Saves under the next number that is free once it is this one's turn.
    pub(crate) fn save_next(&self, state: &State, path: PathBuf) {
        self.save_to(state, move || orrastra_scene::next_name(&path), Save::Own);
    }

    /// `to` is asked in the job, once it is this one's turn.
    pub(crate) fn save_to(&self, state: &State, to: impl FnOnce() -> PathBuf + Send + 'static, how: Save) {
        *lock(&self.shared.conflict) = None;
        let (desk, from) = (self.clone(), state.source().map(Path::to_owned));
        let (scene, version, opened) = (self.whole(state), state.version, state.opened);
        let (going, all) = (self.begin_save(), self.clone());
        let turn = going.1;
        let objects = scene.objects().len();
        let work = move || {
            let going = going; // all of it: the number alone would end the turn before the save begins
            let to = to();
            let own = (how != Save::Copy).then_some(opened);
            let wrote = all.write(&scene, &to, from.as_deref(), own, going.1, how == Save::Over)?;
            all.hand_frames(opened, &to);
            Ok((to, wrote))
        };
        let name = state.name();
        self.alone(("Saving", &*name), work, move |did| match did {
            Ok((path, wrote)) => {
                let name = file_name(&path);
                if how == Save::Copy {
                    desk.tell(&format!("Saved a copy, {name}"), false);
                    return;
                }
                desk.remember(&path, objects, turn);
                let _ = desk.to.send(Message::Saved(Saved {
                    opened,
                    version,
                    path,
                    turn,
                    wrote,
                }));
                desk.tell(&format!("Saved {name}"), false);
            }
            Err(e) if e.is::<Conflict>() => {
                *lock(&desk.shared.conflict) = e.downcast().ok();
                desk.wake();
            }
            Err(e) => desk.tell(&format!("{e:#}"), true),
        });
    }

    /// Opens a scene and waits until it is there, for a program without a window.
    pub fn open_now(&self, path: &Path) -> Result<()> {
        self.after_saves(|| Ok(()))?;
        let (scene, file, stamp) = open_any(path, |_| Ok(()))?;
        let put = Put {
            file: Some(file.clone()),
            stamp,
            ..Put::new(scene)
        };
        self.put(put, self.now().version);
        self.settle();
        ensure!(
            self.now().file.as_deref() == Some(&*file),
            "{} was not opened",
            file_name(path)
        );
        self.wait_for_frames(|| true);
        Ok(())
    }

    /// Opens the scene of a final as it was, and waits until it is there. The frames of its simulations are those the scene has.
    pub fn open_final(&self, finals: &Finals, one: &Final) -> Result<()> {
        one.servers
            .iter()
            .for_each(|server| orrastra_scene::outside::trust(&format!("//{server}/")));
        let beside = one.beside.clone().unwrap_or_else(|| finals.scene_file(&one.id));
        let put = Put {
            beside: Some(beside),
            older: true,
            ..Put::new(finals.scene(one)?)
        };
        let before = self.now().opened;
        self.put(put, self.now().version);
        self.settle();
        ensure!(self.now().opened != before, "The scene of this render was not opened");
        self.wait_for_frames(|| true);
        Ok(())
    }

    pub(crate) fn scripts_with_render(&self, scene: &Scene) -> Vec<Name> {
        self.shared.events.of_render(scene, &self.shared.rights)
    }

    /// Runs the scripts of a scene that go with a render at this moment of it, one after the other. The names of those that failed.
    pub fn run_with_final(&self, one: &Final, event: &str) -> Vec<Name> {
        let all = crate::events::scene_scripts(&self.now().scene).into_iter();
        let runs = all.filter(|s| *s.when == *event && one.scripts.contains(&s.name));
        let fails = runs.filter(|script| {
            let run = crate::Script {
                name: script.name.to_string(),
                code: script.code.to_string(),
                event: true,
                ..crate::Script::default()
            };
            !self.python().wait(self, run)
        });
        let fails = fails.map(|s| s.name).collect();
        self.settle();
        fails
    }

    /// Saves the scene to its file and waits for it.
    pub fn save_now(&self) -> Result<()> {
        let now = self.now();
        let path = now
            .file
            .clone()
            .ok_or_else(|| anyhow!("The scene has no file to save it to"))?;
        let (opened, version) = (now.opened, now.version);
        let (turn, wrote) = self.write_file(&self.whole(&now), &path, Some(&path), Some(opened))?;
        let _ = self.to.send(Message::Saved(Saved {
            opened,
            version,
            path,
            turn,
            wrote,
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

    /// Writes scene files, one job after the other: two at the same file would get in each other's way.
    pub(crate) fn alone<T: 'static>(
        &self,
        name: impl Into<JobName>,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) {
        let work = move |_: &Arc<Job>| {
            let _one = lock(&WRITES);
            work()
        };
        self.jobs().must(name, work, after);
    }

    /// The scene of this state as its file is to have it, with how it is looked at.
    pub(crate) fn whole(&self, state: &State) -> Scene {
        let mut scene = state.scene.clone();
        let mut window = scene.top("window").and_then(Value::map).cloned().unwrap_or_default();
        let kept = lock(&self.shared.kept).clone();
        if kept.0 == state.opened {
            kept.1.iter().for_each(|(name, value)| window.set(name, value.clone()));
        }
        state.write_picked(&mut window);
        scene.set_top("window", Value::Map(window));
        let now = home::seconds();
        let known = scene.top("info").and_then(Value::map).cloned().unwrap_or_default();
        let made = known.get("made").and_then(Value::number).map_or(now, |n| n as i64);
        let made = *lock(&self.shared.saves).made.entry(state.opened).or_insert(made);
        // nothing about whose computer it is: scenes are sent around
        let info = [
            ("made", made),
            ("saved", now),
            ("objects", scene.objects().len() as i64),
        ];
        let info = info.into_iter().fold(known, |mut all, (name, value)| {
            all.set(name, value.into());
            all
        });
        scene.set_top("info", Value::Map(info));
        scene
    }

    /// The place of a save or an opened file among all of them.
    fn turn(&self) -> u64 {
        let mut saves = lock(&self.shared.saves);
        saves.turns += 1;
        saves.turns
    }

    /// The turn of a save. What is opened after it waits until it is over.
    fn begin_save(&self) -> Turn {
        let turn = self.turn();
        lock(&self.shared.saves).going.insert(turn);
        Turn(self.clone(), turn)
    }

    /// Waits for the saves that were asked for so far. A file is opened after them: written again once it was read, it would no
    /// longer be what the journal begins with.
    pub(crate) fn after_saves(&self, goes_on: impl Fn() -> Result<()>) -> Result<()> {
        let last = lock(&self.shared.saves).turns;
        while lock(&self.shared.saves).going.first().is_some_and(|turn| *turn <= last) {
            goes_on()?;
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    /// Writes it, if no later save was there first. `opened` is the scene the file was opened as, if it was: when someone else
    /// changed it since, this fails with [`Conflict`], or with `over` keeps theirs beside it. Whoever calls holds [`WRITES`].
    fn write(
        &self,
        scene: &Scene,
        to: &Path,
        from: Option<&Path>,
        opened: Option<u64>,
        turn: u64,
        over: bool,
    ) -> Result<Wrote> {
        let (newest, known) = {
            let saves = lock(&self.shared.saves);
            (saves.done.get(to).copied(), saves.stamps.get(to).cloned())
        };
        if newest.is_some_and(|n| n >= turn) {
            let stamp = known.map(|(_, stamp)| stamp);
            return Ok(Wrote { files: None, stamp });
        }
        if let Some((_, stamp)) = known.filter(|(of, _)| Some(*of) == opened)
            && to.exists()
            && !stamp.still(to)?
        {
            if !over {
                let theirs = Stamp::of(to)?;
                bail!(Conflict {
                    file: to.into(),
                    bytes: theirs.bytes,
                    written: theirs.written,
                });
            }
            orrastra_scene::keep_theirs(to, |kept| crate::simulations::copy_frames(to, kept))
                .context("The other file can't be kept, so nothing was saved")?;
        }
        if let Some(journal) = self.journal() {
            journal.whole(); // it may still start from the file as it was opened, and this is about to be another
        }
        let older = self.preferences().number("save_versions") as usize;
        let scene = &orrastra_nodes::with_tiles(scene);
        let files = orrastra_scene::save(scene, to, orrastra_scene::How { from, older })?;
        let stamp = Stamp::of(to).ok();
        let mut saves = lock(&self.shared.saves);
        saves.done.insert(to.into(), turn);
        match (&stamp, opened) {
            (Some(stamp), Some(opened)) => drop(saves.stamps.insert(to.into(), (opened, stamp.clone()))),
            (None, Some(_)) => drop(saves.stamps.remove(to)),
            (_, None) => {}
        }
        Ok(Wrote { files, stamp })
    }

    /// Saves a scene here and now, for a script. Gives its place among all saves too.
    pub(crate) fn write_file(
        &self,
        scene: &Scene,
        to: &Path,
        from: Option<&Path>,
        opened: Option<u64>,
    ) -> Result<(u64, Wrote)> {
        let turn = self.begin_save();
        let _one = lock(&WRITES);
        let wrote = self.write(scene, to, from, opened, turn.1, false)?;
        if let Some(opened) = opened {
            self.hand_frames(opened, to);
        }
        Ok((turn.1, wrote))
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
        let ai = who.call().is_some();
        let began = Instant::now();
        for round in 1.. {
            while ai && self.shared.held.load(Ordering::Acquire) {
                ensure!(
                    began.elapsed() < Duration::from_secs(60),
                    "The person has something in hand and does not let go. Try again later"
                );
                ensure!(!self.ai().stopped(), "It was stopped");
                std::thread::sleep(Duration::from_millis(10));
            }
            let (answer, put) = channel();
            let _ = self.to.send(Message::Script {
                from,
                made: Box::new(made),
                asked: asked.clone(),
                name: name.into(),
                who,
                last: round >= 5, // someone keeps dragging: the scene's thread does it, and they wait a moment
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
}

/// Opens a scene file, and says what it was like.
pub(crate) fn open_any(path: &Path, goes_on: impl FnMut(f32) -> Result<()>) -> Result<(Scene, PathBuf, Option<Stamp>)> {
    let stamp = Stamp::of(path).ok(); // first: what is changed while it is read counts as changed
    let (scene, from) = one_file::open_any(path, goes_on)?;
    let stamp = if from == path { stamp } else { Stamp::of(&from).ok() };
    Ok((scene, from, stamp))
}

pub(crate) fn file_name(path: &Path) -> String {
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
    // most that only delete never need one
    if command.makes() && !args.text("new").is_empty() {
        edit.begin(args.text("new"))?;
    }
    edit.frame = args.frame();
    let Run::Change(run) = command.run else {
        bail!("{} changes nothing in the scene", command.name)
    };
    let scene = &edit.state.scene;
    let before = scene.followers().next().is_some().then(|| scene.clone());
    run(edit, args)?;
    crate::rulers::leave(edit);
    crate::follow::keep_up(edit, before.as_ref());
    if let Some((id, what, by)) = edit.overruled.take()
        && edit.said.is_none()
        && edit.state.scene.objects().get(&id).is_some()
    {
        let label = edit.label(&id);
        edit.say(format!(
            "{by} says {what}, not the numbers of {label}. Switch it off or lower its Influence to change that"
        ));
    }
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
    if drops::drops(id) {
        return Ok(state.version);
    }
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
    /// It could not be done where the hand was last, and that was said.
    refused: bool,
    /// What it told the person last.
    said: Option<crate::edit::Said>,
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
    /// The drop that is being worked out, and those that begin after it.
    falling: Option<Underway>,
    falls_later: VecDeque<(&'static Command, Args)>,
    /// What was picked before, and after going back there.
    earlier: VecDeque<Picked>,
    later: Vec<Picked>,
    /// Which step's picks were picked again last, counted back from the newest, and at which version of the scene.
    used: Option<(u64, usize)>,
    repeat: Option<Arc<Last>>,
    spare: Option<Spare>,
    marks: Vec<(Name, Arc<State>)>,
    /// What the last change touched, for the journal.
    touched: Option<Touched>,
    /// The rule that is being worked out, and how many there were.
    rule: Option<u64>,
    rules: u64,
    /// What goes on from what that rule finds, and the picks after it.
    waits: VecDeque<Message>,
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
        falling: None,
        falls_later: VecDeque::new(),
        earlier: VecDeque::new(),
        later: vec![],
        used: None,
        repeat: None,
        spare: None,
        marks: vec![],
        touched: None,
        rule: None,
        rules: 0,
        waits: VecDeque::new(),
    };
    if let Some(journal) = desk.journal() {
        journal.scene(Origin::New, now.moment(), None);
    }
    let mut line = VecDeque::new();
    let mut left_out = 0;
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
            left_out += 1; // done with the one that takes its place
            continue;
        }
        let began = Instant::now();
        let last = now.state.clone();
        let drags = matches!(&message, Message::Ask(ask) if ask.drag.is_some());
        let gives_up = matches!(message, Message::TakeBack(_));
        let (mut tell, mut told) = (None, None);
        let (mut origin, mut happened) = (None, None);
        let asked = matches!(
            message,
            Message::Ask(_)
                | Message::Pick(_)
                | Message::RuleOver(_)
                | Message::TakeBack(_)
                | Message::TakeBackCalls(..)
                | Message::Landed(_)
        );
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
                let id = ask.id.clone();
                if did.is_err() && ask.drag.is_none() {
                    *lock(&desk.shared.refused) = Some(ask);
                }
                (id, did)
            }
            Message::Landed(landed) => {
                let id = landed.of.command.id.into();
                let did = catch_unwind(AssertUnwindSafe(|| now.land(desk, *landed)));
                let did = did.unwrap_or_else(|_| Err(anyhow!("Something in Orrastra broke; the scene is as it was")));
                (id, did)
            }
            Message::Pick(what) => {
                let did = catch_unwind(AssertUnwindSafe(|| now.pick_or_wait(desk, what)));
                let did = did.unwrap_or_else(|_| Err(anyhow!("Something in Orrastra broke; the pick is as it was")));
                ("select_parts".into(), did)
            }
            Message::RuleOver(rule) => {
                if now.rule == Some(rule) {
                    now.rule = None;
                    // in the order they were asked, and before all that came since
                    let waited = std::mem::take(&mut now.waits);
                    desk.shared.behind.fetch_add(waited.len() as u64, Ordering::AcqRel);
                    waited.into_iter().rev().for_each(|message| line.push_front(message));
                }
                ("select_parts".into(), Ok(()))
            }
            Message::TakeBack(drag) => {
                now.take_back(desk, drag);
                ("undo".into(), Ok(()))
            }
            Message::TakeBackCalls(calls, answer) => {
                let did = now.take_back_calls(desk, &calls);
                match answer {
                    Some(answer) => {
                        told = Some((answer, did.map_err(|e| format!("{e:#}"))));
                        ("undo".into(), Ok(()))
                    }
                    None => ("undo".into(), did.map(|_| ())),
                }
            }
            Message::Put(put, over) if now.state.changed() && now.state.version != over => {
                let name = put.file.map_or("The other scene".into(), |f| file_name(&f));
                let why = anyhow!("{name} was not opened, because you changed this scene meanwhile. Open it again");
                ("open".into(), Err(why))
            }
            Message::Put(put, _) => {
                let Put {
                    scene,
                    file,
                    stamp,
                    beside,
                    older,
                    saved,
                } = put;
                let mut edit = Edit::new(State::clone(&now.state));
                *edit.scene() = scene;
                edit.state.read_picked();
                (edit.state.beside, edit.state.older) = (beside, older);
                desk.found_several(BTreeMap::new());
                edit.state.opened = now.files.len() as u64;
                now.open(desk, edit);
                now.opened(desk, file, stamp, if saved { now.state.version } else { 0 });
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
                        stamp: s.wrote.stamp,
                    };
                }
                if now.state.opened == s.opened
                    && let Some(Value::Map(files)) = s.wrote.files
                {
                    // no change of the scene, and no step to undo
                    let scene = &mut Arc::make_mut(&mut now.state).scene;
                    let mut all = scene.top("files").and_then(Value::map).cloned().unwrap_or_default();
                    files.iter().for_each(|(path, about)| all.set(path, about.clone()));
                    scene.set_top("files", Value::Map(all));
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
                let held = who.call().is_some() && desk.shared.held.load(Ordering::Acquire);
                let made = match (fits, last) {
                    _ if held => Ok(None),
                    (true, _) => Ok(Some(*made)),
                    (_, true) => again(desk, &now.state, &asked).map(Some),
                    _ => Ok(None),
                };
                let said = match made {
                    Ok(Some(mut edit)) => {
                        if who.call().is_some() {
                            // what an AI picks is for its script alone
                            edit.state.collections = now.state.collections.clone();
                            edit.state.pick_again(&now.state.all_picked());
                        }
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
        if asked {
            desk.has_run(&id, took);
        }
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
            let home = now.state.place().and_then(Path::parent);
            if now.state.scene.home() != home {
                let home = home.map(Path::to_owned);
                Arc::make_mut(&mut now.state).scene.set_home(home.as_deref());
            }
        }
        // Before anyone sees it: whoever saves what they see asks the journal first whether it can do without the file.
        if let Some(journal) = desk.journal()
            && (moved || origin.is_some())
        {
            let (moment, stamp) = (now.moment(), now.files[now.state.opened as usize].stamp.clone());
            match origin {
                Some(origin) => journal.scene(origin, moment, stamp),
                None => desk.used(journal.now(moment, stamp)),
            }
        }
        if moved {
            now.tell_history(desk);
            let old = std::mem::replace(&mut *lock(&desk.shared.now), now.state.clone());
            desk.used(old);
            desk.shared.simulations.look();
            desk.wake();
        }
        if gives_up || !drags && now.state.version != last.version {
            desk.drag_is_over();
        }
        if asked {
            let done = 1 + std::mem::take(&mut left_out);
            desk.shared.behind.fetch_sub(done, Ordering::AcqRel);
        }
        // Only now, so that whoever hears it also sees it.
        if let Some(event) = happened {
            desk.happened(event);
        }
        if let Some((answer, said)) = tell {
            let _ = answer.send(said); // the script may be gone
        }
        if let Some((answer, said)) = told {
            let _ = answer.send(said);
        }
        desk.used(last);
    }
}

impl Now {
    fn ask(&mut self, desk: &Desk, ask: &Ask) -> Result<()> {
        // Invert while parts are picked means the parts, as the same key does in Blender
        let parts;
        let ask = match *ask.id == *"select_invert" && !self.state.parts.is_empty() {
            true => {
                parts = Ask {
                    id: "parts_invert".into(),
                    args: Args::default(),
                    drag: None,
                };
                &parts
            }
            false => ask,
        };
        let command = command(&ask.id).ok_or_else(|| unknown(&ask.id))?;
        if self.waits(command, ask) {
            return Ok(());
        }
        if let Run::Outside(run) = command.run {
            let args = command.inputs(&self.state, &ask.args)?;
            if drops::drops(command.id) {
                return self.run(desk, command, args);
            }
            match command.id {
                "undo" if self.take_back_drop(desk) => {}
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
                "repeat_last" => return self.repeat(desk, None),
                "repeat_step" => {
                    let step = args.0.get("step").and_then(Value::number).unwrap_or(0.0) as usize;
                    return self.repeat(desk, Some(step).filter(|s| *s > 0));
                }
                "select_used" => self.pick_used(desk, true)?,
                "select_used_later" => self.pick_used(desk, false)?,
                "restore_undone" => self.restore_undone(desk)?,
                "hold" => self.hold(desk, args.text("mark")),
                "delete_simulated_frames" => {
                    let steps = self.undo.iter().chain(&self.redo);
                    let steps = steps.chain(self.spare.iter().flat_map(|spare| &spare.steps));
                    let marks = self.marks.iter().map(|(_, state)| state);
                    let all = steps.map(|step| &step.before).chain(marks);
                    desk.shared.simulations.delete(all.cloned().collect());
                }
                "fetch" => self.fetch(desk, args.text("mark"))?,
                _ => run(desk, &self.state, &args)?,
            }
            return Ok(());
        }
        if let Run::Picks(_) = command.run {
            let args = command.inputs(&self.state, &ask.args)?;
            let began = self.state.parts.clone();
            return self.pick_by(desk, command, args, began);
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
                desk.drag_begins(number, &self.state);
                self.drag = Some(Going {
                    number,
                    before: self.state.clone(),
                    stepped: false,
                    redo: VecDeque::new(),
                    refused: false,
                    said: None,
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
        // where the hand is now it may do nothing at all, and a little further on it does again
        let refused = run_change(&mut edit, command, &args).err();
        if refused.is_some() {
            edit = Edit::new(State::clone(&before));
        }
        if stepped {
            self.undo.pop_back();
        }
        desk.used(std::mem::replace(&mut self.state, before));
        let changed = edit.changed;
        let said = edit.said.take();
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
        if let Some(why) = refused.as_ref().filter(|_| !going.refused) {
            desk.note(&format!("{why:#}"));
        }
        going.refused = refused.is_some();
        if going.said != said {
            // it no longer holds, as when a key gives back what another had changed
            if let Some(old) = &going.said {
                desk.unsay(&old.what);
            }
            if let Some(said) = &said {
                said.tell(desk); // once is enough for a drag, also of what comes up on the way
            }
            going.said = said;
        }
        self.drag = Some(going);
        Ok(())
    }

    /// Runs a command on the newest state, with inputs that are complete.
    fn run(&mut self, desk: &Desk, command: &'static Command, args: Args) -> Result<()> {
        if drops::drops(command.id) {
            // what is picked now, and not when its turn comes
            let mut args = args;
            let all: Vec<Value> = args.objects(&self.state)?.into_iter().map(Value::Text).collect();
            args.0.set("objects", Value::List(all.into()));
            // one after the other, so the second finds the first where it came to rest
            let same = |of: &'static Command, inputs: &Args| of.id == command.id && *inputs == args;
            match (&self.falling, self.falls_later.back()) {
                (None, _) => self.falling = Some(drops::start(desk, &self.state, command, args, None)?),
                (_, Some((of, inputs))) if same(of, inputs) => {}
                (Some(first), None) if !first.adjusts && same(first.command, &first.inputs) => {}
                _ => self.falls_later.push_back((command, args)),
            }
            return Ok(());
        }
        let mut edit = Edit::new(State::clone(&self.state));
        run_change(&mut edit, command, &args)?;
        if let Some(said) = &edit.said {
            said.tell(desk);
        }
        let name = named(command, &args, &self.state);
        let did = Last::new(command, args, &self.state, &edit);
        self.take(desk, edit, name, Who::Person, Some(did));
        Ok(())
    }

    /// Takes in where dropped objects came to rest, and begins the next drop.
    fn land(&mut self, desk: &Desk, landed: Landed) -> Result<()> {
        let waited = |of: &mut Underway| Arc::ptr_eq(&of.given_up, &landed.of.given_up);
        if self.falling.take_if(waited).is_none() {
            return Ok(()); // the same with other inputs took its place, or another scene was opened
        }
        let mut done = self.put_down(desk, landed);
        while self.falling.is_none()
            && let Some((command, args)) = self.falls_later.pop_front()
        {
            done = done.and(self.run(desk, command, args));
        }
        done
    }

    /// Undo while something still falls: the newest drop doesn't happen, and that is all. One that was only changed in the strip goes back
    /// as a step.
    fn take_back_drop(&mut self, desk: &Desk) -> bool {
        let waited = self.falls_later.pop_back().is_some();
        let old = if waited { None } else { self.falling.take() };
        let is_new = waited || old.as_ref().is_some_and(|of| !of.adjusts);
        if let Some(old) = old {
            old.give_up();
        }
        if is_new {
            desk.note("The last step was taken back before it was done");
        }
        is_new
    }

    /// Puts dropped objects where they came to rest, as a step of the command that dropped them.
    fn put_down(&mut self, desk: &Desk, Landed { of, found }: Landed) -> Result<()> {
        let Underway {
            command,
            inputs,
            over,
            adjusts,
            ..
        } = of;
        let (moves, said) = found?;
        ensure!(
            self.state.version == over,
            "Nothing was moved, because the scene changed meanwhile. Try again"
        );
        let before = self.undo.back().filter(|_| adjusts).map(|step| step.before.clone());
        let before = before.unwrap_or_else(|| self.state.clone());
        let mut edit = Edit::new(State::clone(&before));
        if let Some(moves) = &moves {
            let put = crate::command("put_down").expect("it is one of ours");
            run_change(&mut edit, put, moves)?;
        }
        if let Some(said) = &edit.said {
            said.tell(desk);
        }
        if let Some(said) = said {
            desk.note(&said);
        }
        if adjusts {
            // also when it now changes nothing: the step stays, to adjust it further
            edit.changed = true;
            // what was picked while it fell stays picked
            edit.state.pick_again(&self.state.all_picked());
            self.undo.pop_back();
            desk.used(std::mem::replace(&mut self.state, before));
        }
        let name = named(command, &inputs, &self.state);
        let did = Last::new(command, inputs, &self.state, &edit);
        self.take(desk, edit, name, Who::Person, Some(did));
        Ok(())
    }

    fn pick_by(&mut self, desk: &Desk, command: &'static Command, args: Args, began: Arc<[Anchor]>) -> Result<()> {
        self.rules += 1;
        self.rule = Some(self.rules);
        let under = Under(desk.clone(), self.rules);
        pick_by(desk, &self.state, command, args, began, under)
    }

    /// Whether this waits for the rule before it. In a row of changes to the settings of one the newest counts.
    fn waits(&mut self, command: &Command, ask: &Ask) -> bool {
        let goes_on = matches!(command.run, Run::Picks(_)) || ["adjust_last", "hide_parts"].contains(&command.id);
        if self.rule.is_none() || !goes_on {
            return false;
        }
        let which = |ask: &Ask| -> Option<Vec<Name>> {
            let given = ask.args.0.get("inputs").filter(|_| *ask.id == *"adjust_last")?;
            Some(given.map()?.iter().map(|(name, _)| name.clone()).collect())
        };
        let new = which(ask);
        self.waits
            .pop_back_if(|last| new.is_some() && matches!(last, Message::Ask(last) if which(last) == new));
        self.waits.push_back(Message::Ask(ask.clone()));
        true
    }

    /// A pick by hand that goes on from what is picked waits for the rule before it, and all do when something else waits. A new pick
    /// alone takes its place at once.
    fn pick_or_wait(&mut self, desk: &Desk, what: PickParts) -> Result<()> {
        if self.rule.is_some() && what.rule.is_none() {
            if what.how != "new" || !self.waits.is_empty() {
                self.waits.push_back(Message::Pick(what));
                return Ok(());
            }
            self.rule = None;
        }
        self.pick(desk, what)
    }

    /// The rule comes to nothing, and so does what was to go on from it. The next pick begins anew.
    fn drop_waiting(&mut self) {
        let pick = self.waits.iter().position(|m| matches!(m, Message::Pick(_)));
        self.waits.drain(..pick.unwrap_or(self.waits.len()));
    }

    fn pick(&mut self, desk: &Desk, mut what: PickParts) -> Result<()> {
        let state = self.state.clone();
        let (from, now) = (&what.from, &state);
        if from.opened != now.opened {
            return Ok(()); // it was about the scene before
        }
        if let Some(rule) = &what.rule {
            if self.rule != Some(rule.number) {
                return Ok(()); // a click has taken its place
            }
            if from.parts != now.parts || from.picked != now.picked {
                self.drop_waiting();
                return Ok(()); // something else was picked meanwhile
            }
        }
        let on: BTreeSet<&Name> = what.parts.iter().filter_map(|p| p.object.as_ref()).collect();
        let others = (from.version != now.version).then(|| now.scene.differs(&from.scene));
        let node = |state: &State, object: &Name| state.scene.objects().get(object).and_then(|o| o.node().cloned());
        let is_as_before = |object: &&Name| {
            let is = node(now, object);
            let steps = || now.scene.steps(is.as_ref().expect("asked before"), 100_000);
            let same = |others: &BTreeSet<Name>| !steps().iter().any(|step| others.contains(step));
            is.is_some() && is == node(from, object) && others.as_ref().is_none_or(same)
        };
        if !on.iter().all(is_as_before) {
            if what.rule.is_some() {
                self.drop_waiting();
            }
            bail!("The shape changed before it was known what to pick there, so nothing was picked. Pick again");
        }
        let (hidden, before) = (hidden_as_written(&now.scene), hidden_as_written(&from.scene));
        if !Arc::ptr_eq(&hidden, &before) && !hidden.is_empty() {
            // some may have been hidden since
            let hidden = read_hidden(&hidden);
            let which = |p| (Anchor::name(p), same(&what.on, p));
            let hidden: HashSet<_> = hidden.iter().map(which).collect();
            let left = what.parts.iter().filter(|p| !hidden.contains(&which(p)));
            what.parts = left.cloned().collect();
        }
        if let Some(rule) = what.rule.as_ref().filter(|r| r.command.id == HIDE_OTHERS) {
            let hide = command("hide_parts").ok_or_else(|| unknown(rule.command.id))?;
            let args = hide.inputs(now, &hide.ready(&these(&what.parts)))?;
            return self.run(desk, hide, args);
        }
        let mut edit = Edit::new(State::clone(now));
        pick_these(&mut edit, &what);
        if let Some(said) = &edit.said {
            said.tell(desk);
        }
        self.take(desk, edit, "Pick".into(), Who::Person, None);
        if let Some(rule) = what.rule.filter(|r| !r.command.inputs.is_empty()) {
            let state = Arc::make_mut(&mut self.state);
            // no step to undo, but its settings can be changed as long as nothing else is picked or done
            state.last = Some(Arc::new(Last {
                command: rule.command,
                args: rule.args,
                picked: state.picked.clone(),
                collections: state.collections.clone(),
                made: vec![],
                began: Some(rule.began),
            }));
        }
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
                    desk.note("The oldest steps can no longer be undone, to save memory");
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
            desk.note(&text);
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
                beside: found.beside.clone(),
                older: found.older,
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
            falling: None,
            falls_later: VecDeque::new(),
            earlier: VecDeque::new(),
            later: vec![],
            used: None,
            repeat: None,
            spare: None,
            marks: back.marks.into_iter().map(|(name, then)| (name, state(then))).collect(),
            touched: None,
            rule: None,
            rules: self.rules,
            waits: VecDeque::new(),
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
        self.falls_later.clear();
        if let Some(old) = self.falling.take() {
            old.give_up();
        }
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
        let going = self.falling.as_ref();
        ensure!(
            going.is_none_or(|of| of.adjusts),
            "Something is still on its way. Change this once it is there"
        );
        // what was changed a moment ago counts too, though it has not landed yet
        let is_newest = |of: &&Underway| of.over == self.state.version && of.command.id == last.command.id;
        let newest = going.filter(is_newest).map(|of| &of.inputs);
        let mut args = newest.unwrap_or(&last.args).clone();
        for (name, value) in given.iter() {
            args.0.set(name, value.clone());
        }
        if let Some(began) = &last.began {
            let args = last.command.inputs(&self.state, &args)?;
            return self.pick_by(desk, last.command, args, began.clone());
        }
        let step = self.undo.back().ok_or_else(|| anyhow!("There is nothing to adjust"))?;
        let before = step.before.clone();
        let args = last.command.inputs(&before, &args)?;
        if drops::drops(last.command.id) {
            let going = drops::start(desk, &self.state, last.command, args, Some(&before))?;
            if let Some(old) = self.falling.replace(going) {
                old.give_up();
            }
            return Ok(());
        }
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

    /// Does the last thing again, or a step of the history, counted from 1.
    fn repeat(&mut self, desk: &Desk, step: Option<usize>) -> Result<()> {
        let last = match step {
            None => self.repeat.clone().ok_or_else(|| anyhow!("Nothing was done yet"))?,
            Some(step) => {
                let step = self
                    .undo
                    .get(step - 1)
                    .ok_or_else(|| anyhow!("There is no step {step}"))?;
                let several = || anyhow!("{} was more than one command, so it can't be repeated", step.name);
                step.did.clone().ok_or_else(several)?
            }
        };
        let goes_on = [
            "duplicate",
            "duplicate_linked",
            "repeat_copy",
            "move",
            "rotate",
            "scale",
        ];
        if step.is_none()
            && goes_on.contains(&last.command.id)
            && crate::commands::copies::goes_on(&self.state, desk.time(&self.state.scene))
        {
            let command = crate::command("repeat_copy").expect("it is in the list");
            let args = command.inputs(&self.state, &command.ready(&Args::default().at(desk.frame())))?;
            return self.run(desk, command, args);
        }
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
        let mut args = args.at(desk.frame());
        if let Some(about) = self.same_middle(&last, &args)? {
            args.0.set("about", about.into());
        }
        let args = last.command.inputs(&self.state, &last.command.ready(&args))?;
        self.run(desk, last.command, args)
    }

    /// The point to turn or size about when `last` is done again with these inputs. It was the middle of what was picked then, or the
    /// place of the active object: now it is that of what is picked now. None for a point of its own, such as the 3D cursor.
    fn same_middle(&self, last: &Arc<Last>, args: &Args) -> Result<Option<V3>> {
        let Some(about) = last.args.0.get("about").and_then(Value::numbers::<3>) else {
            return Ok(None);
        };
        // an undone step has the scene after it, where that point is the same
        let steps = self.undo.iter().chain(&self.redo);
        let is_it = |s: &&Step| s.did.as_ref().is_some_and(|did| Arc::ptr_eq(did, last));
        let Some(step) = steps.rev().find(is_it) else {
            return Ok(None);
        };
        let points = |state: &State, args: &Args, picked: &Arc<[Name]>| -> Result<Vec<V3>> {
            let mut edit = Edit::new(state.clone());
            edit.frame = args.frame();
            edit.state.picked = picked.clone();
            let mut places = edit.places();
            let objects = args.objects(&edit.state)?;
            Ok(objects.iter().filter_map(|o| Some(places.frame(o)?.at)).collect())
        };
        let then = points(&step.before, &last.args, &last.picked)?;
        let now = points(&self.state, args, &self.state.picked)?;
        let middle = |all: &[V3]| -> Option<V3> {
            let sum = |i: usize| all.iter().map(|p| p[i]).sum::<f64>();
            (!all.is_empty()).then(|| std::array::from_fn(|i| sum(i) / all.len() as f64))
        };
        let is_about = |p: Option<V3>| p.is_some_and(|p| (0..3).all(|i| (p[i] - about[i]).abs() < 1e-6));
        Ok(match () {
            () if is_about(middle(&then)) => middle(&now),
            () if is_about(then.last().copied()) => now.last().copied(), // the active one was picked last
            () => None,
        })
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
            desk.note(why);
            return;
        }
        self.undo.pop_back();
        self.redo = going.redo;
        desk.used(std::mem::replace(&mut self.state, going.before));
    }

    /// Takes back scripts of an AI, only when nobody did anything since the first of them.
    fn take_back_calls(&mut self, desk: &Desk, calls: &[u64]) -> Result<Vec<Name>> {
        let ours = |s: &Step| s.who.call().is_some_and(|c| calls.contains(&c));
        let first = self.undo.iter().position(ours);
        let first = first.ok_or_else(|| anyhow!("That is taken back already, or too long ago"))?;
        let since: Vec<&str> = self
            .undo
            .range(first..)
            .filter(|s| !ours(s))
            .map(|s| &*s.name)
            .collect();
        ensure!(
            since.is_empty(),
            "Something else was done since, so it is not taken back: {}{}. Undo goes back step by step",
            since[..since.len().min(3)].join(", "),
            if since.len() > 3 { " and more" } else { "" }
        );
        ensure!(
            !desk.shared.held.load(Ordering::Acquire),
            "The person has something in hand. Try again in a moment"
        );
        let names = self.undo.range(first..).map(|s| s.name.clone()).collect();
        self.back(desk, self.undo.len() - first, true);
        Ok(names)
    }

    fn back(&mut self, desk: &Desk, steps: usize, undo: bool) {
        let mut last = None;
        let before = self.state.clone();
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
        let (old, new) = (&before.scene, &self.state.scene);
        let [mut objects, .., materials] = new.differs_beside(old);
        for material in &materials {
            objects.extend(new.objects_made_of(material).cloned());
        }
        let nodes = new.differs(old);
        if !nodes.is_empty() {
            let theirs = new.objects().iter();
            let theirs = theirs.filter(|(_, o)| o.node().is_some_and(|n| nodes.contains(n)));
            objects.extend(theirs.map(|(id, _)| id.clone()));
        }
        let state = Arc::make_mut(&mut self.state);
        (state.last, state.undone) = (None, objects.into_iter().collect());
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

    /// Picks what was picked when a step was done, from the newest back.
    fn pick_used(&mut self, desk: &Desk, back: bool) -> Result<()> {
        let version = self.state.version;
        let at = self.used.filter(|u| u.0 == version).map(|u| u.1);
        let of = |i: usize| Some(self.undo.iter().rev().nth(i)?.before.all_picked());
        let some = |p: &Picked| !(p.objects.is_empty() && p.nodes.is_empty() && p.parts.is_empty());
        let now = self.state.all_picked();
        let found = match (back, at) {
            (true, at) => (at.map_or(0, |at| at + 1)..self.undo.len()).find_map(|i| Some((i, of(i).filter(some)?))),
            (false, at) => (0..at.unwrap_or(0)).rev().find_map(|i| Some((i, of(i).filter(some)?))),
        };
        let Some((at, used)) = found else {
            bail!(
                "No {} step used something that was picked",
                if back { "earlier" } else { "later" }
            );
        };
        self.used = Some((version, at));
        let state = Arc::make_mut(&mut self.state);
        state.pick_again(&used);
        state.last = None;
        let count = |p: &Picked| {
            if used.objects.is_empty() {
                p.nodes.len()
            } else {
                p.objects.len()
            }
        };
        let gone = count(&used).saturating_sub(count(&state.all_picked()));
        if gone > 0 {
            desk.note(&format!("{gone} of what it used is gone by now"));
        }
        if now != state.all_picked() {
            self.later.clear();
            self.earlier.push_back(now);
            if self.earlier.len() > PICKS {
                self.earlier.pop_front();
            }
        }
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
    if let "add_step" | "add_object" = command.id
        && let Some(kind) = before.scene.kind_of(args.text("type"))
    {
        return format!("Add {}", kind.name).into();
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Else it could read the file as it was before, and the save would then change it under the opened scene.
    #[test]
    fn opening_waits_for_a_save_under_way() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.orrastra");
        std::fs::write(&file, Scene::default().write()).unwrap();
        let desk = Desk::open(|| {});
        desk.run("add_cube", []);
        let writes = lock(&WRITES);
        desk.run("save_scene", [("path", (&*file.to_string_lossy()).into())]);
        while desk.behind() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let opens = std::thread::spawn({
            let (desk, file) = (desk.clone(), file.clone());
            move || desk.open_now(&file)
        });
        std::thread::sleep(Duration::from_millis(300));
        assert!(!opens.is_finished(), "the save has not even begun to write");
        drop(writes);
        opens.join().unwrap().unwrap();
        assert_eq!(desk.now().scene.objects().len(), 1);
        desk.close();
    }
}
