// SPDX-License-Identifier: GPL-3.0-or-later
//! Which simulations share a world, and the key of each of its frames. Nothing is worked out here: `stepper` does that, in a
//! process of its own.
//!
//! A simulation is a start, an end, and the nodes between them, which take what it was and give what it is a moment later. Those
//! with a node that feels others ([`Reads::World`]) are one world and go on one clock. Every other one is a world of its own, so what
//! it does never hangs on them.
//!
//! The key of a frame is made from the key of the one before it and all that came in since: so another setting gives other
//! keys, a key set at frame 100 leaves those before it, and undo finds the old frames again. What comes in is read at the moments
//! of the passes and at no other.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::Geometry;
use orrastra_scene::{Frames, Name, Opened, Scene, Time};

use crate::channels::setting_at;
use crate::key::KeyMaker;
use crate::plan::{Codes, Plan, Within};
use crate::{Data, Engine, Given, Key, Reads, Sort, Wrong, Zone};

/// To be raised when the way passes follow each other changes what comes out.
const VERSION: u64 = 1;
/// Frames of one run.
const MOST: i64 = 20_000;
/// While a pass runs, each row has its id in this attribute too: it goes with the row through any node, so those that are new
/// afterwards are known by lacking it. The id is turned around bit by bit, for a row that lacks an attribute reads 0.
pub(crate) const WAS: &str = "id_before";

/// What a simulation starts with and ends in.
pub(crate) const START: &str = "sim_begin";
/// What a simulation ends with.
pub const END: &str = "sim_end";

/// One pass of a simulation, as the nodes in it see it.
#[derive(Clone)]
pub struct Step {
    /// How long it is, in seconds.
    pub seconds: f64,
    /// All that feel each other, as they were at the end of the pass before. The nodes of those that are in no simulation see none.
    pub world: Arc<[(Name, Arc<Geometry>)]>,
    /// Which of them the node is in.
    pub own: Option<usize>,
    /// What a node kept for itself from the pass before: see [`Reads::World`].
    pub(crate) carried: Arc<BTreeMap<Name, Arc<Geometry>>>,
    /// Stands for the world and what was carried.
    pub(crate) key: Key,
}

impl Step {
    /// For a node that is in no simulation: one frame.
    pub(crate) fn alone(time: Time) -> Step {
        Step::marked(1.0 / time.fps.max(1e-6))
    }

    /// The id by which the world knows each point of a geometry that came through the start, however often it was joined and sorted
    /// since. A point that is new in this pass has another.
    pub fn ids_before(&self, geometry: &Geometry) -> Result<Vec<i64>> {
        let rows = &geometry.points;
        let own = rows.ids.all(rows.many())?;
        let Some(was) = rows.get(WAS) else { return Ok(own) };
        let was = was.all::<i64>()?.into_iter().zip(own);
        Ok(was.map(|(was, own)| if was != 0 { !was } else { own }).collect())
    }

    /// Where only the keys count.
    fn marked(seconds: f64) -> Step {
        Step {
            seconds,
            world: [].into(),
            own: None,
            carried: Arc::default(),
            key: Key::of(b"the pass before"),
        }
    }
}

/// One simulation of a world.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    pub start: Name,
    pub end: Name,
    /// Up to this frame it is what is wired into its start.
    pub first: i64,
}

/// Simulations that feel each other, by the name of their ends.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct World {
    pub parts: Vec<Part>,
}

impl World {
    pub fn id(&self) -> &Name {
        &self.parts[0].end
    }

    pub fn first(&self) -> i64 {
        self.parts.iter().map(|part| part.first).min().expect("it has one")
    }
}

/// What a simulation does at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Act {
    /// It has not begun, and is what is wired into its start.
    Waits,
    /// It goes on by so many seconds.
    Steps(f64),
}

