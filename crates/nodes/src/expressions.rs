// SPDX-License-Identifier: GPL-3.0-or-later
//! Expressions where they stand: on the settings of nodes and objects, reading one another.
//!
//! All that one reads, straight or through others, is gathered first. Those that go round in a circle count as having none, whichever
//! of them is asked for. The rest is worked out from the far end on, each once for a frame, without calling itself. All of it is
//! kept until the scene changes.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_scene::{Map, Name, Node, Object, PARTS, Scene, User, Value, constraint_of, setting_of, value_at};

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

    fn typed(self, scene: &Scene, setting: &str) -> Option<Value> {
        match self {
            Thing::Node(node) => {
                let default = || Some(&scene.kind(node)?.setting(setting)?.default);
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
            .typed(scene, setting)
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
            Thing::Node(node) => match scene.kind(node).and_then(|k| k.setting(setting)) {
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
/// `thing` is what has the id `id`, as the scene has it or as somebody changed it. `reads` gets everything the expression looks at,
/// straight and through others, and what was looked for in vain.
pub(crate) fn said(
    scene: &Scene,
    id: &str,
    thing: Thing,
    channel: &str,
    time: Time,
    value: f64,
    reads: Option<&mut Vec<User>>,
) -> Option<Result<f64>> {
    let text = thing.all().map("expr")?.text(channel)?;
    let user = match thing {
        Thing::Node(_) => User::Node(id.into()),
        Thing::Object(_) => User::Object(id.into()),
    };
    let ask = |sums: &mut Sums| {
        let place = sums.place(scene, &user, channel, Some(text));
        if let Some(reads) = reads {
            sums.reads(place, reads);
        }
        sums.ask(scene, place, time, value)
    };
    let is_there = thing_of(scene, &user).is_some_and(|there| std::ptr::eq(there.all(), thing.all()));
    Some(if is_there {
        ask(&mut lock(&kept(scene)))
    } else {
        ask(&mut Sums::default())
    })
}

/// All that the expressions of a node read, straight and through others, and what they look for in vain.
pub fn read_by(scene: &Scene, id: &Name, node: &Node) -> Vec<User> {
    let mut reads = vec![];
    if let Some(says) = node.all().map("expr") {
        let sums = kept(scene);
        let mut sums = lock(&sums);
        for (channel, text) in says.iter() {
            let place = sums.place(scene, &User::Node(id.clone()), channel, text.text());
            sums.reads(place, &mut reads);
        }
    }
    reads
}

/// What a channel would be with this expression, or why that gives nothing, so that it would be as it is without.
pub fn try_at(scene: &Scene, user: &User, channel: &str, text: &str, time: Time) -> Result<f64> {
    let thing = thing_of(scene, user).context("It is gone")?;
    let has = thing.all().map("expr").and_then(|e| e.text(channel));
    let sums = match has {
        Some(has) if **has == *text => kept(scene),
        _ => Arc::default(),
    };
    let mut sums = lock(&sums);
    let place = sums.place(scene, user, channel, Some(text));
    let mut wrong = None;
    let made = thing.number(scene, channel, time.frame, &mut |frame, value| {
        let said = sums.ask(scene, place, Time { frame, ..time }, value);
        said.map_err(|why| wrong = Some(why)).ok()
    });
    wrong.map_or(made, Err)
}

/// Whether the expression of a channel reads itself, straight or through others.
pub fn in_circle(scene: &Scene, user: &User, channel: &str) -> bool {
    let text = thing_of(scene, user).and_then(|thing| thing.all().map("expr")?.text(channel));
    text.is_some_and(|text| {
        let sums = kept(scene);
        let mut sums = lock(&sums);
        let place = sums.place(scene, user, channel, Some(text));
        sums.all[place].in_circle
    })
}

fn thing_of<'a>(scene: &'a Scene, user: &User) -> Option<Thing<'a>> {
    match user {
        User::Node(id) => scene.nodes().get(id).map(|node| Thing::Node(node)),
        User::Object(id) => scene.objects().get(id).map(|object| Thing::Object(object)),
        User::Part(_) => None,
    }
}

/// What was read and worked out for the scenes that were asked last. Whoever asks for all objects of a scene, or at every
/// picture, gets it from here.
fn kept(scene: &Scene) -> Arc<Mutex<Sums>> {
    const MANY: usize = 4; // what the window shows, what is worked out behind it, and those before
    static KEPT: Mutex<VecDeque<(u64, Arc<Mutex<Sums>>)>> = Mutex::new(VecDeque::new());
    let mut all = lock(&KEPT);
    let there = all.iter().position(|(stamp, _)| *stamp == scene.stamp());
    let one = match there.and_then(|i| all.remove(i)) {
        Some(one) => one,
        None => (scene.stamp(), Arc::default()),
    };
    let sums = one.1.clone();
    all.push_front(one);
    all.truncate(MANY);
    sums
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Expressions of one scene and all they read.
#[derive(Default)]
struct Sums {
    all: Vec<Sum>,
    places: HashMap<(User, String), usize>,
    /// What each is at a frame, all of them at the same frames a second.
    known: HashMap<(usize, u64), Result<f64, String>>,
    fps: f64,
}

/// A channel, with its expression if it has one, or why that can't be read.
struct Sum {
    user: User,
    channel: String,
    says: Option<Result<Expression, String>>,
    /// By name: which of all of them it looks at.
    looks: HashMap<String, Result<usize, String>>,
    /// What it looks for in vain. It may come back.
    lost: Vec<User>,
    in_circle: bool,
}

impl Sums {
    /// Which one a channel is. When it is new, all that it reads is gathered too.
    fn place(&mut self, scene: &Scene, user: &User, channel: &str, text: Option<&str>) -> usize {
        let first = self.all.len();
        let place = self.put(user, channel, text);
        let mut done = first;
        while done < self.all.len() {
            let names = match &self.all[done].says {
                Some(Ok(says)) => says.looks_at().map(str::to_owned).collect(),
                _ => vec![],
            };
            for name in names {
                let found = match looked_at(scene, &name) {
                    Ok((user, thing, channel)) => {
                        let text = thing.all().map("expr").and_then(|e| e.text(channel));
                        Ok(self.put(&user, channel, text.map(|t| &**t)))
                    }
                    Err(why) => {
                        for (i, _) in name.match_indices('.') {
                            let id = Name::from(&name[..i]);
                            self.all[done].lost.extend([User::Node(id.clone()), User::Object(id)]);
                        }
                        Err(why.to_string())
                    }
                };
                self.all[done].looks.insert(name, found);
            }
            done += 1;
        }
        self.find_circles(first);
        place
    }

    fn put(&mut self, user: &User, channel: &str, text: Option<&str>) -> usize {
        let next = self.all.len();
        let place = *self.places.entry((user.clone(), channel.into())).or_insert(next);
        if place == next {
            self.all.push(Sum {
                user: user.clone(),
                channel: channel.into(),
                says: text.map(|text| Expression::read(text).map_err(|why| why.to_string())),
                looks: HashMap::new(),
                lost: vec![],
                in_circle: false,
            });
        }
        place
    }

    /// Looks for circles in those from `first` on. None before them reads one of these, so no circle goes through both.
    ///
    /// Tarjan's way: a group of which each reaches all others is found when the way back from its first one is done.
    fn find_circles(&mut self, first: usize) {
        let next = |sum: &Sum| {
            let looks = sum.looks.values().filter_map(|look| look.as_ref().ok());
            looks.filter_map(|i| i.checked_sub(first)).collect::<Vec<_>>()
        };
        let next: Vec<Vec<usize>> = self.all[first..].iter().map(next).collect();
        let mut number = vec![0; next.len()]; // in which order they were come by, from 1 on
        let mut low = number.clone(); // the first one there is a way back to
        let (mut count, mut open, mut is_open) = (0, vec![], vec![false; next.len()]);
        for start in 0..next.len() {
            let mut path = if number[start] == 0 { vec![(start, 0)] } else { vec![] };
            while let Some((i, at)) = path.last_mut() {
                let i = *i;
                if *at == 0 {
                    count += 1;
                    (number[i], low[i], is_open[i]) = (count, count, true);
                    open.push(i);
                }
                if let Some(to) = next[i].get(*at).copied() {
                    *at += 1;
                    if number[to] == 0 {
                        path.push((to, 0));
                    } else if is_open[to] {
                        low[i] = low[i].min(number[to]);
                    }
                    continue;
                }
                path.pop();
                if let Some((before, _)) = path.last() {
                    low[*before] = low[*before].min(low[i]);
                }
                if low[i] == number[i] {
                    let from = open.iter().rposition(|o| *o == i).expect("it is open");
                    let group = open.split_off(from);
                    let in_circle = group.len() > 1 || next[i].contains(&i);
                    for one in group {
                        is_open[one] = false;
                        self.all[first + one].in_circle = in_circle;
                    }
                }
            }
        }
    }

    /// All that one reads, straight and through others.
    fn reads(&self, place: usize, reads: &mut Vec<User>) {
        let mut seen = HashSet::from([place]);
        let mut todo = vec![place];
        while let Some(i) = todo.pop() {
            let sum = &self.all[i];
            reads.extend(sum.lost.iter().cloned());
            for to in sum.looks.values().filter_map(|look| look.as_ref().ok()) {
                if seen.insert(*to) {
                    reads.push(self.all[*to].user.clone());
                    todo.push(*to);
                }
            }
        }
    }

    /// What an expression makes of `value`.
    fn ask(&mut self, scene: &Scene, place: usize, time: Time, value: f64) -> Result<f64> {
        const MANY: usize = 200_000; // of a film that plays, each frame adds some
        let sum = &self.all[place];
        ensure!(
            !sum.in_circle,
            "it reads itself, straight or through others, so it goes in a circle"
        );
        if let Some(Err(why)) = &sum.says {
            bail!("{why}");
        }
        if self.fps != time.fps || self.known.len() > MANY {
            self.known.clear();
            self.fps = time.fps;
        }
        loop {
            let mut missing = vec![];
            let made = self.sum(place, time, value, &mut missing);
            if missing.is_empty() {
                return made;
            }
            self.work_out(scene, missing, time);
        }
    }

    fn work_out(&mut self, scene: &Scene, mut todo: Vec<(usize, f64)>, time: Time) {
        while let Some((i, frame)) = todo.last().copied() {
            if self.known.contains_key(&(i, frame.to_bits())) {
                todo.pop();
                continue;
            }
            let mut missing = vec![];
            let sum = &self.all[i];
            let mut says = |frame, value| {
                (matches!(sum.says, Some(Ok(_))) && !sum.in_circle)
                    .then(|| self.sum(i, Time { frame, ..time }, value, &mut missing).ok())
                    .flatten()
            };
            let thing = thing_of(scene, &sum.user).expect("it was found there");
            let made = thing.number(scene, &sum.channel, frame, &mut says);
            if missing.is_empty() {
                self.known.insert((i, frame.to_bits()), made.map_err(|e| e.to_string()));
                todo.pop();
            } else {
                todo.append(&mut missing);
            }
        }
    }

    /// Works an expression out from what is known, and says what is not.
    fn sum(&self, i: usize, time: Time, value: f64, missing: &mut Vec<(usize, f64)>) -> Result<f64> {
        let sum = &self.all[i];
        let mut other = |name: &str| match &sum.looks[name] {
            Ok(place) => match self.known.get(&(*place, time.frame.to_bits())) {
                Some(known) => known.clone().map_err(anyhow::Error::msg),
                None => {
                    missing.push((*place, time.frame));
                    Ok(1.0) // any number will do, for this is done again
                }
            },
            Err(why) => bail!("{why}"),
        };
        let Some(Ok(says)) = &sum.says else {
            bail!("it has no expression")
        };
        says.at(time, value, 0.0, &mut other)
    }
}
