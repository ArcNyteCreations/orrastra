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
            let store = &engine.0.store;
            let all = engine.state().worth_keeping(); // not in the loop: it would hold the state to its end
            for (key, data) in all {
                job.check()?;
                if !store.keeps() {
                    break; // the drive is almost full, and all of this can be worked out again
                }
                if let Some(record) = write(&data) {
                    // What is lost here is found out when somebody needs it. A full disk stops it until the next time.
                    store.keep(key.bytes(), &record, blocks(&data))?;
                }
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

/// Has results written whenever something changed and it is quiet again. It is told whether to write at once.
pub(crate) fn keeper(engine: &Weak<Shared>, changed: &Receiver<bool>) {
    while let Ok(mut now) = changed.recv() {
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
            let Ok(data) = &made.data else { return };
            let before = spec.inputs.iter().filter_map(|(_, from, _)| costs.get(&from.key));
            let cost = made.took.as_secs_f64() + before.fold(0.0, |a, b| f64::max(a, *b));
            let reads = blocks(data).map(|b| b.len() as f64).sum::<f64>() / READS;
            let worth = !made.kept && !spec.quick() && cost > WORTH.max(reads);
            if worth {
                all.push((spec.key, data.clone()));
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

/// The geometries of a result, also those a zone hands on.
pub(crate) fn geometries(data: &[Data]) -> impl Iterator<Item = &Arc<Geometry>> {
    data.iter().flat_map(|d| match d {
        Data::Geometry(geometry) | Data::Zone(Zone::Repeat(_, geometry)) => std::slice::from_ref(geometry),
        Data::Zone(Zone::Each(pieces)) => pieces,
        _ => &[],
    })
}

/// All blocks of a result. Some may be there more than once.
pub(crate) fn blocks(data: &[Data]) -> impl Iterator<Item = &Block> {
    geometries(data).flat_map(|g| g.blocks())
}

/// None for what is made again quicker than it is read: formulas, shapes, and what a zone hands on.
fn write(data: &[Data]) -> Option<Vec<u8>> {
    let mut to = vec![];
    for one in data {
        match one {
            Data::Nothing => to.push(0),
            Data::Geometry(geometry) => {
                to.push(1);
                geometry.write(&mut to);
            }
            Data::Facts(facts) => {
                to.push(3); // 2 were facts without attributes
                for x in [facts.points, facts.corners, facts.faces, facts.bytes] {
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
                        one.name.len() as u64,
                    ] {
                        to.extend_from_slice(&x.to_le_bytes());
                    }
                    to.extend_from_slice(one.name.as_bytes());
                    to.extend_from_slice(&one.sum.0);
                }
            }
            Data::Value(_) | Data::Field(_) | Data::Zone(_) => return None,
        }
    }
    Some(to)
}

/// A result that was kept, if all of it is still there.
pub(crate) fn read(store: &Store, key: &Key) -> Result<Arc<[Data]>> {
    let read = || {
        let record = store.record(key.bytes())?;
        let (mut from, mut all) = (&record[..], vec![]);
        while let Some(kind) = from.split_off_first() {
            all.push(match kind {
                0 => Data::Nothing,
                1 => Geometry::read(&mut from, store)?.into(),
                3 => Data::Facts(read_facts(&mut from)?.into()),
                _ => return None,
            });
        }
        Some(all.into())
    };
    read().context("it is not kept any more")
}

fn read_facts(from: &mut &[u8]) -> Option<Facts> {
    let number = |from: &mut &[u8]| Some(u64::from_le_bytes(from.split_off(..8)?.try_into().ok()?));
    let [points, corners, faces, bytes] = [number(from)?, number(from)?, number(from)?, number(from)?];
    let has_bounds = *from.split_off_first()? == 1;
    let mut bounds = [[0.0; 3]; 2];
    for x in bounds.as_flattened_mut() {
        *x = f32::from_le_bytes(from.split_off(..4)?.try_into().ok()?);
    }
    let mut attributes = vec![];
    for _ in 0..number(from)? {
        let domain = *Domain::ALL.get(number(from)? as usize)?;
        let kind = ColumnKind::from_number(number(from)?)?;
        let long = usize::try_from(number(from)?).ok()?;
        attributes.push(Attribute {
            domain,
            kind,
            name: std::str::from_utf8(from.split_off(..long)?).ok()?.into(),
            sum: Sum(from.split_off(..32)?.try_into().ok()?),
        });
    }
    Some(Facts {
        points,
        corners,
        faces,
        bounds: has_bounds.then_some(bounds),
        bytes,
        attributes,
    })
}
