// SPDX-License-Identifier: GPL-3.0-or-later
//! Has simulations made beside the window (`worker.rs`): what somebody looks at by itself, once the scene rests, and the whole when a
//! person says so. One thread knows all of it. Also keeps the place of the frames with that of the scene.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_nodes::{BAKED, Run, RunFrames, Wish};
use orrastra_scene::{Map, Name, Node, Scene, Value, data};
use orrastra_store::{Shelf, Sum};

use crate::worker::{Request, Told, Worker};
use crate::{Desk, State, lock, memory};

/// The folder of frames, in the data of a scene or in its session.
pub(crate) const RUNS: &str = "runs";
/// The scene has to rest this long before anything is simulated by itself, or each step of a drag would begin a run.
const REST: Duration = Duration::from_millis(250);
/// How often it looks whether what goes on is still wanted.
const LOOK: Duration = Duration::from_millis(500);
/// How long a worker that was told to stop may take before it is ended. It loses nothing but the time since its last state.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long the frames of a scene without a file are waited for. They may never come, when the disk takes no session.
const SESSION: Duration = Duration::from_secs(5);
/// So many ends in a row without a new frame, and it is not started again.
const TRIES: usize = 3;

/// How it stands with the simulations of the open scene.
#[derive(Clone, Default)]
pub struct Simulating {
    /// What is being made now.
    pub now: Option<Going>,
    /// A person stopped it. Nothing is simulated by itself until they say so.
    pub stopped: bool,
    /// Simulations that come after it.
    pub waiting: usize,
}

#[derive(Clone)]
pub struct Going {
    /// What the person called it, if they did.
    pub title: Option<Name>,
    pub run: Run,
    /// The newest frame it made. None while it finds where to go on.
    pub frame: Option<i64>,
    /// It is made to be baked.
    pub bakes: bool,
    pub since: Instant,
    /// The number of the process.
    pub process: u32,
}

pub(crate) struct Simulations {
    to: Sender<Message>,
    shown: Mutex<Simulating>,
    /// The opened scene whose frames are at hand, and where they lie.
    place: Mutex<Option<(u64, Shelf)>>,
    /// One look is under way.
    asked: Arc<AtomicBool>,
}

enum Message {
    /// Something changed: the scene, its place, or what is wished for.
    Look,
    /// A person or a script wants these simulations, or all.
    Simulate {
        scene: Box<Scene>,
        nodes: Option<Vec<Name>>,
        bake: bool,
    },
    Stop,
    /// The scenes that undo and the like can bring back.
    Delete(Vec<Arc<State>>),
    Told(u64, Option<Told>),
    /// The frames are where the scene is now.
    Moved(u64, PathBuf),
    Deleted,
    /// Answers once nothing is left to do.
    Rest(Sender<()>),
    End(Sender<()>),
}

/// One simulation that is to be made.
struct Wanted {
    wish: Wish,
    since: Instant,
    /// A person asked for it, so it doesn't wait and isn't given up when the scene changes.
    asked: bool,
    bake: bool,
}

struct At {
    wanted: Wanted,
    worker: Worker,
    number: u64,
    told_to_stop: Option<Instant>,
    /// It stops only because its frames move, and goes on there when somebody asked for it.
    moves: bool,
}

struct Manager {
    desk: Desk,
    to: Sender<Message>,
    wanted: BTreeMap<Name, Wanted>,
    at: Option<At>,
    /// The ends in a row without a frame, and of which run.
    ends: Option<(Run, usize)>,
    number: u64,
    /// The scene, and where its frames lie.
    opened: Option<u64>,
    folder: Option<PathBuf>,
    /// For a scene without file and session. Goes at the end.
    passing: Option<PathBuf>,
    /// The frames are being moved or deleted.
    busy: bool,
    delete: Option<Vec<Arc<State>>>,
    rest: Vec<Sender<()>>,
}

impl Desk {
    /// How it stands with simulations. Takes no time.
    pub fn simulating(&self) -> Simulating {
        lock(&self.shared.simulations.shown).clone()
    }

