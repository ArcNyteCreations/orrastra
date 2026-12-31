// SPDX-License-Identifier: GPL-3.0-or-later
//! What a channel of keys gives at any frame, also between two. It only computes: the same channel at the same frame is always
//! the same number, whether one played there or jumped.
//!
//! A channel is a list of keys, or a map with `keys`, `extrapolation` and `modifiers`. A key is `[frame, value, in-between]`, or a
//! map with `f`, `v`, `i` and more: handles `hl` and `hr` (frames and value, from the key), their type `ht`, the way `e` an easing
//! goes, and `k`, what kind of key it is.

use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

use crate::{Map, Value};

/// How a curve goes from a key to the next, by the names of the file.
pub const IN_BETWEENS: [&str; 15] = [
    "smooth", "linear", "constant", "ease", "bezier", "sine", "quad", "cubic", "quart", "quint", "expo", "circ",
    "back", "elastic", "bounce",
];
/// What comes before the first key and after the last.
pub const EXTRAPOLATIONS: [&str; 5] = ["hold", "linear", "cycle", "cycle_offset", "bounce"];

/// A value, and how much it changes in a frame.
type Going = [f64; 2];

/// One key, however it is written.
#[derive(Clone, Copy)]
pub struct Key<'a> {
    pub frame: f64,
    pub value: &'a Value,
    /// How the curve goes on from here.
    pub to_next: &'a str,
    more: Option<&'a Map>,
}

impl<'a> Key<'a> {
    pub fn read(key: &'a Value) -> Option<Key<'a>> {
        Some(match key {
            Value::List(all) => Key {
                frame: all.first()?.number()?,
                value: all.get(1)?,
                to_next: all.get(2).and_then(Value::text).unwrap_or("smooth"),
                more: None,
            },
            Value::Map(all) => Key {
                frame: all.get("f")?.number()?,
                value: all.get("v")?,
                to_next: all.text("i").map_or("smooth", |i| i),
                more: Some(all),
            },
            _ => return None,
        })
    }

    fn word(&self, name: &str) -> Option<&'a str> {
        self.more?.text(name).map(|t| &**t)
    }

    /// Whether a handle set by hand leads away from its value: between two keys of the same value the curve goes up or down then.
    fn leaves(&self) -> bool {
        let away = |handle: &Value| match handle.list() {
            Some([_, Value::List(all)]) => all.iter().any(|v| v.number() != Some(0.0)),
            Some([_, one]) => one.number() != Some(0.0),
            _ => false,
        };
        self.more
            .is_some_and(|m| ["hl", "hr"].iter().any(|side| m.get(side).is_some_and(away)))
    }

    fn handle(&self, side: &str, part: usize) -> Option<[f64; 2]> {
        let [frames, value] = self.more?.get(side)?.list()? else {
            return None;
        };
        Some([frames.number()?, number(value, part)?])
    }
}

fn number(value: &Value, part: usize) -> Option<f64> {
    match value {
        Value::List(all) => all.get(part)?.number(),
        Value::Bool(yes) => Some(f64::from(u8::from(*yes))),
        one => one.number(),
    }
}

/// The keys of one setting, or of one of its numbers.
#[derive(Clone)]
pub struct Channel<'a> {
    keys: &'a [Value],
    pub extrapolation: &'a str,
    pub modifiers: Vec<&'a Map>,
}

/// What an expression makes of the frame and of what the keys give there.
pub type Said<'a> = &'a mut dyn FnMut(f64, f64) -> f64;

impl<'a> Channel<'a> {
    /// A channel that has been through [`tidy`]. Quick, however many keys it has.
    pub fn read(channel: &'a Value) -> Channel<'a> {
        let (keys, more) = match channel {
            Value::Map(all) => (all.get("keys").and_then(Value::list), Some(all)),
            other => (other.list(), None),
        };
        let modifiers = more.and_then(|m| m.get("modifiers")).and_then(Value::list);
        let working = |m: &'a Value| match m {
            Value::Map(m) if m.get("mute") != Some(&Value::Bool(true)) => Some(m),
            _ => None,
        };
        Channel {
            keys: keys.unwrap_or_default(),
            extrapolation: more.and_then(|m| m.text("extrapolation")).map_or("hold", |e| e),
            modifiers: modifiers.unwrap_or_default().iter().filter_map(working).collect(),
        }
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = Key<'a>> + ExactSizeIterator + use<'a> {
        self.keys.iter().map(|k| Key::read(k).expect("tidy"))
    }

    fn key(&self, i: usize) -> Key<'a> {
        Key::read(&self.keys[i]).expect("tidy")
    }

