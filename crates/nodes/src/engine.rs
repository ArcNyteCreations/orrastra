// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use orrastra_geometry::{Bench, Domain};
use orrastra_jobs::{Job, JobName, Jobs, Urgency};
use orrastra_scene::{Frames, Kind, Name, NodeKind, Scene, Value};
use orrastra_store::{Lost, NoRoom, Store, Sum, TooMuch};

use crate::call::muted;
use crate::kept::{self, LONG, blocks, geometries};
use crate::left_out::{self, Came, Left};
use crate::plan::{Codes, How, Plan, Spec, Within};
use crate::runs::Runs;
use crate::{Attribute, Call, Data, Facts, Key, NodeCode, Run, Sort, Time, Upstream};

/// While someone drags, what an older version asked for may go on for so long after it began, or a node that takes longer than
/// the hand from one place to the next would never show anything.
const GRACE: Duration = Duration::from_millis(300);
/// Quick nodes one thread does before it lets others have it.
const BATCH: usize = 64;
/// Results that are kept though nobody wants them now, for undo and for going back and forth.
const SPARE: usize = 20_000;
/// And so many old shapes with tiles in them. Each step of a stroke makes one, and who sculpts keeps the last ones for undo
/// (`orrastra_sculpt::keep`).
const TILED: usize = 32;
/// About what a small geometry takes in memory beside its blocks: names, columns, where its blocks are. Counted, for a zone
/// can make 100,000 of them.
const BESIDE: u64 = 2 << 10;
/// What each thread holds besides blocks when a node goes row by row: a few columns of one block.
const PIECE: u64 = 2 << 20;
/// How often something is worked out anew because a result before it was lost on the disk.
const TRIES: u32 = 3;

/// Something to be worked out.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Want {
    pub node: Name,
    /// Only what is told about its results, not the results.
    pub facts: bool,
}

/// Why there is no result, or none yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// It could not be worked out, for this reason.
    Failed(Name),
    /// Orrastra can't work out nodes of this type yet.
    NotYet(Name),
    /// Something it needs is not there: this node has the reason.
    Waits(Name),
    /// It is a frame of a simulation that is not made yet: which one, in words.
    NotMade(Name),
}

/// How it stands with something that is wanted.
#[derive(Clone, Default)]
pub struct Outcome {
    /// What came out of each output, last time it could be worked out.
    pub data: Option<Arc<[Data]>>,
    /// The scene is further by now, and this shows how it was.
    pub old: bool,
    /// At these frames of the same scene it is the same one.
    pub frames: Frames,
    pub wrong: Option<Wrong>,
    /// The steps that are left out of `data` because they can't be done, the first one first. `Results::wrong` says why.
    pub without: Arc<[Name]>,
    /// How long the node took when it was last worked out, with the nodes inside an asset. None when its result was kept on the
    /// disk.
    pub took: Option<Duration>,
}

/// How it stands with everything that somebody wants. It never changes: the next one replaces it.
#[derive(Clone, Default)]
pub struct Results {
    /// Counts up, so another number means there is news.
    pub number: u64,
    /// The version of the scene they are for.
    pub version: u64,
    pub scene: Scene,
    pub time: Time,
    /// Nothing more will come for this version.
    pub done: bool,
    /// All that is shown has every change up to this version of the scene, though it may still be older than `version`.
    pub has: u64,
    /// The same number means that `all` and `wrong` are the same, though they may be for another frame.
    pub changes: u64,
    pub all: Arc<HashMap<Want, Outcome>>,
    /// The nodes that have no result or were left out, among those that something wanted hangs on.
    pub wrong: Arc<HashMap<Name, Wrong>>,
    /// How many nodes had to be worked out for this version.
    pub worked: usize,
}

/// Works out nodes on the workers of [`Jobs`], and keeps what came of them. Whoever wants something has a name, and what it
/// wants next replaces what it wanted before. A copy is the same engine.
#[derive(Clone)]
pub struct Engine(pub(crate) Arc<Shared>);

pub(crate) struct Shared {
    pub jobs: Jobs,
    pub store: Store,
    pub runs: Runs,
    codes: Codes,
    news: Box<dyn Fn() + Send + Sync>,
    number: AtomicU64,
    asked: Mutex<HashMap<Name, Asked>>, // held for a moment only, so the window can ask
    state: Mutex<State>,
    /// To the thread that has results kept: something changed, and whether to do it at once.
    changed: Sender<bool>,
}

/// What someone asked for and nobody has looked at yet.
#[derive(Default)]
struct Asked {
    next: Option<Next>,
    /// Whether files that are read may have changed.
    look: bool,
    planning: bool,
}

pub(crate) struct State {
    store: Store,
    whos: HashMap<Name, Who>,
    tasks: HashMap<Key, Task>,
    pub made: HashMap<Key, Made>,
    /// Quick ones that can be done now, by urgency.
    quick: [VecDeque<Key>; 5],
    /// Others that can, and get a job each.
    ready: Vec<Key>,
    /// Results that are to be tried again.
    outside: HashSet<Key>,
    helpers: usize,
    count: u64,
    /// The blocks of all results: how many times each is in them, and how long it is.
    blocks: HashMap<Sum, (usize, u64)>,
    /// All of them together, each counted once, and what the results take beside them.
    bytes: u64,
    /// All results, the oldest first, each with its `Made::place`. Going through `made` for the oldest would hold up a drag.
    by_age: VecDeque<(u64, Key)>,
    /// Those with tiles, in the order they came.
    tiled: VecDeque<Key>,
    /// Not before there are so many, old ones of them go.
    tiled_most: usize,
    clearing: Option<Clearing>,
    /// Not before the count is here, results are thrown away again.
    swept: u64,
    spent: Vec<Round>,
}

/// Old results are being thrown away, a few at a time.
struct Clearing {
    /// The count when it began. What has a later place is not old.
    began: u64,
    /// What somebody wanted or needed then. Whatever is wanted later is used by that.
    stay: HashSet<Key>,
    /// It goes on until all take no more bytes than this.
    goal: u64,
}

/// A result that is kept.
pub(crate) struct Made {
    pub data: Did,
    used: u64,
    /// Its number in `State::by_age`. An entry there with another number is left from an earlier one.
    place: u64,
    /// How long it took, without what it is made from. Nothing when it was read from the disk.
    pub took: Duration,
    /// It is on the disk for the next time, or was looked at for that.
    pub kept: bool,
    /// What it takes in memory and in blocks, also those that others share.
    bytes: u64,
}

pub(crate) type Did = Result<Came, Broke>;

#[derive(Clone, Debug)]
pub(crate) enum Broke {
    Here(Wrong),
    /// Something that comes into it: that, and why it can't be made. None when it is to be tried again.
    Before(Option<Box<Left>>),
    /// Not its own fault: the disk was full, or the person stopped it. The next version tries again.
    Outside(Wrong),
    /// It needs more memory than it may have. The next version tries again too, but a step can be left out meanwhile.
    TooMuch(Wrong),
    /// Not over yet: it has to begin once more.
    Again(Again),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Again {
    /// This block is not there any more, so all that has it has to be made again.
    Lost(Sum),
    /// Once there is room for so many bytes.
    Room(u64),
    /// It was not kept after all.
    Gone,
}

impl std::fmt::Display for Broke {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Broke::Here(why) | Broke::Outside(why) | Broke::TooMuch(why) => why.fmt(f),
            Broke::Before(_) | Broke::Again(_) => f.write_str("something it needs is not there"),
        }
    }
}

impl std::error::Error for Broke {}

