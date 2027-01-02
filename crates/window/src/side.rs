// SPDX-License-Identifier: GPL-3.0-or-later
//! The right side: every object, and every setting of what is picked.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_core::{
    Addon, Args, Ask, BEVEL, Command, PanelRow, STEPS, Viewing, command, custom_values, is_left_over, line, link,
    shown_settings, view_settings, with_ids, with_labels,
};
use orrastra_nodes::camera::{CAMERA, Lens};
use orrastra_nodes::fog::fog_of;
use orrastra_nodes::light::{Measure, light_of};
use orrastra_nodes::sky::sky_of;
use orrastra_nodes::smoke::smoke_of;
use orrastra_nodes::{Facts, Followed, Time, never_a_shape, places, try_at};
use orrastra_scene::one_file::names_a_file;
use orrastra_scene::{
    Constraint, DIMENSIONS, DrawnAs, Kind, Map, Material, Name, Node, Object, PARTS, Range, STILL, SURFACE, Scene,
    Setting, Units, User, Value, color_settings, constraint_of, is_id, lengths, object_settings, render_settings,
    unit_settings,
};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{
    Button, Change, Color, Face, Id, Item, Numeric, Rect, Says, TextField, Tried, Typed, Ui, Unit, What, half_width,
    rect, theme as t,
};

use crate::cameras::camera_of;
use crate::drawn::{is_drawn, tall_drawn};
use crate::form::numeric;
use crate::list::Carried;
use crate::material::{Lying, NONE_PICKED, Slot, is_offered, shown_choice};
use crate::messages::Help;
use crate::names;
use crate::nodes::shade;
use crate::rules::rule_id;
use crate::same::{Named, Same};
use crate::{File, Inside};

/// At the end of a row, for the mark that says whether it has keys.
const MARK: f32 = 16.0;
/// The type of the steps that change one copy of many.
const CHANGE_COPY: &str = "change_copy";

