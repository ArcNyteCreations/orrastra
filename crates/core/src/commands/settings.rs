// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing settings: of one thing or many, one number of several, to a value or by one. One ask is one step to undo.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_scene::{
    DIMENSIONS, Kind, Name, Node, NodeKind, Object, Range, Scene, Setting, Value, color_settings, constraint_of,
    material_setting, neat, object_setting, object_settings, on_top_setting, unit_settings,
};

use super::expressions::is_said;
use super::{Args, Command, Run, maybe, objects, one_of, plain, switch, text};
use crate::edit::checked;
use crate::keyed::Keyed;
use crate::near::meant;
use crate::{Edit, State};

/// Steps of a shape that count as an object's own, for whoever changes many objects at once.
pub const STEPS: usize = 24;

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    let which = |of: Setting, more: Vec<Setting>| {
        let own = [
            of,
            text(
                "param",
                "Setting",
                "One, one number of it such as location.x, or a list of them",
            ),
            text("value", "Value", "One for all, or a list with one for each setting"),
            one_of(
                "how",
                "How",
                "Set: to this value. Add, times: by it. Default: back to the default",
                &["set", "add", "times", "default"],
            ),
            switch("override", "Also When Locked", ""),
        ];
        own.into_iter().chain(more).collect()
    };
    let alike = || Setting {
        help: "Other objects whose shapes have the same step: it changes in them too".into(),
        ..objects()
    };
    let locks = |of: Setting, more: Vec<Setting>| {
        let on = Setting {
            default: true.into(),
            ..switch("on", "Locked", "Off unlocks it")
        };
        let own = [of, text("param", "Setting", "One, or a list of them"), on];
        own.into_iter().chain(more).collect()
    };
    let units = unit_settings().iter().map(|s| maybe(s.clone())).collect();
    vec![
        Command {
            words: "object value property",
            inputs: which(text("object", "Object", "One, or a list of them"), vec![]),
            ..plain(
                "set_object_param",
                "Set a Setting...",
                ("Object", 7),
                "Change a setting of objects",
                change(set_objects),
            )
        },
        Command {
            words: "node value",
            inputs: which(text("node", "Node", "The node, by its id"), vec![alike()]),
            ..plain(
                "set_node_param",
                "Set a Setting...",
                ("Node", 0),
                "Change a setting of a node",
                change(set_nodes),
            )
        },
        Command {
            words: "unlock protect freeze",
            inputs: locks(text("object", "Object", "One, or a list of them"), vec![]),
            ..plain(
                "lock_object_param",
                "Lock a Setting...",
                ("Object", 7),
                "Keep a setting of objects as it is until it is unlocked",
                change(|e, a| {
                    let (all, on) = (params(a)?, a.is("on"));
                    for param in &all {
                        known(object_setting(param), param)?;
                    }
                    let ids = owners(a, "object")?;
                    ids.iter().try_for_each(|id| e.object(id).map(|_| ()))?;
                    e.change_objects(&ids, |old| {
                        let mut new = old.clone();
                        all.iter().for_each(|param| new.lock(param, on));
                        Some(new)
                    });
                    Ok(())
                }),
            )
        },
        Command {
            words: "unlock protect freeze",
            inputs: locks(text("node", "Node", "The node, by its id"), vec![alike()]),
            ..plain(
                "lock_node_param",
                "Lock a Setting...",
                ("Node", 0),
                "Keep a setting of a node as it is until it is unlocked",
                change(|e, a| {
                    for id in alike_nodes(e, a)?.0 {
                        let mut node = e.node(&id)?;
                        for param in params(a)? {
                            let known = e.state.scene.kind(&node).and_then(|k| k.setting(&param));
                            ensure!(known.is_some(), "There is no setting {param}");
                            node.lock(&param, a.is("on"));
                        }
                        e.put_node(&id, node);
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "meters centimeters millimeters inches feet degrees metric imperial scale length",
            inputs: units,
            ..plain(
                "set_units",
                "Units...",
                ("Edit", 8),
                "What lengths and angles are shown and typed in. Nothing changes its size",
                change(|e, a| set_own(e, a, unit_settings())),
            )
        },
        Command {
            words: "view transform agx aces standard exposure white balance temperature look contrast gamma dither tone",
            inputs: color_settings().iter().map(|s| maybe(s.clone())).collect(),
            ..plain(
                "set_colors",
                "Color Management...",
                ("Edit", 8),
                "How light becomes the colors of a screen, in pictures the picture engine makes",
                change(|e, a| set_own(e, a, color_settings())),
            )
        },
    ]
}

/// Changes those of the scene's own settings that were given.
fn set_own(e: &mut Edit, a: &Args, all: &[Setting]) -> Result<()> {
    for s in all {
        if let Some(value) = a.0.get(&s.id).filter(|v| **v != Value::Null) {
            let value = checked(s, value.clone())?;
            if e.state.scene.own_setting(s) != value {
                e.scene().set_own_setting(&s.id, value);
            }
        }
    }
    Ok(())
}

fn known<'a>(setting: Option<&'a Setting>, param: &str) -> Result<&'a Setting> {
    setting.ok_or_else(|| {
        let all = object_settings().flat_map(|(_, all)| all.iter().map(|s| &*s.id));
        anyhow!("There is no setting {param}{}", meant(param, all))
    })
}

/// What is said about a setting of an object, or of one of its constraints.
pub(super) fn described(object: &Object, setting: &str) -> Option<&'static Setting> {
    match constraint_of(setting) {
        Some((id, setting)) => object.constraints().find(|c| c.id() == id)?.kind()?.setting(setting),
        None => object_setting(setting),
    }
}

