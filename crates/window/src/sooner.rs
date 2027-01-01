// SPDX-License-Identifier: GPL-3.0-or-later
//! The short way for a dragged number: the 3D view gets the new shape from the hand, and the scene, the results and the journal follow.
//! Both ways make the same shape; this one only shows it sooner.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use orrastra_core::{Answers, Desk, Dragged, State, Urgency};
use orrastra_geometry::Bench;
use orrastra_nodes::{Ahead, Engine, Results, Time, places};
use orrastra_scene::{Map, Name, Node, Object, Scene};
use orrastra_ui::{Button, Ui};
use orrastra_view::{Parts, Surfaces};

use crate::Inside;

/// A hand that stays still for so long lets the scene catch up, with everything else that hangs on what it drags.
const REST: Duration = Duration::from_millis(100);
/// So long without a move, and what waits for the hand comes also in the middle of a drag.
const PAUSE: Duration = Duration::from_millis(300);
/// How many shapes in the view a drag may change on this way.
const MOST: usize = 4;
/// A picture waits so long for the shape that goes in it. It takes a fraction of that, except where a part has a great many steps.
pub(crate) const WAITS: Duration = Duration::from_millis(4);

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
    /// The one this drag had before.
    before: Option<Arc<OnceLock<Ready>>>,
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
    time: Time,
    node: Name,
    /// What the view shows of it, by node.
    shown: Vec<(Name, Ahead)>,
    /// A shape came that takes longer.
    ended: AtomicBool,
    /// The drag makes something else by now: a cut that became a slice has a piece. Then a new way is looked for.
    other: AtomicBool,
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
    /// Whether the hand moved something while the last picture was made, and the next one can have it: that needs nothing but this window.
    pub(crate) fn hand_is_ahead(&self) -> bool {
        let Some((way, dragged)) = self.sooner.way.as_ref().zip(self.desk.dragged()) else {
            return false;
        };
        let goes = match way.ready.get() {
            Some(Ready::Yes(held)) => ![&held.ended, &held.other].iter().any(|is| is.load(Ordering::Acquire)),
            _ => false,
        };
        goes && way.drag == dragged.number && !self.parts.is_asked(dragged.asked)
    }

    /// Whether the hand changes something just now, by a button or by a key. What only tells about it waits until it rests, or the
    /// picture would have to wait for that.
    pub(crate) fn hand_works(&self, ui: &mut Ui) -> bool {
        if ui.held(Button::Left) || self.is_sculpting(ui) {
            return true;
        }
        let moved = self.sooner.moved.filter(|_| self.drag.is_some());
        let left = moved.map_or(Duration::ZERO, |(_, at)| PAUSE.saturating_sub(at.elapsed()));
        if !left.is_zero() {
            ui.again(left.as_secs_f64());
        }
        !left.is_zero()
    }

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
                let over = match way.ready.get() {
                    Some(Ready::NotYet) => true,
                    Some(Ready::Yes(held)) => held.other.load(Ordering::Acquire),
                    _ => false,
                };
                over && way.asked != dragged.asked
            }
            Some(way) if way.drag == dragged.number => return None, // the frame changed under it
            _ => true,
        };
        if begins {
            let ready = Arc::new(OnceLock::new());
            let before = self.sooner.way.as_ref().filter(|way| way.drag == dragged.number);
            let before = before.and_then(|way| match way.ready.get() {
                Some(Ready::Yes(_)) => Some(way.ready.clone()),
                _ => way.before.clone(),
            });
            let old = self.sooner.way.replace(Way {
                drag: dragged.number,
                asked: dragged.asked,
                time,
                ready: ready.clone(),
                before: before.clone(),
            });
            self.desk.used(old.map(|way| way.ready));
            let (engine, parts, dragged, waker) = (
                self.desk.engine().clone(),
                self.parts.get(),
                dragged.clone(),
                self.desk.clone(),
            );
            let work = move |_: &Arc<_>| {
                let held = before.as_ref().and_then(|ready| ready.get());
                let held = held.and_then(|ready| {
                    if let Ready::Yes(held) = ready {
                        Some(&**held)
                    } else {
                        None
                    }
                });
                let made = Held::begin(&engine, &dragged, &from, (&parts, held), time);
                waker.used((from, parts, before));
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
        if [&held.ended, &held.other].iter().any(|is| is.load(Ordering::Acquire)) {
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
    fn begin(
        engine: &Engine,
        dragged: &Dragged,
        from: &State,
        (parts, before): (&Parts, Option<&Held>),
        time: Time,
    ) -> Ready {
        let Ok(new) = dragged.ask.on(from) else {
            return Ready::Never;
        };
        // a slice that is a cut again has no piece, and the view may still show it
        let gone = before.map(|held| held.base.differs_beside(&new));
        let is_gone = |id: &Name| new.objects().get(id).is_none() && parts.places.contains_key(id);
        if gone.is_some_and(|[objects, ..]| objects.iter().any(is_gone)) {
            return Ready::NotYet;
        }
        let from = &from.scene;
        let changed = new.differs(from);
        let makes: Vec<_> = changed
            .iter()
            .filter(|n| from.nodes().get(n).is_none())
            .cloned()
            .collect();
        let (node, base) = if !makes.is_empty() {
            // a new step: from now on only its settings change, and what else is new hangs on it. Until the view has all, it comes the
            // long way
            let goes_in = |node: &Name| new.wires_in(node).any(|w| makes.contains(&w.from));
            let mut first = makes.iter().filter(|n| !goes_in(n));
            let (Some(node), None) = (first.next(), first.next()) else {
                return Ready::Never;
            };
            let has = |node: &Name| parts.all.iter().any(|p| p.node == *node);
            if !makes.iter().all(|n| new.objects_of(n).next().is_none() || has(n)) {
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
        // what goes along with a part of one of them has to be told where that is, which only a command does
        let followed = |of: &Name| {
            from.objects_of(of).any(|o| {
                let follows = |c: &Name| from.objects().get(c).is_some_and(|c| c.followed_part().is_some());
                from.children(o).any(follows) || from.objects().get(o).is_some_and(|o| o.origin_part().is_some())
            })
        };
        if from.followers().next().is_some() && shown.iter().any(followed) {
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
            time,
            ended: AtomicBool::new(false),
            other: AtomicBool::new(false),
        };
        // a card that is moved in the node editor changes no shape
        match held.change(dragged) {
            Some(change) if held.is_new || !change.is_empty() => Ready::Yes(Box::new(held)),
            _ => Ready::Never,
        }
    }

    /// Whether this object is the same in both, or only its origin moved: then its shape stands where it stood.
    fn stands_still(&self, new: &Scene, id: &Name) -> bool {
        let (Some(is), Some(was)) = (new.objects().get(id), self.base.objects().get(id)) else {
            return false;
        };
        if is == was {
            return true;
        }
        let mut moved = Object::clone(was);
        moved.set_transform(&is.transform());
        let [a, b] = [new, &self.base].map(|scene| places(scene, self.time).world_and_origin(id));
        let (Some((a, _)), Some((b, _))) = (a, b) else {
            return false;
        };
        let far = |a: f64, b: f64| (a - b).abs() > 1e-9 * (1.0 + a.abs());
        let turns = a.turn.iter().flatten().zip(b.turn.iter().flatten());
        moved == **is && !a.at.iter().zip(&b.at).chain(turns).any(|(a, b)| far(*a, *b))
    }

    /// Whether this node is the same in both with what goes into it. Made anew by each move, it always counts as another one.
    fn says_the_same(&self, new: &Scene, id: &Name) -> bool {
        let nodes = [new, &self.base].map(|scene| scene.nodes().get(id));
        nodes[0] == nodes[1] && new.wires_in(id).eq(self.base.wires_in(id))
    }

    /// What is another one in the node with this command.
    fn change(&self, dragged: &Dragged) -> Option<Map> {
        let from = dragged.from.as_ref()?;
        let new = dragged.ask.on(from).ok()?;
        // what makes a node may do more than that, and then it is not only settings that change
        let same = |new: &Scene| {
            let [objects, rest @ ..] = new.differs_beside(&self.base);
            let same = |id: &Name| self.stands_still(new, id);
            objects.iter().all(same)
                && rest.iter().all(|c| c.is_empty())
                && new
                    .differs(&self.base)
                    .iter()
                    .all(|n| *n == self.node || self.says_the_same(new, n))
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
        let Some(change) = held.change(&self.dragged) else {
            held.other.store(true, Ordering::Release);
            return None;
        };
        let made = held.shown.iter().try_fold(old.clone(), |parts, (node, ahead)| {
            parts.ahead(node, &ahead.shown(&change, bench)?, number, surfaces, bench)
        });
        held.ended.fetch_or(made.is_none(), Ordering::AcqRel);
        made
    }
}