/// Whose setting it is.
#[derive(Clone, Copy)]
pub enum Of<'a> {
    /// A step, and the object whose shape it is shown for.
    Node(&'a Name, &'a Arc<Node>, Option<&'a Name>),
    Object(&'a Name, &'a Arc<Object>),
    /// A constraint of this object.
    Rule(&'a Name, &'a Arc<Object>, &'a Constraint),
    Scene(&'a Scene),
    /// What the views through the scene's cameras show.
    Viewing(&'a Viewing),
    /// Values the person added, to an object or to the scene.
    Custom(Option<&'a Name>, &'a [(Setting, Value)]),
    Addon(&'a Addon),
    Material(&'a Name, &'a Material),
}

impl<'a> Of<'a> {
    pub(crate) fn id(self) -> &'a Name {
        static NONE: std::sync::LazyLock<Name> = std::sync::LazyLock::new(|| "".into());
        match self {
            Of::Node(id, ..) | Of::Object(id, _) | Of::Rule(id, ..) | Of::Material(id, _) => id,
            Of::Custom(object, _) => object.unwrap_or(&NONE),
            Of::Addon(addon) => &addon.id,
            Of::Scene(_) | Of::Viewing(_) => &NONE,
        }
    }

    /// Whether others that are picked can have the same setting, and it can be locked.
    fn is_shared(self) -> bool {
        matches!(self, Of::Node(..) | Of::Object(..))
    }

    /// What scripts call a setting of it, or a number of one.
    pub fn path(self, setting: &str) -> Name {
        match self {
            Of::Rule(.., c) => format!("constraints.{}.{setting}", c.id()).into(),
            _ => setting.into(),
        }
    }

    /// The scale stands for the dimensions too.
    fn locked(self, setting: &str) -> bool {
        match self {
            Of::Node(_, node, _) => node.locked(setting),
            Of::Object(_, o) => o.locked(if *setting == *DIMENSIONS.id { "scale" } else { setting }),
            Of::Rule(..) | Of::Scene(_) | Of::Viewing(_) | Of::Custom(..) | Of::Addon(_) | Of::Material(..) => false,
        }
    }

    fn can_have_expressions(self) -> bool {
        matches!(self, Of::Node(..) | Of::Object(..) | Of::Rule(..))
    }

    fn has_expression(self, setting: &str) -> bool {
        match self {
            Of::Node(_, node, _) => node.has_expression(setting),
            Of::Object(_, o) => o.has_expression(if *setting == *DIMENSIONS.id { "scale" } else { setting }),
            Of::Rule(_, o, _) => o.has_expression(&self.path(setting)),
            Of::Scene(_) | Of::Viewing(_) | Of::Custom(..) | Of::Addon(_) | Of::Material(..) => false,
        }
    }

    /// The channel of one number of a setting, as files have it.
    fn channel(self, s: &Setting, i: usize) -> String {
        let setting = self.path(&s.id);
        match PARTS.get(i).filter(|_| s.wide() > 1) {
            Some(part) => format!("{setting}.{part}"),
            None => setting.to_string(),
        }
    }

    /// The expression on a channel.
    fn says(self, channel: &str) -> Option<&'a Name> {
        let all = match self {
            Of::Node(_, node, _) => node.all(),
            Of::Object(_, object) | Of::Rule(_, object, _) => object.all(),
            Of::Scene(_) | Of::Viewing(_) | Of::Custom(..) | Of::Addon(_) | Of::Material(..) => return None,
        };
        all.map("expr")?.text(channel)
    }
}

/// The expression of one number, as a person reads it, and what there is to know to try another.
struct Driven {
    scene: Scene,
    time: Time,
    id: Name,
    is_node: bool,
    channel: String,
    /// As the file has it.
    now: Option<Name>,
    wrong: Option<String>,
}

/// What is engraved on lenses, a third of a stop apart.
const F_STOPS: [f64; 34] = [
    0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.4, 1.6, 1.8, 2.0, 2.2, 2.5, 2.8, 3.2, 3.5, 4.0, 4.5, 5.0, 5.6, 6.3, 7.1, 8.0, 9.0,
    10.0, 11.0, 13.0, 14.0, 16.0, 18.0, 20.0, 22.0, 25.0, 29.0, 32.0,
];

impl Driven {
    fn on(&self) -> Option<&Name> {
        self.is_node.then_some(&self.id)
    }

    fn shown(&self) -> String {
        let text = self.now.as_deref().unwrap_or_default();
        with_labels(&self.scene, self.on(), text)
    }

    fn tries(&self, text: &str) -> Tried {
        let text = with_ids(&self.scene, self.on(), text).map_err(|e| e.to_string())?;
        Ok(self.gives(&text))
    }

    fn gives(&self, text: &str) -> Result<f64, String> {
        // as the file has it: what is shown has its keys and expressions worked out
        let user = if self.is_node { User::Node } else { User::Object };
        try_at(&self.scene, &user(self.id.clone()), &self.channel, text, self.time).map_err(|e| e.to_string())
    }
}

/// One line of the settings.
pub(crate) enum Line<'a> {
    /// What folds a part of them.
    Head {
        id: Id,
        of: Of<'a>,
        title: &'a str,
        all: Vec<&'a Setting>,
        open: bool,
    },
    /// A setting, or one number of one that has more than three.
    Set(Of<'a>, &'a Setting, Option<usize>),
    /// The head of a constraint, and whether it is open.
    Rule(&'a Name, &'a Constraint, bool),
    /// Buttons under a Child Of, or the one for another constraint.
    More(&'a Name, Option<&'a Constraint>),
    Note(String),
    /// A tool an add-on shows, with what to give it.
    Tool(&'static Command, &'a Args),
    /// One line of why a node has no result.
    Wrong(String, Color),
    /// Which material an object has.
    Material(&'a Name, &'a Arc<Object>),
    /// Which material stands for one of a model file.
    Slot(&'a Slot),
    /// Which node gives a material its surface or its displacement.
    Fed(&'a Name, &'a Material, &'static str),
    /// A layer or a finish of a material.
    OnTop(&'a Lying),
    /// What lays another one on it.
    AddOnTop(&'a Name),
    Gap,
}

impl Line<'_> {
    fn height(&self) -> f32 {
        match self {
            Line::Head { .. } | Line::Rule(..) => 34.0,
            Line::Set(of, s, _) if is_drawn(*of, s) => 28.0 + tall_drawn(s),
            Line::Set(..)
            | Line::More(..)
            | Line::Material(..)
            | Line::Slot(..)
            | Line::Fed(..)
            | Line::OnTop(_)
            | Line::AddOnTop(_) => 28.0,
            Line::Tool(..) => 32.0,
            Line::Note(_) => 24.0,
            Line::Wrong(..) => 18.0,
            Line::Gap => 8.0,
        }
    }
}

/// What a new Bevel says of itself.
const NO_EDGES: &str = "It has no edges yet, so it changes nothing. Pick edges with the Shape tool (Tab) and press Ctrl+B: that makes \
                        a bevel that has them";

/// Whether a setting that tools fill has nothing in it.
fn is_empty_list(value: &Value) -> bool {
    value.text().is_some_and(|t| *t == *"[]") || value.list().is_some_and(<[_]>::is_empty)
}

/// A text in lines no wider than this.
pub fn fitted(ui: &mut Ui, text: &str, wide: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let last = lines.last_mut().expect("there is one");
        let longer = if last.is_empty() {
            word.into()
        } else {
            format!("{last} {word}")
        };
        if last.is_empty() || ui.width(&longer, Face::Plain, t::SMALL) <= wide {
            *last = longer;
        } else {
            lines.push(word.into());
        }
    }
    lines
}

/// How many points and faces.
pub(crate) fn made_of(facts: &Facts) -> String {
    let many = |x: u64, one, more| match x {
        1 => format!("1 {one}"),
        _ => format!("{} {more}", grouped(x)),
    };
    let mut text = match (facts.points - facts.copies, facts.copies) {
        (0, copies @ 1..) => many(copies, "copy", "copies"),
        (points, 0) => many(points, "point", "points"),
        (points, copies) => format!(
            "{}, {}",
            many(copies, "copy", "copies"),
            many(points, "point", "points")
        ),
    };
    if facts.faces > 0 {
        text += &format!(", {}", many(facts.faces, "face", "faces"));
    }
    text
}

/// How long a box is each way.
pub(crate) fn lengths_of([low, high]: [[f64; 3]; 2], unit: &Unit) -> String {
    // six digits: the corners of shapes know no more
    let one = |i: usize| format!("{:.5e}", high[i] - low[i]).parse().unwrap_or_default();
    let [x, y, z] = std::array::from_fn(|i| exact(&Value::Real(one(i)), *unit));
    format!("{x} × {y} × {z}")
}

/// What people know a choice as, where a file calls it otherwise.
pub(crate) fn choice_name<'a>(all: &[Name], choice: &'a str) -> &'a str {
    let joins = |c: &&str| all.iter().any(|a| **a == **c);
    match choice {
        // of shapes; layers of colors are subtracted
        "subtract" if ["union", "intersect"].iter().all(joins) => "difference",
        _ => choice,
    }
}

/// 1 object, 2 objects
pub(crate) fn counted(n: usize, what: &str) -> String {
    format!("{} {what}{}", grouped(n as u64), if n == 1 { "" } else { "s" })
}

/// 1,234,567
pub(crate) fn grouped(x: u64) -> String {
    let digits = x.to_string();
    let start = digits.len() % 3;
    let mut text = digits[..start].to_string();
    for (i, digit) in digits[start..].chars().enumerate() {
        if i % 3 == 0 && !text.is_empty() {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// What the settings of one panel remember.
pub struct SettingsSheet {
    filter: String,
    changed_only: bool,
    /// What the numbers on screen are called in scripts, and whose they are.
    fields: HashMap<Id, Name>,
    fields_of: Name,
    /// Whose setting is being typed: its id and its name.
    typed_for: Option<(Name, Name)>,
    /// A constraint is on its way to this object, which had so many: the settings go to it once it is there.
    pub adding: Option<(Name, usize)>,
}

impl SettingsSheet {
    /// Shows only the settings of this name.
    pub fn find(&mut self, name: &str) {
        (self.filter, self.changed_only) = (name.into(), false);
    }
}

impl Default for SettingsSheet {
    fn default() -> SettingsSheet {
        SettingsSheet {
            filter: String::new(),
            changed_only: false,
            fields: HashMap::new(),
            fields_of: "".into(),
            typed_for: None,
            adding: None,
        }
    }
}

impl Inside {
    /// Whose settings show: of the active object with the steps of its shape, or of a node that was picked by itself. With a pin
    /// it is what was pinned.
    fn shown(&self) -> Option<(Option<Name>, Option<Name>)> {
        let node = self
            .pin
            .as_ref()
            .map_or(self.now.nodes.last(), |p| p.node.as_ref())
            .cloned();
        let scene = &self.now.scene;
        let object = self
            .pin
            .as_ref()
            .map_or(self.now.active.as_ref(), |p| p.object.as_ref());
        let object = object.and_then(|a| scene.objects().full(a));
        let is_step = self.pin.is_none() && self.is_at_step();
        let object = object.filter(|(_, o)| node.is_none() || o.node() == node.as_ref() || is_step);
        let object = object.map(|(id, _)| id.clone());
        (object.is_some() || node.is_some()).then_some((object, node))
    }

    /// Whether the settings show for all that is picked, and change for all of it. With Alt only the active one does, and with a
    /// pin only that one.
    pub(crate) fn many(&self) -> bool {
        self.pin.is_none()
            && self.now.picked.len() > 1
            && self.now.active.as_ref().is_some_and(|a| self.is_picked.contains(a))
    }

    pub fn settings(&mut self, ui: &mut Ui, mut side: Rect) {
        ui.fill(side, t::PANEL, t::PANEL_RADIUS);
        let scene = self.now.scene.clone();
        let pin = self.pin.clone();
        self.keep_same();
        let (object, node) = self.shown().unwrap_or_default();
        self.gone(&scene);
        let object = object.as_ref();
        let object = object.and_then(|o| scene.objects().name(o).zip(scene.objects().get(o)));
        let whole = scene.top("custom").map(|_| {
            let part = |n: &str| Some((n.into(), scene.top(n)?.clone()));
            ["custom", "custom_about"].into_iter().filter_map(part).collect()
        });
        let custom = match (object, &node) {
            (Some((_, o)), _) => custom_values(o.all()),
            (None, None) => whole.as_ref().map(custom_values).unwrap_or_default(),
            _ => vec![],
        };
        let addons = self.desk.addons().all();
        let (whose, name, icon) = match (object, &node) {
            (Some((id, o)), _) if o.node().is_none() => (id.clone(), scene.label(id).clone(), "outliner_ob_empty"),
            (Some((id, _)), _) if camera_of(&scene, id).is_some() => {
                (id.clone(), scene.label(id).clone(), "view_camera")
            }
            (Some((id, o)), _) if light_of(&scene, o).is_some() || sky_of(&scene, o).is_some() => {
                (id.clone(), scene.label(id).clone(), "outliner_ob_light")
            }
            (Some((id, o)), _) if smoke_of(&scene, o).is_some() || fog_of(&scene, o).is_some() => {
                (id.clone(), scene.label(id).clone(), "outliner_ob_volume")
            }
            (Some((id, _)), _) => (id.clone(), scene.label(id).clone(), "outliner_ob_mesh"),
            (None, Some(node)) => (node.clone(), scene.title(node).into(), "nodetree"),
            (None, None) => (Name::from(""), Name::from("Scene"), "grid"),
        };
        if self.sheet.fields_of != whose {
            self.sheet.fields.clear();
            self.sheet.fields_of = whose.clone();
        }
        let mut head = side.top(36.0).shrink(10.0, 0.0);
        head.left(crate::panels::LEAD - 10.0);
        let r = head.cut_right(28.0).center(28.0, 28.0);
        self.tool_button(ui, r, "panel_pin", if pin.is_some() { "pinned" } else { "unpinned" });
        ui.icon(head.left(20.0), icon, 16.0, t::AMBER);
        head.left(4.0);
        let many = object.is_some() && self.many();
        let more = match object {
            _ if pin.is_some() => String::new(),
            Some((_, o)) if !many && node.is_some() && o.node() != node.as_ref() => {
                node.as_ref().map_or(String::new(), |n| scene.title(n))
            }
            Some(_) if many => {
                let same = self.same.get();
                let hidden = match same.hidden {
                    many if many > 0 && same.fits(&self.now) => format!(", {many} hidden"),
                    _ => String::new(),
                };
                format!("{} objects change together{hidden}", self.now.picked.len())
            }
            None if self.now.nodes.len() > 1 => format!("and {} more", self.now.nodes.len() - 1),
            _ => String::new(),
        };
        let area = head;
        let w = ui.width(&more, Face::Plain, t::SMALL);
        ui.label(head.cut_right(w), &more, Face::Plain, t::SMALL, t::AMBER);
        ui.label(head, &name, Face::Strong, t::BODY, t::TEXT);
        if many {
            ui.say(Id::of("many").and("said"), Role::Label, &more, area, |_| {});
            let about = "The settings are those of the active object\nHold Alt to change only that one";
            ui.tip(Id::of("many"), area, ui.over(area), about);
        }
        let mut field = side.top(32.0).shrink(8.0, 2.0);
        let changed = field.cut_right(74.0);
        field.cut_right(4.0);
        if ui.toggle(
            Id::of("changed only"),
            changed,
            "Changed",
            "Only what is not as usual",
            self.sheet.changed_only,
        ) {
            self.sheet.changed_only = !self.sheet.changed_only;
        }
        let how = TextField {
            label: "Filter settings",
            face: Face::Plain,
            lines: false,
            framed: true,
        };
        match ui.text_field(Id::of("filter settings"), field, &self.sheet.filter, how) {
            Some(Typed::Now(text)) => self.sheet.filter = text,
            Some(Typed::Back(_)) => self.sheet.filter.clear(),
            _ => {}
        }
        side.top(4.0);
        side.cut_bottom(4.0);

        let told = self.told.get();
        // all of it as it is at this frame
        let whole = object.map(|(id, o)| (id, self.object_now(id, o)));
        let object = whole.as_ref().map(|(id, o)| (*id, o));
        let rules: Vec<Constraint> = object.map_or(vec![], |(_, o)| o.constraints().collect());
        let viewing = Viewing::of(&scene);
        let mut lines = Lines {
            wanted: half_width(&self.sheet.filter).to_lowercase(),
            changed: self.sheet.changed_only,
            hidden: 0,
            all: vec![],
        };
        if object.is_none() && node.is_none() {
            lines.all.push(Line::Note("Pick something to see its settings".into()));
            self.part(
                &mut lines,
                Of::Scene(&scene),
                "Units",
                unit_settings().iter().collect(),
                true,
            );
            for (part, all) in render_parts() {
                let before = lines.all.len();
                self.part(&mut lines, Of::Scene(&scene), part, all, false);
                let is_file = |l: &Line| matches!(l, Line::Set(_, s, _) if *s.id == *"output");
                if let Some(i) = lines.all[before..].iter().position(is_file) {
                    // where that is, or what is wrong with it, while it is typed
                    let said = self.desk.output_now(&self.now, self.time().frame);
                    let text = said.as_ref().map_or_else(|e| format!("{e:#}"), |file| file.clone());
                    let text = fitted(ui, &text, side.w - 36.0).into_iter().map(|line| match &said {
                        Ok(_) => Line::Note(line),
                        Err(_) => Line::Wrong(line, t::WARNING),
                    });
                    let at = before + i + 1;
                    lines.all.splice(at..at, text);
                }
            }
            self.part(
                &mut lines,
                Of::Scene(&scene),
                "Color Management",
                color_settings().iter().collect(),
                false,
            );
        }
        // Where it is comes first, then its shape, then what is changed less often.
        let parts = |first: bool| {
            let first_ones = ["Transform", "Origin", "Empty"];
            // what it weighs is told with its material
            object_settings().filter(move |(part, _)| first_ones.contains(part) == first && *part != "Weight")
        };
        let nothing = Args::default();
        if object.is_some_and(|(_, o)| o.unloaded().is_some()) && lines.all() {
            lines.all.push(Line::Note(
                "The views leave its shape out. It is all still there. The box is how large it was then".into(),
            ));
            lines.all.extend(command("load").map(|load| Line::Tool(load, &nothing)));
            lines.all.push(Line::Gap);
        }
        if let Some((id, o)) = object {
            for (part, all) in parts(true) {
                self.object_part(&mut lines, id, o, part, all);
            }
        }
        let group = node.as_ref().filter(|n| object.is_none() && scene.group(n).is_some());
        let promoted = group.map_or(vec![], |g| promoted(&scene, g));
        let inner: Vec<Arc<Node>> = promoted
            .iter()
            .filter_map(|(id, _)| Some(self.node_now(id, scene.nodes().get(id)?)))
            .collect();
        for ((id, setting), node) in promoted.iter().zip(&inner) {
            lines.all.push(Line::Set(Of::Node(id, node, None), setting, None));
        }
        if group.is_some() && promoted.is_empty() {
            let text = "Right-click a setting inside this group to show it here and on its card";
            lines.all.push(Line::Note(text.into()));
        }
        // a step of it that is picked comes first of all, whatever comes after it
        let last = object.filter(|_| node.is_some()).and_then(|(_, o)| o.node().cloned());
        let step = node.clone().filter(|n| last.as_ref().is_some_and(|last| last != n));
        let mut steps = last.or(node).map_or(vec![], |n| scene.steps(&n, STEPS));
        let has_more = steps.len() == STEPS;
        if let Some(step) = &step {
            steps.retain(|s| s != step);
            steps.insert(0, step.clone());
        }
        let title = |step: &Name| {
            let copy = scene.nodes().get(step).filter(|n| *n.kind == *CHANGE_COPY);
            let copy = copy
                .and_then(|n| n.setting("copy")?.text())
                .map(|copy| format!(" {copy}"));
            scene.title(step) + &copy.unwrap_or_default()
        };
        let titles: Vec<String> = steps.iter().map(title).collect();
        let whole = steps
            .iter()
            .filter_map(|n| scene.nodes().name(n).zip(scene.nodes().get(n)));
        let steps: Vec<(&Name, Arc<Node>)> = whole.map(|(id, node)| (id, self.node_now(id, node))).collect();
        // the node that says how its material looks, with its settings under those of the material
        let slots = object.map_or(vec![], |(_, o)| self.slots(&scene, o));
        let open = slots.iter().find(|slot| slot.open).map(|slot| &slot.material);
        let shown = object.and_then(|(_, o)| {
            let own = o.material().and_then(|id| scene.materials().full(id));
            own.or_else(|| scene.materials().full(open?))
        });
        let material = shown.map(|(_, m)| m);
        let on_top = shown.map_or(vec![], |of| self.on_top(&scene, of));
        let shader = material.and_then(|m| {
            let node = m.fed(SURFACE)?.0;
            scene.nodes().name(node).zip(scene.nodes().get(node))
        });
        let shader = shader.map(|(id, node)| (id, self.node_now(id, node), scene.title(id)));
        for (i, (id, node)) in steps.iter().enumerate() {
            let known = scene.kind(node);
            let all = known.iter().flat_map(|k| &k.settings);
            let goes = |s: &Setting| is_in_layers(node, &s.id) || is_left_over(s, node.setting(&s.id));
            let all = all
                .filter(|s| s.is_shown() && scene.reads(node, &s.id) && !goes(s))
                .collect();
            let before = lines.all.len();
            let of = Of::Node(id, node, object.map(|o| o.0));
            // what a camera is asked for most
            let often = ["camera_body", "camera_lens", "camera_focus"].contains(&&*node.kind);
            let open = self.part(&mut lines, of, &titles[i], all, i < 2 || often);
            if lines.all.len() > before {
                let mut about = vec![];
                if let Some((wrong, why)) = told.wrong.get(*id) {
                    let why = fitted(ui, why, side.w - 36.0);
                    about.extend(why.into_iter().map(|line| Line::Wrong(line, shade(wrong))));
                } else if let Some(facts) = told.facts.get(*id) {
                    let mut text = made_of(facts);
                    if let Some(around) = facts.bounds {
                        let around = around.map(|p| p.map(f64::from));
                        text += &format!(", {}", lengths_of(around, &self.unit("m")));
                    }
                    about.push(Line::Note(text));
                }
                if let Some((object, _)) = object {
                    let says = self.bevel_says(&scene, object, id);
                    let lines = says.iter().flat_map(|said| fitted(ui, said, side.w - 36.0));
                    about.extend(lines.collect::<Vec<_>>().into_iter().map(Line::Note));
                }
                about.extend(
                    told.simulations
                        .iter()
                        .filter(|s| s.nodes.contains(id))
                        .flat_map(|s| s.lines()),
                );
                lines.all.splice(before + 1..before + 1, about); // under its head
            }
            if open && lines.all() {
                if known.is_none() {
                    lines.all.push(Line::Note(
                        "Orrastra doesn't have this type yet. It is kept as it is".into(),
                    ));
                } else if known.is_some_and(|k| k.settings.is_empty()) {
                    lines.all.push(Line::Note("It has no settings".into()));
                }
                if *node.kind == *BEVEL
                    && ["edges", "edits"]
                        .iter()
                        .all(|id| node.setting(id).is_none_or(is_empty_list))
                {
                    lines.all.push(Line::Note(NO_EDGES.into()));
                }
            }
            if i == 0 && lines.all() {
                let shapes = object.map(|(object, _)| shared(&scene, self.time(), object, id, &self.unit("m")));
                lines.all.extend(shapes.into_iter().flatten().map(Line::Note));
            }
            if lines.all.len() > before {
                lines.all.push(Line::Gap);
            }
            if i == 0 && step.is_some() {
                let own = lines.all.split_off(before);
                lines.all.splice(0..0, own);
            }
        }
        if has_more {
            lines
                .all
                .push(Line::Note("The steps before these are in the Node Editor".into()));
        }
        if let Some((id, o)) = object {
            let size = scene.dimensions(o).or_else(|| {
                let [low, high] = told.facts.get(o.node()?)?.bounds?;
                Some(o.size_of((low.map(f64::from), high.map(f64::from))))
            });
            let longest = size.map_or(0.0, |s| s.into_iter().fold(0.0, f64::max));
            self.material_part(
                ui,
                &mut lines,
                (id, o, longest),
                &scene,
                shader.as_ref(),
                &slots,
                &on_top,
                side.w - 36.0,
            );
            self.rules(&mut lines, id, o, &rules);
            for (part, all) in parts(false) {
                self.object_part(&mut lines, id, o, part, all);
            }
        }
        if steps.first().is_some_and(|(_, node)| *node.kind == *CAMERA) {
            for part in view_settings().chunk_by(|a, b| a.part == b.part) {
                let all = part.iter().map(|s| &s.setting).collect();
                let before = lines.all.len();
                self.part(&mut lines, Of::Viewing(&viewing), part[0].part, all, false);
                if lines.all.len() > before {
                    lines.all.push(Line::Gap);
                }
            }
        }
        if !custom.is_empty() {
            let of = Of::Custom(object.map(|o| o.0), &custom);
            let before = lines.all.len();
            let open = self.part(&mut lines, of, "Custom", custom.iter().map(|c| &c.0).collect(), true);
            if open && lines.all() && many {
                lines
                    .all
                    .push(Line::Note("These are of the active object alone".into()));
            }
            if lines.all.len() > before {
                lines.all.push(Line::Gap);
            }
        }
        for addon in addons.iter().filter(|a| a.on && a.broken.is_none()) {
            self.addon_parts(ui, &mut lines, addon, side.w - 36.0);
        }
        if !lines.all() {
            let mut row = side.top(26.0).shrink(10.0, 2.0);
            let clear = row.cut_right(54.0);
            let text = match lines.hidden {
                0 => "Filtered: nothing is hidden".into(),
                many => format!("Filtered: {many} hidden"),
            };
            ui.label(row, &text, Face::Plain, t::SMALL, t::AMBER);
            if ui.button(Id::of("clear filter"), clear, "Clear", false) {
                self.sheet.filter.clear();
                self.sheet.changed_only = false;
                ui.focus = None;
                ui.again(0.0);
            }
        }
        let mut all = Vec::with_capacity(lines.all.len());
        for line in lines.all {
            match line {
                Line::Note(text) if ui.width(&text, Face::Plain, t::SMALL) > side.w - 36.0 => {
                    let text = fitted(ui, &text, side.w - 36.0).into_iter();
                    all.extend(text.map(|line| Line::Wrong(line, t::TEXT_FAINT)));
                }
                line => all.push(line),
            }
        }
        let lines = all;
        let height = lines.iter().map(Line::height).sum();
        let me = Id::of(("settings", &*whose));
        if self.sheet.adding.as_ref().is_some_and(|(_, had)| rules.len() > *had) {
            self.sheet.adding = None;
            let last = lines.iter().rposition(|l| matches!(l, Line::Rule(..))).unwrap_or(0);
            let from = lines[..last].iter().map(Line::height).sum::<f32>();
            ui.scroll_to(me, side, from, from + side.h);
            ui.again(0.0);
        } else if self
            .sheet
            .adding
            .as_ref()
            .is_some_and(|(id, _)| object.is_none_or(|o| o.0 != id))
        {
            self.sheet.adding = None;
        }
        // Tab has to reach what is out of sight
        let tabs = ui.keys.iter().any(|k| k.key == "Tab");
        ui.scroll(me, side, height, |ui, mut y| {
            let seen = ui.clipped();
            for (i, line) in lines.iter().enumerate() {
                let r = rect(side.x + 8.0, y, side.w - 20.0, line.height());
                y += line.height();
                if !tabs && (r.bottom() < seen.y - 60.0 || r.y > seen.bottom() + 60.0) {
                    continue;
                }
                match line {
                    Line::Head {
                        id,
                        of,
                        title,
                        all,
                        open,
                    } => {
                        if self.head(ui, r, *id, *of, title, all, *open) {
                            if ui.input.ctrl {
                                // only this one
                                for line in &lines {
                                    if let Line::Head { id, .. } = line {
                                        self.folded.insert(*id, false);
                                    }
                                }
                                self.folded.insert(*id, true);
                            } else {
                                self.folded.insert(*id, !open);
                            }
                            ui.again(0.0);
                        }
                    }
                    Line::Rule(object, c, open) => {
                        if self.rule_head(ui, r, object, c, *open) {
                            self.folded.insert(rule_id(object, c), !open);
                            ui.again(0.0);
                        }
                    }
                    Line::More(object, c) => self.rule_add(ui, r, *c, object),
                    Line::Set(of, s, n) => self.setting(ui, r, Id::of("settings"), *of, s, *n),
                    Line::Tool(command, args) => {
                        let id = Id::of(("addon tool", command.id, Value::Map(args.0.clone()).write_short()));
                        let name = command.name.trim_end_matches("...");
                        if ui.button(id, r.shrink(8.0, 2.0), name, false) {
                            match (command.refuses)(&self.now) {
                                Some(why) => self.desk.tell(why, true),
                                None if args.0.is_empty() => self.go(ui, command.id),
                                None => self.desk.ask(Ask {
                                    id: command.id.into(),
                                    args: (*args).clone(),
                                    drag: None,
                                }),
                            }
                        }
                        ui.tip(id, r, ui.over(r), command.help);
                    }
                    Line::Note(text) => {
                        ui.label(r.shrink(8.0, 0.0), text, Face::Plain, t::SMALL, t::TEXT_FAINT);
                    }
                    Line::Wrong(text, color) => {
                        ui.label(r.shrink(8.0, 0.0), text, Face::Plain, t::SMALL, *color);
                        ui.say(Id::of(("line", i)), Role::Label, text, r, |_| {});
                    }
                    Line::Material(id, object) => self.material_row(ui, r, id, object.material()),
                    Line::Slot(slot) => self.slot_row(ui, r, slot),
                    Line::Fed(id, material, what) => self.fed_row(ui, r, id, material, what),
                    Line::OnTop(one) => self.on_top_row(ui, r, one),
                    Line::AddOnTop(material) => self.add_on_top_row(ui, r, material),
                    Line::Gap => {}
                }
            }
        });
        let typing = ui.is_typing() && ui.focus.is_some_and(|f| self.sheet.fields.contains_key(&f));
        self.sheet.typed_for = typing.then_some((whose, name));
    }

    /// Has jobs work out what differs among all that is picked.
    fn keep_same(&mut self) {
        if !self.many() {
            return;
        }
        // what differs has time to wait until it stands still
        let time = match (&self.same_for.1, self.look.plays) {
            (Some(last), true) => last.1,
            _ => self.time(),
        };
        let key = (
            self.now.version,
            time,
            self.now.active.clone(),
            Arc::as_ptr(&self.now.picked).cast::<()>() as usize,
        );
        if self.same_for.1.as_ref() != Some(&key) {
            self.same_for = (self.same_for.0 + 1, Some(key));
        }
        let state = self.now.clone();
        self.same
            .keep_up(&self.desk, "Settings", (self.same_for.0, 0, 0), move |_, job| {
                Same::of(&state, time, job)
            });
    }

    /// Says so when what was being typed has nothing left to go to.
    fn gone(&mut self, scene: &Scene) {
        if let Some((id, name)) = self.sheet.typed_for.take()
            && !id.is_empty()
            && scene.objects().get(&id).is_none()
            && scene.nodes().get(&id).is_none()
        {
            let text = format!("{name} is gone, and what you were typing with it");
            self.desk.tell(&text, true);
        }
    }

    /// The line that folds a part. True when it was clicked.
    #[allow(clippy::too_many_arguments)] // it is what the line shows
    fn head(&mut self, ui: &mut Ui, r: Rect, id: Id, of: Of, title: &str, all: &[&Setting], open: bool) -> bool {
        let touch = ui.press(id, r);
        ui.fill(
            r.shrink(0.0, 2.0),
            if touch.hover { t::ROW_PICKED } else { t::CARD },
            t::RADIUS,
        );
        let mut inner = r.shrink(8.0, 0.0);
        let icon = if open { "tria_down" } else { "tria_right" };
        ui.icon(inner.left(14.0), icon, 14.0, t::TEXT);
        inner.left(5.0);
        let w = ui.label(inner, title, Face::Strong, t::BODY, t::TEXT);
        inner.left(w + 8.0);
        if let Some((step, have)) = self.shared_by(of) {
            let all = self.now.picked.len();
            let text = if have < all {
                format!("{have} of {all} have this step")
            } else {
                String::new()
            };
            ui.label(inner, &text, Face::Plain, t::SMALL, t::AMBER);
            ui.tip(id, r, touch.hover, &format!("{title}\n{step}"));
        } else if let Of::Node(name, ..) = of
            && !is_id(name)
        {
            ui.label(inner, name, Face::Plain, t::SMALL, t::TEXT_OFF);
        } else if let Of::Addon(addon) = of
            && *addon.name != *title
        {
            ui.label(inner, &addon.name, Face::Plain, t::SMALL, t::TEXT_OFF);
        }
        ui.say(id, Role::Button, title, r, |n| {
            n.set_expanded(open);
            n.add_action(Action::Click);
        });
        self.head_menu(ui, r, id, of, title, all);
        touch.clicked
    }

    /// How many of all that is picked have this step, and what to say about it.
    fn shared_by(&self, of: Of) -> Option<(&'static str, usize)> {
        let Of::Node(step, _, Some(_)) = of else { return None };
        let same = self.same.get();
        (self.many() && same.fits(&self.now)).then(|| {
            let about = "A change goes to the same step of every picked object that has it";
            (about, same.have(step))
        })
    }

    /// What can be done with a whole part of the settings.
    fn head_menu(&mut self, ui: &mut Ui, r: Rect, id: Id, of: Of, title: &str, all: &[&Setting]) {
        let menu = id.and("menu");
        // the dimensions are the scale once more
        let all: Vec<&Setting> = all.iter().copied().filter(|s| s.id != DIMENSIONS.id).collect();
        ui.asks_menu(menu, r);
        if let Some(text) = ui.pasted_text(id) {
            let mirrored = std::mem::take(&mut self.mirrors);
            self.paste_part(of, title, &all, &text, mirrored);
        }
        if !ui.is_open(menu) || all.is_empty() {
            return;
        }
        let one = self.alone(of);
        let place = title == "Transform";
        let line = |text, help, off, line| Item {
            text,
            help,
            off,
            line,
            ..Item::default()
        };
        let mirror = "Of the other side: X, and the rotation with it, the other way round";
        let mut items = vec![
            line("Copy All of These", "Every setting of this part, as text", None, false),
            line("Paste", "Those that this part has too", None, false),
            line(
                "Paste Mirrored",
                mirror,
                (!place).then_some("Only a Transform has a side"),
                false,
            ),
            line(
                "Copy to Selected",
                "All of these, to every object that is picked",
                one,
                true,
            ),
            line("Reset All of These", "Back to the defaults", None, true),
        ];
        let change = match of {
            Of::Node(id, node, _) if *node.kind == *CHANGE_COPY => Some(id),
            _ => None,
        };
        if change.is_some() {
            items.push(line(
                "Remove This Change",
                "The copy is as all the others again",
                None,
                false,
            ));
        }
        let written = all.iter().filter_map(|s| Some((s.id.clone(), self.value(of, s)?)));
        match ui.menu(menu, &items) {
            Some(0) => ui.asks.copy = Some(Value::Map(written.collect()).write_short()),
            Some(i @ (1 | 2)) => {
                self.mirrors = i == 2;
                ui.paste_into(id);
            }
            Some(3) => {
                let (ids, values): (Vec<Name>, Vec<Value>) = written.unzip();
                self.set(of, &ids, Value::List(values.into()), "set", None, true);
            }
            Some(4) => {
                let ids: Vec<Name> = all.iter().map(|s| s.id.clone()).collect();
                self.set(of, &ids, Value::Null, "default", None, !ui.input.alt);
            }
            Some(5) => {
                let node = change.map_or(Value::Null, |id| Value::Text(id.clone()));
                self.desk.run("dissolve_nodes", [("nodes", node)]);
            }
            _ => {}
        }
    }

    /// Why a value can't go to all that is picked.
    fn alone(&self, of: Of) -> Option<&'static str> {
        match () {
            () if !of.is_shared() => Some("Other objects don't have these"),
            () if !self.many() => Some("Only one object is picked"),
            () => None,
        }
    }

    fn paste_part(&self, of: Of, title: &str, all: &[&Setting], text: &str, mirrored: bool) {
        let Ok(Value::Map(mut new)) = Value::read(text.trim()) else {
            self.desk
                .tell("What was copied is not a part of the settings. Copy one first", true);
            return;
        };
        if mirrored {
            mirror(&mut new);
        }
        // also what doesn't show here now: a rotation comes with the mode it is written in
        let part = object_settings().find(|(part, _)| matches!(of, Of::Object(..)) && *part == title);
        let takes = |id: &Name| match part {
            Some((_, whole)) => whole.iter().any(|s| s.id == *id),
            None => all.iter().any(|s| s.id == *id),
        };
        let new: Vec<_> = new
            .iter()
            .filter(|(id, _)| takes(id))
            .map(|(id, value)| (id.clone(), value.clone()))
            .collect();
        let locked = new.iter().filter(|(id, _)| of.locked(id)).count();
        let (ids, values): (Vec<Name>, Vec<Value>) = new.into_iter().filter(|(id, _)| !of.locked(id)).unzip();
        match () {
            () if ids.is_empty() && locked > 0 => self.desk.tell("All of these are locked here", true),
            () if ids.is_empty() => {
                let text = format!("What was copied has nothing that {title} takes");
                self.desk.tell(&text, true);
            }
            () => {
                self.set(of, &ids, Value::List(values.into()), "set", None, true);
                if locked > 0 {
                    self.desk.note(&format!("{locked} of these are locked and stay"));
                }
            }
        }
    }

    fn is_open(&self, head: Id, usual: bool, lines: &Lines) -> bool {
        !lines.all() || *self.folded.get(&head).unwrap_or(&usual)
    }

    /// The lines of an object's constraints.
    fn rules<'a>(&self, lines: &mut Lines<'a>, id: &'a Name, object: &'a Arc<Object>, all: &'a [Constraint]) {
        for c in all {
            let of = Of::Rule(id, object, c);
            let title = c.kind().map_or("", |k| k.name);
            let settings = c
                .kind()
                .into_iter()
                .flat_map(|k| k.settings.iter().filter(|s| k.reads(&s.id, c)));
            let settings: Vec<&Setting> = settings.collect();
            let shown: Vec<&Setting> = settings
                .iter()
                .copied()
                .filter(|s| self.fits(lines, of, title, s))
                .collect();
            lines.hidden += settings.len() - shown.len();
            if !lines.all() && shown.is_empty() {
                continue;
            }
            let open = self.is_open(rule_id(id, c), true, lines);
            lines.all.push(Line::Rule(id, c, open));
            if open {
                shown.into_iter().for_each(|s| lines.set(of, s));
                if c.kind().is_some_and(|k| k.id == "child_of") && lines.all() {
                    lines.all.push(Line::More(id, Some(c)));
                }
            }
            lines.all.push(Line::Gap);
        }
        if lines.all() || !lines.changed && "add constraint".contains(&lines.wanted) {
            lines.all.push(Line::More(id, None));
            lines.all.push(Line::Gap);
        }
    }

    /// The lines of one part. Whether it is open.
    pub(crate) fn part<'a>(
        &self,
        lines: &mut Lines<'a>,
        of: Of<'a>,
        title: &'a str,
        all: Vec<&'a Setting>,
        open: bool,
    ) -> bool {
        // folded by type, so that every Box is as the last one was left
        let id = match of {
            Of::Node(id, node, _) => Id::of(("open", &*node.kind)).and(lines.again(of, id)),
            _ => Id::of(("part", title)),
        };
        let some = !all.is_empty();
        let shown: Vec<&Setting> = all.iter().copied().filter(|s| self.fits(lines, of, title, s)).collect();
        lines.hidden += all.len() - shown.len();
        if !lines.all() && shown.is_empty() || !some && !matches!(of, Of::Node(..)) {
            return false;
        }
        let open = self.is_open(id, open, lines);
        lines.all.push(Line::Head {
            id,
            of,
            title,
            all,
            open,
        });
        if open {
            shown.into_iter().for_each(|s| lines.set(of, s));
        }
        open
    }

    /// The panels of an add-on.
    fn addon_parts<'a>(&self, ui: &mut Ui, lines: &mut Lines<'a>, addon: &'a Addon, wide: f32) {
        let of = Of::Addon(addon);
        for panel in &addon.panels {
            let setting = |row: &PanelRow| match row {
                PanelRow::Setting(id) => addon.settings.iter().find(|s| s.id == *id),
                _ => None,
            };
            let all: Vec<&Setting> = panel.rows.iter().filter_map(setting).collect();
            let fits = |lines: &Lines, s| self.fits(lines, of, &panel.name, s) || self.fits(lines, of, &addon.name, s);
            let some = all.iter().filter(|s| fits(lines, s)).count();
            lines.hidden += all.len() - some;
            let named = [&panel.name, &addon.name].map(|n| n.to_lowercase().contains(&lines.wanted));
            let named = !lines.changed && named.contains(&true);
            if some == 0 && !named {
                continue;
            }
            let id = Id::of(("addon", &*addon.id, &*panel.name));
            let open = self.is_open(id, true, lines);
            let title = &panel.name;
            lines.all.push(Line::Head {
                id,
                of,
                title,
                all,
                open,
            });
            for row in panel.rows.iter().filter(|_| open) {
                match row {
                    PanelRow::Text(text) if named => {
                        lines.all.extend(fitted(ui, text, wide).into_iter().map(Line::Note));
                    }
                    PanelRow::Button(command, args) if named => lines.all.push(Line::Tool(command, args)),
                    _ => {
                        if let Some(s) = setting(row).filter(|s| fits(lines, s)) {
                            lines.set(of, s);
                        }
                    }
                }
            }
            lines.all.push(Line::Gap);
        }
    }

    pub(crate) fn fits(&self, lines: &Lines, of: Of, title: &str, s: &Setting) -> bool {
        let wanted = &lines.wanted;
        let named = |t: &str| t.to_lowercase().contains(wanted);
        (wanted.is_empty() || named(&s.name) || named(title) || named(&s.help))
            && (!lines.changed || s.id != DIMENSIONS.id && self.value(of, s).is_some_and(|v| v != s.default))
    }

    /// The lines of one part of an object's settings.
    fn object_part<'a>(
        &self,
        lines: &mut Lines<'a>,
        id: &'a Name,
        object: &'a Arc<Object>,
        part: &'static str,
        all: &'static [Setting],
    ) {
        // an empty has no shape its origin could be a point of
        let empty = object.node().is_none();
        let shapeless = object.node().is_none_or(|node| never_a_shape(&self.now.scene, node));
        if part == "Empty" && !empty || part == "Origin" && shapeless {
            return;
        }
        let mut all: Vec<&Setting> = all.iter().filter(|s| of_use(object, s)).collect();
        if part == "Transform" && !shapeless {
            all.push(&DIMENSIONS);
        }
        let before = lines.all.len();
        let open = matches!(part, "Transform" | "Origin" | "Empty");
        if self.part(lines, Of::Object(id, object), part, all, open) && lines.all() {
            let notes = about(&self.now.scene, object, part);
            lines.all.extend(notes.into_iter().map(Line::Note));
        }
        if lines.all.len() > before {
            lines.all.push(Line::Gap);
        }
    }

    /// The value of a setting now. None for a size that isn't known.
    fn value(&self, of: Of, s: &Setting) -> Option<Value> {
        let now = match of {
            Of::Node(_, node, _) => node.setting(&s.id),
            Of::Object(_, object) if s.id == DIMENSIONS.id => {
                return self.now.scene.dimensions(object).map(Value::from);
            }
            Of::Object(_, object) => object.setting(&s.id),
            Of::Rule(.., c) => c.setting(&s.id),
            Of::Scene(scene) if of_render(&s.id).is_some() => return Some(scene.render_setting(&s.id).clone()),
            Of::Scene(scene) => return Some(scene.own_setting(s)),
            Of::Viewing(all) => all.get(&s.id),
            Of::Custom(_, all) => all.iter().find(|(own, _)| own.id == s.id).map(|(_, value)| value),
            Of::Addon(addon) => addon.set.get(&s.id),
            Of::Material(_, material) => material.setting(&s.id),
        };
        Some(now.unwrap_or(&s.default).clone())
    }

    /// How big an object with worked out steps came out. None until that is known.
    fn measured(&self, object: &Object) -> Option<Value> {
        let [low, high] = *self.told.get().sizes.get(object.node()?)?;
        Some(object.size_of((low, high)).into())
    }

    /// What a setting comes to when another one says it, and which: a lens is as long, or sees as wide, as the other makes it.
    fn follows(&self, of: Of, s: &Setting) -> Option<(Value, &'static str)> {
        let Of::Node(id, node, object) = of else { return None };
        if *node.kind != *"camera_lens" || !["focal", "angle"].contains(&&*s.id) {
            return None;
        }
        let scene = &self.now.scene;
        // the sensor is a setting of the body, a step before the lens
        let steps = scene.steps(id, STEPS).into_iter().rev();
        let steps = steps.filter_map(|step| Some(self.node_now(&step, scene.nodes().get(&step)?)));
        let steps: Vec<Arc<Node>> = steps.collect();
        let settings = steps.iter().filter_map(|n| n.all().map("params"));
        let mut lens = Lens::of(settings.flat_map(|all| all.iter()));
        // a number that comes by a wire is only in what was worked out
        if scene.wires_in(id).any(|w| *w.into != *"camera" && !w.muted())
            && let Some(shot) = object.and_then(|o| self.shot_of(o, self.time()))
        {
            lens = shot.lens;
        }
        match (&*s.id, lens.word("lens_unit") == "angle") {
            ("focal", true) => Some((
                lens.focal(1.0).into(),
                "Field of View says it. To set it here, choose millimetres as Lens Unit",
            )),
            ("angle", false) => Some((
                lens.spread(1.0).into(),
                "Focal Length says it. To set it here, choose angle as Lens Unit",
            )),
            _ => None,
        }
    }

    /// Whether a wire brings what this setting would give.
    fn wired(&self, of: Of, s: &Setting) -> bool {
        match of {
            Of::Node(id, ..) => self.now.scene.wires_in(id).any(|w| w.into == s.id && !w.muted()),
            Of::Material(_, material) => {
                let node = material.fed(&s.id);
                node.is_some_and(|(node, _)| self.now.scene.nodes().get(node).is_some())
            }
            _ => false,
        }
    }

    /// How a setting with this unit is shown and typed.
    pub fn unit<'a>(&'a self, unit: &'a str) -> Unit<'a> {
        shown_unit(&self.units, unit)
    }

    /// Changes settings, or numbers of them, from any field that shows them: of all that is picked, or only of this one.
    /// `value` is for all of them, or has one for each.
    pub(crate) fn set(&self, of: Of, params: &[Name], value: Value, how: &str, drag: Option<u64>, all: bool) {
        let one = |n: &Name| Value::Text(n.clone());
        let param = match params {
            [one_param] => one(one_param),
            many => Value::List(many.iter().map(one).collect()),
        };
        // one value for one setting, also where a list of one came
        let value = match (&value, params) {
            (Value::List(l), [_]) if how == "set" && l.len() == 1 => l[0].clone(),
            _ => value,
        };
        let many = all && self.many();
        let (id, whose) = match of {
            Of::Custom(object, _) => {
                for (name, value) in self.whole_values(of, params, &value, how) {
                    let object = object.map(|o| ("object".into(), one(o)));
                    let args = [("name".into(), Value::Text(name)), ("value".into(), value)];
                    self.desk.ask(Ask {
                        id: "set_custom".into(),
                        args: args.into_iter().chain(object).collect(),
                        drag,
                    });
                }
                return;
            }
            Of::Addon(addon) => {
                for (name, value) in self.whole_values(of, params, &value, how) {
                    self.desk.addons().set_setting(&self.desk, &addon.id, &name, value);
                }
                return;
            }
            Of::Viewing(_) => {
                let new = self.whole_values(of, params, &value, how).into_iter().collect();
                self.desk.ask(Ask {
                    id: "set_view_settings".into(),
                    args: [("settings".into(), Value::Map(new))].into_iter().collect(),
                    drag,
                });
                return;
            }
            Of::Scene(_) => {
                for (i, param) in params.iter().enumerate() {
                    let own = unit_settings().iter().chain(color_settings()).find(|s| s.id == *param);
                    let s = own.or_else(|| of_render(param));
                    let value = match (how, &value) {
                        ("default", _) => s.map_or(Value::Null, |s| s.default.clone()),
                        (_, Value::List(l)) => l.get(i).cloned().unwrap_or(Value::Null),
                        _ => value.clone(),
                    };
                    self.desk.ask(Ask {
                        id: sets_own(param).into(),
                        args: [(param.clone(), value)].into_iter().collect(),
                        drag,
                    });
                }
                return;
            }
            Of::Object(..) if many => ("set_object_param", vec![("object", names(&self.now.picked))]),
            Of::Object(id, _) | Of::Rule(id, ..) => ("set_object_param", vec![("object", one(id))]),
            Of::Node(id, _, Some(_)) if many => (
                "set_node_param",
                vec![("node", one(id)), ("objects", names(&self.now.picked))],
            ),
            Of::Node(id, ..) => ("set_node_param", vec![("node", one(id))]),
            Of::Material(id, _) => ("set_material_param", vec![("material", one(id))]),
        };
        let args = whose
            .into_iter()
            .chain([("param", param), ("value", value), ("how", how.into())]);
        self.desk.ask(Ask {
            id: id.into(),
            args: args.map(|(n, v)| (n.into(), v)).collect(),
            drag,
        });
    }

    /// What becomes of custom values and those of add-ons, which are only ever set whole: `params` can be numbers of them.
    fn whole_values(&self, of: Of, params: &[Name], value: &Value, how: &str) -> Vec<(Name, Value)> {
        let all: Vec<&Setting> = match of {
            Of::Custom(_, all) => all.iter().map(|(s, _)| s).collect(),
            Of::Addon(addon) => addon.settings.iter().collect(),
            Of::Viewing(_) => view_settings().iter().map(|s| &s.setting).collect(),
            _ => vec![],
        };
        let mut new: Vec<(Name, Value)> = vec![];
        for (i, param) in params.iter().enumerate() {
            let part = |s: &Setting| (0..s.wide()).find(|i| s.wide() > 1 && s.channel(*i) == *param);
            let Some(s) = all.iter().find(|s| s.id == *param || part(s).is_some()) else {
                continue;
            };
            let part = part(s);
            let known = new.iter().position(|(id, _)| *id == s.id);
            let at = known.unwrap_or_else(|| {
                new.push((s.id.clone(), self.value(of, s).unwrap_or(Value::Null)));
                new.len() - 1
            });
            let to = match value {
                Value::List(l) if params.len() > 1 => l.get(i).cloned().unwrap_or(Value::Null),
                one => one.clone(),
            };
            let made = |old: &Value, usual: &Value| match (how, old.number(), to.number()) {
                ("default", ..) => usual.clone(),
                ("add", Some(x), Some(by)) => (x + by).into(),
                ("times", Some(x), Some(by)) => (x * by).into(),
                // a whole number stays one
                (_, Some(_), Some(x)) if matches!(old, Value::Int(_)) && x.fract() == 0.0 => (x as i64).into(),
                _ => to.clone(),
            };
            let old = &mut new[at].1;
            *old = match (part, old.list()) {
                (Some(part), Some(l)) => {
                    let usual = s.default.list().and_then(|d| d.get(part)).unwrap_or(&Value::Null);
                    let one = |(i, v): (usize, &Value)| if i == part { made(v, usual) } else { v.clone() };
                    Value::List(l.iter().enumerate().map(one).collect())
                }
                _ => made(old, &s.default),
            };
        }
        new
    }

    /// Does what the person did to one number of a setting.
    fn change(&mut self, ui: &mut Ui, id: Id, of: Of, s: &Setting, i: usize, change: Change) {
        let mut params = vec![of.path(&s.channel(i))];
        if matches!(s.kind, Kind::Color(_)) {
            params.clear(); // the number of it that was typed in says which
        }
        for id in &change.also {
            params.extend(self.sheet.fields.get(id).filter(|p| !params.contains(p)).cloned());
        }
        let all = !ui.input.alt;
        let several = params.len() > 1 || all && self.many() && of.is_shared();
        let drag = change.drag;
        let driven = of.says(&of.channel(s, i)).is_some();
        match &change.what {
            What::Says(text) => return self.set_expression(of, &params, text, Value::Null, all),
            What::To(x) if driven => return self.set_expression(of, &params, "", (*x).into(), all),
            What::Default if driven => return self.set_expression(of, &params, "", Value::Null, all),
            _ => {}
        }
        let set = |params: &[Name], value: Value, how: &str| self.set(of, params, value, how, drag, all);
        match change.what {
            What::To(x) => set(&params, x.into(), "set"),
            What::Slide { to, .. } if !several => set(&params, to.into(), "set"),
            What::Slide { to, by } => {
                // sizes keep their proportions, places their distances
                let (range, from) = (range(s), to - by);
                let size = range.is_some_and(|r| r.min >= 0.0) && &*s.unit == "m" && from > 0.0;
                if size {
                    set(&params, (to / from).into(), "times");
                } else {
                    set(&params, by.into(), "add");
                }
            }
            What::Add(by) => set(&params, by.into(), "add"),
            What::Times(by) => set(&params, by.into(), "times"),
            What::Default => set(&params, Value::Null, "default"),
            What::Row(all) => {
                let wide = s.wide();
                let from = if all.len() == wide { 0 } else { i };
                if from + all.len() > wide {
                    ui.remark(
                        id,
                        &format!("These are {} numbers, and {} takes {wide}", all.len(), s.name),
                    );
                    return;
                }
                let params: Vec<Name> = (from..from + all.len()).map(|i| of.path(&s.channel(i))).collect();
                set(&params, Value::List(all.into_iter().map(Value::from).collect()), "set");
            }
            What::Back(_) => drag.into_iter().for_each(|d| self.desk.take_back(d)),
            What::Says(_) => {} // done above
        }
    }

    /// For [`crate::Window::places`]: a row that is scrolled away is none to take hold of.
    fn last_number(&mut self, ui: &Ui, row: Rect) {
        let shown = row.both(&ui.clipped());
        if shown.h > 0.0 {
            self.number_area = shown;
        }
    }

    /// Gives numbers an expression, or with an empty one takes it away.
    fn set_expression(&self, of: Of, params: &[Name], text: &str, value: Value, all: bool) {
        let one = |n: &Name| Value::Text(n.clone());
        let many = all && self.many();
        let whose = match of {
            Of::Scene(_) | Of::Viewing(_) | Of::Custom(..) | Of::Addon(_) | Of::Material(..) => return,
            Of::Object(..) if many => vec![("object", names(&self.now.picked))],
            Of::Object(id, _) | Of::Rule(id, ..) => vec![("object", one(id))],
            Of::Node(id, _, Some(_)) if many => vec![("node", one(id)), ("objects", names(&self.now.picked))],
            Of::Node(id, ..) => vec![("node", one(id))],
        };
        let what = [("param", names(params)), ("text", text.into()), ("value", value)];
        let args = whose.into_iter().chain(what).map(|(n, v)| (n.into(), v)).collect();
        self.desk.ask(Ask {
            id: "set_expression".into(),
            args,
            drag: None,
        });
    }

    fn driven(&self, of: Of, s: &Setting, i: usize) -> Option<Driven> {
        if !of.can_have_expressions() || s.id == DIMENSIONS.id || range(s).is_none() {
            return None;
        }
        let channel = of.channel(s, i);
        let mut driven = Driven {
            scene: self.now.scene.clone(),
            time: self.time(),
            id: of.id().clone(),
            is_node: matches!(of, Of::Node(..)),
            now: None,
            wrong: None,
            channel,
        };
        if let Some(text) = of.says(&driven.channel) {
            driven.wrong = driven.gives(text).err();
            driven.now = Some(text.clone());
        }
        Some(driven)
    }

    /// What a constraint says in place of each number of an object's place, by the channel, and the constraint's name.
    fn overruled(&self, of: Of, channel: &str) -> Option<&'static str> {
        let Of::Object(id, object) = of else { return None };
        if object.constraints().all(|c| c.muted()) {
            return None;
        }
        let scene = &self.now.scene;
        let time = self.time();
        let now = (scene.stamp(), time.frame.to_bits(), id.clone());
        let mut known = self.overruled.borrow_mut();
        if known.0.as_ref() != Some(&now) {
            *known = (Some(now), places(scene, time).overruled(id));
        }
        let (_, by) = known.1.iter().find(|(c, _)| c == channel)?;
        Some(object.constraints().nth(*by)?.kind()?.name)
    }

    /// One row: a setting with its name, its field and its menu, in any rectangle. `at` is what the rectangle is part of,
    /// so that the same setting can show in two places.
    pub fn setting(&mut self, ui: &mut Ui, r: Rect, at: Id, of: Of, s: &Setting, n: Option<usize>) {
        let known = self.value(of, s);
        let follows = self.follows(of, s);
        let measured = || match of {
            Of::Object(_, object) if s.id == DIMENSIONS.id => self.measured(object),
            _ => None,
        };
        let now = follows.as_ref().map(|f| f.0.clone());
        let now = now.or(known.clone()).or_else(measured);
        let is_measured = known.is_none() && now.is_some();
        let now = now.unwrap_or(s.default.clone());
        let id = at.and(("set", std::mem::discriminant(&of), of.id(), &*of.path(&s.id), n));
        let mut body = r;
        let r = if is_drawn(of, s) { body.top(28.0) } else { r };
        let mut row = r.shrink(6.0, 1.0);
        if let Of::Custom(object, _) = of {
            let at = row.cut_right(24.0).center(20.0, 20.0);
            if ui.tool(id.and("remove"), at, "cancel", "Remove this value", false, None) {
                let object = object.map_or(Value::Null, |o| Value::Text(o.clone()));
                let args = [("name", Value::Text(s.id.clone())), ("object", object)];
                self.desk.run("remove_custom", args);
            }
        }
        let mark = row.cut_right(MARK).center(14.0, 14.0);
        self.key_mark(ui, r, mark, of, s, n);
        let three = s.wide() == 3 && matches!(s.kind, Kind::Numbers(_));
        let title = row.left(match () {
            () if is_drawn(of, s) => row.w * 0.25,
            () if three => row.w * 0.3,
            () => row.w * 0.42,
        });
        row.left(6.0);
        let text = match n {
            // in frames, and as cameras say it
            None if *s.id == *"shutter" => match now.number() {
                Some(frames) => format!("{} ({}°)", s.name, (frames * 3600.0).round() / 10.0),
                None => s.name.to_string(),
            },
            None => s.name.to_string(),
            Some(0) => format!("{} {}", s.name, axis(s, 0)),
            Some(i) => axis(s, i),
        };
        if known.as_ref().is_some_and(|k| *k != s.default) && s.id != DIMENSIONS.id {
            ui.fill(rect(r.x, r.y + 5.0, 2.0, r.h - 10.0), t::TEXT, 1.0);
        }
        ui.label(title, &text, Face::Plain, t::BODY, t::TEXT_SOFT);
        let label = match n {
            Some(i) => format!("{} {}", s.name, axis(s, i)),
            None => s.name.to_string(),
        };
        let locked = of.locked(&s.id);
        let off = match () {
            () if locked => Some("It is locked. Right-click it to unlock it"),
            () if of.has_expression(&s.id)
                && (s.id == DIMENSIONS.id || !matches!(s.kind, Kind::Number(_) | Kind::Numbers(_))) =>
            {
                Some("An expression says what this is. Right-click it to take that away")
            }
            () if is_measured => Some("Its steps make it this big. Change them, or Scale"),
            () if known.is_none() => Some("How big this is isn't known yet"),
            () if self.wired(of, s) => Some("What is wired into it counts instead"),
            () if follows.is_some() => follows.map(|f| f.1),
            () => None,
        };
        let same = self.same.get();
        let compares = matches!(of, Of::Object(..) | Of::Node(_, _, Some(_))) && self.many() && same.fits(&self.now);
        let step = match of {
            Of::Node(step, ..) => Some(step),
            _ => None,
        };
        let differs = |i: usize| compares && same.differs(step, &s.channel(i));
        let any = (0..s.wide()).any(differs);
        let units = self.units.clone();
        let measure = match of {
            Of::Node(node, _, object) => Measure::of(&self.now.scene, node, object, &s.id, self.time()),
            _ => None,
        };
        let unit = match &measure {
            Some(measure) => light_unit(measure, &s.unit),
            None => shown_unit(&units, &s.unit),
        };
        // a number that something else has a say in
        let edge = |i: usize| match self.keys_of(of, s, (s.wide() > 1).then_some(i)) {
            _ if self.overruled(of, &of.channel(s, i)).is_some() => Some(t::OVERRULED),
            Some(keys) if keys.keyed => Some(t::KEYED),
            _ => None,
        };
        let edges: Vec<_> = (0..s.wide()).map(edge).collect();
        if ui.over(r) && !ui.is_typing() {
            let part = n.unwrap_or(((ui.mouse().map_or(0.0, |m| m[0] - row.x) / row.w * 3.0).max(0.0) as usize).min(2));
            let about = part.min(s.wide().saturating_sub(1));
            let by = self.overruled(of, &of.channel(s, about));
            let by = by.map(|by| {
                format!("{by} puts something else here. Switch it off or lower its Influence to see this number")
            });
            let keyed = || {
                (edges.get(about) == Some(&Some(t::KEYED)))
                    .then(|| "It has keys: a change sets one at this frame".into())
            };
            let more = by.or_else(keyed);
            ui.tip(
                id.and("tip"),
                r,
                true,
                &tip(
                    of,
                    s,
                    part,
                    &now,
                    unit,
                    any,
                    off.or(more.as_deref()),
                    self.driven(of, s, part.min(s.wide().saturating_sub(1))),
                ),
            );
        }
        let on_title = ui.over(title);
        self.setting_menu(ui, r, id, of, s, n, &now, off, unit);

        let driven: Vec<Option<Driven>> = (0..s.wide().min(PARTS.len())).map(|i| self.driven(of, s, i)).collect();
        let shown: Vec<_> = driven
            .iter()
            .map(|d| move || d.as_ref().map_or(String::new(), Driven::shown))
            .collect();
        let tries: Vec<_> = driven
            .iter()
            .map(|d| move |text: &str| d.as_ref().map_or(Err(String::new()), |d| d.tries(text)))
            .collect();
        let says = |i: usize| {
            let driven = driven.get(i)?.as_ref()?;
            Some(Says {
                now: driven.now.as_ref().map(|_| &shown[i] as &dyn Fn() -> String),
                wrong: driven.wrong.as_deref(),
                tries: &tries[i],
            })
        };
        let numeric = |range: &'_ Range, i: usize| Numeric {
            says: says(i),
            mixed: differs(i) || any && matches!(s.kind, Kind::Color(_)),
            off,
            edge: edges.get(i).copied().flatten(),
            zero: s.at_zero(),
            // what is set whole can't slide along with others
            group: (!matches!(of, Of::Custom(..) | Of::Addon(_))).then(|| Id::of((of.id(), &*s.unit))),
            rungs: if *s.id == *"fstop" { &F_STOPS } else { &[] },
            ..numeric(range, unit)
        };
        match (&s.kind, n) {
            (Kind::Number(range) | Kind::Numbers(range), _) if !three => {
                self.last_number(ui, row);
                let i = n.unwrap_or(0);
                let x = match &now {
                    Value::List(l) => l.get(i).and_then(Value::number),
                    v => v.number(),
                };
                let how = Numeric {
                    name: Some(title),
                    ..numeric(range, i)
                };
                self.sheet.fields.insert(id, of.path(&s.channel(i)));
                if let Some(change) = ui.number(id, row, &label, x.unwrap_or_default(), &how) {
                    self.change(ui, id, of, s, i, change);
                }
            }
            (Kind::Numbers(range), _) => {
                self.last_number(ui, row);
                let all: [f64; 3] = now.numbers().unwrap_or_default();
                if ui.over(r) && !ui.is_typing() {
                    if ui.key("Ctrl+Alt+C") || on_title && ui.key("Ctrl+C") {
                        ui.asks.copy = Some(exact(&now, unit));
                    }
                    if on_title && ui.key("Backspace") && off.is_none() {
                        self.set(of, &[of.path(&s.id)], Value::Null, "default", None, !ui.input.alt);
                    }
                    if on_title && ui.key("Ctrl+V") && off.is_none() {
                        ui.paste_into(id.and(0));
                    }
                }
                let w = (row.w - 8.0) / 3.0;
                let along = [id.and(1), id.and(2)];
                let slides = !matches!(of, Of::Custom(..) | Of::Addon(_));
                for (i, x) in all.into_iter().enumerate() {
                    let field = row.left(w);
                    let me = id.and(i);
                    let how = Numeric {
                        name: (i == 0).then_some(title),
                        along: if i == 0 && slides { &along } else { &[] },
                        ..numeric(range, i)
                    };
                    self.sheet.fields.insert(me, of.path(&s.channel(i)));
                    if let Some(change) = ui.number(me, field, &format!("{label} {}", axis(s, i)), x, &how) {
                        self.change(ui, me, of, s, i, change);
                    }
                    row.left(4.0);
                }
            }
            (Kind::Color(range), _) => {
                let rgb = now.numbers().unwrap_or_default();
                for (i, name) in ["Red", "Green", "Blue"].into_iter().enumerate() {
                    self.sheet.fields.insert(id.and(name), of.path(&s.channel(i)));
                }
                if let Some(change) = ui.color(id, row, &label, rgb, &numeric(range, 0)) {
                    match change.what {
                        // one color for all of them, not one number for each
                        What::Row(all) => {
                            let value = Value::List([Value::List(all.into_iter().map(Value::from).collect())].into());
                            let ids = &[of.path(&s.id)];
                            self.set(of, ids, value, "set", change.drag, !ui.input.alt);
                        }
                        What::Default => {
                            let ids = &[of.path(&s.id)];
                            self.set(of, ids, Value::Null, "default", None, !ui.input.alt);
                        }
                        What::Back(_) => change.drag.into_iter().for_each(|d| self.desk.take_back(d)),
                        What::Says(_) => self.change(ui, id, of, s, 0, change),
                        _ => {}
                    }
                }
            }
            (Kind::Drawn(what), _) if is_drawn(of, s) => {
                let off = off.or(differs(0)
                    .then_some("It is not the same on all that is picked. Backspace gives all of them the usual one"));
                self.drawn_field(ui, id, [row, body.shrink(6.0, 0.0)], of, s, *what, &now, off);
            }
            _ if off.is_some() => {
                ui.framed(row, t::PANEL, t::EDGE, t::RADIUS);
                let text = self.words_for(s, &now);
                ui.label(row.shrink(8.0, 0.0), &text, Face::Plain, t::BODY, t::TEXT_OFF);
                ui.say(id, Role::TextInput, &label, row, |n| {
                    n.set_value(text);
                    n.set_disabled();
                });
            }
            _ => self.other(ui, id, row, of, s, &now, &label, &differs),
        }
        if locked {
            let at = rect(title.right() - 10.0, title.y, 12.0, title.h);
            ui.icon(at, "locked", 12.0, t::AMBER);
        }
    }

    /// The fields that hold no number.
    #[allow(clippy::too_many_arguments)] // it is one half of `setting`
    fn other(
        &mut self,
        ui: &mut Ui,
        id: Id,
        mut row: Rect,
        of: Of,
        s: &Setting,
        now: &Value,
        label: &str,
        differs: &dyn Fn(usize) -> bool,
    ) {
        let all = !ui.input.alt;
        let mine = &[of.path(&s.id)];
        if ui.over(row) && !ui.is_typing() && !ui.something_open() {
            if ui.key("Backspace") {
                self.set(of, mine, Value::Null, "default", None, all);
            }
            if ui.key("Ctrl+C") {
                ui.asks.copy = Some(self.words_for(s, now));
            }
            if ui.key("Ctrl+V") {
                ui.paste_into(id);
            }
        }
        if let Some(text) = ui.pasted_text(id) {
            self.paste(ui, id, of, s, &text);
        }
        match &s.kind {
            Kind::Switch => {
                let on = *now == Value::Bool(true);
                if ui.check(id, row, label, on) {
                    self.switch(ui, of, of.path(&s.id), !on);
                }
                if differs(0) {
                    row.left(26.0);
                    ui.label(row, "differs", Face::Plain, t::SMALL, t::TEXT_OFF);
                }
            }
            Kind::Switches => {
                let short = if *s.id == *"parent_takes" {
                    ["Loc", "Rot", "Scale"]
                } else {
                    ["X", "Y", "Z"]
                };
                let on = now.list().unwrap_or_default();
                let w = (row.w - 8.0) / 3.0;
                for (i, (short, on)) in short.into_iter().zip(on).enumerate() {
                    let on = *on == Value::Bool(true);
                    let shown = if differs(i) {
                        format!("{short} ≠")
                    } else {
                        short.to_owned()
                    };
                    if ui.toggle(id.and(i), row.left(w), &shown, &format!("{label} {short}"), on) {
                        self.switch(ui, of, of.path(&s.channel(i)), !on);
                    }
                    row.left(4.0);
                }
            }
            Kind::Choice(all_names) => {
                let names: Vec<&Name> = all_names
                    .iter()
                    .filter(|c| is_offered(&s.id, c) || Some(&***c) == now.text())
                    .collect();
                let items: Vec<Item> = names
                    .iter()
                    .map(|c| Item {
                        text: choice_name(all_names, shown_choice(&s.id, c)),
                        ..Item::default()
                    })
                    .collect();
                let at = names.iter().position(|c| Some(&***c) == now.text());
                let at = at.filter(|_| !differs(0)).unwrap_or(names.len());
                if let Some(i) = ui.choice(id, row, label, &items, at) {
                    self.set(of, mine, Value::Text((*names[i]).clone()), "set", None, all);
                }
                if differs(0) {
                    ui.label(row.shrink(8.0, 0.0), "differs", Face::Plain, t::BODY, t::TEXT_OFF);
                }
            }
            Kind::Drawn(DrawnAs::Curve) if now.text() == Some("") && !differs(0) => {
                if ui.button(id, row, "Add Curve", false) {
                    self.set(of, mine, "0,0 1,1".into(), "set", None, all);
                }
            }
            Kind::Object => self.object_field(ui, id, row, of, s, now, label, differs(0)),
            Kind::Collection => {
                let scene = self.now.scene.clone();
                let sets = scene.collections().in_order();
                let mut items = vec![Item {
                    text: "None",
                    ..Item::default()
                }];
                items.extend(sets.iter().map(|(id, c)| Item {
                    text: c.label().unwrap_or(id),
                    ..Item::default()
                }));
                let none = now.text().is_none_or(|t| t.is_empty());
                let at = sets
                    .iter()
                    .position(|(id, _)| Some(&***id) == now.text())
                    .map(|i| i + 1);
                let at = at.or(none.then_some(0)).filter(|_| !differs(0)).unwrap_or(items.len());
                if let Some(i) = ui.choice(id, row, label, &items, at) {
                    let id = i.checked_sub(1).map(|i| sets[i].0.clone()).unwrap_or_default();
                    self.set(of, mine, Value::Text(id), "set", None, all);
                }
                if at == items.len() {
                    let text = if differs(0) { "differs" } else { "It is gone" };
                    ui.label(row.shrink(8.0, 0.0), text, Face::Plain, t::BODY, t::TEXT_OFF);
                }
            }
            Kind::Parts => {
                let none = row.cut_right(24.0);
                let any = now.list().is_some_and(|l| !l.is_empty());
                if any && ui.tool(id.and("none"), none, "cancel", "Clear\nNo part", false, None) {
                    self.set(of, mine, Value::List([].into()), "set", None, all);
                }
                ui.framed(row, t::PANEL, t::EDGE, t::RADIUS);
                let (text, color) = match any {
                    _ if differs(0) => ("differs".into(), t::TEXT_OFF),
                    true => (self.words_for(s, now), t::VALUE),
                    false => ("None".into(), t::TEXT_OFF),
                };
                ui.label(row.shrink(8.0, 0.0), &text, Face::Plain, t::BODY, color);
                ui.say(id, Role::Label, label, row, |n| n.set_value(text));
            }
            Kind::Strokes => {
                let words = match now.map().map_or(0, |all| all.iter().count()) {
                    _ if differs(0) => "differs".into(),
                    0 => "None yet".into(),
                    1 => "1 stroke".into(),
                    many => format!("{many} strokes"),
                };
                ui.label(row, &words, Face::Plain, t::BODY, t::TEXT_OFF);
            }
            _ => {
                // Text, and what has no field of its own yet: as it is written in the file.
                let written = if differs(0) {
                    "differs".into()
                } else {
                    match self.words_for(s, now) {
                        none if none == "[]" => "None yet".into(), // tools fill it
                        words => words,
                    }
                };
                let how = TextField {
                    label,
                    face: Face::Plain,
                    lines: false,
                    framed: true,
                };
                self.sheet.fields.insert(id, of.path(&s.id));
                if let Of::Node(node, its, _) = of
                    && names_a_file(&its.kind, &s.id)
                {
                    let choose = row.cut_right(26.0);
                    if ui.tool(id.and("choose"), choose, "file_folder", "Choose a File", false, None) {
                        self.file_for = Some((node.clone(), s.id.clone()));
                        self.file = Some(File::Setting);
                    }
                }
                if let Some(Typed::Done(text) | Typed::Enter(text)) = ui.text_field(id, row, &written, how)
                    && text != written
                {
                    let written = matches!(now, Value::List(_) | Value::Map(_));
                    let plain =
                        matches!(s.kind, Kind::Text | Kind::Drawn(_)) && !written || matches!(now, Value::Text(_));
                    let value = Value::read(&text).ok().filter(|_| !plain);
                    let value = value.unwrap_or_else(|| text.as_str().into());
                    self.set(of, mine, value, "set", None, all);
                }
            }
        }
    }

    /// Turns a switch. Those the mouse is swept over in one go are one step.
    fn switch(&mut self, ui: &mut Ui, of: Of, channel: Name, on: bool) {
        let key = (ui.drag, of.id().clone());
        if self.swept.0 != key || !ui.held(Button::Left) {
            self.swept = (key, vec![]);
        }
        self.swept.1.push(channel);
        let drag = ui.held(Button::Left).then_some((1 << 60) + ui.drag);
        self.set(of, &self.swept.1, on.into(), "set", drag, !ui.input.alt);
    }

    /// A value as text, to read and to copy.
    fn words_for(&self, s: &Setting, now: &Value) -> String {
        match now {
            Value::List(all) if matches!(s.kind, Kind::Parts) => {
                // "1 face", "2 points, 3 edges"
                let kind = |v: &Value| {
                    let word = |m: &Map| m.text("kind").map(|k| k.to_string());
                    let other = |m: &Map| ["step", "copy"].into_iter().find(|k| m.get(k).is_some());
                    let named = v.map().and_then(|m| word(m).or_else(|| Some(other(m)?.into())));
                    named.unwrap_or_else(|| "part".into())
                };
                let kinds: Vec<String> = all.iter().map(kind).collect();
                let many = |what: &str| kinds.iter().filter(|k| *k == what).count();
                let each = ["point", "edge", "face", "part", "step", "copy"].map(|what| (many(what), what));
                let each = each.into_iter().filter(|(many, _)| *many > 0);
                each.map(|(many, what)| match (many, what) {
                    (2.., "copy") => format!("{} copies", grouped(many as u64)),
                    _ => counted(many, what),
                })
                .collect::<Vec<_>>()
                .join(", ")
            }
            Value::Text(object) if matches!(s.kind, Kind::Object) => self.now.scene.label(object).to_string(),
            Value::Text(id) if matches!(s.kind, Kind::Collection) => {
                let one = self.now.scene.collections().get(id);
                one.and_then(|c| c.label()).unwrap_or(id).to_string()
            }
            Value::Text(text) => text.to_string(),
            Value::Bool(on) => if *on { "On" } else { "Off" }.into(),
            Value::Null => String::new(),
            v => v.write_short(),
        }
    }

    /// Takes text for a setting that holds no number.
    pub(crate) fn paste(&self, ui: &mut Ui, id: Id, of: Of, s: &Setting, text: &str) {
        let text = text.trim();
        let value = match (&s.kind, text.to_lowercase().as_str()) {
            (Kind::Switch, "on" | "true" | "1") => true.into(),
            (Kind::Switch, "off" | "false" | "0") => false.into(),
            (Kind::Object | Kind::Collection | Kind::Text | Kind::Drawn(_), _) => text.into(),
            _ => Value::read(text).unwrap_or_else(|_| text.into()),
        };
        // the name of an object is looked up where the scene is changed
        match s.refuses(&value) {
            Some(why) => ui.remark(id, &format!("{why}. What was copied is: {text}")),
            None => self.set(of, &[of.path(&s.id)], value, "set", None, !ui.input.alt),
        }
    }

    /// A field that names an object: a list to choose from, a dropper to click one, and an x to have none.
    #[allow(clippy::too_many_arguments)] // it is one of the fields of `other`
    fn object_field(
        &mut self,
        ui: &mut Ui,
        id: Id,
        mut row: Rect,
        of: Of,
        s: &Setting,
        now: &Value,
        label: &str,
        differs: bool,
    ) {
        let all = !ui.input.alt;
        let mine = &[of.path(&s.id)];
        let object = now.text().filter(|t| !t.is_empty());
        let (whole, carried) = (row, self.carried_onto(ui, row));
        if let Some(Carried::Here(object)) = &carried {
            self.set(of, mine, Value::Text(object.clone()), "set", None, all);
        }
        let dropper = row.cut_right(26.0);
        let takes = self.dropper.as_ref().is_some_and(|d| d.field == id);
        let help = "Pick by Clicking\nClick an object in the view or in the list. Escape leaves it as it is";
        if ui.tool(id.and("dropper"), dropper, "eyedropper", help, takes, None) {
            self.dropper = (!takes).then(|| Dropper {
                field: id,
                object: of.id().clone(),
                setting: of.path(&s.id),
                name: s.name.clone(),
            });
        }
        if object.is_some() {
            let none = row.cut_right(24.0);
            if ui.tool(id.and("none"), none, "cancel", "Clear\nNo object", false, None) {
                self.set(of, mine, "".into(), "set", None, all);
            }
        }
        let touch = ui.press(id, row);
        if touch.clicked {
            ui.open(id, row);
        }
        let edge = if touch.hover { t::BUTTON_EDGE } else { t::EDGE };
        ui.framed(row, t::INPUT, edge, t::RADIUS);
        let missing = object.is_some_and(|o| self.now.scene.objects().get(o).is_none());
        let (text, color) = match object {
            _ if differs => ("differs".into(), t::TEXT_OFF),
            None => ("None".into(), t::TEXT_OFF),
            Some(o) if missing => (format!("{o} is missing"), t::ERROR),
            Some(_) => (self.words_for(s, now), t::VALUE),
        };
        ui.label(row.shrink(8.0, 0.0), &text, Face::Plain, t::BODY, color);
        ui.say(id, Role::ComboBox, label, row, |n| {
            n.set_value(text);
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
        });
        match carried {
            Some(Carried::Near) => ui.framed(whole, Color::NONE, t::AMBER.thin(0.6), t::RADIUS),
            Some(Carried::Over) => ui.framed(whole, t::AMBER.thin(0.15), t::AMBER, t::RADIUS),
            Some(Carried::Here(_)) | None => {}
        }
        if !ui.is_open(id) {
            return;
        }
        // a job looks through the names: there can be very many
        let query = half_width(ui.query());
        if self.named_for.1 != (self.now.version, query.clone()) {
            self.named_for = (self.named_for.0 + 1, (self.now.version, query.clone()));
        }
        let (scene, wanted) = (self.now.scene.clone(), query.clone());
        self.named
            .keep_up(&self.desk, "Names", (self.named_for.0, 0, 0), move |_, job| {
                Named::find(&scene, wanted, job)
            });
        let named = self.named.get();
        if named.query != query && ui.key("Return") {
            // faster than the list: the name itself says which
            self.set(of, mine, query.as_str().into(), "set", None, all);
            ui.shut();
            return;
        }
        let items: Vec<Item> = named
            .all
            .iter()
            .filter(|(object, _)| object != of.id())
            .map(|(object, label)| Item {
                text: label,
                on: (Some(&**object) == now.text()).then_some(true),
                ..Item::default()
            })
            .collect();
        if let Some(i) = ui.found(id, &items) {
            let mut others = named.all.iter().filter(|(object, _)| object != of.id());
            if let Some((object, _)) = others.nth(i) {
                self.set(of, mine, Value::Text(object.clone()), "set", None, all);
            }
        }
    }

    /// Gives what was clicked to the field with the dropper. False when there is none.
    pub fn drop_on(&mut self, found: Option<&Name>) -> bool {
        let Some(dropper) = self.dropper.take() else {
            return false;
        };
        let Some(object) = found else {
            self.dropper = Some(dropper); // beside everything: go on
            return true;
        };
        let scene = self.now.scene.clone();
        let (objects, nodes) = (scene.objects(), scene.nodes());
        let to = || Value::Text(object.clone());
        if let Some((id, node)) = nodes.name(&dropper.object).zip(nodes.get(&dropper.object)) {
            let ids = std::slice::from_ref(&dropper.setting);
            self.set(Of::Node(id, node, None), ids, to(), "set", None, true);
        } else if let Some((id, record)) = objects.name(&dropper.object).zip(objects.get(&dropper.object)) {
            let ids = std::slice::from_ref(&dropper.setting);
            self.set(
                Of::Object(id, record),
                ids,
                to(),
                "set",
                None,
                constraint_of(&dropper.setting).is_none(), // that is this object's alone
            );
        }
        true
    }

    /// What a right click on a setting offers.
    #[allow(clippy::too_many_arguments)] // it is one half of `setting`
    fn setting_menu(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        id: Id,
        of: Of,
        s: &Setting,
        n: Option<usize>,
        now: &Value,
        off: Option<&str>,
        unit: Unit,
    ) {
        let menu = id.and("menu");
        if ui.asks_menu(menu, r) {
            // over one of three numbers, it is about that one
            let mut fields = r.shrink(6.0, 1.0);
            fields.cut_right(MARK);
            let x = (ui.start[0] - fields.x) / fields.w;
            let on_one = matches!(s.kind, Kind::Numbers(_)) && s.wide() == 3 && x > 0.3;
            self.menu_part = n.or(on_one.then_some((((x - 0.3) / 0.7 * 3.0) as usize).min(2)));
        }
        if !ui.is_open(menu) {
            return;
        }
        let part = self.menu_part.filter(|_| s.wide() > 1);
        let whole = part.is_none();
        let locked = of.locked(&s.id);
        let one_part = part.map(|i| axis(s, i)).unwrap_or_default();
        let [reset, copy] = ["Reset", "Copy"].map(|w| format!("{w} {one_part}").trim_end().to_owned());
        let several = s.wide() > 1 && !matches!(s.kind, Kind::Color(_));
        let single = self.alone(of);
        let same = (*now == s.default && s.id != DIMENSIONS.id).then_some("It is as usual");
        let can_lock = of.is_shared() && s.id != DIMENSIONS.id;
        let target = now.text().filter(|t| self.now.scene.objects().get(t).is_some());
        let mut items = vec![];
        let mut add = |what: Do, text, help, keys, off, line| {
            items.push((
                what,
                Item {
                    text,
                    help,
                    keys,
                    off,
                    line,
                    ..Item::default()
                },
            ));
        };
        if s.id != DIMENSIONS.id {
            add(
                Do::Reset(part),
                &reset,
                "Back to the default",
                "Backspace",
                off.or(same),
                false,
            );
            if several && !whole {
                add(
                    Do::Reset(None),
                    "Reset All",
                    "Back to the default",
                    "",
                    off.or(same),
                    false,
                );
            }
        }
        add(Do::Copy(part), &copy, "As text, with every digit", "Ctrl+C", None, true);
        if several && !whole {
            add(
                Do::Copy(None),
                "Copy All",
                "As text, with every digit",
                "Ctrl+Alt+C",
                None,
                false,
            );
        }
        add(Do::Paste, "Paste", "One value, or all of them", "Ctrl+V", off, false);
        if of.is_shared() {
            let help = "Gives every picked object this value";
            add(Do::Share, "Copy to Selected", help, "", single, false);
        }
        if can_lock {
            let help = "Nothing changes a locked setting. The lock is saved with the scene";
            let text = if locked { "Unlock" } else { "Lock" };
            add(Do::Lock(!locked), text, help, "", None, true);
        }
        if matches!(s.kind, Kind::Object) {
            let none = target.is_none().then_some("It names no object that is there");
            add(Do::Jump, "Jump to Target", "Picks the object it names", "", none, true);
        }
        let group = match of {
            Of::Node(node, ..) => self.now.scene.group_of(node),
            _ => None,
        };
        if let Some(group) = group {
            let shown = promoted(&self.now.scene, group)
                .iter()
                .any(|(node, p)| node == of.id() && p.id == s.id);
            let text = if shown {
                "Hide on the Group"
            } else {
                "Show on the Group"
            };
            add(
                Do::Promote,
                text,
                "The card of its group shows this setting too",
                "",
                None,
                true,
            );
        }
        if let Of::Material(_, material) = of
            && matches!(s.kind, Kind::Number(_) | Kind::Color(_))
            && !s.id.starts_with("made_of.")
            && (!s.id.starts_with("finishes.") || s.id.ends_with(".amount"))
        {
            let fed = material.fed(&s.id).is_some();
            let none = self.now.nodes.is_empty().then_some(NONE_PICKED);
            let help = "What that node gives counts instead of this value";
            add(Do::Feed, "Take It from Picked Node", help, "", none, true);
            if fed {
                add(
                    Do::Unfed,
                    "Take the Node Away",
                    "This value counts again",
                    "",
                    None,
                    false,
                );
            }
        }
        let numbers = range(s).is_some() && of.can_have_expressions() && s.id != DIMENSIONS.id;
        if numbers {
            if part.is_some() || s.wide() == 1 {
                let help = "Paste it into another number, and that one follows this";
                add(Do::Link(part.unwrap_or(0)), "Copy Link", help, "", None, true);
            }
            if of.has_expression(&s.id) {
                let help = "The setting stays as it is now";
                add(Do::Free(part), "Take the Expression Away", help, "", None, false);
            }
        }
        // over one of three numbers it is about that one, elsewhere about all three
        if let Some(keys) = self.keys_of(of, s, part) {
            let (text, help) = match keys.here {
                true => ("Delete Key Here", "Takes the key at this frame away"),
                false => ("Set Key Here", "Keeps this value at this frame"),
            };
            let does = command(if keys.here { "delete_key" } else { "insert_key" });
            let key = does.map_or("", |c| self.chosen.key(c));
            add(Do::Key(part, !keys.here), text, help, key, off, true);
        }
        if script_of(of, s, now).is_some() {
            let help = "The line that gives it this value, to run in the Python panel";
            add(Do::Line, "Copy as Script", help, "", None, true);
        }
        let on_top = script_of(of, s, now).is_none();
        add(
            Do::Script,
            "Copy Script Name",
            "What a script calls it",
            "",
            None,
            on_top,
        );
        let key = command("help_here").map_or("", |c| self.chosen.key(c));
        add(
            Do::Help,
            "Help on This",
            "All there is to say about it",
            key,
            None,
            false,
        );
        let shown: Vec<Item> = items.iter().map(|(_, i)| i.clone()).collect();
        let Some(chosen) = ui.menu(menu, &shown) else { return };
        let all = !ui.input.alt;
        let mine = &[of.path(&s.id)];
        match items[chosen].0 {
            Do::Reset(part) => {
                let param = of.path(&part.map_or(s.id.clone(), |i| s.channel(i)));
                self.set(of, &[param], Value::Null, "default", None, all);
            }
            Do::Copy(part) => {
                let one = part.and_then(|i| now.list()?.get(i)).unwrap_or(now);
                let number = range(s).is_some();
                ui.asks.copy = Some(if number {
                    exact(one, unit)
                } else {
                    self.words_for(s, now)
                });
            }
            Do::Paste => ui.paste_into(match part {
                Some(i) if n.is_none() => id.and(i),
                None if n.is_none() && s.wide() == 3 && matches!(s.kind, Kind::Numbers(_)) => id.and(0),
                _ => id,
            }),
            Do::Share => {
                let value = Value::List([now.clone()].into());
                self.set(of, mine, value, "set", None, true);
            }
            Do::Lock(on) => self.lock(of, &s.id, on, all),
            Do::Jump => {
                if let Some(target) = target {
                    self.select(&[target.into()], "new");
                }
            }
            Do::Promote => {
                let args = [("node", of.id()), ("param", &s.id)];
                self.does("promote_param", args.map(|(n, v)| (n, Value::Text(v.clone()))));
            }
            Do::Link(i) => ui.asks.copy = Some(link(of.id(), &of.channel(s, i))),
            Do::Free(part) => {
                let has = |i: &usize| part.is_none_or(|p| p == *i) && of.says(&of.channel(s, *i)).is_some();
                let params: Vec<Name> = (0..s.wide()).filter(has).map(|i| of.path(&s.channel(i))).collect();
                if !params.is_empty() {
                    self.set_expression(of, &params, "", Value::Null, all);
                }
            }
            Do::Feed => self.feed(of.id(), &s.id, self.now.nodes.last()),
            Do::Unfed => self.feed(of.id(), &s.id, None),
            Do::Key(part, on) => self.key(of, s, part, on),
            Do::Line => ui.asks.copy = script_of(of, s, now),
            Do::Help => {
                let about = part.unwrap_or(0);
                let driven = self.driven(of, s, about);
                let text = tip(of, s, about, now, unit, false, off, driven);
                self.help = Some(Help::Text(text));
                ui.ids_of(0, |ui| ui.open_at_mouse(Id::of("help")));
            }
            Do::Script => ui.asks.copy = Some(of.path(&part.map_or(s.id.clone(), |i| s.channel(i))).to_string()),
        }
    }

    fn lock(&self, of: Of, setting: &Name, on: bool, all: bool) {
        let one = |n: &Name| Value::Text(n.clone());
        let what = [("param", one(setting)), ("on", on.into())];
        let many = all && self.many();
        let (id, whose) = match of {
            Of::Scene(_) | Of::Viewing(_) | Of::Rule(..) | Of::Custom(..) | Of::Addon(_) | Of::Material(..) => return,
            Of::Object(..) if many => ("lock_object_param", vec![("object", names(&self.now.picked))]),
            Of::Object(id, _) => ("lock_object_param", vec![("object", one(id))]),
            Of::Node(id, _, Some(_)) if many => (
                "lock_node_param",
                vec![("node", one(id)), ("objects", names(&self.now.picked))],
            ),
            Of::Node(id, ..) => ("lock_node_param", vec![("node", one(id))]),
        };
        self.desk.ask(Ask {
            id: id.into(),
            args: whose.into_iter().chain(what).map(|(n, v)| (n.into(), v)).collect(),
            drag: None,
        });
    }
}

