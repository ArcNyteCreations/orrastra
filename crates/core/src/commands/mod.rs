// SPDX-License-Identifier: GPL-3.0-or-later
//! The one list of tools. Menus, search, keys, the tool column, scripts and AI are all made from it, so a tool is added
//! here and nowhere else.

mod bevels;
mod bridge;
mod bring;
mod cables;
pub(crate) mod cameras;
mod checks;
mod collections;
mod constraints;
pub(crate) mod copies;
mod curves;
mod custom;
mod cut;
pub(crate) mod drops;
mod expressions;
mod extrude;
mod face_lines;
mod facing;
pub(crate) mod files;
mod fit;
mod frames;
mod groups;
mod hardware;
mod help;
mod hiding;
mod history;
mod keys;
mod kit;
mod layers;
mod lights;
mod lines;
mod loading;
mod matching;
pub(crate) mod material_out;
mod materials;
mod mirrored;
mod model_parts;
mod models;
mod move_faces;
mod move_on_face;
mod naming;
mod nearby;
mod nodes;
mod objects;
mod on_lines;
mod origins;
mod paint;
mod paints;
mod panels;
mod parents;
mod parts;
mod patterns;
mod places;
mod planes;
mod pull;
mod remove_parts;
pub(crate) mod renders;
mod rulers;
mod scripts;
mod sculpts;
mod sections;
mod select;
mod separate;
mod settings;
pub(crate) mod simulations;
mod slots;
mod smoke;
mod step_list;
mod steps;
mod their_materials;
mod their_recipes;
mod tied;
mod tools;
mod towards;
mod view;
mod windows;

pub use bevels::{BEVEL, bevel_of, beveled_by, is_left_over};
pub use curves::{curve_of, read_curve};
pub use custom::custom_values;
pub use expressions::{link, with_ids, with_labels};
pub use files::unused;
pub(crate) use hiding::switched;
pub use layers::{is_off, layers_stay};
pub use mirrored::{Image, MirrorPlane, has_mirrors, mirror_plane};
pub use nearby::nearby;
pub use paints::painted_by;
pub(crate) use parents::hold;
pub(crate) use parts::{HIDE_OTHERS, now as pick_now, start as pick_by, these};
pub use parts::{hidden_as_written, hidden_parts, read_hidden};
pub(crate) use patterns::forget;
pub use patterns::{Repeats, copies_now, repeats};
pub(crate) use places::set_origin;
pub use planes::kept_planes;
pub use pull::{LoopLines, MOST_CUTS, loop_lines};
pub(crate) use rulers::looked_at as rulers_on;
pub(crate) use scripts::takes;
pub use scripts::{EXAMPLES, help};
pub use sculpts::{is_masked, onto_now, onto_what_is_gone, projected_by, sculpted_by, went_onto};
pub use sections::{AXES, HasSections, sections_of};
pub(crate) use select::pick_these;
pub use select::{count_pattern, saved};
pub(crate) use step_list::moved;
pub(crate) use steps::is_shape;
pub use steps::{Adding, adding};
pub(crate) use tied::rides_itself;

use std::collections::HashSet;
use std::sync::{LazyLock, PoisonError, RwLock};

use anyhow::{Result, anyhow, bail};
use orrastra_scene::{Kind, Map, Name, Range, Scene, Setting, Value, new_id};

pub(crate) use settings::set_name;
pub use settings::{STEPS, WhichStep};

use crate::look::Look;
use crate::near::meant;
use crate::python::Host;
use crate::{Desk, Edit, State};

/// One thing a person, a script or an AI can do.
pub struct Command {
    /// What scripts call it. Old names stay where they fit.
    pub id: &'static str,
    pub name: &'static str,
    /// One line for the tooltip.
    pub help: &'static str,
    /// Other words people look for.
    pub words: &'static str,
    /// "Ctrl+Z"; the first is shown.
    pub keys: &'static [&'static str],
    /// The menu it is in; a line is drawn where the number changes. None only for what scripts ask, and
    /// for what writes down the end of long work that another command began.
    pub menu: Option<(&'static str, u8)>,
    /// In the tool column, with this icon.
    pub icon: Option<&'static str>,
    pub at: Where,
    pub inputs: Vec<Setting>,
    /// May take longer than a moment in a huge scene. The others are held to one millisecond by a test.
    pub long: bool,
    /// What becomes of hidden objects when it is asked for in the view.
    pub unseen: Unseen,
    /// Why it can't be used now, in words.
    pub refuses: fn(&State) -> Option<&'static str>,
    pub run: Run,
}

