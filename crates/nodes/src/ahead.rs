// SPDX-License-Identifier: GPL-3.0-or-later
//! The short way for a drag: the shape as it is with other settings of one node, before the scene has them.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_geometry::Bench;
use orrastra_scene::{Map, Name, Scene, Setting, User};

use crate::left_out::Came;
use crate::plan::{How, Plan, Spec, Within};
use crate::{Data, Engine, Sort, Time};

/// The way from one node to another that shows it, with all that comes in beside it. Made once, when a drag begins.
pub struct Ahead {
    engine: Engine,
    /// The settings that can be changed.
    settings: &'static [Setting],
    driven: Vec<String>,
    /// The held node first, the one that shows it last.
    way: Vec<Step>,
}

struct Step {
    spec: Arc<Spec>,
    inputs: Vec<Input>,
}

enum Input {
    /// It stays as it is during the drag.
    There(Came),
    /// What this step of the way made.
    Step(usize),
}

impl Engine {
    /// Gets ready for a drag of one node, as another one shows it. None when the drag has to go the long way: something between the two takes longer than microseconds, an expression looks at the
    /// held node, or something that comes in beside it is not worked out. Looks at the whole scene, so for jobs.
    pub fn ahead(&self, scene: &Scene, time: Time, held: &Name, shown: &Name) -> Option<Ahead> {
        let mut plan = Plan::new(self.codes(), Within::new(scene.clone(), time));
        let last = plan.spec(shown);
        if plan.read_by.contains_key(&User::Node(held.clone())) {
            return None;
        }
        let node = scene.nodes().get(held)?;
        let mut way: Vec<Step> = vec![];
        // for each that was looked at, its place on the way. None: the held node is not before it
        let mut places: HashMap<*const Spec, Option<usize>> = HashMap::new();
        let mut left = vec![(last.clone(), false)];
        while let Some((spec, looked)) = left.pop() {
            let me = Arc::as_ptr(&spec);
            if places.contains_key(&me) {
                continue;
            }
            let is_held = spec.node == *held;
            if !looked && !is_held {
                let before: Vec<_> = spec.inputs.iter().map(|(_, from, _)| (from.clone(), false)).collect();
                left.push((spec, true));
                left.extend(before);
                continue;
            }
            let from = |spec: &Arc<Spec>| places.get(&Arc::as_ptr(spec)).copied().flatten();
            let place = if is_held || spec.inputs.iter().any(|(_, s, _)| from(s).is_some()) {
                if !matches!(&spec.how, How::Code { code, .. } if matches!(code.sort, Sort::Quick)) {
                    return None;
                }
                let inputs = spec.inputs.iter().map(|(_, s, _)| match from(s) {
                    Some(step) => Some(Input::Step(step)),
                    None => self.known(&s.key).map(Input::There),
                });
                let inputs = inputs.collect::<Option<_>>()?;
                way.push(Step { spec, inputs });
                Some(way.len() - 1)
            } else {
                None
            };
            places.insert(me, place);
        }
        places[&Arc::as_ptr(&last)]?;
        Some(Ahead {
            engine: self.clone(),
            settings: &scene.kind(node)?.settings,
            driven: scene.driven(node.all()).into_iter().map(|s| s.to_string()).collect(),
            way,
        })
    }
}

impl Ahead {
    /// What the last node gives when the held one has these settings: the same as the engine makes of the changed scene. None when it
    /// can't be, and then the engine says why.
    pub fn shown(&self, change: &Map, bench: &Bench) -> Option<Arc<[Data]>> {
        let (held, rest) = self.way.split_first()?;
        let mut made = Vec::with_capacity(self.way.len());
        let changed = self.changed(&held.spec, change)?;
        made.push(self.work(&changed, &held.inputs, &made, bench)?);
        for step in rest {
            made.push(self.work(&step.spec, &step.inputs, &made, bench)?);
        }
        made.pop().map(|came| came.data)
    }

    fn work(&self, spec: &Spec, inputs: &[Input], made: &[Came], bench: &Bench) -> Option<Came> {
        let inputs = inputs.iter().map(|input| match input {
            Input::There(came) => Ok(came.clone()),
            Input::Step(step) => Ok(made[*step].clone()),
        });
        self.engine.work_out(spec, &inputs.collect::<Vec<_>>(), bench).ok()
    }

    fn changed(&self, spec: &Spec, change: &Map) -> Option<Spec> {
        let mut spec = spec.clone();
        let How::Code { settings, .. } = &mut spec.how else {
            return None;
        };
        for (id, value) in change.iter() {
            let place = self.settings.iter().position(|s| *s.id == **id)?;
            if self.driven.iter().any(|d| **d == **id) || self.settings[place].refuses(value).is_some() {
                return None;
            }
            settings[place] = value.clone();
        }
        Some(spec)
    }
}