    /// Whether the frames of the scene that is open can be looked up. Right after it was opened they can't yet: until then a frame
    /// that is not found says nothing.
    pub(crate) fn has_frames(&self) -> bool {
        let place = lock(&self.shared.simulations.place);
        place.as_ref().is_some_and(|(of, _)| *of == self.now().opened)
    }

    /// Waits for that, or until `goes_on` says no.
    pub(crate) fn wait_for_frames(&self, goes_on: impl Fn() -> bool) {
        let began = Instant::now();
        while !self.has_frames() && goes_on() && (self.now().place().is_some() || began.elapsed() < SESSION) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Which frames of a run are there.
    pub fn frames_of(&self, run: &Run) -> RunFrames {
        let runs = self.engine().runs();
        runs.frames(self.store(), run, runs.known_plain(run).as_ref())
    }

    /// The first and last frame that the end of a baked simulation shows. None when its bake is not here.
    pub fn frames_of_bake(&self, end: &Node) -> Option<[i64; 2]> {
        let id = end.all().get(BAKED).and_then(Value::text).and_then(Sum::read)?;
        let bake = self.engine().runs().bake(self.store(), &id)?;
        Some([bake.first, bake.last()])
    }

    /// Notes that these simulations, or all, stay as they are. Gives what `keep_bakes` is to write into the scene. All frames have to
    /// be there.
    pub(crate) fn bake(&self, scene: &Scene, nodes: Option<&[Name]>) -> Result<Value> {
        let mut all = Map::default();
        for one in self.engine().simulations(scene, nodes) {
            let wish = one.map_err(|(end, why)| anyhow!("{}: {why}", scene.title(&end)))?;
            if let Some((_, why)) = self.engine().runs().failure(&wish.run) {
                bail!("{}: {why}", scene.title(&wish.part));
            }
            self.bake_run(&wish.run)?.for_each(|(end, id)| all.set(&end, id));
        }
        ensure!(!all.is_empty(), "There is nothing to bake");
        Ok(Value::Map(all))
    }

    fn bake_run(&self, run: &Run) -> Result<impl Iterator<Item = (Name, Value)>> {
        let runs = self.engine().runs();
        let all = runs.bake_all(self.store(), run, runs.known_plain(run).as_ref())?;
        Ok(all.into_iter().map(|(end, id)| (end, Value::from(&*id.to_string()))))
    }

    /// Puts the frames of the opened scene beside this file too. In a moment where the drive lets both have the same files; to
    /// another drive they are copied.
    pub(crate) fn hand_frames(&self, opened: u64, file: &Path) {
        let place = lock(&self.shared.simulations.place).clone();
        let Some((_, shelf)) = place.filter(|(of, _)| *of == opened) else {
            return;
        };
        let to = runs_of(file);
        if to != shelf.folder()
            && let Err(e) = shelf.hand_to(&to, || Ok(()))
        {
            self.tell(
                &format!(
                    "{} is saved, but its simulated frames could not be put beside it: {e:#}",
                    crate::desk::file_name(file)
                ),
                true,
            );
        }
    }
}

/// Where the frames of a scene file lie.
fn runs_of(file: &Path) -> PathBuf {
    data::folder(file).join(RUNS)
}

/// Puts the frames of one scene file beside another too.
pub(crate) fn copy_frames(from: &Path, to: &Path) -> Result<()> {
    Shelf::new(&runs_of(from)).hand_to(&runs_of(to), || Ok(()))
}

fn look(to: &Sender<Message>, asked: &AtomicBool) {
    if !asked.swap(true, Ordering::AcqRel) {
        let _ = to.send(Message::Look);
    }
}

impl Simulations {
    pub fn new() -> (Simulations, impl FnOnce(Desk)) {
        let (to, from) = channel();
        let asked = Arc::<AtomicBool>::default();
        let all = Simulations {
            to: to.clone(),
            shown: Mutex::default(),
            place: Mutex::default(),
            asked: asked.clone(),
        };
        let begin = move |desk: Desk| {
            // without the desk: it holds the engine, which would hold this
            let wished = to.clone();
            desk.engine().runs().when_wished(move || look(&wished, &asked));
            let manager = Manager {
                desk,
                to,
                wanted: BTreeMap::new(),
                at: None,
                ends: None,
                number: 0,
                opened: None,
                folder: None,
                passing: None,
                busy: false,
                delete: None,
                rest: vec![],
            };
            std::thread::Builder::new()
                .name("simulations".into())
                .spawn(move || manager.run(&from))
                .expect("a thread can start");
        };
        (all, begin)
    }

