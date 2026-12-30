// SPDX-License-Identifier: GPL-3.0-or-later
//! The scene's own thread: the one place where the scene changes.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::Engine;
use orrastra_scene::{Name, Scene, Value};
use orrastra_store::Store;

use crate::commands::{Args, Run, command};
use crate::{Edit, Jobs, Python, Reading, Urgency, lock, reading};

const HOLD: u64 = 2 << 30; // bytes of results in memory; the rest goes to the disk
const STEPS: usize = 1000; // to undo; each costs only what it changed

/// The scene and what goes with it, at one moment. It never changes: the next one replaces it.
#[derive(Clone, Default)]
pub struct State {
    pub scene: Scene,
    /// The nodes that are picked; the last is the one whose settings show.
    pub picked: Arc<[Name]>,
    pub file: Option<PathBuf>,
    /// Which opened scene it is. All its versions share the file, also after undo.
    pub(crate) opened: u64,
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
    /// Takes back this drag, if it is the last step.
    TakeBack(u64),
    /// Another scene, its file, and the version it was asked for in place of.
    Put(Scene, Option<PathBuf>, u64),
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

struct Saved {
    opened: u64,
    version: u64,
    path: PathBuf,
    turn: u64,
}

/// What a script asked for, in order, to do it again on a newer scene.
#[derive(Clone)]
pub(crate) struct Asked {
    /// What was picked when it began. A script means that, whatever the person picks meanwhile.
    pub picked: Arc<[Name]>,
    /// Each command, and the names it gave to new nodes.
    pub commands: Vec<(Name, Args, Vec<Name>)>,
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
}

/// Whether the panels are being read, and whether there is something newer to read after that.
#[derive(Default)]
struct Reads {
    now: bool,
    again: bool,
}

struct Shared {
    now: Mutex<Arc<State>>,
    reading: Mutex<Arc<Reading>>,
    reads: Mutex<Reads>,
    behind: AtomicU64, // what was asked for and is not done
    query: Mutex<Name>,
    notice: Mutex<Option<Notice>>,
    slowest: Mutex<(Duration, Name)>,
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
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let (to, from) = channel();
        let (used, drops) = channel::<Box<dyn Send>>();
        let first = State {
            scene: Scene::new(),
            version: 1,
            saved: 1,
            ..State::default()
        };
        let jobs = Jobs::new(cores - 1); // one stays free for the window and the scene
        let (wake, store) = (Arc::new(wake), Store::new(std::env::temp_dir(), HOLD));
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
                behind: AtomicU64::new(0),
                query: Mutex::new("".into()),
                notice: Mutex::default(),
                slowest: Mutex::default(),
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
    pub fn ask(&self, ask: Ask) {
        self.tell_scene(Message::Ask(ask));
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
        let (over, done) = channel();
        if self.to.send(Message::Over(over)).is_ok() {
            let _ = done.recv(); // a save that was just asked for is a job by now
        }
        self.python().end();
        self.jobs().end();
    }

    /// Asks the window for another picture, from any thread.
    pub fn wake(&self) {
        (self.shared.wake)();
    }

    /// `over` is the version that was open when this was asked for. What was changed since is not taken away.
    pub(crate) fn put(&self, scene: Scene, file: Option<PathBuf>, over: u64) {
        let _ = self.to.send(Message::Put(scene, file, over));
    }

