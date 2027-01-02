// SPDX-License-Identifier: GPL-3.0-or-later
//! From a scene to what there is to do, with the key of each result. Nothing is worked out here.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{SystemTime, UNIX_EPOCH};

use orrastra_scene::outside::{self, Print};
use orrastra_scene::{
    Channel, Frames, Kind, Map, Matrix, Name, Node, NodeKind, Opened, Scene, User, Value, still_frames,
};

use crate::call::{Past, SKIPPED, film_frame, skips};
use crate::channels::{moves, setting_at};
use crate::key::KeyMaker;
use crate::left_out::main_input;
use crate::linked::{self, look};
use crate::models;
use crate::runs::Kept;
use crate::world::{self, BAKED, Chain, Step, Wish, World};
use crate::{Data, Given, Key, NodeCode, Reads, Sort, Time, Wrong, camera};

/// Finds the code for a type.
pub(crate) type Codes = Arc<HashMap<&'static str, &'static NodeCode>>;

/// All that a result is made from. Two nodes that do the same with the same have the same key, and share the result.
#[derive(Clone)]
pub(crate) struct Spec {
    /// The node, or one of those that share the result.
    pub node: Name,
    /// What a person knows it by.
    pub title: Name,
    pub key: Key,
    pub how: How,
    /// The input it goes to, what comes in there, and by which of its outputs.
    pub inputs: Vec<(usize, Arc<Spec>, usize)>,
    /// At these frames of the same scene it is the same result.
    pub frames: Frames,
    /// It hangs on what a simulation was a pass before, so nobody asks for it again.
    pub passing: bool,
}

/// A node as it is worked out, and one of its outputs.
type Output = (Arc<Spec>, usize);