/// A line of the menu of a setting. The number is which of several it is about.
#[derive(Clone, Copy)]
enum Do {
    Reset(Option<usize>),
    Copy(Option<usize>),
    Paste,
    Share,
    Lock(bool),
    Jump,
    Promote,
    Link(usize),
    /// Has no expression from then on.
    Free(Option<usize>),
    /// A node gives a setting of a material, or none does any more.
    Feed,
    Unfed,
    /// Sets a key at this frame, or takes it away.
    Key(Option<usize>, bool),
    /// The command that gives it its value.
    Line,
    Script,
    Help,
}

/// A setting of renders, by its id.
fn of_render(id: &str) -> Option<&'static Setting> {
    render_settings().iter().map(|(_, s)| s).find(|s| *s.id == *id)
}

/// The settings of renders in their parts, by the names those have in the panel.
fn render_parts() -> Vec<(&'static str, Vec<&'static Setting>)> {
    let mut parts: Vec<(&str, Vec<&Setting>)> = vec![];
    for (part, setting) in render_settings() {
        match parts.last_mut().filter(|(last, _)| last == part) {
            Some((_, all)) => all.push(setting),
            None => parts.push((part, vec![setting])),
        }
    }
    parts
}

/// The command that changes one of the scene's own settings.
fn sets_own(id: &str) -> &'static str {
    match color_settings().iter().any(|s| *s.id == *id) {
        true => "set_colors",
        false if of_render(id).is_some() => "set_render_settings",
        false => "set_units",
    }
}