/// The setting a script means, and which number of it: `location.x`, `constraints.<id>.offset.x`.
pub(super) fn split(param: &str) -> (&str, Option<&str>) {
    // those of materials have a point in their names
    if material_setting(param).or_else(|| on_top_setting(param)).is_some() {
        return (param, None);
    }
    if let Some((setting, _)) = param.rsplit_once('.')
        && material_setting(setting).is_some()
    {
        return (setting, Some(param));
    }
    let own = constraint_of(param).map_or(param, |(_, own)| own);
    match own.split_once('.') {
        Some((setting, _)) => (&param[..param.len() - own.len() + setting.len()], Some(own)),
        None => (param, None),
    }
}

/// What a step of undo is called that changed a setting: "Set Radius", "Lock Location of 3 objects".
pub(crate) fn set_name(command: &Command, args: &Args, before: &State) -> Option<String> {
    let verb = match command.id {
        "set_object_param" | "set_node_param" | "set_material_param" => "Set",
        "lock_object_param" | "lock_node_param" if args.is("on") => "Lock",
        "lock_object_param" | "lock_node_param" => "Unlock",
        _ => return None,
    };
    let mut all = params(args).ok()?;
    all.iter_mut().for_each(|p| *p = split(p).0.into());
    all.dedup();
    let name = match &all[..] {
        [one] if **one == *DIMENSIONS.id => DIMENSIONS.name.to_string(),
        [one] if **one == *"label" => "Name".into(),
        [one] => {
            let node = before.scene.nodes().get(args.text("node"));
            let object = || before.scene.objects().get(args.text("object"));
            let setting = match node {
                Some(node) => before.scene.kind(node)?.setting(one),
                None if command.id == "set_material_param" => material_setting(one).or_else(|| on_top_setting(one)),
                None => object_setting(one).or_else(|| described(object()?, one)),
            };
            setting?.name.to_string()
        }
        many => format!("{} settings", many.len()),
    };
    let input = if args.0.get("object").is_some() {
        "object"
    } else {
        "objects"
    };
    let many = args.0.get(input).and_then(Value::list).map_or(1, <[_]>::len);
    let of = if many > 1 {
        format!(" of {many} objects")
    } else {
        String::new()
    };
    Some(format!("{verb} {name}{of}"))
}

/// The input that names what the settings are of: one, or a list.
pub(super) fn owners(args: &Args, input: &str) -> Result<Vec<Name>> {
    let all = match args.0.get(input) {
        Some(Value::Text(one)) if !one.is_empty() => vec![one.clone()],
        Some(Value::List(_)) => args.given(input)?.unwrap_or_default(),
        _ => vec![],
    };
    ensure!(!all.is_empty(), "Whose setting? Name an {input}");
    Ok(all)
}