impl Broke {
    pub(crate) fn of(e: &anyhow::Error) -> Broke {
        let why = || Wrong::Failed(format!("{e:#}").into());
        for e in e.chain() {
            if let Some(Lost(sum)) = e.downcast_ref() {
                return Broke::Again(Again::Lost(*sum));
            }
            if let Some(NoRoom(bytes)) = e.downcast_ref() {
                return Broke::Again(Again::Room(*bytes));
            }
            match e.downcast_ref::<Broke>() {
                Some(Broke::Again(again)) => return Broke::Again(*again),
                Some(Broke::Outside(_)) => return Broke::Outside(why()),
                _ => {}
            }
            if e.is::<TooMuch>() {
                return Broke::TooMuch(why());
            }
            if e.is::<std::io::Error>() {
                return Broke::Outside(why());
            }
        }
        Broke::Here(why())
    }
}

/// Something that is not worked out yet.
struct Task {
    number: u64,
    spec: Arc<Spec>,
    urgency: Urgency,
    /// How many of its inputs are not there.
    missing: usize,
    /// What waits for it.
    after: Vec<Key>,
    job: Option<Arc<Job>>,
    /// It is on the disk and only has to be read, so it waits for no input.
    kept: bool,
    /// The memory it turned out to need.
    asks: u64,
    /// How often it began anew because something was lost.
    tries: u32,
    /// When its job ends in any case, because only an old version needs it.
    until: Option<Instant>,
}

/// The last good result of something.
struct Good {
    /// The newest round it is right for, and the version of that.
    round: u64,
    version: u64,
    key: Key,
    data: Arc<[Data]>,
}

/// Someone who wants something.
#[derive(Default)]
struct Who {
    /// None before the first, and while the next version is planned.
    plan: Option<Plan>,
    /// The simulations in it, for while it is not here.
    runs: Vec<Run>,
    /// The newest version, and before it an older one that is almost done.
    rounds: VecDeque<Round>,
    shown: HashMap<Want, Good>,
    /// Counts what there is to tell.
    number: u64,
    /// The last of that which can have changed a result.
    changes: u64,
    /// They were told, and did not look yet.
    told: bool,
    results: Arc<Results>,
}

struct Next {
    version: u64,
    scene: Scene,
    time: Time,
    urgency: Urgency,
    wants: Finds,
}

type Finds = Box<dyn FnOnce(&Scene) -> Vec<Want> + Send>;

/// One version of what someone wants.
struct Round {
    number: u64,
    version: u64,
    scene: Scene,
    time: Time,
    began: Instant,
    wants: Vec<(Want, Arc<Spec>)>,
    /// How much had to be worked out for it, and what of that is not done.
    worked: usize,
    needs: HashSet<Key>,
}

impl Round {
    /// The same wants, of the same version.
    fn once_more(&self) -> Next {
        let wants: Vec<Want> = self.wants.iter().map(|(want, _)| want.clone()).collect();
        Next {
            version: self.version,
            scene: self.scene.clone(),
            time: self.time,
            urgency: Urgency::View,
            wants: Box::new(|_| wants),
        }
    }
}

impl Engine {
    /// `news` is called from other threads whenever there are new results for somebody. `more` adds to the codes there are, or
    /// takes the place of one: for tests.
    pub fn new(
        jobs: &Jobs,
        store: &Store,
        more: &'static [NodeCode],
        news: impl Fn() + Send + Sync + 'static,
    ) -> Engine {
        let (changed, changes) = channel();
        let engine = Engine(Arc::new(Shared {
            jobs: jobs.clone(),
            store: store.clone(),
            runs: Runs::default(),
            codes: Arc::new(crate::codes().chain(more).map(|c| (c.of, c)).collect()),
            news: Box::new(news),
            number: AtomicU64::new(0),
            asked: Mutex::default(),
            state: Mutex::new(State::new(store)),
            changed,
        }));
        let mine = Arc::downgrade(&engine.0);
        std::thread::spawn(move || kept::keeper(&mine, &changes));
        engine
    }

    /// Asks for what `wants` finds in this version of the scene, in place of what `who` wanted before. Takes no time here.
    pub fn want(
        &self,
        who: &str,
        version: u64,
        scene: &Scene,
        time: Time,
        urgency: Urgency,
        wants: impl FnOnce(&Scene) -> Vec<Want> + Send + 'static,
    ) {
        let next = Next {
            version,
            scene: scene.clone(),
            time,
            urgency,
            wants: Box::new(wants),
        };
        let name = Name::from(who);
        let planning = {
            let mut asked = lock(&self.0.asked);
            let asked = asked.entry(name.clone()).or_default();
            asked.next = Some(next);
            std::mem::replace(&mut asked.planning, true)
        };
        if !planning {
            self.plan(name, urgency);
        }
    }

    /// Stands for all that a node's result comes from. The same key: the same result. Nothing is worked out for it.
    pub fn key(&self, scene: &Scene, time: Time, node: &Name) -> Key {
        let within = Within::new(scene.clone(), time);
        Plan::new(&self.0.codes, within).spec(node).key
    }

    /// Another number means that [`Engine::results`] has something new for somebody. Takes no time.
    pub fn number(&self) -> u64 {
        self.0.number.load(Ordering::Acquire)
    }

    /// The newest there is for someone. Goes through all they want, so for jobs.
    pub fn results(&self, who: &str) -> Arc<Results> {
        self.state().results(who)
    }

    /// What a job needs to work on results.
    pub fn bench(&self, job: &Arc<Job>) -> Bench {
        Bench {
            job: job.clone(),
            store: self.0.store.clone(),
        }
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }

    fn tell(&self) {
        self.0.number.fetch_add(1, Ordering::AcqRel);
        (self.0.news)();
    }

    fn plan(&self, who: Name, urgency: Urgency) {
        let ends = PlanEnds(self.clone(), who);
        let work = move |_: &Arc<Job>| {
            ends.0.plan_next(&ends.1);
            Ok(())
        };
        self.0.jobs.start("", "Nodes", urgency, work, |_| {});
    }

    /// Finds out what there is to do for the newest version someone asked for.
    fn plan_next(&self, name: &Name) {
        let (next, look) = match lock(&self.0.asked).get_mut(name) {
            Some(asked) => (asked.next.take(), std::mem::take(&mut asked.look)),
            None => return,
        };
        if next.is_none() && !look {
            return;
        }
        let mut plan = self.state().whos.get_mut(name).and_then(|who| {
            let plan = who.plan.take()?;
            who.runs = plan.runs();
            Some(plan)
        });
        let changed = look && plan.as_mut().is_some_and(Plan::look_again);
        let next = next.or_else(|| {
            let mut state = self.state();
            let who = state.whos.get_mut(name)?;
            if let Some(last) = who.rounds.back().filter(|_| changed) {
                return Some(last.once_more());
            }
            who.plan = plan.take();
            None
        });
        let Some(next) = next else { return };
        let mut plan = match plan {
            Some(mut plan) => {
                plan.go_to(next.scene.clone(), next.time);
                plan
            }
            None => {
                let within = Within::new(next.scene.clone(), next.time);
                Plan::new(&self.0.codes, within)
            }
        };
        let specs = (next.wants)(&next.scene).into_iter().map(|want| {
            let spec = plan.spec(&want.node);
            let spec = if want.facts { spec.facts() } else { spec };
            (want, spec)
        });
        let mut wants: Vec<_> = specs.collect();
        self.0.store.look();
        let mut state = self.state();
        if state.goes_on(name, &next.scene, next.version, next.time, &mut wants) {
            let who = state.whos.get_mut(name).expect("it goes on");
            who.plan = Some(plan);
            let news = who.news();
            drop(state); // the wants of before can be many, so they go after it
            if news {
                self.tell();
            }
            return;
        }
        let (old, hurry) = state.begin(name, next.version, next.urgency, wants, plan);
        self.0.jobs.hurry(&hurry, next.urgency);
        self.go_on(&mut state);
        let news = state.news([name.clone()]);
        drop(state);
        drop(old); // can be many, so not while others wait for the lock
        if news {
            self.tell();
        }
    }

