// SPDX-License-Identifier: GPL-3.0-or-later
//! What is different between two versions of a scene, as data: each setting as it was and as it is, so it can be done and taken
//! back. A journal is made of these.
//!
//! A change is a map with the parts of the file. In "top" and "graph", and in a thing that is in both versions, it has the names
//! that differ:
//!
//! - `[was, is]`: another value
//! - `["+", place, is]`, `["-", place, was]`: only in one of the two, there at this place
//! - `{name: ...}`: the same for what is inside
//!
//! In "nodes", "objects", "actions", "collections" and "materials" a place is the thing's number in the order of the file, and `["~", [was, is], ...]` is one that moved
//! in it. "links" is a list.

use std::collections::HashSet;

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::table::Entry;
use crate::{Action, Collection, Map, Material, Name, Node, Object, Scene, Table, Value, Wire};

/// What an edit changed, noted while it did. Names can be in it twice, and things that are the same again.
#[derive(Clone, Debug, Default)]
pub struct Touched {
    pub(crate) nodes: Vec<Name>,
    pub(crate) objects: Vec<Name>,
    pub(crate) actions: Vec<Name>,
    pub(crate) collections: Vec<Name>,
    pub(crate) materials: Vec<Name>,
    /// By the node they end in, and their number.
    pub(crate) wires: Vec<(Name, u64)>,
}

impl Touched {
    /// Finds it by looking at everything, for two scenes that were not made from one another.
    pub fn between(old: &Scene, new: &Scene) -> Touched {
        fn apart<T>(old: &Table<T>, new: &Table<T>) -> Vec<Name> {
            let same = |a: Option<&Entry<T>>, b: &Entry<T>| a.is_some_and(|a| a.same(b));
            let gone = old.entries().filter(|(n, _)| new.get(n).is_none());
            let other = new.entries().filter(|(n, e)| !same(old.entry(n), e));
            gone.chain(other).map(|(n, _)| n.clone()).collect()
        }
        let (was, is) = (&old.wires.into, &new.wires.into);
        let gone = was.into_iter().filter(|(k, _)| is.get(*k).is_none());
        let other = is.into_iter().filter(|(k, w)| was.get(*k) != Some(w));
        Touched {
            nodes: apart(&old.nodes, &new.nodes),
            objects: apart(&old.objects, &new.objects),
            actions: apart(&old.actions, &new.actions),
            collections: apart(&old.collections, &new.collections),
            materials: apart(&old.materials, &new.materials),
            wires: gone.chain(other).map(|(k, _)| k.clone()).collect(),
        }
    }

    fn add(&mut self, other: &Touched) {
        self.nodes.extend_from_slice(&other.nodes);
        self.objects.extend_from_slice(&other.objects);
        self.actions.extend_from_slice(&other.actions);
        self.collections.extend_from_slice(&other.collections);
        self.materials.extend_from_slice(&other.materials);
        self.wires.extend_from_slice(&other.wires);
    }
}

/// What stands in a table of a scene.
trait Thing: Sized {
    fn all(&self) -> &Map;
    fn of(all: Map) -> Result<Self>;
}

impl Thing for Node {
    fn all(&self) -> &Map {
        self.all()
    }

    fn of(all: Map) -> Result<Node> {
        Node::read(Value::Map(all))
    }
}

impl Thing for Object {
    fn all(&self) -> &Map {
        self.all()
    }

    fn of(all: Map) -> Result<Object> {
        Ok(Object::read(all))
    }
}

impl Thing for Action {
    fn all(&self) -> &Map {
        self.all()
    }

    fn of(all: Map) -> Result<Action> {
        Ok(Action::read(all))
    }
}

impl Thing for Collection {
    fn all(&self) -> &Map {
        self.all()
    }

    fn of(all: Map) -> Result<Collection> {
        Ok(Collection::read(all))
    }
}

impl Thing for Material {
    fn all(&self) -> &Map {
        self.all()
    }

