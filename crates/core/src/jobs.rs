// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use orrastra_scene::Name;

use crate::lock;

/// Long work, done by a few threads beside the window.
#[derive(Clone)]
pub struct Jobs(Arc<Shared>);

struct Shared {
    todo: Mutex<Todo>,
    more: Condvar,
}

#[derive(Default)]
struct Todo {
    waiting: VecDeque<(Arc<Job>, Work)>,
    all: Vec<Arc<Job>>, // waiting or running
    over: bool,
}

type Work = Box<dyn FnOnce(&Job) + Send>;

/// One piece of long work, as its worker and the window see it.
pub struct Job {
    pub name: Name,
    /// Must be finished once started, such as saving: closing waits for it.
    pub must: bool,
    key: Name,
    began: Instant,
    stop: AtomicBool,
    done: AtomicU32, // thousandths
}

impl Job {
    /// Fails once the job is to stop. Ask often: after each step that takes a few milliseconds.
    pub fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Relaxed) {
            bail!("stopped");
        }
        Ok(())
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn progress(&self, done: f32) {
        self.done.store((done * 1000.0) as u32, Ordering::Relaxed);
    }

    /// How much is done, 0 to 1, where the job knows.
    pub fn done(&self) -> Option<f32> {
        match self.done.load(Ordering::Relaxed) {
            0 => None,
            d => Some(d as f32 / 1000.0),
        }
    }

    pub fn since(&self) -> Duration {
        self.began.elapsed()
    }
}

impl Jobs {
    pub fn new(threads: usize) -> Jobs {
        let jobs = Jobs(Arc::new(Shared {
            todo: Mutex::default(),
            more: Condvar::new(),
        }));
        for _ in 0..threads.max(1) {
            let shared = jobs.0.clone();
            std::thread::spawn(move || work(&shared));
        }
        jobs
    }

    /// Does `work` in any case, though nobody waits for it.
    pub fn must<T: 'static>(
        &self,
        name: &str,
        work: impl FnOnce(&Job) -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) {
        self.add("", name, true, work, after);
    }

    /// Does `work` when a thread is free, then calls `after` with what came of it, unless the job was stopped. A job of the
    /// same key that is not done yet is stopped: this one replaces it.
    pub fn start<T: 'static>(
        &self,
        key: &str,
        name: &str,
        work: impl FnOnce(&Job) -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) -> Arc<Job> {
        self.add(key, name, false, work, after)
    }

    fn add<T: 'static>(
        &self,
        key: &str,
        name: &str,
        must: bool,
        work: impl FnOnce(&Job) -> Result<T> + Send + 'static,
        after: impl FnOnce(Result<T>) + Send + 'static,
    ) -> Arc<Job> {
        let job = Arc::new(Job {
            name: name.into(),
            must,
            key: key.into(),
            began: Instant::now(),
            stop: AtomicBool::new(false),
            done: AtomicU32::new(0),
        });
        let all: Work = Box::new(move |job| {
            if job.check().is_err() {
                return;
            }
            let did = catch_unwind(AssertUnwindSafe(|| work(job)));
            let did = did.unwrap_or_else(|_| Err(anyhow!("something in {} broke", job.name)));
            if job.check().is_ok() {
                after(did);
            }
        });
        let mut todo = lock(&self.0.todo);
        if todo.over {
            drop(todo);
            if must {
                all(&job); // nobody else is left to do it
            }
            return job;
        }
        todo.all
            .iter()
            .filter(|j| !j.must && *j.key == *key)
            .for_each(|j| j.stop());
        todo.all.push(job.clone());
        match must {
            true => todo.waiting.push_front((job.clone(), all)), // a save comes before everything else
            false => todo.waiting.push_back((job.clone(), all)),
        }
        drop(todo);
        self.0.more.notify_one();
        job
    }

    /// What is waiting or running now.
    pub fn now(&self) -> Vec<Arc<Job>> {
        lock(&self.0.todo).all.clone()
    }

    /// Stops everything, but for what must be finished: that is waited for, so not on the window's thread.
    pub fn end(&self) {
        let mut todo = lock(&self.0.todo);
        todo.all.iter().filter(|j| !j.must).for_each(|j| j.stop());
        todo.over = true;
        self.0.more.notify_all();
        while todo.all.iter().any(|j| j.must) {
            todo = self.0.more.wait(todo).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

fn work(shared: &Shared) {
    loop {
        let mut todo = lock(&shared.todo);
        let (job, work) = loop {
            if let Some(next) = todo.waiting.pop_front() {
                break next;
            }
            if todo.over {
                return;
            }
            todo = shared.more.wait(todo).unwrap_or_else(PoisonError::into_inner);
        };
        drop(todo);
        work(&job);
        let mut todo = lock(&shared.todo);
        todo.all.retain(|j| !Arc::ptr_eq(j, &job));
        if todo.over {
            shared.more.notify_all();
        }
    }
}