    pub(crate) fn codes(&self) -> &Codes {
        &self.0.codes
    }

    /// Looks whether the files of linked scenes have changed, and if so works out anew what shows them. Takes no time here, and
    /// does nothing where nobody shows any.
    pub(crate) fn look_again(&self) {
        let state = self.state();
        let with_links = state
            .whos
            .iter()
            .filter(|(_, who)| who.plan.as_ref().is_some_and(Plan::has_links));
        let names: Vec<Name> = with_links.map(|(name, _)| name.clone()).collect();
        drop(state);
        for name in names {
            let planning = {
                let mut asked = lock(&self.0.asked);
                let asked = asked.entry(name.clone()).or_default();
                asked.look = true;
                std::mem::replace(&mut asked.planning, true)
            };
            if !planning {
                self.plan(name, Urgency::Panel);
            }
        }
    }

    /// Hands out what can be done now.
    fn go_on(&self, state: &mut State) {
        for key in std::mem::take(&mut state.ready) {
            self.start(state, key);
        }
        let waiting: usize = state.quick.iter().map(VecDeque::len).sum();
        let wanted = waiting.div_ceil(BATCH).min(self.0.jobs.threads());
        for _ in state.helpers..wanted {
            let first = state.quick.iter().position(|q| !q.is_empty());
            let urgency = first.map_or(Urgency::Ahead, |i| Urgency::ALL[i]);
            state.helpers += 1;
            let helper = Helper(self.clone());
            let work = move |job: &Arc<Job>| {
                // What one makes ready is next. A job of its own for each node of a chain would wake a thread for each.
                let mut left = BATCH;
                while left > 0 {
                    let did = helper.0.quick(job, left);
                    if did == 0 {
                        break;
                    }
                    left -= did;
                }
                Ok(())
            };
            self.0.jobs.start("", "Nodes", urgency, work, |_| {});
        }
    }

    /// Does those of the quick nodes that can be done now, but no more than `most`. Says how many.
    fn quick(&self, job: &Arc<Job>, most: usize) -> usize {
        let bench = self.bench(job);
        let mut batch = vec![];
        {
            let mut state = self.state();
            while batch.len() < most {
                let Some(key) = state.quick.iter_mut().find_map(VecDeque::pop_front) else {
                    break;
                };
                let inputs = state.inputs(&key);
                // nobody needs it any more, or something it needs was lost meanwhile
                let Some(task) = state.tasks.get(&key).filter(|t| t.missing == 0) else {
                    continue;
                };
                batch.push((key, task.number, task.spec.clone(), inputs));
            }
        }
        let batch: Vec<_> = batch
            .into_iter()
            .map(|(key, number, spec, inputs)| {
                let began = Instant::now();
                let did = inputs.and_then(|i| self.work_out(&spec, &i, &bench));
                (key, number, Some(did), began.elapsed())
            })
            .collect();
        let did = batch.len();
        if did > 0 {
            self.done(batch, Duration::ZERO);
        }
        did
    }

    fn start(&self, state: &mut State, key: Key) {
        let inputs = state.inputs(&key);
        let Some(task) = state.tasks.get_mut(&key) else { return };
        let spec = task.spec.clone();
        let ends = Ends {
            engine: self.clone(),
            key,
            number: task.number,
            did: None,
            began: Instant::now(),
        };
        let name = match &spec.how {
            How::Code { kind, .. } => JobName::from(&*kind.name),
            _ => JobName::from(("Nodes", &*spec.node)),
        };
        let kept = task.kept;
        let work = move |job: &Arc<Job>| {
            let mut ends = ends;
            ends.began = Instant::now();
            let bench = ends.engine.bench(job);
            let did = match kept {
                true => kept::read(&bench.store, &ends.key)
                    .map(Came::from)
                    .map_err(|_| Broke::Again(Again::Gone)),
                false => inputs.and_then(|inputs| {
                    bench.store.make_room().map_err(|e| Broke::of(&e))?;
                    ends.engine.work_out(&spec, &inputs, &bench)
                }),
            };
            if did.is_ok() || !job.stopped() {
                ends.did = Some(did);
            }
            Ok(())
        };
        let few = (PIECE * self.0.jobs.threads() as u64).min(self.0.store.budget().most() / 4);
        let asks = if kept { 0 } else { task.asks.max(few) };
        let job = self.0.jobs.start_asking(asks, name, task.urgency, work);
        if let Some(until) = task.until {
            job.stop_at(until);
        }
        task.job = Some(job);
    }

    /// Takes in what came of these, starts what waited for them, and tells whoever wants to know. Nothing came of one that was
    /// stopped. `long` is how long one took that may be worth keeping on the disk.
    fn done(&self, all: Vec<(Key, u64, Option<Did>, Duration)>, long: Duration) {
        let mut state = self.state();
        let mut whos = HashSet::new();
        let new = all.len();
        for (key, number, did, took) in all {
            whos.extend(state.done(key, number, did, took));
        }
        self.go_on(&mut state);
        let news = state.news(whos);
        let gone = state.sweep(self.0.store.budget().most(), new);
        drop(state);
        drop(gone);
        if long > Duration::ZERO {
            let _ = self.0.changed.send(long > LONG);
        }
        if news {
            self.tell();
        }
    }

    /// For whoever reads results and got this error. When a block was lost on the disk, it is made again, and there is news once
    /// it is there. Says whether that was it.
    pub fn mend(&self, e: &anyhow::Error) -> bool {
        let Broke::Again(why @ Again::Lost(_)) = Broke::of(e) else {
            return false;
        };
        let mut state = self.state();
        let whos = state.again(None, why);
        self.go_on(&mut state);
        let news = state.news(whos);
        drop(state);
        if news {
            self.tell();
        }
        true
    }

    /// Something outside is there now, such as a frame of a simulation: what waits for it is tried again.
    pub fn try_again(&self) {
        let mut state = self.state();
        if state.try_again() {
            self.go_on(&mut state);
        }
    }

    /// The simulations before what `who` wants, as they are in the newest version that is planned.
    pub fn runs_of(&self, who: &str) -> Vec<Run> {
        let state = self.state();
        let who = state.whos.get(who);
        who.map_or(vec![], |who| {
            who.plan.as_ref().map_or_else(|| who.runs.clone(), Plan::runs)
        })
    }

    /// Where the frames of simulations are looked up.
    pub fn runs(&self) -> &Runs {
        &self.0.runs
    }

    /// What came of something, if that is kept.
    pub(crate) fn known(&self, key: &Key) -> Option<Came> {
        let mut state = self.state();
        state.count += 1;
        let now = state.count;
        let made = state.made.get_mut(key)?;
        made.used = now;
        made.data.as_ref().ok().cloned()
    }

    pub(crate) fn keep(&self, key: Key, came: &Came, took: Duration) {
        let mut state = self.state();
        state.keep(key, Ok(came.clone()), took);
        let gone = state.sweep(self.0.store.budget().most(), 1); // a zone makes many before its own job ends
        drop(state);
        drop(gone);
    }

