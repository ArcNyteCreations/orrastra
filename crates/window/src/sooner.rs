// SPDX-License-Identifier: GPL-3.0-or-later
//! The short way for a dragged number: the 3D view gets the new shape from the hand, and the scene, the results and the journal follow.
//! Both ways make the same shape; this one only shows it sooner.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use orrastra_core::{Answers, Desk, Dragged, State, Urgency};
use orrastra_geometry::Bench;
use orrastra_nodes::{Ahead, Engine, Results, Time};
use orrastra_scene::{Map, Name, Node, Scene};
use orrastra_ui::{Button, Ui};
use orrastra_view::{Parts, Surfaces};

use crate::Inside;

/// A hand that stays still for so long lets the scene catch up, with everything else that hangs on what it drags.
const REST: Duration = Duration::from_millis(100);
/// How many shapes in the view a drag may change on this way.
const MOST: usize = 4;

/// What the window knows of the drag that goes on.
#[derive(Default)]
pub(crate) struct Sooner {
    way: Option<Way>,
    /// The newest command of the drag, and when it came.
    moved: Option<(u64, Instant)>,
    /// For versions of what the view shows and of their scenes, how many commands are in them.
    done: VecDeque<([u64; 2], u64)>,
    /// How many commands are in the shapes of the last picture.
    drawn: u64,
    /// There was a 3D view in it.
    seen: bool,
    /// The last command of a drag that the clocks heard of.
    told: Option<u64>,
}

struct Way {
    drag: u64,
    /// The command it was made from.
    asked: u64,
    time: Time,
    ready: Arc<OnceLock<Ready>>,
}

enum Ready {
    /// So far the drag has changed nothing.
    NotYet,
    /// This drag goes the long way.
    Never,
    Yes(Box<Held>),
}

struct Held {
    /// The scene the drag changes: as it was, or with the first of what the drag makes.
    base: Scene,
    /// The drag makes the node.
    is_new: bool,
    node: Name,
    /// What the view shows of it, by node.
    shown: Vec<(Name, Ahead)>,
    /// A shape came that takes longer.
    ended: AtomicBool,
}

/// One move of the drag, for the job that makes what the view shows.
pub(crate) struct Short {
    pub dragged: Arc<Dragged>,
    ready: Arc<OnceLock<Ready>>,
    /// The hand rests, or it let go.
    pub rests: bool,
}

impl Sooner {
    /// Lets go of the last drag's shapes.
    pub fn forget(&mut self, desk: &Desk) {
        desk.used(self.way.take().map(|way| way.ready));
    }

    /// The view is asked for this version, of this one of the scene, which has so many commands in it.
    pub fn is_done(&mut self, version: [u64; 2], done: u64) {
        match self.done.back_mut() {
            Some(last) if last.0 == version => last.1 = last.1.max(done),
            _ => self.done.push_back((version, done)),
        }
        if self.done.len() > 64 {
            self.done.pop_front();
        }
    }

    /// These are drawn.
    pub fn drawn(&mut self, parts: &Parts) {
        // while a hand goes on, what is seen is a little behind the scene all the time, and never all of it is there
        let is_in = |[shown, scene]: [u64; 2]| scene <= parts.has || parts.is_settled() && shown == parts.of.0;
        let has = self.done.iter().rev().find(|d| is_in(d.0)).map(|d| d.1);
        self.seen = true;
        self.drawn = self.drawn.max(has.max(parts.ahead).unwrap_or(0));
    }

    /// What the last picture has to do with a drag. `dragged` is the newest command of one.
    pub fn answers(&mut self, dragged: Option<u64>) -> Answers {
        let asks = dragged.filter(|asked| self.told != Some(*asked));
        self.told = dragged;
        Answers {
            asks,
            has: if std::mem::take(&mut self.seen) {
                self.drawn
            } else {
                u64::MAX
            },
        }
    }
}

impl Inside {
    /// The short way for the drag that goes on, when it has one. It is made beside the window, so the first moves go the long way.
    pub(crate) fn short_way(&mut self, ui: &mut Ui, time: Time) -> Option<Short> {
        let dragged = self.desk.dragged()?;
        let from = dragged.from.clone()?;
        if self.canvases.previewed().is_some() || self.look.plays {
            return None;
        }
        let moved = match self.sooner.moved {
            Some((asked, moved)) if asked == dragged.asked => moved,
            _ => {
                let now = Instant::now();
                self.sooner.moved = Some((dragged.asked, now));
                now
            }
        };
        let begins = match &self.sooner.way {
            Some(way) if way.drag == dragged.number && way.time == time => {
                matches!(way.ready.get(), Some(Ready::NotYet)) && way.asked != dragged.asked
            }
            Some(way) if way.drag == dragged.number => return None, // the frame changed under it
            _ => true,
        };
        if begins {
            let ready = Arc::new(OnceLock::new());
            let old = self.sooner.way.replace(Way {
                drag: dragged.number,
                asked: dragged.asked,
                time,
                ready: ready.clone(),
            });
            self.desk.used(old.map(|way| way.ready));
            let (engine, parts, dragged, waker) = (
                self.desk.engine().clone(),
                self.parts.get(),
                dragged.clone(),
                self.desk.clone(),
            );
            let work = move |_: &Arc<_>| {
                let made = Held::begin(&engine, &dragged, &from, &parts, time);
                waker.used((from, parts));
                Ok(made)
            };
            let done = move |made: anyhow::Result<Ready>| {
                let _ = ready.set(made.unwrap_or(Ready::Never));
            };
            self.desk.jobs().start("short way", "View", Urgency::Hand, work, done);
        }
        let way = self.sooner.way.as_ref()?;
        let Some(Ready::Yes(held)) = way.ready.get() else {
            return None;
        };
        if held.ended.load(Ordering::Acquire) {
            return None;
        }
        let rested = moved.elapsed();
        let holds = ui.held(Button::Left) || self.drag.is_some();
        if holds && rested < REST {
            ui.again((REST - rested).as_secs_f64());
        }
        Some(Short {
            ready: way.ready.clone(),
            rests: !self.desk.behind() && (!holds || rested >= REST),
            dragged,
        })
    }
}