    /// Whether it can give another value at another frame.
    pub fn moves(&self) -> bool {
        !self.modifiers.is_empty()
            || self.keys.windows(2).any(|two| match two {
                [a, b] => Key::read(a).map(|k| k.value) != Key::read(b).map(|k| k.value),
                _ => false,
            })
            || self.keys.len() > 1 && self.keys.iter().filter_map(Key::read).any(|k| k.leaves())
    }

    /// The value at a frame. Yes and no, words and lists of them stay until the next key. None without a key.
    pub fn at(&self, frame: f64) -> Option<Value> {
        self.keys.first()?;
        match self.key(0).value {
            Value::List(all) if all.iter().all(|v| v.number().is_some()) => {
                let one = |part| Value::from(self.number(part, frame, 0.0, None));
                Some(Value::List((0..all.len()).map(one).collect()))
            }
            one if one.number().is_some() => Some(self.number(0, frame, 0.0, None).into()),
            _ => Some(self.key(self.before(frame).unwrap_or(0)).value.clone()),
        }
    }

    /// The last key that is not after this frame.
    fn before(&self, frame: f64) -> Option<usize> {
        let after = |k: &Value| Key::read(k).is_some_and(|k| k.frame <= frame);
        self.keys.partition_point(after).checked_sub(1)
    }

    /// One number of the value at a frame. `typed` counts where there are no keys; `said` comes after the keys and before the
    /// modifiers.
    pub fn number(&self, part: usize, frame: f64, typed: f64, said: Option<Said>) -> f64 {
        let cycles = self.modifiers.iter().find(|m| kind(m) == "cycles").copied();
        let first = if self.keys.is_empty() { 0.0 } else { self.key(0).frame };
        let start = match self.extrapolation == "hold" && cycles.is_none() && said.is_none() {
            true => first,
            false => first.min(0.0),
        };
        let mut keyed = |t| match self.keys.is_empty() {
            true => [typed, 0.0],
            false => match cycles {
                Some(m) => self.cycled(part, m, t),
                None => self.keyed(part, self.extrapolation, t),
            },
        };
        let mut known = Known::of(&self.modifiers);
        match said {
            None => modified(&mut keyed, &self.modifiers, start, frame, &mut known)[0],
            Some(said) if self.modifiers.is_empty() => said(frame, keyed(frame)[0]),
            Some(said) => {
                let mut both = |t: f64| {
                    let mut at = |t| said(t, keyed(t)[0]);
                    [at(t), (at(t + 0.01) - at(t - 0.01)) / 0.02]
                };
                modified(&mut both, &self.modifiers, start, frame, &mut known)[0]
            }
        }
    }

    fn value(&self, i: usize, part: usize) -> f64 {
        number(self.key(i).value, part).unwrap_or_default()
    }

    /// What Catmull and Rom would have a curve go through a key at: flat at the ends.
    fn slope(&self, i: usize, part: usize, clamped: bool) -> f64 {
        if i == 0 || i + 1 == self.keys.len() {
            return 0.0;
        }
        let [a, b, c] = [i - 1, i, i + 1].map(|i| (self.key(i).frame, self.value(i, part)));
        let whole = (c.1 - a.1) / (c.0 - a.0);
        if !clamped {
            return whole;
        }
        // no further than its keys, and flat where it turns back
        let (before, after) = ((b.1 - a.1) / (b.0 - a.0), (c.1 - b.1) / (c.0 - b.0));
        if before * after <= 0.0 {
            return 0.0;
        }
        whole
            .abs()
            .min(3.0 * before.abs())
            .min(3.0 * after.abs())
            .copysign(whole)
    }

    /// The handle of a key toward the next one, or the one before: frames and value from the key.
    fn handle(&self, i: usize, part: usize, next: bool) -> [f64; 2] {
        let key = self.key(i);
        let how = key.word("ht").unwrap_or("auto_clamped");
        if matches!(how, "aligned" | "free")
            && let Some(own) = key.handle(if next { "hr" } else { "hl" }, part)
        {
            return own;
        }
        let other = if next { i + 1 } else { i.wrapping_sub(1) };
        if other >= self.keys.len() {
            return [0.0; 2];
        }
        let far = self.key(other).frame - key.frame;
        let slope = match how {
            "vector" => (self.value(other, part) - self.value(i, part)) / far,
            _ => self.slope(i, part, how != "auto"),
        };
        [far / 3.0, slope * (far / 3.0)]
    }

