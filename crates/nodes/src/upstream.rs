// SPDX-License-Identifier: GPL-3.0-or-later
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, anyhow};
use orrastra_geometry::{Bench, Domain, Geometry};
use orrastra_scene::{Name, NodeKind};

use crate::key::KeyMaker;
use crate::plan::{Plan, Spec, Within};
use crate::{Data, Engine, Key};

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
        for domain in Domain::ALL {
            let rows = geometry.rows(domain);
            key.number(rows.many()).number(rows.attributes.len() as u64);
            for (name, column) in &rows.attributes {
                key.text(name).text(&format!("{:?}", column.kind));
            }
        }
        for block in geometry.blocks() {
            key.bytes(&block.sum().0);
        }
        let mut data = vec![Data::Nothing; outputs];
        data[0] = Data::Geometry(geometry.clone());
        Given { key: key.done(), data }
    }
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
}

impl Upstream<'_> {
    /// The node that is wired into an input, the first one.
    pub fn from(&self, input: &str) -> Option<Name> {
        let scene = self.within.scene();
        let mut wires = scene.wires_in(self.node).filter(|w| *w.into == *input && !w.muted());
        wires.find_map(|w| scene.nodes().name(&w.from).cloned())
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
        let mut made: HashMap<Key, Arc<[Data]>> = HashMap::new();
        let here = spec.inputs.iter().filter(|(to, ..)| *to == input);
        here.map(|(_, from, out)| self.data(from, *out, &mut made)).collect()
    }

    /// Works out one result and all it needs, unless they are there.
    fn data(&self, spec: &Arc<Spec>, out: usize, made: &mut HashMap<Key, Arc<[Data]>>) -> Result<Data> {
        let mut path = vec![spec.clone()];
        while let Some(here) = path.last().cloned() {
            self.bench.job.check()?;
            if made.contains_key(&here.key) {
                path.pop();
                continue;
            }
            if let Some(known) = self.engine.known(&here.key) {
                made.insert(here.key, known);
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
                true => here.inputs.iter().map(|(_, s, _)| made[&s.key].clone()).collect(),
                false => vec![],
            };
            let began = Instant::now();
            let did = self.engine.work_out(&here, &inputs, self.bench);
            let did = did.map_err(|why| anyhow!(why).context(here.node.to_string()))?;
            self.engine.keep(here.key, &did, began.elapsed());
            made.insert(here.key, did);
        }
        Ok(made[&spec.key].get(out).cloned().unwrap_or(Data::Nothing))
    }
}
