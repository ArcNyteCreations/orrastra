// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing things that have keys. A command works on things as they are at the frame the person is at. Where it changes a number
//! that has keys, a key at that frame holds the new one, so nothing springs back when time goes on.

use anyhow::{Result, anyhow, ensure};
use orrastra_nodes::{Time, at, places};
use orrastra_scene::{
    Action, Channel, Constraint, Map, Matrix, Name, Node, Object, PARTS, Places, Scene, Value, constraint_of,
    setting_of, with_key,
};

use crate::Edit;

/// An object or a node: what has settings, and can have keys.
pub(crate) trait Keyed: Clone + PartialEq {
    fn all(&self) -> &Map;
    /// A setting by its path, also one of a constraint. None when the file says nothing about it.
    fn own(&self, setting: &str) -> Option<Value>;
    /// The same, or how it is when nothing is said.
    fn get(&self, scene: &Scene, setting: &str) -> Option<Value>;
    /// None makes it as usual.
    fn put(&mut self, setting: &str, value: Option<Value>);
    fn put_all(&mut self, name: &str, value: Value);

    fn action(&self) -> Option<&Name> {
        self.all().text("action")
    }
}

impl Keyed for Object {
    fn all(&self) -> &Map {
        self.all()
    }

    fn own(&self, setting: &str) -> Option<Value> {
        match constraint_of(setting) {
            Some((id, setting)) => self.constraints().find(|c| c.id() == id)?.0.get(setting).cloned(),
            None => self.all().get(setting).cloned(),
        }
    }

    fn get(&self, _: &Scene, setting: &str) -> Option<Value> {
        match constraint_of(setting) {
            Some((id, setting)) => self.constraints().find(|c| c.id() == id)?.setting(setting).cloned(),
            None => self.setting(setting).cloned(),
        }
    }

    fn put(&mut self, setting: &str, value: Option<Value>) {
        let Some((id, setting)) = constraint_of(setting) else {
            return self.set(setting, value.unwrap_or(Value::Null));
        };
        let mut all: Vec<Constraint> = self.constraints().collect();
        if let Some(c) = all.iter_mut().find(|c| c.id() == id) {
            match value {
                Some(value) => c.0.set(setting, value),
                None => drop(c.0.take(setting)),
            }
            self.set("constraints", listed(all));
        }
    }

    fn put_all(&mut self, name: &str, value: Value) {
        self.set(name, value);
    }
}

impl Keyed for Node {
    fn all(&self) -> &Map {
        self.all()
    }

    fn own(&self, setting: &str) -> Option<Value> {
        self.setting(setting).cloned()
    }

    fn get(&self, scene: &Scene, setting: &str) -> Option<Value> {
        let usual = || Some(scene.kind(self)?.setting(setting)?.default.clone());
        self.own(setting).or_else(usual)
    }

    fn put(&mut self, setting: &str, value: Option<Value>) {
        match value {
            Some(value) => self.set(setting, value),
            None => {
                let mut all = self.all().map("params").cloned().unwrap_or_default();
                all.take(setting);
                self.set_all("params", Value::Map(all));
            }
        }
    }

    fn put_all(&mut self, name: &str, value: Value) {
        self.set_all(name, value);
    }
}

/// Constraints as an object holds them. None at all are not worth a word.
pub(crate) fn listed(all: Vec<Constraint>) -> Value {
    if all.is_empty() {
        return Value::Null;
    }
    Value::List(all.into_iter().map(|c| Value::Map(c.0)).collect())
}

/// One number of a value, by the end of a channel's path; or all of it.
pub(crate) fn part_of(channel: &str, value: &Value) -> Option<Value> {
    if setting_of(channel) == channel {
        return Some(value.clone());
    }
    let part = channel.rsplit_once('.')?.1;
    value.list()?.get(PARTS.iter().position(|p| *p == part)?).cloned()
}