pub(super) fn params(args: &Args) -> Result<Vec<Name>> {
    let all = args.given("param")?.unwrap_or_default();
    ensure!(!all.is_empty(), "Which setting?");
    Ok(all)
}

/// What to do with one setting.
pub(super) struct Task {
    setting: Name,
    /// One number or switch of several.
    channel: Option<Name>,
    how: How,
}

pub(super) enum How {
    To(Value),
    Add(f64),
    Times(f64),
    Default,
}

impl Task {
    /// Whether it changes more than the object itself: what finds it, or where its origin and its children are.
    fn reaches(&self) -> bool {
        let reaching = ["label", "parent", "parent_takes", "origin", "origin_rotation"];
        reaching.contains(&&*self.setting) || constraint_of(&self.setting).is_some()
    }

    fn of_one(param: &str, how: How) -> Task {
        let (setting, channel) = split(param);
        Task {
            setting: setting.into(),
            channel: channel.map(Name::from),
            how,
        }
    }

    pub fn setting(&self) -> &str {
        &self.setting
    }

    pub fn is_default(&self) -> bool {
        matches!(self.how, How::Default)
    }

    /// What it is set to, whatever that is now.
    pub fn to<'a>(&'a self, s: &'a Setting) -> Option<&'a Value> {
        match &self.how {
            How::To(value) => Some(value),
            How::Default => Some(&s.default),
            How::Add(_) | How::Times(_) => None,
        }
    }

    pub fn all(args: &Args) -> Result<Vec<Task>> {
        let (params, value) = (params(args)?, args.0.get("value").unwrap_or(&Value::Null));
        let how = args.text("how");
        let each = value.list().filter(|l| params.len() > 1 && l.len() == params.len());
        let one = |(i, param): (usize, &Name)| {
            let value = each.map_or(value, |l| &l[i]);
            let by = || value.number().ok_or_else(|| anyhow!("Add and times take a number"));
            let how = match how {
                "add" => How::Add(by()?),
                "times" => How::Times(by()?),
                "default" => How::Default,
                _ => How::To(value.clone()),
            };
            Ok(Task::of_one(param, how))
        };
        params.iter().enumerate().map(one).collect()
    }

    /// The new value of the whole setting, and whether it stopped at a limit.
    pub fn of(&self, s: &Setting, now: &Value) -> Result<(Value, bool)> {
        let range = match &s.kind {
            Kind::Number(r) | Kind::Numbers(r) | Kind::Color(r) => Some(r),
            _ => None,
        };
        let mut stopped = false;
        let mut one = |now: &Value, default: &Value| -> Result<Value> {
            let to = match &self.how {
                How::To(value) => return Ok(value.clone()),
                How::Default => return Ok(default.clone()),
                How::Add(by) => now.number().map(|x| tidy(x + by)),
                How::Times(by) => now.number().map(|x| tidy(x * by)),
            };
            let (Some(to), Some(range)) = (to, range) else {
                bail!("{} is no number", s.name);
            };
            let (to, at_end) = fit(range, to);
            stopped |= at_end;
            Ok(to.into())
        };
        let new = match (&self.channel, now.list()) {
            (None, Some(all)) if matches!(self.how, How::Add(_) | How::Times(_)) => {
                let each = all.iter().map(|v| one(v, &Value::Null)).collect::<Result<Vec<_>>>()?;
                Value::List(each.into())
            }
            (None, _) => one(now, &s.default)?,
            (Some(channel), Some(all)) => {
                let i = (0..all.len()).find(|i| s.channel(*i) == *channel);
                let i = i.ok_or_else(|| anyhow!("{} has no part {channel}", s.name))?;
                let default = s.default.list().and_then(|l| l.get(i)).unwrap_or(&Value::Null);
                let mut all = all.to_vec();
                all[i] = one(&all[i], default)?;
                Value::List(all.into())
            }
            (Some(channel), None) => bail!("{} has no part {channel}", s.name),
        };
        Ok((checked(s, new)?, stopped))
    }
}