    fn of(all: Map) -> Result<Material> {
        Ok(Material::read(all))
    }
}

impl Scene {
    /// What was touched since this was last asked.
    pub fn take_touched(&mut self) -> Touched {
        self.touched.take().map(|t| *t).unwrap_or_default()
    }

    /// Another scene in place of this one, as a change of it.
    pub fn replaced_by(&self, other: &Scene) -> Scene {
        let mut new = other.clone();
        let mut touched = Touched::between(self, other);
        if let Some(before) = &self.touched {
            touched.add(before);
        }
        new.touched = Some(Box::new(touched));
        new
    }

    /// What makes `new` from this one, and this one from `new`. `touched` says where to look.
    pub fn change_to(&self, new: &Scene, mut touched: Touched) -> Map {
        let mut all = Map::default();
        for (name, was, is) in [("top", &self.top, &new.top), ("graph", &self.graph, &new.graph)] {
            if let Some(change) = between_maps(was, is) {
                all.set(name, change);
            }
        }
        let nodes = between_tables(&self.nodes, &new.nodes, touched.nodes);
        let objects = between_tables(&self.objects, &new.objects, touched.objects);
        let actions = between_tables(&self.actions, &new.actions, touched.actions);
        let collections = between_tables(&self.collections, &new.collections, touched.collections);
        let materials = between_tables(&self.materials, &new.materials, touched.materials);
        let all_tables = [
            ("nodes", nodes),
            ("objects", objects),
            ("actions", actions),
            ("collections", collections),
            ("materials", materials),
        ];
        for (name, some) in all_tables {
            if !some.is_empty() {
                all.set(name, Value::Map(some));
            }
        }
        touched.wires.sort_unstable();
        touched.wires.dedup();
        let mut links = vec![];
        for key in &touched.wires {
            let (was, is) = (self.wires.into.get(key), new.wires.into.get(key));
            if was == is {
                continue;
            }
            let one = |sign, wire: &std::sync::Arc<Wire>| sided(sign, key.1, Value::Map(wire.all.clone()));
            links.extend(was.map(|w| one("-", w)));
            links.extend(is.map(|w| one("+", w)));
        }
        if !links.is_empty() {
            all.set("links", Value::List(links.into()));
        }
        all
    }

    /// The scene after this change, or the one before it. A change that doesn't fit is refused whole.
    pub fn changed_by(&self, change: &Map, forward: bool) -> Result<Scene> {
        let mut scene = self.clone();
        for (part, what) in change.iter() {
            match (&**part, what) {
                ("top", what) => scene.top = put_whole(&self.top, what, forward)?,
                ("graph", what) => {
                    scene.graph = put_whole(&self.graph, what, forward)?;
                    if scene.graph.get("assets") != self.graph.get("assets") {
                        scene.read_assets();
                    }
                }
                ("nodes", Value::Map(what)) => {
                    for (id, change) in what.iter() {
                        let new = put_thing(self.nodes.entry(id), change, forward).with_context(|| id.to_string())?;
                        scene.put_node_at(id, new);
                    }
                }
                ("objects", Value::Map(what)) => {
                    for (id, change) in what.iter() {
                        let new = put_thing(self.objects.entry(id), change, forward).with_context(|| id.to_string())?;
                        scene.put_object_at(id, new);
                    }
                }
                ("actions", Value::Map(what)) => {
                    for (id, change) in what.iter() {
                        let old = self.actions.entry(id);
                        let new = put_thing(old, change, forward).with_context(|| id.to_string())?;
                        scene.actions.put(id, new);
                    }
                }
                ("collections", Value::Map(what)) => {
                    for (id, change) in what.iter() {
                        let old = self.collections.entry(id);
                        let new = put_thing(old, change, forward).with_context(|| id.to_string())?;
                        scene.collections.put(id, new);
                    }
                }
                ("materials", Value::Map(what)) => {
                    for (id, change) in what.iter() {
                        let old = self.materials.entry(id);
                        let new = put_thing(old, change, forward).with_context(|| id.to_string())?;
                        scene.materials.put(id, new);
                    }
                }
                ("links", Value::List(what)) => {
                    let (mut gone, mut new) = (vec![], vec![]);
                    for one in what.iter() {
                        let (sign, number, all) = side(one).ok_or_else(|| anyhow!("a wire is no wire"))?;
                        let Value::Map(all) = all else {
                            bail!("a wire is no wire")
                        };
                        let wire = Wire::read(all.clone()).ok_or_else(|| anyhow!("a wire has no ends"))?;
                        let there = (sign == "+") == forward;
                        if there { &mut new } else { &mut gone }.push((number, wire));
                    }
                    gone.iter().for_each(|(number, wire)| scene.wires.remove(*number, wire));
                    new.into_iter().for_each(|(number, wire)| scene.wires.put(number, wire));
                }
                _ => bail!("{part} is no part of a scene"),
            }
        }
        scene.touched = None;
        scene.new_stamp();
        Ok(scene)
    }

