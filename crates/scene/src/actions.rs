// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys, kept in a record of their own: an action. An object or a node says which one it uses. What a channel is for is told by
//! the setting's path from there, `location.x` or `constraints.<id>.influence`, so one action can serve two things.

use std::borrow::Cow;

use crate::curves::{Channel, tidy};
use crate::{Constraint, Map, Name, Node, Object, Scene, Value};

/// What the file says about an action. What is not known here stays as it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Action {
    all: Map,
}

/// The numbers of a setting that has several, as channels name them.
pub const PARTS: [&str; 4] = ["x", "y", "z", "w"];

/// What an expression makes of the value a channel has at a frame. None when the channel has no expression.
pub type Says<'a> = &'a mut dyn FnMut(&str, f64, f64) -> Option<f64>;

/// The setting a channel is for: all but the name of one of its numbers.
pub fn setting_of(channel: &str) -> &str {
    match channel.rsplit_once('.') {
        Some((setting, part)) if PARTS.contains(&part) => setting,
        _ => channel,
    }
}

impl Action {
    pub fn new(label: &str) -> Action {
        let mut all = Map::default();
        all.set("label", label.into());
        Action { all }
    }

    /// Sees to it that the keys of every channel can be read and are in order. A channel that can't be stays in the file, apart.
    pub fn read(mut all: Map) -> Action {
        let tidied = |group: &mut Map| {
            let Some(channels) = group.map("channels").cloned() else {
                return;
            };
            let (mut good, mut bad) = (Map::default(), group.map("unread").cloned().unwrap_or_default());
            let before = bad.len();
            let mut same = true;
            for (path, channel) in channels.iter() {
                match tidy(channel) {
                    Some(tidy) => {
                        same &= tidy == *channel;
                        good.set(path, tidy);
                    }
                    None => bad.set(path, channel.clone()),
                }
            }
            if bad.len() > before {
                group.set("unread", Value::Map(bad));
                same = false;
            }
            if !same {
                group.set("channels", Value::Map(good));
            }
        };
        tidied(&mut all);
        if let Some(layers) = all.get("layers").and_then(Value::list) {
            let layers = layers.iter().map(|layer| match layer {
                Value::Map(layer) => {
                    let mut layer = layer.clone();
                    tidied(&mut layer);
                    Value::Map(layer)
                }
                other => other.clone(),
            });
            let layers = Value::List(layers.collect());
            all.set("layers", layers);
        }
        Action { all }
    }

    /// What the file says about it, all of it.
    pub fn all(&self) -> &Map {
        &self.all
    }

    pub fn label(&self) -> Option<&Name> {
        self.all.text("label")
    }

    /// Its own channels, by path. Those of its layers are not among them.
    pub fn channels(&self) -> impl Iterator<Item = (&Name, &Value)> {
        self.all.map("channels").into_iter().flat_map(|all| all.iter())
    }

    pub fn channel(&self, path: &str) -> Option<&Value> {
        self.all.map("channels")?.get(path)
    }

    /// Puts keys in place of the ones of this path, or takes them away.
    pub fn set_channel(&mut self, path: &str, channel: Option<Value>) {
        let mut all = self.all.map("channels").cloned().unwrap_or_default();
        match channel.as_ref().and_then(tidy) {
            Some(channel) => all.set(path, channel),
            None => drop(all.take(path)),
        }
        self.all.set("channels", Value::Map(all));
    }

    /// What lies on top of its channels, from below to above: each adds to them or takes their place, as far as its weight says.
    fn layers(&self) -> impl Iterator<Item = &Map> {
        let all = self.all.get("layers").and_then(Value::list).unwrap_or_default();
        all.iter()
            .filter_map(|l| if let Value::Map(l) = l { Some(l) } else { None })
    }

    /// How much of a change under the layers is still seen on top of them: 0 where one takes the place of all below it.
    pub fn shows_through(&self, path: &str) -> f64 {
        let on = |l: &&Map| l.get("mute") != Some(&Value::Bool(true));
        let replaces = |l: &&Map| l.text("mode").is_some_and(|m| **m == *"replace");
        let has = |l: &&Map| {
            let channels = l.map("channels");
            channels.is_some_and(|c| c.get(path).is_some() || c.get(setting_of(path)).is_some())
        };
        let layers = self.layers().filter(on).filter(replaces).filter(has);
        layers
            .map(|l| 1.0 - l.get("weight").and_then(Value::number).unwrap_or(1.0))
            .product()
    }