    /// Has it see what changed. Many before it comes round are one.
    pub fn look(&self) {
        look(&self.to, &self.asked);
    }

    pub fn simulate(&self, scene: Scene, nodes: Option<Vec<Name>>, bake: bool) {
        let scene = Box::new(scene);
        let _ = self.to.send(Message::Simulate { scene, nodes, bake });
    }

    pub fn stop(&self) {
        let _ = self.to.send(Message::Stop);
    }

    /// Deletes all frames that no bake of the scene holds, nor one of these others.
    pub fn delete(&self, others: Vec<Arc<State>>) {
        let _ = self.to.send(Message::Delete(others));
    }

    /// Waits until nothing is simulated any more. False when `goes_on` says so first.
    pub fn wait(&self, goes_on: impl Fn() -> bool) -> bool {
        let (done, told) = channel();
        let _ = self.to.send(Message::Rest(done));
        loop {
            match told.recv_timeout(Duration::from_millis(20)) {
                Err(RecvTimeoutError::Timeout) if goes_on() => {}
                Err(RecvTimeoutError::Timeout) => return false,
                _ => return true,
            }
        }
    }

    /// Ends the worker once it saved what it has.
    pub fn end(&self) {
        let (done, told) = channel();
        let _ = self.to.send(Message::End(done));
        let _ = told.recv_timeout(PATIENCE + Duration::from_secs(5));
    }
}

impl Manager {
    fn run(mut self, from: &Receiver<Message>) {
        loop {
            let long = match &self.at {
                _ if self.folder.is_none() => Duration::from_millis(50), // the journal is about to begin
                Some(_) => LOOK,
                None if !self.wanted.is_empty() || self.delete.is_some() => Duration::from_millis(20),
                None => Duration::from_secs(3600),
            };
            let first = match from.recv_timeout(long) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let all: Vec<_> = first.into_iter().chain(from.try_iter()).collect();
            // Before it looks: what changes from here on is told anew, and nobody is left waiting for a scene it did not see.
            self.desk.shared.simulations.asked.store(false, Ordering::Release);
            self.follow(); // first, for what came is about the scene that is open now
            let mut news = false;
            for message in all {
                match message {
                    Message::End(done) => {
                        self.end(from);
                        drop(self); // the desk is free once this is answered, so the next one finds nothing taken
                        let _ = done.send(());
                        return;
                    }
                    message => news |= self.take(message),
                }
            }
            if news {
                self.show_frames();
            }
            self.go_on();
            self.show();
            let idle = self.at.is_none() && self.wanted.is_empty() && !self.busy && self.delete.is_none();
            if idle && self.folder.is_some() {
                self.rest.drain(..).for_each(|done| done.send(()).unwrap_or(()));
            }
        }
    }

