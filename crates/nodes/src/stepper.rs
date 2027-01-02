// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes the frames of simulations, one pass after the other. This runs in a process of its own (`core/src/worker.rs`), or in a
//! test. Everything it leaves goes through [`crate::runs`], and it can be ended at any moment: the next one goes on from the last
//! frame or state that is whole, and makes the same bytes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use orrastra_geometry::{Bench, Column, Domain, Geometry, Ids, mixed_id};
use orrastra_scene::{Name, Scene, Time};
use orrastra_store::{drive, size};

use crate::left_out::Left;
use crate::plan::{Plan, Within};
use crate::runs::{self, Frame, Part, Place, State, can_keep};
use crate::upstream::{Made, data};
use crate::world::{Act, Chain, Step, WAS, World, given, passes};
use crate::{Data, Engine, Key, Wrong};

/// How often a state is written, when frames alone don't do. A crash costs no more than this and one pass.
const EVERY: Duration = Duration::from_secs(4);
/// What is left free on the drive, so that the person can still save.
const LAST: u64 = 1 << 30;
/// How often a frame is begun anew because the disk lost something it needs.
const TRIES: usize = 3;
/// Has the frames of a simulation made up to one, with those of all it takes something from. `each` hears of every frame that is
/// there, by the name of its run. It ends when the job is stopped, and leaves states to go on from.
pub fn simulate(
    engine: &Engine,
    bench: &Bench,
    scene: &Scene,
    fps: f64,
    end: &Name,
    until: i64,
    mut each: impl FnMut(&Name, i64) -> Result<()>,
) -> Result<()> {
    let mut all = Stepper::all(engine, scene, fps, end, until)?;
    let first = all.iter().map(|s| s.chain.world.first()).min().unwrap_or(until);
    let mut run = || {
        for frame in first..=until {
            for one in &mut all {
                if one.to(bench, frame)? {
                    each(one.chain.world.id(), frame)?;
                }
            }
        }
        Ok(())
    };
    let did = run();
    for one in &mut all {
        one.save()?;
    }
    if let Some(shelf) = bench.store.shelf() {
        shelf.settle()?;
    }
    did
}

/// One world on its way.
struct Stepper {
    engine: Engine,
    scene: Scene,
    chain: Chain,
    /// The keys without the versions of the code, under which the frames are found by later ones.
    plain: Chain,
    /// For each simulation: while it waits, and once it goes.
    plans: Vec<[Plan; 2]>,
    state: State,
    at: Option<Place>,
    saved: Instant,
    /// Something was done that no frame or state on the disk has.
    fresh: bool,
    /// Something on the disk was damaged, and then more may be: frames that are there are read whole before they count.
    careful: bool,
}

impl Stepper {
    fn all(engine: &Engine, scene: &Scene, fps: f64, end: &Name, until: i64) -> Result<Vec<Stepper>> {
        let time = Time {
            frame: until as f64,
            fps,
        };
        let within = Within::new(scene.clone(), time);
        let mut plan = Plan::new(engine.codes(), within.clone());
        let failed = |why: Wrong| anyhow::anyhow!("{why}");
        plan.run_of(end).map_err(failed)?;
        let chain = plan.chains.values().next().expect("just made");
        let mut worlds: Vec<World> = vec![];
        for world in chain.before().into_iter().chain([chain.world.clone()]) {
            if !worlds.contains(&world) {
                worlds.push(world);
            }
        }
        let careful = engine.0.store.shelf().is_some_and(|shelf| !shelf.damaged().is_empty());
        let one = |world: World| {
            let plans = world
                .parts
                .iter()
                .map(|_| [0, 1].map(|_| Plan::new(engine.codes(), within.clone())));
            let plain = Within {
                plain: true,
                ..within.clone()
            };
            Ok(Stepper {
                engine: engine.clone(),
                scene: within.scene().clone(),
                chain: Chain::new(engine.codes(), &within, &world, fps).map_err(failed)?,
                plain: Chain::new(engine.codes(), &plain, &world, fps).map_err(failed)?,
                plans: plans.collect(),
                state: State { parts: vec![] },
                at: None,
                saved: Instant::now(),
                fresh: false,
                careful,
            })
        };
        worlds.into_iter().map(one).collect()
    }