/// The moments of one frame in their order, and which parts do something then.
pub(crate) fn passes(scene: &Scene, world: &World, frame: i64, fps: f64) -> Vec<(f64, Vec<(usize, Act)>)> {
    let mut all: Vec<(f64, Vec<(usize, Act)>)> = vec![];
    let mut put = |when: f64, part: usize, act: Act| {
        let at = all.partition_point(|(other, _)| *other < when);
        match all.get_mut(at).filter(|(other, _)| *other == when) {
            Some((_, acts)) => acts.push((part, act)),
            None => all.insert(at, (when, vec![(part, act)])),
        }
    };
    for (i, part) in world.parts.iter().enumerate() {
        if frame <= part.first {
            put(frame as f64, i, Act::Waits);
            continue;
        }
        let now = Time {
            frame: frame as f64,
            fps,
        };
        let many = number(scene, &part.start, "substeps", now).clamp(1.0, 64.0) as i64;
        let seconds = 1.0 / (fps.max(1e-6) * many as f64);
        for pass in 1..=many {
            // the same moment is the same number for all, however many passes they make
            let when = (frame - 1) as f64 + pass as f64 / many as f64;
            put(when, i, Act::Steps(seconds));
        }
    }
    all
}

fn number(scene: &Scene, node: &Name, setting: &str, time: Time) -> f64 {
    let read = || {
        let here = scene.nodes().get(node)?;
        let setting = scene.kind(here)?.setting(setting)?;
        setting_at(scene, node, here, setting, time, None).number()
    };
    read().unwrap_or_default()
}

/// The keys of all frames of a world, one after the other.
#[derive(Clone, Debug)]
pub struct Run {
    /// The simulations in it, by their ends.
    pub parts: Arc<[Name]>,
    /// The frame it begins at, before anything moved.
    pub first: i64,
    /// Of that frame and of each one after it.
    pub(crate) keys: Arc<Vec<Key>>,
}

impl Run {
    pub fn id(&self) -> &Name {
        &self.parts[0]
    }

    /// The last frame that has a key: that of the scene, or the one somebody looked at behind it.
    pub fn last(&self) -> i64 {
        self.first + self.keys.len() as i64 - 1
    }

    pub(crate) fn key(&self, frame: i64) -> Option<&Key> {
        self.keys.get(usize::try_from(frame - self.first).ok()?)
    }

    /// Under this key a frame of one of its simulations is kept.
    pub(crate) fn frame_key(&self, part: &Name, frame: i64) -> Option<Key> {
        Some(self.key(frame)?.beside(part))
    }

    /// Whether both go the same way for as long as both have keys.
    pub fn same_way(&self, other: &Run) -> bool {
        let long = self.keys.len().min(other.keys.len());
        self.parts == other.parts && self.first == other.first && self.keys[long - 1] == other.keys[long - 1]
    }
}

/// A frame of a simulation that somebody wants.
#[derive(Clone)]
pub struct Wish {
    pub scene: Scene,
    pub fps: f64,
    pub part: Name,
    pub frame: i64,
    pub run: Run,
    pub(crate) codes: Codes,
}

impl Wish {
    /// The keys as they are without the versions of the code. A frame that was made by an older one is found by them.
    pub(crate) fn plain(&self) -> Option<Run> {
        let time = Time {
            frame: self.frame as f64,
            fps: self.fps,
        };
        let mut within = Within::new(self.scene.clone(), time);
        within.plain = true;
        Plan::new(&self.codes, within).run_of(&self.part).ok()
    }
}

/// Works out the keys of a world, as far as they are wanted, and keeps them while nothing in it changes.
pub(crate) struct Chain {
    pub world: World,
    pub run: Run,
    plans: Vec<Sees>,
    /// Before its first frame.
    pub begins: Key,
    last: Key,
    pub fps: f64,
}

/// What comes into one simulation at a moment.
struct Sees {
    /// While it waits, and once it goes.
    waits: Plan,
    steps: Plan,
    /// Whether it was seen, for each of the two, that nothing in it says why it can't be worked out.
    fine: [bool; 2],
    /// What the last moment came to, and the frames at which that is so.
    last: Option<(Act, Key, Frames)>,
}