/// The line of a script that gives a setting the value it has.
fn script_of(of: Of, s: &Setting, now: &Value) -> Option<String> {
    let text = |n: &Name| Value::Text(n.clone());
    let set = |what: &str| vec![(what.into(), text(of.id())), ("param".into(), text(&of.path(&s.id)))];
    let (id, args) = match of {
        Of::Addon(_) => return None,
        Of::Object(..) | Of::Rule(..) => ("set_object_param", set("object")),
        Of::Node(..) => ("set_node_param", set("node")),
        Of::Material(..) => ("set_material_param", set("material")),
        Of::Scene(_) => {
            let args = [(s.id.clone(), now.clone())].into_iter().collect();
            return Some(line(command(sets_own(&s.id))?, &args));
        }
        Of::Viewing(_) => {
            let one = Value::Map([(s.id.clone(), now.clone())].into_iter().collect());
            let args = [("settings".into(), one)].into_iter().collect();
            return Some(line(command("set_view_settings")?, &args));
        }
        Of::Custom(object, _) => {
            let whose = object.map(|o| ("object".into(), text(o)));
            let name = ("name".into(), text(&s.id));
            ("set_custom", whose.into_iter().chain([name]).collect())
        }
    };
    let args = args.into_iter().chain([("value".into(), now.clone())]).collect();
    Some(line(command(id)?, &args))
}

