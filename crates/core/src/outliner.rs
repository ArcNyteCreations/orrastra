// SPDX-License-Identifier: GPL-3.0-or-later
//! The scene list: collections, what is in them, and what goes along with what, as rows. A job works it out for each version
//! of the scene and each way of looking at it, so the window only touches the rows it shows.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use orrastra_nodes::{Time, at, places};
use orrastra_scene::{Collection, Name, Object, Scene, Table, Value};

use crate::{Job, State};

/// The rows of the scene list.
#[derive(Clone, Default)]
pub struct Outliner {
    tree: Arc<Tree>,
    pub rows: Arc<[Row]>,
    /// How many objects and lights the filter lets through, and how many there are.
    pub fits: usize,
    pub of: usize,
}

/// One line of the list, whatever is known of it by now: what it says of itself is read from the scene when it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: RowKind,
    /// Its id; for a light its name, for the scene nothing.
    pub id: Name,
    /// The collection this row stands in; nothing for the scene itself.
    pub inside: Name,
    pub depth: u32,
    /// Whether what is in it shows. None when nothing is in it.
    pub open: Option<bool>,
    /// The filter lets it through. Otherwise it is there for something in it.
    pub fits: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RowKind {
    /// The scene itself: everything that is in no collection, and all collections.
    Scene,
    Collection,
    Object,
    /// An object without a shape.
    Empty,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    Kind,
    /// In the order the person gave them.
    ByHand,
}

/// What the list shows, and how.
#[derive(Clone, Default)]
pub struct Filter {
    pub sort: Sort,
    pub query: String,
    /// `leg` and `Leg` are not the same.
    pub case: bool,
    /// The whole name, not a part of it.
    pub exact: bool,
    /// Only these; all when it is empty.
    pub kinds: Vec<RowKind>,
    pub picked: bool,
    pub visible: bool,
    pub selectable: bool,
    pub animated: bool,
    /// Only what is in a collection of this color.
    pub color: Option<Name>,
    /// Everything but that.
    pub not: bool,
    /// Rows that are not as they are at first: objects that are open, collections that are closed.
    pub opened: Arc<HashSet<Name>>,
    pub closed: Arc<HashSet<Name>>,
}

impl Filter {
    /// Whether it leaves anything out.
    pub fn is_on(&self) -> bool {
        !self.query.is_empty() || self.has_states()
    }

    /// Whether it asks for more than a name.
    fn has_states(&self) -> bool {
        self.picked
            || self.visible
            || self.selectable
            || self.animated
            || !self.kinds.is_empty()
            || self.color.is_some()
    }

    /// Lets everything through again. How the list is sorted and what is open stays.
    pub fn clear(&mut self) {
        *self = Filter {
            sort: self.sort,
            case: self.case,
            exact: self.exact,
            opened: self.opened.clone(),
            closed: self.closed.clone(),
            ..Filter::default()
        };
    }

    /// Whether a note has this in it.
    fn noted(&self, note: Option<&Value>) -> bool {
        let note = note.and_then(Value::text).map(|n| n.to_lowercase());
        note.is_some_and(|n| n.contains(&self.query.to_lowercase()))
    }

