// SPDX-License-Identifier: GPL-3.0-or-later
//! Results on the disk, for the next time: which are worth it, and how they are written down.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{Context, Result};
use orrastra_geometry::{ColumnKind, Domain, Geometry};
use orrastra_jobs::{Job, Urgency};
use orrastra_scene::Name;
use orrastra_store::{Block, Store, Sum};

use crate::engine::{Made, Shared, State};
use crate::plan::Spec;
use crate::{Attribute, Data, Engine, Facts, Key, Zone};

/// Nothing is written before the scene was left alone for so long, or a drag would write a result for each place it went by.
const REST: Duration = Duration::from_secs(2);
/// What took this long to work out is written at once.
pub(crate) const LONG: Duration = Duration::from_secs(1);
/// What is quicker than this to work out again isn't kept, nor what can be read from a disk only as quickly.
const WORTH: f64 = 0.05; // seconds
const READS: f64 = 5e8; // bytes a second

/// The results that somebody wants now and that hang on nothing cheaper, with all before them.
#[derive(Clone, Debug, PartialEq)]
pub struct Big {
    pub node: Name,
    /// The node that was asked for and that it is worked out for.
    pub wanted: Name,
    pub bytes: u64,
    /// How much of that is in memory now.
    pub in_memory: u64,
}

impl Engine {
    /// Those of what `who` wants that take the most room, the biggest first. What several have in common counts for the first of
    /// them. Goes through all of them, so for jobs.
    pub fn biggest(&self, who: &str, many: usize) -> Vec<Big> {
        let mut all = vec![];
        {
            let state = self.state();
            for (want, spec) in state.newest(who) {
                in_order(std::slice::from_ref(spec), |spec| {
                    if let Some(Made { data: Ok(data), .. }) = state.made.get(&spec.key) {
                        all.push((spec.node.clone(), want.clone(), spec.key, data.clone()));
                    }
                });
            }
        }
        let (mut seen, mut results) = (HashSet::new(), HashSet::new());
        let mut found = vec![];
        for (node, wanted, key, data) in all {
            if !results.insert(key) {
                continue;
            }
            let (mut bytes, mut in_memory) = (0, 0);
            for block in blocks(&data).filter(|b| seen.insert(b.sum())) {
                let long = block.len() as u64;
                bytes += long;
                in_memory += if block.in_memory() { long } else { 0 };
            }
            if bytes > 0 {
                found.push(Big {
                    node,
                    wanted,
                    bytes,
                    in_memory,
                });
            }
        }
        found.sort_by_key(|big| std::cmp::Reverse(big.bytes));
        found.truncate(many);
        found
    }

    /// Writes what is wanted now and worth it to the disk, one after the other.
    fn keep_results(&self) {
        let engine = self.clone();
        let work = move |job: &Arc<Job>| {
            let bench = engine.bench(job);
            let all = engine.state().worth_keeping(); // not in the loop: it would hold the state to its end
            for (key, data) in all {
                job.check()?;
                if !bench.store.keeps() {
                    break; // the drive is almost full, and all of this can be worked out again
                }
                let mut record = vec![];
                write(&mut record, &data);
                // What is lost here is found out when somebody needs it. A full disk stops it until the next time.
                bench.keep(key.bytes(), &record, blocks(&data).cloned().collect())?;
                if let Some(made) = engine.state().made.get_mut(&key) {
                    made.kept = true;
                }
            }
            Ok(())
        };
        self.0
            .jobs
            .start("keep results", "Keeping results", Urgency::Ahead, work, |_| {});
    }
}

/// How often the files of linked scenes are looked at.
const LOOKS: Duration = Duration::from_secs(2);