    /// Sees that a frame is there. Says whether it had to be made.
    fn to(&mut self, bench: &Bench, frame: i64) -> Result<bool> {
        if frame < self.chain.world.first() || self.is_there(bench, frame) {
            return Ok(false);
        }
        self.chain.to(frame).map_err(|why| anyhow::anyhow!("{why}"))?;
        self.plain.to(frame).map_err(|why| anyhow::anyhow!("{why}"))?;
        if self.at.is_none_or(|at| at.frame != frame - 1 || !self.is_whole(&at)) {
            self.find_start(bench, frame);
        }
        let mut lost = 0;
        loop {
            match self.pass(bench) {
                Ok(done) if done == Some(frame) => return Ok(true),
                Ok(_) => {}
                // the disk lost something on the way: from the last place that is whole it is made again
                Err(e) if lost < TRIES && self.engine.mend(&e) => {
                    lost += 1;
                    self.careful = true;
                    self.find_start(bench, frame);
                }
                Err(e) => {
                    let title = self.scene.title(self.chain.world.id());
                    return Err(e.context(format!("{title}, frame {}", self.at.map_or(frame, |at| at.frame))));
                }
            }
        }
    }

    fn is_there(&mut self, bench: &Bench, frame: i64) -> bool {
        let Some(shelf) = bench.store.shelf() else { return false };
        if self.chain.to(frame).is_err() {
            return false;
        }
        let run = &self.chain.run;
        let key = |part| run.frame_key(part, frame).expect("it has keys that far");
        // one that names a block that is gone has to be made again
        let is_there = |part| {
            let frame = Some(key(part)).filter(|key| shelf.has(key.bytes()));
            let frame = frame.and_then(|key| runs::read_whole(&bench.store, &key));
            frame.is_some_and(|frame| !self.careful || runs::is_sound(frame.data.iter()))
        };
        run.parts.iter().all(is_there)
    }

    /// The key after each pass of a frame.
    fn keys(&mut self, frame: i64) -> Vec<Key> {
        let before = self.chain.run.key(frame - 1).copied().unwrap_or(self.chain.begins);
        let all = self.chain.frame(frame, before).unwrap_or_default();
        all.into_iter().map(|(_, key)| key).collect()
    }

    fn is_whole(&mut self, at: &Place) -> bool {
        self.chain.run.key(at.frame) == Some(&at.key)
    }

    /// The last place before the end of this frame from which it can go on: a frame that has all of the simulation in it, or a
    /// state. Else it begins anew.
    fn find_start(&mut self, bench: &Bench, frame: i64) {
        (self.at, self.state.parts) = (None, vec![]);
        let Some(shelf) = bench.store.shelf() else { return };
        let mut states = runs::states(shelf.folder());
        states.retain(|(_, f, ..)| *f >= self.chain.world.first() && *f <= frame);
        states.sort_by_key(|(_, f, passes, _)| std::cmp::Reverse((*f, *passes)));
        let mut states = states.into_iter().peekable();
        for before in (self.chain.world.first()..=frame).rev() {
            while let Some((path, _, passes, short)) = states.next_if(|s| s.1 == before) {
                let keys = self.keys(before);
                // after its last pass the frame would be done, and it is the one to be made
                let key = passes.checked_sub(1).filter(|_| before < frame || passes < keys.len());
                let key = key.and_then(|i| keys.get(i).copied());
                let Some(key) = key.filter(|key| runs::is_key(&short, key)) else {
                    continue;
                };
                let place = Place {
                    frame: before,
                    passes,
                    key,
                };
                if let Some(state) = State::read(&bench.store, &path, &place) {
                    (self.at, self.state) = (Some(place), state);
                    return;
                }
            }
            if before < frame && self.read_frame(bench, before) {
                return;
            }
        }
    }

    fn read_frame(&mut self, bench: &Bench, frame: i64) -> bool {
        let run = self.chain.run.clone();
        let Some(key) = run.key(frame) else { return false };
        let read = |part: &Name| {
            let kept = runs::read_whole(&bench.store, &run.frame_key(part, frame)?)?;
            let data = kept.data.try_into().ok()?;
            kept.whole.then_some(Part {
                data,
                carried: BTreeMap::new(),
            })
        };
        let Some(parts) = run.parts.iter().map(read).collect() else {
            return false;
        };
        self.state.parts = parts;
        if !self.state.is_sound() {
            self.state.parts = vec![];
            return false;
        }
        self.at = Some(Place {
            frame,
            passes: self.keys(frame).len(),
            key: *key,
        });
        true
    }