    /// Says whether there are new frames.
    fn take(&mut self, message: Message) -> bool {
        let runs = self.desk.engine().runs().clone();
        match message {
            Message::Look => {
                for wish in runs.wishes() {
                    self.wish(wish);
                }
            }
            Message::Simulate { scene, nodes, bake } => {
                self.stopped(false);
                runs.forget_failures();
                let all = self.desk.engine().simulations(&scene, nodes.as_deref());
                if all.is_empty() {
                    self.desk.tell(
                        "There is nothing to simulate: no simulation here, or all are baked",
                        true,
                    );
                }
                for one in all {
                    match one {
                        Err((end, why)) => self.desk.tell(&format!("{}: {why}", scene.title(&end)), true),
                        // said now, and not after all of it was made
                        Ok(wish) if bake && wish.run.parts.iter().any(|end| end.contains('/')) => {
                            self.desk.tell(crate::commands::simulations::IN_ASSET, true);
                        }
                        Ok(wish) => {
                            let known = self.wanted.get(wish.run.id());
                            let wanted = Wanted {
                                since: Instant::now(),
                                asked: true,
                                bake: bake || known.is_some_and(|known| known.bake),
                                wish,
                            };
                            self.wanted.insert(wanted.wish.run.id().clone(), wanted);
                        }
                    }
                }
                self.desk.engine().try_again();
            }
            Message::Stop => {
                self.stopped(true);
                self.wanted.clear();
                self.stop(false);
            }
            Message::Delete(others) => {
                self.stopped(true);
                self.wanted.clear();
                self.stop(false);
                self.delete = Some(others);
            }
            Message::Told(number, told) => {
                let Some(at) = self.at.as_mut().filter(|at| at.number == number) else {
                    return false;
                };
                match told {
                    Some(Told::Frame(run, frame)) => {
                        if run == *at.wanted.wish.run.id()
                            && let Some(now) = &mut lock(&self.desk.shared.simulations.shown).now
                        {
                            now.frame = Some(frame);
                        }
                        self.ends = None;
                        return true;
                    }
                    Some(Told::Waits) => self.show_frames(),
                    Some(Told::Failed(why)) => {
                        let at = self.at.take().expect("just seen");
                        self.fail(&at.wanted.wish, &why);
                    }
                    Some(Told::Done) => {
                        self.show_frames();
                        if let Some(wanted) = self.over() {
                            self.done(wanted);
                        }
                    }
                    None => {
                        if let Some(wanted) = self.over() {
                            self.ended(wanted);
                        }
                    }
                }
                return true;
            }
            Message::Moved(opened, folder) => {
                self.busy = false;
                if self.opened == Some(opened) {
                    self.use_folder(opened, folder);
                }
            }
            Message::Deleted => {
                self.busy = false;
                self.desk.engine().try_again();
            }
            Message::Rest(done) => self.rest.push(done),
            Message::End(_) => {}
        }
        false
    }

    fn stopped(&self, stopped: bool) {
        lock(&self.desk.shared.simulations.shown).stopped = stopped;
    }

    /// Somebody looks at a frame that is not there.
    fn wish(&mut self, wish: Wish) {
        if lock(&self.desk.shared.simulations.shown).stopped {
            return;
        }
        if let Some(at) = &self.at {
            let now = &at.wanted.wish;
            if now.run.id() == wish.run.id() && now.run.same_way(&wish.run) {
                if at.told_to_stop.is_none() && wish.frame <= now.run.last() {
                    return;
                }
            } else if now.run.id() == wish.run.id() && !at.wanted.asked {
                self.stop(false);
            }
        }
        let known = self.wanted.get(wish.run.id());
        if known.is_some_and(|known| known.asked) {
            return;
        }
        let since = known
            .filter(|known| known.wish.run.same_way(&wish.run))
            .map(|known| known.since);
        let wanted = Wanted {
            since: since.unwrap_or_else(Instant::now),
            asked: false,
            bake: false,
            wish,
        };
        self.wanted.insert(wanted.wish.run.id().clone(), wanted);
    }

    fn stop(&mut self, moves: bool) {
        let Some(at) = &mut self.at else { return };
        if at.told_to_stop.is_some() {
            at.moves &= moves;
            return;
        }
        (at.told_to_stop, at.moves) = (Some(Instant::now()), moves);
        at.worker.stop();
    }

    /// The worker is gone. Gives what it was to make, unless it was told to stop.
    fn over(&mut self) -> Option<Wanted> {
        let at = self.at.take()?;
        if at.told_to_stop.is_none() {
            return Some(at.wanted);
        }
        if at.moves && at.wanted.asked {
            self.again(at.wanted);
            self.follow(); // before anything begins, for its place is still the old one
        }
        None
    }

    /// Something is still to be made, unless a person asked for it anew since.
    fn again(&mut self, wanted: Wanted) {
        match self.wanted.get_mut(wanted.wish.run.id()) {
            Some(known) if known.asked || !wanted.asked => known.bake |= wanted.bake,
            _ => drop(self.wanted.insert(wanted.wish.run.id().clone(), wanted)),
        }
    }