    fn fits(&self, state: &State, picked: &HashSet<&Name>, line: &Line) -> bool {
        let (scene, id) = (&state.scene, &line.id);
        let object = scene.objects().get(id).filter(|_| line.kind.is_object());
        let states = || {
            let shows = |what| object.is_some_and(|o| scene.shows(o, what));
            let animated = |o: &Object| {
                let node = o.node().and_then(|n| scene.nodes().get(n));
                let driven = |all| !scene.driven(all).is_empty();
                driven(o.all()) || node.is_some_and(|n| driven(n.all()))
            };
            let colored = |color: &Name| {
                let mut line = scene.collection_line(if line.kind == RowKind::Collection {
                    id
                } else {
                    &line.inside
                });
                line.any(|(_, c)| c.color() == Some(color))
            };
            (self.kinds.is_empty() || self.kinds.contains(&line.kind))
                && (!self.picked || object.is_some() && picked.contains(id))
                && (!self.visible || shows("view"))
                && (!self.selectable || shows("selectable"))
                && (!self.animated || object.is_some_and(|o| animated(o)))
                && self.color.as_ref().is_none_or(colored)
        };
        let named = || {
            let label = name_of(scene, line.kind, id);
            let (label, query) = match self.case {
                true => (label.to_string(), self.query.clone()),
                false => (label.to_lowercase(), self.query.to_lowercase()),
            };
            let note = match line.kind {
                RowKind::Collection => scene.collections().get(id).and_then(|c| c.all().get("note")),
                _ => object.and_then(|o| o.all().get("note")),
            };
            match self.exact {
                true => label == query,
                false => label.contains(&query) || self.noted(note),
            }
        };
        line.kind != RowKind::Scene && (self.query.is_empty() || named()) && states() != (self.not && self.has_states())
    }
}

impl RowKind {
    pub fn is_object(self) -> bool {
        matches!(self, RowKind::Object | RowKind::Empty)
    }
}

/// What people call the thing of a row.
fn name_of<'a>(scene: &'a Scene, kind: RowKind, id: &'a Name) -> &'a Name {
    match kind {
        RowKind::Collection => scene.collections().get(id).and_then(|c| c.label()).unwrap_or(id),
        _ => scene.label(id),
    }
}

/// Every row there can be, as if all were open.
#[derive(Default)]
struct Tree {
    sort: Sort,
    lines: Vec<Line>,
    /// What it was made from, to see whether it is still right.
    objects: Table<Object>,
    collections: Vec<(Name, Arc<Collection>)>,
    lights: Vec<Name>,
}

struct Line {
    kind: RowKind,
    id: Name,
    inside: Name,
    depth: u32,
    /// Where the lines of what is in it end.
    end: usize,
    /// The first line of this object. One that is in several collections has several.
    first: bool,
}

impl Outliner {
    /// The list of this state. What did not change is taken from `old`.
    pub fn of(state: &State, old: &Outliner, filter: &Filter, job: &Job) -> Result<Outliner> {
        Outliner::read(state, old, filter, || job.check())
    }

    /// `stop` is asked now and then.
    pub fn read(state: &State, old: &Outliner, filter: &Filter, stop: impl Fn() -> Result<()>) -> Result<Outliner> {
        let tree = match old.tree.still(&state.scene, filter.sort) {
            Some(true) => old.tree.clone(),
            Some(false) => Arc::new(Tree {
                sort: filter.sort,
                lines: old.tree.lines.iter().map(Line::again).collect(),
                objects: state.scene.objects().clone(),
                collections: of_collections(&state.scene),
                lights: old.tree.lights.clone(),
            }),
            None => Arc::new(Tree::of(&state.scene, filter.sort, &stop)?),
        };
        let lines = &tree.lines;
        let things = |l: &Line| l.first && !matches!(l.kind, RowKind::Scene | RowKind::Collection);
        let of = lines.iter().filter(|l| things(l)).count();
        let mut new = Outliner {
            rows: Arc::default(),
            fits: of,
            of,
            tree: tree.clone(),
        };
        // with a filter: how many lines before each one fit
        let mut before = vec![];
        if filter.is_on() {
            let picked = state.picked.iter().collect();
            let mut many = 0;
            new.fits = 0;
            for (i, line) in lines.iter().enumerate() {
                if i % 4096 == 0 {
                    stop()?;
                }
                before.push(many);
                if filter.fits(state, &picked, line) {
                    many += 1;
                    new.fits += usize::from(things(line));
                }
            }
            before.push(many);
        }
        let mut rows = vec![];
        let mut i = 0;
        while let Some(line) = lines.get(i) {
            let mut row = Row {
                kind: line.kind,
                id: line.id.clone(),
                inside: line.inside.clone(),
                depth: line.depth,
                open: None,
                fits: true,
            };
            if filter.is_on() {
                if before[line.end] == before[i] && i > 0 {
                    i = line.end; // nothing here
                    continue;
                }
                row.fits = before[i + 1] > before[i];
                row.open = (before[line.end] > before[i + 1]).then_some(true);
                i += 1;
            } else {
                let open = match line.kind {
                    RowKind::Scene | RowKind::Collection => !filter.closed.contains(&line.id),
                    _ => filter.opened.contains(&line.id),
                };
                row.open = (line.end > i + 1).then_some(open);
                i = if open { i + 1 } else { line.end };
            }
            rows.push(row);
        }
        new.rows = rows.into();
        Ok(new)
    }

