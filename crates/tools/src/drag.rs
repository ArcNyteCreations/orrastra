// SPDX-License-Identifier: GPL-3.0-or-later
//! One use of a tool, from first to last: a plain value that takes what the hand and the keys do and answers with a command,
//! each time the whole of it anew, so all of it is one undo step.

use std::sync::Arc;

use orrastra_core::{Args, Ask, Camera, Handling, Pivot, Pointer, State, round_to};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Kind, Map, Name, Range, STILL, Setting, Turn, V3, Value};

use crate::strip::{Control, Of, Strip};
use crate::{Follows, Number, Tool};

/// The setting of a command that says which axes its numbers go along.
const ORIENTATION: &str = "orientation";

/// What a tool has taken hold of.
#[derive(Clone, Debug)]
pub struct Hold {
    /// Settings that are given already: what it works on, and where. What the command has no such setting for doesn't count.
    pub given: Map,
    /// The place it goes about, in the world.
    pub middle: V3,
    /// By columns, each of length 1. Of a face: two in its plane, and the way out of it. Of objects: the axes of the active one.
    pub axes: Turn,
    /// Locks and typed numbers go along these axes first, not along the world's.
    pub local: bool,
}

impl Hold {
    fn axis(&self, i: usize) -> V3 {
        column(&self.axes, i)
    }

    /// Of these objects, as they stand at a moment. None when there are none.
    pub fn of_objects(state: &State, time: Time, objects: &[Name], handling: Handling) -> Option<Hold> {
        let scene = &state.scene;
        let mut places = places(scene, time);
        let frames: Vec<_> = objects.iter().filter_map(|id| places.frame(id)).collect();
        let sum = frames.iter().fold([0.0; 3], |sum, f| along(sum, f.at, 1.0));
        let active = state.active.as_ref().filter(|a| objects.contains(a));
        let frame = active.or(objects.last()).and_then(|a| places.frame(a))?;
        let middle = match handling.pivot {
            Pivot::Active if active.is_some() => frame.at,
            Pivot::Cursor => scene.cursor().unwrap_or_default().0,
            _ => sum.map(|x| x / frames.len() as f64),
        };
        let mut given = Map::default();
        if objects.len() != state.picked.len() {
            let all = objects.iter().map(|o| Value::Text(o.clone()));
            given.set("objects", Value::List(all.collect()));
        }
        if handling.pivot != Pivot::Individual {
            given.set("about", middle.into());
        }
        Some(Hold {
            given,
            middle,
            axes: frame.apart().map_or(STILL, |a| a.0),
            local: handling.local,
        })
    }
}

/// Where a number may go: anywhere, along one axis, or anywhere but along one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lock {
    #[default]
    Free,
    Axis(usize),
    Plane(usize),
}

/// What the hand or a key did.
#[derive(Clone, Debug)]
pub enum Input {
    Pointer(Pointer),
    /// The pointer is here now without having come: it comes in from outside, or the view is elsewhere in the window.
    Here(Pointer),
    /// A click, or the button of the first drag let go of: this number is done, on to the next.
    Next,
    /// The wheel, in notches.
    Wheel(f64),
    /// The key of an axis. Of objects the world's first, pressed again their own, then free again; in the plane of a face one of
    /// its two, pressed again both.
    Lock(Lock),
    /// A number typed for a place in [`Drag::slots`]. None: the hand has it again.
    Typed(usize, Option<f64>),
    /// Another setting.
    Set(Name, Value),
    /// The arrow keys: one step this way in the view, or a tenth of it.
    Nudge([f64; 2], bool),
    /// Takes the last click back, not a step of the scene.
    Back,
    Keep,
    GiveUp,
}

/// What came of it.
#[derive(Clone, Debug, Default)]
pub struct Told {
    /// Give this command. It takes the place of the one before.
    pub ask: Option<Ask>,
    pub end: Option<End>,
    /// Why it was not taken, in words.
    pub refused: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// To be remembered for the next time.
    Kept(Map),
    /// What was done under this number has to be taken back.
    GivenUp(u64),
    /// The same, but what it made stays, where it was made.
    Left,
}

/// What is drawn over the view, in the world.
#[derive(Clone, Debug, PartialEq)]
pub enum Guide {
    Line([V3; 2]),
    /// A line without an end, along X, Y or Z.
    Axis {
        at: V3,
        way: V3,
        axis: usize,
    },
}