impl Chain {
    pub fn new(codes: &Codes, within: &Within, world: &World, fps: f64) -> Result<Chain, Wrong> {
        let mut inside = within.inside.clone();
        inside.extend(world.parts.iter().map(|part| part.end.clone()));
        let within = Within {
            inside,
            time: Time {
                frame: world.first() as f64,
                fps,
            },
            ..within.clone()
        };
        let sees = world.parts.iter().map(|part| {
            let mut steps = within.clone();
            let mark = Given {
                key: Key::of(b"what it was").beside(&part.start),
                data: vec![],
            };
            Arc::make_mut(&mut steps.given).insert(part.start.clone(), mark);
            Sees {
                waits: Plan::new(codes, within.clone()),
                steps: Plan::new(codes, steps),
                fine: [false; 2],
                last: None,
            }
        });
        let mut chain = Chain {
            plans: sees.collect(),
            world: world.clone(),
            run: Run {
                parts: world.parts.iter().map(|part| part.end.clone()).collect(),
                first: world.first(),
                keys: Arc::default(),
            },
            begins: Key::of(b"nothing yet"),
            last: Key::of(b"nothing yet"),
            fps,
        };
        chain.begin()?;
        Ok(chain)
    }

    fn begin(&mut self) -> Result<(), Wrong> {
        self.run.keys = Arc::default();
        self.plans
            .iter_mut()
            .for_each(|sees| (sees.last, sees.fine) = (None, [false; 2]));
        let mut key = KeyMaker::new("run");
        key.number(VERSION);
        for part in &self.world.parts {
            key.text(&part.end).number(part.first as u64);
        }
        self.begins = key.done();
        self.last = self.begins;
        self.go_on(self.world.first())
    }

    /// Whether it is still about the same. What changed in the scene is taken in.
    pub fn goes_on(&self, world: &World, fps: f64) -> bool {
        self.world == *world && self.fps == fps
    }

    /// Another version of the scene, which differs in these nodes.
    pub fn follow(&mut self, opened: &Arc<Opened>, changed: &[Name]) -> Result<(), Wrong> {
        let own = |part: &Part| changed.iter().any(|name| *name == part.start || *name == part.end);
        let mut other = self.world.parts.iter().any(own);
        for sees in &mut self.plans {
            other |= sees.waits.follow(opened.clone(), changed.to_vec());
            other |= sees.steps.follow(opened.clone(), changed.to_vec());
        }
        if other { self.begin() } else { Ok(()) }
    }

    fn go_on(&mut self, frame: i64) -> Result<(), Wrong> {
        for key in self.frame(frame, self.last)?.into_iter().map(|(_, key)| key) {
            self.last = key;
        }
        Arc::make_mut(&mut self.run.keys).push(self.last);
        Ok(())
    }

    /// Has keys up to this frame, if it may go so far.
    pub fn to(&mut self, frame: i64) -> Result<(), Wrong> {
        let many = frame.saturating_sub(self.world.first());
        if many > MOST {
            return Err(Wrong::Failed(
                format!("It would run for {many} frames, and {MOST} is the most. Let it start later").into(),
            ));
        }
        while self.run.last() < frame {
            self.go_on(self.run.last() + 1)?;
        }
        Ok(())
    }

    /// The key after each pass of a frame, from that of the frame before.
    pub fn frame(&mut self, frame: i64, before: Key) -> Result<Vec<(f64, Key)>, Wrong> {
        let scene = self.plans[0].waits.within.scene().clone();
        let mut all = vec![];
        let mut last = before;
        for (when, acts) in passes(&scene, &self.world, frame, self.fps) {
            let mut key = KeyMaker::new("pass");
            key.key(&last).number(when.to_bits()).number(self.fps.to_bits());
            for (i, act) in acts {
                key.number(i as u64)
                    .key(&self.plans[i].at(&self.world.parts[i], when, act)?);
            }
            last = key.done();
            all.push((when, last));
        }
        Ok(all)
    }