    /// From key `i` to the next.
    fn between(&self, i: usize, part: usize, t: f64) -> Going {
        let key = self.key(i);
        let h = self.key(i + 1).frame - key.frame;
        let (a, b, u) = (self.value(i, part), self.value(i + 1, part), (t - key.frame) / h);
        match key.to_next {
            "constant" => [a, 0.0],
            "linear" => [a + (b - a) * u, (b - a) / h],
            "bezier" => self.bezier(i, part, t),
            "ease" => hermite([a, b], [0.0; 2], h, u),
            easing if EASINGS.contains(&easing) => {
                let way = key.word("e");
                let near = [(u - 1e-6).max(0.0), (u + 1e-6).min(1.0)];
                let [low, high] = near.map(|u| ease(easing, way, u));
                let rate = (high - low) / (near[1] - near[0]);
                [a + (b - a) * ease(easing, way, u), (b - a) * rate / h]
            }
            _ => hermite([a, b], [i, i + 1].map(|i| self.slope(i, part, true)), h, u),
        }
    }

    fn bezier(&self, i: usize, part: usize, t: f64) -> Going {
        let (from, to) = (self.key(i).frame, self.key(i + 1).frame);
        let (mut a, mut b) = (self.handle(i, part, true), self.handle(i + 1, part, false));
        (a[0], b[0]) = (a[0].max(0.0), b[0].min(0.0));
        let (h, span) = (to - from, a[0] - b[0]);
        if span > h {
            // they reach past each other: both are made shorter, so time never goes back
            (a, b) = (a.map(|x| x * h / span), b.map(|x| x * h / span));
        }
        let x = [from, from + a[0], to + b[0], to];
        let (v, w) = (self.value(i, part), self.value(i + 1, part));
        let y = [v, v + a[1], w + b[1], w];
        let (mut low, mut high, mut s) = (0.0, 1.0, (t - from) / h);
        for _ in 0..60 {
            let [at, rate] = cubic(x, s);
            let off = at - t;
            if off.abs() < 1e-13 * h.abs().max(1.0) {
                break;
            }
            if off > 0.0 {
                high = s
            } else {
                low = s
            }
            let next = if rate > 1e-15 {
                s - off / rate
            } else {
                (low + high) / 2.0
            };
            s = if low < next && next < high {
                next
            } else {
                (low + high) / 2.0
            };
        }
        let ([value, up], [_, on]) = (cubic(y, s), cubic(x, s));
        [value, up / on.max(1e-12)]
    }

    fn inside(&self, part: usize, t: f64) -> Going {
        let last = self.keys.len() - 1;
        match self.before(t) {
            Some(i) if i < last => self.between(i, part, t),
            Some(_) => [self.value(last, part), 0.0],
            None => [self.value(0, part), 0.0],
        }
    }

    /// By the keys, and what comes before and after them.
    fn keyed(&self, part: usize, beyond: &str, t: f64) -> Going {
        let last = self.keys.len() - 1;
        let (from, to) = (self.key(0).frame, self.key(last).frame);
        if last == 0 || from <= t && t <= to {
            return self.inside(part, t);
        }
        let span = to - from;
        match beyond {
            "linear" if t < from => {
                let rate = self.between(0, part, from)[1];
                [self.value(0, part) + rate * (t - from), rate]
            }
            "linear" => {
                let near = 1e-9 * (to - self.key(last - 1).frame).max(1.0);
                let rate = self.between(last - 1, part, to - near)[1];
                [self.value(last, part) + rate * (t - to), rate]
            }
            "cycle" | "cycle_offset" | "bounce" => {
                let turn = ((t - from) / span).floor();
                let on = t - from - turn * span;
                if beyond == "bounce" && turn.rem_euclid(2.0) == 1.0 {
                    let [value, rate] = self.inside(part, to - on);
                    return [value, -rate];
                }
                let [value, rate] = self.inside(part, from + on);
                let more = if beyond == "cycle_offset" { turn } else { 0.0 };
                [value + (self.value(last, part) - self.value(0, part)) * more, rate]
            }
            _ if t < from => [self.value(0, part), 0.0],
            _ => [self.value(last, part), 0.0],
        }
    }

    /// Again and again, as a Cycles modifier says: each side its own way, and only so many times.
    fn cycled(&self, part: usize, m: &Map, t: f64) -> Going {
        let (from, to) = (self.key(0).frame, self.key(self.keys.len() - 1).frame);
        if from <= t && t <= to {
            return self.inside(part, t);
        }
        let side = if t < from { "before" } else { "after" };
        let how = match m.text(side).map_or("repeat", |s| s) {
            "none" => return self.keyed(part, self.extrapolation, t),
            "repeat_offset" => "cycle_offset",
            "repeat_mirrored" => "bounce",
            _ => "cycle",
        };
        let most = get(m, &format!("{side}_cycles"), 0.0).trunc() * (to - from);
        if most > 0.0 && (from - t).max(t - to) > most {
            // past the last one: its end holds
            let near = 1e-9 * (to - from);
            let end = if t < from { from - most + near } else { to + most - near };
            return [self.keyed(part, how, end)[0], 0.0];
        }
        self.keyed(part, how, t)
    }
}