    /// Everything that something is in, by whether it is a collection: to open or close all.
    pub fn holders(&self) -> impl Iterator<Item = (RowKind, &Name)> {
        let lines = self.tree.lines.iter().enumerate();
        lines.filter(|(i, l)| l.end > i + 1).map(|(_, l)| (l.kind, &l.id))
    }

    /// The same for all that is under a row.
    pub fn holders_in(&self, kind: RowKind, id: &Name) -> impl Iterator<Item = (RowKind, &Name)> {
        let lines = &self.tree.lines;
        let at = lines.iter().position(|l| l.kind == kind && l.id == *id);
        let all = at.map_or(0..0, |at| at..lines[at].end);
        all.filter(|i| lines[*i].end > i + 1)
            .map(|i| (lines[i].kind, &lines[i].id))
    }
}

/// All objects from the top of the list to its end, each once.
pub(crate) fn objects_in_list(scene: &Scene, sort: Sort) -> Result<Vec<Name>> {
    let lines = Tree::of(scene, sort, &|| Ok(()))?.lines;
    let objects = lines.into_iter().filter(|l| l.first && l.kind.is_object());
    Ok(objects.map(|l| l.id).collect())
}

fn of_objects(scene: &Scene) -> Vec<(Name, Arc<Object>)> {
    let all = scene.objects().iter();
    all.map(|(id, o)| (id.clone(), o.clone())).collect()
}

fn of_collections(scene: &Scene) -> Vec<(Name, Arc<Collection>)> {
    let all = scene.collections().in_order();
    all.into_iter().map(|(id, c)| (id.clone(), c.clone())).collect()
}

pub fn of_lights(scene: &Scene) -> Vec<Name> {
    let lights = scene.top("lighting").and_then(|l| match l {
        Value::Map(l) => l.get("lights")?.list(),
        _ => None,
    });
    let name = |l: &Value| match l {
        Value::Map(l) => Some(l.text("name").cloned().unwrap_or_default()),
        _ => None,
    };
    lights.unwrap_or_default().iter().filter_map(name).collect()
}

impl Line {
    fn again(&self) -> Line {
        Line {
            id: self.id.clone(),
            inside: self.inside.clone(),
            ..*self
        }
    }
}

impl Tree {
    /// Whether it is right for this scene: also what it is made from, or only the lines. A drag changes an object at every
    /// moment, and never where it is in the list.
    fn still(&self, scene: &Scene, sort: Sort) -> Option<bool> {
        let same = sort == self.sort
            && !self.lines.is_empty()
            && self.objects.len() == scene.objects().len()
            && self.collections.len() == scene.collections().len()
            && (sort != Sort::ByHand || self.objects.same_order(scene.objects()));
        if !same || of_lights(scene) != self.lights {
            return None;
        }
        let mut whole = true;
        for ((id, old), (new_id, new)) in self.objects.iter().zip(scene.objects().iter()) {
            if Arc::ptr_eq(old, new) {
                continue;
            }
            whole = false;
            let moved = old.label() != new.label()
                || old.parent() != new.parent()
                || old.node().is_some() != new.node().is_some()
                || !old.collections().eq(new.collections());
            if id != new_id || moved {
                return None;
            }
        }
        for ((id, old), (new_id, new)) in self.collections.iter().zip(scene.collections().in_order()) {
            if id != new_id || old.label() != new.label() || old.parent() != new.parent() {
                return None;
            }
            whole &= Arc::ptr_eq(old, new);
        }
        Some(whole)
    }