/// What the mouse is over decides which keys count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Anywhere,
    View,
    Nodes,
    /// The render window.
    Render,
}

/// What a command asked for in the view does with picked objects that are hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unseen {
    /// Leaves them alone.
    Left,
    /// The same, and it goes by the active object, so it does nothing when that one is hidden.
    NotActive,
    /// Works on them too: it is about what is hidden or picked.
    Changed,
}

/// What a command does.
#[derive(Clone, Copy)]
pub enum Run {
    /// Changes the state, and depends on nothing but the state and its inputs: it can be written down and done again.
    Change(fn(&mut Edit, &Args) -> Result<()>),
    /// Answers a question of a script.
    Answer(fn(&State, &Args) -> Result<Value>),
    /// The same, for what has to be worked out first. A script waits for it.
    Data(fn(&Desk, &Scene, &Args, &Host) -> Result<Value>),
    /// Finds points, edges and faces by a rule, and has them picked.
    Picks(crate::picks::Rule),
    /// Does something outside the scene: files, scripts, jobs, undo. Never done again by itself.
    Outside(fn(&Desk, &State, &Args) -> Result<()>),
    /// Has the add-on of this id do it.
    Addon(&'static str),
    /// Changes only what this window shows, on the window's own thread.
    Window(fn(&mut Look, &Args)),
}

/// What a command can do at most. What an AI may use goes by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// Only answers.
    Reads,
    /// Changes the scene or what is picked, and undo takes it back.
    Changes,
    /// Changes what the person sees, and nothing else.
    Shows,
    /// What its add-on does, which can be anything the add-on said it uses.
    Addon,
    /// Runs scripts, reads or writes files, takes back steps or ends things. Undo doesn't help.
    Beyond,
}

/// What a command is given, by the names of its inputs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args(pub Map);

impl FromIterator<(Name, Value)> for Args {
    fn from_iter<I: IntoIterator<Item = (Name, Value)>>(all: I) -> Args {
        Args(all.into_iter().collect())
    }
}

/// The inputs that name objects, nodes, collections and materials. A person writes names, everything inside goes by ids.
pub(crate) const OBJECTS: [&str; 5] = ["objects", "among", "object", "to", "before"];
pub(crate) const NODES: [&str; 5] = ["nodes", "node", "source", "target", "after"];
pub(crate) const COLLECTIONS: [&str; 5] = ["collections", "collection", "inside", "from", "above"];
pub(crate) const MATERIALS: [&str; 1] = ["material"];

/// An input that says what a command is done to, or what the new thing is called inside, not how it is done.
pub fn names_things(input: &Setting) -> bool {
    let all = [&OBJECTS[..], &NODES, &COLLECTIONS, &["new"]];
    all.concat().contains(&&*input.id)
}

impl Args {
    pub(crate) fn text(&self, name: &str) -> &str {
        self.0.get(name).and_then(Value::text).unwrap_or_default()
    }

    /// The frame every command can be given: it works on the scene as it is then.
    pub(crate) fn frame(&self) -> Option<f64> {
        self.0.get("frame").and_then(Value::number).filter(|f| f.is_finite())
    }

    /// The same at this frame, unless it says one itself.
    pub(crate) fn at(mut self, frame: Option<f64>) -> Args {
        if let Some(frame) = frame
            && self.frame().is_none()
        {
            self.0.set("frame", frame.into());
        }
        self
    }

    pub(crate) fn number(&self, name: &str) -> f64 {
        self.0.get(name).and_then(Value::number).unwrap_or_default()
    }

    pub(crate) fn is(&self, name: &str) -> bool {
        self.0.get(name) == Some(&Value::Bool(true))
    }