    /// The process is gone without a word. Its frames and its last state are on the disk, so another goes on from there.
    fn ended(&mut self, wanted: Wanted) {
        let run = wanted.wish.run.clone();
        let before = self
            .ends
            .take()
            .filter(|(of, _)| of.id() == run.id() && of.same_way(&run));
        let times = before.map_or(1, |(_, times)| times + 1);
        if times >= TRIES {
            self.fail(&wanted.wish, "Its process ended without a word, three times in a row");
            return;
        }
        self.ends = Some((run, times));
        self.again(wanted);
    }

    fn fail(&mut self, wish: &Wish, why: &str) {
        self.ends = None;
        self.show_frames();
        let there = self.desk.frames_of(&wish.run).there;
        let next = there
            .first()
            .filter(|[from, _]| *from == wish.run.first)
            .map_or(wish.run.first, |[_, to]| to + 1);
        self.desk
            .engine()
            .runs()
            .fail(&wish.run, next.min(wish.run.last()), why);
        self.desk.engine().try_again();
        self.desk.tell(&format!("The simulation can't go on. {why}"), true);
    }

    /// All frames of it are there.
    fn done(&mut self, wanted: Wanted) {
        if !wanted.bake {
            return;
        }
        match self.desk.bake_run(&wanted.wish.run) {
            Ok(all) => self.desk.run("keep_bakes", [("bakes", Value::Map(all.collect()))]),
            Err(e) => self.desk.tell(&format!("It could not be baked: {e:#}"), true),
        }
    }

    /// Takes in what the worker put on the disk, and has everybody who waits for it look again.
    fn show_frames(&self) {
        if let Some(shelf) = self.desk.store().shelf() {
            let _ = shelf.look(); // what can't be read now is simulated anew
        }
        self.desk.engine().runs().news();
        self.desk.engine().try_again();
    }

    /// Goes where the scene went.
    fn follow(&mut self) {
        let state = self.desk.now();
        let other = self.opened != Some(state.opened);
        if other {
            self.stop(false);
            self.wanted.clear();
            self.stopped(false);
            self.desk.engine().runs().forget_failures();
            (self.opened, self.folder, self.ends) = (Some(state.opened), None, None);
        }
        let folder = match state.place() {
            Some(file) => Some(runs_of(file)),
            None if self.desk.journal().is_none() => {
                let new = || {
                    clear_left(&std::env::temp_dir(), Duration::from_secs(60));
                    memory::passing_folder()
                };
                Some(self.passing.get_or_insert_with(new).clone())
            }
            None => self
                .desk
                .journal()
                .and_then(|j| j.folder_of(state.opened))
                .map(|session| session.join(RUNS)),
        };
        self.desk.used(state);
        let Some(folder) = folder.filter(|folder| self.folder.as_ref() != Some(folder)) else {
            return;
        };
        if self.at.is_some() {
            self.stop(true);
            return;
        }
        if self.busy {
            return;
        }
        let opened = self.opened.expect("just set");
        let shelf = self.desk.store().shelf().filter(|_| self.folder.is_some());
        let Some(shelf) = shelf else {
            return self.use_folder(opened, folder);
        };
        // The save took along what was there; this is what came since.
        self.busy = true;
        let to = self.to.clone();
        let from_session = self
            .desk
            .session()
            .is_some_and(|session| shelf.folder().starts_with(session));
        let (desk, there) = (self.desk.clone(), folder.clone());
        self.desk.jobs().must(
            "Moving simulated frames",
            move |_| {
                shelf.hand_to(&there, || Ok(()))?;
                if from_session {
                    let _ = std::fs::remove_dir_all(shelf.folder()); // the scene has a file now
                }
                Ok(())
            },
            move |did| {
                if let Err(e) = did {
                    desk.tell(
                        &format!("Simulated frames could not be put beside the scene: {e:#}"),
                        true,
                    );
                }
                let _ = to.send(Message::Moved(opened, folder));
            },
        );
    }

    fn use_folder(&mut self, opened: u64, folder: PathBuf) {
        let shelf = Shelf::new(&folder);
        if let Err(e) = shelf.look() {
            self.desk.tell(&format!("Simulated frames can't be read: {e:#}"), true);
        }
        self.desk.store().use_shelf(Some(shelf.clone()));
        self.folder = Some(folder);
        self.desk.engine().runs().news();
        self.desk.engine().try_again();
        // last: whoever waits for the frames then finds no older answer
        *lock(&self.desk.shared.simulations.place) = Some((opened, shelf));
    }

