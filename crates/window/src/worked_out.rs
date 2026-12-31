// SPDX-License-Identifier: GPL-3.0-or-later
//! What a scene looks like once all of it is worked out, for those who can wait for it: AI programs that look, and things that fall.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use orrastra_core::{Job, Jobs, Urgency};
use orrastra_geometry::Bench;
use orrastra_nodes::{Engine, Results, Time};
use orrastra_scene::Scene;
use orrastra_view::{Parts, Surfaces};

/// Who waits.
#[derive(Clone, Copy)]
pub struct Patient<'a> {
    pub engine: &'a Engine,
    pub jobs: &'a Jobs,
    /// Whose wishes these are, and what the job is called.
    pub who: &'static str,
    pub what: &'static str,
    pub urgency: Urgency,
    /// How long shapes may take that are not worked out yet.
    pub patience: Duration,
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
        self.jobs.start(self.who, self.what, self.urgency, work, after);
        made.recv()?
    }

    /// What is worked out of the scene when all is, or when the patience is over. `known` saves work. Shapes that are drawn as a mesh have at
    /// least a rough one, or the finest if `finer`.
    pub fn parts(
        self,
        scene: &Scene,
        time: Time,
        (mut surfaces, known): (Arc<Surfaces>, Parts),
        finer: bool,
    ) -> Result<(Parts, Arc<Results>)> {
        let ask = |many: bool| {
            let version = VERSION.fetch_add(1, Ordering::Relaxed);
            let wants = move |scene: &_| if many { Parts::wants(scene, time) } else { vec![] };
            self.engine.want(self.who, version, scene, time, self.urgency, wants);
            version
        };
        let (version, began) = (ask(true), Instant::now());
        let results = loop {
            let results = self.engine.results(self.who);
            if results.version == version && (results.done || began.elapsed() > self.patience) {
                break results;
            }
            ensure!(
                began.elapsed() < 2 * self.patience,
                "Orrastra has too much to do to work this out now"
            );
            std::thread::sleep(Duration::from_millis(1));
        };
        let parts_of = |surfaces: &Arc<Surfaces>| {
            let (scene, results, surfaces, known) = (scene.clone(), results.clone(), surfaces.clone(), known.clone());
            self.worked(move |bench| Parts::of(&scene, version, time, &results, &surfaces, &known, bench))
        };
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