    /// Names separated by commas or in a list. None when the input was left out; an empty list is no names.
    pub(crate) fn given(&self, name: &str) -> Result<Option<Vec<Name>>> {
        let names = match self.0.get(name) {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Text(t)) => t
                .split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(Name::from)
                .collect(),
            Some(Value::List(l)) => {
                let one = |v: &Value| match v {
                    Value::Text(t) => Some(t.clone()),
                    _ => None,
                };
                l.iter()
                    .map(one)
                    .collect::<Option<_>>()
                    .ok_or_else(|| anyhow!("A name is a text"))?
            }
            Some(_) => bail!("Names are a text or a list of texts"),
        };
        Ok(Some(names))
    }

    /// The objects to work on: what is picked when none are named.
    pub(crate) fn objects(&self, state: &State) -> Result<Vec<Name>> {
        Ok(self.given("objects")?.unwrap_or_else(|| state.picked.to_vec()))
    }

    /// The same for nodes.
    fn nodes(&self, state: &State) -> Result<Vec<Name>> {
        Ok(self.given("nodes")?.unwrap_or_else(|| state.nodes.to_vec()))
    }

    /// The same for collections.
    fn collections(&self, state: &State) -> Result<Vec<Name>> {
        Ok(self.given("collections")?.unwrap_or_else(|| state.collections.to_vec()))
    }

    /// The same with ids where names were written, each once.
    fn by_id(mut self, state: &State) -> Result<Args> {
        for input in OBJECTS.iter().chain(&NODES).chain(&COLLECTIONS).chain(&MATERIALS) {
            let one = !["objects", "among", "nodes", "collections"].contains(input);
            let listed = matches!(self.0.get(input), Some(Value::List(_)));
            if one && !listed && self.text(input).is_empty() {
                continue;
            }
            // one name can have a comma in it, and so can the names in a list
            let one = one && !listed;
            let names = if one {
                Some(vec![Name::from(self.text(input))])
            } else {
                self.given(input)?
            };
            let Some(names) = names else { continue };
            let find = match () {
                () if OBJECTS.contains(input) => find_object,
                () if NODES.contains(input) => find_node,
                () if MATERIALS.contains(input) => material,
                () => collection,
            };
            let mut seen = HashSet::new();
            let mut ids = vec![];
            for name in &names {
                let id = find(state, name)?;
                if seen.insert(id.clone()) {
                    ids.push(Value::Text(id));
                }
            }
            let value = if one { ids.remove(0) } else { Value::List(ids.into()) };
            self.0.set(input, value);
        }
        Ok(self)
    }

    fn three(&self, name: &str) -> [f64; 3] {
        self.0.get(name).and_then(Value::numbers).unwrap_or_default()
    }
}

impl Command {
    pub fn does(&self) -> Does {
        match self.run {
            Run::Answer(_) | Run::Data(_) => Does::Reads,
            // a script in the scene is written by one and run by another
            Run::Change(_) if ["keep_script", "remove_script"].contains(&self.id) => Does::Beyond,
            Run::Change(_) | Run::Picks(_) => Does::Changes,
            Run::Window(_) => Does::Shows,
            Run::Addon(_) => Does::Addon,
            // it is worked out beside the scene, and then it changes that as any other
            Run::Outside(_) if drops::drops(self.id) => Does::Changes,
            Run::Outside(_) => Does::Beyond,
        }
    }

    /// The given inputs, checked, with defaults for the rest.
    pub fn fill(&self, args: &Args) -> Result<Args> {
        for (name, _) in args.0.iter() {
            if !self.inputs.iter().any(|i| i.id == *name) && **name != *"frame" {
                let have = self.inputs.iter().map(|i| &*i.id);
                bail!("{} has no input {name}{}", self.name, meant(name, have));
            }
        }
        let fill = |i: &Setting| {
            // what was left out is written down as the default, which need not be a value it takes
            let Some(value) = args.0.get(&i.id).filter(|v| **v != i.default) else {
                return Ok((i.id.clone(), i.default.clone()));
            };
            let free = matches!(i.kind, Kind::Text); // a script may give a list of names, or any value of a setting
            match i.refuses(value).filter(|_| !free) {
                Some(why) => Err(anyhow!(why)),
                None => Ok((i.id.clone(), value.clone())),
            }
        };
        let filled = self.inputs.iter().map(fill).collect::<Result<Args>>()?;
        Ok(filled.at(args.frame()))
    }

