// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of the settings about materials: which one an object has, what that is made of and looks like, and what the object
//! weighs with it.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use anyhow::Result;
use orrastra_core::{FarOff, Job, State, Urgency, far_off};
use orrastra_nodes::{Data, Measure, Results, Time, Want, Weight, at, never_a_shape, places, weight};
use orrastra_scene::{
    DISPLACEMENT, FROM_FILE, Kind, LAYERS_PART, MODELS, Material, NORMAL, Name, Node, Object, OnTop, READY_FINISHES,
    SURFACE, Scene, Setting, Turn, Value, material_settings, matter, object_settings,
};
use orrastra_ui::{Face, Id, Item, Rect, Ui, theme as t};

use crate::Inside;
use crate::names;
use crate::side::{Line, Lines, Of, exact, fitted, grouped, of_use, shown_unit};
use crate::version_of;

/// More of the picked objects than this are not weighed together.
const WEIGHED: usize = 500;
/// So many users are counted, and no more.
const COUNTED: usize = 1000;

pub(crate) const NONE_PICKED: &str = "No node is picked in the node editor";

static LABEL: LazyLock<Setting> = LazyLock::new(|| Setting {
    id: "label".into(),
    name: "Name".into(),
    help: "What it is called in this scene".into(),
    unit: "".into(),
    kind: Kind::Text,
    default: "".into(),
});

type Measured = (Arc<[Data]>, Turn, Result<Arc<Measure>, Arc<str>>);

/// What the picked objects weigh, worked out by a job. What was measured is kept while its shape and size stay.
#[derive(Default)]
pub struct Weighed {
    measured: HashMap<Name, Measured>,
    object: Option<Name>,
    said: String,
    /// The object can't be weighed, and `said` says why.
    wrong: bool,
    /// What the shape says it is made of, where the object has a material too.
    parts: String,
    /// Not all of the picked have the same material.
    differs: bool,
}

/// What it is worked out for.
struct Asked {
    state: Arc<State>,
    object: Name,
    picked: Vec<Name>,
    results: Arc<Results>,
    time: Time,
}

impl Weighed {
    fn of(asked: &Asked, old: &Weighed, engine: &orrastra_nodes::Engine, job: &Arc<Job>) -> Result<Weighed> {
        let (scene, time) = (&asked.state.scene, asked.time);
        let mut new = Weighed {
            object: Some(asked.object.clone()),
            ..Weighed::default()
        };
        let mut places = places(scene, time);
        let own = |id: &Name| Some(scene.material_of(scene.objects().get(id)?).0);
        let mine = own(&asked.object);
        let (mut all, mut left) = (
            Weight {
                kilos: 0.0,
                about: false,
            },
            0,
        );
        for id in &asked.picked {
            job.check()?;
            let Some((id, object)) = scene.objects().full(id) else {
                continue;
            };
            let now = (at(time).object)(scene, id, object, time);
            new.differs |= now.node().is_some() && own(id) != mine;
            let turn = places.world(id).map(|place| place.turn);
            let (mut waits, mut tagged) = (false, vec![]);
            let kilos = weight(scene, &now, || {
                let (node, turn) = now.node().zip(turn).ok_or_else(|| anyhow::anyhow!("It has no shape"))?;
                let want = Want {
                    node: node.clone(),
                    facts: false,
                };
                let outcome = asked.results.all.get(&want).filter(|outcome| !outcome.old);
                let Some(data) = outcome.and_then(|outcome| outcome.data.clone()) else {
                    waits = true;
                    anyhow::bail!("It isn't worked out yet");
                };
                let known = old
                    .measured
                    .get(id)
                    .filter(|(d, t, _)| Arc::ptr_eq(d, &data) && *t == turn);
                let measured = match known {
                    Some((.., measured)) => measured.clone(),
                    None => {
                        let made = match data.first() {
                            Some(one) => Measure::of(one, &turn, &engine.bench(job)),
                            None => Err(anyhow::anyhow!("it has no shape")),
                        };
                        job.check()?; // stopped is not wrong
                        made.map(Arc::new).map_err(|why| format!("{why:#}").into())
                    }
                };
                new.measured.insert(id.clone(), (data, turn, measured.clone()));
                let measured = measured.map_err(|why| anyhow::anyhow!("{why}"))?;
                let parts = measured.portions.iter().filter_map(|p| p.material.as_deref());
                tagged = parts.map(|m| matter(m).map_or(m, |m| m.name).to_owned()).collect();
                Ok(measured)
            });
            job.check()?;
            match &kilos {
                Ok(one) => {
                    all.kilos += one.kilos;
                    all.about |= one.about;
                }
                Err(_) if now.node().is_some() => left += 1,
                Err(_) => {}
            }
            if *id == asked.object {
                new.wrong = kilos.is_err() && !waits;
                new.said = match kilos {
                    Ok(kilos) => format!("Weighs {}", in_kilos(kilos)),
                    Err(_) if waits => "Weighed once it is worked out".into(),
                    Err(why) => format!("No weight: {why:#}"),
                };
                if !tagged.is_empty() && scene.has_material(&now) {
                    new.parts = format!(
                        "Its shape says that parts of it are of {}. They weigh as that, and look like this material",
                        tagged.join(", ")
                    );
                }
            }
        }
        if asked.picked.len() > 1 && !new.wrong {
            new.said += &format!(", all that is picked {}", in_kilos(all));
            if left > 0 {
                new.said += &format!(" without {left} that can't be weighed");
            }
        }
        Ok(new)
    }
}

