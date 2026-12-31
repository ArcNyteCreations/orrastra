// SPDX-License-Identifier: GPL-3.0-or-later
//! Expressions where they stand: on the settings of nodes and objects, reading one another.
//!
//! All that one reads, straight or through others, is gathered first. Those that go round in a circle count as having none, whichever
//! of them is asked for. The rest is worked out from the far end on, each once for a frame, without calling itself.

use std::collections::HashMap;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_scene::{Map, Name, Node, Object, PARTS, Scene, User, Value, constraint_of, kind, setting_of, value_at};

use crate::channels::fitted;
use crate::{Expression, Time};

/// Something that has settings.
#[derive(Clone, Copy)]
pub enum Thing<'a> {
    Node(&'a Node),
    Object(&'a Object),
}

impl<'a> Thing<'a> {
    pub fn all(self) -> &'a Map {
        match self {
            Thing::Node(node) => node.all(),
            Thing::Object(object) => object.all(),
        }
    }

    fn typed(self, setting: &str) -> Option<Value> {
        match self {
            Thing::Node(node) => {
                let default = || Some(&kind(&node.kind)?.setting(setting)?.default);
                node.setting(setting).or_else(default).cloned()
            }
            Thing::Object(object) => match constraint_of(setting) {
                Some((id, own)) => object.constraints().find(|c| c.id() == id)?.setting(own).cloned(),
                None => object.setting(setting).cloned(),
            },
        }
    }

    /// What it is when no expression says otherwise. Fails when that is no number.
    pub fn number_without(self, scene: &Scene, channel: &str) -> Result<f64> {
        self.number(scene, channel, 0.0, &mut |_, _| None)
    }

    /// One number of it at a frame, with its keys, and with what `says` makes of it.
    fn number(
        self,
        scene: &Scene,
        channel: &str,
        frame: f64,
        says: &mut dyn FnMut(f64, f64) -> Option<f64>,
    ) -> Result<f64> {
        let setting = setting_of(channel);
        let typed = self
            .typed(setting)
            .ok_or_else(|| anyhow!("there is no setting {setting}"))?;
        let action = self.all().text("action").and_then(|a| scene.actions().get(a));
        let now = value_at(
            action.map(|a| &**a),
            setting,
            &typed,
            frame,
            &mut |path, frame, value| (*path == *channel).then(|| says(frame, value)).flatten(),
        );
        let now = match self {
            Thing::Node(node) => match kind(&node.kind).and_then(|k| k.setting(setting)) {
                Some(setting) => fitted(setting, now, &typed),
                None => now,
            },
            Thing::Object(_) => now,
        };
        let part = channel.strip_prefix(setting).and_then(|p| p.strip_prefix('.'));
        let one = match (&now, part) {
            (Value::List(all), Some(part)) => {
                let i = PARTS.iter().position(|p| *p == part);
                i.and_then(|i| all.get(i))
                    .ok_or_else(|| anyhow!("{setting} has no {part}"))?
            }
            (Value::List(_), None) => bail!("{setting} is several numbers: say which one, as {setting}.x"),
            (_, Some(_)) => bail!("{setting} is one number"),
            (one, None) => one,
        };
        match one {
            Value::Bool(yes) => Ok(f64::from(u8::from(*yes))),
            one => one.number().ok_or_else(|| anyhow!("{setting} is no number")),
        }
    }
}

/// What an expression names, such as `box.size.x`: a node or an object by its id, and the channel of one of its numbers.
pub fn looked_at<'a, 's>(scene: &'s Scene, name: &'a str) -> Result<(User, Thing<'s>, &'a str)> {
    // an old id can have dots in it, so the longest that is there counts
    let cuts = name.rmatch_indices('.').map(|(i, _)| (&name[..i], &name[i + 1..]));
    for (id, channel) in cuts.clone() {
        if let Some((id, node)) = scene.nodes().full(id) {
            return Ok((User::Node(id.clone()), Thing::Node(node), channel));
        }
    }
    for (id, channel) in cuts {
        if let Some((id, object)) = scene.objects().full(id) {
            return Ok((User::Object(id.clone()), Thing::Object(object), channel));
        }
    }
    ensure!(
        name.contains('.'),
        "{name:?} names no setting: write it like \"box.size.x\""
    );
    bail!("nothing here is called {name:?}")
}