/// The keys of a channel, whichever way it is written.
fn keys_of(channel: &Value) -> Option<&[Value]> {
    match channel {
        Value::Map(all) => match all.get("keys") {
            None | Some(Value::Null) => Some(&[]),
            Some(keys) => keys.list(),
        },
        other => other.list(),
    }
}

fn with_keys(channel: &Value, keys: Vec<Value>) -> Value {
    match channel {
        Value::Map(all) => {
            let mut all = all.clone();
            all.set("keys", Value::List(keys.into()));
            Value::Map(all)
        }
        _ => Value::List(keys.into()),
    }
}

fn frame_of(key: &Value) -> f64 {
    Key::read(key).map_or(0.0, |k| k.frame)
}

/// A channel with its keys in the order of time and one at each frame. None when there is a key in it that can't be read.
pub fn tidy(channel: &Value) -> Option<Value> {
    let keys = keys_of(channel)?;
    if !keys.iter().all(|k| Key::read(k).is_some_and(|k| k.frame.is_finite())) {
        return None;
    }
    if keys.is_sorted_by(|a, b| frame_of(a) < frame_of(b)) {
        return Some(channel.clone());
    }
    let mut keys = keys.to_vec();
    keys.sort_by(|a, b| frame_of(a).total_cmp(&frame_of(b)));
    keys.dedup_by(|b, a| frame_of(a) == frame_of(b));
    Some(with_keys(channel, keys))
}

/// Two frames nearer than this are the same one to a person.
pub const SAME_FRAME: f64 = 1e-4;

/// A channel with this value at a frame: a key there gets it and stays as it is otherwise, or there is a new one.
pub fn with_key(channel: Option<&Value>, frame: f64, value: Value) -> Value {
    let none = Value::List([].into());
    let channel = channel.unwrap_or(&none);
    let mut keys = keys_of(channel).unwrap_or_default().to_vec();
    match keys.iter().position(|k| (frame_of(k) - frame).abs() < SAME_FRAME) {
        Some(i) => {
            keys[i] = match &keys[i] {
                Value::Map(all) => {
                    let mut all = all.clone();
                    all.set("v", value);
                    Value::Map(all)
                }
                Value::List(all) => {
                    let mut all = all.to_vec();
                    all[1] = value;
                    Value::List(all.into())
                }
                other => other.clone(),
            }
        }
        None => {
            let how = if value.number().is_some() || value.list().is_some() {
                "smooth"
            } else {
                "constant"
            };
            let after = keys.partition_point(|k| frame_of(k) < frame);
            keys.insert(after, Value::List([frame.into(), value, how.into()].into()));
        }
    }
    with_keys(channel, keys)
}

/// The same without its key at a frame. None when that was the last.
pub fn without_key(channel: &Value, frame: f64) -> Option<Value> {
    let keys = keys_of(channel).unwrap_or_default();
    let left: Vec<Value> = keys
        .iter()
        .filter(|k| (frame_of(k) - frame).abs() >= SAME_FRAME)
        .cloned()
        .collect();
    (!left.is_empty()).then(|| with_keys(channel, left))
}

/// Each key changed: its frame, its value, and its handles as they are from the key.
pub fn each_key(channel: &Value, mut change: impl FnMut(&Key) -> (f64, Value), handle: impl Fn(f64) -> f64) -> Value {
    let keys = keys_of(channel).unwrap_or_default().iter().map(|key| {
        let Some(read) = Key::read(key) else { return key.clone() };
        let (frame, value) = change(&read);
        match key {
            Value::Map(all) => {
                let mut all = all.clone();
                all.set("f", frame.into());
                all.set("v", value);
                for side in ["hl", "hr"] {
                    if let Some([frames, value]) = all.get(side).and_then(Value::numbers) {
                        all.set(side, [frames, handle(value)].into());
                    }
                }
                Value::Map(all)
            }
            Value::List(all) => {
                let mut all = all.to_vec();
                (all[0], all[1]) = (frame.into(), value);
                Value::List(all.into())
            }
            other => other.clone(),
        }
    });
    with_keys(channel, keys.collect())
}