    /// The objects it is for when it is asked for in the view, where hidden things and those that can't be picked there are left alone. None: all that is
    /// picked, because all of it shows or the command is about just that. Says why when nothing is left. `here` says what this
    /// one view shows.
    pub fn in_view(&self, state: &State, here: impl Fn(&Name) -> bool) -> Result<Option<Vec<Name>>> {
        let works_on = self.inputs.iter().any(|i| *i.id == *"objects") && self.unseen != Unseen::Changed;
        if !works_on || !matches!(self.run, Run::Change(_)) {
            return Ok(None);
        }
        let scene = &state.scene;
        let shows = |id: &&Name| {
            scene
                .objects()
                .get(id)
                .is_some_and(|o| here(id) && scene.shows(o, "view") && scene.shows(o, "selectable"))
        };
        let shown: Vec<Name> = state.picked.iter().filter(shows).cloned().collect();
        if shown.len() == state.picked.len() {
            return Ok(None);
        }
        let by_active = self.unseen == Unseen::NotActive;
        let hidden = state.active.as_ref().filter(|a| by_active && !shows(a));
        if let Some(hidden) = hidden.or(state.picked.first().filter(|_| shown.is_empty())) {
            let locked = scene
                .objects()
                .get(hidden)
                .is_some_and(|o| here(hidden) && scene.shows(o, "view"));
            let (why, first) = if locked {
                ("can't be picked in the view", "Unlock")
            } else {
                ("is hidden", "Show")
            };
            bail!(
                "{} {}, so {} does nothing here. {} it first, or do it over the scene list",
                scene.label(hidden),
                why,
                self.name.trim_end_matches("..."),
                first
            );
        }
        Ok(Some(shown))
    }

    /// Whether it makes something, which needs ids.
    pub(crate) fn makes(&self) -> bool {
        self.inputs.iter().any(|i| *i.id == *"new")
    }

    /// What was given, with a new id for what it makes unless there is one. Chance is asked here and nowhere else.
    pub fn ready(&self, args: &Args) -> Args {
        let mut args = args.clone();
        if self.makes() && args.text("new").is_empty() {
            args.0.set("new", Value::Text(new_id(chance())));
        }
        args
    }

    /// Everything it runs with: ids for names, and defaults for what was left out.
    pub(crate) fn inputs(&self, state: &State, args: &Args) -> Result<Args> {
        let args = self.fill(args)?.by_id(state)?;
        let named = |n| args.0.get(n).is_some_and(|v| *v != Value::Null);
        match (self.refuses)(state) {
            Some(why)
                if !["object", "objects", "nodes", "node", "group", "collections"]
                    .into_iter()
                    .any(named) =>
            {
                bail!(why)
            }
            _ => Ok(args),
        }
    }
}

/// A number nobody can know before.
pub fn chance() -> u128 {
    let mut chance = [0; 16];
    getrandom::fill(&mut chance).expect("every system we run on has a source of chance");
    u128::from_le_bytes(chance)
}

/// The object with this id, or this name. For scripts also the one that shows this node.
pub(crate) fn find_object(state: &State, name: &Name) -> Result<Name> {
    let scene = &state.scene;
    if let Some((id, _)) = scene.objects().full(name) {
        return Ok(id.clone());
    }
    let mut all = scene.called(name).chain(scene.objects_of(name));
    match (all.next(), all.next()) {
        (Some(id), None) => Ok(id.clone()),
        (Some(_), _) => bail!("Several objects are called {name}. Use the id of the one you mean"),
        _ => bail!(
            "There is no object {name}{}",
            meant(
                name,
                scene
                    .objects()
                    .iter()
                    .take(20_000)
                    .filter_map(|(_, o)| Some(&**o.label()?))
            )
        ),
    }
}