/// What the expression of a channel makes of the value it has without, or why it can't. None when it has none.
///
/// `all` is what the file says about the thing it is on. `reads` gets everything it looked at, and what it looked for in vain.
pub(crate) fn said(
    scene: &Scene,
    all: &Map,
    channel: &str,
    time: Time,
    value: f64,
    reads: &mut Vec<User>,
) -> Option<Result<f64>> {
    let text = all.map("expr")?.text(channel)?;
    let sums = Sums::gather(scene, all, channel, text, time, reads);
    Some(sums.and_then(|mut sums| sums.first(value)))
}

/// What a channel would be with this expression, or why that gives nothing, so that it would be as it is without.
pub fn try_at(scene: &Scene, thing: Thing, channel: &str, text: &str, time: Time) -> Result<f64> {
    let mut wrong = None;
    let made = thing.number(scene, channel, time.frame, &mut |frame, value| {
        let time = Time { frame, ..time };
        let sums = Sums::gather(scene, thing.all(), channel, text, time, &mut vec![]);
        sums.and_then(|mut sums| sums.first(value))
            .map_err(|why| wrong = Some(why))
            .ok()
    });
    wrong.map_or(made, Err)
}

/// An expression and all it reads.
struct Sums<'a> {
    scene: &'a Scene,
    time: Time,
    /// The first is the one that is asked for.
    all: Vec<Sum<'a>>,
    known: HashMap<(usize, u64), Result<f64, String>>,
}

/// A channel, with its expression if it has one.
struct Sum<'a> {
    /// None for the one that is asked for.
    thing: Option<Thing<'a>>,
    channel: String,
    says: Option<Expression>,
    /// By name: which of all of them it looks at.
    looks: HashMap<String, Result<usize, String>>,
    in_circle: bool,
}

