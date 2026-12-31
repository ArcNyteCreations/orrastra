// SPDX-License-Identifier: GPL-3.0-or-later
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, anyhow};
use orrastra_geometry::{Bench, Domain, Geometry};
use orrastra_scene::{Name, NodeKind, Scene};

use crate::engine::Broke;
use crate::key::KeyMaker;
use crate::plan::{Plan, Spec, Within};
use crate::{Data, Engine, Key, Wrong};

/// What was worked out, or what could not be, and why.
pub(crate) type Made = HashMap<Key, Result<Arc<[Data]>, (Name, Wrong)>>;

/// What comes out of a node, given from outside instead of worked out: the turn of a loop, one piece, the frame before.
#[derive(Clone)]
pub struct Given {
    /// Tells it from everything else that could be given, for it goes into the key of all that is made from it.
    pub key: Key,
    /// One for each output.
    pub data: Vec<Data>,
}

impl Given {
    /// This geometry from the first of so many outputs, and nothing from the others. The same geometry is the same thing given,
    /// however it was made, so of two runs with the same one is worked out.
    pub fn geometry(geometry: &Arc<Geometry>, outputs: usize) -> Given {
        let mut key = KeyMaker::new("geometry");
        form(&mut key, geometry);
        for block in geometry.blocks() {
            key.bytes(&block.sum().0);
        }
        let mut data = vec![Data::Nothing; outputs];
        data[0] = Data::Geometry(geometry.clone());
        Given { key: key.done(), data }
    }
}

/// How a geometry and the things its points stand for are put together. What is in them, their blocks tell.
fn form(key: &mut KeyMaker, geometry: &Geometry) {
    for domain in Domain::ALL {
        let rows = geometry.rows(domain);
        key.number(rows.many()).number(rows.attributes.len() as u64);
        for (name, column) in &rows.attributes {
            key.text(name).text(&format!("{:?}", column.kind));
        }
        key.number(rows.groups.len() as u64);
        for (name, _) in &rows.groups {
            key.text(name);
        }
    }
    key.number(geometry.things.len() as u64);
    geometry.things.iter().for_each(|thing| form(key, thing));
}

/// The graph before a node, which that node has worked out as often as it wants. All of it happens in the node's own job, so
/// nothing waits for anything else; a big node in it still shares its rows out.
pub struct Upstream<'a> {
    pub(crate) engine: &'a Engine,
    pub(crate) bench: &'a Bench,
    pub(crate) within: &'a Within,
    /// Kept from turn to turn, so only what hangs on what is given is looked at again.
    pub(crate) plan: RefCell<Plan>,
    pub(crate) node: &'a Name,
    pub(crate) kind: &'static NodeKind,
    pub(crate) shot: &'a [(Arc<Spec>, usize)],
}

impl Upstream<'_> {
    /// The node that is wired into an input, the first one. Of an asset the one inside that gives it.
    pub fn from(&self, input: &str) -> Option<Name> {
        let input = self.kind.inputs.iter().position(|i| *i.id == *input)?;
        let plan = self.plan.borrow();
        let (_, from, out) = plan.wired(self.node).into_iter().find(|(into, ..)| *into == input)?;
        Some(plan.source(from, out).0)
    }

    /// The scene it is in, with its assets opened up.
    pub fn scene(&self) -> &Scene {
        self.within.scene()
    }

    /// What comes in at each frame of a shot, for a type of [`Sort::Shot`]. One for all when nothing in it moves, none when nothing is
    /// wired in.
    pub fn over(&self) -> Result<Vec<Data>> {
        let mut made = HashMap::new();
        let one = |(from, out): &(Arc<Spec>, usize)| data(self.engine, self.bench, from, *out, &mut made);
        self.shot.iter().map(one).collect()
    }

    /// What comes into an input for each of these that a node gives, side by side on all threads that are free.
    pub fn each(&self, input: &str, node: &Name, given: Vec<Given>) -> Result<Vec<Vec<Data>>> {
        let many = given.len().min(64);
        let some = given.len().div_ceil(many.max(1));
        let (engine, bench, within) = (self.engine.clone(), self.bench.clone(), self.within.clone());
        let (from, input, to, kind) = (node.clone(), Name::from(input), self.node.clone(), self.kind);
        let made = self.bench.job.share(many, move |i| {
            let part = Upstream {
                engine: &engine,
                bench: &bench,
                within: &within,
                plan: Plan::new(engine.codes(), within.clone()).into(),
                node: &to,
                kind,
                shot: &[],
            };
            let here = given.iter().skip(i * some).take(some);
            here.map(|given| part.work(&input, [(from.clone(), given.clone())]))
                .collect::<Result<Vec<_>>>()
        })?;
        Ok(made.into_iter().flatten().collect())
    }

    /// What comes into an input when these nodes give this. Things that don't hang on them are made once.
    pub fn work(&self, input: &str, given: impl IntoIterator<Item = (Name, Given)>) -> Result<Vec<Data>> {
        let mut all = HashMap::clone(&self.within.given);
        all.extend(given);
        let input = self.kind.inputs.iter().position(|i| *i.id == *input);
        let input = input.expect("an input of this type");
        let spec = {
            let mut plan = self.plan.borrow_mut();
            plan.give(all);
            plan.spec(self.node)
        };
        let mut made = HashMap::new();
        let here = spec.inputs.iter().filter(|(to, ..)| *to == input);
        here.map(|(_, from, out)| data(self.engine, self.bench, from, *out, &mut made))
            .collect()
    }
}

