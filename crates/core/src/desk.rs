// SPDX-License-Identifier: GPL-3.0-or-later
//! The scene's own thread: the one place where the scene changes.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::Engine;
use orrastra_scene::{Map, Name, Scene, Value, one_file};
use orrastra_store::Store;

use crate::commands::{Args, Command, Run, command, switched};
use crate::preferences::{Drawer, PreferenceChange, Preferences};
use crate::{Edit, Folders, Home, Job, Jobs, Python, Reading, Urgency, home, lock, reading};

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
    /// The last thing done, when it can be done over with other inputs.
    pub last: Option<Arc<Last>>,
    /// Names what Repeat Last would do.
    pub repeat: Option<Name>,
}

/// A command that was done, and with what.
pub struct Last {
    pub command: &'static Command,
    pub args: Args,
}

/// Who did something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Person,
    Script,
}

/// The steps done, oldest first, and those undone, the next one first.
#[derive(Clone, Default)]
pub struct History {
    pub done: Vec<(Name, Who)>,
    pub undone: Vec<(Name, Who)>,
    /// Steps before these were dropped.
    pub dropped: bool,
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
    /// Takes back this drag, if it is the last step.
    TakeBack(u64),
    /// Another scene, and the version it was asked for in place of.
    Put(Put, u64),
    /// A version is on disk.
    Saved(Saved),
    /// What a script made of this state. The answer: nothing when it was put in, or the state it has to be made from anew.
    Script {
        from: Arc<State>,
        made: Box<Edit>,
        asked: Asked,
        last: bool,
        answer: Sender<Result<Option<Arc<State>>, String>>,
    },
    /// Everything before this is done.
    Over(Sender<()>),
}

/// A scene to work on from now on.
pub(crate) struct Put {
    scene: Scene,
    file: Option<PathBuf>,
    beside: Option<PathBuf>,
    older: bool,
}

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
            beside: startup,
            older: false,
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

struct Saved {
    opened: u64,
    version: u64,
    path: PathBuf,
    turn: u64,
    /// What is known of its outside files now.
    files: Option<Value>,
}

/// What is picked: the objects, the active one, the nodes.
pub(crate) type Picked = (Arc<[Name]>, Option<Name>, Arc<[Name]>);

impl State {
    /// What is picked, as the file has it.
    fn write_picked(&self, to: &mut Map) {
        let list = |all: &[Name]| Value::List(all.iter().cloned().map(Value::Text).collect());
        to.set("picked", list(&self.picked));
        to.set("active", self.active.clone().map_or(Value::Null, Value::Text));
        to.set("nodes", list(&self.nodes));
        to.set("collections", list(&self.collections));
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
        edit.pick_what_is_left();
        *self = edit.state;
    }

    pub(crate) fn all_picked(&self) -> Picked {
        (self.picked.clone(), self.active.clone(), self.nodes.clone())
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
    /// Each command, with the ids it gives to what it makes.
    pub commands: Vec<(Name, Args)>,
    /// The place among the commands, and what the question's answer was, as a number made from it.
    pub questions: Vec<(usize, Name, Args, u64)>,
}

/// The way to the scene from any thread. Nothing here waits for long.
#[derive(Clone)]
pub struct Desk {
    to: Sender<Message>,
    shared: Arc<Shared>,
}

/// Saves are done one at a time, each in its turn.
#[derive(Default)]
struct Saves {
    turns: u64,
    done: HashMap<PathBuf, u64>,
    /// When each opened scene was made, in seconds since 1970.
    made: HashMap<u64, i64>,
}

/// Whether the panels are being read, and whether there is something newer to read after that.
#[derive(Default)]
struct Reads {
    now: bool,
    again: bool,
}

/// For the clipboard: a piece of a scene, and the names of what is in it for programs that only know text.
pub struct Copied {
    pub piece: String,
    pub names: String,
}

struct Shared {
    now: Mutex<Arc<State>>,
    reading: Mutex<Arc<Reading>>,
    reads: Mutex<Reads>,
    frame: AtomicU64,                  // the one the person is at, as bits
    behind: AtomicU64,                 // what was asked for and is not done
    messages: Mutex<VecDeque<Notice>>, // the newest last
    preferences: Mutex<Arc<Preferences>>,
    drawer: Mutex<Option<Drawer>>,         // where those are on disk
    changes: Mutex<Vec<PreferenceChange>>, // of those, on their way there
    folders: Option<Folders>,
    /// What windows keep in the file outside undo, and the opened scene it belongs to.
    kept: Mutex<(u64, Map)>,
    copied: Mutex<Option<Copied>>,
    broken: Mutex<Option<Broken>>,
    several: Mutex<BTreeMap<Name, Vec<Name>>>,
    history: Mutex<Arc<History>>,
    slowest: Mutex<(Duration, Name)>,
    store: Store,
    jobs: Jobs,
    engine: Engine,
    python: Python,
    saves: Mutex<Saves>,
    used: Mutex<Sender<Box<dyn Send>>>, // what is dropped by a thread of its own
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Desk {
    /// `wake` is called from other threads whenever there is something new to see.
    pub fn open(wake: impl Fn() + Send + Sync + 'static) -> Desk {
        Desk::open_in(None, wake)
    }

    /// The same with what belongs to the person. Without folders nothing of theirs is read or written.
    pub fn open_in(folders: Option<Folders>, wake: impl Fn() + Send + Sync + 'static) -> Desk {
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
                folders,
                kept: Mutex::default(),
                copied: Mutex::default(),
                broken: Mutex::default(),
                several: Mutex::default(),
                history: Mutex::default(),
                slowest: Mutex::default(),
                store,
                jobs,
                engine,
                python: Python::default(),
                saves: Mutex::default(),
                used: Mutex::new(used),
                wake,
            }),
        };
        let mine = desk.clone();
        std::thread::spawn(move || drops.into_iter().for_each(drop));
        std::thread::Builder::new()
            .name("scene".into())
            .spawn(move || run(&mine, &from))
            .expect("a thread can start");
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