/// What was done to one number.
#[derive(Clone, Debug)]
struct Moved {
    /// How far it had come when it began to count anew. Of a place, meters in the world; of a turn, degrees in the first; of a
    /// size, how many times it.
    before: V3,
    typed: [Option<f64>; 3],
    lock: Lock,
    /// Along the held axes, not the world's.
    local: bool,
    /// Without a lock it turns about this axis.
    about: Option<usize>,
}

#[derive(Clone)]
pub struct Drag {
    tool: Arc<Tool>,
    hold: Hold,
    number: u64,
    /// Settings that were remembered or changed.
    set: Map,
    /// One for each number of the tool.
    moved: Vec<Moved>,
    /// The number the hand moves. As many as there are: none.
    at: usize,
    /// The pointer when it began to count, and the last one with the view it was in.
    start: [f64; 2],
    last: Pointer,
    seen: Camera,
    asked: Option<Map>,
    over: bool,
}

fn along(at: V3, way: V3, far: f64) -> V3 {
    std::array::from_fn(|i| at[i] + way[i] * far)
}

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn column(axes: &Turn, i: usize) -> V3 {
    std::array::from_fn(|r| axes[r][i])
}

fn range(setting: &Setting) -> Option<&Range> {
    match &setting.kind {
        Kind::Number(range) | Kind::Numbers(range) => Some(range),
        _ => None,
    }
}

impl Drag {
    /// Begins and changes nothing yet. `kept` is what the last use remembered, `number` a new one for each drag.
    pub fn new(tool: Arc<Tool>, hold: Hold, kept: &Map, number: u64, camera: &Camera, from: Pointer) -> Drag {
        let set = kept.iter().filter(|(name, _)| tool.keeps.contains(&&***name));
        let begins = |n: &Number| {
            let given = hold.given.get(n.input);
            let of = |i: usize| match given {
                Some(Value::List(all)) => all.get(i).and_then(Value::number),
                given => given.and_then(Value::number),
            };
            Moved {
                before: [0, 1, 2].map(|i| of(i).unwrap_or(n.from)),
                typed: [None; 3],
                lock: Lock::Free,
                local: hold.local,
                about: None,
            }
        };
        let mut drag = Drag {
            set: set.map(|(name, value)| (name.clone(), value.clone())).collect(),
            moved: tool.numbers.iter().map(begins).collect(),
            at: 0,
            start: from.at,
            last: from,
            seen: *camera,
            asked: None,
            over: false,
            tool,
            hold,
            number,
        };
        drag.at = drag.next_by_hand(0);
        drag
    }

    pub fn tool(&self) -> &Tool {
        &self.tool
    }

    /// What it is counted under, for all that one drag does.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// Whether a click ends it: the hand has no number after this one.
    pub fn is_last(&self) -> bool {
        self.next_by_hand((self.at + 1).min(self.moved.len())) >= self.moved.len()
    }

    /// What it does before the hand moves: only what it makes.
    pub fn first(&mut self) -> Option<Ask> {
        self.tool.leaves.then(|| self.ask()).flatten()
    }

    /// The first number from here on that the pointer moves.
    fn next_by_hand(&self, from: usize) -> usize {
        let moves = |i: &usize| self.tool.numbers[*i].follows != Follows::Wheel;
        (from..self.moved.len()).find(moves).unwrap_or(self.moved.len())
    }