    /// Whether nobody needs what goes on now: the scene is another way, or the simulation is gone from it.
    fn is_over(&self, now: &Wanted) -> bool {
        if now.asked {
            return false;
        }
        let run = &now.wish.run;
        let seen = ["view", "picked", "cards"]
            .into_iter()
            .flat_map(|who| self.desk.engine().runs_of(who));
        let seen: Vec<Run> = seen.filter(|other| other.id() == run.id()).collect();
        if !seen.is_empty() {
            return !seen.iter().any(|other| other.same_way(run));
        }
        let own = run.id().split('/').next().unwrap_or_default();
        self.desk
            .now()
            .scene
            .nodes()
            .get(own)
            .is_none_or(|node| node.all().get(BAKED).is_some())
    }

    fn go_on(&mut self) {
        if let Some(at) = &self.at {
            match at.told_to_stop {
                Some(since) if since.elapsed() > PATIENCE => drop(self.over()), // which ends it
                Some(_) => return,
                None if self.is_over(&at.wanted) => return self.stop(false),
                None => return,
            }
        }
        if self.busy || self.folder.is_none() {
            return;
        }
        if let Some(others) = self.delete.take() {
            self.busy = true;
            let (desk, to) = (self.desk.clone(), self.to.clone());
            let work = {
                let desk = desk.clone();
                move |_: &_| {
                    let named = named_in(&desk, &others)?;
                    desk.engine().runs().delete(desk.store(), |bake| named.contains(bake))
                }
            };
            self.desk.jobs().must("Deleting simulated frames", work, move |did| {
                match did {
                    Ok(()) => desk.tell("The simulated frames are deleted. Baked ones stay", false),
                    Err(e) => desk.tell(&format!("The simulated frames could not be deleted: {e:#}"), true),
                }
                let _ = to.send(Message::Deleted);
            });
            return;
        }
        let ready = |w: &Wanted| w.asked || w.since.elapsed() >= REST;
        let next = self
            .wanted
            .iter()
            .filter(|(_, w)| ready(w))
            .min_by_key(|(_, w)| (!w.asked, w.since));
        let Some(next) = next.map(|(id, _)| id.clone()) else {
            return;
        };
        let wanted = self.wanted.remove(&next).expect("just seen");
        let (run, there) = (&wanted.wish.run, self.desk.frames_of(&wanted.wish.run).there);
        if there == [[run.first, run.last()]] {
            self.desk.engine().try_again();
            return self.done(wanted);
        }
        if !wanted.asked && self.is_over(&wanted) {
            return;
        }
        match self.start(&wanted.wish) {
            Ok((worker, number)) => {
                let state = self.desk.now();
                let node = state.scene.nodes().get(wanted.wish.run.id());
                let title = node
                    .and_then(|n| n.all().text("label"))
                    .filter(|label| !label.is_empty())
                    .cloned();
                lock(&self.desk.shared.simulations.shown).now = Some(Going {
                    title,
                    run: wanted.wish.run.clone(),
                    frame: None,
                    bakes: wanted.bake,
                    since: Instant::now(),
                    process: worker.process(),
                });
                self.at = Some(At {
                    wanted,
                    worker,
                    number,
                    told_to_stop: None,
                    moves: false,
                });
            }
            Err(e) => self.fail(&wanted.wish, &format!("{e:#}")),
        }
    }