    /// Works something out in this thread.
    pub(crate) fn work_out(&self, spec: &Spec, inputs: &[Result<Came, Left>], bench: &Bench) -> Did {
        match &spec.how {
            How::Kept(kept) => self.0.runs.get(&self.0.store, kept).map(Came::from),
            How::Code {
                within: Some(within), ..
            } => {
                let did = catch_unwind(AssertUnwindSafe(|| self.with_all_before(spec, within, bench)));
                did.unwrap_or_else(|_| broke())
            }
            _ => left_out::work_out(spec, inputs, |come| {
                let did = catch_unwind(AssertUnwindSafe(|| self.data(spec, come, bench)));
                did.unwrap_or_else(|_| broke()).map(|data| (data, vec![]))
            }),
        }
    }

    fn data(&self, spec: &Spec, come: &[(usize, Data)], bench: &Bench) -> Result<Vec<Data>, Broke> {
        let did = match &spec.how {
            How::There(data) => Ok(data.clone()),
            How::Through => Ok(come.iter().map(|(_, data)| data.clone()).collect()),
            How::Cannot(why) => return Err(Broke::Here(why.clone())),
            How::Facts => come.iter().map(|(_, data)| facts(data, bench)).collect(),
            How::Code { .. } => by_code(spec, come, bench, None),
            How::Kept(_) => unreachable!("it is looked up"),
        };
        did.map_err(|e| Broke::of(&e))
    }

    /// For a type that has what comes before it worked out itself. A zone that can't be done is left out from its start to its end.
    fn with_all_before(&self, spec: &Spec, within: &Within, bench: &Bench) -> Did {
        let How::Code { kind, shot, .. } = &spec.how else {
            unreachable!("only such have all before them");
        };
        let without = Arc::<Mutex<Vec<Left>>>::default();
        let upstream = Upstream {
            plan: Plan::new(self.codes(), within.clone()).into(),
            engine: self,
            bench,
            within,
            node: &spec.node,
            kind,
            shot,
            without: without.clone(),
        };
        let did = by_code(spec, &[], bench, Some(upstream)).map_err(|e| Broke::of(&e));
        let mut without = std::mem::take(&mut *lock(&without));
        let (why, again) = match did {
            Ok(data) => {
                return Ok(Came {
                    data: data.into(),
                    left_out: None,
                    without: without.into(),
                });
            }
            Err(Broke::Here(why)) => (why, false),
            Err(Broke::TooMuch(why)) => (why, true),
            Err(broke) => return Err(broke),
        };
        let zone = kind.inputs.iter().position(|i| *i.carries == *"zone");
        let start = zone.and_then(|zone| spec.inputs.iter().find(|(into, ..)| *into == zone));
        let before = start.and_then(|(_, start, _)| {
            let How::Code { kind, .. } = &start.how else {
                return None;
            };
            let main = left_out::main_input(kind)?;
            start.inputs.iter().find(|(into, ..)| *into == main)
        });
        let fails = |why| Err(if again { Broke::Outside(why) } else { Broke::Here(why) });
        let Some((_, before, out)) = before else {
            return fails(why);
        };
        let came = crate::upstream::came(self, bench, before, &mut HashMap::new()).map_err(|e| Broke::of(&e))?;
        left_out::add(&mut without, &came.without);
        match came.get(*out) {
            Some(main) => Ok(left_out::instead(spec, main.clone(), without, why, again)),
            None => fails(why),
        }
    }
}

fn broke<T>() -> Result<T, Broke> {
    Err(Broke::Here(Wrong::Failed("Something in it broke".into())))
}

/// What the code of a node makes of what comes in. Nothing for a node without code.
pub(crate) fn by_code(
    spec: &Spec,
    come: &[(usize, Data)],
    bench: &Bench,
    upstream: Option<Upstream>,
) -> anyhow::Result<Vec<Data>> {
    let How::Code {
        code,
        kind,
        settings,
        muted: is_muted,
        ..
    } = &spec.how
    else {
        return Ok(vec![]);
    };
    with_call(spec, come, bench, upstream, |call| {
        if *is_muted {
            return muted(call);
        }
        countable(kind, settings)?;
        if let Sort::Whole(needs) = code.sort {
            bench.needs(needs(call)?)?;
        }
        (code.work)(call)
    })
    .unwrap_or_else(|| Ok(vec![]))
}

/// Asks something of a node as its code would see it. None for a node without code.
pub(crate) fn with_call<T>(
    spec: &Spec,
    come: &[(usize, Data)],
    bench: &Bench,
    upstream: Option<Upstream>,
    asks: impl FnOnce(&Call) -> T,
) -> Option<T> {
    let How::Code {
        kind,
        settings,
        time,
        id,
        frame,
        files,
        camera,
        placed,
        past,
        names,
        step,
        ..
    } = &spec.how
    else {
        return None;
    };
    Some(asks(&Call {
        bench,
        kind,
        settings,
        inputs: come,
        time: *time,
        id: id.as_ref(),
        frame: *frame,
        files,
        camera: camera.as_deref(),
        placed,
        past,
        names: names.as_deref(),
        upstream,
        step: step.as_ref(),
        node: &spec.node,
    }))
}

/// Nobody can type more than the most, but a damaged file can say it, and a count without end takes all memory.
fn countable(kind: &NodeKind, settings: &[Value]) -> anyhow::Result<()> {
    for (setting, value) in kind.settings.iter().zip(settings) {
        if let (Kind::Number(r), Some(x)) = (&setting.kind, value.number())
            && r.whole
            && (x > r.max || x < r.min.min(0.0))
            && let Some(why) = setting.refuses(value)
        {
            anyhow::bail!("{why}");
        }
    }
    Ok(())
}

/// What there is to tell about a geometry. Anything else is small enough to be told itself.
fn facts(data: &Data, bench: &Bench) -> anyhow::Result<Data> {
    let (Data::Geometry(geometry) | Data::Objects(geometry)) = data else {
        return Ok(data.clone());
    };
    let many = |domain| geometry.rows(domain).many();
    let mut attributes = vec![];
    for domain in Domain::ALL {
        let rows = geometry.rows(domain);
        let named = rows.attributes.iter().map(|one| (one, false));
        for ((name, column), group) in named.chain(rows.groups.iter().map(|one| (one, true))) {
            let sums: Vec<u8> = column.blocks().iter().flat_map(|b| b.sum().0).collect();
            attributes.push(Attribute {
                name: name.clone(),
                domain,
                kind: column.kind,
                group,
                sum: Sum::of(&sums),
            });
        }
    }
    Ok(Data::Facts(Arc::new(Facts {
        points: many(Domain::Point),
        copies: geometry.copied(bench)?.many(),
        corners: many(Domain::Corner),
        faces: many(Domain::Face),
        bounds: geometry.bounds(bench)?,
        bytes: geometry.blocks().map(|b| b.len() as u64).sum(),
        attributes,
    })))
}

impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Wrong::Failed(why) => f.write_str(why),
            Wrong::NotYet(name) => write!(f, "{name} is not here yet"),
            Wrong::Waits(node) => write!(f, "Waits for {node}"),
            Wrong::NotMade(frame) => write!(f, "{frame} is not simulated yet"),
        }
    }
}

/// Goes when a plan is made, also when its job was stopped before it began.
struct PlanEnds(Engine, Name);

impl Drop for PlanEnds {
    fn drop(&mut self) {
        if self.0.0.jobs.over() {
            return;
        }
        let urgency = {
            let mut asked = lock(&self.0.0.asked);
            let Some(asked) = asked.get_mut(&self.1) else { return };
            let looks = asked.look.then_some(Urgency::Panel);
            let next = asked.next.as_ref().map(|next| next.urgency).or(looks);
            asked.planning = next.is_some();
            next
        };
        if let Some(urgency) = urgency {
            self.0.plan(self.1.clone(), urgency);
        }
    }
}

/// The same for a thread that does quick nodes.
struct Helper(Engine);