/// Has results written whenever something changed and it is quiet again. It is told whether to write at once. In between it sees
/// to it that linked scenes are looked at.
pub(crate) fn keeper(engine: &Weak<Shared>, changed: &Receiver<bool>) {
    loop {
        let mut now = match changed.recv_timeout(LOOKS) {
            Ok(now) => now,
            Err(RecvTimeoutError::Timeout) => {
                let Some(engine) = engine.upgrade() else { return };
                Engine(engine).look_again();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        while !now {
            match changed.recv_timeout(REST) {
                Ok(next) => now = next,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        let Some(engine) = engine.upgrade() else { return };
        Engine(engine).keep_results();
    }
}

impl State {
    /// What takes longer to work out again than to read, counted from what is kept already, in the order it was made.
    fn worth_keeping(&self) -> Vec<(Key, Arc<[Data]>)> {
        let mut costs: HashMap<Key, f64> = HashMap::new();
        let mut all = vec![];
        let wants: Vec<Arc<Spec>> = self.wanted().cloned().collect();
        in_order(&wants, |spec| {
            let Some(made) = self.made.get(&spec.key) else { return };
            let Ok(data) = &made.data else { return }; // what lacks something is not kept: nobody would hear of it
            let before = spec.inputs.iter().filter_map(|(_, from, _)| costs.get(&from.key));
            let cost = made.took.as_secs_f64() + before.fold(0.0, |a, b| f64::max(a, *b));
            // of a linked scene the next opening reads only the parts that are seen, so its size says nothing
            let bytes = || blocks(data).map(|b| b.len() as f64).sum::<f64>();
            let reads = if spec.is_link() { 0.0 } else { bytes() / READS };
            let worth = data.is_whole() && !made.kept && !spec.quick() && can_be_kept(data) && cost > WORTH.max(reads);
            if worth {
                all.push((spec.key, data.data.clone()));
            }
            costs.insert(spec.key, if worth || made.kept { 0.0 } else { cost });
        });
        all
    }
}

/// Goes through these and all before them, each once and after what comes into it.
fn in_order(specs: &[Arc<Spec>], mut each: impl FnMut(&Spec)) {
    let mut seen = HashSet::new();
    let mut path: Vec<(&Arc<Spec>, bool)> = specs.iter().rev().map(|s| (s, false)).collect();
    while let Some((spec, ready)) = path.pop() {
        if ready {
            each(spec);
        } else if seen.insert(spec.key) {
            path.push((spec, true));
            path.extend(spec.inputs.iter().rev().map(|(_, from, _)| (from, false)));
        }
    }
}

/// The geometries of a result, also those in a bundle or that a zone hands on.
pub(crate) fn geometries(data: &[Data]) -> Vec<&Arc<Geometry>> {
    let mut all = vec![];
    for one in data {
        match one {
            Data::Geometry(geometry) | Data::Objects(geometry) | Data::Zone(Zone::Repeat(_, geometry)) => {
                all.push(geometry);
            }
            Data::Zone(Zone::Each(pieces)) => all.extend(pieces.iter()),
            Data::Bundle(bundle) => {
                all.extend(bundle.iter().flat_map(|(_, one)| geometries(std::slice::from_ref(one))));
            }
            _ => {}
        }
    }
    all
}

/// All blocks of a result. Some may be there more than once.
pub(crate) fn blocks(data: &[Data]) -> impl Iterator<Item = &Block> {
    geometries(data).into_iter().flat_map(|g| g.blocks())
}

/// What is made again quicker than it is read is not: formulas, shapes, and what a zone hands on.
pub(crate) fn can_be_kept(data: &[Data]) -> bool {
    data.iter().all(|one| match one {
        Data::Nothing | Data::Geometry(_) | Data::Objects(_) | Data::Facts(_) => true,
        Data::Bundle(all) => all.iter().all(|(_, one)| can_be_kept(std::slice::from_ref(one))),
        Data::Value(_)
        | Data::Field(_)
        | Data::Matrix(_)
        | Data::Text(_)
        | Data::Shader(_)
        | Data::Texture(_)
        | Data::Layers(_)
        | Data::Lost(_)
        | Data::Zone(_)
        | Data::Camera(_)
        | Data::CameraPath(_)
        | Data::Light(..)
        | Data::Sky(_) => false,
    })
}

const NOTHING: u8 = 0;
const GEOMETRY: u8 = 1;
const OBJECTS: u8 = 2;
const BUNDLE: u8 = 3;
const FACTS: u8 = 5; // 4 were facts without attributes

/// Only what can be kept.
pub(crate) fn write(to: &mut Vec<u8>, data: &[Data]) {
    for one in data {
        match one {
            Data::Geometry(geometry) => {
                to.push(GEOMETRY);
                geometry.write(to);
            }
            Data::Objects(objects) => {
                to.push(OBJECTS);
                objects.write(to);
            }
            Data::Bundle(all) => {
                to.push(BUNDLE);
                to.extend_from_slice(&(all.len() as u64).to_le_bytes());
                for (name, one) in &**all {
                    to.extend_from_slice(&(name.len() as u64).to_le_bytes());
                    to.extend_from_slice(name.as_bytes());
                    write(to, std::slice::from_ref(one));
                }
            }
            Data::Facts(facts) => {
                to.push(FACTS);
                for x in [facts.points, facts.copies, facts.corners, facts.faces, facts.bytes] {
                    to.extend_from_slice(&x.to_le_bytes());
                }
                to.push(u8::from(facts.bounds.is_some()));
                let bounds = facts.bounds.unwrap_or_default();
                bounds
                    .as_flattened()
                    .iter()
                    .for_each(|x| to.extend_from_slice(&x.to_le_bytes()));
                to.extend_from_slice(&(facts.attributes.len() as u64).to_le_bytes());
                for one in &facts.attributes {
                    let place = Domain::ALL.iter().position(|d| *d == one.domain);
                    for x in [
                        place.expect("one of them") as u64,
                        one.kind.number(),
                        u64::from(one.group),
                        one.name.len() as u64,
                    ] {
                        to.extend_from_slice(&x.to_le_bytes());
                    }
                    to.extend_from_slice(one.name.as_bytes());
                    to.extend_from_slice(&one.sum.0);
                }
            }
            _ => to.push(NOTHING),
        }
    }
}

/// A result that was kept, if all of it is still there.
pub(crate) fn read(store: &Store, key: &Key) -> Result<Arc<[Data]>> {
    let read = || {
        let record = store.record(key.bytes())?;
        let (mut from, mut all) = (&record[..], vec![]);
        while !from.is_empty() {
            all.push(read_one(&mut from, store)?);
        }
        Some(all.into())
    };
    read().context("it is not kept any more")
}

pub(crate) fn read_one(from: &mut &[u8], store: &Store) -> Option<Data> {
    Some(match *from.split_off_first()? {
        NOTHING => Data::Nothing,
        GEOMETRY => Geometry::read(from, store)?.into(),
        OBJECTS => Data::Objects(Geometry::read(from, store)?.into()),
        BUNDLE => {
            let mut all = vec![];
            for _ in 0..number(from)? {
                let long = usize::try_from(number(from)?).ok()?;
                let name = std::str::from_utf8(from.split_off(..long)?).ok()?.into();
                all.push((name, read_one(from, store)?));
            }
            Data::Bundle(all.into())
        }
        FACTS => Data::Facts(read_facts(from)?.into()),
        _ => return None,
    })
}

fn number(from: &mut &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(from.split_off(..8)?.try_into().ok()?))
}

fn read_facts(from: &mut &[u8]) -> Option<Facts> {
    let points = number(from)?;
    let [copies, corners, faces, bytes] = [number(from)?, number(from)?, number(from)?, number(from)?];
    let has_bounds = *from.split_off_first()? == 1;
    let mut bounds = [[0.0; 3]; 2];
    for x in bounds.as_flattened_mut() {
        *x = f32::from_le_bytes(from.split_off(..4)?.try_into().ok()?);
    }
    let mut attributes = vec![];
    for _ in 0..number(from)? {
        let domain = *Domain::ALL.get(number(from)? as usize)?;
        let kind = ColumnKind::from_number(number(from)?)?;
        let group = number(from)? == 1;
        let long = usize::try_from(number(from)?).ok()?;
        attributes.push(Attribute {
            domain,
            kind,
            group,
            name: std::str::from_utf8(from.split_off(..long)?).ok()?.into(),
            sum: Sum(from.split_off(..32)?.try_into().ok()?),
        });
    }
    Some(Facts {
        points,
        copies,
        corners,
        faces,
        bounds: has_bounds.then_some(bounds),
        bytes,
        attributes,
    })
}