/// The nearest the range allows, and whether that is somewhere else.
fn fit(range: &Range, x: f64) -> (f64, bool) {
    let x = if range.whole { x.round() } else { x };
    let to = x.clamp(range.min, range.max);
    (to, to != x)
}

/// Without the dust of adding: 0.1 and 0.2 are 0.3. All other digits stay.
fn tidy(x: f64) -> f64 {
    let near = neat(x);
    if (near - x).abs() <= 4.0 * f64::EPSILON * x.abs() {
        near
    } else {
        x
    }
}

/// Counts what came of changing many, to say it.
#[derive(Default)]
pub(super) struct Count {
    all: usize,
    stopped: usize,
    /// Those that didn't take all of it, and why the first didn't.
    left: usize,
    why: Option<anyhow::Error>,
    any: bool,
}

impl Count {
    /// Does each task by itself: what is locked doesn't keep the others from changing.
    pub fn each(&mut self, tasks: &[Task], mut one: impl FnMut(&Task) -> Result<bool>) {
        let (mut stopped, mut left) = (false, false);
        for task in tasks {
            match one(task) {
                Ok(at_end) => (self.any, stopped) = (true, stopped | at_end),
                Err(e) => {
                    left = true;
                    self.why.get_or_insert(e);
                }
            }
        }
        self.all += 1;
        self.stopped += usize::from(stopped);
        self.left += usize::from(left);
    }

    pub fn say(self, edit: &mut Edit) -> Result<()> {
        let all = self.all;
        match self.why {
            // one thing takes all of it or nothing
            Some(why) if !self.any || all == 1 => return Err(why),
            Some(why) => edit.say(format!("{} of {all} stay as they were. {why:#}", self.left)),
            None if self.stopped > 0 && all > 1 => edit.say(format!("{} of {all} stopped at a limit", self.stopped)),
            None => {}
        }
        Ok(())
    }
}

/// When an object takes it. What writes other numbers anew comes first, so that those that are given with it stay.
fn turn(task: &Task) -> u8 {
    match (&*task.setting, &task.how) {
        // it keeps how the object stands, so that has to be back to the default before
        ("rotation_mode", How::Default) => 2,
        ("rotation_mode" | "parent" | "parent_takes" | "origin" | "origin_rotation", _) => 0,
        (setting, _) if *setting == *DIMENSIONS.id => 2,
        _ => 1,
    }
}

fn set_objects(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut tasks = Task::all(args)?;
    tasks.sort_by_key(turn);
    let (ids, over) = (owners(args, "object")?, args.is("override"));
    let mut count = Count::default();
    if tasks.iter().any(Task::reaches) {
        for id in ids {
            count.each(&tasks, |task| set_reaching(edit, &id, task, over));
        }
        return count.say(edit);
    }
    // all in one go: there can be very many
    let scene = edit.state.scene.clone();
    let mut known = HashSet::new();
    let ids: Vec<Name> = ids.into_iter().filter(|id| known.insert(id.clone())).collect();
    for id in ids.iter().filter(|id| scene.objects().get(id).is_none()) {
        count.each(&tasks[..1], |_| Err(anyhow!("There is no object {id}")));
    }
    let count = RefCell::new(count);
    edit.change_objects(&ids, |old| {
        let mut new = old.clone();
        count
            .borrow_mut()
            .each(&tasks, |task| set_object(&scene, &mut new, task, over));
        Some(new)
    });
    count.into_inner().say(edit)
}

/// Gives one thing one value, by the same door as every other change: checked, and into a key where the setting has some.
pub(super) fn give(edit: &mut Edit, of_node: bool, id: &Name, param: &str, value: Value, over: bool) -> Result<()> {
    let task = Task::of_one(param, How::To(value));
    if of_node {
        let mut node = edit.node(id)?;
        let old = node.clone();
        set_node(edit.state.scene.kind(&node), &mut node, &task, over)?;
        guess_colors(edit, &old, &mut node);
        edit.put_node(id, node);
    } else {
        set_reaching(edit, id, &task, over)?;
    }
    Ok(())
}