    /// The numbers behind the order of nodes, objects, wires, actions, collections and materials. A file has only the order, and a change names the numbers.
    pub fn numbers(&self) -> Value {
        let mut wires: Vec<u64> = self.wires.into.into_iter().map(|((_, n), _)| *n).collect();
        wires.sort_unstable();
        let [nodes, objects] = [self.nodes.numbers(), self.objects.numbers()];
        let all = [
            nodes,
            objects,
            wires,
            self.actions.numbers(),
            self.collections.numbers(),
            self.materials.numbers(),
        ];
        Value::List(all.iter().map(|all| runs(all)).collect())
    }

    /// Gives what was read from a file the numbers it had when it was written.
    pub fn with_numbers(mut self, numbers: &Value) -> Result<Scene> {
        let all: Vec<_> = numbers
            .list()
            .unwrap_or_default()
            .iter()
            .map(whole)
            .collect::<Option<_>>()
            .unwrap_or_default();
        // a journal from before there were materials has no numbers for them
        let (all, materials) = all.split_at(all.len().min(5));
        let [nodes, objects, wires, actions, collections] = all else {
            bail!("the numbers of its order are missing")
        };
        let materials = materials.first().map(Vec::as_slice).unwrap_or_default();
        ensure!(
            nodes.len() == self.nodes.len()
                && objects.len() == self.objects.len()
                && wires.len() == self.wires.into.len()
                && actions.len() == self.actions.len()
                && collections.len() == self.collections.len()
                && materials.len() == self.materials.len(),
            "the numbers of its order don't fit"
        );
        self.nodes.number(nodes);
        self.objects.number(objects);
        self.actions.number(actions);
        self.collections.number(collections);
        self.materials.number(materials);
        let mut old: Vec<_> = self.wires.into.into_iter().map(|((_, n), w)| (*n, w.clone())).collect();
        old.sort_unstable_by_key(|(n, _)| *n);
        self.wires = Default::default();
        old.into_iter()
            .zip(wires)
            .for_each(|((_, wire), n)| self.wires.put(*n, wire));
        Ok(self)
    }
}

/// Numbers that go up, as a start, a step and a count for each even stretch.
fn runs(all: &[u64]) -> Value {
    let mut out: Vec<Value> = vec![];
    let mut rest = all;
    while let Some(first) = rest.first() {
        let step = rest.get(1).map_or(1, |next| next - first);
        let count = rest.windows(2).take_while(|w| w[1] - w[0] == step).count() + 1;
        out.extend([*first, step, count as u64].map(|n| Value::Int(n as i64)));
        rest = &rest[count..];
    }
    Value::List(out.into())
}