impl<'a> Sums<'a> {
    fn gather(
        scene: &'a Scene,
        all: &Map,
        channel: &str,
        text: &str,
        time: Time,
        reads: &mut Vec<User>,
    ) -> Result<Sums<'a>> {
        let sum = |thing, channel: &str, says| Sum {
            thing,
            channel: channel.into(),
            says,
            looks: HashMap::new(),
            in_circle: false,
        };
        let mut sums = vec![sum(None, channel, Some(Expression::read(text)?))];
        let mut places: HashMap<(User, String), usize> = HashMap::new();
        let mut done = 0;
        while done < sums.len() {
            let names: Vec<String> = sums[done]
                .says
                .iter()
                .flat_map(Expression::looks_at)
                .map(str::to_owned)
                .collect();
            for name in names {
                let found = match looked_at(scene, &name) {
                    // the one that is asked for: two that say the same are as good as one here
                    Ok((_, thing, other)) if other == channel && thing.all() == all => Ok(0),
                    Ok((user, thing, channel)) => {
                        let next = sums.len();
                        let place = *places.entry((user.clone(), channel.into())).or_insert(next);
                        if place == next {
                            reads.push(user);
                            let text = thing.all().map("expr").and_then(|e| e.text(channel));
                            // one that can't be read leaves the value its channel has without
                            sums.push(sum(Some(thing), channel, text.and_then(|t| Expression::read(t).ok())));
                        }
                        Ok(place)
                    }
                    Err(why) => {
                        // it may come back
                        for (i, _) in name.match_indices('.') {
                            let id = Name::from(&name[..i]);
                            reads.extend([User::Node(id.clone()), User::Object(id)]);
                        }
                        Err(why.to_string())
                    }
                };
                sums[done].looks.insert(name, found);
            }
            done += 1;
        }
        let mut sums = Sums {
            scene,
            time,
            all: sums,
            known: HashMap::new(),
        };
        sums.find_circles();
        Ok(sums)
    }

    fn find_circles(&mut self) {
        // whatever is not in a circle and leads to none can be taken away from the far end on; most often that is all
        let next = |sum: &Sum| sum.looks.values().filter_map(|l| l.clone().ok()).collect::<Vec<_>>();
        let next: Vec<Vec<usize>> = self.all.iter().map(next).collect();
        let mut left: Vec<usize> = next.iter().map(Vec::len).collect();
        let mut before = vec![vec![]; next.len()];
        next.iter()
            .enumerate()
            .for_each(|(i, all)| all.iter().for_each(|to| before[*to].push(i)));
        let mut free: Vec<usize> = (0..next.len()).filter(|i| left[*i] == 0).collect();
        while let Some(i) = free.pop() {
            for from in &before[i] {
                left[*from] -= 1;
                if left[*from] == 0 {
                    free.push(*from);
                }
            }
        }
        for start in (0..next.len()).filter(|i| left[*i] > 0) {
            let mut seen = vec![false; next.len()];
            let mut todo = next[start].clone();
            while let Some(i) = todo.pop() {
                if left[i] > 0 && !std::mem::replace(&mut seen[i], true) {
                    todo.extend(&next[i]);
                }
            }
            self.all[start].in_circle = seen[start];
        }
    }

    fn first(&mut self, value: f64) -> Result<f64> {
        ensure!(
            !self.all[0].in_circle,
            "it reads itself, straight or through others, so it goes in a circle"
        );
        let frame = self.time.frame;
        loop {
            let mut missing = vec![];
            let made = self.sum(0, frame, value, &mut missing);
            if missing.is_empty() {
                return made;
            }
            self.work_out(missing);
        }
    }

    fn work_out(&mut self, mut todo: Vec<(usize, f64)>) {
        while let Some((i, frame)) = todo.last().copied() {
            if self.known.contains_key(&(i, frame.to_bits())) {
                todo.pop();
                continue;
            }
            let mut missing = vec![];
            let sum = &self.all[i];
            let mut says = |frame, value| {
                (sum.says.is_some() && !sum.in_circle)
                    .then(|| self.sum(i, frame, value, &mut missing).ok())
                    .flatten()
            };
            let thing = sum.thing.expect("only the first has none, and nothing free reads it");
            let made = thing.number(self.scene, &sum.channel, frame, &mut says);
            if missing.is_empty() {
                self.known.insert((i, frame.to_bits()), made.map_err(|e| e.to_string()));
                todo.pop();
            } else {
                todo.append(&mut missing);
            }
        }
    }

    /// Works an expression out from what is known, and says what is not.
    fn sum(&self, i: usize, frame: f64, value: f64, missing: &mut Vec<(usize, f64)>) -> Result<f64> {
        let sum = &self.all[i];
        let mut other = |name: &str| match &sum.looks[name] {
            Ok(place) => match self.known.get(&(*place, frame.to_bits())) {
                Some(known) => known.clone().map_err(anyhow::Error::msg),
                None => {
                    missing.push((*place, frame));
                    Ok(1.0) // any number will do, for this is done again
                }
            },
            Err(why) => bail!("{why}"),
        };
        let time = Time { frame, ..self.time };
        let says = sum.says.as_ref().expect("it is asked only then");
        says.at(time, value, 0.0, &mut other)
    }
}

/// Whether the expression of a channel reads itself, straight or through others.
pub fn in_circle(scene: &Scene, thing: Thing, channel: &str) -> bool {
    let text = thing.all().map("expr").and_then(|e| e.text(channel));
    let sums = text.map(|text| Sums::gather(scene, thing.all(), channel, text, Time::default(), &mut vec![]));
    sums.is_some_and(|sums| sums.is_ok_and(|sums| sums.all[0].in_circle))
}
