// SPDX-License-Identifier: GPL-3.0-or-later
//! One use of a tool, from first to last: a plain value that takes what the hand and the keys do and answers with a command,
//! each time the whole of it anew, so all of it is one undo step.

use std::sync::Arc;

use orrastra_core::{Args, Ask, Camera, Pointer, round_to};
use orrastra_scene::{Kind, Map, Name, Range, Setting, Turn, V3, Value};

use crate::strip::{Control, Of, Strip};
use crate::{Follows, Number, Tool};

/// What a tool has taken hold of.
#[derive(Clone, Debug)]
pub struct Hold {
    /// Settings that are given already: what it works on, and where.
    pub given: Map,
    /// The place it goes about, in the world.
    pub middle: V3,
    /// By columns, each of length 1: two in the plane of the face, and the way out of it.
    pub axes: Turn,
}

impl Hold {
    fn axis(&self, i: usize) -> V3 {
        std::array::from_fn(|r| self.axes[r][i])
    }
}

/// What the hand or a key did.
#[derive(Clone, Debug)]
pub enum Input {
    Pointer(Pointer),
    /// A click, or the button of the first drag let go of: this number is done, on to the next.
    Next,
    /// The wheel, in notches.
    Wheel(f64),
    /// The key of an axis: only along this one of the two in the plane, pressed again both.
    Axis(usize),
    /// A number typed for a place in [`Drag::slots`]. None: the hand has it again.
    Typed(usize, Option<f64>),
    /// Another setting.
    Set(Name, Value),
    /// The arrow keys: one step this way in the view.
    Nudge([f64; 2]),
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
}

/// What is drawn over the view, in the world.
#[derive(Clone, Debug, PartialEq)]
pub enum Guide {
    Line([V3; 2]),
    /// The number the hand moves, beside this place.
    Number {
        at: V3,
        input: &'static str,
        by: Vec<f64>,
    },
}