/// The channels a setting has when each of its numbers has its own.
pub(crate) fn channels_of(setting: &str, value: &Value) -> Vec<String> {
    match value.list() {
        Some(all) if all.len() <= PARTS.len() => (0..all.len()).map(|i| format!("{setting}.{}", PARTS[i])).collect(),
        _ => vec![setting.into()],
    }
}

/// All channels that can say what a setting is: one for all of it, and those of its numbers.
fn paths_of(setting: &str, value: &Value) -> Vec<String> {
    let mut all = channels_of(setting, value);
    if all.first().is_none_or(|first| first != setting) {
        all.insert(0, setting.into());
    }
    all
}

/// What the key at a frame has to hold, for the channel to give `now` there in place of `was`. What modifiers and layers add stays.
/// `shows` is how much of a change of each number the layers let through.
pub(crate) fn key_for(channel: &Value, frame: f64, was: &Value, now: &Value, shows: &[f64]) -> Value {
    let mut plain = Channel::read(channel);
    plain.modifiers.clear();
    under(&plain.at(frame).unwrap_or_else(|| was.clone()), was, now, shows)
}

/// What has to stand below the layers in place of `bare`, for `now` to be seen on top of them in place of `was`.
fn under(bare: &Value, was: &Value, now: &Value, shows: &[f64]) -> Value {
    if let (Some(a), Some(b), Some(c)) = (bare.list(), was.list(), now.list())
        && a.len() == b.len()
        && b.len() == c.len()
    {
        let one = |i: usize| under(&a[i], &b[i], &c[i], shows.get(i..).unwrap_or_default());
        return Value::List((0..a.len()).map(one).collect());
    }
    let shows = shows.first().copied().unwrap_or(1.0);
    match (bare.number(), was.number(), now.number()) {
        (Some(bare), Some(was), Some(now)) if was == now => bare.into(),
        (Some(bare), Some(was), Some(now)) if bare != was || shows != 1.0 => (bare + (now - was) / shows).into(),
        _ => now.clone(),
    }
}

/// The same with another number at the end of a channel's path.
fn with_part(value: &Value, path: &str, part: Value) -> Value {
    let mut all = value.list().unwrap_or_default().to_vec();
    let at = PARTS.iter().position(|p| path.ends_with(p)).unwrap_or(0);
    if let Some(one) = all.get_mut(at) {
        *one = part;
    }
    Value::List(all.into())
}

fn is_mute(channel: &Value) -> bool {
    matches!(channel, Value::Map(all) if all.get("mute") == Some(&Value::Bool(true)))
}

impl Edit {
    /// The moment the person is at.
    pub fn time(&self) -> Time {
        let first = Time::first(&self.state.scene);
        Time {
            frame: self.frame.unwrap_or(first.frame),
            ..first
        }
    }