/// The collection with this id, or this name.
fn collection(state: &State, name: &Name) -> Result<Name> {
    let all = state.scene.collections();
    if let Some(id) = all.name(name) {
        return Ok(id.clone());
    }
    let mut called = all.iter().filter(|(_, c)| c.label() == Some(name));
    match (called.next(), called.next()) {
        (Some((id, _)), None) => Ok(id.clone()),
        (Some(_), _) => bail!("Several collections are called {name}. Use the id of the one you mean"),
        _ => {
            let all = all.iter().filter_map(|(_, c)| Some(&**c.label()?));
            bail!("There is no collection {name}{}", meant(name, all))
        }
    }
}

/// The material with this id, or this name.
fn material(state: &State, name: &Name) -> Result<Name> {
    let all = state.scene.materials();
    if let Some(id) = all.name(name) {
        return Ok(id.clone());
    }
    let mut called = all.iter().filter(|(_, m)| m.label() == Some(name));
    match (called.next(), called.next()) {
        (Some((id, _)), None) => Ok(id.clone()),
        (Some(_), _) => bail!("Several materials are called {name}. Use the id of the one you mean"),
        _ => {
            let all = all.iter().filter_map(|(_, m)| Some(&**m.label()?));
            bail!("There is no material {name}{}", meant(name, all))
        }
    }
}

/// The node with this id, or the one an object shows.
pub(crate) fn find_node(state: &State, name: &Name) -> Result<Name> {
    if let Some(id) = state.scene.nodes().name(name) {
        return Ok(id.clone());
    }
    if crate::graph::item(&state.scene, name).is_some() {
        return Ok(name.clone()); // a group, a frame or a note
    }
    let id = find_object(state, name).map_err(|_| anyhow!("There is no node {name}"))?;
    let object = state.scene.objects().get(&id);
    let node = object
        .and_then(|o| o.node())
        .filter(|n| state.scene.nodes().get(n).is_some());
    node.cloned().ok_or_else(|| anyhow!("{name} has no shape, so no node"))
}

pub fn command(id: &str) -> Option<&'static Command> {
    commands().iter().copied().find(|c| c.id == id)
}

/// What to say about a name that no command has.
pub(crate) fn unknown(id: &str) -> anyhow::Error {
    anyhow!("There is no command {id}{}", meant(id, commands().iter().map(|c| c.id)))
}

/// Every tool there is now, those of add-ons last.
pub fn commands() -> &'static [&'static Command] {
    *ALL.read().unwrap_or_else(PoisonError::into_inner)
}

/// The tools that come with Orrastra.
pub(crate) fn own_commands() -> &'static [Command] {
    &OWN
}

/// Takes these in place of the tools add-ons had before. The lists live as long as the app; a new one is only made when the
/// person changes something about add-ons.
pub(crate) fn set_more(more: Vec<&'static Command>) {
    let mut all = ALL.write().unwrap_or_else(PoisonError::into_inner);
    let same = |a: &[&Command]| a.len() == more.len() && a.iter().zip(&more).all(|(a, b)| std::ptr::eq(*a, *b));
    if !same(&all[OWN.len()..]) {
        *all = Box::leak(OWN.iter().chain(more).collect());
    }
}

fn text(id: &str, name: &str, help: &str) -> Setting {
    Setting {
        id: id.into(),
        name: name.into(),
        help: help.into(),
        unit: "".into(),
        kind: Kind::Text,
        default: "".into(),
    }
}

fn three(id: &str, name: &str, unit: &str, usual: f64) -> Setting {
    Setting {
        id: id.into(),
        name: name.into(),
        help: "".into(),
        unit: unit.into(),
        kind: Kind::Numbers(Range {
            min: -1e9,
            max: 1e9,
            usual: Some([-usual, usual]),
            step: 0.01,
            decimals: 3,
            whole: false,
        }),
        default: [0.0; 3].into(),
    }
}

fn number(id: &str, name: &str, help: &str, usual: f64) -> Setting {
    Setting {
        kind: Kind::Number(Range {
            min: -1e9,
            max: 1e9,
            usual: None,
            step: 1.0,
            decimals: 2,
            whole: false,
        }),
        default: usual.into(),
        ..text(id, name, help)
    }
}

fn switch(id: &str, name: &str, help: &str) -> Setting {
    Setting {
        kind: Kind::Switch,
        default: false.into(),
        ..text(id, name, help)
    }
}