#[derive(Clone, Debug)]
struct Moved {
    /// How far it had come when it began to count anew.
    before: [f64; 2],
    typed: [Option<f64>; 2],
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
    /// Only along this one of the two axes in the plane.
    lock: Option<usize>,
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
                before: [0, 1].map(|i| of(i).unwrap_or(n.from)),
                typed: [None; 2],
            }
        };
        let mut drag = Drag {
            set: set.map(|(name, value)| (name.clone(), value.clone())).collect(),
            moved: tool.numbers.iter().map(begins).collect(),
            at: 0,
            lock: None,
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
                let turned = |d: &Drag| d.follows() == Some(Follows::Around) && d.come(to.at)[0].abs() > 90.0;
                // finer from here on; and for turning never more than half a turn from where it is counted
                if to.fine != self.last.fine || turned(self) {
                    self.go_on();
                }
                self.last = to;
            }
            Input::Next => {
                let next = self.next_by_hand((self.at + 1).min(self.moved.len()));
                if next >= self.moved.len() {
                    return self.take(Input::Keep, camera);
                }
                self.go_on();
                (self.at, self.lock) = (next, None);
            }
            Input::Wheel(by) => {
                let wheel = self.tool.numbers.iter().position(|n| n.follows == Follows::Wheel);
                let Some(i) = wheel else { return Told::default() };
                let step = self.setting(i).and_then(range).map_or(1.0, |r| r.step);
                self.moved[i].typed = [None; 2];
                self.moved[i].before[0] = self.within(i, self.moved[i].before[0] + by * step);
            }
            Input::Axis(axis) => {
                if self.follows() != Some(Follows::Across) || axis > 1 {
                    return refused("There is no axis to lock here");
                }
                self.lock = (self.lock != Some(axis)).then_some(axis);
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
                self.moved[i].typed[k] = value;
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
                            let numbers = if many == 1 { "one number" } else { "two numbers" };
                            return refused(format!("{} takes {numbers} from the hand", setting.name));
                        }
                        for (typed, value) in self.moved[i].typed.iter_mut().zip(all) {
                            *typed = value.number();
                        }
                    }
                    None => self.set.set(&name, value),
                }
            }
            Input::Nudge([side, up]) => self.nudge(side + up),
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
                (self.at, self.lock, self.start) = (before, None, self.last.at);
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
                return Told {
                    end: Some(End::GivenUp(self.number)),
                    ..Told::default()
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

    /// Counts anew from here, from how far it has come.
    fn go_on(&mut self) {
        if self.at < self.moved.len() {
            self.moved[self.at].before = self.come_in_all();
        }
        self.start = self.last.at;
    }

    /// How far the hand has moved its number since it began to count, before steps.
    fn come(&self, to: [f64; 2]) -> [f64; 2] {
        let (camera, at) = (&self.seen, self.hold.middle);
        let line = |axis: V3| {
            // from where the number has brought it: there the hand holds it
            let from = along(at, axis, self.moved[self.at].before[0]);
            [camera.moved_along(from, axis, self.start, to), 0.0]
        };
        let [x, y, _] = camera.place(at);
        match self.follows() {
            Some(Follows::Out) => line(self.hold.axis(2)),
            Some(Follows::Along(i)) => line(self.hold.axis(i.min(2))),
            Some(Follows::Across) => {
                let before = self.moved[self.at].before;
                let from = along(along(at, self.hold.axis(0), before[0]), self.hold.axis(1), before[1]);
                let by = camera.moved_across(from, self.hold.axis(2), self.start, to);
                [0, 1].map(|i| {
                    let axis = self.hold.axis(i);
                    if self.lock.is_none_or(|l| l == i) {
                        (0..3).map(|k| by[k] * axis[k]).sum()
                    } else {
                        0.0
                    }
                })
            }
            Some(Follows::Around) => {
                let angle = |p: [f64; 2]| (p[1] - y).atan2(p[0] - x).to_degrees();
                let turned = (angle(to) - angle(self.start) + 540.0).rem_euclid(360.0) - 180.0;
                let [_, _, back] = camera.axes();
                let out = self.hold.axis(2);
                [turned * (0..3).map(|k| out[k] * back[k]).sum::<f64>().signum(), 0.0]
            }
            Some(Follows::Away) => {
                let far = |p: [f64; 2]| (p[0] - x).hypot(p[1] - y);
                [(far(to) - far(self.start)) * camera.half_at(at), 0.0]
            }
            Some(Follows::Wheel) | None => [0.0; 2],
        }
    }

    fn come_in_all(&self) -> [f64; 2] {
        let come = self.come(self.last.at);
        let part = if self.last.fine { 0.1 } else { 1.0 };
        let before = self.moved[self.at].before;
        // what lies past the end of what is allowed isn't kept, so turning back is felt at once
        [0, 1].map(|k| self.within(self.at, before[k] + come[k] * part))
    }

    fn step(&self, fine: bool) -> f64 {
        match self.follows() {
            Some(Follows::Around) => {
                if fine {
                    1.0
                } else {
                    5.0
                }
            }
            _ => self.seen.round_step(self.hold.middle) * if fine { 0.1 } else { 1.0 },
        }
    }

    fn nudge(&mut self, by: f64) {
        if self.at < self.moved.len() {
            self.go_on();
            let step = self.step(self.last.fine);
            let k = self.lock.unwrap_or(0);
            let before = self.moved[self.at].before[k];
            self.moved[self.at].before[k] = self.within(self.at, before + by * step);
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
            .flat_map(|i| (0..self.tool.numbers[i].follows.many()).map(move |k| (i, k)))
            .collect()
    }

    /// A number as it is now: typed, or by the hand in round steps.
    pub fn numbers(&self, number: usize) -> Vec<f64> {
        let (moved, follows) = (&self.moved[number], self.tool.numbers[number].follows);
        let by_hand = number == self.at;
        let come = if by_hand { self.come_in_all() } else { moved.before };
        let step = match () {
            () if by_hand && self.last.steps => self.step(self.last.fine),
            () if follows == Follows::Around => 1e-4,
            () => self.seen.least_step(self.hold.middle),
        };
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
        let given = self.set.get(&setting.id).or_else(|| self.hold.given.get(&setting.id));
        given.unwrap_or(&setting.default).clone()
    }

    fn ask(&mut self) -> Option<Ask> {
        let mut args = self.hold.given.clone();
        for setting in &self.tool.command.inputs {
            let value = self.value(setting);
            if value != setting.default || args.get(&setting.id).is_some() {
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
        let mut all = vec![];
        let end = match number.follows {
            Follows::Out => along(middle, self.hold.axis(2), by[0]),
            Follows::Along(i) => along(middle, self.hold.axis(i.min(2)), by[0]),
            Follows::Across => {
                let [a, b] = [0, 1].map(|k| along(middle, self.hold.axis(k), by[k]));
                let end = along(a, self.hold.axis(1), by[1]);
                all.extend([Guide::Line([a, end]), Guide::Line([b, end])]);
                all.extend([Guide::Line([middle, b]), Guide::Line([middle, a])]);
                end
            }
            _ => middle,
        };
        if matches!(number.follows, Follows::Out | Follows::Along(_)) {
            all.push(Guide::Line([middle, end]));
        }
        all.push(Guide::Number {
            at: end,
            input: number.input,
            by,
        });
        all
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
