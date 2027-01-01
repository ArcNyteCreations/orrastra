// SPDX-License-Identifier: GPL-3.0-or-later
//! Long work, done by a few threads beside the window. What is under the hand goes first, and a big job is shared out: its
//! pieces are done by whoever is free.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use orrastra_store::{Budget, NoRoom, Share};

/// How much someone waits for a job. The first goes before all others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Urgency {
    /// Keeps the window up with the scene. Short, and never the work on a node.
    Window,
    /// What the hand is dragging, and what was just asked for.
    Hand,
    /// What the 3D view shows.
    View,
    /// What a panel shows.
    Panel,
    /// Nobody waits for it yet.
    Ahead,
}

/// What people see as the name of a job, and the kind of work it is. Only the kind goes into the performance log, and it is a
/// text of the program itself: names of files, objects and scripts can't get there.
pub struct JobName {
    full: Arc<str>,
    kind: &'static str,
}

impl From<&'static str> for JobName {
    fn from(kind: &'static str) -> JobName {
        JobName {
            full: kind.into(),
            kind,
        }
    }
}

/// "Opening" and a file, for example.
impl From<(&'static str, &str)> for JobName {
    fn from((kind, what): (&'static str, &str)) -> JobName {
        JobName {
            full: format!("{kind} {what}").into(),
            kind,
        }
    }
}

/// One that says nothing of its kind.
impl From<&String> for JobName {
    fn from(full: &String) -> JobName {
        JobName {
            full: full.as_str().into(),
            kind: "other work",
        }
    }
}

/// What the workers did for a while.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Worked {
    /// How long they were at each kind of work, all of them together, the longest first.
    pub kinds: Vec<(&'static str, Duration)>,
    /// How many pieces of work wait for a worker now.
    pub waiting: usize,
    /// How many jobs wait until there is memory for them.
    pub no_room: usize,
}

/// What one worker is at, since when, and what it did before that nobody asked for yet.
#[derive(Default)]
struct Hands {
    now: Option<(&'static str, Instant)>,
    did: Vec<(&'static str, Duration)>,
}

impl Hands {
    /// Goes on with something else, or with the same, and counts what it was at until now.
    fn turn_to(&mut self, next: Option<&'static str>) {
        let now = Instant::now();
        if let Some((kind, since)) = self.now {
            let took = now - since;
            match self.did.iter_mut().find(|d| d.0 == kind) {
                Some(d) => d.1 += took,
                None => self.did.push((kind, took)),
            }
        }
        self.now = next.map(|kind| (kind, now));
    }
}

/// The workers. Copies are the same workers.
#[derive(Clone)]
pub struct Jobs(Arc<Shared>);

struct Shared {
    todo: Mutex<Todo>,
    more: Condvar,
    /// For the worker that takes only what is for the window, and the one that also takes what is under the hand.
    first: [Condvar; 2],
    ended: Condvar,
    threads: usize,
    /// Each worker's own, so they don't wait for each other.
    hands: Vec<Mutex<Hands>>,
    budget: Budget,
}

#[derive(Default)]
struct Todo {
    waiting: [Line; 5],           // by urgency
    all: BTreeMap<u64, Arc<Job>>, // waiting or running
    next: u64,
    over: bool,
}

type Work = Box<dyn FnOnce(&Arc<Job>) + Send>;
type Waiting = (Arc<Job>, Work);

/// What waits at one urgency. Those that need no memory of their own never wait behind one that has to wait for it.
#[derive(Default)]
struct Line {
    free: VecDeque<(i64, Waiting)>,
    /// Those that ask for a share of the memory first.
    asking: VecDeque<(i64, Waiting)>,
    /// The places at the front and at the back that were given last.
    ends: [i64; 2],
}

impl Line {
    fn push_back(&mut self, one: Waiting) {
        self.ends[1] += 1;
        let at = self.ends[1];
        let line = if one.0.asks > 0 {
            &mut self.asking
        } else {
            &mut self.free
        };
        line.push_back((at, one));
    }

    /// For what needs no share, or has it already.
    fn push_front(&mut self, one: Waiting) {
        self.ends[0] -= 1;
        self.free.push_front((self.ends[0], one));
    }

    /// The first that can begin. Once one was refused its share (`refused`), no later one gets any before it, or a big one
    /// would wait for as long as small ones come.
    fn take(&mut self, budget: &Budget, refused: &mut bool) -> Option<Waiting> {
        let free = self.free.front().map(|(at, _)| *at);
        let asks = self
            .asking
            .front()
            .filter(|(at, _)| !*refused && free.is_none_or(|free| *at < free));
        if let Some((_, (job, _))) = asks {
            // One that asks for more than there ever is begins when nobody else has any, and is told by `needs`.
            match budget.take(job.asks.min(budget.most())) {
                Ok(share) => {
                    *lock(&job.share) = Some(share);
                    return self.asking.pop_front().map(|(_, one)| one);
                }
                Err(NoRoom(_)) => *refused = true,
            }
        }
        self.free.pop_front().map(|(_, one)| one)
    }

    /// Whether one of them could begin now.
    fn ready(&self, budget: &Budget) -> bool {
        !self.free.is_empty() || (!self.asking.is_empty() && !self.waits_for_room(budget))
    }

    fn waits_for_room(&self, budget: &Budget) -> bool {
        let first = self.asking.front();
        first.is_some_and(|(_, (job, _))| budget.shares() + job.asks.min(budget.most()) > budget.most())
    }
}

/// One piece of long work, as its worker and the window see it.
pub struct Job {
    pub name: Arc<str>,
    kind: &'static str,
    /// Must be finished once started, such as saving: closing waits for it.
    pub must: bool,
    urgency: AtomicU8,
    key: Arc<str>,
    began: Instant,
    stop: AtomicBool,
    until: OnceLock<Instant>,
    /// Of the pieces that were shared out last: how many are done, and how many there are.
    did: AtomicUsize,
    of: AtomicUsize,
    /// The memory it said it will hold, and what it was given.
    asks: u64,
    share: Mutex<Option<Share>>,
    workers: Jobs,
}

impl Urgency {
    pub const ALL: [Urgency; 5] = [
        Urgency::Window,
        Urgency::Hand,
        Urgency::View,
        Urgency::Panel,
        Urgency::Ahead,
    ];
}

impl Job {
    /// One that runs in the thread it is asked in, for small things that a worker's job is needed for.
    pub fn here(name: &'static str, budget: &Budget) -> Arc<Job> {
        Jobs::idle(1, budget).job("", name.into(), Urgency::Window, false, 0)
    }

    pub fn urgency(&self) -> Urgency {
        Urgency::ALL[usize::from(self.urgency.load(Ordering::Relaxed))]
    }

    /// Fails once the job is to stop. Ask often: after each step that takes a few milliseconds.
    pub fn check(&self) -> Result<()> {
        if self.stopped() {
            bail!("stopped");
        }
        Ok(())
    }

    /// For work that isn't shared out: how much of it is done, from 0 to 1. Fails once the job is to stop.
    pub fn is_at(&self, part: f32) -> Result<()> {
        self.did.store((part * 1000.0) as usize, Ordering::Relaxed);
        self.of.store(1000, Ordering::Relaxed);
        self.check()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Stops it then, if it is not over by then. Only the first time counts.
    pub fn stop_at(&self, when: Instant) {
        let _ = self.until.set(when);
    }

    /// Whether it was told when to stop.
    pub fn limited(&self) -> bool {
        self.until.get().is_some()
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.until.get().is_some_and(|when| Instant::now() >= *when)
    }

    pub fn since(&self) -> Duration {
        self.began.elapsed()
    }

    /// How much of the step it is at is done, from 0 to 1, if it knows.
    pub fn progress(&self) -> Option<f32> {
        let of = self.of.load(Ordering::Relaxed);
        (of > 1).then(|| (self.did.load(Ordering::Relaxed) as f32 / of as f32).min(1.0))
    }

    /// To be asked before the job holds this many bytes at once, when that is more than it asked for at the start. It never
    /// waits: when there is no room now, the error is a [`NoRoom`], and the job has to end and ask for that much at the start.
    /// More than there ever is is refused in words. There is none either for a job that asked for nothing, while one that is as
    /// urgent waits for room: that would wait for as long as such jobs come.
    pub fn needs(&self, bytes: u64) -> Result<()> {
        let budget = &self.workers.0.budget;
        budget.may(bytes)?;
        if bytes > 0 && lock(&self.share).is_none() && self.others_wait_for_room() {
            return Err(NoRoom(bytes).into());
        }
        let mut share = lock(&self.share);
        match &mut *share {
            Some(share) => share.grow(bytes)?,
            None => *share = Some(budget.take(bytes)?),
        }
        Ok(())
    }

    /// Whether one that is as urgent waits for memory.
    fn others_wait_for_room(&self) -> bool {
        let todo = lock(&self.workers.0.todo);
        let mut before = todo.waiting[..=self.urgency() as usize].iter();
        before.any(|line| line.waits_for_room(&self.workers.0.budget))
    }

    /// Does `count` pieces of this job on all threads that are free, and gives what came of them in their order. This thread
    /// does pieces too, and nothing else until all are done, so no two jobs can wait for each other. A piece should take a
    /// few milliseconds: a stop, and more urgent work, wait for one.
    pub fn share<T: Send + 'static>(
        self: &Arc<Self>,
        count: usize,
        piece: impl Fn(usize) -> Result<T> + Send + Sync + 'static,
    ) -> Result<Vec<T>> {
        self.share_among(self.workers.0.threads, count, piece)
    }

    /// The same for pieces that hold about so many bytes `each` while they are done. A share of the budget is taken for those that
    /// are done at once, a quarter of all at most. Where there is less room, fewer threads do them, and one always does. It is
    /// one too while a job that is as urgent waits for room, or that would wait for as long as such pieces come.
    pub fn share_holding<T: Send + 'static>(
        self: &Arc<Self>,
        each: u64,
        count: usize,
        piece: impl Fn(usize) -> Result<T> + Send + Sync + 'static,
    ) -> Result<Vec<T>> {
        let budget = self.workers.budget();
        let most = usize::try_from(budget.most() / 4 / each.max(1)).unwrap_or(usize::MAX);
        let mut threads = most.min(self.workers.0.threads).min(count);
        if threads > 1 && self.others_wait_for_room() {
            threads = 1;
        }
        let mut share = None;
        while threads > 1 && share.is_none() {
            share = budget.take(threads as u64 * each).ok();
            if share.is_none() {
                threads /= 2;
            }
        }
        let did = self.share_among(threads.max(1), count, piece);
        if share.take().is_some() {
            self.workers.look_again();
        }
        did
    }

    fn share_among<T: Send + 'static>(
        self: &Arc<Self>,
        threads: usize,
        count: usize,
        piece: impl Fn(usize) -> Result<T> + Send + Sync + 'static,
    ) -> Result<Vec<T>> {
        self.did.store(0, Ordering::Relaxed);
        self.of.store(count, Ordering::Relaxed);
        let helpers = (threads - 1).min(count.saturating_sub(1));
        if helpers == 0 {
            let one = |i| {
                self.check()?;
                let did = piece(i);
                self.did.fetch_add(1, Ordering::Relaxed);
                did
            };
            return (0..count).map(one).collect();
        }
        let pieces = Arc::new(Pieces {
            next: AtomicUsize::new(0),
            count,
            piece,
            done: Mutex::new(Done {
                all: (0..count).map(|_| None).collect(),
                working: 0,
                wrong: None,
            }),
            idle: Condvar::new(),
        });
        for _ in 0..helpers {
            self.help(pieces.clone());
        }
        while pieces.one(self) {}
        let mut done = lock(&pieces.done);
        while done.working > 0 {
            done = pieces.idle.wait(done).unwrap_or_else(PoisonError::into_inner);
        }
        if let Some((_, e)) = done.wrong.take() {
            return Err(e);
        }
        self.check()?;
        Ok(done.all.iter_mut().map(|t| t.take().expect("all were done")).collect())
    }

    /// Has another thread do pieces, before what waits at the same urgency. After each piece it sees whether something more
    /// urgent waits.
    fn help<T: Send + 'static, F: Fn(usize) -> Result<T> + Send + Sync + 'static>(
        self: &Arc<Self>,
        pieces: Arc<Pieces<T, F>>,
    ) {
        let work: Work = Box::new(move |job| {
            while pieces.one(job) {
                if job.workers.more_urgent(job.urgency()) {
                    return job.help(pieces);
                }
            }
        });
        let urgency = self.urgency();
        let mut todo = lock(&self.workers.0.todo);
        todo.waiting[urgency as usize].push_front((self.clone(), work));
        drop(todo);
        self.workers.0.call(urgency);
    }
}

struct Pieces<T, F> {
    next: AtomicUsize,
    count: usize,
    piece: F,
    done: Mutex<Done<T>>,
    idle: Condvar,
}

struct Done<T> {
    all: Vec<Option<T>>,
    working: usize,
    /// Of several that fail, the first counts, so the reason is always the same.
    wrong: Option<(usize, anyhow::Error)>,
}

impl<T, F: Fn(usize) -> Result<T>> Pieces<T, F> {
    /// Does one that is left, if there is any.
    fn one(&self, job: &Job) -> bool {
        // Counted as working before it is taken, so whoever waits can't miss it.
        lock(&self.done).working += 1;
        let i = self.next.fetch_add(1, Ordering::Relaxed);
        let did = (i < self.count).then(|| {
            job.check()?;
            let did = catch_unwind(AssertUnwindSafe(|| (self.piece)(i)));
            did.unwrap_or_else(|_| Err(broke(&job.name)))
        });
        let mut done = lock(&self.done);
        done.working -= 1;
        let goes_on = match did {
            None => false,
            Some(Ok(t)) => {
                job.did.fetch_add(1, Ordering::Relaxed);
                done.all[i] = Some(t);
                true
            }
            Some(Err(e)) => {
                if done.wrong.as_ref().is_none_or(|(first, _)| i < *first) {
                    done.wrong = Some((i, e));
                }
                self.next.store(self.count, Ordering::Relaxed); // the rest is of no use
                false
            }
        };
        if done.working == 0 {
            self.idle.notify_all();
        }
        goes_on
    }
}

fn broke(name: &str) -> anyhow::Error {
    anyhow!("something in {name} broke")
}

impl Jobs {
    /// This many workers for everything, one more that only takes what is under the hand or for the window, and one for the
    /// window alone. So neither waits for something less urgent to end.
    pub fn new(threads: usize, budget: &Budget) -> Jobs {
        let threads = threads.max(1);
        let jobs = Jobs::idle(threads, budget);
        let only = [Urgency::Window, Urgency::Hand];
        for (i, least) in only.into_iter().chain((0..threads).map(|_| Urgency::Ahead)).enumerate() {
            let shared = jobs.0.clone();
            std::thread::spawn(move || work(&shared, least, &shared.hands[i]));
        }
        jobs
    }

    /// Before it has threads.
    fn idle(threads: usize, budget: &Budget) -> Jobs {
        Jobs(Arc::new(Shared {
            todo: Mutex::default(),
            more: Condvar::new(),
            first: Default::default(),
            ended: Condvar::new(),
            threads,
            hands: (0..threads + 2).map(|_| Mutex::default()).collect(),
            budget: budget.clone(),
        }))
    }

    /// Does `work` in any case, though nobody waits for it.
    pub fn must<T: 'static>(
        &self,
        name: impl Into<JobName>,
        work: impl FnOnce(&Arc<Job>) -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) {
        self.add("", name.into(), Urgency::Hand, true, 0, work, after);
    }

    /// Does `work` when a thread is free, then calls `after` with what came of it, unless the job was stopped. A job of the
    /// same key that is not done yet is stopped: this one replaces it. An empty key replaces nothing.
    pub fn start<T: 'static>(
        &self,
        key: &str,
        name: impl Into<JobName>,
        urgency: Urgency,
        work: impl FnOnce(&Arc<Job>) -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) -> Arc<Job> {
        self.add(key, name.into(), urgency, false, 0, work, after)
    }

    /// The same for a job that will hold `asks` bytes at once. It doesn't begin before there is room for them. What it puts in
    /// blocks doesn't count.
    pub fn start_asking<T: 'static>(
        &self,
        asks: u64,
        name: impl Into<JobName>,
        urgency: Urgency,
        work: impl FnOnce(&Arc<Job>) -> Result<T> + Send + 'static,
    ) -> Arc<Job> {
        self.add("", name.into(), urgency, false, asks, work, |_| {})
    }

    /// The memory jobs get their shares from. Call [`Jobs::look_again`] when it was made bigger.
    pub fn budget(&self) -> &Budget {
        &self.0.budget
    }

    fn job(&self, key: &str, name: JobName, urgency: Urgency, must: bool, asks: u64) -> Arc<Job> {
        Arc::new(Job {
            name: name.full,
            kind: name.kind,
            must,
            urgency: AtomicU8::new(urgency as u8),
            key: key.into(),
            began: Instant::now(),
            stop: AtomicBool::new(false),
            until: OnceLock::new(),
            did: AtomicUsize::new(0),
            of: AtomicUsize::new(0),
            asks,
            share: Mutex::new(None),
            workers: self.clone(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn add<T: 'static>(
        &self,
        key: &str,
        name: JobName,
        urgency: Urgency,
        must: bool,
        asks: u64,
        work: impl FnOnce(&Arc<Job>) -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) -> Arc<Job> {
        let job = self.job(key, name, urgency, must, asks);
        let mut todo = lock(&self.0.todo);
        let number = todo.next;
        todo.next += 1;
        let workers = self.clone();
        let all: Work = Box::new(move |job| {
            if job.check().is_ok() {
                let did = catch_unwind(AssertUnwindSafe(|| work(job)));
                let did = did.unwrap_or_else(|_| Err(broke(&job.name)));
                if job.check().is_ok() {
                    // whatever breaks in it, the worker lives and the job ends
                    let _ = catch_unwind(AssertUnwindSafe(|| after(did)));
                }
            }
            workers.ended(number, job);
        });
        if todo.over {
            drop(todo);
            if must {
                all(&job); // nobody else is left to do it
            }
            return job;
        }
        if !key.is_empty() {
            let same = todo.all.values().filter(|j| !j.must && *j.key == *key);
            same.for_each(|j| j.stop());
        }
        todo.all.insert(number, job.clone());
        let line = &mut todo.waiting[urgency as usize];
        match must {
            true => line.push_front((job.clone(), all)), // a save comes before everything else
            false => line.push_back((job.clone(), all)),
        }
        drop(todo);
        self.0.call(urgency);
        job
    }

    fn ended(&self, number: u64, job: &Job) {
        let share = lock(&job.share).take();
        let mut todo = lock(&self.0.todo);
        todo.all.remove(&number);
        if share.is_some() {
            drop(share);
            self.look_for_room(&todo);
        }
        if todo.over {
            self.0.ended.notify_all();
        }
    }

    /// Has the workers see whether one that waits for memory can begin now.
    pub fn look_again(&self) {
        self.look_for_room(&lock(&self.0.todo));
    }

    fn look_for_room(&self, todo: &Todo) {
        if todo.waiting.iter().any(|line| !line.asking.is_empty()) {
            self.0.more.notify_all();
            self.0.first.iter().for_each(Condvar::notify_all);
        }
    }

    /// Someone waits for these more than was thought. Goes through all that wait, so for many jobs in one call.
    pub fn hurry(&self, jobs: &[Arc<Job>], urgency: Urgency) {
        let mut todo = lock(&self.0.todo);
        let slower = jobs.iter().filter(|job| job.urgency() > urgency);
        let these: HashSet<*const Job> = slower.map(Arc::as_ptr).collect();
        if these.is_empty() {
            return;
        }
        let mut its = vec![];
        for line in &mut todo.waiting[urgency as usize + 1..] {
            let mut here = vec![];
            for some in [&mut line.free, &mut line.asking] {
                let (go, stay) = std::mem::take(some)
                    .into_iter()
                    .partition::<Vec<_>, _>(|(_, (job, _))| these.contains(&Arc::as_ptr(job)));
                *some = stay.into();
                here.extend(go);
            }
            here.sort_unstable_by_key(|(at, _)| *at);
            its.extend(here.into_iter().map(|(_, one)| one));
        }
        jobs.iter().for_each(|job| {
            job.urgency.fetch_min(urgency as u8, Ordering::Relaxed);
        });
        let many = its.len();
        its.into_iter()
            .for_each(|one| todo.waiting[urgency as usize].push_back(one));
        drop(todo);
        (0..many).for_each(|_| self.0.call(urgency));
    }

    /// Stops the job of this key. False when there is none.
    pub fn stop(&self, key: &str) -> bool {
        let todo = lock(&self.0.todo);
        let job = todo.all.values().find(|job| *job.key == *key && !job.stopped());
        job.inspect(|job| job.stop()).is_some()
    }

    /// Whether it was ended. Nothing new begins then.
    pub fn over(&self) -> bool {
        lock(&self.0.todo).over
    }

    fn more_urgent(&self, than: Urgency) -> bool {
        let todo = lock(&self.0.todo);
        todo.waiting[..than as usize]
            .iter()
            .any(|line| line.ready(&self.0.budget))
    }

    /// How many work on everything.
    pub fn threads(&self) -> usize {
        self.0.threads
    }

    /// The first few of [`Jobs::now`], also when there are many thousands.
    pub fn oldest(&self, many: usize) -> Vec<Arc<Job>> {
        lock(&self.0.todo).all.values().take(many).cloned().collect()
    }

    /// What is waiting or running now, the oldest first.
    pub fn now(&self) -> Vec<Arc<Job>> {
        lock(&self.0.todo).all.values().cloned().collect()
    }

    /// What the workers did since this was asked last.
    pub fn worked(&self) -> Worked {
        let mut kinds: Vec<(&'static str, Duration)> = vec![];
        for hands in &self.0.hands {
            let mut hands = lock(hands);
            let now = hands.now.map(|(kind, _)| kind);
            hands.turn_to(now);
            for (kind, took) in std::mem::take(&mut hands.did) {
                match kinds.iter_mut().find(|k| k.0 == kind) {
                    Some(k) => k.1 += took,
                    None => kinds.push((kind, took)),
                }
            }
        }
        kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
        let todo = lock(&self.0.todo);
        let count = |line: &Line| line.free.len() + line.asking.len();
        let full = |line: &&Line| line.waits_for_room(&self.0.budget);
        Worked {
            kinds,
            waiting: todo.waiting.iter().map(count).sum(),
            no_room: todo.waiting.iter().filter(full).map(|line| line.asking.len()).sum(),
        }
    }

    /// Stops everything, but for what must be finished: that is waited for, so not on the window's thread.
    pub fn end(&self) {
        let mut todo = lock(&self.0.todo);
        todo.all.values().filter(|j| !j.must).for_each(|j| j.stop());
        todo.over = true;
        self.0.more.notify_all();
        self.0.first.iter().for_each(Condvar::notify_all);
        while todo.all.values().any(|j| j.must) {
            todo = self.0.ended.wait(todo).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Shared {
    fn call(&self, urgency: Urgency) {
        self.more.notify_one();
        self.first.iter().skip(urgency as usize).for_each(Condvar::notify_one);
    }
}

fn work(shared: &Shared, least: Urgency, hands: &Mutex<Hands>) {
    let more = shared.first.get(least as usize).unwrap_or(&shared.more);
    loop {
        let mut todo = lock(&shared.todo);
        let (job, work) = loop {
            let mut refused = false;
            let mut lines = todo.waiting[..=least as usize].iter_mut();
            if let Some(next) = lines.find_map(|line| line.take(&shared.budget, &mut refused)) {
                break next;
            }
            if todo.over {
                return;
            }
            todo = more.wait(todo).unwrap_or_else(PoisonError::into_inner);
        };
        drop(todo);
        lock(hands).turn_to(Some(job.kind));
        work(&job);
        lock(hands).turn_to(None);
    }
}

/// Takes a lock, also after a thread broke while it held it: what is kept under ours is whole at every step.
fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}