/// Changes a setting that others hang on, or any other. Whether it stopped at a limit.
fn set_reaching(edit: &mut Edit, id: &Name, task: &Task, over: bool) -> Result<bool> {
    let mut object = edit.object(id)?;
    if !task.reaches() {
        let stopped = set_object(&edit.state.scene, &mut object, task, over)?;
        edit.put_object(id, object);
        return Ok(stopped);
    }
    let setting = &*task.setting;
    if setting == "label" {
        let How::To(value) = &task.how else {
            bail!("A name is a text")
        };
        super::objects::set(edit, id, "label", value.clone())?;
        return Ok(false);
    }
    let s = known(described(&object, setting), setting)?;
    free(
        &edit.label(id),
        &s.name,
        object.locked(setting) && !over,
        is_said(object.all(), s, setting, task.channel.as_deref()),
    )?;
    let now = Keyed::get(&object, &edit.state.scene, setting).unwrap_or_else(|| s.default.clone());
    let (new, stopped) = task.of(s, &now)?;
    if new != now {
        super::objects::set(edit, id, setting, new)?;
    }
    Ok(stopped)
}

/// Changes a setting that is the object's alone. Whether it stopped at a limit.
fn set_object(scene: &Scene, object: &mut Object, task: &Task, over: bool) -> Result<bool> {
    let sizes = *task.setting == *DIMENSIONS.id;
    let setting = if sizes { "scale" } else { &*task.setting };
    let s = known(object_setting(setting), setting)?;
    let label = object.label().map_or("This object", |l| l).to_owned();
    free(
        &label,
        &s.name,
        object.locked(setting) && !over,
        is_said(object.all(), s, setting, task.channel.as_deref()),
    )?;
    if sizes {
        return set_size(scene, &label, object, task);
    }
    let now = object.setting(setting).unwrap_or(&s.default);
    let (new, stopped) = task.of(s, now)?;
    if new == *now {
        return Ok(stopped);
    }
    if setting == "rotation_mode" {
        super::objects::set_mode(scene, object, new)?;
    } else {
        object.set(setting, new);
    }
    Ok(stopped)
}

pub(super) fn free(whose: &str, name: &str, locked: bool, driven: bool) -> Result<()> {
    ensure!(!locked, "{name} of {whose} is locked. Right-click it to unlock it");
    ensure!(!driven, "{name} of {whose} has an expression. Take it away first");
    Ok(())
}

/// Makes an object this big by its scale.
fn set_size(scene: &Scene, label: &str, object: &mut Object, task: &Task) -> Result<bool> {
    ensure!(
        !matches!(task.how, How::Default),
        "Dimensions have no default. Reset the scale instead"
    );
    let now = scene.dimensions(object);
    let now = now.ok_or_else(|| anyhow!("How big {label} is isn't known, so it can't be typed yet"))?;
    let (new, stopped) = task.of(&DIMENSIONS, &now.into())?;
    let new = new.numbers::<3>().unwrap_or(now);
    let mut scale = object.transform().scale;
    for i in 0..3 {
        if new[i] == now[i] {
            continue;
        }
        ensure!(
            now[i] > 0.0,
            "{label} is flat this way, so no scale makes it bigger. Set its scale first"
        );
        scale[i] = neat(scale[i] * new[i] / now[i]);
    }
    object.set("scale", scale.into());
    Ok(stopped)
}

fn set_nodes(edit: &mut Edit, args: &Args) -> Result<()> {
    let tasks = Task::all(args)?;
    let mut count = Count::default();
    let (all, without) = alike_nodes(edit, args)?;
    for id in all {
        let mut node = edit.node(&id)?;
        let (kind, old) = (edit.state.scene.kind(&node), node.clone());
        count.each(&tasks, |task| set_node(kind, &mut node, task, args.is("override")));
        guess_colors(edit, &old, &mut node);
        super::tied::by_name(edit, &old, &mut node)?;
        edit.put_node(&id, node);
        super::tied::ends(edit, &id)?;
    }
    count.say(edit)?;
    if without > 0 && edit.said.is_none() {
        let picked = args.given("objects")?.map_or(0, |o| o.len());
        let have = if without == 1 { "has" } else { "have" };
        edit.say(format!("{without} of {picked} {have} no such step"));
    }
    Ok(())
}