fn hermite([a, b]: [f64; 2], [up, on]: [f64; 2], h: f64, u: f64) -> Going {
    let (u2, u3) = (u * u, u * u * u);
    let value =
        (2.0 * u3 - 3.0 * u2 + 1.0) * a + (u3 - 2.0 * u2 + u) * h * up + (3.0 * u2 - 2.0 * u3) * b + (u3 - u2) * h * on;
    let rate = (6.0 * u2 - 6.0 * u) * a
        + (3.0 * u2 - 4.0 * u + 1.0) * h * up
        + (6.0 * u - 6.0 * u2) * b
        + (3.0 * u2 - 2.0 * u) * h * on;
    [value, rate / h]
}

fn cubic(p: [f64; 4], s: f64) -> Going {
    let u = 1.0 - s;
    [
        u * u * u * p[0] + 3.0 * u * u * s * p[1] + 3.0 * u * s * s * p[2] + s * s * s * p[3],
        3.0 * u * u * (p[1] - p[0]) + 6.0 * u * s * (p[2] - p[1]) + 3.0 * s * s * (p[3] - p[2]),
    ]
}

/// Penner's easings.
const EASINGS: [&str; 10] = [
    "sine", "quad", "cubic", "quart", "quint", "expo", "circ", "back", "elastic", "bounce",
];

/// From 0 to 1 while `t` goes from 0 to 1. `way` is "in", "out" or "in_out"; left out, as Blender picks it.
pub fn ease(name: &str, way: Option<&str>, t: f64) -> f64 {
    let late = matches!(name, "back" | "elastic" | "bounce");
    match way.unwrap_or(if late { "out" } else { "in" }) {
        "in" => ease_in(name, t),
        "out" => 1.0 - ease_in(name, 1.0 - t),
        _ if t < 0.5 => 0.5 * ease_in(name, 2.0 * t),
        _ => 1.0 - 0.5 * ease_in(name, 2.0 - 2.0 * t),
    }
}

fn ease_in(name: &str, t: f64) -> f64 {
    const BACK: f64 = 1.70158;
    match name {
        "sine" => 1.0 - (t * PI / 2.0).cos(),
        "quad" => t * t,
        "cubic" => t * t * t,
        "quart" => t.powi(4),
        "quint" => t.powi(5),
        "expo" if t <= 0.0 => 0.0,
        "expo" => (10.0 * t - 10.0).exp2(),
        "circ" => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
        "back" => (BACK + 1.0) * t * t * t - BACK * t * t,
        "elastic" if t <= 0.0 || t >= 1.0 => t.clamp(0.0, 1.0),
        "elastic" => -(10.0 * t - 10.0).exp2() * ((t * 10.0 - 10.75) * TAU / 3.0).sin(),
        "bounce" => 1.0 - bounced(1.0 - t),
        _ => t,
    }
}

fn bounced(t: f64) -> f64 {
    let (off, up) = match t * 2.75 {
        x if x < 1.0 => (0.0, 0.0),
        x if x < 2.0 => (1.5, 0.75),
        x if x < 2.5 => (2.25, 0.9375),
        _ => (2.625, 0.984375),
    };
    7.5625 * (t - off / 2.75).powi(2) + up
}

// Modifiers: each works on what the one before gives, at any frame it likes.

fn kind(m: &Map) -> &str {
    m.text("type").map_or("", |t| t)
}

fn get(m: &Map, name: &str, usual: f64) -> f64 {
    m.get(name).and_then(Value::number).unwrap_or(usual)
}

fn on(m: &Map, name: &str) -> bool {
    m.get(name) == Some(&Value::Bool(true))
}

/// What one modifier said already while a number is worked out. A Smooth, a Lag or a Spring asks what lies below it at many
/// frames; if each of those asked anew, the work would multiply with every modifier of a channel.
#[derive(Default)]
struct Known {
    said: HashMap<u64, Going>,
    /// How far a Lag or a Spring has come, to go on from there for a later frame.
    run: Option<Run>,
}

/// A Lag or a Spring on its way: where it began, in quarter frames, the steps it took, where it is and what it goes after.
struct Run {
    first: f64,
    steps: u64,
    now: Swing,
    goal: f64,
}

impl Known {
    fn of(modifiers: &[&Map]) -> Vec<Known> {
        modifiers.iter().map(|_| Known::default()).collect()
    }
}

/// `known` has one for each modifier.
fn modified(base: &mut dyn FnMut(f64) -> Going, all: &[&Map], start: f64, t: f64, known: &mut [Known]) -> Going {
    let (Some((m, before)), Some((mine, below))) = (all.split_last(), known.split_last_mut()) else {
        return base(t);
    };
    if let Some(said) = mine.said.get(&t.to_bits()) {
        return *said;
    }
    let [w, change] = weight(m, t);
    let said = if kind(m) == "cycles" || w == 0.0 && change == 0.0 {
        modified(base, before, start, t, below)
    } else {
        let mut under = |t| modified(base, before, start, t, below);
        let [v, d] = one(&mut under, m, start, t, &mut mine.run);
        if w == 1.0 && change == 0.0 {
            [v, d]
        } else {
            let [v0, d0] = under(t);
            [v0 + w * (v - v0), d0 + w * (d - d0) + change * (v - v0)]
        }
    };
    mine.said.insert(t.to_bits(), said);
    said
}