fn whole(runs: &Value) -> Option<Vec<u64>> {
    let all: Vec<u64> = runs.list()?.iter().map(number).collect::<Option<_>>()?;
    let mut out = vec![];
    for run in all.chunks(3) {
        let [first, step, count] = run else { return None };
        // a damaged count would ask for all the memory there is
        if *count > 1 << 32 {
            return None;
        }
        for i in 0..*count {
            out.push(first.checked_add(step.checked_mul(i)?)?);
        }
    }
    Some(out)
}

fn number(value: &Value) -> Option<u64> {
    match value {
        Value::Int(n) => u64::try_from(*n).ok(),
        _ => None,
    }
}

fn sided(sign: &str, place: u64, what: Value) -> Value {
    Value::List([sign.into(), Value::Int(place as i64), what].into())
}

fn side(value: &Value) -> Option<(&str, u64, &Value)> {
    match value.list()? {
        [sign, place, what] => Some((sign.text()?, number(place)?, what)),
        _ => None,
    }
}

fn between_tables<T: Thing>(old: &Table<T>, new: &Table<T>, mut touched: Vec<Name>) -> Map {
    touched.sort_unstable();
    touched.dedup();
    let one = |name: Name| {
        let all = |e: &Entry<T>| Value::Map(e.what.all().clone());
        let change = match (old.entry(&name), new.entry(&name)) {
            (Some(was), Some(is)) if was.same(is) => return None,
            (Some(was), Some(is)) => {
                let inside = between_maps(was.what.all(), is.what.all());
                if was.place == is.place {
                    inside?
                } else {
                    let places = [was.place, is.place].map(|n| Value::Int(n as i64));
                    Value::List(["~".into(), Value::List(places.into()), inside.unwrap_or(Value::Null)].into())
                }
            }
            (Some(was), None) => sided("-", was.place, all(was)),
            (None, Some(is)) => sided("+", is.place, all(is)),
            (None, None) => return None,
        };
        Some((name, change))
    };
    touched.into_iter().filter_map(one).collect()
}

/// A thing as the change leaves it, with its place. None when it is gone.
fn put_thing<T: Thing>(now: Option<&Entry<T>>, change: &Value, forward: bool) -> Result<Option<(u64, T)>> {
    let inside = |now: &Entry<T>, change: &Value| T::of(put_whole(now.what.all(), change, forward)?);
    let there = || now.ok_or_else(|| anyhow!("it is not there"));
    match change {
        Value::Map(_) => {
            let now = there()?;
            Ok(Some((now.place, inside(now, change)?)))
        }
        Value::List(l) if l.len() == 2 => {
            let now = there()?;
            Ok(Some((now.place, inside(now, change)?)))
        }
        Value::List(l) if l.first().and_then(Value::text) == Some("~") => {
            let now = there()?;
            let [_, places, change] = &l[..] else {
                bail!("it can't be read")
            };
            let place = places.list().and_then(|p| number(p.get(usize::from(forward))?));
            let place = place.ok_or_else(|| anyhow!("its place is missing"))?;
            let what = match change {
                Value::Map(_) | Value::List(_) => inside(now, change)?,
                _ => T::of(now.what.all().clone())?,
            };
            Ok(Some((place, what)))
        }
        _ => {
            let (sign, place, all) = side(change).ok_or_else(|| anyhow!("it can't be read"))?;
            let Value::Map(all) = all else {
                bail!("it can't be read")
            };
            let there = (sign == "+") == forward;
            Ok(if there {
                Some((place, T::of(all.clone())?))
            } else {
                None
            })
        }
    }
}

/// The same to the last digit: a minus before a zero counts, because a file shows it.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Real(a), Value::Real(b)) => a.to_bits() == b.to_bits(),
        (Value::List(a), Value::List(b)) => {
            std::ptr::eq(&**a, &**b) || a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same(a, b))
        }
        (Value::Map(a), Value::Map(b)) => {
            a.shares(b) || a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| a.0 == b.0 && same(a.1, b.1))
        }
        _ => a == b,
    }
}