impl Drop for Helper {
    fn drop(&mut self) {
        if self.0.0.jobs.over() {
            return;
        }
        let mut state = self.0.state();
        state.helpers -= 1;
        self.0.go_on(&mut state);
    }
}

/// The same for the job of one node.
struct Ends {
    engine: Engine,
    key: Key,
    number: u64,
    did: Option<Did>,
    began: Instant,
}

impl Drop for Ends {
    fn drop(&mut self) {
        if !self.engine.0.jobs.over() {
            let took = self.began.elapsed();
            self.engine
                .done(vec![(self.key, self.number, self.did.take(), took)], took);
        }
    }
}

impl State {
    fn new(store: &Store) -> State {
        State {
            store: store.clone(),
            whos: HashMap::new(),
            tasks: HashMap::new(),
            made: HashMap::new(),
            quick: Default::default(),
            ready: vec![],
            outside: HashSet::new(),
            helpers: 0,
            count: 0,
            blocks: HashMap::new(),
            bytes: 0,
            by_age: VecDeque::new(),
            tiled: VecDeque::new(),
            tiled_most: 2 * TILED,
            clearing: None,
            swept: 0,
            spent: vec![],
        }
    }

    /// What everybody wants now.
    pub fn wanted(&self) -> impl Iterator<Item = &Arc<Spec>> {
        let rounds = self.whos.values().filter_map(|who| who.rounds.back());
        rounds.flat_map(|r| &r.wants).map(|(_, spec)| spec)
    }

    /// The nodes that someone wants now.
    pub fn newest(&self, who: &str) -> impl Iterator<Item = (&Name, &Arc<Spec>)> {
        let round = self.whos.get(who).and_then(|who| who.rounds.back());
        round
            .into_iter()
            .flat_map(|r| &r.wants)
            .map(|(want, spec)| (&want.node, spec))
    }

    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    /// Another frame, or a change to the scene that makes no result another one: when all that is wanted is what was wanted
    /// before, the last version goes on as this one. Says whether it does, and has the wants of before in place of these then.
    fn goes_on(
        &mut self,
        name: &Name,
        scene: &Scene,
        version: u64,
        time: Time,
        wants: &mut Vec<(Want, Arc<Spec>)>,
    ) -> bool {
        let Some(who) = self.whos.get_mut(name) else {
            return false;
        };
        let Some(last) = who.rounds.back_mut().filter(|_| self.outside.is_empty()) else {
            return false;
        };
        let mut both = last.wants.iter().zip(&*wants);
        if last.wants.len() != wants.len()
            || !last.needs.is_empty()
            || !both.all(|(a, b)| a.0 == b.0 && (a.1.key, a.1.frames) == (b.1.key, b.1.frames))
        {
            return false;
        }
        (last.scene, last.version, last.time, last.worked) = (scene.clone(), version, time, 0);
        // the same key can stand for other nodes now, and why something failed says their names
        let broke = |spec: &Spec| self.made.get(&spec.key).is_some_and(|m| m.data.is_err());
        let mut both = last.wants.iter().zip(&*wants);
        if both.any(|(a, b)| !Arc::ptr_eq(&a.1, &b.1) && broke(&b.1)) {
            who.changes = who.number + 1; // the number its news gets
        }
        std::mem::swap(&mut last.wants, wants);
        true
    }

    /// Works out once more what failed for a reason outside of it. Says whether there was anything.
    fn try_again(&mut self) -> bool {
        let mut gone = HashSet::new();
        for key in std::mem::take(&mut self.outside) {
            if let Some(made) = self.made.remove(&key) {
                self.uncount(&made.data);
                gone.insert(key);
            }
        }
        if !gone.is_empty() {
            // for everybody who wants them, not only for the one who asks now
            let nowhere = |s: &&Arc<Spec>| !self.made.contains_key(&s.key) && !self.tasks.contains_key(&s.key);
            let wanted = self.wanted().filter(nowhere).cloned().collect();
            self.wait_again(None, &gone, wanted);
        }
        !gone.is_empty()
    }

    /// Puts a new version of what someone wants in place of the last one. Gives back what is to be dropped, and the jobs that
    /// someone waits for now.
    fn begin(
        &mut self,
        name: &Name,
        version: u64,
        urgency: Urgency,
        wants: Vec<(Want, Arc<Spec>)>,
        plan: Plan,
    ) -> (Vec<Round>, Vec<Arc<Job>>) {
        self.try_again();
        let number = self.next();
        let (needs, hurry) = self.need(wants.iter().map(|(_, s)| s.clone()).collect(), urgency);
        let who = self.whos.entry(name.clone()).or_default();
        let round = Round {
            number,
            version,
            scene: plan.scene().clone(),
            time: plan.time(),
            wants,
            began: Instant::now(),
            worked: needs.len(),
            needs,
        };
        who.plan = Some(plan);
        let mut old: Vec<Round> = vec![];
        // the newest so far may go on for a moment, unless there is one before it that does
        let last = who.rounds.pop_back();
        old.extend(who.rounds.pop_front_if(|r| r.began.elapsed() > GRACE));
        match last {
            Some(last) if !last.needs.is_empty() && who.rounds.is_empty() && last.began.elapsed() < GRACE => {
                who.rounds.push_back(last);
            }
            last => old.extend(last),
        }
        who.rounds.push_back(round);
        old.iter().for_each(|round| self.let_go(round));
        self.limit(name);
        (old, hurry)
    }

    /// Sees that these are worked out, with all they need: gives the keys of what is not there, and the jobs that someone waits
    /// for now.
    fn need(&mut self, mut left: Vec<Arc<Spec>>, urgency: Urgency) -> (HashSet<Key>, Vec<Arc<Job>>) {
        let number = self.next();
        let (mut needs, mut order) = (HashSet::new(), vec![]);
        while let Some(spec) = left.pop() {
            if let Some(made) = self.made.get_mut(&spec.key) {
                made.used = number;
            } else if needs.insert(spec.key) {
                let kept = match self.tasks.get(&spec.key) {
                    Some(task) => task.kept,
                    None => !spec.quick() && self.store.has(spec.key.bytes()),
                };
                let waits = spec.waits() && !kept;
                left.extend(spec.inputs.iter().filter(|_| waits).map(|(_, s, _)| s.clone()));
                order.push((spec, kept));
            }
        }
        let (mut new, mut hurry) = (vec![], vec![]);
        for (spec, kept) in &order {
            if let Some(task) = self.tasks.get_mut(&spec.key) {
                let more = urgency < task.urgency;
                (task.until, task.urgency) = (None, task.urgency.min(urgency));
                match &task.job {
                    Some(job) => hurry.push(job.clone()),
                    // it is in a slower line already
                    None if more && task.missing == 0 && spec.quick() => {
                        self.quick[urgency as usize].push_back(spec.key)
                    }
                    None => {}
                }
                continue;
            }
            let number = self.next();
            let task = Task {
                number,
                spec: spec.clone(),
                urgency,
                missing: 0,
                after: vec![],
                job: None,
                kept: *kept,
                asks: 0,
                tries: 0,
                until: None,
            };
            self.tasks.insert(spec.key, task);
            new.push((spec, spec.waits() && !kept));
        }
        for (spec, waits) in new {
            let before: HashSet<Key> = spec.inputs.iter().filter(|_| waits).map(|(_, s, _)| s.key).collect();
            let mut missing = 0;
            for key in before {
                if let Some(task) = self.tasks.get_mut(&key) {
                    task.after.push(spec.key);
                    missing += 1;
                }
            }
            self.tasks.get_mut(&spec.key).expect("just put in").missing = missing;
            if missing == 0 {
                self.can_go(spec.key);
            }
        }
        (needs, hurry)
    }