    fn of(scene: &Scene, sort: Sort, stop: &impl Fn() -> Result<()>) -> Result<Tree> {
        let objects = of_objects(scene);
        let collections = of_collections(scene);
        let lights = of_lights(scene);
        let numbers: HashMap<&Name, u32> = collections.iter().map(|(id, _)| id).zip(1..).collect();
        let name = |c: u32| {
            c.checked_sub(1)
                .map_or("".into(), |c| collections[c as usize].0.clone())
        };

        let mut order: Vec<(&Name, &Arc<Object>)> = match sort {
            Sort::ByHand => scene.objects().in_order(),
            _ => objects.iter().map(|(id, o)| (id, o)).collect(),
        };
        stop()?;
        if sort != Sort::ByHand {
            let kind = |o: &Object| sort == Sort::Kind && o.node().is_none();
            order.sort_by_cached_key(|(id, o)| (kind(o), natural(o.label().unwrap_or(id))));
        }
        stop()?;
        let place: HashMap<&Name, u32> = order.iter().map(|(id, _)| *id).zip(0..).collect();
        let sets: Vec<Vec<u32>> = order
            .iter()
            .map(|(_, o)| {
                let mut all: Vec<u32> = o
                    .collections()
                    .filter_map(|c| numbers.get(&Name::from(c)).copied())
                    .collect();
                if all.is_empty() {
                    all.push(0); // the scene itself
                }
                all
            })
            .collect();
        // what stands right under what, within a collection
        const NONE: u32 = u32::MAX;
        let mut under: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
        for (i, (_, object)) in order.iter().enumerate() {
            if i % 4096 == 0 {
                stop()?;
            }
            let parent = object.parent().and_then(|p| place.get(p)).copied();
            for set in &sets[i] {
                let here = parent.filter(|p| sets[*p as usize].contains(set));
                under.entry((*set, here.unwrap_or(NONE))).or_default().push(i as u32);
            }
        }
        let mut sub: HashMap<u32, Vec<u32>> = HashMap::new();
        for ((_, collection), i) in collections.iter().zip(1..) {
            let parent = collection.parent().and_then(|p| numbers.get(p)).copied();
            sub.entry(parent.unwrap_or(0)).or_default().push(i);
        }

        enum Next {
            Set(u32),
            One(u32, u32),
            End(usize),
        }
        let mut lines: Vec<Line> = Vec::with_capacity(objects.len() + collections.len() + lights.len() + 1);
        let mut seen = vec![false; order.len()];
        let mut depth = 0;
        let mut next = vec![Next::Set(0)];
        loop {
            let Some(now) = next.pop() else {
                // A broken file can have things that go round in a circle. They are shown too, each once.
                if let Some(set) = sub.keys().min().copied() {
                    let all = sub.remove(&set).unwrap_or_default();
                    next.extend(all.into_iter().rev().map(Next::Set));
                } else if let Some(key) = under.keys().min().copied() {
                    let all = under.remove(&key).unwrap_or_default();
                    next.extend(all.into_iter().rev().map(|o| Next::One(key.0, o)));
                } else {
                    break;
                }
                depth = 1;
                continue;
            };
            let (kind, id, inside, first) = match now {
                Next::End(line) => {
                    lines[line].end = lines.len();
                    depth -= 1;
                    continue;
                }
                Next::Set(0) => (RowKind::Scene, "".into(), "".into(), true),
                Next::Set(set) => {
                    let (id, c) = &collections[set as usize - 1];
                    let parent = c.parent().filter(|p| numbers.contains_key(p));
                    (
                        RowKind::Collection,
                        id.clone(),
                        parent.cloned().unwrap_or_default(),
                        true,
                    )
                }
                Next::One(set, i) => {
                    let (id, object) = order[i as usize];
                    let kind = match object.node() {
                        Some(_) => RowKind::Object,
                        None => RowKind::Empty,
                    };
                    let first = !std::mem::replace(&mut seen[i as usize], true);
                    (kind, id.clone(), name(set), first)
                }
            };
            next.push(Next::End(lines.len()));
            lines.push(Line {
                kind,
                id,
                inside,
                depth,
                end: 0,
                first,
            });
            depth += 1;
            let (set, parent) = match now {
                Next::One(set, i) => (set, i),
                Next::Set(set) => (set, NONE),
                Next::End(_) => continue,
            };
            let all = under.remove(&(set, parent)).unwrap_or_default();
            next.extend(all.into_iter().rev().map(|o| Next::One(set, o)));
            if parent == NONE {
                let all = sub.remove(&set).unwrap_or_default();
                next.extend(all.into_iter().rev().map(Next::Set));
            }
        }
        for light in &lights {
            lines.push(Line {
                kind: RowKind::Light,
                id: light.clone(),
                inside: "".into(),
                depth: 1,
                end: lines.len() + 1,
                first: true,
            });
        }
        lines[0].end = lines.len(); // all of it is in the scene
        Ok(Tree {
            sort,
            lines,
            objects: scene.objects().clone(),
            collections,
            lights,
        })
    }
}

