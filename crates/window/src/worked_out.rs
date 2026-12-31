// SPDX-License-Identifier: GPL-3.0-or-later
//! What a scene looks like once all of it is worked out, for those who can wait for it: AI programs that look, and things that fall.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, bail, ensure};
use orrastra_core::{GivenUp, Job, Jobs, Urgency};
use orrastra_geometry::Bench;
use orrastra_nodes::{Engine, Results, Time};
use orrastra_scene::Scene;
use orrastra_view::{Parts, Surfaces};

/// A name nobody else has at the same time. Of two with one name, the later would take the place of the first with the workers and the
/// engine.
pub struct Called(String);

/// Names go back here, as the engine remembers whoever asked it once.
static CALLED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

impl Called {
    pub fn new(what: &str) -> Called {
        let mut all = CALLED.lock().unwrap_or_else(PoisonError::into_inner);
        let mut names = (1u64..).map(|i| format!("{what} {i}"));
        let name = names.find(|name| !all.contains(name)).expect("numbers go on");
        all.insert(name.clone());
        Called(name)
    }
}

impl Drop for Called {
    fn drop(&mut self) {
        CALLED.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.0);
    }
}

/// Who waits.
#[derive(Clone, Copy)]
pub struct Patient<'a> {
    pub engine: &'a Engine,
    pub jobs: &'a Jobs,
    /// Whose wishes these are, and what the job is called.
    pub who: &'a Called,
    pub what: &'static str,
    pub urgency: Urgency,
    /// How long shapes may take that are not worked out yet.
    pub patience: Duration,
    /// Turns true when nobody needs it any more.
    pub given_up: &'a GivenUp,
}

/// Newer than any version of a window's scene, so that nobody takes one for the other.
static VERSION: AtomicU64 = AtomicU64::new(1 << 60);

impl Patient<'_> {
    /// Does something with shapes in a job, and waits for it.
    pub fn worked<T: Send + 'static>(self, what: impl FnOnce(&Bench) -> Result<T> + Send + 'static) -> Result<T> {
        let (send, made) = channel();
        let after = move |made| drop(send.send(made));
        let engine = self.engine.clone();
        let work = move |job: &Arc<Job>| what(&engine.bench(job));
        let job = self.jobs.start(&self.who.0, self.what, self.urgency, work, after);
        loop {
            match made.recv_timeout(Duration::from_millis(10)) {
                Ok(made) => return made,
                Err(RecvTimeoutError::Timeout) if !self.is_given_up() => {}
                Err(_) => {
                    job.stop();
                    bail!("{} was stopped", self.what);
                }
            }
        }
    }

    fn is_given_up(&self) -> bool {
        (self.given_up)()
    }

    /// What is worked out of the scene when all is, or when the patience is over. `known` saves work. Shapes that are drawn as a mesh have at
    /// least a rough one, or the finest if `finer`.
    pub fn parts(
        self,
        scene: &Scene,
        time: Time,
        (surfaces, known): (Arc<Surfaces>, Parts),
        finer: bool,
    ) -> Result<(Parts, Arc<Results>)> {
        let ask = |many: bool| {
            let version = VERSION.fetch_add(1, Ordering::Relaxed);
            let wants = move |scene: &_| if many { Parts::wants(scene, time) } else { vec![] };
            self.engine.want(&self.who.0, version, scene, time, self.urgency, wants);
            version
        };
        let (version, began) = (ask(true), Instant::now());
        let results = loop {
            let results = self.engine.results(&self.who.0);
            if results.version == version && (results.done || began.elapsed() > self.patience) {
                break results;
            }
            ensure!(
                began.elapsed() < 2 * self.patience,
                "Orrastra has too much to do to work this out now"
            );
            if self.is_given_up() {
                ask(false);
                bail!("{} was stopped", self.what);
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let parts_of = |surfaces: &Arc<Surfaces>| {
            let (scene, results, surfaces, known) = (scene.clone(), results.clone(), surfaces.clone(), known.clone());
            self.worked(move |bench| Parts::of(&scene, version, time, &results, &surfaces, &known, bench))
        };
        let mut surfaces = Arc::new(surfaces.exact());
        let mut parts = parts_of(&surfaces);
        ask(false); // nobody needs to hold them any longer
        // some shapes are drawn as a mesh, which gets finer step by step. Out of time, a rough one will do
        while let Ok(rough) = &parts
            && surfaces.lack(rough, finer)
            && began.elapsed() < self.patience
        {
            let (old, of) = (surfaces.clone(), rough.clone());
            surfaces = Arc::new(self.worked(move |bench| old.more(&of, bench))?);
            parts = parts_of(&surfaces);
        }
        Ok((parts?, results))
    }
}
