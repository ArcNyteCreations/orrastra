// SPDX-License-Identifier: GPL-3.0-or-later
//! From a scene to what there is to do, with the key of each result. Nothing is worked out here.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{SystemTime, UNIX_EPOCH};

use orrastra_scene::outside::{self, Print};
use orrastra_scene::{Name, NodeKind, Opened, Scene, Value};

use crate::call::{SKIPPED, skips};
use crate::channels::setting_at;
use crate::key::KeyMaker;
use crate::{Data, Given, Key, NodeCode, Reads, Sort, Time, Wrong};

/// Finds the code for a type.
pub(crate) type Codes = Arc<HashMap<&'static str, &'static NodeCode>>;

/// All that a result is made from. Two nodes that do the same with the same have the same key, and share the result.
pub(crate) struct Spec {
    /// The node, or one of those that share the result.
    pub node: Name,
    pub key: Key,
    pub how: How,
    /// The input it goes to, what comes in there, and by which of its outputs.
    pub inputs: Vec<(usize, Arc<Spec>, usize)>,
}

pub(crate) enum How {
    Code {
        code: &'static NodeCode,
        kind: &'static NodeKind,
        settings: Vec<Value>,
        muted: bool,
        time: Option<Time>,
        frame: f64,
        files: Vec<(&'static str, String)>,
        /// For a type that has what comes before it worked out itself.
        within: Option<Box<Within>>,
    },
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
}

impl Within {
    pub fn new(scene: Scene, time: Time) -> Within {
        let mut opened = Opened::default();
        opened.go_to(scene);
        Within {
            opened: opened.into(),
            time,
            given: Arc::default(),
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

    pub fn quick(&self) -> bool {
        match &self.how {
            How::Code { code, muted: false, .. } => matches!(code.sort, Sort::Quick),
            How::Code { muted: true, .. } | How::Facts => false, // joining and measuring go through all rows
            How::There(_) | How::Cannot(_) | How::Through => true,
        }
    }

    pub fn facts(self: &Arc<Spec>) -> Arc<Spec> {
        let outputs = match &self.how {
            How::Code { kind, .. } => kind.outputs.len(),
            How::Through => self.inputs.len(),
            _ => 0,
        };
        Arc::new(Spec {
            node: self.node.clone(),
            key: self.key.beside("facts"),
            how: How::Facts,
            inputs: (0..outputs.max(1)).map(|i| (i, self.clone(), i)).collect(),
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
    /// Those that change with the frame.
    timed: HashSet<Name>,
    /// By node: whose expressions read its settings.
    read_by: HashMap<Name, HashSet<Name>>,
}

impl Plan {
    pub fn new(codes: &Codes, within: Within) -> Plan {
        Plan {
            codes: codes.clone(),
            within,
            found: HashMap::new(),
            timed: HashSet::new(),
            read_by: HashMap::new(),
        }
    }

    pub fn scene(&self) -> &Scene {
        self.within.opened.own()
    }

    pub fn nodes(&self) -> usize {
        self.found.len()
    }

    pub fn go_to(&mut self, scene: Scene, time: Time) {
        let before = self.within.scene().clone();
        let mut changed = Arc::make_mut(&mut self.within.opened).go_to(scene);
        if self.within.time != time {
            changed.extend(self.timed.drain());
        }
        // a wire of a node that is new or of another type now may have led nowhere before
        let scene = self.within.scene();
        let kind = |scene: &Scene, name| scene.nodes().get(name).map(|n| (n.kind.clone(), n.version()));
        let other = changed.iter().filter(|name| kind(scene, name) != kind(&before, name));
        let after = other.flat_map(|name| scene.wires_out(name).map(|w| w.to.clone()));
        let after: Vec<Name> = after.collect();
        changed.extend(after);
        self.within.time = time;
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
            let readers = self.read_by.remove(&name).into_iter().flatten();
            changed.extend(readers);
            // One that nobody asked for has nothing behind it that somebody asked for.
            if self.found.remove(&name).is_some() {
                changed.extend(self.within.scene().wires_out(&name).map(|w| w.to.clone()));
            }
        }
    }

    /// What there is to do for a node. Goes as deep as the graph is, with a list of its own.
    pub fn spec(&mut self, name: &Name) -> Arc<Spec> {
        if let Some(known) = self.found.get(name) {
            return known.clone();
        }
        // each node on the way, what comes into it, and how much of that was looked at
        let mut path = vec![(name.clone(), self.before(name), 0)];
        let mut on_path = HashMap::from([(name.clone(), 0)]);
        let mut circle: HashSet<Name> = HashSet::new();
        while let Some((here, before, at)) = path.last_mut() {
            if let Some((_, from, _)) = before.get(*at) {
                *at += 1;
                if self.found.contains_key(from) {
                    continue;
                }
                let from = from.clone();
                if let Some(start) = on_path.get(&from) {
                    circle.extend(path[*start..].iter().map(|(name, ..)| name.clone()));
                } else {
                    on_path.insert(from.clone(), path.len());
                    let before = self.before(&from);
                    path.push((from, before, 0));
                }
                continue;
            }
            let (here, before) = (here.clone(), std::mem::take(before));
            path.pop();
            on_path.remove(&here);
            let spec = if circle.contains(&here) {
                cannot(&here, Wrong::Failed(CIRCLE.into()))
            } else {
                self.make(&here, before)
            };
            self.found.insert(here, Arc::new(spec));
        }
        self.found[name].clone()
    }

    /// The inputs of a node that count: which one, the node its wire comes from, and by which output. The first wire of an input
    /// that takes one.
    fn before(&self, name: &Name) -> Vec<(usize, Name, usize)> {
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
                None if scene.nodes().get(&wire.from).is_none() => continue,
                None => 0,
            };
            if to.inputs[into].many || all.iter().all(|(i, ..)| *i != into) {
                all.push((into, wire.from.clone(), out));
            }
        }
        all
    }

    /// The same for an asset: what comes into it is what its outputs give, from the nodes inside.
    fn opened_asset(&self, name: &Name) -> Option<Vec<(usize, Name, usize)>> {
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

    fn make(&mut self, name: &Name, before: Vec<(usize, Name, usize)>) -> Spec {
        if let Some(given) = self.within.given.get(name) {
            return Spec {
                node: name.clone(),
                key: given.key,
                how: How::There(given.data.clone()),
                inputs: vec![],
            };
        }
        let scene = self.within.scene();
        let Some(node) = scene.nodes().get(name) else {
            return cannot(name, Wrong::Failed("It is not in the scene".into()));
        };
        let Some(kind) = scene.kind(node) else {
            return cannot(name, Wrong::NotYet(node.kind.clone()));
        };
        let muted = node.muted();
        if scene.asset(node).is_some() && !muted {
            let mut key = KeyMaker::new("asset");
            let mut inputs = vec![];
            for (output, _) in kind.outputs.iter().enumerate() {
                let from = before.iter().find(|(i, ..)| *i == output);
                let Some((_, from, out)) = from else {
                    let why = self.within.opened.shut(name).unwrap_or("Something in it is missing");
                    return cannot(name, Wrong::Failed(why.into()));
                };
                let from = self.found[from].clone();
                key.key(&from.key).number(*out as u64);
                inputs.push((output, from, *out));
            }
            return Spec {
                node: name.clone(),
                key: key.done(),
                how: How::Through,
                inputs,
            };
        }
        let code = match self.codes.get(&*kind.id) {
            Some(code) => *code,
            None if muted => &SKIPPED,
            None if skips(kind) => &SKIPPED,
            None => return cannot(name, Wrong::NotYet(kind.name.clone())),
        };
        let mut reads = vec![];
        let settings = kind
            .settings
            .iter()
            .map(|s| setting_at(scene, node, s, self.within.time, &mut reads));
        let settings: Vec<Value> = settings.collect();
        let time = (!muted && code.reads.contains(&Reads::Time)).then_some(self.within.time);
        let mut files = vec![];
        let mut by_wire = false;
        for read in code.reads.iter().filter(|_| !muted) {
            let Reads::File(setting) = *read else { continue };
            let place = kind.settings.iter().position(|s| *s.id == *setting);
            let path = place.and_then(|i| settings[i].text()).unwrap_or_default();
            let wired = kind.inputs.iter().position(|i| *i.id == *setting);
            let wired = wired.is_some_and(|i| before.iter().any(|(into, ..)| *into == i));
            by_wire |= wired;
            if wired || outside::has_frames(path) {
                self.timed.insert(name.clone());
            }
            files.push((setting, outside::at_frame(path, self.within.time.frame)));
        }
        let inputs: Vec<_> = before
            .into_iter()
            .map(|(into, from, out)| (into, self.found[&from].clone(), out))
            .collect();

        let mut key = KeyMaker::new(&kind.id);
        key.number(u64::from(code.version)).number(u64::from(muted));
        if !muted {
            settings.iter().for_each(|s| {
                key.text(&s.write_short());
            });
        }
        if let Some(time) = time {
            key.number(time.frame.to_bits()).number(time.fps.to_bits());
        }
        if by_wire {
            // which file it is shows only when the wire is worked out, so what is in it can't be in the key: never used again
            static NEXT: LazyLock<AtomicU64> = LazyLock::new(|| {
                let now = SystemTime::now().duration_since(UNIX_EPOCH);
                AtomicU64::new(now.map_or(0, |d| d.as_nanos() as u64))
            });
            key.number(NEXT.fetch_add(1, Ordering::Relaxed));
        }
        for (_, path) in &files {
            // with its date: of a big one not all is read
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
            frame: self.within.time.frame,
            files,
            within: within.then(|| self.within.clone().into()),
        };
        if time.is_some() {
            self.timed.insert(name.clone());
        }
        for read in reads {
            self.read_by.entry(read).or_default().insert(name.clone());
        }
        Spec {
            node: name.clone(),
            key: key.done(),
            how,
            inputs,
        }
    }
}

const CIRCLE: &str = "Its wires go in a circle";

fn cannot(node: &Name, why: Wrong) -> Spec {
    let mut key = KeyMaker::new("cannot");
    match &why {
        Wrong::Failed(text) => key.number(0).text(text),
        Wrong::NotYet(name) | Wrong::Waits(name) => key.number(1).text(name),
    };
    Spec {
        node: node.clone(),
        key: key.done(),
        how: How::Cannot(why),
        inputs: vec![],
    }
}