    /// What only the older of two versions needs ends when that one's time is over.
    fn limit(&mut self, name: &Name) {
        let Some(first) = self.whos.get(name).filter(|w| w.rounds.len() > 1).map(|w| &w.rounds[0]) else {
            return;
        };
        let until = first.began + GRACE;
        let only = first.needs.iter().filter(|key| !self.needed(key, true));
        for key in only.copied().collect::<Vec<_>>() {
            if let Some(task) = self.tasks.get_mut(&key) {
                task.until = Some(until);
                if let Some(job) = &task.job {
                    job.stop_at(until);
                }
            }
        }
    }

    /// Whether anybody needs it, or needs it for the newest version.
    fn needed(&self, key: &Key, newest: bool) -> bool {
        let all = self.whos.values().map(|w| &w.rounds);
        all.into_iter().any(|r| {
            r.iter()
                .rev()
                .take(if newest { 1 } else { 2 })
                .any(|r| r.needs.contains(key))
        })
    }

    /// Stops what only this one needed.
    fn let_go(&mut self, round: &Round) {
        for key in &round.needs {
            if self.needed(key, false) {
                continue;
            }
            if let Some(task) = self.tasks.remove(key) {
                self.leave(key, &task);
            }
        }
    }

    /// For a task that ends before its own job is done: stops that, and no longer waits for anything.
    fn leave(&mut self, key: &Key, task: &Task) {
        if let Some(job) = &task.job {
            job.stop();
        }
        for (_, from, _) in &task.spec.inputs {
            if let Some(from) = self.tasks.get_mut(&from.key) {
                from.after.retain(|k| k != key);
            }
        }
    }

    /// All that comes into it is there, or can't be.
    fn can_go(&mut self, key: Key) {
        let task = &self.tasks[&key];
        if task.spec.quick() || self.inputs(&key).is_err() {
            self.quick[task.urgency as usize].push_back(key);
        } else {
            self.ready.push(key);
        }
    }

    /// What came of each input, or what it could not be for. Fails while one is to be tried again.
    fn inputs(&self, key: &Key) -> Result<Vec<Result<Came, Left>>, Broke> {
        let task = self.tasks.get(key).filter(|task| task.spec.waits() && !task.kept);
        let Some(Task { spec, .. }) = task else {
            return Ok(vec![]);
        };
        let made = spec.inputs.iter().map(|(into, from, _)| {
            let did = self.made.get(&from.key).map(|made| &made.data);
            match did {
                Some(Ok(came)) => Ok(Ok(came.clone())),
                Some(Err(Broke::Here(why))) => Ok(Err(Left::of(from, why.clone()))),
                Some(Err(Broke::Before(Some(left)))) => Ok(Err((**left).clone())),
                // an asset goes ahead and is made anew then
                Some(Err(broke)) if spec.is_through() && spec.keeps_places(*into) => {
                    let why = match broke {
                        Broke::Outside(why) => why.clone(),
                        _ => Wrong::Waits(from.node.clone()),
                    };
                    Ok(Err(Left::of(from, why)))
                }
                _ => Err(Broke::Before(None)),
            }
        });
        made.collect()
    }

    /// Something is done, or was stopped. Gives who hears of it.
    fn done(&mut self, key: Key, number: u64, did: Option<Did>, took: Duration) -> Vec<Name> {
        let Some(task) = self.tasks.get_mut(&key) else {
            if let Some(Ok(data)) = did {
                self.keep(key, Ok(data), took); // nobody waits for it, but it is there
            }
            return vec![];
        };
        let mine = task.number == number;
        let was_kept = task.kept;
        let did = match did {
            Some(Err(Broke::Again(Again::Lost(_)))) if mine && task.tries == TRIES => Err(Broke::Outside(
                Wrong::Failed("The disk loses results again and again".into()),
            )),
            Some(Err(Broke::Again(why))) => {
                if mine {
                    let task = self.tasks.remove(&key).expect("it is there");
                    return self.again(Some(task), why);
                }
                return vec![];
            }
            Some(did) if mine || did.is_ok() => did,
            None if mine => {
                let limited = task.job.take().is_some_and(|job| job.limited());
                if !self.needed(&key, true) {
                    return self.give_up(&key);
                }
                if limited {
                    self.can_go(key); // the newest version needs it after all
                    return vec![];
                }
                Err(Broke::Outside(Wrong::Failed("It was stopped".into())))
            }
            _ => return vec![],
        };
        let task = self.tasks.remove(&key).expect("it is there");
        if !mine {
            self.leave(&key, &task); // another one was quicker
        }
        let of_inputs = || task.spec.inputs.iter().map(|(_, from, _)| &from.key);
        let again = match &did {
            Err(Broke::Outside(_)) => true,
            Ok(came) => came.is_for_now() || of_inputs().any(|key| self.outside.contains(key)), // an asset without all of its outputs
            // what it waited for is to be tried again, or was thrown away to do so
            Err(Broke::Before(_)) => of_inputs().any(|key| self.outside.contains(key) || !self.made.contains_key(key)),
            _ => false,
        };
        if again {
            self.outside.insert(key);
        }
        self.keep(key, did, took);
        if was_kept && let Some(made) = self.made.get_mut(&key) {
            made.kept = true;
            made.took = Duration::ZERO; // that was only the reading
        }
        for next in task.after {
            if let Some(next_task) = self.tasks.get_mut(&next) {
                next_task.missing -= 1;
                if next_task.missing == 0 {
                    self.can_go(next);
                }
            }
        }
        let mut whos = vec![];
        for (name, who) in &mut self.whos {
            let theirs = who
                .rounds
                .iter_mut()
                .filter_map(|r| r.needs.remove(&key).then_some(()))
                .count();
            if theirs == 0 {
                continue;
            }
            whos.push(name.clone());
            if who.rounds.iter().any(|r| r.needs.is_empty()) {
                who.show(&self.made);
                while who.rounds.len() > 1 && who.rounds.iter().any(|r| r.needs.is_empty()) {
                    let round = who.rounds.pop_front().expect("there are two");
                    self.spent.push(round);
                }
            }
        }
        for round in std::mem::take(&mut self.spent) {
            self.let_go(&round);
        }
        whos
    }

    /// Begins a task anew, with all it needs that is not there any more. Without one, what somebody wants and is lost. Gives
    /// who was shown something that is lost: an older result that nothing makes again is no longer shown.
    fn again(&mut self, mut task: Option<Task>, why: Again) -> Vec<Name> {
        let mut gone = HashSet::new();
        let mut whos = vec![];
        match (why, &mut task) {
            (Again::Gone, Some(task)) => self.store.forget(task.spec.key.bytes()),
            (Again::Room(bytes), Some(task)) => task.asks = task.asks.max(bytes),
            (Again::Gone | Again::Room(_), None) => {}
            (Again::Lost(sum), task) => {
                task.iter_mut().for_each(|task| task.tries += 1);
                let has = |made: &Made| {
                    made.data
                        .iter()
                        .any(|d| blocks(d).any(|b| b.sum() == sum || b.is_lost()))
                };
                gone.extend(self.made.iter().filter(|(_, made)| has(made)).map(|(key, _)| *key));
                for key in &gone {
                    self.store.forget(key.bytes());
                    let made = self.made.remove(key).expect("just seen");
                    self.uncount(&made.data);
                }
                for (name, who) in &mut self.whos {
                    let shown = who.shown.len();
                    let lost = |data: &[Data]| blocks(data).any(|b| b.sum() == sum || b.is_lost());
                    who.shown.retain(|_, good| !lost(&good.data));
                    if who.shown.len() < shown {
                        whos.push(name.clone());
                    }
                }
            }
        }
        let mut specs = vec![];
        if let Again::Lost(_) = why {
            let nowhere = |s: &&Arc<Spec>| !self.made.contains_key(&s.key) && !self.tasks.contains_key(&s.key);
            specs.extend(self.wanted().filter(nowhere).cloned());
        }
        self.wait_again(task, &gone, specs);
        whos
    }