    /// Goes on by one pass. Gives the frame that is done with it.
    fn pass(&mut self, bench: &Bench) -> Result<Option<i64>> {
        bench.job.check()?;
        let first = self.chain.world.first();
        let mut at = self.at.unwrap_or(Place {
            frame: first,
            passes: 0,
            key: self.chain.begins,
        });
        if self.is_whole(&at) {
            (at.frame, at.passes) = (at.frame + 1, 0);
        }
        let all = passes(&self.scene, &self.chain.world, at.frame, self.chain.fps);
        let (when, acts) = &all[at.passes];
        let world = self.chain.world.parts.iter().zip(&self.state.parts);
        let world = world.filter_map(|(part, is)| match &is.data[0] {
            Data::Geometry(geometry) => Some((part.end.clone(), geometry.clone())),
            _ => None,
        });
        let world: Arc<[_]> = world.collect();
        let mut next = vec![];
        for (i, act) in acts {
            next.push((*i, self.act(bench, *i, *act, *when, &world, &at)?));
        }
        if self.state.parts.is_empty() {
            self.state.parts = next.into_iter().map(|(_, part)| part).collect();
        } else {
            next.into_iter().for_each(|(i, part)| self.state.parts[i] = part);
        }
        at.key = self.keys(at.frame)[at.passes];
        at.passes += 1;
        self.at = Some(at);
        self.fresh = true;
        let done = at.passes == all.len();
        if done {
            self.write(bench, &at)?;
            self.fresh = self.state.parts.iter().any(|part| !part.carried.is_empty());
        }
        if self.fresh && self.saved.elapsed() > EVERY {
            self.save()?;
        }
        Ok(done.then_some(at.frame))
    }

    /// What one simulation is after a moment.
    fn act(
        &mut self,
        bench: &Bench,
        i: usize,
        act: Act,
        when: f64,
        world: &Arc<[(Name, Arc<Geometry>)]>,
        at: &Place,
    ) -> Result<Part> {
        let part = &self.chain.world.parts[i];
        let [waits, steps] = &mut self.plans[i];
        let (plan, mut new) = match act {
            Act::Waits => (waits, Part::default()),
            Act::Steps(seconds) => {
                let was = &self.state.parts[i];
                let mut data = was.data.clone();
                if let Data::Geometry(geometry) = &mut data[0] {
                    *geometry = with_ids(bench, geometry)?.into();
                }
                steps.give(given(part, &data, &at.key));
                steps.step(Step {
                    seconds,
                    world: world.clone(),
                    own: Some(i),
                    carried: Arc::new(was.carried.clone()),
                    key: at.key,
                });
                (
                    steps,
                    Part {
                        data,
                        carried: BTreeMap::new(),
                    },
                )
            }
        };
        plan.turn_to(plan.time().at(when));
        let mut made: Made = HashMap::new();
        for (into, spec, out) in plan.comes_into(part, act) {
            let (came, without) = data(&self.engine, bench, &spec, out, &mut made)?;
            refuse(&without)?;
            new.data[into] = came;
        }
        if let Data::Nothing = new.data[0] {
            new.data[0] = Geometry::empty().into();
        }
        new.data.iter().try_for_each(can_keep)?;
        if let (Act::Steps(_), Data::Geometry(geometry)) = (act, &mut new.data[0]) {
            let Data::Geometry(was) = &self.state.parts[i].data[0] else {
                bail!("it was no geometry")
            };
            let number = (at.frame - self.chain.world.first()) as u64 * 64 + at.passes as u64;
            *geometry = lasting(bench, was, geometry, number)?.into();
        }
        let feelers: Vec<Name> = plan.feelers().cloned().collect();
        for node in feelers {
            let spec = plan.spec(&node);
            let kind = self.scene.nodes().get(&node).and_then(|n| self.scene.kind(n));
            let behind = kind.map_or(0, |kind| kind.outputs.len());
            let (kept, without) = data(&self.engine, bench, &spec, behind, &mut made)?;
            refuse(&without)?;
            if let Data::Geometry(kept) = kept {
                new.carried.insert(node, kept);
            }
        }
        Ok(new)
    }

    fn write(&self, bench: &Bench, at: &Place) -> Result<()> {
        let shelf = bench.store.shelf().context("There is no place to keep frames")?;
        if let Some(room) = drive(shelf.folder()) {
            ensure!(
                room.free > LAST.min(room.all / 20),
                "Only {} are free on the drive, so it stopped. The frames until here are kept",
                size(room.free)
            );
        }
        let (run, plain) = (&self.chain.run, &self.plain.run);
        for (part, is) in run.parts.iter().zip(&self.state.parts) {
            let frame = Frame {
                run: run.keys[0],
                world: run.id().clone(),
                take: 0,
                part: part.clone(),
                frame: at.frame,
                by: env!("CARGO_PKG_VERSION").into(),
                key: at.key,
                before: run.key(at.frame - 1).copied().unwrap_or(self.chain.begins),
                whole: is.carried.is_empty(),
                data: is.data.to_vec(),
            };
            let record = frame.write();
            if self.careful {
                // what is there already is not written again
                crate::kept::blocks(&frame.data).for_each(|block| shelf.check(&block.sum()));
            }
            for run in [run, plain] {
                let key = run.frame_key(part, at.frame).expect("it has keys that far");
                bench
                    .store
                    .shelve(key.bytes(), &record, crate::kept::blocks(&frame.data))?;
            }
        }
        Ok(())
    }