/// Whether another picture holds colors or numbers goes by its name, as long as nobody chose otherwise for the one before.
fn guess_colors(edit: &mut Edit, old: &Node, node: &mut Node) {
    let read = |node: &Node, id: &str| {
        let own = node.setting(id).and_then(|v| v.text().map(|t| t.to_string()));
        own.unwrap_or_default()
    };
    let (was, new) = (read(old, "image"), read(node, "image"));
    let says = |file: &str| says_data(file).map_or("colour", |_| "data");
    let holds = read(node, "holds");
    let is_guess = holds.is_empty() || holds == says(&was);
    if &*node.kind != "value_image" || new == was || new.is_empty() || !is_guess || holds != read(old, "holds") {
        return;
    }
    if says(&new) != says(&was) {
        node.set("holds", says(&new).into());
    }
    if let Some(word) = says_data(&new) {
        edit.say(format!(
            "Its name says {word}, so it is read as numbers and not as colors. Color Space changes that"
        ));
    }
}

/// The word in the name of a picture's file by which it holds numbers: a normal, roughness or height map, or a mask. The last word that
/// tells something counts, so `Metal046B_2K-JPG_Color.jpg` holds colors.
fn says_data(file: &str) -> Option<String> {
    const COLORS: [&str; 9] = [
        "albedo",
        "basecolor",
        "basecolour",
        "col",
        "color",
        "colour",
        "diff",
        "diffuse",
        "emission",
    ];
    const NUMBERS: [&str; 24] = [
        "ao",
        "bump",
        "bumpmap",
        "ddn",
        "disp",
        "displacement",
        "glossiness",
        "height",
        "heightmap",
        "metallic",
        "metalness",
        "metalrough",
        "nor",
        "norm",
        "normal",
        "normaldx",
        "normalgl",
        "normalmap",
        "nrm",
        "occlusion",
        "opacity",
        "rgh",
        "roughness",
        "roughnessmap",
    ];
    // things are called so too: a metal plate, a robot's arm
    const AT_THE_END: [&str; 9] = ["arm", "gloss", "mask", "metal", "mtl", "n", "orm", "rma", "rough"];
    const SIZES: [&str; 10] = ["", "k", "px", "jpg", "png", "exr", "tif", "gl", "dx", "x"];
    let name = file.rsplit(['/', '\\']).next()?;
    let name = name.rsplit_once('.').map_or(name, |(name, _)| name);
    // words apart by signs, or by a capital letter after a small one
    let mut words = vec![String::new()];
    let mut was_small = false;
    for c in name.chars() {
        if !c.is_alphabetic() || c.is_uppercase() && was_small {
            words.push(String::new());
        }
        if c.is_alphabetic() {
            words.last_mut()?.extend(c.to_lowercase());
        }
        was_small = c.is_lowercase();
    }
    let mut words = words.into_iter().rev().skip_while(|w| SIZES.contains(&&**w)).peekable();
    let last = words.next_if(|w| AT_THE_END.contains(&&**w));
    let tells = |w: &String| COLORS.contains(&&**w) || NUMBERS.contains(&&**w);
    last.or_else(|| words.find(tells).filter(|w| !COLORS.contains(&&**w)))
}

fn set_node(kind: Option<&NodeKind>, node: &mut Node, task: &Task, over: bool) -> Result<bool> {
    let kind = kind.ok_or_else(|| anyhow!("{} is of a type Orrastra doesn't have", node.kind))?;
    let s = kind.setting(&task.setting);
    let s = s.ok_or_else(|| {
        let have = meant(&task.setting, kind.settings.iter().map(|s| &*s.id));
        anyhow!("{} has no setting {}{have}", kind.name, task.setting)
    })?;
    free(
        &kind.name,
        &s.name,
        node.locked(&s.id) && !over,
        is_said(node.all(), s, &s.id, task.channel.as_deref()),
    )?;
    let now = node.setting(&s.id).unwrap_or(&s.default).clone();
    let (new, stopped) = task.of(s, &now)?;
    if new != now {
        node.set(&s.id, new);
    }
    Ok(stopped)
}

