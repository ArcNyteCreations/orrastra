// SPDX-License-Identifier: GPL-3.0-or-later
//! Long work, done by a few threads beside the window. What is under the hand goes first, and a big job is shared out: its
//! pieces are done by whoever is free.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};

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
}

#[derive(Default)]
struct Todo {
    waiting: [VecDeque<(Arc<Job>, Work)>; 5], // by urgency
    all: BTreeMap<u64, Arc<Job>>,             // waiting or running
    next: u64,
    over: bool,
}

type Work = Box<dyn FnOnce(&Arc<Job>) + Send>;

/// One piece of long work, as its worker and the window see it.
pub struct Job {
    pub name: Arc<str>,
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

    /// Does `count` pieces of this job on all threads that are free, and gives what came of them in their order. This thread
    /// does pieces too, and nothing else until all are done, so no two jobs can wait for each other. A piece should take a
    /// few milliseconds: a stop, and more urgent work, wait for one.
    pub fn share<T: Send + 'static>(
        self: &Arc<Self>,
        count: usize,
        piece: impl Fn(usize) -> Result<T> + Send + Sync + 'static,
    ) -> Result<Vec<T>> {
        self.did.store(0, Ordering::Relaxed);
        self.of.store(count, Ordering::Relaxed);
        let helpers = (self.workers.0.threads - 1).min(count.saturating_sub(1));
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
    pub fn new(threads: usize) -> Jobs {
        let threads = threads.max(1);
        let jobs = Jobs(Arc::new(Shared {
            todo: Mutex::default(),
            more: Condvar::new(),
            first: Default::default(),
            ended: Condvar::new(),
            threads,
        }));
        let only = [Urgency::Window, Urgency::Hand];
        for least in only.into_iter().chain((0..threads).map(|_| Urgency::Ahead)) {
            let shared = jobs.0.clone();
            std::thread::spawn(move || work(&shared, least));
        }
        jobs
    }

    /// Does `work` in any case, though nobody waits for it.
    pub fn must<T: 'static>(
        &self,
        name: &str,
        work: impl FnOnce(&Arc<Job>) -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) {
        self.add("", name, Urgency::Hand, true, work, after);
    }

    /// Does `work` when a thread is free, then calls `after` with what came of it, unless the job was stopped. A job of the
    /// same key that is not done yet is stopped: this one replaces it. An empty key replaces nothing.
    pub fn start<T: 'static>(
        &self,
        key: &str,
        name: &str,
        urgency: Urgency,
        work: impl FnOnce(&Arc<Job>) -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) -> Arc<Job> {
        self.add(key, name, urgency, false, work, after)
    }

    fn add<T: 'static>(
        &self,
        key: &str,
        name: &str,
        urgency: Urgency,
        must: bool,
        work: impl FnOnce(&Arc<Job>) -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) -> Arc<Job> {
        let job = Arc::new(Job {
            name: name.into(),
            must,
            urgency: AtomicU8::new(urgency as u8),
            key: key.into(),
            began: Instant::now(),
            stop: AtomicBool::new(false),
            until: OnceLock::new(),
            did: AtomicUsize::new(0),
            of: AtomicUsize::new(0),
            workers: self.clone(),
        });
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
            workers.ended(number);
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

    fn ended(&self, number: u64) {
        let mut todo = lock(&self.0.todo);
        todo.all.remove(&number);
        if todo.over {
            self.0.ended.notify_all();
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
        let mut its = VecDeque::new();
        for line in &mut todo.waiting[urgency as usize + 1..] {
            for one in std::mem::take(line) {
                let to = if these.contains(&Arc::as_ptr(&one.0)) {
                    &mut its
                } else {
                    &mut *line
                };
                to.push_back(one);
            }
        }
        jobs.iter().for_each(|job| {
            job.urgency.fetch_min(urgency as u8, Ordering::Relaxed);
        });
        let many = its.len();
        todo.waiting[urgency as usize].append(&mut its);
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
        todo.waiting[..than as usize].iter().any(|line| !line.is_empty())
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

fn work(shared: &Shared, least: Urgency) {
    let more = shared.first.get(least as usize).unwrap_or(&shared.more);
    loop {
        let mut todo = lock(&shared.todo);
        let (job, work) = loop {
            if let Some(next) = todo.waiting[..=least as usize].iter_mut().find_map(VecDeque::pop_front) {
                break next;
            }
            if todo.over {
                return;
            }
            todo = more.wait(todo).unwrap_or_else(PoisonError::into_inner);
        };
        drop(todo);
        work(&job);
    }
}

/// Takes a lock, also after a thread broke while it held it: what is kept under ours is whole at every step.
fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}