    /// Opens a scene in a job. What is open now stays until the new one is there.
    pub(crate) fn open_file(&self, path: PathBuf, over: u64) {
        let (desk, from) = (self.clone(), path.clone());
        let name = format!("Opening {}", file_name(&path));
        self.jobs().start(
            "open",
            &name,
            Urgency::Hand,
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
                    desk.put(scene, Some(path), over);
                }
                Err(e) => desk.tell(&format!("{e:#}"), true),
            },
        );
    }

    /// Saves the scene of this state in a job.
    pub(crate) fn save_file(&self, state: &State, path: PathBuf) {
        let (desk, to, from) = (self.clone(), path.clone(), state.file.clone());
        let (scene, version, opened, name) = (state.scene.clone(), state.version, state.opened, file_name(&path));
        let turn = {
            let mut saves = lock(&self.shared.saves);
            saves.turns += 1;
            saves.turns
        };
        let all = self.clone();
        self.jobs().must(
            &format!("Saving {name}"),
            move |_| {
                static ONE: Mutex<()> = Mutex::new(());
                let _one = lock(&ONE);
                let newest = lock(&all.shared.saves).done.get(&to).copied();
                if newest.is_none_or(|n| n < turn) {
                    orrastra_scene::save(&scene, &to, from.as_deref())?;
                    lock(&all.shared.saves).done.insert(to, turn);
                }
                Ok(())
            },
            move |did| match did {
                Ok(()) => {
                    let _ = desk.to.send(Message::Saved(Saved {
                        opened,
                        version,
                        path,
                        turn,
                    }));
                    desk.tell(&format!("Saved {name}"), false);
                }
                Err(e) => desk.tell(&format!("{e:#}"), true),
            },
        );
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
        let query = lock(&self.shared.query).clone();
        let work = move |job: &Arc<crate::Job>| reading::read(&state, &old, &query, job);
        self.jobs()
            .start("reading", "Panels", Urgency::Panel, work, move |read| {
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

fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Does what a command says to a state: the same command on the same state always gives the same. Only for those that
/// change the scene or what is picked.
pub fn change(edit: &mut Edit, id: &str, args: &Args) -> Result<()> {
    let command = command(id).ok_or_else(|| anyhow!("There is no command {id}"))?;
    let args = command.fill(args)?;
    if let Some(why) = (command.refuses)(&edit.state)
        && args.0.get("nodes").is_none_or(|v| *v == Value::Null)
    {
        bail!(why);
    }
    match command.run {
        Run::Change(run) => run(edit, &args),
        _ => bail!("{} changes nothing in the scene", command.name),
    }
}

/// Does what a script asked for on another scene. A new node can get another name there, when the person added one
/// meanwhile, so the names of the first time are read as the new ones. What it read has to be the same, because nobody
/// knows what it made of the answers.
fn again(state: &State, asked: &Asked) -> Result<Edit> {
    let mut edit = Edit::new(state.clone());
    let there = |n: &&Name| state.scene.nodes().get(n).is_some();
    let start: Arc<[Name]> = asked.picked.iter().filter(there).cloned().collect();
    edit.state.picked = start.clone();
    let mut names = HashMap::new();
    let mut questions = asked.questions.iter().peekable();
    for (i, (id, args, first)) in asked.commands.iter().enumerate() {
        while let Some((_, id, args, before)) = questions.next_if(|q| q.0 <= i) {
            let answer = answer(&edit.state, id, &args.renamed(&names))?;
            ensure!(
                number(&answer) == *before,
                "The scene changed while the script ran, and it had read what changed. Run it again"
            );
        }
        change(&mut edit, id, &args.renamed(&names))?;
        let made = std::mem::take(&mut edit.made);
        ensure!(
            made.len() == first.len(),
            "{id} does something else on the scene as it is now"
        );
        names.extend(first.iter().cloned().zip(made));
    }
    if Arc::ptr_eq(&start, &edit.state.picked) {
        edit.state.picked = state.picked.clone(); // it picked nothing, so the person's choice stays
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
    drag: Option<u64>,
    before: Arc<State>,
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
    drag: Option<u64>, // the last one that began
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
        drag: None,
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
            Message::Put(_, file, over) if now.state.changed() && now.state.version != over => {
                let name = file.map_or("The other scene".into(), |f| file_name(&f));
                let why = anyhow!("{name} was not opened, because you changed this scene meanwhile. Open it again");
                ("open".into(), Err(why))
            }
            Message::Put(scene, file, _) => {
                let mut edit = Edit::new(State::clone(&now.state));
                *edit.scene() = scene;
                edit.pick(vec![]);
                edit.state.opened = now.files.len() as u64;
                now.take(desk, edit, "Open", None); // what was open comes back with undo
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
            if let Some(why) = (command.refuses)(&self.state) {
                bail!(why);
            }
            match command.id {
                "undo" => self.back(true),
                "redo" => self.back(false),
                _ => run(desk, &self.state, &command.fill(&ask.args)?)?,
            }
            return Ok(());
        }
        let goes_on = ask.drag.is_some() && self.undo.back().is_some_and(|s| s.drag == ask.drag);
        if ask.drag.is_some() && !goes_on && self.drag == ask.drag {
            return Ok(()); // something else changed the scene meanwhile: the drag ended there
        }
        let from = match self.undo.back() {
            Some(step) if goes_on => &step.before,
            _ => &self.state,
        };
        let mut edit = Edit::new(State::clone(from));
        change(&mut edit, &ask.id, &ask.args)?;
        if edit.changed {
            self.drag = ask.drag.or(self.drag);
        }
        if goes_on && let Some(step) = self.undo.pop_back() {
            desk.used(std::mem::replace(&mut self.state, step.before));
        }
        self.take(desk, edit, command.name.trim_end_matches("..."), ask.drag);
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

    fn take_back(&mut self, desk: &Desk, drag: u64) {
        if let Some(step) = self.undo.pop_back_if(|s| s.drag == Some(drag)) {
            desk.used(std::mem::replace(&mut self.state, step.before));
        }
        if self.undo.iter().any(|s| s.drag == Some(drag)) {
            let why = "What you had dragged so far stays, because something else changed the scene since. Undo goes back further";
            desk.tell(why, false);
        }
    }

    fn back(&mut self, undo: bool) {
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
        self.state = step.before;
    }
}