/// The first shape or geometry of a result, worked out in this job with all it needs.
pub(crate) fn work_out(engine: &Engine, bench: &Bench, spec: &Arc<Spec>) -> Result<Option<Data>> {
    let made = all(engine, bench, spec, &mut HashMap::new())?;
    let is_shown = |data: &&Data| matches!(data, Data::Geometry(_) | Data::Field(_));
    Ok(made.iter().find(is_shown).cloned())
}

/// One output of a result, worked out with all it needs, unless they are there.
pub(crate) fn data(engine: &Engine, bench: &Bench, spec: &Arc<Spec>, out: usize, made: &mut Made) -> Result<Data> {
    let all = all(engine, bench, spec, made)?;
    Ok(all.get(out).cloned().unwrap_or(Data::Nothing))
}

/// Works out one result and all it needs, unless they are there.
fn all(engine: &Engine, bench: &Bench, spec: &Arc<Spec>, made: &mut Made) -> Result<Arc<[Data]>> {
    let mut path = vec![spec.clone()];
    while let Some(here) = path.last().cloned() {
        bench.job.check()?;
        if made.contains_key(&here.key) {
            path.pop();
            continue;
        }
        if let Some(known) = engine.known(&here.key) {
            made.insert(here.key, Ok(known));
            continue;
        }
        let needs = here.inputs.iter().filter(|_| here.waits());
        let missing: Vec<_> = needs
            .map(|(_, s, _)| s)
            .filter(|s| !made.contains_key(&s.key))
            .cloned()
            .collect();
        if !missing.is_empty() {
            path.extend(missing);
            continue;
        }
        let inputs: Vec<Arc<[Data]>> = match here.waits() {
            true => {
                let one = |(into, from, out): &(usize, Arc<Spec>, usize)| match &made[&from.key] {
                    Ok(data) => Ok(data.clone()),
                    Err(_) if here.keeps_places(*into) => Ok(from.lost(*out)),
                    Err(why) => Err(why.clone()),
                };
                match here.inputs.iter().map(one).collect() {
                    Ok(all) => all,
                    Err(why) => {
                        made.insert(here.key, Err(why));
                        continue;
                    }
                }
            }
            false => vec![],
        };
        let began = Instant::now();
        match engine.work_out(&here, &inputs, bench) {
            Ok(did) => {
                if !here.passing {
                    engine.keep(here.key, &did, began.elapsed());
                }
                made.insert(here.key, Ok(did));
            }
            Err(Broke::Here(why)) => drop(made.insert(here.key, Err((here.title.clone(), why)))),
            // to be tried again, all of it
            Err(why) => return Err(anyhow!(why).context(here.title.to_string())),
        }
    }
    match &made[&spec.key] {
        Ok(data) => Ok(data.clone()),
        Err((title, why)) => Err(anyhow!(Broke::Here(why.clone())).context(title.to_string())),
    }
}