/// The node that is named, and the same step in the shapes of the objects, each once. And how many of these have none.
pub(super) fn alike_nodes(edit: &Edit, args: &Args) -> Result<(Vec<Name>, usize)> {
    let node = owners(args, "node")?.remove(0);
    let Some(objects) = args.given("objects")? else {
        return Ok((vec![node], 0));
    };
    let scene = &edit.state.scene;
    let which = objects.iter().find_map(|o| {
        let steps = WhichStep::all(scene, scene.objects().get(o)?.node()?);
        steps.into_iter().find(|s| s.1 == node).map(|s| s.0)
    });
    if which.is_none() {
        // a layer of paint: only the same one is the same step, or the color of one would go to another
        let wears = |o: &&Name| {
            let paint = scene.objects().get(o).and_then(|o| o.paint());
            paint.is_some_and(|top| scene.steps(top, usize::MAX).contains(&node))
        };
        let without = objects.iter().filter(|o| !wears(o)).count();
        return Ok((vec![node], without));
    }
    let mut seen = HashSet::from([node.clone()]);
    let mut all = vec![node];
    let mut without = 0;
    for object in &objects {
        let root = scene.objects().get(object).and_then(|o| o.node());
        match root
            .zip(which.as_ref())
            .and_then(|(root, which)| which.find(scene, root))
        {
            Some(step) if seen.insert(step.clone()) => all.push(step),
            Some(_) => {}
            None => without += 1,
        }
    }
    Ok((all, without))
}

/// Which step of a shape a node is: the second Box, say. Another shape's second Box is the same step.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WhichStep {
    kind: Name,
    nth: usize,
}

impl WhichStep {
    /// Every step of the shape that ends in `root`, nearest first.
    pub fn all(scene: &Scene, root: &Name) -> Vec<(WhichStep, Name)> {
        let mut many: HashMap<Name, usize> = HashMap::new();
        let steps = scene.steps(root, STEPS).into_iter();
        let which = steps.filter_map(|id| {
            let kind = scene.nodes().get(&id)?.kind.clone();
            let next = many.entry(kind.clone()).or_default();
            *next += 1;
            Some((WhichStep { kind, nth: *next - 1 }, id))
        });
        which.collect()
    }

    fn find(&self, scene: &Scene, root: &Name) -> Option<Name> {
        // most often it is the last step itself, and that takes no looking around
        if self.nth == 0 && scene.nodes().get(root).is_some_and(|n| n.kind == self.kind) {
            return Some(root.clone());
        }
        WhichStep::all(scene, root)
            .into_iter()
            .find(|s| s.0 == *self)
            .map(|s| s.1)
    }
}

#[cfg(test)]
mod tests {
    use super::says_data;

    /// Names as the big free libraries of textures give them, and some of a person.
    #[test]
    fn the_name_of_a_picture_says_what_it_holds() {
        for color in [
            "Metal046B_2K-JPG_Color.jpg",
            "metal_plate_diff_2k.jpg",
            "Metal_Plate_BaseColor.png",
            "rough_linen_diff_4k.jpg",
            "Gloss_Paint_Diffuse.png",
            "robot_arm_basecolor.png",
            "mask_of_a_king_albedo.png",
            "metal plate.jpg",
            "arm of a robot.png",
            "T_Wood_D.png",
        ] {
            assert_eq!(says_data(color), None, "{color}");
        }
        for numbers in [
            "Metal046B_2K-JPG_NormalGL.jpg",
            "Metal046B_2K-JPG_Metalness.jpg",
            "metal_plate_nor_gl_2k.exr",
            "metal_plate_arm_4k.jpg",
            "rough_linen_rough_2k.png",
            "color_wall_Displacement.tif",
            "C:\\maps\\wood_ao.png",
            "T_Wood_N.png",
        ] {
            assert!(says_data(numbers).is_some(), "{numbers}");
        }
    }
}