    /// All its channels, those of its layers too.
    pub fn every_channel(&self) -> impl Iterator<Item = (&Name, &Value)> {
        let layers = self.layers().filter_map(|l| l.map("channels")).flat_map(|c| c.iter());
        self.channels().chain(layers)
    }

    /// Changes the path or the keys of every channel, those of its layers too. None takes one away.
    pub fn change_channels(&mut self, change: impl Fn(&Name, &Value) -> Option<(Name, Value)>) {
        let one = |group: &mut Map| {
            if let Some(channels) = group.map("channels") {
                let new: Map = channels
                    .iter()
                    .filter_map(|(path, channel)| change(path, channel))
                    .collect();
                group.set("channels", Value::Map(new));
            }
        };
        one(&mut self.all);
        let layers = self.all.get("layers").and_then(Value::list).map(|layers| {
            let layers = layers.iter().map(|layer| match layer {
                Value::Map(layer) => {
                    let mut layer = layer.clone();
                    one(&mut layer);
                    Value::Map(layer)
                }
                other => other.clone(),
            });
            Value::List(layers.collect())
        });
        if let Some(layers) = layers {
            self.all.set("layers", layers);
        }
    }

    /// Puts the channels and layers of another one beside its own.
    pub(crate) fn add(&mut self, other: &Action) {
        if self.label().is_none()
            && let Some(label) = other.all.get("label")
        {
            self.all.set("label", label.clone());
        }
        let mut channels = self.all.map("channels").cloned().unwrap_or_default();
        other
            .channels()
            .for_each(|(path, keys)| channels.set(path, keys.clone()));
        self.all.set("channels", Value::Map(channels));
        let has = |layer: &&Map| layer.map("channels").is_some_and(|c| !c.is_empty());
        let both = self.layers().chain(other.layers()).filter(has);
        let both: Vec<Value> = both.cloned().map(Value::Map).collect();
        if self.layers().chain(other.layers()).next().is_some() {
            self.all.set("layers", Value::List(both.into()));
        }
    }

    /// Nothing in it that changes anything.
    pub fn is_empty(&self) -> bool {
        self.every_channel().next().is_none() && self.all.map("unread").is_none()
    }