impl Held {
    fn begin(engine: &Engine, dragged: &Dragged, from: &State, parts: &Parts, time: Time) -> Ready {
        let Ok(new) = dragged.ask.on(from) else {
            return Ready::Never;
        };
        let from = &from.scene;
        let changed = new.differs(from);
        let makes: Vec<_> = changed
            .iter()
            .filter(|n| from.nodes().get(n).is_none())
            .cloned()
            .collect();
        let (node, base) = if let [node] = &makes[..] {
            // a new step: from now on only its settings change. Until the view has it, it comes the long way
            if !parts.all.iter().any(|p| p.node == *node) {
                return Ready::NotYet;
            }
            (node.clone(), new)
        } else {
            if new.differs_beside(from).iter().any(|c| !c.is_empty()) || changed.len() > 1 {
                return Ready::Never;
            }
            let Some(node) = changed.into_iter().next() else {
                return Ready::NotYet;
            };
            (node, from.clone())
        };
        let from = &base;
        let (mut next, mut seen, mut shown) = (vec![node.clone()], HashSet::new(), vec![]);
        while let Some(at) = next.pop() {
            next.extend(from.wires_out(&at).map(|w| w.to.clone()));
            if seen.insert(at.clone()) && from.objects_of(&at).any(|o| parts.places.contains_key(o)) {
                shown.push(at);
            }
        }
        if shown.is_empty() || shown.len() > MOST {
            return Ready::Never;
        }
        let ways = shown.into_iter().map(|of| {
            let way = engine.ahead(from, time, &node, &of)?;
            Some((of, way))
        });
        let Some(shown) = ways.collect() else {
            return Ready::Never;
        };
        let held = Held {
            is_new: !makes.is_empty(),
            base,
            node,
            shown,
            ended: AtomicBool::new(false),
        };
        // a card that is moved in the node editor changes no shape
        match held.change(dragged) {
            Some(change) if held.is_new || !change.is_empty() => Ready::Yes(Box::new(held)),
            _ => Ready::Never,
        }
    }

    /// What is another one in the node with this command.
    fn change(&self, dragged: &Dragged) -> Option<Map> {
        let from = dragged.from.as_ref()?;
        let new = dragged.ask.on(from).ok()?;
        // what makes a node may do more than that, and then it is not only settings that change
        let same = |new: &Scene| {
            let [objects, rest @ ..] = new.differs_beside(&self.base);
            let same = |id: &Name| new.objects().get(id) == self.base.objects().get(id);
            objects.iter().all(same)
                && rest.iter().all(|c| c.is_empty())
                && new.differs(&self.base).iter().all(|n| *n == self.node)
        };
        if self.is_new && !same(&new) {
            return None;
        }
        let (old, new) = (self.base.nodes().get(&self.node)?, new.nodes().get(&self.node)?);
        let settings = &self.base.kind(old)?.settings;
        let mut change = Map::default();
        for s in settings.iter() {
            let of = |node: &Node| node.setting(&s.id).unwrap_or(&s.default).clone();
            let now = of(new);
            if now != of(old) {
                change.set(&s.id, now);
            }
        }
        Some(change)
    }
}

impl Short {
    /// What the view shows with this move. None when that comes the long way.
    pub fn parts(
        &self,
        old: &Parts,
        version: u64,
        results: &Results,
        surfaces: &Surfaces,
        bench: &Bench,
    ) -> Option<Parts> {
        let Some(Ready::Yes(held)) = self.ready.get() else {
            return None;
        };
        let there = |of: &(Name, Ahead)| Parts::is_worked_out(results, version, &of.0);
        if self.rests && held.shown.iter().all(there) {
            return None;
        }
        let number = self.dragged.asked;
        if old.ahead == Some(number) {
            return Some(old.clone());
        }
        let made = held.change(&self.dragged).and_then(|change| {
            held.shown.iter().try_fold(old.clone(), |parts, (node, ahead)| {
                parts.ahead(node, &ahead.shown(&change, bench)?, number, surfaces, bench)
            })
        });
        held.ended.fetch_or(made.is_none(), Ordering::AcqRel);
        made
    }
}