/// A field that waits for a click on an object.
pub struct Dropper {
    field: Id,
    object: Name,
    setting: Name,
    /// What it is asked for: "Parent".
    pub name: Name,
}

/// What the settings panel shows, from top to bottom.
pub(crate) struct Lines<'a> {
    pub(crate) wanted: String,
    pub(crate) changed: bool,
    /// How many settings the filter leaves out.
    pub(crate) hidden: usize,
    pub(crate) all: Vec<Line<'a>>,
}

impl<'a> Lines<'a> {
    fn set(&mut self, of: Of<'a>, s: &'a Setting) {
        match s.kind {
            // three stand beside each other
            Kind::Numbers(_) if s.wide() != 3 => {
                self.all.extend((0..s.wide()).map(|n| Line::Set(of, s, Some(n))));
            }
            _ => self.all.push(Line::Set(of, s, None)),
        }
    }

    /// Nothing is filtered.
    pub(crate) fn all(&self) -> bool {
        self.wanted.is_empty() && !self.changed
    }

    /// The how manieth of its type a step is.
    fn again(&self, of: Of, id: &Name) -> usize {
        let Of::Node(_, node, _) = of else { return 0 };
        let same = |l: &&Line| matches!(l, Line::Head { of: Of::Node(other, n, _), .. } if n.kind == node.kind && *other != id);
        self.all.iter().filter(same).count()
    }
}