    pub fn python(&self) -> &Python {
        &self.shared.python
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

    fn tell_scene(&self, what: Message) {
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
    /// is no change of the scene: nothing to undo, and no reason to save. Read it from the scene's `window` entry.
    pub fn keep(&self, opened: u64, name: &str, value: Value) {
        let mut kept = lock(&self.shared.kept);
        if kept.0 != opened {
            *kept = (opened, Map::default());
        }
        kept.1.set(name, value);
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

    /// Ends jobs and scripts. Waits until what is being saved is on disk, so not for the window's thread.
    pub fn close(&self) {
        let (over, done) = channel();
        if self.to.send(Message::Over(over)).is_ok() {
            let _ = done.recv(); // a save that was just asked for is a job by now
        }
        self.python().end();
        self.jobs().end();
        self.store().close();
    }

    /// Asks the window for another picture, from any thread.
    pub fn wake(&self) {
        (self.shared.wake)();
    }

    /// `over` is the version that was open when this was asked for. What was changed since is not taken away.
    pub(crate) fn put(&self, put: Put, over: u64) {
        let _ = self.to.send(Message::Put(put, over));
    }

    /// Opens a scene in a job. What is open now stays until the new one is there. An `older` version gets no file of its own.
    pub(crate) fn open_file(&self, path: PathBuf, older: bool, over: u64) {
        let (desk, from) = (self.clone(), path.clone());
        let name = file_name(&path);
        let work = move |job: &Arc<Job>| one_file::open_any(&from, |part| job.is_at(part));
        let after = move |did: Result<(Scene, PathBuf)>| match did {
            Ok((scene, from)) => {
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
                let objects = scene.objects().len();
                let (file, beside) = if older { (None, Some(from)) } else { (Some(from), None) };
                if let Some(file) = &file {
                    desk.remember(file, objects);
                }
                let put = Put {
                    scene,
                    file,
                    beside,
                    older,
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
        };
        self.jobs()
            .start("open", &format!("Opening {name}"), Urgency::Hand, work, after);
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

    fn remember(&self, file: &Path, objects: usize) {
        let file = file.to_owned();
        self.quietly(move |desk| desk.home().map_or(Ok(()), |home| home.remember(&file, objects)));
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

    /// Saves the scene of this state in a job. Of a copy only the file is made: the scene goes on with its own.
    pub(crate) fn save_file(&self, state: &State, path: PathBuf, copy: bool) {
        self.save_to(state, move || path, copy);
    }

    /// Saves under the next number that is free once it is this one's turn.
    pub(crate) fn save_next(&self, state: &State, path: PathBuf) {
        self.save_to(state, move || orrastra_scene::next_name(&path), false);
    }

    /// `to` is asked in the job, once it is this one's turn.
    pub(crate) fn save_to(&self, state: &State, to: impl FnOnce() -> PathBuf + Send + 'static, copy: bool) {
        let (desk, from) = (self.clone(), state.source().map(Path::to_owned));
        let (mut scene, version, opened) = (state.scene.clone(), state.version, state.opened);
        let kept = lock(&self.shared.kept).clone();
        let mut window = match scene.top("window") {
            Some(Value::Map(window)) => window.clone(),
            _ => Map::default(),
        };
        if kept.0 == opened {
            kept.1.iter().for_each(|(name, value)| window.set(name, value.clone()));
        }
        state.write_picked(&mut window);
        scene.set_top("window", Value::Map(window));
        let turn = {
            let mut saves = lock(&self.shared.saves);
            let now = home::seconds();
            let known = scene.top("info").and_then(Value::map).cloned().unwrap_or_default();
            let made = known.get("made").and_then(Value::number).map_or(now, |n| n as i64);
            let made = *saves.made.entry(opened).or_insert(made);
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
            saves.turns += 1;
            saves.turns
        };
        let all = self.clone();
        let older = self.preferences().number("save_versions") as usize;
        let objects = scene.objects().len();
        let work = move || {
            let to = to();
            let newest = lock(&all.shared.saves).done.get(&to).copied();
            let mut files = None;
            if newest.is_none_or(|n| n < turn) {
                let how = orrastra_scene::How {
                    from: from.as_deref(),
                    older,
                };
                files = orrastra_scene::save(&scene, &to, how)?;
                lock(&all.shared.saves).done.insert(to.clone(), turn);
            }
            Ok((to, files))
        };
        let name = state.name();
        self.alone(&format!("Saving {name}"), work, move |did| match did {
            Ok((path, files)) => {
                let name = file_name(&path);
                if copy {
                    desk.tell(&format!("Saved a copy, {name}"), false);
                    return;
                }
                desk.remember(&path, objects);
                let _ = desk.to.send(Message::Saved(Saved {
                    opened,
                    version,
                    path,
                    turn,
                    files,
                }));
                desk.tell(&format!("Saved {name}"), false);
            }
            Err(e) => desk.tell(&format!("{e:#}"), true),
        });
    }

    /// Writes scene files, one job after the other: two at the same file would get in each other's way.
    pub(crate) fn alone<T: 'static>(
        &self,
        name: &str,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) {
        static ONE: Mutex<()> = Mutex::new(());
        let work = move |_: &Arc<Job>| {
            let _one = lock(&ONE);
            work()
        };
        self.jobs().must(name, work, after);
    }

    /// Puts in what a script made. When the scene has changed since, everything it asked for is done again on the newer one.
    pub(crate) fn put_script(&self, mut from: Arc<State>, mut made: Edit, asked: Asked) -> Result<()> {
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

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Does what a command says to a state: the same command on the same state always gives the same. Only for those that
/// change the scene or what is picked. One that makes something needs an id for it ([`Command::ready`]).
pub fn change(edit: &mut Edit, id: &str, args: &Args) -> Result<()> {
    let command = command(id).ok_or_else(|| anyhow!("There is no command {id}"))?;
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
fn again(state: &State, asked: &Asked) -> Result<Edit> {
    let mut edit = Edit::new(state.clone());
    edit.state.pick_again(&asked.picked);
    let start = edit.state.all_picked();
    let mut questions = asked.questions.iter().peekable();
    for (i, (id, args)) in asked.commands.iter().enumerate() {
        while let Some((_, id, args, before)) = questions.next_if(|q| q.0 <= i) {
            ensure!(
                number(&answer(&edit.state, id, args)?) == *before,
                "The scene changed while the script ran, and it had read what changed. Run it again"
            );
        }
        change(&mut edit, id, args)?;
    }
    if start == edit.state.all_picked() {
        edit.state.pick_again(&state.all_picked()); // it picked nothing, so the person's choice stays
    }
    Ok(edit)
}

/// The answer to a script's question.
pub(crate) fn answer(state: &State, id: &str, args: &Args) -> Result<Value> {
    let command = command(id).ok_or_else(|| anyhow!("There is no command {id}"))?;
    match command.run {
        Run::Answer(answer) => answer(state, &command.fill(args)?),
        _ => bail!("{} is no question", command.name),
    }
}

/// Stands for an answer, which can be big, to see whether another one is the same.
pub(crate) fn number(answer: &Value) -> u64 {
    let mut hash = DefaultHasher::new();
    answer.write_short().hash(&mut hash);
    hash.finish()
}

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
}

fn run(desk: &Desk, from: &Receiver<Message>) {
    let state = desk.now();
    let mut now = Now {
        versions: state.version,
        files: vec![File {
            path: None,
            version: state.saved,
            turn: 0,
        }],
        state,
        undo: VecDeque::new(),
        redo: VecDeque::new(),
        dropped: false,
        drag: None,
        earlier: VecDeque::new(),
        later: vec![],
        repeat: None,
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
            desk.shared.behind.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let began = Instant::now();
        let last = now.state.clone();
        let mut tell = None;
        let asked = matches!(message, Message::Ask(_) | Message::TakeBack(_));
        let (id, did) = match message {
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
            Message::Put(put, over) if now.state.changed() && now.state.version != over => {
                let name = put.file.map_or("The other scene".into(), |f| file_name(&f));
                let why = anyhow!("{name} was not opened, because you changed this scene meanwhile. Open it again");
                ("open".into(), Err(why))
            }
            Message::Put(put, _) => {
                let Put {
                    scene,
                    file,
                    beside,
                    older,
                } = put;
                let mut edit = Edit::new(State::clone(&now.state));
                *edit.scene() = scene;
                edit.state.read_picked();
                (edit.state.beside, edit.state.older) = (beside, older);
                desk.found_several(BTreeMap::new());
                edit.state.opened = now.files.len() as u64;
                now.open(desk, edit);
                now.files.push(File {
                    path: file,
                    version: now.state.version,
                    turn: 0,
                });
                ("open".into(), Ok(()))
            }
            Message::Saved(s) => {
                let file = &mut now.files[s.opened as usize];
                if s.turn > file.turn {
                    *file = File {
                        path: Some(s.path),
                        version: s.version,
                        turn: s.turn,
                    };
                }
                if now.state.opened == s.opened
                    && let Some(Value::Map(files)) = s.files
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
                        now.take(desk, edit, "Script".into(), Who::Script, None);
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
        if !Arc::ptr_eq(&last, &now.state) {
            now.tell_history(desk);
            let old = std::mem::replace(&mut *lock(&desk.shared.now), now.state.clone());
            desk.used(old);
            if last.version != now.state.version {
                desk.read_again();
            }
            desk.wake();
        }
        if asked {
            desk.shared.behind.fetch_sub(1, Ordering::AcqRel);
        }
        // Only now, so that whoever hears it also sees it.
        if let Some((answer, said)) = tell {
            let _ = answer.send(said); // the script may be gone
        }
        desk.used(last);
    }
}

impl Now {
    fn ask(&mut self, desk: &Desk, ask: &Ask) -> Result<()> {
        let command = command(&ask.id).ok_or_else(|| anyhow!("There is no command {}", ask.id))?;
        if let Run::Outside(run) = command.run {
            let args = command.inputs(&self.state, &ask.args)?;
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
                _ => run(desk, &self.state, &args)?,
            }
            return Ok(());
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
            self.take(desk, edit, name, Who::Person, Some(Last { command, args }));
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
        self.take(desk, edit, name, Who::Person, Some(Last { command, args }));
        Ok(())
    }

    /// Makes this the newest state, and a step to undo when the scene changed.
    fn take(&mut self, desk: &Desk, mut edit: Edit, name: Name, who: Who, did: Option<Last>) {
        edit.state.last = None;
        if edit.changed {
            let did = did.map(Arc::new);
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
            let steps = desk.preferences().number("undo_steps") as usize;
            let most = desk.undo_use()[1] as usize;
            while self.undo.len() > steps || self.undo.len() > 1 && bytes(&self.undo) > most {
                desk.used(self.undo.pop_front().map(|s| s.before));
                if !std::mem::replace(&mut self.dropped, true) {
                    desk.tell("The oldest steps can no longer be undone, to save memory", false);
                }
            }
            desk.used(self.redo.drain(..).map(|s| s.before).collect::<Vec<_>>());
            self.versions += 1;
            edit.state.version = self.versions;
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

    /// Another scene was opened. Undo stops here: it never brings back the scene of another file.
    fn open(&mut self, desk: &Desk, edit: Edit) {
        self.take(desk, edit, "Open".into(), Who::Person, None);
        desk.used(self.undo.drain(..).map(|s| s.before).collect::<Vec<_>>());
        self.dropped = false;
        self.earlier.clear();
        self.later.clear();
        self.repeat = None;
        self.drag = None;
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
        let command = last.command;
        self.take(desk, edit, name, Who::Person, Some(Last { command, args }));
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
        let all = |s: &VecDeque<Step>| s.iter().map(|s| (s.name.clone(), s.who)).collect::<Vec<_>>();
        let mut undone = all(&self.redo);
        undone.reverse();
        *lock(&desk.shared.history) = Arc::new(History {
            done: all(&self.undo),
            undone,
            dropped: self.dropped,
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