    fn start(&mut self, wish: &Wish) -> Result<(Worker, u64)> {
        let desk = &self.desk;
        let program = std::env::current_exe().context("Orrastra can't find itself")?;
        let [most, disk] = memory::limits(&desk.preferences());
        // A quarter of all there may be, and less when others have it.
        let tries = [most / 4, most / 8, most / 16];
        let share = tries
            .iter()
            .find_map(|bytes| desk.store().budget().take(*bytes).ok().map(|share| (*bytes, share)));
        let (memory, share) = share.map_or((tries[2], None), |(bytes, share)| (bytes, Some(share)));
        let shelf = desk.store().shelf().context("There is no place for its frames")?;
        let request = Request {
            scene: wish.scene.clone(),
            fps: wish.fps,
            end: wish.part.clone(),
            until: wish.run.last(),
            runs: shelf.folder().into(),
            damaged: shelf.damaged(),
            results: desk.folders().map(memory::results),
            disk,
            memory: memory.max(256 << 20),
            threads: std::thread::available_parallelism().map_or(4, |n| n.get()).max(2) - 1,
            servers: desk
                .preferences()
                .text("servers")
                .split(',')
                .map(|s| s.trim().into())
                .collect(),
        };
        self.number += 1;
        let (number, to) = (self.number, self.to.clone());
        let worker = Worker::start(&program, &request, share, move |told| {
            drop(to.send(Message::Told(number, told)))
        })?;
        Ok((worker, number))
    }

    fn show(&self) {
        {
            let mut shown = lock(&self.desk.shared.simulations.shown);
            if self.at.is_none() {
                shown.now = None;
            }
            shown.waiting = self.wanted.len();
        }
        self.desk.wake();
    }

    /// Orrastra ends.
    fn end(&mut self, from: &Receiver<Message>) {
        self.stop(false);
        let until = Instant::now() + PATIENCE;
        while let Some(at) = &self.at {
            let left = until.saturating_duration_since(Instant::now());
            match from.recv_timeout(left) {
                Ok(Message::Told(number, told))
                    if number == at.number && !matches!(told, Some(Told::Frame(..) | Told::Waits)) =>
                {
                    self.at = None;
                }
                Ok(_) => {}
                Err(_) => self.at = None,
            }
        }
        if let Some(folder) = self.passing.take() {
            self.desk.store().use_shelf(None);
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// Deletes the folders of scenes without a file whose Orrastra was ended by force. Nobody holds those any more.
fn clear_left(temp: &Path, young: Duration) {
    let left = |entry: std::fs::DirEntry| {
        let name = entry.file_name();
        let number = name.to_str()?.strip_prefix("orrastra-")?;
        let is_ours = number.len() == 16 && number.bytes().all(|b| b.is_ascii_hexdigit());
        let about = entry.metadata().ok().filter(|about| is_ours && about.is_dir())?;
        // a new one may not be held yet
        let is_old = about.modified().ok()?.elapsed().ok()? >= young;
        (is_old && Shelf::is_left(&entry.path(), young)).then(|| entry.path())
    };
    for folder in std::fs::read_dir(temp).into_iter().flatten().flatten().filter_map(left) {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// The bakes that the scene has, or its file, or an older version of that, or one of these others.
fn named_in(desk: &Desk, others: &[Arc<State>]) -> Result<BTreeSet<Sum>> {
    let state = desk.now();
    let mut all = state.place().map_or(Ok(vec![]), data::texts)?;
    all.push(state.scene.write());
    let sums = |text: &String| {
        let words = text.split('"').filter(|w| w.len() == 64);
        words.filter_map(Sum::read).collect::<Vec<_>>()
    };
    let mut all: BTreeSet<Sum> = all.iter().flat_map(sums).collect();
    for state in others {
        let baked = |(_, node): (&Name, &Arc<Node>)| Sum::read(node.all().get(BAKED)?.text()?);
        all.extend(state.scene.nodes().iter().filter_map(baked));
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Such a folder stays when Orrastra is ended by force, and nothing else looks after it.
    #[test]
    fn only_folders_that_nobody_holds_are_cleared() {
        let temp = tempfile::tempdir().unwrap();
        let folder = |name: &str| {
            let folder = temp.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            let shelf = Shelf::new(&folder);
            shelf.look().unwrap();
            (folder, shelf)
        };
        let [left, open, other] = [
            "orrastra-0123456789abcdef",
            "orrastra-0123456789abcde0",
            "orrastra-mine",
        ]
        .map(folder);
        drop((left.1, other.1));
        clear_left(temp.path(), Duration::from_secs(60));
        assert!(left.0.exists(), "it is too new");
        clear_left(temp.path(), Duration::ZERO);
        assert_eq!([left.0, open.0, other.0].map(|f| f.exists()), [false, true, true]);
        drop(open.1);
    }
}