fn between(was: &Value, is: &Value) -> Option<Value> {
    match (was, is) {
        (Value::Map(was), Value::Map(is)) => between_maps(was, is),
        _ if same(was, is) => None,
        _ => Some(Value::List([was.clone(), is.clone()].into())),
    }
}

/// None when they are the same. Also gives back the order of the names, so an undone scene is written just as it was.
fn between_maps(was: &Map, is: &Map) -> Option<Value> {
    if was.shares(is) {
        return None;
    }
    // where each of them stands in the other
    let places = |of: &Map, other: &Map| -> Vec<Option<usize>> {
        let mut next = 0;
        let mut place = |name: &Name| {
            let (at, _) = other.find(name, next)?;
            next = at + 1;
            Some(at)
        };
        of.iter().map(|(name, _)| place(name)).collect()
    };
    let (in_new, in_old) = (places(was, is), places(is, was));
    let in_order = |all: &[Option<usize>]| all.iter().flatten().is_sorted_by(|a, b| a < b);
    let twice = |m: &Map| {
        let mut seen = HashSet::new();
        !m.iter().all(|(n, _)| seen.insert(n))
    };
    if !in_order(&in_new) || !in_order(&in_old) || twice(was) || twice(is) {
        let whole = Value::List([Value::Map(was.clone()), Value::Map(is.clone())].into());
        return (!same(&Value::Map(was.clone()), &Value::Map(is.clone()))).then_some(whole);
    }
    let mut all: Vec<(Name, Value)> = vec![];
    let mut new = is.iter().map(|(_, new)| new);
    let mut passed = 0;
    for (place, ((name, old), at)) in was.iter().zip(in_new).enumerate() {
        let change = match at {
            Some(at) => {
                let new = new.nth(at - passed).expect("it was found there");
                passed = at + 1;
                between(old, new)
            }
            None => Some(sided("-", place as u64, old.clone())),
        };
        all.extend(change.map(|c| (name.clone(), c)));
    }
    for (place, ((name, new), at)) in is.iter().zip(in_old).enumerate() {
        if at.is_none() {
            all.push((name.clone(), sided("+", place as u64, new.clone())));
        }
    }
    (!all.is_empty()).then(|| Value::Map(all.into_iter().collect()))
}

/// The same where the order of the names is another one: then the change has both whole.
fn put_whole(now: &Map, change: &Value, forward: bool) -> Result<Map> {
    match change {
        Value::Map(change) => put_map(now, change, forward),
        Value::List(both) if both.len() == 2 => match &both[usize::from(forward)] {
            Value::Map(all) => Ok(all.clone()),
            _ => bail!("it can't be read"),
        },
        _ => bail!("it can't be read"),
    }
}

fn put_map(now: &Map, change: &Map, forward: bool) -> Result<Map> {
    let mut all: Vec<(Name, Value)> = now.iter().map(|(n, v)| (n.clone(), v.clone())).collect();
    let mut new = vec![];
    for (name, change) in change.iter() {
        let at = all.iter().position(|(n, _)| n == name);
        if let Some((sign, place, what)) = side(change) {
            if let Some(at) = at {
                all.remove(at);
            }
            if (sign == "+") == forward {
                new.push((place, name.clone(), what.clone()));
            }
            continue;
        }
        let old = at.map(|at| &all[at].1);
        let value = match (change, old) {
            (Value::Map(inside), Some(Value::Map(old))) => Value::Map(put_map(old, inside, forward)?),
            (Value::List(both), _) if both.len() == 2 => both[usize::from(forward)].clone(),
            _ => bail!("{name} doesn't fit"),
        };
        match at {
            Some(at) => all[at].1 = value,
            None => all.push((name.clone(), value)),
        }
    }
    new.sort_by_key(|(place, ..)| *place);
    for (place, name, value) in new {
        all.insert(all.len().min(place as usize), (name, value));
    }
    Ok(all.into_iter().collect())
}