    /// Sees that a task that begins anew, `more`, and the results that are `gone` are worked out, and that the tasks which did
    /// not begin yet and counted on what is gone wait for it. Else such a task would find nothing where its input was.
    fn wait_again(&mut self, task: Option<Task>, gone: &HashSet<Key>, more: Vec<Arc<Spec>>) {
        let counted = |task: &Task| task.job.is_none() && task.spec.waits() && !task.kept;
        let mut others: Vec<(Key, HashSet<Key>)> = vec![];
        let urgency = task.as_ref().map_or(Urgency::View, |task| task.urgency);
        let mut specs: Vec<Arc<Spec>> = task.iter().map(|task| task.spec.clone()).collect();
        specs.extend(more);
        let mut waiting: HashSet<Key> = specs.iter().map(|s| s.key).collect();
        for (key, other) in self.tasks.iter().filter(|(_, task)| !gone.is_empty() && counted(task)) {
            let lost = other.spec.inputs.iter().filter(|(_, from, _)| gone.contains(&from.key));
            let lost: Vec<_> = lost.map(|(_, from, _)| from.clone()).collect();
            if !lost.is_empty() {
                waiting.insert(*key);
                others.push((*key, lost.iter().map(|s| s.key).collect()));
                specs.extend(lost);
            }
        }
        let (needs, _) = self.need(specs, urgency);
        if let Some(mut task) = task {
            let new = self.tasks.get_mut(&task.spec.key).expect("it is needed");
            (new.asks, new.tries, new.until) = (task.asks, task.tries, task.until);
            new.after.append(&mut task.after);
        }
        for (other, lost) in &others {
            for from in lost {
                self.tasks.get_mut(from).expect("it is needed").after.push(*other);
            }
            self.tasks.get_mut(other).expect("it waits").missing += lost.len();
        }
        for round in self.whos.values_mut().flat_map(|who| &mut who.rounds) {
            let wanted = round.wants.iter().any(|(_, s)| waiting.contains(&s.key));
            if wanted || !round.needs.is_disjoint(&waiting) {
                round.needs.extend(&needs);
            }
        }
    }

    /// The versions that needed this and are not the newest end here.
    fn give_up(&mut self, key: &Key) -> Vec<Name> {
        let mut gone = vec![];
        for who in self.whos.values_mut() {
            gone.extend(who.rounds.pop_front_if(|r| r.needs.contains(key)));
        }
        gone.iter().for_each(|round| self.let_go(round));
        vec![]
    }

    fn keep(&mut self, key: Key, data: Did, took: Duration) {
        let beside = beside(&data);
        let mut bytes = beside;
        self.bytes += beside;
        for block in data.iter().flat_map(|d| blocks(d)) {
            bytes += block.len() as u64;
            let known = self.blocks.entry(block.sum()).or_insert((0, block.len() as u64));
            if known.0 == 0 {
                self.bytes += known.1;
            }
            known.0 += 1;
        }
        let used = self.next();
        if data.iter().flat_map(|d| d.iter()).any(has_tiles) && !self.tiled.contains(&key) {
            self.tiled.push_back(key);
        }
        let made = Made {
            data,
            used,
            place: used,
            took,
            kept: false,
            bytes,
        };
        self.by_age.push_back((used, key));
        if let Some(old) = self.made.insert(key, made) {
            self.uncount(&old.data);
        }
    }

    fn uncount(&mut self, data: &Did) {
        self.bytes -= beside(data);
        for block in data.iter().flat_map(|d| blocks(d)) {
            let known = self.blocks.get_mut(&block.sum()).expect("it was counted");
            known.0 -= 1;
            if known.0 == 0 {
                self.bytes -= known.1;
                self.blocks.remove(&block.sum());
            }
        }
    }

    /// Lets go of old results that were not used lately, when there are far more than anybody wants. A few for each of the `new`
    /// ones, for thousands at once would hold up a drag. Only when they take far too much memory, all go at once. Gives them
    /// back, to drop them without the lock.
    fn sweep(&mut self, hold: u64, new: usize) -> Vec<Made> {
        let wanted: usize = self.whos.values().map(|w| w.plan.as_ref().map_or(0, Plan::nodes)).sum();
        let many = 2 * wanted + SPARE;
        let full = self.bytes > 4 * hold;
        if self.clearing.is_none() && (self.by_age.len() > many || full) && self.count >= self.swept {
            self.swept = self.count + self.made.len() as u64; // it may go through all, so not after each
            self.clearing = Some(self.clear(hold));
        }
        let mut gone = self.sweep_tiled();
        let Some(clearing) = self.clearing.take() else {
            return gone;
        };
        let mut left = if full { usize::MAX } else { 4 * new };
        while self.by_age.len() > many / 2 || self.bytes > clearing.goal {
            if left == 0 {
                self.clearing = Some(clearing);
                break;
            }
            left -= 1;
            let Some((place, key)) = self.by_age.pop_front_if(|(place, _)| *place <= clearing.began) else {
                break;
            };
            let Some(used) = self.made.get(&key).filter(|m| m.place == place).map(|m| m.used) else {
                continue;
            };
            let again = match clearing.stay.contains(&key) {
                true => self.next(),
                false => used,
            };
            if again > place {
                self.made.get_mut(&key).expect("just seen").place = again;
                self.by_age.push_back((again, key));
            } else if let Some(made) = self.made.remove(&key) {
                self.uncount(&made.data);
                self.outside.remove(&key);
                gone.push(made);
            }
        }
        gone
    }

    /// Lets go of old shapes with tiles. Only when there are twice as many as may stay, as it looks at all that is wanted.
    fn sweep_tiled(&mut self) -> Vec<Made> {
        if self.tiled.len() < self.tiled_most {
            return vec![];
        }
        let stay = self.stay();
        let old = self.tiled.len().saturating_sub(TILED);
        let mut gone = vec![];
        for key in self.tiled.drain(..old).collect::<Vec<_>>() {
            if stay.contains(&key) {
                self.tiled.push_back(key);
            } else if let Some(made) = self.made.remove(&key) {
                self.uncount(&made.data);
                self.outside.remove(&key);
                gone.push(made);
            }
        }
        self.tiled_most = 2 * self.tiled.len().max(TILED);
        gone
    }

    /// What somebody wants or needs now.
    fn stay(&self) -> HashSet<Key> {
        let inputs = self.tasks.values().flat_map(|t| &t.spec.inputs).map(|(_, s, _)| s.key);
        let rounds = self.whos.values().flat_map(|w| &w.rounds);
        let wanted = rounds.flat_map(|r| &r.wants).map(|(_, s)| s.key);
        wanted.chain(inputs).collect()
    }

    fn clear(&self, hold: u64) -> Clearing {
        let stay = self.stay();
        // what has to stay may be more than all we want to hold: the others are not to pay for it
        let kept = stay.iter().filter_map(|key| self.made.get(key)).map(|made| made.bytes);
        Clearing {
            began: self.count,
            goal: 2 * hold + kept.sum::<u64>(),
            stay,
        }
    }

    /// Counts that there is something new for these. Whether anybody has to be told: not when they were and did not look yet.
    fn news(&mut self, whos: impl IntoIterator<Item = Name>) -> bool {
        let mut tell = false;
        for name in whos {
            if let Some(who) = self.whos.get_mut(&name) {
                tell |= who.news();
                who.changes = who.number;
            }
        }
        tell
    }

