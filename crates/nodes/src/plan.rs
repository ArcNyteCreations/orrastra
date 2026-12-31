// SPDX-License-Identifier: GPL-3.0-or-later
//! From a scene to what there is to do, with the key of each result. Nothing is worked out here.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{SystemTime, UNIX_EPOCH};

use orrastra_scene::outside::{self, Print};
use orrastra_scene::{Frames, Map, Name, Node, NodeKind, Scene, User, Value, kind, still_frames};

use crate::call::{SKIPPED, skips};
use crate::channels::{moves, setting_at};
use crate::key::KeyMaker;
use crate::{Data, Given, Key, NodeCode, Reads, Sort, Time, Wrong};

/// Finds the code for a type.
pub(crate) type Codes = Arc<HashMap<&'static str, &'static NodeCode>>;

/// All that a result is made from. Two nodes that do the same with the same have the same key, and share the result.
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
}

pub(crate) enum How {
    Code {
        code: &'static NodeCode,
        kind: &'static NodeKind,
        settings: Vec<Value>,
        muted: bool,
        time: Option<Time>,
        id: Option<Name>,
        frame: f64,
        files: Vec<(&'static str, String)>,
        camera: Option<Map>,
        /// When the name of a file comes in by a wire.
        names: Option<Box<Scene>>,
        /// For a type that has what comes before it worked out itself.
        within: Option<Box<Within>>,
    },
    /// There already.
    There(Vec<Data>),
    /// The facts about each thing that comes in.
    Facts,
    Cannot(Wrong),
}

/// The graph a node is in, as it is worked out.
#[derive(Clone)]
pub(crate) struct Within {
    pub scene: Scene,
    pub time: Time,
    pub given: Arc<HashMap<Name, Given>>,
}

impl Spec {
    /// Whether its inputs have to be there before it can begin.
    pub fn waits(&self) -> bool {
        !matches!(self.how, How::Code { within: Some(_), .. })
    }

    pub fn quick(&self) -> bool {
        match &self.how {
            How::Code { code, muted: false, .. } => matches!(code.sort, Sort::Quick | Sort::Held(_)),
            How::Code { muted: true, .. } | How::Facts => false, // joining and measuring go through all rows
            How::There(_) | How::Cannot(_) => true,
        }
    }