/// The settings of nodes inside that a group shows, called as it calls them.
pub(crate) fn promoted(scene: &Scene, group: &Name) -> Vec<(Name, Setting)> {
    let one = |(node, setting, label): (Name, Name, Option<Name>)| {
        let kind = scene.nodes().get(&node).and_then(|n| scene.kind(n))?;
        let mut setting = kind.setting(&setting)?.clone();
        setting.name = label.filter(|l| !l.is_empty()).unwrap_or(setting.name);
        Some((node, setting))
    };
    shown_settings(scene, group).into_iter().filter_map(one).collect()
}

/// What a person calls one number of several.
pub fn axis(s: &Setting, i: usize) -> String {
    // a pair is a place or a size on a face: people call those X and Y, whatever a script calls them
    if matches!(s.kind, Kind::Numbers(_)) && s.wide() == 2 {
        let of_a_box = *s.id == *"span";
        return if of_a_box { ["Width", "Height"] } else { ["X", "Y"] }[i].into();
    }
    let channel = s.channel(i);
    channel.rsplit('.').next().unwrap_or_default().to_uppercase()
}

fn range(s: &Setting) -> Option<&Range> {
    match &s.kind {
        Kind::Number(r) | Kind::Numbers(r) | Kind::Color(r) => Some(r),
        _ => None,
    }
}