#[derive(Clone)]
pub(crate) enum How {
    Code {
        code: &'static NodeCode,
        kind: &'static NodeKind,
        settings: Box<[Value]>,
        muted: bool,
        time: Option<Time>,
        id: Option<Name>,
        frame: f64,
        files: Box<[(&'static str, String)]>,
        camera: Option<Box<Seen>>,
        /// Where the objects stand that it reads.
        placed: Box<[Option<Matrix>]>,
        past: Box<Past>,
        /// When the name of a file comes in by a wire.
        names: Option<Box<Scene>>,
        /// For a type that has what comes before it worked out itself.
        within: Option<Box<Within>>,
        step: Option<Step>,
        /// What comes into the end of a camera's nodes at each frame, and by which output.
        shot: Arc<[Output]>,
    },
    /// A frame that another process made, and that is only looked up.
    Kept(Kept),
    /// There already.
    There(Vec<Data>),
    /// The facts about each thing that comes in.
    Facts,
    /// What comes in goes out: an asset gives what the nodes inside it made.
    Through,
    Cannot(Wrong),
}

/// The graph a node is in, as it is worked out.
#[derive(Clone)]
pub(crate) struct Within {
    pub opened: Arc<Opened>,
    pub time: Time,
    pub given: Arc<HashMap<Name, Given>>,
    /// The scene files that all of this is a part of, the outermost first.
    pub links: Arc<[Name]>,
    /// The pass of a simulation that it is worked out for.
    pub step: Option<Step>,
    /// The simulations whose keys are being made: none of them can hang on itself.
    pub inside: Vec<Name>,
    /// Leaves the versions of the code out of the keys.
    pub plain: bool,
}

impl Within {
    pub fn new(scene: Scene, time: Time) -> Within {
        let mut opened = Opened::default();
        opened.go_to(scene);
        Within {
            opened: opened.into(),
            time,
            given: Arc::default(),
            links: Arc::default(),
            step: None,
            inside: vec![],
            plain: false,
        }
    }

    /// The scene, with its assets opened up.
    pub fn scene(&self) -> &Scene {
        self.opened.all()
    }
}

impl Spec {
    /// Whether its inputs have to be there before it can begin.
    pub fn waits(&self) -> bool {
        !matches!(self.how, How::Code { within: Some(_), .. })
    }

    pub fn is_through(&self) -> bool {
        matches!(self.how, How::Through)
    }

    /// Whether it goes on without what can't be made and comes into this input, and tells what is missing there.
    pub fn keeps_places(&self, into: usize) -> bool {
        match &self.how {
            How::Code { kind, muted: false, .. } => {
                // a shape goes on without its paint, but knows that there is some
                let is_paint = |id: &str| *kind.id == *"field_paint" && id == "layers";
                kind.inputs
                    .get(into)
                    .is_some_and(|i| i.keeps_places() || is_paint(&i.id))
            }
            How::Through => into > 0, // the first output is what an object shows, whatever is wrong with the others
            _ => false,
        }
    }

    /// The first node before it, or itself, that can't be worked out at all, and why. Goes through all of them.
    pub fn cannot(self: &Arc<Spec>) -> Option<(Name, Wrong)> {
        let (mut left, mut seen) = (vec![self], HashSet::new());
        while let Some(spec) = left.pop() {
            if let How::Cannot(why) = &spec.how {
                return Some((spec.title.clone(), why.clone()));
            }
            let before = spec.inputs.iter().filter(|(into, ..)| !spec.keeps_places(*into));
            left.extend(before.map(|(_, from, _)| from).filter(|from| seen.insert(from.key)));
        }
        None
    }

    pub fn quick(&self) -> bool {
        match &self.how {
            How::Code { code, muted: false, .. } => matches!(code.sort, Sort::Quick | Sort::Held(_)),
            How::Code { muted: true, .. } | How::Facts => false, // joining and measuring go through all rows
            How::There(_) | How::Cannot(_) | How::Through => true,
            How::Kept(_) => false, // from the disk
        }
    }

    /// It shows another scene.
    pub fn is_link(&self) -> bool {
        matches!(&self.how, How::Code { code, muted: false, .. } if code.reads.iter().any(|r| matches!(r, Reads::Scene(_))))
    }

    pub fn facts(self: &Arc<Spec>) -> Arc<Spec> {
        let outputs = match &self.how {
            How::Code { kind, .. } => kind.outputs.len(),
            How::Through => self.inputs.len(),
            How::Kept(_) => 2,
            _ => 0,
        };
        Arc::new(Spec {
            node: self.node.clone(),
            title: self.title.clone(),
            key: self.key.beside("facts"),
            how: How::Facts,
            inputs: (0..outputs.max(1)).map(|i| (i, self.clone(), i)).collect(),
            frames: self.frames,
            passing: self.passing,
        })
    }
}

impl Drop for Spec {
    /// Without calling itself for each node before another, for which a long chain has too many.
    fn drop(&mut self) {
        let mut left = std::mem::take(&mut self.inputs);
        while let Some((_, spec, _)) = left.pop() {
            if let Some(mut spec) = Arc::into_inner(spec) {
                left.append(&mut spec.inputs);
            }
        }
    }
}

/// The files that come into a linked scene or a model, and how each was when they were read.
type Looked = (Arc<BTreeSet<PathBuf>>, Vec<linked::Seen>);

/// The nodes of a scene that were asked for so far, and all before them. Kept from version to version, so only what changed is
/// looked at again.
pub(crate) struct Plan {
    pub codes: Codes,
    pub within: Within,
    found: HashMap<Name, Arc<Spec>>,
    /// The same at other frames, where a node holds what comes before it. Only as long as the frame is the same.
    held: HashMap<Name, HashMap<u64, Arc<Spec>>>,
    /// Those that change with the frame, and the frames at which they are as they were found.
    timed: HashMap<Name, Frames>,
    /// Those that see through the camera.
    viewers: HashSet<Name>,
    /// Those that read other objects, with what they found at each frame they were asked for.
    readers: HashMap<Name, HashMap<u64, Result<Vec<Other>, Wrong>>>,
    /// What comes into the end of each camera's nodes over its shot.
    shots: HashMap<Name, Taken>,
    /// Those that get the name of a file by a wire.
    pub named: HashSet<Name>,
    /// Those that show another scene or a model file, with the files that come into it, as they were.
    linked: HashMap<Name, Vec<Looked>>,
    /// Those that hang on the pass of a simulation, and which of them feel the others.
    steppers: HashMap<Name, bool>,
    /// By node or object: whose expressions read its settings, or looked for it in vain.
    pub read_by: HashMap<User, HashSet<Name>>,
    /// The world of each simulation that was looked at in this version, by its end.
    pub worlds: HashMap<Name, Result<World, Wrong>>,
    /// The keys of their frames.
    pub chains: HashMap<Name, Chain>,
}

impl Plan {
    pub fn new(codes: &Codes, within: Within) -> Plan {
        Plan {
            codes: codes.clone(),
            within,
            found: HashMap::new(),
            held: HashMap::new(),
            timed: HashMap::new(),
            viewers: HashSet::new(),
            readers: HashMap::new(),
            shots: HashMap::new(),
            named: HashSet::new(),
            linked: HashMap::new(),
            read_by: HashMap::new(),
            steppers: HashMap::new(),
            worlds: HashMap::new(),
            chains: HashMap::new(),
        }
    }

    pub fn scene(&self) -> &Scene {
        self.within.opened.own()
    }

    pub fn time(&self) -> Time {
        self.within.time
    }

    pub fn nodes(&self) -> usize {
        self.found.len()
    }

    pub fn go_to(&mut self, scene: Scene, time: Time) {
        let before = self.within.scene().clone();
        let changed = Arc::make_mut(&mut self.within.opened).go_to(scene);
        self.differs(&before, changed);
        self.turn_to(time);
    }

    /// The same for a scene that was just made from this one, when it is known which nodes may be others.
    pub fn go_on(&mut self, scene: Scene, changed: Vec<Name>) {
        let before = self.within.scene().clone();
        let changed = Arc::make_mut(&mut self.within.opened).go_on(scene, changed);
        self.differs(&before, changed);
    }

    /// The same for a scene that another plan opened, and where it differs. Says whether anything found here counts no more.
    pub fn follow(&mut self, opened: Arc<Opened>, changed: Vec<Name>) -> bool {
        let before = std::mem::replace(&mut self.within.opened, opened);
        self.differs(before.all(), changed)
    }

    /// Goes to another moment.
    pub fn turn_to(&mut self, time: Time) {
        if self.within.time == time {
            return;
        }
        let same_pace = self.within.time.fps == time.fps;
        let others = self.timed.extract_if(|_, frames| !same_pace || !frames.has(time.frame));
        let changed = others.map(|(name, _)| name).collect();
        self.held.clear();
        self.within.time = time;
        self.forget(changed);
    }

    /// Goes to another pass of a simulation.
    pub fn step(&mut self, step: Step) {
        let before = self.within.step.replace(step);
        let now = self.within.step.as_ref().expect("just put there");
        let [other_key, other_pace] = match before {
            Some(before) => [before.key != now.key, before.seconds != now.seconds],
            None => [true; 2],
        };
        let changed = self.steppers.extract_if(|_, feels| other_pace || *feels && other_key);
        let changed = changed.map(|(name, _)| name).collect();
        self.forget(changed);
    }

    /// The nodes of this plan that feel others in a simulation.
    pub fn feelers(&self) -> impl Iterator<Item = &Name> {
        self.steppers.iter().filter(|(_, feels)| **feels).map(|(name, _)| name)
    }

    /// The simulations found here. What comes before one is in plans of its own, so nothing here tells that it changed.
    fn ends(&self) -> Vec<Name> {
        let nodes = self.within.scene().nodes();
        let is_end = |name: &&Name| nodes.get(name).is_some_and(|n| *n.kind == *world::END);
        self.timed.keys().filter(is_end).cloned().collect()
    }

    fn differs(&mut self, before: &Scene, mut changed: Vec<Name>) -> bool {
        self.worlds.clear();
        let opened = self.within.opened.clone();
        self.chains.retain(|_, chain| chain.follow(&opened, &changed).is_ok());
        let scene = opened.all();
        // a camera also goes by objects and by the size of the picture
        let same = before.stamp() == scene.stamp() && before.top("render") == scene.top("render");
        let nodes_differ = !changed.is_empty();
        // which camera is in use, and where, hangs on much: it is looked at anew
        changed.extend(self.viewers.drain());
        if !same || nodes_differ {
            let all = std::mem::take(&mut self.readers);
            for (name, found) in all {
                let at = |frame: &u64| self.within.time.at(f64::from_bits(*frame));
                // one that has begun to move may still stand where it stood at this frame
                let rests = |scene: &Scene| {
                    let node = scene.nodes().get(&name);
                    let kind = node.and_then(|n| scene.kind(n));
                    node.zip(kind)
                        .is_some_and(|(n, kind)| rest(scene, kind, |id| n.setting(id).unwrap_or(&Value::Null)))
                };
                let same_pace = rests(before) == rests(scene);
                // after a flight through many frames it is quicker to begin anew than to compare them all
                if found.len() <= 8
                    && same_pace
                    && found
                        .iter()
                        .all(|(frame, was)| others(scene, &self.codes, &name, at(frame)) == *was)
                {
                    self.readers.insert(name, found);
                } else {
                    changed.push(name);
                }
            }
        }
        for (name, shot) in &mut self.shots {
            if shot.waits.follow(opened.clone(), changed.clone()) {
                shot.from = None;
            }
            if !same {
                let stays = |id: &Name| object(before, id) == object(scene, id);
                shot.tracks.retain(|_, track| track.holds(nodes_differ, stays));
                changed.push(name.clone());
            }
        }
        if before.home() != scene.home() {
            changed.extend(self.named.drain());
        }
        // a wire of a node that is new or of another type now may have led nowhere before
        let kind = |scene: &Scene, name| scene.nodes().get(name).map(|n| (n.kind.clone(), n.version()));
        let other = changed.iter().filter(|name| kind(scene, name) != kind(before, name));
        let after = other.flat_map(|name| scene.wires_out(name).map(|w| w.to.clone()));
        let after: Vec<Name> = after.collect();
        changed.extend(after);
        let others = self.read_by.keys().filter(|read| match read {
            User::Object(id) => object(before, id) != object(scene, id),
            _ => false, // nodes are among those that differ
        });
        let others: Vec<User> = others.cloned().collect();
        for object in others {
            changed.extend(self.read_by.remove(&object).into_iter().flatten());
        }
        changed.extend(self.ends());
        self.forget(changed)
    }

    /// Other things are given from outside now.
    pub fn give(&mut self, given: HashMap<Name, Given>) {
        let old = std::mem::replace(&mut self.within.given, Arc::new(given));
        let new = self.within.given.clone();
        let differs = |name: &&Name| old.get(*name).map(|g| g.key) != new.get(*name).map(|g| g.key);
        let mut changed: Vec<Name> = old.keys().chain(new.keys()).filter(differs).cloned().collect();
        if !changed.is_empty() {
            self.worlds.clear();
            self.chains.clear();
            changed.extend(self.shots.drain().map(|(name, _)| name));
            changed.extend(self.ends());
        }
        self.forget(changed);
    }

    /// Whether a file has changed that a linked scene or a model is made from. What shows it is looked at anew, the next time somebody asks.
    pub fn look_again(&mut self) -> bool {
        let mut known: HashMap<&Path, linked::Seen> = HashMap::new();
        let mut changed = vec![];
        for (name, all) in &self.linked {
            let mut all = all.iter().flat_map(|(files, before)| files.iter().zip(before));
            if all.any(|(file, before)| *known.entry(file).or_insert_with(|| linked::seen(file)) != *before) {
                changed.push(name.clone());
            }
        }
        let any = !changed.is_empty();
        self.forget(changed);
        any
    }

    pub fn has_links(&self) -> bool {
        !self.linked.is_empty()
    }

    /// Looks at these and all that hangs on them anew, the next time somebody asks. Says whether any was known.
    fn forget(&mut self, mut changed: Vec<Name>) -> bool {
        let mut any = false;
        let mut cameras = HashSet::new();
        while let Some(name) = changed.pop() {
            let readers = self.read_by.remove(&User::Node(name.clone())).into_iter().flatten();
            changed.extend(readers);
            // no wire leads to whoever reads the object that shows it
            let reads = |found: &HashMap<_, Result<Vec<Other>, _>>| {
                let mut all = found.values().flatten().flatten();
                all.any(|other| other.shown.as_ref().is_some_and(|(node, _)| *node == name))
            };
            changed.extend(
                self.readers
                    .iter()
                    .filter(|(_, found)| reads(found))
                    .map(|(n, _)| n.clone()),
            );
            // One that nobody asked for has nothing behind it that somebody asked for.
            let held = self.held.remove(&name).is_some();
            self.linked.remove(&name);
            self.readers.remove(&name);
            // whoever comes after a camera hangs on what comes before it
            let handed = self.is_camera(&name) && cameras.insert(name.clone());
            if self.found.remove(&name).is_some() || held {
                any = true;
                changed.extend(self.gives_through(&name));
            } else if !handed {
                continue;
            }
            changed.extend(self.within.scene().wires_out(&name).map(|w| w.to.clone()));
        }
        any
    }

    /// The asset that has this node inside and gives on what it makes, without a wire.
    fn gives_through(&self, name: &str) -> Option<Name> {
        let (outer, inner) = name.rsplit_once('/')?;
        let (outer, node) = self.within.scene().nodes().full(outer)?;
        let asset = self.within.scene().asset(node)?;
        asset
            .outputs
            .iter()
            .any(|(from, _)| **from == *inner)
            .then(|| outer.clone())
    }

    /// What there is to do for a node.
    pub fn spec(&mut self, name: &Name) -> Arc<Spec> {
        self.spec_at(name, None)
    }

    fn known(&self, name: &Name, at: Option<f64>) -> Option<&Arc<Spec>> {
        match at {
            None => self.found.get(name),
            Some(at) => self.held.get(name)?.get(&at.to_bits()),
        }
    }

    /// At the frame it is, or at another. Goes as deep as the graph is, with a list of its own.
    fn spec_at(&mut self, name: &Name, at: Option<f64>) -> Arc<Spec> {
        if let Some(known) = self.known(name, at) {
            return known.clone();
        }
        // each node on the way with its frame, what comes into it and at which, and how much of that was looked at
        let mut path = vec![(name.clone(), at, self.before(name, at), 0)];
        let key = |name: &Name, at: Option<f64>| (name.clone(), at.map(f64::to_bits));
        let mut on_path = HashMap::from([(key(name, at), 0)]);
        let mut circle: HashSet<(Name, Option<u64>)> = HashSet::new();
        while let Some((_, _, before, done)) = path.last_mut() {
            if let Some((_, from, _)) = before.all.get(*done) {
                *done += 1;
                let (from, at) = (from.clone(), before.at);
                if self.known(&from, at).is_some() {
                    continue;
                }
                if let Some(start) = on_path.get(&key(&from, at)) {
                    circle.extend(path[*start..].iter().map(|(name, at, ..)| key(name, *at)));
                } else {
                    on_path.insert(key(&from, at), path.len());
                    let before = self.before(&from, at);
                    path.push((from, at, before, 0));
                }
                continue;
            }
            let Some((here, at, before, _)) = path.pop() else { break };
            on_path.remove(&key(&here, at));
            let spec = if circle.contains(&key(&here, at)) {
                let title = self.within.scene().title(&here).as_str().into();
                cannot(&here, title, Wrong::Failed(CIRCLE.into()))
            } else {
                self.make(&here, at, before)
            };
            match at {
                None => drop(self.found.insert(here, Arc::new(spec))),
                Some(at) => {
                    let held = self.held.entry(here).or_default();
                    held.insert(at.to_bits(), Arc::new(spec));
                }
            }
        }
        self.known(name, at).expect("just worked out").clone()
    }

    fn time_at(&self, at: Option<f64>) -> Time {
        Time {
            frame: at.unwrap_or(self.within.time.frame),
            ..self.within.time
        }
    }

    /// What comes into a node, and the frame that is from.
    fn before(&mut self, name: &Name, at: Option<f64>) -> Before {
        let node = self.within.scene().nodes().get(name);
        let code = node.and_then(|n| self.codes.get(&*n.kind));
        let given = self.within.given.contains_key(name);
        if code.is_some_and(|code| matches!(code.sort, Sort::Simulated)) && !given {
            return self.before_simulated(name, at);
        }
        if self.is_camera(name) && !given {
            return Before { all: vec![], at }; // it has a plan of its own
        }
        let mut all = self.wired(name);
        let node = self.within.scene().nodes().get(name);
        let code = node.and_then(|n| self.codes.get(&*n.kind));
        if let Some(kind) = node.and_then(|n| self.within.scene().kind(n)) {
            let reads = code.map_or(&[][..], |code| code.reads);
            all.retain(|(into, ..)| {
                let input = kind.inputs.get(*into);
                !input.is_some_and(|i| reads.iter().any(|r| matches!(r, Reads::Not(id) if **id == *i.id)))
            });
        }
        if let Some(node) = node.filter(|n| !n.muted() && !given)
            && code.is_some_and(|code| code.reads.contains(&Reads::Camera))
            && let Some(camera) = camera::in_use(self.within.scene(), self.time_at(at).frame)
        {
            let kind = self.within.scene().kind(node).expect("it has code");
            all.push((kind.inputs.len(), camera, 0)); // behind its own inputs, as if a wire were there
        }
        if node.is_some_and(|n| !n.muted()) && !given && code.is_some_and(|code| code.reads.iter().any(is_of_objects)) {
            let (own, time) = (all.len(), self.time_at(at));
            let found = others(self.within.scene(), &self.codes, name, time);
            let some = found.as_deref().unwrap_or_default().iter().enumerate();
            all.extend(some.filter_map(|(i, other)| Some((own + i, other.shown.clone()?.0, other.shown.as_ref()?.1))));
            let known = self.readers.entry(name.clone()).or_default();
            known.insert(time.frame.to_bits(), found);
            return Before { all, at };
        }
        let (
            Some(node),
            Some(NodeCode {
                sort: Sort::Held(frame),
                ..
            }),
        ) = (node, code)
        else {
            return Before { all, at };
        };
        if node.muted() || all.is_empty() {
            return Before { all, at };
        }
        self.timed.insert(name.clone(), Frames::NONE);
        let time = self.time_at(at);
        let kind = self.within.scene().kind(node).expect("it has code");
        let setting = |id: &str| {
            let setting = kind.setting(id).expect("a setting of this type");
            setting_at(self.within.scene(), name, node, setting, time, None)
        };
        let held = frame(&setting, time);
        let same = held == self.within.time.frame;
        Before {
            all,
            at: (!same).then_some(held),
        }
    }

    /// Until a simulation begins, its end gives what its start gives. After that nothing comes before it that has to be there.
    fn before_simulated(&mut self, end: &Name, at: Option<f64>) -> Before {
        self.timed.insert(end.clone(), Frames::NONE);
        let frame = self.time_at(at).frame.floor();
        let baked = self
            .within
            .scene()
            .nodes()
            .get(end)
            .is_some_and(|n| n.all().get(BAKED).is_some());
        let first = if baked { None } else { self.first_of(end) };
        let all = match first {
            Some((start, first)) if frame <= first as f64 => {
                // it is not needed yet, but whoever plays from here has to know of it. What is wrong with it is said behind this frame
                let _ = self.run_of(end);
                vec![(0, start.clone(), 0), (1, start, 1)]
            }
            _ => vec![],
        };
        Before {
            all,
            at: (frame != self.within.time.frame).then_some(frame),
        }
    }

    /// A frame of a simulation behind its first.
    fn simulated(&mut self, end: &Name, title: Name, frame: f64) -> Spec {
        if !self.within.links.is_empty() {
            // its frames lie beside its own scene, and only that one makes them
            let why =
                "A simulation in a linked scene can't be shown yet. Copy its nodes into this scene to have it here";
            let mut spec = cannot(end, title, Wrong::Failed(why.into()));
            spec.frames = Frames::NONE;
            return spec;
        }
        let frame = frame.floor() as i64;
        let node = self.within.scene().nodes().get(end).expect("it is worked out");
        let kept = if let Some(baked) = node.all().get(BAKED) {
            let Some(id) = baked.text().and_then(orrastra_store::Sum::read) else {
                return cannot(
                    end,
                    title,
                    Wrong::Failed("What it says of its bake can't be read. Free the bake".into()),
                );
            };
            Kept::Baked { id, frame }
        } else {
            let time = Time {
                frame: self.within.time.frame.max(frame as f64),
                ..self.within.time
            };
            let now = std::mem::replace(&mut self.within.time, time);
            let run = self.run_of(end);
            self.within.time = now;
            match run {
                Err(why) => return cannot(end, title, why),
                Ok(run) => Kept::Run(Box::new(Wish {
                    scene: self.scene().clone(),
                    fps: self.within.time.fps,
                    part: end.clone(),
                    frame,
                    run,
                    codes: self.codes.clone(),
                })),
            }
        };
        Spec {
            node: end.clone(),
            title,
            key: kept.key(),
            how: How::Kept(kept),
            inputs: vec![],
            frames: Frames::NONE,
            passing: false,
        }
    }

    /// The inputs of a node that count: which one, the node its wire comes from, and by which output. The first wire of an input
    /// that takes one.
    pub fn wired(&self, name: &Name) -> Vec<(usize, Name, usize)> {
        let scene = self.within.scene();
        let Some((node, to)) = scene.nodes().get(name).and_then(|n| Some((n, scene.kind(n)?))) else {
            return vec![];
        };
        if let Some(asset) = self.opened_asset(name) {
            return asset;
        }
        let known = self.codes.contains_key(&*to.id);
        // one that is left out only hands on
        let hands_on = !known && node.muted();
        if self.within.given.contains_key(name) || !known && !hands_on && !skips(to) {
            return vec![];
        }
        let mut all: Vec<(usize, Name, usize)> = vec![];
        for wire in scene.wires_in(name).filter(|w| !w.muted()) {
            let from = scene.nodes().get(&wire.from).and_then(|n| scene.kind(n));
            let out = from.map(|from| from.outputs.iter().position(|o| o.id == wire.out));
            let Some(into) = to.inputs.iter().position(|i| i.id == wire.into) else {
                continue; // a wire to nowhere: files can hold it
            };
            if !known && !hands_on && *to.inputs[into].carries != *"field" {
                continue;
            }
            // of a type that no Orrastra has had, nobody knows the outputs
            let out = match out {
                Some(None) => continue,
                Some(Some(out)) => out,
                None if scene.nodes().get(&wire.from).is_none() && !to.inputs[into].keeps_places() => continue,
                None => 0,
            };
            let Some((from, out)) = self.through_cameras(&wire.from, out) else {
                continue;
            };
            if to.inputs[into].many || all.iter().all(|(i, ..)| *i != into) {
                all.push((into, from, out));
            }
        }
        all
    }

    fn is_camera(&self, name: &str) -> bool {
        let node = self.within.scene().nodes().get(name).filter(|n| !n.muted());
        let code = node.and_then(|n| self.codes.get(&*n.kind));
        code.is_some_and(|code| matches!(code.sort, Sort::Shot))
    }

    /// Where a wire begins. Nodes can go on behind the end of a camera: they take what comes into it.
    fn through_cameras(&self, from: &Name, out: usize) -> Option<(Name, usize)> {
        let (mut from, mut out, mut seen) = (from.clone(), out, HashSet::new());
        while self.is_camera(&from) {
            if !seen.insert(from.clone()) {
                return None;
            }
            (from, out) = self.first_wire(&from)?;
        }
        Some((from, out))
    }

    /// Where the wire into a node with one input begins.
    fn first_wire(&self, name: &str) -> Option<(Name, usize)> {
        let scene = self.within.scene();
        let mut wires = scene.wires_in(name).filter(|w| !w.muted());
        wires.find_map(|wire| {
            let kind = scene.kind(scene.nodes().get(&wire.from)?)?;
            let out = kind.outputs.iter().position(|o| o.id == wire.out)?;
            Some((wire.from.clone(), out))
        })
    }

    /// What comes into the end of a camera's nodes at each of so many frames, once when nothing in it moves. The key also says where the
    /// objects are that it goes by. Both are kept: a long shot has many frames, and most changes are elsewhere.
    fn shot(&mut self, camera: &Name, many: usize) -> (Arc<[Output]>, Option<Key>) {
        let Some((first, out)) = self
            .first_wire(camera)
            .and_then(|(n, out)| self.through_cameras(&n, out))
        else {
            return (Arc::new([]), None);
        };
        let fps = self.within.time.fps;
        let known = self.shots.remove(camera).filter(|t| t.waits.time().fps == fps);
        let mut taken = known.unwrap_or_else(|| Taken {
            waits: Plan::new(
                &self.codes,
                Within {
                    time: camera::frames(fps, 1)[0],
                    ..self.within.clone()
                },
            )
            .into(),
            from: None,
            tracks: HashMap::new(),
        });
        let wired = (first, out, many);
        let from = taken.from.take().filter(|from| from.wired == wired);
        let from = from.unwrap_or_else(|| Incoming::of(&mut taken.waits, wired));
        let mut key = KeyMaker::new("shot");
        key.key(&from.key);
        let scene = self.within.scene();
        let mut old = std::mem::take(&mut taken.tracks);
        for name in &from.follows {
            let Some(track) = camera::Track::of(scene, camera, name, fps, many, old.remove(name)) else {
                key.text(name); // which one is missing makes another shot
                continue;
            };
            key.key(&track.key);
            taken.tracks.insert(name.clone(), track);
        }
        let all = from.all.clone();
        taken.from = Some(from);
        self.shots.insert(camera.clone(), taken);
        (all, Some(key.done()))
    }

    /// The same for an asset: what comes into it is what its outputs give, from the nodes inside.
    pub fn opened_asset(&self, name: &Name) -> Option<Vec<(usize, Name, usize)>> {
        let scene = self.within.scene();
        let node = scene.nodes().get(name).filter(|n| !n.muted())?;
        let asset = scene.asset(node)?;
        if self.within.opened.shut(name).is_some() {
            return Some(vec![]);
        }
        let from = asset.outputs.iter().enumerate().filter_map(|(i, (inner, out))| {
            let (id, inner) = scene.nodes().full(&format!("{name}/{inner}"))?;
            let out = scene.kind(inner)?.outputs.iter().position(|o| o.id == *out)?;
            Some((i, id.clone(), out))
        });
        Some(from.collect())
    }

    /// What an output of a node that was looked at gives, and by which output. Of an asset it is what the node inside gives, so
    /// nobody waits for what its other outputs hang on, or breaks with it.
    fn comes(&self, from: &Name, at: Option<f64>, out: usize) -> (Arc<Spec>, usize) {
        let spec = self.known(from, at).expect("worked out before");
        let scene = self.within.scene();
        let asset = scene.nodes().get(from).is_some_and(|n| scene.asset(n).is_some());
        match spec.inputs.iter().find(|(output, ..)| *output == out) {
            Some((_, inner, out)) if asset && spec.is_through() => (inner.clone(), *out),
            _ => (spec.clone(), out),
        }
    }

    /// One that can't be worked out, but says what goes on without it.
    fn cannot(&self, name: &Name, title: Name, kind: &NodeKind, before: &Before, why: Wrong) -> Spec {
        let mut spec = cannot(name, title, why);
        let main = main_input(kind).and_then(|main| before.all.iter().find(|(into, ..)| *into == main));
        let Some((into, from, out)) = main else { return spec };
        let (from, out) = self.comes(from, before.at, *out);
        let mut key = KeyMaker::new("cannot go on");
        key.key(&spec.key).key(&from.key).number(out as u64);
        (spec.key, spec.frames, spec.passing) = (key.done(), from.frames, from.passing);
        spec.inputs.push((*into, from, out));
        spec
    }

    fn make(&mut self, name: &Name, at: Option<f64>, before: Before) -> Spec {
        let title = Name::from(self.within.scene().title(name).as_str());
        let now = self.time_at(at);
        if let Some(given) = self.within.given.get(name) {
            return Spec {
                node: name.clone(),
                title,
                key: given.key,
                how: How::There(given.data.clone()),
                inputs: vec![],
                frames: Frames::ALL,
                passing: self.within.step.is_some(),
            };
        }
        let opened = self.within.opened.clone();
        let scene = opened.all();
        let Some(node) = scene.nodes().get(name) else {
            // only its wires are left
            let title = scene.wires_out(name).find_map(|w| w.lost()).unwrap_or(name).clone();
            return cannot(name, title, Wrong::Failed("It is not in the scene".into()));
        };
        let Some(kind) = scene.kind(node) else {
            return cannot(name, title, Wrong::NotYet(node.kind.clone()));
        };
        let muted = node.muted();
        if scene.asset(node).is_some() && !muted {
            let mut key = KeyMaker::new("asset");
            let mut inputs = vec![];
            for (output, _) in kind.outputs.iter().enumerate() {
                let from = before.all.iter().find(|(i, ..)| *i == output);
                let Some((_, from, out)) = from else {
                    let why = self.within.opened.shut(name).unwrap_or("Something in it is missing");
                    return cannot(name, title, Wrong::Failed(why.into()));
                };
                let (from, out) = self.comes(from, before.at, *out);
                key.key(&from.key).number(out as u64);
                inputs.push((output, from, out));
            }
            let frames = inputs
                .iter()
                .fold(Frames::ALL, |all, (_, from, _)| all.and(from.frames));
            return Spec {
                node: name.clone(),
                title,
                key: key.done(),
                how: How::Through,
                passing: inputs.iter().any(|(_, from, _)| from.passing),
                inputs,
                frames,
            };
        }
        if self
            .codes
            .get(&*kind.id)
            .is_some_and(|code| matches!(code.sort, Sort::Simulated))
        {
            if before.all.is_empty() {
                return self.simulated(name, title, now.frame);
            }
            let known = |(i, from, out)| {
                let (spec, out) = self.comes(&from, before.at, out);
                (i, spec, out)
            };
            let inputs: Vec<_> = before.all.into_iter().map(known).collect();
            return Spec {
                node: name.clone(),
                title,
                key: inputs[0].1.key.beside("not begun"),
                how: How::Through,
                passing: inputs[0].1.passing,
                inputs,
                frames: Frames::NONE,
            };
        }
        let code = match self.codes.get(&*kind.id) {
            Some(code) => *code,
            None if muted => &SKIPPED,
            None if skips(kind) => &SKIPPED,
            None => return self.cannot(name, title, kind, &before, Wrong::NotYet(kind.name.clone())),
        };
        let mut reads = vec![];
        let settings = kind
            .settings
            .iter()
            .map(|s| setting_at(scene, name, node, s, now, Some(&mut reads)));
        let settings: Vec<Value> = settings.collect();
        let changes = moves(scene, node);
        let setting = |id: &str| -> &Value {
            let at = kind.settings.iter().position(|s| *s.id == *id);
            &settings[at.expect("a setting of this type")]
        };
        let (mut time, mut frames) = (None, Frames::ALL);
        for reads in code.reads.iter().filter(|_| !muted) {
            match reads {
                Reads::Time => (time, frames) = (Some(now), Frames::NONE),
                Reads::TimeUnless0(id) if !is_zero(setting(id)) => {
                    (time, frames) = (Some(now), Frames::NONE);
                }
                Reads::Motion => {
                    frames = still_frames(&setting, now);
                    // one frame stands for all at which it is still, so they share a key
                    let frame = [frames.from, frames.to].into_iter().find(|f| f.is_finite());
                    time = Some(now.at(frame.unwrap_or(now.frame)));
                }
                Reads::Id
                | Reads::TimeUnless0(_)
                | Reads::File(_)
                | Reads::Model(_)
                | Reads::Picture(_)
                | Reads::Scene(_)
                | Reads::Not(_)
                | Reads::Camera
                | Reads::Objects
                | Reads::Places(_)
                | Reads::Past(_)
                | Reads::Step
                | Reads::World => {}
            }
        }
        let mut beside = vec![]; // the other files of a model
        for read in code.reads.iter().filter(|_| !muted) {
            let Reads::Model(path) = *read else { continue };
            time = Some(now.at(0.0));
            let path = outside::at_frame(setting(path).text().unwrap_or_default(), now.frame);
            if !outside::is_full(&path) || outside::waits(&path).is_some() {
                continue;
            }
            // one that can't be read says so when it is worked out
            if let Ok(model) = models::opened(Path::new(&path), now.fps) {
                let number = |id: &str| setting(id).number().unwrap_or_default();
                let names = setting("objects").text().unwrap_or_default();
                let (at, of) = models::plays(&model, names, ["offset", "speed"].map(number), now);
                (time, frames) = (Some(at), of);
                beside = model.files[1..].to_vec();
            } else {
                beside = models::beside(Path::new(&path));
            }
            let files: BTreeSet<_> = beside.iter().cloned().chain([PathBuf::from(&path)]).collect();
            let seen = files.iter().map(|file| linked::seen(file)).collect();
            self.linked.insert(name.clone(), vec![(Arc::new(files), seen)]);
        }
        let mut links = vec![];
        for read in code.reads.iter().filter(|_| !muted) {
            let Reads::Scene(path) = *read else { continue };
            let path = setting(path).text().unwrap_or_default();
            match look(&self.codes, path, now, &self.within.links) {
                Ok(look) => links.push(look),
                Err((e, files)) => {
                    let files = Arc::new(files);
                    let seen = files.iter().map(|file| linked::seen(file)).collect();
                    self.linked.insert(name.clone(), vec![(files, seen)]);
                    return self.cannot(name, title, kind, &before, Wrong::Failed(format!("{e:#}").into()));
                }
            }
        }
        if links.iter().any(|look| !look.still) {
            (time, frames) = (Some(now), Frames::NONE);
        }
        let mut seen = None;
        if !muted && code.reads.contains(&Reads::Camera) {
            self.viewers.insert(name.clone());
            let by_node = before.all.iter().find(|(into, ..)| *into == kind.inputs.len());
            seen = Seen::of(scene, by_node.map(|(_, camera, _)| camera), now);
            if by_node.is_some() {
                (time, frames) = (Some(now), Frames::NONE);
            }
            if !scene
                .top("markers")
                .and_then(Value::list)
                .unwrap_or_default()
                .is_empty()
            {
                frames = Frames::NONE; // one of them may cut to another camera
            }
        }
        let mut placed = vec![];
        if !muted && code.reads.iter().any(is_of_objects) {
            let found = self.readers.get(name).and_then(|all| all.get(&now.frame.to_bits()));
            match found.expect("looked for before") {
                Ok(all) => placed = all.iter().map(|other| other.place).collect(),
                Err(why) => return self.cannot(name, title, kind, &before, why.clone()),
            }
            if !rest(scene, kind, setting) {
                frames = Frames::NONE;
            }
        }
        let mut past = Past::default();
        for read in code.reads.iter().filter(|_| !muted) {
            let Reads::Past(ids) = *read else { continue };
            past = before_now(scene, node, kind, ids, now);
        }
        let mut shot: Arc<[Output]> = Arc::new([]);
        let mut shot_key = None;
        if matches!(code.sort, Sort::Shot) && !muted {
            let many = camera::long_enough(now.frame);
            (shot, shot_key) = self.shot(name, many);
            let last = (camera::FIRST + many as i64 - 1) as f64;
            time = Some(now.at(last));
            frames = Frames {
                from: f64::NEG_INFINITY,
                to: last - 1.0,
            };
        }
        let feels = !muted && code.reads.contains(&Reads::World);
        let steps = feels || !muted && code.reads.contains(&Reads::Step);
        let step = steps.then(|| self.within.step.clone().unwrap_or_else(|| Step::alone(now)));
        let id = (!muted && code.reads.contains(&Reads::Id)).then(|| name.clone());
        let mut files = vec![];
        let mut frame = now.frame;
        let (mut by_wire, mut by_frame) = (false, false);
        for read in code.reads.iter().filter(|_| !muted) {
            let (Reads::File(id) | Reads::Model(id) | Reads::Picture(id) | Reads::Scene(id)) = *read else {
                continue;
            };
            let place = kind.settings.iter().position(|s| *s.id == *id);
            let path = place.and_then(|i| settings[i].text()).unwrap_or_default();
            let wired = kind.inputs.iter().position(|i| *i.id == *id);
            let wired = wired.is_some_and(|i| before.all.iter().any(|(into, ..)| *into == i));
            by_wire |= wired;
            by_frame |= wired || outside::has_frames(path);
            if matches!(read, Reads::Picture(_)) {
                let number = |id: &str| match setting(id) {
                    Value::Bool(on) => f64::from(*on),
                    value => value.number().unwrap_or_default(),
                };
                frame = film_frame(&number, now.frame);
            }
            let path = outside::at_frame(path, frame);
            match outside::has_tiles(&path) {
                // each counts for the key, and that one is missing too
                true => {
                    let tiles = outside::tiles(&path).into_iter();
                    files.extend(tiles.map(|(_, path)| (id, path.to_string_lossy().into_owned())));
                    files.push((id, path));
                }
                false => files.push((id, path)),
            }
        }
        let known = |(into, from, out)| {
            let (spec, out) = self.comes(&from, before.at, out);
            (into, spec, out)
        };
        let inputs: Vec<_> = before.all.into_iter().map(known).collect();

        let mut key = KeyMaker::new(&kind.id);
        let version = if self.within.plain { 0 } else { code.version };
        key.number(u64::from(version)).number(u64::from(muted));
        if !muted {
            // what a node holds is known by what comes in, and the same for as long as that is
            if !matches!(code.sort, Sort::Held(_)) {
                for (s, of) in settings.iter().zip(kind.settings.iter()) {
                    // that only says sooner what comes of the others
                    if !matches!(of.kind, Kind::Made) {
                        key.value(s);
                    }
                }
            }
        }
        if let Some(time) = time {
            key.number(time.frame.to_bits()).number(time.fps.to_bits());
        }
        if let Some(seen) = &seen {
            key.text(&Value::Map(seen.camera.clone()).write_short());
            key.text(&seen.carried.map_or(Value::Null, |m| m.value()).write_short());
        }
        for place in &placed {
            key.text(&place.map_or(Value::Null, |place| place.value()).write_short());
        }
        for x in past.of.iter().flat_map(|(_, all)| all) {
            key.number(x.to_bits());
        }
        if let Some(shot) = &shot_key {
            key.key(shot);
        }
        if matches!(code.sort, Sort::Shot) && !muted {
            let [width, height] = ["width", "height"].map(setting);
            key.number(camera::aspect(scene, width, height).to_bits());
        }
        if let Some(id) = &id {
            key.text(id);
        }
        if let Some(step) = &step {
            key.number(step.seconds.to_bits());
            if feels {
                key.key(&step.key).text(name); // what it kept for itself is under its name
            }
            self.steppers.insert(name.clone(), feels);
            self.timed.entry(name.clone()).or_insert(Frames::ALL); // it is another one at another frame rate
        }
        if by_wire {
            self.named.insert(name.clone());
            // which file it is shows only when the wire is worked out, so what is in it can't be in the key: never used again
            static NEXT: LazyLock<AtomicU64> = LazyLock::new(|| {
                let now = SystemTime::now().duration_since(UNIX_EPOCH);
                AtomicU64::new(now.map_or(0, |d| d.as_nanos() as u64))
            });
            key.number(NEXT.fetch_add(1, Ordering::Relaxed));
        }
        if !links.is_empty() {
            let files = links.iter().map(|look| {
                key.bytes(&look.sum.0);
                let seen = look.files.iter().map(|file| linked::seen(file)).collect();
                (look.files.clone(), seen)
            });
            let files = files.collect();
            self.linked.insert(name.clone(), files);
        }
        let read = files.iter().filter(|_| links.is_empty()).map(|(_, path)| path.clone());
        let beside = beside.iter().map(|path| path.to_string_lossy().into_owned());
        for path in &read.chain(beside).collect::<Vec<_>>() {
            // with its date: of a big one not all is read
            if outside::waits(path).is_some() {
                key.number(1); // another key once the person lets it be looked at
                continue;
            }
            match Print::of(Path::new(path)) {
                Ok(print) => key.number(print.date as u64).bytes(&print.sum.0),
                Err(_) => key.number(0),
            };
        }
        for (into, from, out) in &inputs {
            key.number(*into as u64).key(&from.key).number(*out as u64);
        }
        let within = matches!(code.sort, Sort::Upstream | Sort::Shot) && !muted;
        let passing = self.within.step.is_some() && (feels || inputs.iter().any(|(_, from, _)| from.passing));
        let how = How::Code {
            step,
            code,
            kind,
            settings: settings.into(),
            muted,
            time,
            id,
            frame,
            files: files.into(),
            camera: seen.map(Box::new),
            placed: placed.into(),
            past: past.into(),
            shot,
            names: by_wire.then(|| Box::new(scene.clone())),
            within: within.then(|| {
                Box::new(Within {
                    time: now,
                    ..self.within.clone()
                })
            }),
        };
        let held = matches!(code.sort, Sort::Held(_));
        if by_frame || !muted && (changes || held) {
            frames = Frames::NONE;
        }
        if frames != Frames::ALL {
            // it may be known at another frame as well, where a node holds it
            let known = self.timed.entry(name.clone()).or_insert(frames);
            *known = known.and(frames);
        }
        let frames = inputs.iter().fold(frames, |all, (_, from, _)| all.and(from.frames));
        for read in reads {
            self.read_by.entry(read).or_default().insert(name.clone());
        }
        Spec {
            node: name.clone(),
            title,
            key: key.done(),
            how,
            inputs,
            frames,
            passing,
        }
    }
}

/// A speed of nothing, along each axis where it has them.
fn is_zero(speed: &Value) -> bool {
    let is = |x: &Value| x.number() == Some(0.0);
    speed.list().map_or_else(|| is(speed), |all| all.iter().all(is))
}

/// Another object that a node reads: the node it shows and by which output, where its solid is asked for, and where it stands from there.
#[derive(Clone, Debug, PartialEq)]
struct Other {
    shown: Option<(Name, usize)>,
    place: Option<Matrix>,
}

fn is_of_objects(reads: &Reads) -> bool {
    matches!(reads, Reads::Objects | Reads::Places(_))
}

/// The objects whose solids or places a node reads. One that is gone counts for nothing, as does all when the one is gone they are seen from.
fn others(scene: &Scene, codes: &Codes, name: &Name, time: Time) -> Result<Vec<Other>, Wrong> {
    let Some(node) = scene.nodes().get(name) else {
        return Ok(vec![]);
    };
    let word = |id: &str| node.setting(id).and_then(Value::text).unwrap_or_default();
    let (one, among, from) = (word("object"), word("collection"), word("from"));
    let mut places = crate::channels::places(scene, time);
    let here = match from {
        "" => Some(Matrix::NONE),
        from => places.world(from).and_then(|world| world.back()),
    };
    let Some(here) = here else { return Ok(vec![]) };
    let reads = codes.get(&*node.kind).map_or(&[][..], |code| code.reads);
    if let Some(settings) = reads.iter().find_map(|reads| match reads {
        Reads::Places(settings) => Some(settings),
        _ => None,
    }) {
        let mut one = |setting: &&str| {
            let named = word(setting);
            // an old scene may name the node that an object shows
            let shows = || scene.objects_of(named).next().filter(|_| !named.is_empty());
            let id = scene.objects().full(named).map(|(id, _)| id).or_else(shows);
            let stands = id.and_then(|id| places.world_and_origin(id));
            let place = stands.map(|(_, at)| here.of(&Matrix { at, ..Matrix::NONE }));
            Other { shown: None, place }
        };
        return Ok(settings.iter().map(&mut one).collect());
    }
    let own = scene.objects().full(from).map(|(id, _)| id);
    let named = scene.objects().full(one).filter(|_| !one.is_empty()).into_iter();
    let members = scene.members(among).map(|(id, object)| (id, &**object));
    let mut all = vec![];
    for (id, object) in named.chain(members).filter(|(id, _)| Some(*id) != own) {
        let Some(shown) = object.node() else { continue };
        let kind = scene.nodes().get(shown).and_then(|n| scene.kind(n));
        let out = kind.and_then(|k| k.outputs.iter().position(|o| *o.carries == *"field"));
        let Some(out) = out else {
            let why = format!(
                "{} is no solid, so nothing can be cut or joined with it",
                scene.label(id)
            );
            return Err(Wrong::Failed(why.as_str().into()));
        };
        let Some(world) = places.world(id).filter(|world| world.back().is_some()) else {
            continue; // flat: there is nothing of it
        };
        let other = Other {
            shown: Some((shown.clone(), out)),
            place: Some(here.of(&world)),
        };
        if !all.contains(&other) {
            all.push(other);
        }
    }
    Ok(all)
}

/// Whether the objects that a node reads stand still, with all that they go by.
fn rest<'a>(scene: &Scene, kind: &NodeKind, setting: impl Fn(&str) -> &'a Value) -> bool {
    let word = |id: &str| setting(id).text().unwrap_or_default();
    let mut left: Vec<&Name> = vec![];
    for of in &kind.settings {
        match of.kind {
            Kind::Object => left.extend(scene.objects().full(word(&of.id)).map(|(id, _)| id)),
            Kind::Collection => left.extend(scene.members(word(&of.id)).map(|(id, _)| id)),
            _ => {}
        }
    }
    let mut seen: HashSet<&Name> = HashSet::new();
    while let Some(id) = left.pop() {
        let Some(object) = scene.objects().get(id).filter(|_| seen.insert(id)) else {
            continue;
        };
        let by = scene.goes_by(object);
        // what goes along with a shape goes by the nodes that move it too
        let moves = |id: &&Name| scene.objects().get(id).is_some_and(|o| o.node().is_some());
        let changes = ["action", "expr", "parent_later"];
        if changes.iter().any(|what| object.all().get(what).is_some()) || by.iter().any(moves) {
            return false;
        }
        left.extend(by);
    }
    true
}

/// An object and its keys, by address: other ones may say something else.
fn object(scene: &Scene, id: &Name) -> [Option<*const ()>; 2] {
    let object = scene.objects().get(id);
    let action = object.and_then(|o| scene.actions().get(o.action()?));
    [
        object.map(|o| Arc::as_ptr(o).cast()),
        action.map(|a| Arc::as_ptr(a).cast()),
    ]
}

/// What a node that sees through the camera has to know.
#[derive(Clone)]
pub(crate) struct Seen {
    /// The size of the picture, and the camera of the render settings when that is the one in use.
    pub camera: Map,
    /// How the camera in use is carried along, when it is made of nodes. Its path comes in behind the node's own inputs.
    pub carried: Option<Matrix>,
}

impl Seen {
    fn of(scene: &Scene, node: Option<&Name>, now: Time) -> Option<Seen> {
        let render = scene.top("render")?.map()?;
        let mut camera = match node {
            Some(_) => Map::default(),
            None => render.map("camera")?.clone(),
        };
        for size in ["width", "height"] {
            camera.set(size, render.get(size)?.clone());
        }
        let carried = node.map(|node| camera::carried(scene, node, now));
        Some(Seen { camera, carried })
    }
}

/// What comes into the end of a camera's nodes at each frame.
struct Taken {
    /// A plan of its own, which knows the nodes before it at every frame.
    waits: Box<Plan>,
    from: Option<Incoming>,
    /// Where the objects are that its nodes go by, by the names they are called there.
    tracks: HashMap<String, camera::Track>,
}

/// What a camera's nodes give at each frame.
struct Incoming {
    /// The node that is wired in, by which output, and for how many frames.
    wired: (Name, usize, usize),
    all: Arc<[Output]>,
    /// The objects they go by, as they call them.
    follows: Vec<String>,
    key: Key,
}

impl Incoming {
    fn of(waits: &mut Plan, wired: (Name, usize, usize)) -> Incoming {
        let (first, out, many) = &wired;
        let frames = camera::frames(waits.time().fps, *many);
        let start = waits.spec_at(first, Some(frames[0].frame));
        let still = start.frames == Frames::ALL;
        let mut follows: Vec<String> = vec![];
        let (mut left, mut seen) = (vec![&start], HashSet::new());
        while let Some(spec) = left.pop() {
            if let How::Code { kind, settings, .. } = &spec.how {
                follows.extend(camera::follows(kind, settings).into_iter().map(String::from));
            }
            left.extend(spec.inputs.iter().map(|(_, s, _)| s).filter(|s| seen.insert(s.key)));
        }
        follows.sort_unstable();
        follows.dedup();
        let mut all = vec![(start, *out)];
        if !still {
            let rest = frames[1..].iter();
            all.extend(rest.map(|time| (waits.spec_at(first, Some(time.frame)), *out)));
        }
        let mut key = KeyMaker::new("incoming");
        for (from, out) in &all {
            key.key(&from.key).number(*out as u64);
        }
        Incoming {
            key: key.done(),
            all: all.into(),
            follows,
            wired,
        }
    }
}

/// What comes into a node: which input, the node its wire comes from, and by which output.
struct Before {
    all: Vec<(usize, Name, usize)>,
    /// The frame it is from, when that is not the one that is asked for.
    at: Option<f64>,
}

const CIRCLE: &str = "Its wires go in a circle";

fn cannot(node: &Name, title: Name, why: Wrong) -> Spec {
    let mut key = KeyMaker::new("cannot");
    match &why {
        Wrong::Failed(text) => key.number(0).text(text),
        Wrong::NotYet(name) | Wrong::Waits(name) | Wrong::NotMade(name) => key.number(1).text(name),
    };
    key.text(&title);
    Spec {
        node: node.clone(),
        title,
        key: key.done(),
        how: How::Cannot(why),
        inputs: vec![],
        frames: Frames::ALL,
        passing: false,
    }
}

/// Moments of the past that are looked at, at the most. Further on they lie further apart.
const MOMENTS: f64 = 100_000.0;

/// What these settings were from frame 0 to now, by their keys. An expression may hang on anything, so it counts as it is now.
fn before_now(scene: &Scene, node: &Node, kind: &NodeKind, ids: &[&'static str], now: Time) -> Past {
    let action = node.action().and_then(|a| scene.actions().get(a));
    let told = node.all().map("expr");
    let keyed = |id: &&str| {
        let channel = action.and_then(|action| action.channel(id));
        channel.is_some_and(|c| Channel::read(c).moves()) && told.is_none_or(|all| all.get(id).is_none())
    };
    if now.frame <= 0.0 || !ids.iter().any(keyed) {
        return Past::default();
    }
    let apart = f64::max(0.5, now.frame / MOMENTS);
    let many = (now.frame / apart).ceil() as usize;
    let frames: Vec<f64> = (0..many).map(|i| i as f64 * apart).chain([now.frame]).collect();
    let each = ids.iter().map(|id| {
        let setting = kind.setting(id).expect("a setting of this type");
        let at = |frame: f64| {
            let now = setting_at(scene, "", node, setting, now.at(frame), None);
            now.number().unwrap_or_default()
        };
        let all = match keyed(id) {
            true => frames.iter().map(|frame| at(*frame)).collect(),
            false => vec![at(now.frame); frames.len()],
        };
        (*id, all)
    });
    Past {
        of: each.collect(),
        seconds: frames.iter().map(|frame| now.at(*frame).seconds()).collect(),
    }
}