    /// The settings it gives values to, each once.
    pub fn settings(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.every_channel().map(|(path, _)| setting_of(path)).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Whether anything in it differs from one frame to another.
    pub fn moves(&self) -> bool {
        self.every_channel().any(|(_, channel)| Channel::read(channel).moves())
    }
}

/// A setting as it is at a frame: what its keys or, without any, what was typed; then its expression, then the modifiers of the
/// channel, then the layers.
pub fn value_at(action: Option<&Action>, setting: &str, typed: &Value, frame: f64, says: Says) -> Value {
    let on = |group: &Map| group.get("mute") != Some(&Value::Bool(true));
    let channel = |path: &str| {
        let channel = action?.channel(path)?;
        if let Value::Map(all) = channel
            && !on(all)
        {
            return None;
        }
        Some(channel)
    };
    let number = |v: &Value| match v {
        Value::Bool(yes) => Some(f64::from(u8::from(*yes))),
        v => v.number(),
    };
    // one number has its channel read below, for its expression comes before the modifiers
    let single = number(typed).is_some();
    let whole = channel(setting).filter(|_| !single);
    let mut now = whole
        .and_then(|c| Channel::read(c).at(frame))
        .unwrap_or_else(|| typed.clone());
    let mut one = |path: &str, now: &Value, part: Option<usize>| -> Option<Value> {
        let under = number(now)?;
        let own = channel(path).filter(|_| part.is_some() || single).map(Channel::read);
        let mut value = under;
        let mut any = false;
        if let Some(own) = own {
            let mut said = |frame: f64, value: f64| says(path, frame, value).unwrap_or(value);
            value = match own.keys().next().map(|k| k.value) {
                Some(Value::Bool(_)) => {
                    let held = own.at(frame).as_ref().and_then(number).unwrap_or(under);
                    said(frame, held)
                }
                None => own.number(0, frame, under, Some(&mut said)),
                Some(key) if key.number().is_some() => own.number(0, frame, under, Some(&mut said)),
                Some(_) => under,
            };
            any = true;
        } else if let Some(said) = says(path, frame, value) {
            value = said;
            any = true;
        }
        for layer in action.into_iter().flat_map(Action::layers).filter(|l| on(l)) {
            let channels = layer.map("channels");
            let above = channels
                .and_then(|c| c.get(path))
                .map(|c| Channel::read(c).number(0, frame, 0.0, None));
            let whole = || {
                let channel = channels?.get(setting).filter(|_| part.is_some())?;
                Some(Channel::read(channel).number(part?, frame, 0.0, None))
            };
            let Some(above) = above.or_else(whole) else { continue };
            let weight = layer.get("weight").and_then(Value::number).unwrap_or(1.0);
            value += weight
                * if layer.text("mode").is_some_and(|m| **m == *"replace") {
                    above - value
                } else {
                    above
                };
            any = true;
        }
        any.then_some(match now {
            Value::Bool(_) => Value::Bool(value != 0.0),
            _ => value.into(),
        })
    };
    if let Value::List(parts) = &now {
        let mut new: Option<Vec<Value>> = None;
        for (i, part) in parts.iter().enumerate().take(PARTS.len()) {
            if let Some(value) = one(&format!("{setting}.{}", PARTS[i]), part, Some(i)) {
                new.get_or_insert_with(|| parts.to_vec())[i] = value;
            }
        }
        if let Some(new) = new {
            now = Value::List(new.into());
        }
    } else if let Some(value) = one(setting, &now, None) {
        now = value;
    }
    now
}

/// What the keys of an action make of a setting, without expressions.
pub fn channel_at(action: &Action, setting: &str, typed: &Value, frame: f64) -> Value {
    value_at(Some(action), setting, typed, frame, &mut |_, _, _| None)
}

/// An object with every setting as it is at a frame.
pub fn object_at<'a>(scene: &Scene, object: &'a Object, frame: f64, says: Says) -> Cow<'a, Object> {
    let driven = scene.driven(object.all());
    if driven.is_empty() {
        return Cow::Borrowed(object);
    }
    let action = object.action().and_then(|a| scene.actions().get(a)).map(|a| &**a);
    let mut now = object.clone();
    for setting in driven {
        if let Some((id, setting)) = constraint_of(setting) {
            let mut all: Vec<Constraint> = now.constraints().collect();
            let Some(c) = all.iter_mut().find(|c| c.id() == id) else {
                continue;
            };
            if let Some(typed) = c.setting(setting).cloned() {
                let path = format!("constraints.{id}.{setting}");
                c.0.set(setting, value_at(action, &path, &typed, frame, says));
                now.set(
                    "constraints",
                    Value::List(all.into_iter().map(|c| Value::Map(c.0)).collect()),
                );
            }
        } else if let Some(typed) = object.setting(setting) {
            now.set(setting, value_at(action, setting, typed, frame, says));
        }
    }
    Cow::Owned(now)
}

/// The same for a node.
pub fn node_at<'a>(scene: &Scene, node: &'a Node, frame: f64, says: Says) -> Cow<'a, Node> {
    let driven = scene.driven(node.all());
    let Some(kind) = scene.kind(node).filter(|_| !driven.is_empty()) else {
        return Cow::Borrowed(node);
    };
    let action = node.action().and_then(|a| scene.actions().get(a)).map(|a| &**a);
    let mut now = node.clone();
    for setting in driven.iter().filter_map(|s| kind.setting(s)) {
        let typed = node.setting(&setting.id).unwrap_or(&setting.default);
        now.set(&setting.id, value_at(action, &setting.id, typed, frame, says));
    }
    Cow::Owned(now)
}

/// The constraint and its setting that a path is for: `constraints.<id>.<setting>`.
pub fn constraint_of(path: &str) -> Option<(&str, &str)> {
    path.strip_prefix("constraints.")?.split_once('.')
}