/// The name of a layer and whether it is on are said in its row of the list: these settings are the old app's.
fn is_in_layers(node: &Node, setting: &str) -> bool {
    let is_layer = node.kind.starts_with("paint_");
    is_layer && setting == "name" || (is_layer || node.kind.starts_with("mask_")) && setting == "enabled"
}

/// How a unit of a setting is shown in a scene with these units.
pub fn shown_unit<'a>(units: &'a Units, unit: &'a str) -> Unit<'a> {
    match unit {
        "m" => Unit {
            kept: "m",
            shown: &units.length,
            scale: units.scale,
            split: units.separate,
            more: &[],
        },
        "°" => Unit {
            shown: &units.angle,
            ..Unit::plain("°")
        },
        _ => Unit::plain(unit),
    }
}

/// How the strength of a light is shown.
pub fn light_unit<'a>(measure: &'a Measure, unit: &'a str) -> Unit<'a> {
    Unit {
        shown: &measure.shown,
        more: &measure.units,
        ..Unit::plain(unit)
    }
}

/// A number, or several, with every digit and the unit.
pub(crate) fn exact(value: &Value, unit: Unit) -> String {
    let whole = Range {
        min: f64::NEG_INFINITY,
        max: f64::INFINITY,
        usual: None,
        step: 0.01,
        decimals: 4,
        whole: false,
    };
    let one = |v: &Value| Some(numeric(&whole, unit).exact(v.number()?));
    match value {
        Value::List(l) => l.iter().filter_map(one).collect::<Vec<_>>().join(", "),
        v => one(v).unwrap_or_default(),
    }
}