/// Four digits are more than a shape and a table of densities know.
pub(crate) fn in_kilos(weight: Weight) -> String {
    let four = |x: f64| -> f64 { format!("{x:.3e}").parse().unwrap_or(x) };
    let about = if weight.about { "about " } else { "" };
    let said = match four(weight.kilos) {
        x if (1000.0..1e18).contains(&x) => format!("{} kg", grouped(x as u64)),
        x if x >= 1.0 || x == 0.0 => format!("{x} kg"),
        x if x >= 1e-3 => format!("{} g", four(x * 1000.0)),
        x => format!("{} mg", four(x * 1e6)),
    };
    format!("{about}{said}")
}

/// How a choice of a setting is shown, where files say it another way.
pub fn shown_choice<'a>(setting: &str, choice: &'a str) -> &'a str {
    match (setting, choice) {
        ("made_of.stuff" | "stuff", id) => matter(id).map_or(choice, |m| m.name),
        ("look.model", "principled") => "Principled BSDF",
        ("look.model", "openpbr") => "OpenPBR",
        ("displacement_method", "bump") => "Bump Only",
        ("displacement_method", "displacement") => "Displacement Only",
        ("displacement_method", "both") => "Displacement and Bump",
        ("weigh", "SOLID") => "Solid",
        ("weigh", "HOLLOW") => "Hollow",
        ("weigh", "TYPED") => "Typed",
        ("shutter_at", "start") => "Start on Frame",
        ("shutter_at", "centre") => "Center on Frame",
        ("shutter_at", "end") => "End on Frame",
        ("curve_shape", "ribbons") => "Rounded Ribbons",
        ("curve_shape", "thick") => "3D Curves",
        ("curve_shape", "thick_linear") => "Linear 3D Curves",
        ("rolling", "off") => "Off",
        ("rolling", "top_bottom") => "Top to Bottom",
        ("rolling", "bottom_top") => "Bottom to Top",
        ("rolling", "left_right") => "Left to Right",
        ("rolling", "right_left") => "Right to Left",
        _ => choice,
    }
}

/// Whether a list offers it: what only old scenes have stays where it is.
pub fn is_offered(setting: &str, choice: &str) -> bool {
    setting != "made_of.stuff" || matter(choice).is_none_or(|m| !m.old)
}

fn label<'a>(id: &'a Name, material: &'a Material) -> &'a Name {
    material.label().unwrap_or(id)
}

fn default_label(scene: &Scene) -> String {
    match scene.default_material() {
        Some((id, material)) => format!("Default ({})", label(id, material)),
        None => "Default (Plastic)".into(),
    }
}

/// A material of a model file, and the one of the scene that stands for it.
pub(crate) struct Slot {
    node: Name,
    setting: Name,
    name: Name,
    pub material: Name,
    /// Its settings are shown.
    pub open: bool,
}

/// A layer or a finish of the material that is shown.
pub(crate) struct Lying {
    material: Name,
    list: OnTop,
    id: Name,
    /// What people call it.
    name: String,
    /// Of a layer the id of its material.
    of: Name,
    is_first: bool,
    is_last: bool,
    settings: Vec<Setting>,
}