    /// The runs that this one takes something from, which have to be there first.
    pub fn before(&self) -> Vec<World> {
        let mut all: Vec<World> = vec![];
        for plan in self.plans.iter().flat_map(|sees| [&sees.waits, &sees.steps]) {
            for chain in plan.chains.values() {
                all.extend(chain.before());
                all.push(chain.world.clone());
            }
        }
        all
    }
}

impl Sees {
    fn at(&mut self, part: &Part, when: f64, act: Act) -> Result<Key, Wrong> {
        if let Some((last, key, frames)) = &self.last
            && *last == act
            && frames.has(when)
        {
            return Ok(*key);
        }
        let mut key = KeyMaker::new("comes in");
        let plan = match act {
            Act::Waits => &mut self.waits,
            Act::Steps(seconds) => {
                self.steps.step(Step::marked(seconds));
                key.number(seconds.to_bits());
                &mut self.steps
            }
        };
        plan.turn_to(plan.time().at(when));
        let mut frames = Frames::ALL;
        let fine = &mut self.fine[usize::from(act != Act::Waits)];
        for (into, spec, out) in plan.comes_into(part, act) {
            if !*fine && let Some((title, why)) = spec.cannot() {
                return Err(Wrong::Failed(format!("{title}: {why}").into()));
            }
            key.number(into as u64).key(&spec.key).number(out as u64);
            frames = frames.and(spec.frames);
        }
        *fine = true;
        if let Some(node) = plan.named.iter().min() {
            let title = plan.within.scene().title(node);
            return Err(Wrong::Failed(
                format!("{title} gets the name of a file by a wire, and a simulation has to know its files before it runs. Type the name into the node").into(),
            ));
        }
        let key = key.done();
        self.last = Some((act, key, frames));
        Ok(key)
    }
}

impl Plan {
    /// What comes into a simulation at the moment this plan is at: by its start while it waits, else by its end.
    pub(crate) fn comes_into(&mut self, part: &Part, act: Act) -> Vec<(usize, Arc<crate::plan::Spec>, usize)> {
        if act == Act::Waits {
            let spec = self.spec(&part.start);
            return (0..2).map(|out| (out, spec.clone(), out)).collect();
        }
        let wired = self.wired(&part.end).into_iter().filter(|(into, ..)| *into > 0);
        let wired: Vec<_> = wired.collect();
        wired
            .into_iter()
            .map(|(into, from, out)| {
                let (from, out) = self.source(from, out);
                (into - 1, self.spec(&from), out)
            })
            .collect()
    }

    /// The node and its output that a wire really comes from: one inside, where it leaves an asset.
    pub(crate) fn source(&self, mut from: Name, mut out: usize) -> (Name, usize) {
        while let Some((_, inner, i)) = self
            .opened_asset(&from)
            .and_then(|all| all.into_iter().find(|(i, ..)| *i == out))
        {
            (from, out) = (inner, i);
        }
        (from, out)
    }

    fn is(&self, node: &Name, kind: &str) -> bool {
        self.within.scene().nodes().get(node).is_some_and(|n| *n.kind == *kind)
    }

    /// The start of a simulation, by its end.
    fn start_of(&self, end: &Name) -> Option<Name> {
        let (_, from, out) = self.wired(end).into_iter().find(|(into, ..)| *into == 0)?;
        let (from, _) = self.source(from, out);
        self.is(&from, START).then_some(from)
    }

    /// Everything before a node, but not what is before these. Of an asset only what the output that is used hangs on: others in it
    /// may be of other simulations.
    fn upstream(&self, of: &Name, stop: &[&Name]) -> HashSet<Name> {
        let (mut left, mut all) = (vec![of.clone()], HashSet::new());
        while let Some(node) = left.pop() {
            if stop.contains(&&node) {
                continue;
            }
            for (_, from, out) in self.wired(&node) {
                let (from, _) = self.source(from, out);
                if all.insert(from.clone()) {
                    left.push(from);
                }
            }
        }
        all
    }