/// All there is to say about a setting.
#[allow(clippy::too_many_arguments)] // all of it is about one setting
fn tip(
    of: Of,
    s: &Setting,
    part: usize,
    now: &Value,
    unit: Unit,
    differs: bool,
    off: Option<&str>,
    driven: Option<Driven>,
) -> String {
    let mut lines = vec![s.name.to_string()];
    lines.extend(s.help.lines().map(str::to_owned));
    if differs {
        lines.push("It differs among the picked objects. This is the active one's:".into());
    }
    if let Some(range) = range(s) {
        lines.push(exact(now, unit));
        let show = |x: f64| exact(&Value::Real(x), unit);
        let (low, high) = (range.min, range.max);
        // limits that are only there to keep numbers sane say nothing
        let far = |x: f64| x.abs() >= 1e6;
        match (far(low), far(high)) {
            (false, false) => lines.push(format!("From {} to {}", show(low), show(high))),
            (false, true) => lines.push(format!("At least {}", show(low))),
            (true, false) => lines.push(format!("At most {}", show(high))),
            (true, true) => {}
        }
        if s.id != DIMENSIONS.id {
            lines.push(format!("Default {}", exact(&s.default, unit)));
        }
    }
    let part = if matches!(s.kind, Kind::Numbers(_)) {
        s.channel(part)
    } else {
        s.id.clone()
    };
    lines.push(format!("In scripts: {}", of.path(&part)));
    if let Some(driven) = driven.filter(|d| d.now.is_some()) {
        lines.push(format!("= {}", driven.shown()));
        lines.extend(
            driven
                .wrong
                .map(|why| format!("The expression can't be used: {why}\nThe value it has without stays")),
        );
    }
    lines.extend(off.map(str::to_owned));
    lines.join("\n")
}

/// The other side's place: mirrored across the plane between left and right.
fn mirror(all: &mut Map) {
    let mut turn = |name: &str, which: &[usize]| {
        let Some(old) = all.get(name).and_then(Value::list) else {
            return;
        };
        let turned = old.iter().enumerate().map(|(i, v)| match v.number() {
            Some(x) if which.contains(&i) && x != 0.0 => (-x).into(),
            _ => v.clone(),
        });
        let new = Value::List(turned.collect());
        all.set(name, new);
    };
    turn("location", &[0]);
    turn("rotation", &[1, 2]);
    turn("rotation_quaternion", &[2, 3]);
    turn("rotation_axis_angle", &[2, 3]);
}

/// Whether a setting says something about this object: of the three ways to write a rotation only one is in use.
pub(crate) fn of_use(object: &Object, s: &Setting) -> bool {
    let mode = object
        .setting("rotation_mode")
        .and_then(Value::text)
        .unwrap_or_default();
    match &*s.id {
        "rotation_quaternion" => mode == "QUATERNION",
        "rotation_axis_angle" => mode == "AXIS_ANGLE",
        "rotation" => !matches!(mode, "QUATERNION" | "AXIS_ANGLE"),
        "parent_takes" => object.parent().is_some(),
        "wall" => object.setting("weigh").and_then(Value::text) == Some("HOLLOW"),
        "weight" => object.setting("weigh").and_then(Value::text) == Some("TYPED"),
        _ => true,
    }
}

/// The stamp of a scene, the frame and the object they are of; and the channels with the place of the constraint.
pub(crate) type Overruled = (Option<(u64, u64, Name)>, Vec<(String, usize)>);

/// What something goes along with, and what became of that.
fn followed(part: Option<&Map>) -> Option<[&'static str; 2]> {
    let part = Followed::read(&Value::Map(part?.clone()))?;
    let what = match (part.center, part.part.kind()) {
        (true, _) => "a hole",
        (_, "edge") => "an edge",
        (_, "point") => "a point",
        _ => "a face",
    };
    let state = match () {
        () if part.lost => ". That is gone, so it stays where it was",
        () if part.covered => ". That is cut away or covered at this place",
        () => "",
    };
    Some([what, state])
}

/// What the numbers of a part don't say.
fn about(scene: &Scene, object: &Object, part: &str) -> Vec<String> {
    let mut all = vec![];
    if part == "Transform" {
        if let Some(parent) = object.parent().filter(|p| scene.objects().get(p).is_some()) {
            let name = scene.label(parent);
            all.push(match followed(object.followed_part()) {
                Some([what, state]) => format!("Goes along with {what} of {name}{state}"),
                None => format!("As seen from its parent, {name}"),
            });
        }
        if let Some([what, state]) = followed(object.origin_part()) {
            all.push(format!("Its origin goes along with {what} of its shape{state}"));
        }
        if object.constraints().any(|c| !c.muted()) {
            all.push("Its constraints move it on from here".into());
        }
        if object.transform().slant != STILL {
            all.push("Slanted too, by a parent it had. Clear Scale takes that away".into());
        }
    }
    all
}

/// What someone who changes the shape of an object has to know.
fn shared(scene: &Scene, time: Time, id: &Name, node: &Name, unit: &Unit) -> Vec<String> {
    let mut all = vec![];
    let many = scene.objects_of(node).count();
    if many > 1 {
        let what = if never_a_shape(scene, node) {
            "these settings"
        } else {
            "this shape"
        };
        all.push(format!("{many} objects share {what} and change together"));
    }
    if let Some(place) = places(scene, time).world(id) {
        let size = lengths(&place.turn).map(|x| (x * 1e4).round() / 1e4);
        if size != [1.0; 3] {
            let [x, y, z] = size;
            let one = unit.shown;
            all.push(if x == y && y == z {
                format!("Scaled: 1 {one} here is {x} {one} in the scene")
            } else {
                format!("Scaled: 1 {one} here is {x}, {y}, {z} {one} along X, Y, Z")
            });
        }
    }
    all
}