/// How much a modifier counts at a frame, and how that changes.
fn weight(m: &Map, t: f64) -> Going {
    let (mut w, mut d) = (get(m, "influence", 1.0), 0.0);
    let end = |name| m.get(name).and_then(Value::number);
    let (from, to) = (end("start"), end("end"));
    if from.is_some_and(|a| t < a) || to.is_some_and(|b| t > b) {
        return [0.0; 2];
    }
    let (into, out) = (get(m, "blend_in", 0.0), get(m, "blend_out", 0.0));
    if let Some(a) = from.filter(|a| into > 0.0 && t < a + into) {
        (w, d) = (w * (t - a) / into, w / into);
    }
    if let Some(b) = to.filter(|b| out > 0.0 && t > b - out) {
        (w, d) = (w * (b - t) / out, d * (b - t) / out - w / out);
    }
    [w, d]
}

/// The most frames to either side that a Smooth looks at, and the most layers of a Noise: a file can say any number.
const WIDEST: f64 = 1000.0;
const DEEPEST: f64 = 32.0;

fn one(under: &mut dyn FnMut(f64) -> Going, m: &Map, start: f64, t: f64, run: &mut Option<Run>) -> Going {
    match kind(m) {
        "lag" | "spring" => return sprung(under, m, start, t, run),
        "smooth" => {
            let wide = get(m, "width", 6.0).ceil().min(WIDEST) as i64;
            let sigma = get(m, "sigma", 2.0).max(1e-3);
            let bell = |k: i64| (-0.5 * (k as f64 / sigma).powi(2)).exp();
            let whole: f64 = (-wide..=wide).map(bell).sum();
            return (-wide..=wide).fold([0.0; 2], |sum, k| {
                let ([v, d], w) = (under(t + k as f64), bell(k) / whole);
                [sum[0] + w * v, sum[1] + w * d]
            });
        }
        "stepped" => {
            let (step, off) = (get(m, "step", 2.0).max(1e-9), get(m, "offset", 0.0));
            return [under(off + ((t - off) / step + 1e-9).floor() * step)[0], 0.0];
        }
        "limits" => {
            let at = t.max(get(m, "min_frame", f64::MIN)).min(get(m, "max_frame", f64::MAX));
            let [v, d] = under(at);
            let held = v.max(get(m, "min", f64::MIN)).min(get(m, "max", f64::MAX));
            return [held, if at != t || held != v { 0.0 } else { d }];
        }
        _ => {}
    }
    let [v, d] = under(t);
    match kind(m) {
        "noise" => noisy([v, d], m, t),
        "envelope" => enveloped([v, d], m, t),
        "generator" | "function" => {
            let [y, r] = if kind(m) == "function" {
                wave(m, t)
            } else {
                polynomial(m, t)
            };
            if on(m, "additive") { [v + y, d + r] } else { [y, r] }
        }
        _ => [v, d],
    }
}

fn noisy([v, d]: Going, m: &Map, t: f64) -> Going {
    let scale = get(m, "scale", 1.0).max(1e-9);
    let x = (t - get(m, "offset", 0.0)) / scale + get(m, "phase", 0.0);
    let (mut n, mut rate, mut size, mut pitch, mut whole) = (0.0, 0.0, 1.0, 1.0, 0.0);
    for k in 0..=get(m, "depth", 0.0).min(DEEPEST) as i64 {
        let [a, b] = noise(x * pitch, get(m, "seed", 0.0) as i64 + 7919 * k);
        (n, rate, whole) = (n + size * a, rate + size * pitch * b, whole + size);
        (size, pitch) = (size * get(m, "roughness", 0.5), pitch * get(m, "lacunarity", 2.0));
        if size <= 0.0 {
            break;
        }
    }
    let strength = get(m, "strength", 1.0) / whole;
    let (n, rate) = (n * strength, rate * strength / scale);
    match m.text("blend").map_or("add", |b| b) {
        "replace" => [n, rate],
        "multiply" => [v * n, d * n + v * rate],
        "subtract" => [v - n, d - rate],
        _ => [v + n, d + rate],
    }
}