    pub fn take(&mut self, input: Input, camera: &Camera) -> Told {
        if self.over {
            return Told::default();
        }
        // seen from elsewhere: it goes on from how far it had come
        if self.seen != *camera {
            self.go_on();
            self.seen = *camera;
            if let Input::Pointer(to) = &input {
                self.last.at = to.at;
            }
            self.start = self.last.at;
        }
        match input {
            Input::Pointer(to) => {
                let was = self.last;
                if (was.at, was.steps, was.fine) == (to.at, to.steps, to.fine) {
                    return Told::default();
                }
                let turns = |d: &Drag| matches!(d.follows(), Some(Follows::Around | Follows::Turn));
                let turned = |d: &Drag| turns(d) && d.come(to.at)[0].abs() > 90.0;
                // finer from here on; and for turning never more than half a turn from where it is counted
                if to.fine != self.last.fine || turned(self) {
                    self.go_on();
                }
                self.last = to;
            }
            Input::Here(at) => {
                self.go_on();
                (self.last, self.start) = (at, at.at);
                return Told::default();
            }
            Input::Next => {
                if self.is_last() {
                    return self.take(Input::Keep, camera);
                }
                let next = self.next_by_hand(self.at + 1);
                self.go_on();
                self.at = next;
            }
            Input::Wheel(by) => {
                let wheel = self.tool.numbers.iter().position(|n| n.follows == Follows::Wheel);
                let Some(i) = wheel else { return Told::default() };
                let step = self.setting(i).and_then(range).map_or(1.0, |r| r.step);
                self.moved[i].typed = [None; 3];
                self.moved[i].before[0] = self.within(i, self.moved[i].before[0] + by * step);
            }
            Input::Lock(lock) => {
                if !self.press(lock) {
                    return refused("There is no axis to lock here");
                }
            }
            Input::Typed(slot, value) => {
                let Some((i, k)) = self.slots().get(slot).copied() else {
                    return refused("There is no such number");
                };
                if let Some(x) = value
                    && let Some(why) = self.setting(i).and_then(|s| refuses(s, x))
                {
                    return refused(why);
                }
                self.go_on();
                let was = self.is_local(i);
                self.moved[i].typed[k] = value;
                if self.tool.numbers[i].follows == Follows::Turn && self.is_local(i) != was {
                    // it goes by other axes now, and another one of those points toward the person
                    self.moved[i].about = None;
                    let about = self.turns_about(i);
                    self.moved[i].about = Some(about);
                    self.moved[i].typed = std::array::from_fn(|k| value.filter(|_| k == about));
                }
            }
            Input::Set(name, value) => {
                let Some(setting) = self.tool.command.inputs.iter().find(|s| s.id == name) else {
                    return refused(format!("{} has no setting {name}", self.tool.command.name));
                };
                if let Some(why) = setting.refuses(&value) {
                    return refused(why);
                }
                match self.tool.numbers.iter().position(|n| *n.input == *name) {
                    Some(i) => {
                        let all = value.list().unwrap_or(std::slice::from_ref(&value));
                        let many = self.tool.numbers[i].follows.many();
                        if all.len() != many {
                            let numbers = ["one number", "two numbers", "three numbers"][many - 1];
                            return refused(format!("{} takes {numbers} from the hand", setting.name));
                        }
                        for (typed, value) in self.moved[i].typed.iter_mut().zip(all) {
                            *typed = value.number();
                        }
                    }
                    None => self.set.set(&name, value),
                }
            }
            Input::Nudge(way, fine) => self.nudge(way, fine),
            Input::Back => {
                let before = (0..self.at)
                    .rev()
                    .find(|i| self.tool.numbers[*i].follows != Follows::Wheel);
                let Some(before) = before else {
                    return self.take(Input::GiveUp, camera);
                };
                if self.at < self.moved.len() {
                    let from = Drag::new(
                        self.tool.clone(),
                        self.hold.clone(),
                        &Map::default(),
                        0,
                        camera,
                        self.last,
                    );
                    self.moved[self.at] = from.moved[self.at].clone();
                }
                (self.at, self.start) = (before, self.last.at);
            }
            Input::Keep => {
                self.over = true;
                let keeps = self.tool.keeps.iter();
                let kept = keeps.filter_map(|name| Some(((*name).into(), self.set.get(name)?.clone())));
                return Told {
                    end: Some(End::Kept(kept.collect())),
                    ask: self.ask(),
                    refused: None,
                };
            }
            Input::GiveUp => {
                self.over = true;
                if !self.tool.leaves {
                    return Told {
                        end: Some(End::GivenUp(self.number)),
                        ..Told::default()
                    };
                }
                for (moved, number) in self.moved.iter_mut().zip(&self.tool.numbers) {
                    (moved.before, moved.typed) = ([number.from; 3], [None; 3]);
                }
                self.start = self.last.at;
                return Told {
                    ask: self.ask(),
                    end: Some(End::Left),
                    refused: None,
                };
            }
        }
        Told {
            ask: self.ask(),
            ..Told::default()
        }
    }