/// Why something can't be seen in the view.
#[derive(Clone, Debug, PartialEq)]
pub enum Hides {
    /// Its own eye is closed.
    Hidden,
    /// It is switched off in viewports.
    Disabled,
    /// None of its collections shows it. Named is what hides it in the first: hidden, switched off or excluded.
    Collection(Name, &'static str),
    /// Its scale is zero, or that of something it goes along with.
    Flat,
}

impl std::fmt::Display for Hides {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Hides::Hidden => write!(f, "It is hidden"),
            Hides::Disabled => write!(f, "It is disabled in viewports"),
            Hides::Collection(name, how) => write!(f, "Its collection {name} is {how}"),
            Hides::Flat => write!(f, "Its scale is zero"),
        }
    }
}

/// Every reason why an object is not seen in the view at this moment, the first to put right first.
pub fn hidden_by(scene: &Scene, time: Time, id: &Name) -> Vec<Hides> {
    let Some(object) = scene.objects().get(id) else {
        return vec![];
    };
    let object = (at(time).object)(scene, id, object, time);
    let mut all = vec![];
    if !object.is("view") {
        all.push(Hides::Hidden);
    }
    if !object.is("viewport") {
        all.push(Hides::Disabled);
    }
    let hides = |c: &str| {
        let line = scene.collection_line(c).find(|(_, c)| !c.lets("view"));
        line.map(|(id, c)| {
            let how = match () {
                () if !c.is("include") => "excluded",
                () if !c.is("viewport") => "disabled in viewports",
                () => "hidden",
            };
            Hides::Collection(c.label().unwrap_or(id).clone(), how)
        })
    };
    let mut sets = object.collections().filter(|c| scene.collections().get(c).is_some());
    if let Some(first) = sets.next().and_then(hides)
        && sets.all(|c| hides(c).is_some())
    {
        all.push(first);
    }
    if places(scene, time).world(id).is_some_and(|w| w.back().is_none()) {
        all.push(Hides::Flat);
    }
    all
}

/// Sorts `bolt2` before `bolt10`, and `Leg` beside `leg`.
fn natural(name: &str) -> Vec<(u64, String)> {
    let mut all = vec![];
    let mut rest = name;
    while !rest.is_empty() {
        let words = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        let digits = rest[words..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(rest.len(), |n| words + n);
        let number = rest[words..digits].parse().unwrap_or(u64::MAX);
        all.push((0, rest[..words].to_lowercase()));
        all.push((number, String::new()));
        rest = &rest[digits..];
    }
    all.push((0, name.to_owned())); // so the order is always the same
    all
}