    /// The simulation with this end, and whether it feels others. An error says why it can't run.
    fn part(&self, end: &Name) -> Result<(Part, bool), Wrong> {
        let failed = |why: &str| Err(Wrong::Failed(why.into()));
        let scene = self.within.scene();
        let Some(start) = self.start_of(end) else {
            return failed(
                "It has no start. Wire the zone of a Simulation into it, or add both together: Add > Zone, Simulation",
            );
        };
        let node = scene.nodes().get(&start).expect("just found");
        if node.muted() || scene.nodes().get(end).is_none_or(|end| end.muted()) {
            return failed("A simulation can't be left out. Take its wires away instead");
        }
        let body = self.upstream(end, &[&start]);
        let feels = |node: &Name| {
            let code = scene
                .nodes()
                .get(node)
                .filter(|n| !n.muted())
                .and_then(|n| self.codes.get(&*n.kind));
            code.is_some_and(|code| code.reads.contains(&Reads::World))
        };
        let feelers: Vec<&Name> = body.iter().filter(|node| feels(node)).collect();
        for loops in body.iter().filter(|_| !feelers.is_empty()) {
            let code = scene.nodes().get(loops).and_then(|n| self.codes.get(&*n.kind));
            if !code.is_some_and(|code| matches!(code.sort, Sort::Upstream)) {
                continue;
            }
            let Some((_, begin, out)) = self.wired(loops).into_iter().find(|(into, ..)| *into == 0) else {
                continue;
            };
            let (begin, _) = self.source(begin, out);
            let inside = self.upstream(loops, &[&begin]);
            let in_loop = |node: &&&Name| inside.contains(**node) && self.upstream(node, &[]).contains(&begin);
            if let Some(node) = feelers.iter().find(in_loop) {
                let title = scene.title(node);
                return failed(&format!(
                    "{title} feels the whole simulation, so it can't be in a For Each or a Repeat"
                ));
            }
        }
        let first = number(
            scene,
            &start,
            "start",
            Time {
                frame: scene.frames()[0],
                ..self.within.time
            },
        );
        let part = Part {
            first: first.floor() as i64,
            start,
            end: end.clone(),
        };
        Ok((part, !feelers.is_empty()))
    }

    /// The world that a simulation is in.
    pub(crate) fn world_of(&mut self, end: &Name) -> Result<World, Wrong> {
        if let Some(known) = self.worlds.get(end) {
            return known.clone();
        }
        let found = self.find_world(end);
        self.worlds.insert(end.clone(), found.clone());
        found
    }

    fn find_world(&self, end: &Name) -> Result<World, Wrong> {
        if self.within.inside.contains(end) {
            return Err(Wrong::Failed(
                "Its wires lead into a simulation that it takes part in. What touches each other needs no wire between"
                    .into(),
            ));
        }
        let (part, feels) = self.part(end)?;
        let mut parts = vec![part];
        if feels {
            let scene = self.within.scene();
            let others = scene
                .nodes()
                .iter()
                .filter(|(id, n)| *n.kind == *END && *id != end && !n.muted());
            for (id, _) in others.filter(|(_, node)| node.all().get(BAKED).is_none()) {
                // one that can't run says so itself, and is missing here
                parts.extend(self.part(id).ok().filter(|(_, feels)| *feels).map(|(part, _)| part));
            }
            parts.sort_by(|a, b| a.end.cmp(&b.end));
        }
        let stops: Vec<Name> = self.within.given.keys().cloned().collect();
        if !stops.is_empty() {
            let given = |part: &Part| self.upstream(&part.end, &[]).iter().any(|node| stops.contains(node));
            if parts.iter().any(given) {
                return Err(Wrong::Failed(
                    "A simulation can't be inside a For Each, a Repeat or another simulation. Have it run before, and use what it gives".into(),
                ));
            }
        }
        Ok(World { parts })
    }