    fn results(&mut self, name: &str) -> Arc<Results> {
        let Some(who) = self.whos.get_mut(name) else {
            return Arc::default();
        };
        who.told = false;
        if who.results.number == who.number {
            return who.results.clone();
        }
        if let Some(round) = who.rounds.back().filter(|_| who.results.changes == who.changes) {
            let (all, wrong) = (who.results.all.clone(), who.results.wrong.clone());
            let of = Results::of(round);
            who.results = Arc::new(Results {
                number: who.number,
                changes: who.changes,
                has: if of.done { of.version } else { who.results.has },
                all,
                wrong,
                ..of
            });
            return who.results.clone();
        }
        who.show(&self.made);
        let Some(round) = who.rounds.back() else {
            return who.results.clone();
        };
        let (mut wrong, mut has) = (HashMap::new(), round.version);
        let none = Arc::<[Name]>::default();
        let all = round.wants.iter().map(|(want, spec)| {
            let shown = who.shown.get(want);
            let broke = matches!(self.made.get(&spec.key), Some(Made { data: Err(_), .. }));
            let old = shown.is_some_and(|good| good.key != spec.key);
            if !broke && (old || shown.is_none()) {
                has = has.min(shown.map_or(0, |good| good.version));
            }
            let lacks = matches!(self.made.get(&spec.key), Some(Made { data: Ok(came), .. }) if !came.is_whole());
            let outcome = Outcome {
                data: shown.map(|good| good.data.clone()),
                old,
                frames: spec.frames,
                wrong: broke.then(|| reason(&self.made, spec, &mut wrong)),
                without: match lacks {
                    true => without(&self.made, spec, &mut wrong),
                    false => none.clone(),
                },
                took: took(&self.made, spec),
            };
            (want.clone(), outcome)
        });
        let all: HashMap<Want, Outcome> = all.collect();
        who.shown.retain(|want, _| all.contains_key(want));
        who.results = Arc::new(Results {
            number: who.number,
            changes: who.changes,
            has,
            all: Arc::new(all),
            wrong: Arc::new(wrong),
            ..Results::of(round)
        });
        who.results.clone()
    }
}

fn has_tiles(data: &Data) -> bool {
    matches!(data, Data::Field(shape) if shape.is_tiled())
}

fn beside(data: &Did) -> u64 {
    BESIDE * data.iter().flat_map(|d| geometries(d)).count() as u64
}

impl Results {
    /// What is known of a version before its results.
    fn of(round: &Round) -> Results {
        Results {
            version: round.version,
            scene: round.scene.clone(),
            time: round.time,
            done: round.needs.is_empty(),
            worked: round.worked,
            ..Results::default()
        }
    }
}

impl Who {
    /// Counts that there is something new. Whether they have to be told.
    fn news(&mut self) -> bool {
        self.number += 1;
        !std::mem::replace(&mut self.told, true)
    }

    /// Takes over the newest good results.
    fn show(&mut self, made: &HashMap<Key, Made>) {
        for round in &self.rounds {
            for (want, spec) in &round.wants {
                let Some(Made { data: Ok(came), .. }) = made.get(&spec.key) else {
                    continue;
                };
                let data = &came.data;
                match self.shown.get_mut(want) {
                    Some(good) if good.round > round.number => {}
                    Some(good) if good.key == spec.key && Arc::ptr_eq(&good.data, data) => {
                        (good.round, good.version) = (round.number, round.version);
                    }
                    _ => {
                        let good = Good {
                            round: round.number,
                            version: round.version,
                            key: spec.key,
                            data: data.clone(),
                        };
                        self.shown.insert(want.clone(), good);
                    }
                }
            }
        }
    }
}

/// How long a node took, whether its results or their facts are asked for. None when it isn't known.
fn took(made: &HashMap<Key, Made>, spec: &Arc<Spec>) -> Option<Duration> {
    let spec = match &spec.how {
        How::Facts => &spec.inputs.first()?.1,
        _ => spec,
    };
    let took = |spec: &Spec| made.get(&spec.key).map(|m| m.took).filter(|t| !t.is_zero());
    if !matches!(spec.how, How::Through) {
        return took(spec);
    }
    let (mut left, mut seen, mut all) = (vec![spec], HashSet::new(), Duration::ZERO);
    while let Some(here) = left.pop() {
        let inside = here.inputs.iter().map(|(_, s, _)| s);
        let inside = inside.filter(|s| s.node.strip_prefix(&*spec.node).is_some_and(|n| n.starts_with('/')));
        for one in inside {
            if seen.insert(one.key) {
                all += took(one)?;
                left.push(one);
            }
        }
    }
    Some(all)
}

/// Why something has no result. Notes that for every node on the way there.
fn reason(made: &HashMap<Key, Made>, spec: &Arc<Spec>, wrong: &mut HashMap<Name, Wrong>) -> Wrong {
    let broke = |spec: &Spec| match made.get(&spec.key) {
        Some(Made { data: Err(broke), .. }) => Some(broke.clone()),
        _ => None,
    };
    // each after all that comes into it
    let mut path = vec![(spec, false)];
    while let Some((here, seen)) = path.pop() {
        if wrong.contains_key(&here.node) {
            continue;
        }
        let mut before = here.inputs.iter().map(|(_, s, _)| s).filter(|s| broke(s).is_some());
        let why = match broke(here) {
            Some(Broke::Here(why) | Broke::Outside(why) | Broke::TooMuch(why)) => why,
            Some(Broke::Before(_)) if !seen => {
                path.push((here, true));
                path.extend(before.map(|s| (s, false)));
                continue;
            }
            _ => {
                let first = before.next().map(|s| (&s.node, wrong.get(&s.node)));
                match first {
                    Some((_, Some(Wrong::Waits(node)))) => Wrong::Waits(node.clone()),
                    Some((node, _)) => Wrong::Waits(node.clone()),
                    None => Wrong::Waits(here.node.clone()), // what it waited for was let go of
                }
            }
        };
        wrong.insert(here.node.clone(), why);
    }
    wrong[&spec.node].clone()
}

/// The nodes that are left out of a result, the first one first. Notes why for each, and for what they wait for.
fn without(made: &HashMap<Key, Made>, spec: &Arc<Spec>, wrong: &mut HashMap<Name, Wrong>) -> Arc<[Name]> {
    let mut all: Vec<Name> = vec![];
    let mut seen = HashSet::new();
    let mut path = vec![spec];
    while let Some(here) = path.pop() {
        if !seen.insert(Arc::as_ptr(here)) {
            continue;
        }
        let came = match made.get(&here.key).map(|made| &made.data) {
            Some(Ok(came)) if came.is_whole() => continue,
            Some(Ok(came)) => came,
            Some(Err(_)) => {
                reason(made, here, wrong);
                all.push(here.node.clone());
                continue;
            }
            None => continue,
        };
        // equal nodes share what came of them, so this one may go by another name there
        if let Some(why) = &came.left_out {
            wrong.entry(here.node.clone()).or_insert_with(|| why.clone());
            all.push(here.node.clone());
        }
        if !here.waits() || here.inputs.iter().any(|(_, from, _)| !made.contains_key(&from.key)) {
            for left in came
                .without
                .iter()
                .filter(|left| Some(&left.why) != came.left_out.as_ref())
            {
                wrong.entry(left.node.clone()).or_insert_with(|| left.why.clone());
                all.push(left.node.clone());
            }
        }
        path.extend(here.inputs.iter().rev().map(|(_, from, _)| from));
    }
    all.reverse();
    let mut names = HashSet::new();
    all.retain(|node| names.insert(node.clone()));
    all.into()
}

/// Takes a lock, also after a thread broke while it held it: what is kept under ours is whole at every step.
fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}
