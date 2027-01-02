// SPDX-License-Identifier: GPL-3.0-or-later
//! What a picture is of, worked out on threads of its own, so the next one comes while this one is traced. A frame of a simulation that
//! is not there yet is waited for: the desk has it made, as it does for a window.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::passes::Names;
use anyhow::{Context, Result, anyhow, bail};
use orrastra_core::{Desk, Final, Job, State, Urgency};
use orrastra_nodes::camera::{self, Shot};
use orrastra_nodes::{Data, Results, Want, Wrong};
use orrastra_render::Subject;
use orrastra_scene::{Name, Scene, Time};
use orrastra_view::{Parts, Shutter, Surfaces};

/// A frame that is worked out.
pub struct Ready {
    pub subject: Subject,
    pub names: Arc<Names>,
    /// Objects that could not be, and why, in words.
    pub wrong: Vec<String>,
    /// The camera at this frame with its name. None when it is seen from somewhere else.
    pub shot: Option<(Shot, Name)>,
    /// When the picture gets its light, and the camera at moments evenly apart meanwhile, or none when it stands still. None when nothing is to blur.
    pub shutter: Option<(Shutter, Vec<Shot>)>,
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

/// All that a picture of this moment needs, once it is worked out.
fn results_at(
    desk: &Desk,
    state: &State,
    who: &'static str,
    time: Time,
    sees: Option<Want>,
    over: &AtomicBool,
    waits: &AtomicBool,
) -> Result<Arc<Results>> {
    let (engine, version) = (desk.engine(), state.version);
    engine.want(who, version, &state.scene, time, Urgency::View, move |scene| {
        let parts = Parts::for_renders();
        let mut all = parts.all_wanted(scene, time);
        all.extend(parts.looks(scene, time));
        all.extend(sees);
        all
    });
    loop {
        if over.load(Ordering::Relaxed) {
            bail!("It was given up");
        }
        let results = engine.results(who);
        if results.done && results.version == version && results.time == time {
            let comes = results.wrong.values().any(|w| matches!(w, Wrong::NotMade(_)));
            if !comes {
                waits.store(false, Ordering::Relaxed);
                return Ok(results);
            }
            for run in engine.runs_of(who) {
                if let Some((at, why)) = engine.runs().failure(&run).filter(|(at, _)| *at as f64 <= time.frame) {
                    bail!("The simulation comes no further than frame {}: {why}", at - 1);
                }
            }
            waits.store(true, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(2));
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
    let results = results_at(desk, &state, who, time, camera.clone(), over, waits)?;
    let (shot, shutter) = match &camera {
        None => (None, Shutter::of(&state.scene, None)?.map(|s| (s, vec![]))),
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
            let at = |frame: f64| {
                let by = camera::carried(&state.scene, &want.node, Time { frame, ..time });
                path.at(frame).carried(&by)
            };
            let shot = at(time.frame);
            let shutter = Shutter::of(&state.scene, Some(&shot.lens))?;
            let shutter = shutter.map(|s| (s.clone(), s.shots(time.frame, at)));
            (Some((shot, name.clone())), shutter)
        }
    };
    let mut wrong = wrongs(&state.scene, &results.wrong);
    let (engine, scene) = (engine.clone(), state.scene.clone());
    let known = meshes.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let made = |at: Time, results: Arc<Results>, known: Arc<Surfaces>, old: Parts, only: Option<Arc<HashSet<Name>>>| {
        let (bench_of, scene) = (engine.clone(), scene.clone());
        in_job(desk, who, move |job| {
            let bench = bench_of.bench(job);
            let (parts, surfaces) = Parts::whole(&scene, version, at, &results, known, &old, &bench)?;
            let all = parts.subject(&scene, &results, only.as_deref(), &bench)?;
            Ok((parts, surfaces, all))
        })
    };
    let (parts, surfaces, (mut subject, more, materials)) =
        made(time, results.clone(), known, Parts::for_renders(), None)?;
    let label = |id: &Name| {
        state
            .scene
            .objects()
            .get(id)
            .and_then(|o| o.label())
            .unwrap_or(id)
            .to_string()
    };
    let names = Arc::new(Names {
        things: parts.all.iter().map(|part| label(&part.object)).collect(),
        materials,
    });
    if let Some((shutter, _)) = &shutter {
        let mut changing = parts.changing(&scene, shutter);
        let mut carried = parts.carried(&scene, &mut changing);
        let names = |id: &Name| scene.objects().get(id).and_then(|o| o.label()).unwrap_or(id).clone();
        let still = std::mem::take(&mut carried.still);
        wrong.extend(still.iter().map(|id| {
            let name = names(id);
            format!("{name} stays sharp: its simulation doesn't say how fast its points go. Give them a velocity")
        }));
        let (mut all, carried) = (vec![], Arc::new(carried));
        let nodes = parts.all.iter().filter(|part| carried.has(&part.node));
        let all_of: HashSet<Name> = nodes
            .map(|part| part.object.clone())
            .chain(changing.iter().cloned())
            .collect();
        let all_of = Arc::new(all_of);
        let moments = if all_of.is_empty() {
            vec![]
        } else {
            shutter.moments(time.frame)
        };
        let open = shutter.open.map(|frames| frames / time.fps);
        for (i, frame) in moments.iter().enumerate() {
            let (mut at, mut then) = (time, results.clone());
            if !changing.is_empty() {
                at.frame = *frame;
                then = match results_at(desk, &state, who, at, None, over, waits) {
                    Err(e) if over.load(Ordering::Relaxed) => return Err(e),
                    // a simulation that comes no further: then shapes are as at the frame itself
                    Err(_) => {
                        all.clear();
                        break;
                    }
                    Ok(results) => results,
                };
            }
            if !carried.is_empty() {
                let (carried, bench_of, step) = (carried.clone(), engine.clone(), [i, moments.len()]);
                then = in_job(desk, who, move |job| {
                    Ok(Arc::new(carried.at(&then, step, open, &bench_of.bench(job))?))
                })?;
            }
            let (parts, _, (subject, ..)) = made(at, then, surfaces.clone(), parts.clone(), Some(all_of.clone()))?;
            all.push((parts, subject));
        }
        parts.put_shapes(&mut subject, &all_of, &all);
        let shutter = shutter.clone();
        subject = in_job(desk, who, move |job| {
            subject.moves = parts.moves(&subject, &results, &shutter, job)?;
            Ok(subject)
        })?;
    }
    *meshes.lock().unwrap_or_else(PoisonError::into_inner) = surfaces;
    // a material tells why its node gives nothing, so the node need not
    wrong.retain(|w| {
        !w.split_once(": ")
            .is_some_and(|(_, why)| more.iter().any(|m| m.ends_with(why)))
    });
    wrong.extend(more);
    Ok(Ready {
        subject,
        names,
        wrong,
        shot,
        shutter,
    })
}

/// What a job comes to.
fn in_job<T: Send + 'static>(
    desk: &Desk,
    who: &'static str,
    work: impl FnOnce(&Arc<Job>) -> Result<T> + Send + 'static,
) -> Result<T> {
    let (send, made) = channel();
    let after = move |made| drop(send.send(made));
    desk.jobs().start(who, "Making a picture", Urgency::View, work, after);
    made.recv().map_err(|_| anyhow!("Working out the scene was stopped"))?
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