impl Inside {
    /// The materials of the model files that an object shows.
    pub(crate) fn slots(&self, scene: &Scene, object: &Object) -> Vec<Slot> {
        let mut all = vec![];
        for (node, setting, slots) in scene.material_slots(object) {
            all.extend(slots.iter().map(|(name, material)| Slot {
                node: node.clone(),
                setting: setting.clone(),
                name: name.clone(),
                material: material.text().unwrap_or_default().into(),
                open: false,
            }));
        }
        let is =
            |slot: &Slot| (self.slot.as_ref()).is_some_and(|(node, name)| (node, name) == (&slot.node, &slot.name));
        let at = all.iter().position(is).unwrap_or(0);
        if let Some(slot) = all.get_mut(at) {
            slot.open = true;
        }
        all
    }

    /// One of them: a click on its name shows its settings below, and a list says which material stands for it.
    pub(crate) fn slot_row(&mut self, ui: &mut Ui, r: Rect, slot: &Slot) {
        let id = Id::of(("slot", &*slot.node, &*slot.name));
        let mut row = r.shrink(6.0, 1.0);
        let title = row.left(row.w * 0.42);
        row.left(4.0);
        if ui.state_button(id, title, &slot.name, slot.open) {
            self.slot = Some((slot.node.clone(), slot.name.clone()));
            ui.again(0.0);
        }
        let help = format!(
            "{}\nA material of the model file. Click to see and change its settings below",
            slot.name
        );
        ui.tip(id, title, ui.over(title), &help);
        let scene = self.now.scene.clone();
        let list = id.and("list");
        let now = scene.materials().full(&slot.material);
        let mut all: Vec<(&Name, &Name)> = vec![];
        if ui.is_open(list) || ui.over(row) && ui.input.ctrl {
            all.extend(scene.materials().iter().map(|(id, material)| (id, label(id, material))));
            all.sort_by_key(|(_, label)| label.to_lowercase());
        }
        let none = default_label(&scene);
        let first: &str = match now {
            Some((id, material)) if all.is_empty() => label(id, material),
            _ => &none,
        };
        let item = |text, line| Item {
            text,
            line,
            ..Item::default()
        };
        let rest = all.iter().enumerate().map(|(i, (_, label))| item(label, i == 0));
        let items: Vec<Item> = std::iter::once(item(first, false)).chain(rest).collect();
        let at = now.and_then(|(now, _)| all.iter().position(|(id, _)| *id == now));
        let what = format!("Material for {}", slot.name);
        let chosen = ui.choice(list, row, &what, &items, at.map_or(0, |i| i + 1));
        let Some(i) = chosen.filter(|_| !all.is_empty()) else {
            return;
        };
        let Some(node) = scene.nodes().get(&slot.node) else {
            return;
        };
        let mut slots = node
            .setting(&slot.setting)
            .and_then(Value::map)
            .cloned()
            .unwrap_or_default();
        let id = i.checked_sub(1).map_or("".into(), |i| all[i].0.clone());
        slots.set(&slot.name, Value::Text(id));
        let of = Of::Node(&slot.node, node, None);
        self.set(
            of,
            std::slice::from_ref(&slot.setting),
            Value::Map(slots),
            "set",
            None,
            false,
        );
    }

    /// Has a job weigh what is picked, unless the hand is changing it just now.
    fn keep_weighed(&mut self, ui: &mut Ui, object: &Name) {
        if self.look.plays || self.hand_works(ui) || self.is_brushing(ui) {
            return;
        }
        let picked = if self.many() && self.now.picked.len() <= WEIGHED {
            self.now.picked.to_vec()
        } else {
            vec![object.clone()]
        };
        let (time, number) = (self.time(), self.results_number());
        let version = (
            self.now.version,
            number,
            version_of((time.frame.to_bits(), object, &picked)),
        );
        let engine = self.desk.engine().clone();
        let (state, object) = (self.now.clone(), object.clone());
        self.weighed
            .keep_up_at(Urgency::Panel, &self.desk, "Weight", version, move |old, job| {
                let asked = Asked {
                    state,
                    object,
                    picked,
                    results: engine.results("view"),
                    time,
                };
                Weighed::of(&asked, old, &engine, job)
            });
    }