    /// The first frame of a simulation, up to which it only hands on.
    pub(crate) fn first_of(&mut self, end: &Name) -> Option<(Name, i64)> {
        let world = self.world_of(end).ok()?;
        let part = world.parts.into_iter().find(|part| part.end == *end)?;
        Some((part.start, part.first))
    }

    /// The keys of the run that a simulation is in, to the frame the plan is at and at least to the end of the scene.
    pub(crate) fn run_of(&mut self, end: &Name) -> Result<Run, Wrong> {
        let world = self.world_of(end)?;
        let (id, time) = (world.id().clone(), self.within.time);
        let known = self.chains.remove(&id);
        let mut chain = match known {
            Some(chain) if chain.goes_on(&world, time.fps) => chain,
            _ => Chain::new(&self.codes, &self.within, &world, time.fps)?,
        };
        let frame = time.frame.floor() as i64;
        let end = self.within.scene().frames()[1].floor() as i64;
        let first = world.first();
        chain.to(frame.max(end.min(first + MOST)).max(first))?;
        let run = chain.run.clone();
        self.chains.insert(id, chain);
        Ok(run)
    }

    pub(crate) fn runs(&self) -> Vec<Run> {
        // one that was deleted or baked since is still known, for undo
        let nodes = self.within.scene().nodes();
        let is_there = |end: &Name| nodes.get(end).is_some_and(|node| node.all().get(BAKED).is_none());
        self.chains
            .values()
            .map(|chain| &chain.run)
            .filter(|run| run.parts.iter().all(is_there))
            .cloned()
            .collect()
    }
}

impl Engine {
    /// The simulations of a scene, or those that begin or end in one of these nodes, one of each that share a world. For one that
    /// can't run there is the reason. Those that are baked are left out. Goes through all frames, so not for the window's thread.
    pub fn simulations(&self, scene: &Scene, nodes: Option<&[Name]>) -> Vec<Result<Wish, (Name, Wrong)>> {
        let mut plan = Plan::new(self.codes(), Within::new(scene.clone(), Time::first(scene)));
        let ends = plan
            .within
            .scene()
            .nodes()
            .iter()
            .filter(|(_, node)| *node.kind == *END && !node.muted());
        let ends = ends
            .filter(|(_, node)| node.all().get(BAKED).is_none())
            .map(|(id, _)| id.clone());
        let mut all: Vec<Result<Wish, (Name, Wrong)>> = vec![];
        for end in ends.collect::<Vec<_>>() {
            // one inside an asset goes by the card a person sees
            let is_in =
                |id: &Name, at: &Name| *id == *at || at.strip_prefix(&**id).is_some_and(|rest| rest.starts_with('/'));
            let is_meant = |id: &Name| is_in(id, &end) || plan.start_of(&end).is_some_and(|start| is_in(id, &start));
            if nodes.is_some_and(|nodes| !nodes.iter().any(is_meant)) {
                continue;
            }
            all.push(match plan.run_of(&end) {
                Err(why) => Err((end, why)),
                Ok(run) if all.iter().flatten().any(|wish| wish.run.id() == run.id()) => continue,
                Ok(run) => Ok(Wish {
                    scene: scene.clone(),
                    fps: scene.fps(),
                    part: end,
                    frame: run.last(),
                    run,
                    codes: self.codes().clone(),
                }),
            });
        }
        all
    }
}

/// Under this name a simulation's end keeps which run was baked.
pub const BAKED: &str = "baked";

/// What a pass gives to the start of a simulation.
pub(crate) fn given(part: &Part, was: &[Data; 2], key: &Key) -> HashMap<Name, Given> {
    let [geometry, objects] = was.clone();
    let given = Given {
        key: key.beside(&part.start),
        data: vec![geometry, objects, Data::Zone(Zone::Simulation)],
    };
    [(part.start.clone(), given)].into()
}
