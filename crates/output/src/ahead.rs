// SPDX-License-Identifier: GPL-3.0-or-later
//! What a picture is of, worked out on threads of its own, so the next one comes while this one is traced. A frame of a simulation that
//! is not there yet is waited for: the desk has it made, as it does for a window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use orrastra_core::{Desk, Final, Job, Urgency};
use orrastra_nodes::camera::{self, Shot};
use orrastra_nodes::{Data, Want, Wrong};
use orrastra_render::Subject;
use orrastra_scene::{Name, Scene, Time};
use orrastra_view::{Parts, Surfaces};

/// A frame that is worked out.
pub struct Ready {
    pub subject: Subject,
    /// Objects that could not be, and why, in words.
    pub wrong: Vec<String>,
    /// The camera at this frame with its name. None when it is seen from somewhere else.
    pub shot: Option<(Shot, Name)>,
}

/// What took long to get ready of large geometry and of shapes that are drawn as a mesh. The next frame takes from it what is the same there.
pub type Meshes = Arc<Mutex<Arc<Surfaces>>>;

/// A frame on its way. It is given up when this is dropped.
pub struct Coming {
    pub frame: i64,
    from: Receiver<Result<Ready>>,
    over: Arc<AtomicBool>,
    waits: Arc<AtomicBool>,
}

impl Coming {
    /// Begins it. `turn` keeps what two frames want apart: there are never more than two.
    pub fn begin(desk: &Desk, one: &Arc<Final>, frame: i64, turn: usize, meshes: &Meshes) -> Coming {
        let (to, from) = channel();
        let over = Arc::<AtomicBool>::default();
        let waits = Arc::<AtomicBool>::default();
        let (desk, one, mine, waiting) = (desk.clone(), one.clone(), over.clone(), waits.clone());
        let meshes = meshes.clone();
        std::thread::spawn(move || {
            let who = ["final", "final after"][turn % 2];
            desk.go_to(frame as f64);
            // the frame before is worked out by now, so what a script changes is for this one
            let fails = desk.run_with_final(&one, "frame");
            let mut did = work_out(&desk, &one, frame, who, &mine, &waiting, &meshes);
            if let Ok(ready) = &mut did {
                ready
                    .wrong
                    .extend(fails.iter().map(|name| format!("the script {name}, which failed")));
            }
            let _ = to.send(did); // nobody waits any more when it was given up
        });
        Coming {
            frame,
            from,
            over,
            waits,
        }
    }

    /// It, once it is there.
    pub fn look(&self) -> Option<Result<Ready>> {
        match self.from.try_recv() {
            Ok(ready) => Some(ready),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow!("Working out the scene broke"))),
        }
    }

    /// A simulation has to come to this frame first.
    pub fn waits(&self) -> bool {
        self.waits.load(Ordering::Relaxed)
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

fn work_out(
    desk: &Desk,
    one: &Final,
    frame: i64,
    who: &'static str,
    over: &AtomicBool,
    waits: &AtomicBool,
    meshes: &Meshes,
) -> Result<Ready> {
    let state = desk.now();
    let time = Time {
        frame: frame as f64,
        ..desk.time(&state.scene)
    };
    let (engine, version) = (desk.engine(), state.version);
    let camera = match (&one.eye, &one.camera) {
        (Some(_), _) => None,
        (None, Some(camera)) => Some(camera.clone()),
        (None, None) => Some(camera::in_use(&state.scene, time.frame).context("There is no camera at this frame")?),
    };
    let camera = camera.map(|node| Want { node, facts: false });
    let sees = camera.clone();
    engine.want(who, version, &state.scene, time, Urgency::View, move |scene| {
        let parts = Parts::for_renders();
        let mut all = parts.all_wanted(scene, time);
        all.extend(parts.looks(scene, time));
        all.extend(sees);
        all
    });
    let results = loop {
        if over.load(Ordering::Relaxed) {
            bail!("It was given up");
        }
        let results = engine.results(who);
        if results.done && results.version == version && results.time == time {
            let comes = results.wrong.values().any(|w| matches!(w, Wrong::NotMade(_)));
            if !comes {
                break results;
            }
            for run in engine.runs_of(who) {
                if let Some((at, why)) = engine.runs().failure(&run).filter(|(at, _)| *at <= frame) {
                    bail!("The simulation comes no further than frame {}: {why}", at - 1);
                }
            }
            waits.store(true, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    waits.store(false, Ordering::Relaxed);
    let shot = match &camera {
        None => None,
        Some(want) => {
            let cameras = camera::cameras(&state.scene);
            let name = cameras
                .iter()
                .find(|c| *c.id == want.node)
                .map_or(&want.node, |c| c.name);
            let data = results.all.get(want).and_then(|n| n.data.as_ref()?.first());
            let (Some(Data::CameraPath(path)), None) = (data, results.wrong.get(&want.node)) else {
                let why = results
                    .wrong
                    .get(&want.node)
                    .map(|w| in_words(&state.scene, &want.node, w));
                bail!(
                    "The camera {name} can't be worked out. {}",
                    why.flatten().unwrap_or_default()
                );
            };
            let by = camera::carried(&state.scene, &want.node, time);
            Some((path.at(time.frame).carried(&by), name.clone()))
        }
    };
    let mut wrong = wrongs(&state.scene, &results.wrong);
    let (send, made) = channel();
    let (engine, scene) = (engine.clone(), state.scene.clone());
    let known = meshes.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let work = move |job: &Arc<Job>| {
        let bench = engine.bench(job);
        let mut surfaces = known;
        loop {
            let old = Parts::for_renders();
            let parts = Parts::of(&scene, version, time, &results, &surfaces, &old, &bench)?;
            // a view shows what is ready so far, and a render needs all of it
            if !surfaces.lack(&parts, true) {
                return Ok((parts.subject(&scene, &results)?, surfaces));
            }
            surfaces = Arc::new(surfaces.more(&parts, &bench)?);
        }
    };
    let after = move |made| drop(send.send(made));
    desk.jobs().start(who, "Making a picture", Urgency::View, work, after);
    let ((subject, more), surfaces) = made
        .recv()
        .map_err(|_| anyhow!("Working out the scene was stopped"))??;
    *meshes.lock().unwrap_or_else(PoisonError::into_inner) = surfaces;
    wrong.extend(more);
    Ok(Ready { subject, wrong, shot })
}

fn in_words(scene: &Scene, node: &Name, wrong: &Wrong) -> Option<String> {
    match wrong {
        Wrong::Failed(why) => Some(format!("{}: {why}", scene.title(node))),
        Wrong::NotYet(kind) => Some(format!("{}: Orrastra can't work out {kind} yet", scene.title(node))),
        Wrong::Waits(_) | Wrong::NotMade(_) => None,
    }
}

fn wrongs(scene: &Scene, all: &std::collections::HashMap<orrastra_scene::Name, Wrong>) -> Vec<String> {
    let mut all: Vec<String> = all
        .iter()
        .filter_map(|(node, wrong)| in_words(scene, node, wrong))
        .collect();
    all.sort();
    all
}