    /// Writes a state, if there is anything that would be lost.
    fn save(&mut self) -> Result<()> {
        let store = &self.engine.0.store.clone();
        if let (true, Some(at), Some(shelf)) = (self.fresh, self.at, store.shelf()) {
            self.state.save(&shelf, at)?;
            let run = self.chain.run.clone();
            let mut known: HashMap<i64, Vec<Key>> = HashMap::new();
            for (_, frame, ..) in runs::states(shelf.folder()) {
                if frame >= run.first && frame <= at.frame {
                    known.entry(frame).or_insert_with(|| self.keys(frame));
                }
            }
            runs::thin(shelf.folder(), |frame, passes, short| {
                let key = known
                    .get(&frame)
                    .zip(passes.checked_sub(1))
                    .and_then(|(all, i)| all.get(i));
                key.is_some_and(|key| runs::is_key(short, key))
            });
            self.fresh = false;
        }
        self.saved = Instant::now();
        Ok(())
    }
}

const ROWS: [Domain; 3] = [Domain::Point, Domain::Corner, Domain::Face];

/// The same with the id of each row in an attribute.
fn with_ids(bench: &Bench, geometry: &Geometry) -> Result<Geometry> {
    let mut new = geometry.clone();
    for domain in ROWS {
        let rows = new.rows_mut(domain);
        let (ids, cuts) = (rows.ids.clone(), rows.cuts.clone());
        let column = Column::make_each(bench, &rows.cuts, 1, move |i, _| {
            Ok(ids.block(&cuts, i)?.into_iter().map(|id| !id).collect::<Vec<i64>>())
        })?;
        rows.set(WAS, column);
    }
    Ok(new)
}

/// Rows that were there before keep the id they had, whatever nodes did to it, and new ones get one that none had: they are the
/// same rows that come in at every pass, so which pass it is goes into it.
fn lasting(bench: &Bench, was: &Geometry, now: &Geometry, pass: u64) -> Result<Geometry> {
    let mut new = now.clone();
    for domain in ROWS {
        let (before, rows) = (was.rows(domain), new.rows_mut(domain));
        let column = rows.get(WAS).cloned();
        rows.remove(WAS);
        let same = match (&before.ids, &rows.ids) {
            (Ids::Places, Ids::Places) => before.cuts == rows.cuts,
            (Ids::Kept(a), Ids::Kept(b)) => sums(a).eq(sums(b)),
            _ => false,
        };
        // nothing came, went or changed its place
        let untouched = same && column.is_some() && {
            let given = with_ids(bench, &Geometry::clone(was))?;
            sums(given.rows(domain).get(WAS).expect("just set")).eq(sums(column.as_ref().expect("it is some")))
        };
        if untouched || rows.many() == 0 {
            continue;
        }
        bench.needs(rows.many() * 48)?;
        let own = rows.ids.all(rows.many())?;
        let was: Vec<i64> = match &column {
            Some(column) => column.all()?,
            None => vec![0; own.len()],
        };
        let mut seen = HashSet::with_capacity(own.len());
        // of copies of one row the first is still it
        let ids = own
            .iter()
            .zip(was)
            .map(|(own, was)| match was != 0 && seen.insert(was) {
                true => !was,
                false => mixed_id(*own, (1 << 32) + pass),
            });
        let ids: Vec<i64> = ids.collect();
        rows.ids = Ids::Kept(Column::from_vec(bench, &rows.cuts, 1, ids)?);
    }
    Ok(new)
}

fn sums(column: &Column) -> impl Iterator<Item = orrastra_store::Sum> + '_ {
    column.blocks().iter().map(|b| b.sum())
}

/// The frames of a simulation are kept, and nobody would see in them that something is missing.
fn refuse(without: &[Left]) -> Result<()> {
    match without.first() {
        Some(left) => bail!("{}: {}", left.title, left.why),
        None => Ok(()),
    }
}