    pub fn facts(self: &Arc<Spec>) -> Arc<Spec> {
        let outputs = match &self.how {
            How::Code { kind, .. } => kind.outputs.len(),
            _ => 0,
        };
        Arc::new(Spec {
            node: self.node.clone(),
            title: self.title.clone(),
            key: self.key.beside("facts"),
            how: How::Facts,
            inputs: (0..outputs.max(1)).map(|i| (i, self.clone(), i)).collect(),
            frames: self.frames,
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

/// The nodes of a scene that were asked for so far, and all before them. Kept from version to version, so only what changed is
/// looked at again.
pub(crate) struct Plan {
    codes: Codes,
    within: Within,
    found: HashMap<Name, Arc<Spec>>,
    /// The same at other frames, where a node holds what comes before it. Only as long as the frame is the same.
    held: HashMap<Name, Vec<(u64, Arc<Spec>)>>,
    /// Those that change with the frame, and the frames at which they are as they were found.
    timed: HashMap<Name, Frames>,
    /// Those that see through the camera.
    viewers: HashSet<Name>,
    /// Those that get the name of a file by a wire.
    named: HashSet<Name>,
    /// By node or object: whose expressions read its settings, or looked for it in vain.
    read_by: HashMap<User, HashSet<Name>>,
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
            named: HashSet::new(),
            read_by: HashMap::new(),
        }
    }

    pub fn scene(&self) -> &Scene {
        &self.within.scene
    }

    pub fn time(&self) -> Time {
        self.within.time
    }

    pub fn nodes(&self) -> usize {
        self.found.len()
    }

    pub fn go_to(&mut self, scene: Scene, time: Time) {
        let mut changed: Vec<Name> = scene.differs(&self.within.scene).into_iter().collect();
        if self.within.time != time {
            let same_pace = self.within.time.fps == time.fps;
            let others = self.timed.extract_if(|_, frames| !same_pace || !frames.has(time.frame));
            changed.extend(others.map(|(name, _)| name));
            self.held.clear();
        }
        if camera(&self.within.scene) != camera(&scene) {
            changed.extend(self.viewers.drain());
        }
        if self.within.scene.home() != scene.home() {
            changed.extend(self.named.drain());
        }
        // a wire of a node that is new or of another type now may have led nowhere before
        let kind = |scene: &Scene, name| scene.nodes().get(name).map(|n| n.kind.clone());
        let other = changed
            .iter()
            .filter(|name| kind(&scene, name) != kind(&self.within.scene, name));
        let after = other.flat_map(|name| scene.wires_out(name).map(|w| w.to.clone()));
        let after: Vec<Name> = after.collect();
        changed.extend(after);
        let old = &self.within.scene;
        let other = self.read_by.keys().filter(|read| match read {
            User::Object(id) => object(old, id) != object(&scene, id),
            _ => false, // nodes are among those that differ
        });
        let other: Vec<User> = other.cloned().collect();
        for object in other {
            changed.extend(self.read_by.remove(&object).into_iter().flatten());
        }
        (self.within.scene, self.within.time) = (scene, time);
        self.forget(changed);
    }

    /// Other things are given from outside now.
    pub fn give(&mut self, given: HashMap<Name, Given>) {
        let old = std::mem::replace(&mut self.within.given, Arc::new(given));
        let new = self.within.given.clone();
        let differs = |name: &&Name| old.get(*name).map(|g| g.key) != new.get(*name).map(|g| g.key);
        let changed = old.keys().chain(new.keys()).filter(differs).cloned().collect();
        self.forget(changed);
    }

    /// Looks at these and all that hangs on them anew, the next time somebody asks.
    fn forget(&mut self, mut changed: Vec<Name>) {
        while let Some(name) = changed.pop() {
            let readers = self.read_by.remove(&User::Node(name.clone())).into_iter().flatten();
            changed.extend(readers);
            // One that nobody asked for has nothing behind it that somebody asked for.
            let held = self.held.remove(&name).is_some();
            if self.found.remove(&name).is_some() || held {
                changed.extend(self.within.scene.wires_out(&name).map(|w| w.to.clone()));
            }
        }
    }

    /// What there is to do for a node.
    pub fn spec(&mut self, name: &Name) -> Arc<Spec> {
        self.spec_at(name, None)
    }

    fn known(&self, name: &Name, at: Option<f64>) -> Option<&Arc<Spec>> {
        match at {
            None => self.found.get(name),
            Some(at) => self
                .held
                .get(name)?
                .iter()
                .find(|(f, _)| *f == at.to_bits())
                .map(|(_, s)| s),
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
                let title = self.within.scene.title(&here);
                cannot(&here, title, Wrong::Failed(CIRCLE.into()))
            } else {
                self.make(&here, at, before)
            };
            match at {
                None => drop(self.found.insert(here, Arc::new(spec))),
                Some(at) => self.held.entry(here).or_default().push((at.to_bits(), Arc::new(spec))),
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
        let all = self.wired(name);
        let node = self.within.scene.nodes().get(name);
        let code = node.and_then(|n| self.codes.get(&*n.kind));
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
        if is_muted(node) || all.is_empty() {
            return Before { all, at };
        }
        self.timed.insert(name.clone(), Frames::NONE);
        let time = self.time_at(at);
        let kind = kind(&node.kind).expect("it has code");
        let setting = |id: &str| {
            let setting = kind.setting(id).expect("a setting of this type");
            setting_at(&self.within.scene, name, node, setting, time, None)
        };
        let held = frame(&setting, time);
        let same = held == self.within.time.frame;
        Before {
            all,
            at: (!same).then_some(held),
        }
    }

    /// The inputs of a node that count: which one, the node its wire comes from, and by which output. The first wire of an input
    /// that takes one.
    fn wired(&self, name: &Name) -> Vec<(usize, Name, usize)> {
        let scene = &self.within.scene;
        let Some(to) = scene.nodes().get(name).and_then(|n| kind(&n.kind)) else {
            return vec![];
        };
        let known = self.codes.contains_key(&*to.id);
        if self.within.given.contains_key(name) || !known && !skips(to) {
            return vec![];
        }
        let mut all: Vec<(usize, Name, usize)> = vec![];
        for wire in scene.wires_in(name) {
            let from = scene.nodes().get(&wire.from).and_then(|n| kind(&n.kind));
            let out = from.map(|from| from.outputs.iter().position(|o| o.id == wire.out));
            let Some(into) = to.inputs.iter().position(|i| i.id == wire.into) else {
                continue; // a wire to nowhere: files can hold it
            };
            if !known && *to.inputs[into].carries != *"field" {
                continue;
            }
            // of a type that no Orrastra has had, nobody knows the outputs
            let out = match out {
                Some(None) => continue,
                Some(Some(out)) => out,
                None if scene.nodes().get(&wire.from).is_none() && !to.inputs[into].keeps_places() => continue,
                None => 0,
            };
            if to.inputs[into].many || all.iter().all(|(i, ..)| *i != into) {
                all.push((into, wire.from.clone(), out));
            }
        }
        all
    }

    fn make(&mut self, name: &Name, at: Option<f64>, before: Before) -> Spec {
        let title = self.within.scene.title(name);
        let now = self.time_at(at);
        if let Some(given) = self.within.given.get(name) {
            return Spec {
                node: name.clone(),
                title,
                key: given.key,
                how: How::There(given.data.clone()),
                inputs: vec![],
                frames: Frames::ALL,
            };
        }
        let scene = &self.within.scene;
        let Some(node) = scene.nodes().get(name) else {
            // only its wires are left
            let title = scene.wires_out(name).find_map(|w| w.lost()).unwrap_or(name).clone();
            return cannot(name, title, Wrong::Failed("It is not in the scene".into()));
        };
        let Some(kind) = kind(&node.kind) else {
            return cannot(name, title, Wrong::NotYet(node.kind.clone()));
        };
        let code = match self.codes.get(&*kind.id) {
            Some(code) => *code,
            None if skips(kind) => &SKIPPED,
            None => return cannot(name, title, Wrong::NotYet(kind.name.clone())),
        };
        let mut reads = vec![];
        let settings = kind
            .settings
            .iter()
            .map(|s| setting_at(scene, name, node, s, now, Some(&mut reads)));
        let settings: Vec<Value> = settings.collect();
        let muted = is_muted(node);
        let changes = moves(scene, node);
        let setting = |id: &str| -> &Value {
            let at = kind.settings.iter().position(|s| *s.id == *id);
            &settings[at.expect("a setting of this type")]
        };
        let (mut time, mut frames) = (None, Frames::ALL);
        for reads in code.reads.iter().filter(|_| !muted) {
            match reads {
                Reads::Time => (time, frames) = (Some(now), Frames::NONE),
                Reads::TimeUnless0(id) if setting(id).number() != Some(0.0) => {
                    (time, frames) = (Some(now), Frames::NONE);
                }
                Reads::Motion => {
                    frames = still_frames(&setting, now);
                    // one frame stands for all at which it is still, so they share a key
                    let frame = [frames.from, frames.to].into_iter().find(|f| f.is_finite());
                    time = Some(now.at(frame.unwrap_or(now.frame)));
                }
                Reads::Id | Reads::TimeUnless0(_) | Reads::File(_) | Reads::Camera => {}
            }
        }
        let sees = !muted && code.reads.contains(&Reads::Camera);
        let camera = if sees { camera(scene) } else { None };
        if sees {
            self.viewers.insert(name.clone());
        }
        let id = (!muted && code.reads.contains(&Reads::Id)).then(|| name.clone());
        let mut files = vec![];
        let (mut by_wire, mut by_frame) = (false, false);
        for read in code.reads.iter().filter(|_| !muted) {
            let Reads::File(setting) = *read else { continue };
            let place = kind.settings.iter().position(|s| *s.id == *setting);
            let path = place.and_then(|i| settings[i].text()).unwrap_or_default();
            let wired = kind.inputs.iter().position(|i| *i.id == *setting);
            let wired = wired.is_some_and(|i| before.all.iter().any(|(into, ..)| *into == i));
            by_wire |= wired;
            by_frame |= wired || outside::has_frames(path);
            files.push((setting, outside::at_frame(path, now.frame)));
        }
        let known = |(into, from, out)| {
            (
                into,
                self.known(&from, before.at).expect("worked out before").clone(),
                out,
            )
        };
        let inputs: Vec<_> = before.all.into_iter().map(known).collect();

        let mut key = KeyMaker::new(&kind.id);
        key.number(u64::from(code.version)).number(u64::from(muted));
        if !muted {
            // what a node holds is known by what comes in, and the same for as long as that is
            if !matches!(code.sort, Sort::Held(_)) {
                settings.iter().for_each(|s| {
                    key.text(&s.write_short());
                });
            }
        }
        if let Some(time) = time {
            key.number(time.frame.to_bits()).number(time.fps.to_bits());
        }
        if let Some(camera) = &camera {
            key.text(&Value::Map(camera.clone()).write_short());
        }
        if let Some(id) = &id {
            key.text(id);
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
        for (_, path) in &files {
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
        let within = matches!(code.sort, Sort::Upstream) && !muted;
        let how = How::Code {
            code,
            kind,
            settings,
            muted,
            time,
            id,
            frame: now.frame,
            files,
            camera,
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
        }
    }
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

/// The camera of the render settings, with the size of the picture it makes.
fn camera(scene: &Scene) -> Option<Map> {
    let render = scene.top("render")?.map()?;
    let mut camera = render.map("camera")?.clone();
    for size in ["width", "height"] {
        camera.set(size, render.get(size)?.clone());
    }
    Some(camera)
}

/// What comes into a node: which input, the node its wire comes from, and by which output.
struct Before {
    all: Vec<(usize, Name, usize)>,
    /// The frame it is from, when that is not the one that is asked for.
    at: Option<f64>,
}

fn is_muted(node: &Node) -> bool {
    node.all().map("flags").and_then(|f| f.get("bypass")) == Some(&Value::Bool(true))
}

const CIRCLE: &str = "Its wires go in a circle";

fn cannot(node: &Name, title: Name, why: Wrong) -> Spec {
    let mut key = KeyMaker::new("cannot");
    match &why {
        Wrong::Failed(text) => key.number(0).text(text),
        Wrong::NotYet(name) | Wrong::Waits(name) => key.number(1).text(name),
    };
    key.text(&title);
    Spec {
        node: node.clone(),
        title,
        key: key.done(),
        how: How::Cannot(why),
        inputs: vec![],
        frames: Frames::ALL,
    }
}