/// One of these words; the first when left out.
fn one_of(id: &str, name: &str, help: &str, all: &[&str]) -> Setting {
    Setting {
        kind: Kind::Choice(all.iter().map(|c| Name::from(*c)).collect()),
        default: all[0].into(),
        ..text(id, name, help)
    }
}

/// An input that may stay empty.
fn maybe(input: Setting) -> Setting {
    Setting {
        default: Value::Null,
        ..input
    }
}

fn objects() -> Setting {
    let help = "Names or ids, as a list or with commas between; what is picked when left out";
    maybe(text("objects", "Objects", help))
}

fn nodes() -> Setting {
    let help = "Ids, as a list or with commas between; what is picked in the node editor when left out";
    maybe(text("nodes", "Nodes", help))
}

fn collections() -> Setting {
    let help = "Names or ids, as a list or with commas between; what is picked in the scene list when left out";
    maybe(text("collections", "Collections", help))
}

/// The id of the first thing a command makes; those of the others follow from it. Drawn for whoever leaves it out.
fn new() -> Setting {
    maybe(text("new", "New Id", ""))
}

fn how() -> Setting {
    let help = "New: only these. More: these too. Toggle: turn each one around";
    one_of("how", "How", help, &["new", "more", "toggle"])
}

const ALWAYS: fn(&State) -> Option<&'static str> = |_| None;
const PICKED: fn(&State) -> Option<&'static str> = |s| s.picked.is_empty().then_some("Nothing is picked");
const NODES_PICKED: fn(&State) -> Option<&'static str> =
    |s| s.nodes.is_empty().then_some("No node is picked in the node editor");
const COLLECTION: fn(&State) -> Option<&'static str> = |s| {
    s.collections
        .is_empty()
        .then_some("No collection is picked in the scene list")
};
const TWO: fn(&State) -> Option<&'static str> =
    |s| (s.picked.len() < 2).then_some("Pick two or more objects first; the active one, picked last, stays");

/// A command with nothing special about it, to fill in the rest from.
fn plain(id: &'static str, name: &'static str, menu: (&'static str, u8), help: &'static str, run: Run) -> Command {
    Command {
        id,
        name,
        help,
        words: "",
        keys: &[],
        menu: Some(menu),
        icon: None,
        long: false,
        at: Where::Anywhere,
        inputs: vec![],
        unseen: Unseen::Left,
        refuses: ALWAYS,
        run,
    }
}

static ALL: LazyLock<RwLock<&'static [&'static Command]>> =
    LazyLock::new(|| RwLock::new(Box::leak(OWN.iter().collect())));

static OWN: LazyLock<Vec<Command>> = LazyLock::new(|| {
    [
        files::list(),
        models::list(),
        their_materials::list(),
        material_out::list(),
        model_parts::list(),
        bevels::list(),
        bring::list(),
        matching::list(),
        cameras::list(),
        lights::list(),
        smoke::list(),
        history::list(),
        select::list(),
        parts::list(),
        tools::list(),
        sculpts::list(),
        paints::list(),
        view::list(),
        panels::list(),
        objects::list(),
        separate::list(),
        naming::list(),
        facing::list(),
        places::list(),
        planes::list(),
        loading::list(),
        copies::list(),
        origins::list(),
        drops::list(),
        lines::list(),
        towards::list(),
        parents::list(),
        constraints::list(),
        keys::list(),
        expressions::list(),
        materials::list(),
        cables::list(),
        curves::list(),
        windows::list(),
        paint::list(),
        layers::list(),
        collections::list(),
        hiding::list(),
        nodes::list(),
        step_list::list(),
        steps::list(),
        sections::list(),
        tied::list(),
        cut::list(),
        face_lines::list(),
        hardware::list(),
        kit::list(),
        move_on_face::list(),
        pull::list(),
        extrude::list(),
        bridge::list(),
        patterns::list(),
        on_lines::list(),
        move_faces::list(),
        mirrored::list(),
        remove_parts::list(),
        frames::list(),
        groups::list(),
        custom::list(),
        settings::list(),
        simulations::list(),
        renders::list(),
        slots::list(),
        rulers::list(),
        checks::list(),
        scripts::list(),
        help::list(),
    ]
    .into_iter()
    .flatten()
    .collect()
});