    /// The lines about the material of an object.
    #[allow(clippy::too_many_arguments)] // all of them are what one object's panel is made of
    pub(crate) fn material_part<'a>(
        &mut self,
        ui: &mut Ui,
        lines: &mut Lines<'a>,
        (id, object, longest): (&'a Name, &'a Arc<Object>, f64),
        scene: &'a Scene,
        shader: Option<&'a (&'a Name, Arc<Node>, String)>,
        slots: &'a [Slot],
        on_top: &'a [Lying],
        wide: f32,
    ) {
        if object.node().is_none_or(|node| never_a_shape(scene, node)) {
            return;
        }
        self.keep_weighed(ui, id);
        let own = object.material().and_then(|m| scene.materials().full(m));
        let covered = own.is_some();
        let open_slot = slots.iter().find(|slot| slot.open);
        let own = own.or_else(|| scene.materials().full(&open_slot?.material));
        let of_object = Of::Object(id, object);
        let weighing = object_settings().filter(|(part, _)| *part == "Weight");
        let weighing: Vec<&Setting> = weighing
            .flat_map(|(_, all)| all)
            .filter(|s| of_use(object, s))
            .collect();
        let before = lines.all.len();
        let open = self.part(lines, of_object, "Material", weighing.clone(), true);
        // which one it has, its name, and what it is made of
        let mut first = vec![];
        let named = |text: &str| text.to_lowercase().contains(&lines.wanted);
        let label = own.map(|(id, m)| m.all().text("label").unwrap_or(id));
        if (named("Material") || label.is_some_and(|l| named(l))) && (!lines.changed || object.material().is_some()) {
            first.push(Line::Material(id, object));
            if covered && !slots.is_empty() {
                let note = "It covers the materials of its model file";
                first.extend(fitted(ui, note, wide).into_iter().map(Line::Note));
            }
        }
        if !covered && !lines.changed {
            let fits = |slot: &&Slot| named("Material") || named(&slot.name);
            first.extend(slots.iter().filter(fits).map(Line::Slot));
        }
        if let Some((id, material)) = own {
            let of = Of::Material(id, material);
            let made_of = material_settings("").filter(|(part, _)| *part == "Made Of");
            let all = std::iter::once(&*LABEL).chain(made_of.flat_map(|(_, all)| all));
            let (shown, left_out): (Vec<&Setting>, Vec<_>) = all.partition(|s| self.fits(lines, of, "Material", s));
            lines.hidden += left_out.len();
            first.extend(shown.into_iter().map(|s| Line::Set(of, s, None)));
        }
        if !lines.all() {
            if !first.is_empty() && lines.all.len() == before {
                lines.all.push(Line::Head {
                    id: Id::of(("part", "Material")),
                    of: of_object,
                    title: "Material",
                    all: weighing,
                    open: true,
                });
            }
            let after = (before + 1).min(lines.all.len());
            lines.all.splice(after..after, first);
        } else if open {
            if let (None, Some(missing)) = (own, object.material()) {
                let text = format!("Its material {missing} isn't in the scene any more. It shows as the default");
                first.push(Line::Wrong(text, t::AMBER));
            }
            lines.all.splice(before + 1..before + 1, first);
            let weighed = self.weighed.get();
            if weighed.object.as_ref() == Some(id) {
                let color = if weighed.wrong { t::AMBER } else { t::TEXT };
                let said = fitted(ui, &weighed.said, wide).into_iter();
                lines.all.extend(said.map(|line| Line::Wrong(line, color)));
                if !weighed.parts.is_empty() {
                    let said = fitted(ui, &weighed.parts, wide).into_iter();
                    lines.all.extend(said.map(|line| Line::Wrong(line, t::TEXT_FAINT)));
                }
            }
        }
        if lines.all.len() > before {
            lines.all.push(Line::Gap);
        }
        let Some((id, material)) = own else { return };
        let of = Of::Material(id, material);
        let model = material.model();
        // a whole surface from a node leaves none of the others to set
        let shown = |part: &str| part != "Made Of" && (part == "Look" || part == LAYERS_PART || shader.is_none());
        for (part, all) in material_settings(model).filter(|(part, _)| shown(part)) {
            let before = lines.all.len();
            let usual = matches!(part, "Look" | "Surface" | "Base");
            let open = self.part(
                lines,
                of,
                part,
                all.iter().collect(),
                usual || part == LAYERS_PART && !on_top.is_empty(),
            );
            if part == LAYERS_PART {
                self.lying(lines, of, on_top, open);
            }
            if open && lines.all() && part == "Look" {
                let fed = [SURFACE, NORMAL, DISPLACEMENT].into_iter();
                // a whole surface says itself which way it faces
                let fed = fed.filter(|what| *what != NORMAL || shader.is_none());
                lines.all.extend(fed.map(|what| Line::Fed(id, material, what)));
                let mut notes = vec![];
                if !MODELS.contains(&model) {
                    notes.push(format!(
                        "It says how it looks in the words of {model}, which this Orrastra doesn't know. That is kept, and plain plastic is drawn"
                    ));
                }
                let lost: Vec<&str> = material.not_shown().collect();
                if !lost.is_empty() {
                    let file = material.all().map(FROM_FILE).and_then(|of| of.text("file"));
                    let file = file.map_or("Its file", |file| &**file);
                    notes.push(format!(
                        "{file} says more of it, which is kept and not shown: {}",
                        lost.join("; ")
                    ));
                }
                let unit = shown_unit(&self.units, "m");
                let long = |x: f64| exact(&Value::Real(format!("{x:.3e}").parse().unwrap_or(x)), unit);
                for FarOff {
                    called: [node, setting],
                    meters,
                    is_large,
                    ..
                } in far_off(scene, material, longest)
                {
                    let way = if is_large { "large" } else { "small" };
                    let note = format!(
                        "{setting} of its {node} is {}, far too {way} for an object of {}. Was it meant in another unit, or for another size?",
                        long(meters),
                        long(longest)
                    );
                    lines
                        .all
                        .extend(fitted(ui, &note, wide).into_iter().map(|l| Line::Wrong(l, t::AMBER)));
                }
                for note in notes {
                    lines.all.extend(
                        fitted(ui, &note, wide)
                            .into_iter()
                            .map(|l| Line::Wrong(l, t::TEXT_FAINT)),
                    );
                }
            }
            if lines.all.len() > before {
                lines.all.push(Line::Gap);
            }
        }
        if let Some((id, node, title)) = shader {
            let all = scene.kind(node).into_iter().flat_map(|k| &k.settings).collect();
            let before = lines.all.len();
            self.part(lines, Of::Node(id, node, None), title, all, true);
            if lines.all.len() > before {
                lines.all.push(Line::Gap);
            }
        }
    }

    /// What lies on a material, the topmost first, as one sees it.
    pub(crate) fn on_top(&self, scene: &Scene, (of, material): (&Name, &Material)) -> Vec<Lying> {
        let mut all = vec![];
        for list in [OnTop::Layers, OnTop::Finishes] {
            let here = material.on_top(list);
            let last = here.len().saturating_sub(1);
            all.extend(here.into_iter().enumerate().rev().map(|(i, (id, called))| {
                let name = match list {
                    OnTop::Layers => match scene.materials().full(called) {
                        Some((id, of)) => label(id, of).to_string(),
                        None => "Gone".into(),
                    },
                    OnTop::Finishes => called.to_owned(),
                };
                Lying {
                    material: of.clone(),
                    list,
                    id: id.clone(),
                    name,
                    of: called.into(),
                    is_first: i == 0,
                    is_last: i == last,
                    settings: material.settings_on_top(list, id),
                }
            }));
        }
        all
    }

    /// Their lines, and the one that lays on another.
    fn lying<'a>(&self, lines: &mut Lines<'a>, of: Of<'a>, all: &'a [Lying], open: bool) {
        let Of::Material(material, _) = of else { return };
        if lines.all() && open {
            for one in all {
                lines.all.push(Line::OnTop(one));
                lines.all.extend(one.settings.iter().map(|s| Line::Set(of, s, None)));
            }
            lines.all.push(Line::AddOnTop(material));
        } else if !lines.all() {
            for one in all {
                let fits: Vec<&Setting> = one
                    .settings
                    .iter()
                    .filter(|s| self.fits(lines, of, LAYERS_PART, s))
                    .collect();
                if !fits.is_empty() {
                    lines.all.push(Line::OnTop(one));
                    lines.all.extend(fits.into_iter().map(|s| Line::Set(of, s, None)));
                }
            }
        }
    }

    /// The head of a layer or a finish: what it is, and what moves it or takes it away.
    pub(crate) fn on_top_row(&mut self, ui: &mut Ui, r: Rect, one: &Lying) {
        let id = Id::of(("on top", &*one.id));
        let material = &one.material;
        let item = format!("{}.{}", one.list.name(), one.id);
        let which = [
            ("material", Value::Text(material.clone())),
            ("item", item.as_str().into()),
        ];
        let moves = |to: &str| {
            let [a, b] = which.clone();
            self.desk.run("move_on_material", [a, b, ("way", to.into())]);
        };
        let mut row = r.shrink(6.0, 1.0);
        let (gone, down, up) = (row.cut_right(24.0), row.cut_right(24.0), row.cut_right(24.0));
        let (what, above, below) = match one.list {
            OnTop::Layers => ("Layer", "Nothing lies on it", "It is the lowest"),
            OnTop::Finishes => ("Finish", "It is the last one", "It is the first one"),
        };
        let off = one.is_last.then_some(above);
        if ui.tool(id.and("up"), up, "tria_up", "Farther out", false, off) {
            moves("up");
        }
        let off = one.is_first.then_some(below);
        if ui.tool(id.and("down"), down, "tria_down", "Farther in", false, off) {
            moves("down");
        }
        if ui.tool(id.and("gone"), gone, "cancel", "Take it off", false, None) {
            self.desk.run("remove_on_material", which.clone());
        }
        let title = row.left(row.w * 0.42);
        ui.label(title, what, Face::Plain, t::BODY, t::TEXT_SOFT);
        if one.list == OnTop::Finishes {
            ui.label(row, &one.name, Face::Plain, t::BODY, t::TEXT);
            return;
        }
        let list = id.and("list");
        let scene = self.now.scene.clone();
        let mut all: Vec<(&Name, &Name)> = vec![];
        if ui.is_open(list) || ui.over(row) && ui.input.ctrl {
            let others = scene.materials().iter().filter(|(id, _)| *id != material);
            all.extend(others.map(|(id, of)| (id, label(id, of))));
            all.sort_by_key(|(_, label)| label.to_lowercase());
        }
        let item = |text| Item {
            text,
            ..Item::default()
        };
        let items: Vec<Item> = match all.is_empty() {
            true => vec![item(&one.name)],
            false => all.iter().map(|(_, label)| item(label)).collect(),
        };
        let at = all.iter().position(|(id, _)| **id == one.of).unwrap_or(0);
        let chosen = ui.choice(list, row, "What the layer is made of", &items, at);
        if let Some((of, _)) = chosen.and_then(|i| all.get(i)) {
            let param = format!("layers.{}.material", one.id);
            self.desk.run(
                "set_material_param",
                [
                    ("material", Value::Text(material.clone())),
                    ("param", param.as_str().into()),
                    ("value", Value::Text((*of).clone())),
                    ("how", "set".into()),
                ],
            );
        }
    }

    /// The two lists that lay something on a material.
    pub(crate) fn add_on_top_row(&mut self, ui: &mut Ui, r: Rect, material: &Name) {
        let id = Id::of(("add on top", &**material));
        let mut row = r.shrink(6.0, 1.0);
        let left = row.left(row.w * 0.5 - 2.0);
        row.left(4.0);
        let right = row;
        let (layer, finish) = (id.and("layer"), id.and("finish"));
        if ui.button(layer, left, "Add Layer", false) {
            ui.open(layer.and("menu"), left);
        }
        ui.tip(
            layer,
            left,
            ui.over(left),
            "Paint, primer, varnish or oil, as thick as you say",
        );
        if ui.button(finish, right, "Add Finish", false) {
            ui.open(finish.and("menu"), right);
        }
        ui.tip(
            finish,
            right,
            ui.over(right),
            "How its surface was worked: brushed, polished, cast",
        );
        if ui.is_open(finish.and("menu")) {
            let items: Vec<Item> = READY_FINISHES
                .iter()
                .map(|f| Item {
                    text: f.name,
                    ..Item::default()
                })
                .collect();
            if let Some(i) = ui.menu(finish.and("menu"), &items) {
                let args = [
                    ("material", Value::Text(material.clone())),
                    ("finish", READY_FINISHES[i].id.into()),
                ];
                self.desk.run("add_material_finish", args);
            }
        }
        if !ui.is_open(layer.and("menu")) {
            return;
        }
        let scene = self.now.scene.clone();
        let others = scene.materials().iter().filter(|(id, _)| *id != material);
        let mut all: Vec<(&Name, &Name)> = others.map(|(id, of)| (id, label(id, of))).collect();
        all.sort_by_key(|(_, label)| label.to_lowercase());
        let fresh = ["paint", "primer", "varnish", "oil"];
        let item = |text, help, line| Item {
            text,
            help,
            line,
            ..Item::default()
        };
        let mut items = vec![
            item("New Paint", "It hides what is below", false),
            item("New Primer", "Dull, for paint to lie on", false),
            item("New Varnish", "Clear, and adds a shine", false),
            item("New Oil", "Clear, with a softer shine", false),
        ];
        items.extend(all.iter().enumerate().map(|(i, (_, label))| item(&**label, "", i == 0)));
        if let Some(i) = ui.menu(layer.and("menu"), &items) {
            let of = match fresh.get(i) {
                Some(new) => Value::from(*new),
                None => Value::Text(all[i - fresh.len()].0.clone()),
            };
            self.desk.run(
                "add_material_layer",
                [("material", Value::Text(material.clone())), ("of", of)],
            );
        }
    }

    /// Lets a node give something of a material, or none any more.
    pub(crate) fn feed(&self, material: &Name, what: &str, node: Option<&Name>) {
        let text = |n: &Name| Value::Text(n.clone());
        self.desk.run(
            "feed_material",
            [
                ("material", text(material)),
                ("param", what.into()),
                ("node", node.map_or("".into(), text)),
            ],
        );
    }

    /// Which node gives a material its surface or its displacement, with what can be done about it.
    pub(crate) fn fed_row(&mut self, ui: &mut Ui, r: Rect, material: &Name, of: &Material, what: &'static str) {
        let id = Id::of(("fed", &**material, what));
        let mut row = r.shrink(6.0, 1.0);
        let title = row.left(row.w * 0.42);
        let (name, help) = match what {
            SURFACE => (
                "Surface",
                "The node that says all of how it looks. Without one, the settings below do",
            ),
            NORMAL => (
                "Normal",
                "The node that says which way its surface faces, for the light on it: a Normal Map or a Bump",
            ),
            _ => (
                "Displacement",
                "The node that says which way its surface is moved. It is drawn as a bump, by now",
            ),
        };
        ui.label(title, name, Face::Plain, t::BODY, t::TEXT_SOFT);
        let scene = &self.now.scene;
        let node = of.fed(what).and_then(|(node, _)| scene.nodes().name(node)).cloned();
        let said = node.as_ref().map_or("No node".to_owned(), |n| scene.title(n));
        let menu = id.and("menu");
        if ui.button(id, row, &said, false) {
            ui.open(menu, row);
        }
        ui.tip(id, row, ui.over(row), help);
        if !ui.is_open(menu) {
            return;
        }
        let one = |text, help, off, line| Item {
            text,
            help,
            off,
            line,
            ..Item::default()
        };
        let none = node.is_none().then_some("No node gives it");
        let picked = self.now.nodes.last().cloned();
        let mut items = vec![
            one(
                "Pick the Node",
                "Its settings, and where it is in the node editor",
                none,
                false,
            ),
            one(
                "Take It from Picked Node",
                "The one picked last in the node editor",
                picked.is_none().then_some(NONE_PICKED),
                false,
            ),
            one("Take the Node Away", "It stays in the node editor", none, false),
        ];
        if what == SURFACE {
            let there = node.is_some().then_some("A node gives it already");
            let help = "A Principled BSDF with the numbers it has now";
            items.push(one("New Principled BSDF", help, there, true));
        }
        match ui.menu(menu, &items) {
            Some(0) => {
                if let Some(node) = node {
                    self.select_nodes(&[node], "new");
                }
            }
            Some(1) => self.feed(material, what, picked.as_ref()),
            Some(2) => self.feed(material, what, None),
            Some(3) => self
                .desk
                .run("use_material_nodes", [("material", Value::Text(material.clone()))]),
            _ => {}
        }
    }

    /// Which material an object has: a list of all, one more, and what else can be done.
    pub(crate) fn material_row(&mut self, ui: &mut Ui, r: Rect, object: &Name, own: Option<&Name>) {
        let id = Id::of(("material of", &**object));
        let mut row = r.shrink(6.0, 1.0);
        let scene = self.now.scene.clone();
        let more = row.cut_right(26.0);
        let add = row.cut_right(26.0);
        row.cut_right(4.0);
        let own = own.and_then(|m| scene.materials().full(m));
        let all_picked = !ui.input.alt && self.many();
        let on = if all_picked {
            names(&self.now.picked)
        } else {
            names(std::slice::from_ref(object))
        };
        let users = own.map_or(0, |(id, _)| scene.objects_made_of(id).take(COUNTED + 1).count());
        if users > 1 {
            let text = if users > COUNTED {
                format!("{COUNTED}+")
            } else {
                users.to_string()
            };
            let w = ui.width(&text, Face::Plain, t::BODY) + 16.0;
            let field = row.cut_right(w);
            row.cut_right(4.0);
            let me = id.and("users");
            if ui.button(me, field, &text, false) {
                self.desk.run("copy_material", [("objects", on.clone())]);
            }
            let help = format!("{text} objects have this material\nClick to give what is picked a copy of its own");
            ui.tip(me, field, ui.over(field), &help);
        }
        let differs = all_picked && self.weighed.get().differs && self.weighed.get().object.as_ref() == Some(object);
        let list = id.and("list");
        let of_file = || Some(!scene.material_slots(scene.objects().get(object)?).is_empty());
        let usual = match own.is_none() && of_file() == Some(true) {
            true => "Those of Its File".into(),
            false => default_label(&scene),
        };
        let now = match own {
            _ if differs => "differs",
            Some((id, material)) => label(id, material),
            None => &usual,
        };
        // all of them only when they are looked at
        let mut all: Vec<(&Name, &Name)> = vec![];
        if ui.is_open(list) || ui.over(row) && ui.input.ctrl {
            all.extend(scene.materials().iter().map(|(id, material)| (id, label(id, material))));
            all.sort_by_key(|(_, label)| label.to_lowercase());
        }
        let is_all = !all.is_empty() || ui.is_open(list);
        let line = |text, line| Item {
            text,
            line,
            ..Item::default()
        };
        let items: Vec<Item> = if is_all {
            let rest = all.iter().enumerate().map(|(i, (_, label))| line(label, i == 0));
            std::iter::once(line(&usual, false)).chain(rest).collect()
        } else {
            vec![line(now, false)]
        };
        let at = match own {
            _ if !is_all => 0,
            _ if differs => items.len(),
            Some((id, _)) => all.iter().position(|(other, _)| *other == id).map_or(0, |i| i + 1),
            None => 0,
        };
        if let Some(i) = ui.choice(list, row, "Material", &items, at).filter(|_| is_all) {
            let material = i
                .checked_sub(1)
                .and_then(|i| all.get(i))
                .map_or("".into(), |(id, _)| Value::Text((*id).clone()));
            self.desk
                .run("give_material", [("objects", on.clone()), ("material", material)]);
        }
        if differs && is_all {
            ui.label(row.shrink(8.0, 0.0), "differs", Face::Plain, t::BODY, t::TEXT_OFF);
        }
        if ui.tool(
            id.and("add"),
            add,
            "add",
            "New Material\nMakes one of steel and gives it to what is picked",
            false,
            None,
        ) {
            self.desk.run("new_material", [("objects", on.clone())]);
        }
        let menu = id.and("more");
        if ui.tool(menu, more, "collapsemenu", "More for this material", false, None) {
            ui.open(menu, more);
        }
        if !ui.is_open(menu) {
            return;
        }
        let none = own.is_none().then_some("It has none of its own");
        let one = |text, help, off, line| Item {
            text,
            help,
            off,
            line,
            ..Item::default()
        };
        let items = [
            one(
                "Material of Its Own",
                "A copy for what is picked, so a change to it shows nowhere else",
                (users < 2 && own.is_some()).then_some("Nothing else has it"),
                false,
            ),
            one(
                "Select All That Have It",
                "Picks every object with the same material",
                None,
                false,
            ),
            one(
                "Give It to Selected",
                "To all that is picked",
                (!self.many()).then_some("Only one object is picked"),
                false,
            ),
            one(
                "Make It the Default",
                "All objects that name no material have it then",
                none,
                true,
            ),
            one(
                "Remove",
                "Takes it out of the scene. What had it has the default then",
                none,
                false,
            ),
        ];
        let of = || own.map_or(Value::from(""), |(id, _)| Value::Text(id.clone()));
        match ui.menu(menu, &items) {
            Some(0) => self.desk.run("copy_material", [("objects", on)]),
            Some(1) => self.desk.run("select_linked", [("shares", "MATERIAL".into())]),
            Some(2) => self.desk.run(
                "give_material",
                [("objects", names(&self.now.picked)), ("material", of())],
            ),
            Some(3) => self.desk.run("set_default_material", [("material", of())]),
            Some(4) => self.desk.run("remove_material", [("material", of())]),
            _ => {}
        }
    }
}