/// Smooth noise between -1 and 1, the same as `noise` in an expression.
pub fn noise(x: f64, seed: i64) -> [f64; 2] {
    let u = x - x.floor();
    let [a, b] = [0, 1].map(|k| chance(x.floor() as i64 + k, seed) * 2.0 - 1.0);
    [a + (b - a) * u * u * (3.0 - 2.0 * u), (b - a) * 6.0 * u * (1.0 - u)]
}

/// From 0 to 1, always the same for the same two.
pub fn chance(i: i64, seed: i64) -> f64 {
    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = x.wrapping_add((seed as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

fn enveloped([v, d]: Going, m: &Map, t: f64) -> Going {
    let points = m.get("points").and_then(Value::list).unwrap_or_default();
    let points: Vec<[f64; 3]> = points.iter().filter_map(Value::numbers).collect();
    let after = points.partition_point(|p| p[0] <= t);
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return [v, d];
    };
    let (from, low, high) = (get(m, "reference", 0.0), get(m, "min", -1.0), get(m, "max", 1.0));
    let [[a, da], [b, db]] = [1, 2].map(|i| match after {
        0 => [first[i], 0.0],
        n if n == points.len() => [last[i], 0.0],
        n => {
            let (p, q) = (points[n - 1], points[n]);
            let rate = (q[i] - p[i]) / (q[0] - p[0]);
            [p[i] + rate * (t - p[0]), rate]
        }
    });
    let (s, ds) = ((v - from - low) / (high - low), d / (high - low));
    [from + a + s * (b - a), da + ds * (b - a) + s * (db - da)]
}

fn wave(m: &Map, t: f64) -> Going {
    let (size, pace) = (get(m, "amplitude", 1.0), get(m, "multiplier", 1.0));
    let x = pace * t + get(m, "offset", 0.0);
    let [y, d] = match m.text("function").map_or("sin", |f| f) {
        "cos" => [x.cos(), -x.sin()],
        "tan" if x.cos().abs() < 1e-9 => [0.0; 2],
        "tan" => [x.tan(), x.cos().powi(-2)],
        "sqrt" | "ln" if x <= 0.0 => [0.0; 2],
        "sqrt" => [x.sqrt(), 0.5 / x.sqrt()],
        "ln" => [x.ln(), 1.0 / x],
        "sinc" => match PI * x {
            p if p.abs() < 1e-6 => [1.0, 0.0],
            p => [p.sin() / p, PI * (p.cos() / p - p.sin() / (p * p))],
        },
        _ => [x.sin(), x.cos()],
    };
    [size * y + get(m, "value_offset", 0.0), size * pace * d]
}

fn polynomial(m: &Map, t: f64) -> Going {
    let given = m.get("coefficients").and_then(Value::list);
    let all: Vec<f64> = given.map_or(vec![0.0, 1.0], |all| all.iter().filter_map(Value::number).collect());
    if m.text("mode").is_none_or(|mode| **mode != *"factorized") {
        // A + B x + C x² ...
        return all.iter().rev().fold([0.0; 2], |[y, d], a| [y * t + a, d * t + y]);
    }
    // (A x + B) (C x + D) ...
    all.chunks(2).fold([1.0, 0.0], |[y, d], two| {
        let (a, line) = (two[0], two[0] * t + two.get(1).copied().unwrap_or(0.0));
        [y * line, d * line + y * a]
    })
}

// Lag and Spring: one damped spring that what comes in pulls along. It goes from quarter frame to quarter frame from where the
// channel begins, or from so long ago that it is forgotten.

/// How a Lag or a Spring follows: its pace, and how much it is damped. A lag is nine tenths there after its frames, a spring
/// swings once in them.
#[derive(Clone, Copy)]
pub(crate) struct Spring {
    pace: f64,
    damped: f64,
}

/// Where it is, and how fast it goes.
pub(crate) type Swing = [f64; 2];

impl Spring {
    pub fn read(m: &Map) -> Spring {
        // as many frames as a constraint takes at most: a file can say any number, and it looks back over all of them
        let frames = |usual| get(m, "frames", usual).clamp(1e-6, 1e4);
        if kind(m) == "lag" {
            let pace = 4.0 / frames(6.0);
            return Spring { pace, damped: 1.0 };
        }
        Spring {
            pace: TAU / frames(12.0),
            damped: get(m, "damping", 0.2).clamp(0.01, 1.0),
        }
    }

    /// The same number for two that follow alike.
    pub fn key(self) -> [u64; 2] {
        [self.pace.to_bits(), self.damped.to_bits()]
    }

    /// Frames after which it has forgotten where it began.
    pub fn memory(self) -> f64 {
        21.0 / (self.pace * self.damped)
    }

    /// What `h` frames do to the distance from where it rests, and to its speed. Exact, however long they are.
    pub fn step(self, h: f64) -> [f64; 4] {
        let (w, z) = (self.pace, self.damped);
        if z > 0.9999 {
            let q = (-w * h).exp();
            return [q * (1.0 + w * h), q * h, -q * w * w * h, q * (1.0 - w * h)];
        }
        let wd = w * (1.0 - z * z).sqrt();
        let (q, (s, c)) = ((-z * w * h).exp(), (wd * h).sin_cos());
        [
            q * (c + z * w / wd * s),
            q * s / wd,
            -q * w * w / wd * s,
            q * (c - z * w / wd * s),
        ]
    }

    /// After `h` frames, while what pulls it goes evenly from one value to another. `step` is [`Spring::step`] of `h`.
    pub fn on(self, [x, v]: Swing, [from, to]: [f64; 2], h: f64, [a, b, c, d]: [f64; 4]) -> Swing {
        let rate = (to - from) / h;
        let behind = 2.0 * self.damped / self.pace * rate; // so far it follows something that moves evenly
        let (e, u) = (x - (from - behind), v - rate);
        [to - behind + a * e + b * u, rate + c * e + d * u]
    }
}

/// `run` is how far it came for an earlier frame of the same number.
fn sprung(under: &mut dyn FnMut(f64) -> Going, m: &Map, start: f64, t: f64, run: &mut Option<Run>) -> Going {
    const QUARTER: f64 = 4.0;
    if t <= start || get(m, "frames", 1.0) <= 1e-6 {
        return under(t);
    }
    let spring = Spring::read(m);
    let long_ago = ((t - spring.memory()) * QUARTER).floor();
    let first = (start * QUARTER).floor().max(long_ago);
    let steps = ((t * QUARTER).floor() - first) as u64;
    let step = spring.step(1.0 / QUARTER);
    // where it began at the same quarter frame for an earlier one, it goes on from there
    let mut on = match run.take() {
        Some(run) if run.first == first && run.steps <= steps => run,
        _ => {
            let goal = under((first / QUARTER).max(start))[0];
            Run {
                first,
                steps: 0,
                now: [goal, 0.0],
                goal,
            }
        }
    };
    for i in on.steps + 1..=steps {
        let next = under((first + i as f64) / QUARTER)[0];
        on.now = spring.on(on.now, [on.goal, next], 1.0 / QUARTER, step);
        on.goal = next;
    }
    on.steps = steps;
    let (now, goal) = (on.now, on.goal);
    *run = Some(on);
    let left = t - (first + steps as f64) / QUARTER;
    if left <= 1e-9 {
        return now;
    }
    spring.on(now, [goal, under(t)[0]], left, spring.step(left))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind of in-between, handle, extrapolation and modifier, at fractions of frames and before zero.
    #[test]
    fn curves_answer_as_the_old_app() {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/old-app/answers/tables/keys.jsonl"
        );
        let text = std::fs::read_to_string(file).unwrap();
        let mut lines = text.lines().map(|line| match Value::read(line).unwrap() {
            Value::Map(line) => line,
            _ => panic!("no case"),
        });
        let numbers = |v: &Value| -> Vec<f64> { v.list().unwrap().iter().filter_map(Value::number).collect() };
        let times = numbers(lines.next().unwrap().get("times").unwrap());
        let (mut seen, mut wrong) = (0, vec![]);
        for case in lines {
            seen += 1;
            let Some(channel) = tidy(case.get("channel").unwrap()) else {
                assert!(case.get("refused").is_some());
                continue;
            };
            let channel = Channel::read(&channel);
            if case.get("refused").is_some() {
                // a file can hold what the old app would not take: it still gives a number, or nothing
                let given = times.iter().filter_map(|t| channel.at(*t)?.number());
                assert!(given.into_iter().all(f64::is_finite), "{:?}", case.text("name"));
                continue;
            }
            for (t, want) in times.iter().zip(case.get("result").unwrap().list().unwrap()) {
                let is = channel.at(*t).unwrap();
                let (is, want) = match want {
                    Value::List(_) => (numbers(&is), numbers(want)),
                    one => (vec![is.number().unwrap()], vec![one.number().unwrap()]),
                };
                let near = |(a, b): (&f64, &f64)| (a - b).abs() <= 2e-8 * b.abs().max(1.0);
                if is.len() != want.len() || !is.iter().zip(&want).all(near) {
                    wrong.push(format!("{} at {t}: {is:?}, not {want:?}", case.text("name").unwrap()));
                }
            }
        }
        assert!(seen > 300, "{seen}");
        assert!(
            wrong.is_empty(),
            "{}: {:#?}",
            wrong.len(),
            &wrong[..wrong.len().min(20)]
        );
    }
}