    pub(crate) fn places(&self) -> Places<'_> {
        places(&self.state.scene, self.time())
    }

    /// What an object goes along with as a child of this one: where its origin stands, and how it is turned and sized.
    pub(crate) fn leads(&self, id: &str) -> Matrix {
        self.places().leads(id).unwrap_or(Matrix::NONE)
    }

    /// The same for this child: a part of the parent's shape, when it goes along with one.
    pub(crate) fn leads_child(&self, child: &Object) -> Matrix {
        self.places().leads_child(child).unwrap_or(Matrix::NONE)
    }

    /// What stands before an object's own place.
    pub(crate) fn held(&self, id: &str) -> Matrix {
        self.places().held(id)
    }

    /// The same with its constraints.
    pub(crate) fn carried(&self, id: &str) -> Matrix {
        self.places().carried(id)
    }

    pub fn world(&self, id: &str) -> Matrix {
        self.places().world(id).unwrap_or(Matrix::NONE)
    }

    pub(crate) fn frame_of(&self, id: &str) -> Matrix {
        self.places().frame(id).unwrap_or(Matrix::NONE)
    }

    /// The object as the scene has it: its keys beside it, not in it.
    pub(crate) fn bare_object(&self, id: &str) -> Result<Object> {
        let object = self.state.scene.objects().get(id);
        Ok(Object::clone(object.ok_or_else(|| anyhow!("There is no object {id}"))?))
    }

    pub(crate) fn bare_node(&self, id: &str) -> Result<Node> {
        let node = self.state.scene.nodes().get(id);
        Ok(Node::clone(node.ok_or_else(|| anyhow!("There is no node {id}"))?))
    }

    pub(crate) fn object_now(&self, id: &str, object: &Object) -> Object {
        let time = self.time();
        (at(time).object)(&self.state.scene, id, object, time).into_owned()
    }

    pub(crate) fn node_now(&self, id: &str, node: &Node) -> Node {
        let time = self.time();
        (at(time).node)(&self.state.scene, id, node, time).into_owned()
    }

    /// Takes what was changed on a thing as it is now into its keys, and leaves the rest of it as it was without them.
    pub(crate) fn set_keys_for<T: Keyed>(&mut self, bare: &T, was: &T, mut now: T) -> T {
        let scene = &self.state.scene;
        let driven: Vec<Name> = scene.driven(bare.all()).into_iter().map(Name::from).collect();
        if driven.is_empty() || now.action() != bare.action() {
            return now;
        }
        let action = bare.action().and_then(|a| Some((a.clone(), scene.actions().get(a)?)));
        let mut keys = action.as_ref().map(|(_, a)| Action::clone(a));
        let frame = self.time().frame;
        let mut changed = false;
        for setting in driven {
            let (Some(before), Some(after)) = (was.get(scene, &setting), now.get(scene, &setting)) else {
                if constraint_of(&setting).is_some()
                    && let Some(keys) = &mut keys
                {
                    // the constraint is gone, and its keys with it
                    keys.change_channels(|path, c| (*setting_of(path) != *setting).then(|| (path.clone(), c.clone())));
                    changed = true;
                }
                continue;
            };
            let typed = bare.get(scene, &setting).unwrap_or(Value::Null);
            if before == after {
                now.put(&setting, bare.own(&setting));
                continue;
            }
            let mut left = after.clone(); // what is typed, where there are no keys
            for path in paths_of(&setting, &after) {
                let (Some(from), Some(to)) = (part_of(&path, &before), part_of(&path, &after)) else {
                    continue;
                };
                let has = bare.all().map("expr").is_some_and(|e| e.get(&path).is_some());
                if has && from != to && self.failed.is_none() {
                    let setting = setting.replace('_', " ");
                    self.failed = Some(format!("{setting} has an expression here. Take it away first"));
                }
                let shows: Vec<f64> = match &action {
                    // one for each number of a setting that has its keys in one channel
                    Some((_, a)) if after.list().is_some() && path == *setting => channels_of(&setting, &after)
                        .iter()
                        .map(|p| a.shows_through(p))
                        .collect(),
                    Some((_, a)) => vec![a.shows_through(&path)],
                    None => vec![],
                };
                let each = |i: usize, v: &Value| v.list().and_then(|l| l.get(i)).unwrap_or(v).clone();
                let covered = |(i, shows): (usize, &f64)| shows.abs() < 1e-6 && each(i, &from) != each(i, &to);
                if shows.iter().enumerate().any(covered) && self.failed.is_none() {
                    self.failed = Some(format!(
                        "A layer takes the place of the {} here. Mute the layer first",
                        setting.replace('_', " ")
                    ));
                }
                let channel = keys
                    .as_ref()
                    .and_then(|a| a.channel(&path))
                    .filter(|c| !is_mute(c))
                    .cloned();
                if channel.is_none() && !has {
                    // what is typed is changed, and the layers stay on top of it
                    let typed = part_of(&path, &typed).map(|typed| under(&typed, &from, &to, &shows));
                    left = match (path == *setting, &left, typed) {
                        (true, Value::List(_), _) | (_, _, None) => left,
                        (true, _, Some(typed)) => typed,
                        (_, _, Some(typed)) => with_part(&left, &path, typed),
                    };
                    continue;
                }
                if let (Some(channel), Some(keys)) = (&channel, &mut keys)
                    && from != to
                {
                    keys.set_channel(
                        &path,
                        Some(with_key(
                            Some(channel),
                            frame,
                            key_for(channel, frame, &from, &to, &shows),
                        )),
                    );
                    changed = true;
                }
                left = match (path == *setting, &left, part_of(&path, &typed)) {
                    (true, ..) => typed.clone(),
                    (_, Value::List(_), Some(typed)) => with_part(&left, &path, typed),
                    _ => left,
                };
            }
            now.put(&setting, if left == typed { bare.own(&setting) } else { Some(left) });
        }
        if let (true, Some((action, _)), Some(keys)) = (changed, action, keys) {
            self.put_action(&action, keys);
        }
        now
    }

    /// Writes keys down. When none are left the record goes, and nothing uses it any more.
    pub(crate) fn put_action(&mut self, id: &str, action: Action) {
        let old = self.state.scene.actions().get(id);
        if old.is_some_and(|old| **old == action) {
            return;
        }
        let old = old.map(|o| Value::Map(o.all().clone()));
        self.bytes += Value::Map(action.all().clone()).added(old.as_ref());
        if !action.is_empty() {
            return self.scene().set_action(id, Some(action));
        }
        let scene = self.scene();
        let objects: Vec<Name> = scene.objects_acting(id).cloned().collect();
        for name in objects {
            let mut object = Object::clone(&scene.objects().get(&name).expect("it uses it").clone());
            object.take("action");
            scene.set_object(&name, object);
        }
        let nodes: Vec<Name> = scene.nodes_acting(id).cloned().collect();
        for name in nodes {
            let mut node = Node::clone(&scene.nodes().get(&name).expect("it uses it").clone());
            node.set_all("action", Value::Null);
            scene.set_node(&name, node);
        }
        scene.set_action(id, None);
    }

    /// Takes away an action that nothing uses any more.
    pub(crate) fn drop_action(&mut self, id: &str) {
        let scene = &self.state.scene;
        let Some(old) = scene.actions().get(id) else { return };
        if scene.objects_acting(id).next().is_none() && scene.nodes_acting(id).next().is_none() {
            self.bytes += Value::Map(old.all().clone()).added(None);
            self.scene().set_action(id, None);
        }
    }

    /// Gives a thing its own copy of the keys it uses. `id` is the thing's.
    pub(crate) fn own_action<T: Keyed>(&mut self, id: &str, thing: &mut T) {
        let action = thing.action().and_then(|a| self.state.scene.actions().get(a)).cloned();
        if let Some(action) = action {
            let new = self.free_action(id);
            self.put_action(&new, Action::clone(&action));
            thing.put_all("action", Value::Text(new));
        }
    }

    pub(crate) fn free_action(&self, id: &str) -> Name {
        let mut new = String::from(id);
        while self.state.scene.actions().get(&new).is_some() {
            new.push('_');
        }
        new.into()
    }

    /// Changes the keys of a thing, which gets a record for them when it has none.
    pub(crate) fn keys_of<T: Keyed>(
        &mut self,
        id: &str,
        thing: &mut T,
        label: &str,
        change: impl FnOnce(&mut Action) -> Result<()>,
    ) -> Result<()> {
        let known = thing
            .action()
            .and_then(|a| Some((a.clone(), Action::clone(self.state.scene.actions().get(a)?))));
        let (name, mut action) = known.unwrap_or_else(|| (self.free_action(id), Action::new(label)));
        change(&mut action)?;
        if thing.action() != Some(&name) {
            ensure!(!action.is_empty(), "{label} has no keys");
            thing.put_all("action", Value::Text(name.clone()));
        }
        self.put_action(&name, action);
        Ok(())
    }
}
