// SPDX-License-Identifier: GPL-3.0-or-later
//! The short way for a drag: the shape as it is with other settings of one node, before the scene has them.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use orrastra_field::{Shape, changed, moved_onto};
use orrastra_geometry::Bench;
use orrastra_scene::{Map, Name, Scene, Setting, User};

use crate::engine::with_call;
use crate::left_out::Came;
use crate::plan::{How, Plan, Spec, Within};
use crate::shapes::{self, Footprint};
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
    /// What it gives without the move, once somebody asked and when it gives anything.
    before: OnceLock<Option<Came>>,
    /// Where it looks at what comes in for that.
    looked: OnceLock<Option<Footprint>>,
}

/// What a step gives with a move, and where that differs from before the drag.
struct Moved {
    made: Came,
    /// None: it isn't known, or there is nothing to compare it with.
    apart: Option<Apart>,
}

/// Of a step with one shape for an output that counts.
#[derive(Clone, Copy)]
struct Apart {
    /// A box round all that differs. None: nothing does.
    within: Option<[[f64; 3]; 2]>,
    /// The shape goes as far in every direction as it did.
    as_far: bool,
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
                let before = self
                    .known(&spec.key)
                    .map_or_else(OnceLock::new, |known| Some(known).into());
                way.push(Step {
                    spec,
                    inputs,
                    before,
                    looked: OnceLock::new(),
                });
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
    /// What the last node gives when the held one has these settings: the same as the engine makes of the changed scene, but
    /// for the last digits of what rays measure. None when it
    /// can't be, and then the engine says why.
    pub fn shown(&self, change: &Map, bench: &Bench) -> Option<Arc<[Data]>> {
        let mut made: Vec<Moved> = Vec::with_capacity(self.way.len());
        for (i, step) in self.way.iter().enumerate() {
            let one = match i {
                0 => self.worked(step, &self.changed(&step.spec, change)?, &made, bench)?,
                _ => match self.stays(step, &made, bench) {
                    Some(one) => one,
                    None => self.worked(step, &step.spec, &made, bench)?,
                },
            };
            made.push(one);
        }
        made.pop().map(|last| last.made.data)
    }

    fn worked(&self, step: &Step, spec: &Spec, made: &[Moved], bench: &Bench) -> Option<Moved> {
        let inputs = step.inputs.iter().map(|input| match input {
            Input::There(came) => Ok(came.clone()),
            Input::Step(step) => Ok(made[*step].made.clone()),
        });
        let inputs: Vec<_> = inputs.collect();
        let new = self.engine.work_out(spec, &inputs, bench).ok()?;
        // nobody asks it of the last one
        let apart = if made.len() + 1 < self.way.len() {
            self.before(step, bench)
                .and_then(|old| Some((field(old)?, field(&new)?)))
                .map(|(old, new)| Apart {
                    within: changed(old, new),
                    as_far: old.hold() == new.hold(),
                })
        } else {
            None
        };
        Some(Moved { made: new, apart })
    }

    /// What a step gives that is laid on a shape which only changed where it doesn't look: the same steps as before, on that shape. So a
    /// wall with dozens of screws in it is not looked through anew for each of them. None when it has to be worked out.
    fn stays(&self, step: &Step, made: &[Moved], bench: &Bench) -> Option<Moved> {
        let ([Input::Step(on)], [(to, _, 0)]) = (&step.inputs[..], &step.spec.inputs[..]) else {
            return None;
        };
        let apart = made[*on].apart.filter(|apart| apart.as_far)?;
        let (was, own) = (self.before(&self.way[*on], bench)?, self.before(step, bench)?);
        // what is left out can come back with the move, and other steps can go
        if ![was, own, &made[*on].made].iter().all(|came| came.is_whole()) {
            return None;
        }
        let (old, new) = (field(was)?, field(&made[*on].made)?);
        let looks = |of: &Arc<Shape>| {
            let come = [(*to, Data::Field(of.clone()))];
            with_call(&step.spec, &come, bench, None, shapes::footprint).flatten()
        };
        let looked = step.looked.get_or_init(|| looks(old)).as_ref()?;
        if apart.within.is_some_and(|within| looked.meets(within)) || looks(new).as_ref() != Some(looked) {
            return None;
        }
        let all = own.iter().map(|data| match data {
            Data::Field(of) => moved_onto(of, old, new).map(Data::Field),
            _ => None,
        });
        Some(Moved {
            made: all.collect::<Option<Arc<[Data]>>>()?.into(),
            apart: Some(apart),
        })
    }

    fn before<'s>(&self, step: &'s Step, bench: &Bench) -> Option<&'s Came> {
        let work = || {
            let inputs = step.inputs.iter().map(|input| match input {
                Input::There(came) => Some(Ok(came.clone())),
                Input::Step(step) => self.before(&self.way[*step], bench).cloned().map(Ok),
            });
            let inputs: Vec<_> = inputs.collect::<Option<_>>()?;
            self.engine.work_out(&step.spec, &inputs, bench).ok()
        };
        step.before.get_or_init(work).as_ref()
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

fn field(data: &[Data]) -> Option<&Arc<Shape>> {
    match data.first()? {
        Data::Field(shape) => Some(shape),
        _ => None,
    }
}