    /// What this key turns on now: the setting's next choice, or on and off.
    pub fn key(&self, key: &str) -> Option<Input> {
        let (_, input) = self.tool.keys.iter().find(|(k, _)| *k == key)?;
        let setting = self.tool.command.inputs.iter().find(|s| *s.id == **input)?;
        let now = self.value(setting);
        let next = match &setting.kind {
            Kind::Switch => Value::Bool(now != Value::Bool(true)),
            Kind::Choice(all) => {
                let at = all.iter().position(|c| Some(&**c) == now.text()).map_or(0, |i| i + 1);
                Value::Text(all.get(at % all.len().max(1))?.clone())
            }
            _ => return None,
        };
        Some(Input::Set(setting.id.clone(), next))
    }

    fn follows(&self) -> Option<Follows> {
        self.tool.numbers.get(self.at).map(|n| n.follows)
    }

    fn setting(&self, number: usize) -> Option<&'static Setting> {
        let input = self.tool.numbers[number].input;
        self.tool.command.inputs.iter().find(|s| *s.id == *input)
    }

    fn within(&self, number: usize, x: f64) -> f64 {
        self.setting(number)
            .and_then(range)
            .map_or(x, |r| x.max(r.min).min(r.max))
    }

    /// A lock by its key. False when there is nothing to lock.
    fn press(&mut self, lock: Lock) -> bool {
        let (follows, first) = (self.follows(), self.hold.local);
        let Some(moved) = self.moved.get_mut(self.at) else {
            return false;
        };
        match (follows, lock) {
            (Some(Follows::Across), Lock::Axis(0 | 1) | Lock::Free) => {
                moved.lock = if moved.lock == lock { Lock::Free } else { lock };
            }
            (Some(Follows::Place | Follows::Turn | Follows::Times), _) => {
                // to turn in a plane is to turn about the axis across it; sizes are always along an object's own axes
                let lock = match lock {
                    Lock::Plane(i) if follows == Some(Follows::Turn) => Lock::Axis(i),
                    lock => lock,
                };
                (moved.lock, moved.local) = match () {
                    () if moved.lock != lock => (lock, first),
                    () if moved.local == first && follows != Some(Follows::Times) => (lock, !first),
                    () => (Lock::Free, first),
                };
                // other axes than those it was typed for
                moved.typed = [None; 3];
            }
            _ => return false,
        }
        true
    }

    /// Whether it goes along the held axes: free of locks all go the same way, under the hand.
    fn is_local(&self, number: usize) -> bool {
        let moved = &self.moved[number];
        let free = moved.lock == Lock::Free && moved.typed.iter().all(Option::is_none);
        match self.tool.numbers[number].follows {
            Follows::Place | Follows::Turn => moved.local && !free,
            _ => false,
        }
    }

    /// The axis a part of a number goes along.
    fn axis(&self, number: usize, i: usize) -> V3 {
        match self.tool.numbers[number].follows {
            Follows::Place | Follows::Turn if !self.is_local(number) => column(&STILL, i),
            _ => self.hold.axis(i),
        }
    }

    /// Where the hand holds it now.
    fn held_at(&self) -> V3 {
        match self.follows() {
            Some(Follows::Place) => along(self.hold.middle, self.moved[self.at].before, 1.0),
            _ => self.hold.middle,
        }
    }

    /// Without a lock, the axis that points most toward the person: angles stay plain to read.
    fn turns_about(&self, number: usize) -> usize {
        let [_, _, back] = self.seen.axes();
        let much = |i: &usize| dot(self.axis(number, *i), back).abs();
        let most = || (0..3).max_by(|a, b| much(a).total_cmp(&much(b))).unwrap_or(2);
        match self.moved[number].lock {
            Lock::Axis(i) | Lock::Plane(i) => i,
            Lock::Free => self.moved[number].about.unwrap_or_else(most),
        }
    }

    /// Counts anew from here, from how far it has come.
    fn go_on(&mut self) {
        if self.at < self.moved.len() {
            self.moved[self.at].before = self.come_in_all();
            if self.follows() == Some(Follows::Turn) {
                self.moved[self.at].about = Some(self.turns_about(self.at));
            }
        }
        self.start = self.last.at;
    }

    /// How far the hand has moved its number since it began to count, before steps. For a size: how many times it.
    fn come(&self, to: [f64; 2]) -> V3 {
        let (camera, at) = (&self.seen, self.hold.middle);
        let line = |axis: V3| {
            // from where the number has brought it: there the hand holds it
            let from = along(at, axis, self.moved[self.at].before[0]);
            [camera.moved_along(from, axis, self.start, to), 0.0, 0.0]
        };
        let [x, y, _] = camera.place(at);
        let turned = |about: V3| {
            let angle = |p: [f64; 2]| (p[1] - y).atan2(p[0] - x).to_degrees();
            let turned = (angle(to) - angle(self.start) + 540.0).rem_euclid(360.0) - 180.0;
            let [_, _, back] = camera.axes();
            [turned * dot(about, back).signum(), 0.0, 0.0]
        };
        match self.follows() {
            Some(Follows::Out) => line(self.hold.axis(2)),
            Some(Follows::Along(i)) => line(self.hold.axis(i.min(2))),
            Some(Follows::Across) => {
                let Moved { before, lock, .. } = self.moved[self.at];
                let from = along(along(at, self.hold.axis(0), before[0]), self.hold.axis(1), before[1]);
                let by = camera.moved_across(from, self.hold.axis(2), self.start, to);
                let goes = |i: usize| i < 2 && (lock == Lock::Free || lock == Lock::Axis(i));
                std::array::from_fn(|i| if goes(i) { dot(by, self.hold.axis(i)) } else { 0.0 })
            }
            Some(Follows::Place) => {
                let from = self.held_at();
                match self.moved[self.at].lock {
                    Lock::Free => camera.moved(from, self.start, to),
                    Lock::Axis(i) => {
                        let axis = self.axis(self.at, i);
                        axis.map(|a| a * camera.moved_along(from, axis, self.start, to))
                    }
                    Lock::Plane(i) => camera.moved_across(from, self.axis(self.at, i), self.start, to),
                }
            }
            Some(Follows::Around) => turned(self.hold.axis(2)),
            Some(Follows::Turn) => turned(self.axis(self.at, self.turns_about(self.at))),
            Some(Follows::Times) => {
                // how much farther from the middle than at first; across the middle it mirrors
                let (was, now) = ([self.start[0] - x, self.start[1] - y], [to[0] - x, to[1] - y]);
                let mirrors = was[0] * now[0] + was[1] * now[1] < 0.0;
                let times = now[0].hypot(now[1]) / was[0].hypot(was[1]).max(1e-3);
                [if mirrors { -times } else { times }; 3]
            }
            Some(Follows::Away) => {
                let far = |p: [f64; 2]| (p[0] - x).hypot(p[1] - y);
                [(far(to) - far(self.start)) * camera.half_at(at), 0.0, 0.0]
            }
            Some(Follows::Wheel) | None => [0.0; 3],
        }
    }

    fn come_in_all(&self) -> V3 {
        let come = self.come(self.last.at);
        let part = if self.last.fine { 0.1 } else { 1.0 };
        let before = self.moved[self.at].before;
        [0, 1, 2].map(|k| match self.follows() {
            Some(Follows::Times) => before[k] * (1.0 + (come[k] - 1.0) * part),
            Some(Follows::Place) => before[k] + come[k] * part,
            // what lies past the end of what is allowed isn't kept, so turning back is felt at once
            _ => self.within(self.at, before[k] + come[k] * part),
        })
    }

    /// From one round step to the next. Lengths go by how much is seen, as the grid does.
    fn step(&self, fine: bool) -> f64 {
        match (self.follows(), fine) {
            (Some(Follows::Around | Follows::Turn), false) => 5.0,
            (Some(Follows::Around | Follows::Turn), true) => 1.0,
            (follows, fine) => {
                let step = match follows {
                    Some(Follows::Times) => 0.1,
                    _ => self.seen.round_step(self.held_at()),
                };
                step * if fine { 0.1 } else { 1.0 }
            }
        }
    }

    fn nudge(&mut self, [side, up]: [f64; 2], fine: bool) {
        let Some(follows) = self.follows() else { return };
        self.go_on();
        let step = self.step(fine);
        let mut by = [(side + up) * step, 0.0, 0.0];
        if matches!(follows, Follows::Place | Follows::Across) {
            // the axis that lies most that way
            let [right, high, _] = self.seen.axes();
            let to = if side != 0.0 { right } else { high };
            let much = |i: &usize| dot(self.axis(self.at, *i), to);
            let free = match self.moved[self.at].lock {
                Lock::Axis(i) if follows == Follows::Across => vec![i],
                _ => self.parts_of(self.at),
            };
            let best = free.into_iter().max_by(|a, b| much(a).abs().total_cmp(&much(b).abs()));
            let best = best.expect("at least one is free");
            let far = by[0] * if much(&best) < 0.0 { -1.0 } else { 1.0 };
            by = match follows {
                Follows::Place => self.axis(self.at, best).map(|a| a * far),
                _ => std::array::from_fn(|k| if k == best { far } else { 0.0 }),
            };
        }
        let before = along(self.moved[self.at].before, by, 1.0);
        self.moved[self.at].before = match follows {
            Follows::Place | Follows::Times => before,
            _ => before.map(|x| self.within(self.at, x)),
        };
    }

    /// Which parts of a number a person can type.
    fn parts_of(&self, number: usize) -> Vec<usize> {
        let follows = self.tool.numbers[number].follows;
        match (follows, self.moved[number].lock) {
            (Follows::Turn, _) => vec![self.turns_about(number)],
            (Follows::Place | Follows::Times, Lock::Axis(i)) => vec![i],
            (Follows::Place | Follows::Times, Lock::Plane(not)) => (0..3).filter(|i| *i != not).collect(),
            _ => (0..follows.many()).collect(),
        }
    }

    /// The numbers a person can type, by the number of the tool and which part of it: the one that moves now first.
    pub fn slots(&self) -> Vec<(usize, usize)> {
        let all = 0..self.moved.len();
        let order = all
            .clone()
            .filter(|i| *i == self.at)
            .chain(all.filter(|i| *i != self.at));
        order
            .flat_map(|i| self.parts_of(i).into_iter().map(move |k| (i, k)))
            .collect()
    }

    /// The lock of the number that moves now, and whether that is along the held axes in place of the world's.
    pub fn lock(&self) -> (Lock, bool) {
        let moved = self.moved.get(self.at);
        moved.map_or((Lock::Free, false), |m| (m.lock, self.is_local(self.at)))
    }

    /// A number as it is now: typed, or by the hand in round steps.
    pub fn numbers(&self, number: usize) -> Vec<f64> {
        let (moved, tool) = (&self.moved[number], self.tool.numbers[number]);
        let follows = tool.follows;
        let by_hand = number == self.at;
        let come = if by_hand { self.come_in_all() } else { moved.before };
        let step = match follows {
            _ if by_hand && self.last.steps => self.step(self.last.fine),
            Follows::Around | Follows::Turn | Follows::Times => 1e-4,
            Follows::Place => self.seen.least_step(self.held_at()),
            _ => self.seen.least_step(self.hold.middle),
        };
        if matches!(follows, Follows::Place | Follows::Turn | Follows::Times) {
            let parts = self.parts_of(number);
            let typed = moved.typed.iter().any(Option::is_some);
            // one size is for all sides
            let only = moved.typed.iter().flatten().count() == 1 && follows == Follows::Times;
            let all = parts.first().filter(|_| only).and_then(|k| moved.typed[*k]);
            let one = |i: usize| match () {
                () if !parts.contains(&i) => tool.from,
                () if typed => moved.typed[i].or(all).unwrap_or(tool.from),
                () if follows == Follows::Place => round_to(dot(come, self.axis(number, i)), step) + 0.0,
                () => round_to(come[0], step) + 0.0,
            };
            return (0..3).map(one).collect();
        }
        let one = |k: usize| {
            let x = match follows {
                Follows::Wheel => come[k],
                _ => round_to(come[k], step),
            };
            moved.typed[k].unwrap_or_else(|| self.within(number, x) + 0.0) // no minus zero
        };
        (0..follows.many()).map(one).collect()
    }

    fn value(&self, setting: &Setting) -> Value {
        if let Some(i) = self.tool.numbers.iter().position(|n| *n.input == *setting.id) {
            let whole = range(setting).is_some_and(|r| r.whole);
            let one = |x: f64| {
                if whole {
                    Value::Int(x.round() as i64)
                } else {
                    Value::Real(x)
                }
            };
            let by: Vec<Value> = self.numbers(i).into_iter().map(one).collect();
            return match &setting.kind {
                Kind::Numbers(_) => {
                    // the rest of them as the setting has them
                    let usual = setting
                        .default
                        .list()
                        .unwrap_or_default()
                        .iter()
                        .skip(by.len())
                        .cloned();
                    Value::List(by.iter().cloned().chain(usual).collect())
                }
                _ => by[0].clone(),
            };
        }
        if *setting.id == *ORIENTATION && (0..self.moved.len()).any(|i| self.is_local(i)) {
            return "LOCAL".into();
        }
        let given = self.set.get(&setting.id).or_else(|| self.hold.given.get(&setting.id));
        given.unwrap_or(&setting.default).clone()
    }

    fn ask(&mut self) -> Option<Ask> {
        let mut args = Map::default();
        for setting in &self.tool.command.inputs {
            let value = self.value(setting);
            if value != setting.default || self.hold.given.get(&setting.id).is_some() {
                args.set(&setting.id, value);
            }
        }
        if self.asked.as_ref() == Some(&args) {
            return None;
        }
        self.asked = Some(args.clone());
        Some(Ask {
            id: self.tool.command.id.into(),
            args: Args(args),
            drag: Some(self.number),
        })
    }

    pub fn strip(&self) -> Strip {
        let command = self.tool.command;
        let shown = command
            .inputs
            .iter()
            .filter(|s| self.hold.given.get(&s.id).is_none() || self.number_of(s).is_some());
        let control = |s: &Setting| {
            let number = self.number_of(s);
            Control {
                setting: s.clone(),
                value: self.value(s),
                key: self
                    .tool
                    .keys
                    .iter()
                    .find(|(_, input)| **input == *s.id)
                    .map(|(key, _)| *key),
                moves: number == Some(self.at),
                typed: number.is_some_and(|i| self.moved[i].typed.iter().any(Option::is_some)),
            }
        };
        Strip {
            of: Of::Drag,
            title: command.name.into(),
            controls: shown.filter(|s| !orrastra_core::names_things(s)).map(control).collect(),
        }
    }

    fn number_of(&self, setting: &Setting) -> Option<usize> {
        self.tool.numbers.iter().position(|n| *n.input == *setting.id)
    }

    /// What helps to see what the hand does.
    pub fn guides(&self) -> Vec<Guide> {
        let Some(number) = self.tool.numbers.get(self.at) else {
            return vec![];
        };
        let (by, middle) = (self.numbers(self.at), self.hold.middle);
        match number.follows {
            Follows::Out => vec![Guide::Line([middle, along(middle, self.hold.axis(2), by[0])])],
            Follows::Along(i) => vec![Guide::Line([middle, along(middle, self.hold.axis(i.min(2)), by[0])])],
            Follows::Across => {
                let [a, b] = [0, 1].map(|k| along(middle, self.hold.axis(k), by[k]));
                let end = along(a, self.hold.axis(1), by[1]);
                [[a, end], [b, end], [middle, b], [middle, a]].map(Guide::Line).into()
            }
            Follows::Place | Follows::Turn | Follows::Times => {
                let lines: Vec<usize> = match self.moved[self.at].lock {
                    Lock::Free => vec![],
                    Lock::Axis(i) => vec![i],
                    Lock::Plane(not) => (0..3).filter(|i| *i != not).collect(),
                };
                let guide = |axis: usize| Guide::Axis {
                    at: middle,
                    way: self.axis(self.at, axis),
                    axis,
                };
                lines.into_iter().map(guide).collect()
            }
            _ => vec![],
        }
    }
}

fn refused(why: impl Into<String>) -> Told {
    Told {
        refused: Some(why.into()),
        ..Told::default()
    }
}

/// Of one number of a setting that may have several.
fn refuses(setting: &Setting, x: f64) -> Option<String> {
    let value = match &setting.kind {
        Kind::Numbers(_) => Value::List(vec![x.into(); setting.default.list().map_or(1, <[Value]>::len)].into()),
        _ if x.fract() == 0.0 => Value::Int(x as i64),
        _ => x.into(),
    };
    setting.refuses(&value)
}
