// SPDX-License-Identifier: GPL-3.0-or-later
//! What the settings panel has to look at many objects for, worked out by jobs: which settings differ among all that are
//! picked, and which objects a field that takes one offers.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use orrastra_core::{Job, State, WhichStep};
use orrastra_nodes::{Time, at};
use orrastra_scene::{DIMENSIONS, Name, Object, Scene, Setting, Value, object_settings};

/// What it was worked out for: the version, the moment, the active object, and where the list of what is picked lies.
pub type Asked = (u64, Time, Option<Name>, usize);

/// How the settings of the active object compare with those of all others that are picked.
#[derive(Default)]
pub struct Same {
    active: Option<Name>,
    picked: Arc<[Name]>,
    /// The step of the shape, or None for the object itself, and the channel.
    differs: HashSet<(Option<Name>, Name)>,
    /// How many of the picked have this step.
    have: HashMap<Name, usize>,
    /// How many of the picked can't be seen, though they change too.
    pub hidden: usize,
}

impl Same {
    /// Whether this is about what is picked in `state`.
    pub fn fits(&self, state: &State) -> bool {
        self.active == state.active && Arc::ptr_eq(&self.picked, &state.picked)
    }

    pub fn differs(&self, step: Option<&Name>, channel: &Name) -> bool {
        self.differs.contains(&(step.cloned(), channel.clone()))
    }

    pub fn have(&self, step: &Name) -> usize {
        self.have.get(step).copied().unwrap_or(1)
    }

    pub fn of(state: &State, time: Time, job: &Job) -> Result<Same> {
        let (scene, at) = (&state.scene, at(time));
        let object_now = |id: &Name| {
            let (id, object) = scene.objects().full(id)?;
            Some((at.object)(scene, id, object, time))
        };
        let node_now = |id: &Name| {
            let (id, node) = scene.nodes().full(id)?;
            Some((at.node)(scene, id, node, time))
        };
        let mut new = Same {
            active: state.active.clone(),
            picked: state.picked.clone(),
            ..Same::default()
        };
        let first = state.active.as_ref().and_then(&object_now);
        let Some(first) = first.as_deref() else { return Ok(new) };
        let steps = first.node().map_or(vec![], |n| WhichStep::all(scene, n));
        new.have = steps.iter().map(|(_, id)| (id.clone(), 1)).collect();
        // a layer of paint is the same only where it is shared
        let layers = |o: &Object| o.paint().map_or(vec![], |top| scene.steps(top, usize::MAX));
        let mut painted = layers(first);
        painted.retain(|id| !new.have.contains_key(id));
        new.have.extend(painted.iter().map(|id| (id.clone(), 1)));
        let painted: HashSet<Name> = painted.into_iter().collect();
        let settings: Vec<&Setting> = object_settings()
            .flat_map(|(_, all)| all)
            .chain([&*DIMENSIONS])
            .collect();
        let own: Vec<Option<Value>> = settings.iter().map(|s| value(scene, first, s)).collect();
        for (i, id) in state.picked.iter().enumerate() {
            if i % 256 == 0 {
                job.check()?;
            }
            let other = object_now(id);
            let seen = other.as_ref().is_some_and(|o| scene.shows(o, "view"));
            new.hidden += usize::from(!seen);
            let Some(other) = other.as_deref().filter(|_| Some(id) != state.active.as_ref()) else {
                continue;
            };
            for (s, own) in settings.iter().zip(&own) {
                new.compare(None, s, own.as_ref(), value(scene, other, s).as_ref());
            }
            if !painted.is_empty() {
                for id in layers(other).iter().filter(|id| painted.contains(*id)) {
                    *new.have.entry(id.clone()).or_default() += 1;
                }
            }
            // a linked copy has the very same shape
            let others: HashMap<WhichStep, Name> = match other.node() {
                Some(n) if other.node() != first.node() => WhichStep::all(scene, n).into_iter().collect(),
                _ => HashMap::new(),
            };
            for (which, mine) in &steps {
                let theirs = if other.node() == first.node() {
                    Some(mine)
                } else {
                    others.get(which)
                };
                let Some(theirs) = theirs else { continue };
                *new.have.entry(mine.clone()).or_default() += 1;
                let (Some(a), Some(b)) = (scene.nodes().get(mine), scene.nodes().get(theirs)) else {
                    continue;
                };
                if Arc::ptr_eq(a, b) {
                    continue;
                }
                let (Some(a), Some(b)) = (node_now(mine), node_now(theirs)) else {
                    continue;
                };
                for s in scene.kind(&a).iter().flat_map(|k| &k.settings) {
                    let of = |v: Option<&Value>| Some(v.unwrap_or(&s.default).clone());
                    new.compare(
                        Some(mine),
                        s,
                        of(a.setting(&s.id)).as_ref(),
                        of(b.setting(&s.id)).as_ref(),
                    );
                }
            }
        }
        Ok(new)
    }

    fn compare(&mut self, step: Option<&Name>, s: &Setting, a: Option<&Value>, b: Option<&Value>) {
        if a == b {
            return;
        }
        let part = |v: Option<&Value>, i: usize| match v {
            Some(Value::List(l)) => l.get(i).cloned(),
            other => other.cloned(),
        };
        for i in 0..s.wide() {
            let (a, b) = (part(a, i), part(b, i));
            // 1 and 1.0 are the same to a person
            let number = |v: &Option<Value>| v.as_ref().and_then(Value::number);
            if a != b && (number(&a).is_none() || number(&a) != number(&b)) {
                self.differs.insert((step.cloned(), s.channel(i)));
            }
        }
    }
}

fn value(scene: &Scene, object: &Object, s: &Setting) -> Option<Value> {
    if s.id == DIMENSIONS.id {
        return scene.dimensions(object).map(Value::from);
    }
    object.setting(&s.id).cloned()
}

/// Objects whose name has something in it, the best first.
#[derive(Default)]
pub struct Named {
    pub query: String,
    pub all: Vec<(Name, Name)>,
}

impl Named {
    pub const MOST: usize = 200;

    pub fn find(scene: &Scene, query: String, job: &Job) -> Result<Named> {
        let wanted = query.trim().to_lowercase();
        let mut all = vec![];
        for (i, (id, _)) in scene.objects().iter().enumerate() {
            if i % 4096 == 0 {
                job.check()?;
            }
            let label = scene.label(id);
            let lower = label.to_lowercase();
            if lower.contains(&wanted) {
                let rate = (lower != wanted, !lower.starts_with(&wanted), lower.len(), lower);
                all.push((rate, id.clone(), label.clone()));
            }
        }
        if all.len() > Named::MOST {
            all.select_nth_unstable_by(Named::MOST, |a, b| a.0.cmp(&b.0));
            all.truncate(Named::MOST);
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));
        let all = all.into_iter().map(|(_, id, label)| (id, label)).collect();
        Ok(Named { query, all })
    }
}
