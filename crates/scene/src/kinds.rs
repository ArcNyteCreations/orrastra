// SPDX-License-Identifier: GPL-3.0-or-later
//! What each type of node is: its inputs, outputs and settings, as data. The settings panel, search, scripts and checks all
//! read this one description.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::{Map, Name, Node, Scene, Value};

/// A type of node.
#[derive(Clone, Debug)]
pub struct NodeKind {
    pub id: Name,
    pub name: Name,
    pub group: Name,
    pub inputs: Vec<Socket>,
    pub outputs: Vec<Socket>,
    pub settings: Vec<Setting>,
}

/// Whether a hole, a screw, a vent, a panel or a handle with these settings reads one of them.
pub fn hardware_reads(setting: &str, now: impl Fn(&str) -> Option<Value>) -> bool {
    let is = |id: &str, what: &str| now(id).is_some_and(|v| v.text() == Some(what));
    let (hole, screw, rivet) = (is("what", "hole"), is("what", "screw"), is("what", "rivet"));
    let (vent, panel, handle) = (is("what", "vent"), is("what", "panel"), is("what", "handle"));
    let plate = vent || panel || handle;
    let blind = is("until", "depth");
    // a panel has screws or holes of its own in the corners
    let (screws, holes) = (panel && is("held", "screws"), panel && is("held", "holes"));
    let tapped = hole && is("fit", "tapped");
    match setting {
        "span" | "high" => plate,
        "corner" => vent || panel,
        "slots" | "slot" | "slant" => vent,
        "held" => panel,
        "bar" => handle,
        "size" => !plate || screws || holes,
        "diameter" => (!plate || screws || holes) && is("size", "own"),
        "head" => screw || rivet || screws,
        "sunk" => (screw || screws) && !is("head", "countersunk"),
        "mouth" => hole || holes,
        "fit" => hole || screw,
        "until" => !plate || vent,
        "depth" => blind && (!plate || vent),
        "tip" => blind && (hole || screw),
        "thread" => screw || tapped,
        "pitch" | "left" => is("thread", "real") && (screw || tapped),
        "length" => screw,
        "nut" => screw && !blind,
        "turn" | "by_chance" => !hole,
        _ => true,
    }
}

impl Setting {
    /// What 0 says on screen, where it leaves the size to the step: its help says as what then.
    pub fn at_zero(&self) -> &'static str {
        let leaves = ["length", "pitch", "high", "slot", "bar"].contains(&&*self.id) && self.help.contains(" 0: ");
        if leaves { "auto" } else { "" }
    }
}

impl NodeKind {
    /// What an object gets that names a node of this type as its paint.
    pub fn paint(&self) -> Option<&Socket> {
        self.outputs.iter().find(|out| *out.carries == *"layers")
    }
}

#[derive(Clone, Debug)]
pub struct Socket {
    pub id: Name,
    /// What runs through its wires, for example "field".
    pub carries: Name,
    /// Takes more than one wire.
    pub many: bool,
}

impl Socket {
    /// Whether what is wired in here only stands in places that something else gives. When it is lost the places stay: its wire
    /// is kept, and a box with its name stands there until something else is wired in.
    pub fn keeps_places(&self) -> bool {
        &*self.id == "things"
    }
}

/// One setting of a node, or one input of a command.
#[derive(Clone, Debug)]
pub struct Setting {
    pub id: Name,
    pub name: Name,
    pub help: Name,
    pub unit: Name,
    pub kind: Kind,
    pub default: Value,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Number(Range),
    /// Several numbers of the same range, X, Y, Z when there are three.
    Numbers(Range),
    /// Red, green and blue, linear. Above 1 is brighter than white.
    Color(Range),
    Choice(Vec<Name>),
    Switch,
    /// Several switches, X, Y, Z when there are three.
    Switches,
    Text,
    /// Text that is drawn by hand in a field of its own.
    Drawn(DrawnAs),
    /// Another object, by its id. Empty for none.
    Object,
    /// A collection, the same way.
    Collection,
    /// Points, edges and faces of a shape by their lasting names, as a list. Or a map of such lists, for what has many things that
    /// hang on them.
    Parts,
    /// What brushes laid: a map with one text for each stroke, in their order. The old app had one text for all.
    Strokes,
    /// The scene's materials that stand for those of a file, by their names there. The panel of materials shows them.
    Materials,
    /// The points and faces of a free shape. Hands move them in the view, so it is shown nowhere else.
    Cage,
    /// What a node made and the file keeps, so that it isn't made again. Shown nowhere.
    Made,
}

/// What is drawn, and how it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawnAs {
    /// Colors from place to place: `0: 0 0 0, 1: 1 0.5 0`.
    Ramp,
    /// A line through points: `0,0 0.5,0.8 1,1`.
    Curve,
}

#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    /// Where values usually lie: what a slider spans. Values outside can be typed.
    pub usual: Option<[f64; 2]>,
    pub step: f64,
    pub decimals: usize,
    pub whole: bool,
}

impl Setting {
    /// The value, with numbers that lie outside of what it takes brought to the end of that.
    pub fn nearest(&self, value: Value) -> Value {
        let (Kind::Number(r) | Kind::Numbers(r) | Kind::Color(r)) = &self.kind else {
            return value;
        };
        let one = |v: &Value| match v.number() {
            Some(x) if x < r.min || x > r.max => x.clamp(r.min, r.max).into(),
            _ => v.clone(),
        };
        match &value {
            Value::List(all) => Value::List(all.iter().map(one).collect()),
            v => one(v),
        }
    }

    /// Why this value can't be taken, in words for the person.
    pub fn refuses(&self, value: &Value) -> Option<String> {
        let one = |r: &Range, v: &Value| -> Option<String> {
            let Some(x) = v.number() else {
                return Some(format!("{} takes a number", self.name));
            };
            let unit = if self.unit.is_empty() { "" } else { " " };
            if x < r.min {
                return Some(format!("{} is at least {}{unit}{}", self.name, r.min, self.unit));
            }
            if x > r.max {
                return Some(format!("{} is at most {}{unit}{}", self.name, r.max, self.unit));
            }
            (r.whole && x.fract() != 0.0).then(|| format!("{} takes a whole number", self.name))
        };
        match &self.kind {
            Kind::Number(r) => one(r, value),
            Kind::Numbers(r) | Kind::Color(r) => {
                let wanted = self.default.list().map_or(3, <[_]>::len);
                match value.list() {
                    Some(l) if l.len() == wanted => l.iter().find_map(|v| one(r, v)),
                    _ => Some(format!("{} takes {wanted} numbers", self.name)),
                }
            }
            Kind::Choice(all) => {
                let known = value.text().is_some_and(|t| all.iter().any(|c| &**c == t));
                (!known).then(|| format!("{} is one of: {}", self.name, all.join(", ")))
            }
            Kind::Switch => (!matches!(value, Value::Bool(_))).then(|| format!("{} is on or off", self.name)),
            Kind::Switches => {
                let all = value
                    .list()
                    .filter(|l| Some(l.len()) == self.default.list().map(<[_]>::len));
                let fits = all.is_some_and(|l| l.iter().all(|v| matches!(v, Value::Bool(_))));
                (!fits).then(|| format!("{} takes a list of on and off", self.name))
            }
            Kind::Text | Kind::Drawn(_) | Kind::Object | Kind::Collection => {
                value.text().is_none().then(|| format!("{} takes text", self.name))
            }
            Kind::Parts => {
                let parts = |v: &Value| v.list().is_some_and(|l| l.iter().all(|v| v.map().is_some()));
                let all = match (self.default.map(), value.map()) {
                    (Some(_), Some(all)) => all.iter().all(|(_, one)| parts(one)),
                    (Some(_), None) => false,
                    (None, _) => parts(value),
                };
                (!all).then(|| format!("{} takes a list of points, edges and faces", self.name))
            }
            Kind::Strokes => {
                let fits = match value {
                    Value::Map(all) => all.iter().all(|(_, stroke)| stroke.text().is_some()),
                    other => other.text().is_some(),
                };
                (!fits).then(|| format!("{} takes a map with a text for each stroke", self.name))
            }
            Kind::Materials => {
                let fits = value
                    .map()
                    .is_some_and(|all| all.iter().all(|(_, id)| id.text().is_some()));
                (!fits).then(|| format!("{} takes a map of names and materials", self.name))
            }
            Kind::Cage => {
                (!matches!(value, Value::Map(_))).then(|| format!("{} takes a map with points and faces", self.name))
            }
            Kind::Made => {
                (!matches!(value, Value::Map(_))).then(|| format!("{} is written by Orrastra itself", self.name))
            }
        }
    }
}

impl Scene {
    /// Whether anything reads a setting of a node while the others are as they are. Where one that decides over others can change by
    /// itself, all that it may decide on are read.
    pub fn reads(&self, node: &Node, setting: &str) -> bool {
        if !["light", "pattern", "hardware", "sky", "smoke", "paint_filter"].contains(&&*node.kind) {
            return true;
        }
        let driven = self.driven(node.all());
        if *node.kind == *"hardware" {
            let own = kind("hardware");
            let now = |id: &str| {
                let usual = || Some(own?.setting(id)?.default.clone());
                node.setting(id).cloned().or_else(usual)
            };
            let decides = ["what", "size", "held", "head", "until", "fit", "thread"];
            return driven.iter().any(|id| decides.contains(id)) || hardware_reads(setting, now);
        }
        // whether it is one of these, or may be at another frame
        let is = |id: &str, usual: &str, which: &[&str]| {
            let now = node.setting(id).and_then(Value::text).unwrap_or(usual);
            driven.contains(&id) || which.contains(&now)
        };
        if *node.kind == *"pattern" {
            let [ring, row, along, area] =
                ["ring", "row", "along", "area"].map(|layout| is("layout", "row", &[layout]));
            let fit = |which: &[&str]| is("fit", "spacing", which);
            let rows = node.setting("rows").and_then(Value::number).unwrap_or(1.0);
            return match setting {
                "angle" => ring,
                "turns" => ring || along,
                "center" => !row,
                "count" => ring || (row || along) && fit(&["spacing", "length"]),
                "centered" => !area,
                "fit" => row || along,
                "rows" => row,
                "turn" => row || area,
                "margin" | "clipped" => area,
                "path" => along || area,
                "spacing" => area || (row || along) && fit(&["spacing", "fill"]),
                "length" => row && fit(&["length", "fill"]),
                "row_spacing" | "stagger" => area || row && (rows > 1.0 || driven.contains(&"rows")),
                _ => true,
            };
        }
        if *node.kind == *"paint_filter" {
            let of = |which: &[&str]| is("filter", "blur", which);
            return match setting {
                "size" => of(&["blur", "sharpen"]),
                "amount" => of(&["sharpen"]),
                "push" | "scale" | "octaves" | "seed" => of(&["warp"]),
                "in_low" | "in_high" | "gamma" | "out_low" | "out_high" => of(&["levels"]),
                "hue" | "saturation" | "brightness" => of(&["hue"]),
                _ => true,
            };
        }
        if *node.kind == *"smoke" {
            let billows = node.setting("billows").and_then(Value::number).unwrap_or(1.0);
            return match setting {
                "billow_size" | "detail" | "seed" | "rise" | "change" => billows > 0.0 || driven.contains(&"billows"),
                "temperature" | "fire_strength" => {
                    driven.contains(&"fire") || node.setting("fire") == Some(&Value::Bool(true))
                }
                _ => true,
            };
        }
        if *node.kind == *"sky" {
            let of = |which: &[&str]| is("kind", "sky", which);
            let [angles, time] = ["angles", "time"].map(|from| of(&["sky"]) && is("sun_from", "angles", &[from]));
            let seen =
                driven.contains(&"visible_camera") || node.setting("visible_camera") != Some(&Value::Bool(false));
            let sun = driven.contains(&"sun_disc") || node.setting("sun_disc") != Some(&Value::Bool(false));
            let behind = |which: &[&str]| seen && is("background", "sky", which);
            return match setting {
                "image" => of(&["picture"]),
                "saturation" => of(&["sky", "picture"]),
                "sun_elevation" | "sun_rotation" => angles,
                "latitude" | "longitude" | "year" | "month" | "day" | "hour" | "time_zone" => time,
                "sun_from" | "sun_disc" | "altitude" | "air" | "dust" | "ozone" => of(&["sky"]),
                "sun_size" | "sun_strength" => of(&["sky"]) && sun,
                "background" => seen,
                "background_color" => behind(&["color"]),
                "background_image" | "background_rotation" => behind(&["picture"]),
                "background_strength" => behind(&["color", "picture"]),
                "blur" => behind(&["picture"]) || behind(&["sky"]) && of(&["sky", "picture"]),
                _ => true,
            };
        }
        let of = |which: &[&str]| is("kind", "point", which);
        let on = |id: &str| driven.contains(&id) || node.setting(id) == Some(&Value::Bool(true));
        let no_sun = of(&["point", "spot", "area"]);
        let has = |id: &str| {
            node.setting(id)
                .and_then(Value::text)
                .is_some_and(|t| !t.trim().is_empty())
        };
        let pattern = driven.contains(&"pattern") || !is("pattern", "none", &["none"]);
        match setting {
            "gel_color" => is("gel", "none", &["color"]),
            "gel_strength" => driven.contains(&"gel") || !is("gel", "none", &["none"]),
            "pattern_image" => is("pattern", "none", &["picture"]),
            "pattern_distance" => pattern && no_sun,
            "pattern_focus" => pattern && of(&["point", "spot"]),
            "ies_file" | "barn_doors" => no_sun,
            "ies_strength" => no_sun && (driven.contains(&"ies_file") || has("ies_file")),
            _ if setting.starts_with("pattern_") => pattern,
            _ if setting.starts_with("door_") => no_sun && on("barn_doors"),
            "temperature" => {
                driven.contains(&"use_temperature") || node.setting("use_temperature") == Some(&Value::Bool(true))
            }
            "strength" | "strength_unit" | "angle" => of(&["sun"]),
            "power" | "power_unit" | "normalize" => of(&["point", "spot", "area"]),
            "radius" => of(&["point", "spot"]),
            "spot_angle" | "spot_blend" => of(&["spot"]),
            "shape" | "size" | "spread" => of(&["area"]),
            "size_y" => of(&["area"]) && is("shape", "square", &["rectangle", "ellipse"]),
            _ => true,
        }
    }
}

impl NodeKind {
    pub fn setting(&self, id: &str) -> Option<&Setting> {
        self.settings.iter().find(|s| &*s.id == id)
    }
}

impl Setting {
    /// Whether a person is to see it among the others. Not what is written along with something else.
    pub fn is_shown(&self) -> bool {
        !(matches!(self.kind, Kind::Made | Kind::Materials | Kind::Cage)
            || matches!(self.kind, Kind::Parts) && self.default.map().is_some())
    }

    /// How many numbers or switches stand beside each other in its value. One for a single one.
    pub fn wide(&self) -> usize {
        self.default.list().map_or(1, <[_]>::len)
    }

    /// What scripts and files call one number of several: `location.x`. The turns that begin with W have it first.
    pub fn channel(&self, i: usize) -> Name {
        let letters = match (&self.kind, self.wide()) {
            (_, 1) => return self.id.clone(),
            (Kind::Color(_), 3) => "rgb",
            (_, 3) => "xyz",
            (_, 4) => "wxyz",
            _ => "",
        };
        match letters.get(i..=i) {
            Some(letter) => format!("{}.{letter}", self.id).into(),
            None => format!("{}.{i}", self.id).into(),
        }
    }
}

/// The type with this id. `None` for one no Orrastra has had: its nodes stay in the file as they are.
pub fn kind(id: &str) -> Option<&'static NodeKind> {
    KINDS.1.get(id).map(|i| &KINDS.0[*i])
}

/// Every type, by id.
pub fn kinds() -> &'static [NodeKind] {
    &KINDS.0
}

/// Read when first asked for, which takes some milliseconds.
static KINDS: LazyLock<(Vec<NodeKind>, HashMap<Name, usize>)> = LazyLock::new(|| {
    // What the old app declares, written down in stage 0. A type moves out of it when Rust declares it.
    let table = include_str!("../../../tests/old-app/answers/node-types.jsonl");
    // and the types that came after it, or have more settings than there
    let own = include_str!("own-types.jsonl");
    let read = |line| read(&Value::read(line).expect("our own file")).expect("our own file");
    let mut own: Vec<NodeKind> = own.lines().map(read).collect();
    let more = |kind: NodeKind| {
        let ours = own.iter().position(|k| k.id == kind.id);
        ours.map_or(kind, |i| own.remove(i))
    };
    let mut all: Vec<NodeKind> = table.lines().map(read).map(more).collect();
    all.append(&mut own);
    for kind in all.iter_mut().filter(|k| PULLED.contains(&&*k.id)) {
        kind.settings.push(off());
        if *kind.id == *"field_outline" {
            kind.settings.push(along());
        }
    }
    for kind in &mut all {
        match &*kind.id {
            "field_spline" => kind.settings.push(smooth()),
            "field_curve" => kind.settings.push(corner_angle()),
            _ => {}
        }
    }
    let places = all.iter().enumerate().map(|(i, k)| (k.id.clone(), i)).collect();
    (all, places)
});

/// Solids of the old app that have sides on two ends, so one can be pulled without the other.
const PULLED: [&str; 5] = [
    "field_box",
    "field_capsule",
    "field_cone",
    "field_cylinder",
    "field_outline",
];

fn smooth() -> Setting {
    Setting {
        id: "smooth".into(),
        name: "Smooth".into(),
        help: "Goes along the true curve, round from near too. Off, it goes straight from one sample to the next, and Resolution says how many \
               there are"
            .into(),
        unit: "".into(),
        kind: Kind::Switch,
        default: true.into(),
    }
}

fn corner_angle() -> Setting {
    Setting {
        id: "corner_angle".into(),
        name: "Corner Angle".into(),
        help: "Where the line turns by less than this, the tube goes round through its points. Sharper corners stay corners. At 0 all do".into(),
        unit: "°".into(),
        kind: Kind::Numbers(Range {
            min: 0.0,
            max: 120.0,
            usual: Some([0.0, 90.0]),
            step: 1.0,
            decimals: 1,
            whole: false,
        }),
        default: 35.0.into(),
    }
}

fn along() -> Setting {
    Setting {
        id: "along".into(),
        name: "Along".into(),
        help: "Which of its own axes the outline is pulled along. It lies in the two after that: along X it is drawn in Y and Z".into(),
        unit: "".into(),
        kind: Kind::Choice(["x", "y", "z"].map(Name::from).to_vec()),
        default: "z".into(),
    }
}

fn off() -> Setting {
    Setting {
        id: "off".into(),
        name: "Middle".into(),
        help: "How far its middle lies from its own axes, along them. A side that is pulled moves the middle: the axes stay where they \
               are, and so does all that hangs on the other sides"
            .into(),
        unit: "m".into(),
        kind: Kind::Numbers(Range {
            min: f64::NEG_INFINITY,
            max: f64::INFINITY,
            usual: None,
            step: 0.001,
            decimals: 4,
            whole: false,
        }),
        default: [0.0; 3].into(),
    }
}

fn read(value: &Value) -> Option<NodeKind> {
    let Value::Map(all) = value else { return None };
    let sockets = |name| -> Option<Vec<Socket>> {
        let read = |v: &Value| {
            let Value::Map(m) = v else { return None };
            Some(Socket {
                id: m.text("name")?.clone(),
                carries: m.text("type")?.clone(),
                many: m.get("multi") == Some(&Value::Bool(true)),
            })
        };
        all.get(name)?.list()?.iter().map(read).collect()
    };
    let id = all.text("type")?;
    // the old app wrote the name of an object as any text
    let names = |setting: &str| id.starts_with("camera_") && ["follow", "object", "to_object"].contains(&setting);
    // and what is drawn too
    let drawn = match &**id {
        "value_ramp" => Some(DrawnAs::Ramp),
        "value_curve" => Some(DrawnAs::Curve),
        _ => None,
    };
    let kind = |setting: &Name, kind: Kind| match (kind, drawn) {
        (Kind::Text, Some(drawn)) => Kind::Drawn(drawn),
        (_, _) if names(setting) => Kind::Object,
        (kind, _) => kind,
    };
    Some(NodeKind {
        id: id.clone(),
        name: all.text("label")?.clone(),
        group: all.text("category")?.clone(),
        inputs: sockets("inputs")?,
        outputs: sockets("outputs")?,
        settings: all
            .map("settings")?
            .iter()
            .map(|(id, v)| match v {
                Value::Map(m) => read_setting(id, m).map(|setting| Setting {
                    kind: kind(id, setting.kind),
                    ..setting
                }),
                _ => None,
            })
            .collect::<Option<_>>()?,
    })
}

/// The old app has no word of its own for a color: it is three numbers, and only the name says so.
fn is_color(name: &str) -> bool {
    let mut words = name.split(|c: char| !c.is_alphabetic());
    words.any(|w| ["colour", "color", "tint", "albedo"].contains(&&*w.to_lowercase()))
}

/// A setting as `node-types.jsonl` describes it: with a `label`, `min`, `max`, `choices` and so on. Add-ons and custom values
/// describe theirs alike. None when there is no default, or the choices are no texts.
pub fn read_setting(id: &Name, m: &Map) -> Option<Setting> {
    let text = |name| m.text(name).cloned().unwrap_or_default();
    let yes = |name| m.get(name) == Some(&Value::Bool(true));
    let number = |name| m.get(name).and_then(Value::number);
    let kind = if let Some(all) = m.get("choices") {
        let names = all.list()?.iter().map(|c| Some(Name::from(c.text()?)));
        Kind::Choice(names.collect::<Option<_>>()?)
    } else if yes("toggle") {
        Kind::Switch
    } else if yes("text") {
        Kind::Text
    } else if yes("object") {
        Kind::Object
    } else if yes("collection") {
        Kind::Collection
    } else if yes("parts") {
        Kind::Parts
    } else if yes("strokes") {
        Kind::Strokes
    } else if yes("materials") {
        Kind::Materials
    } else if yes("cage") {
        Kind::Cage
    } else if yes("made") {
        Kind::Made
    } else {
        let whole = yes("integer");
        let range = Range {
            min: number("min").unwrap_or(f64::NEG_INFINITY),
            max: number("max").unwrap_or(f64::INFINITY),
            usual: number("soft_min").zip(number("soft_max")).map(|(a, b)| [a, b]),
            step: number("step").unwrap_or(0.01),
            decimals: if whole {
                0
            } else {
                number("decimals").unwrap_or(3.0) as usize
            },
            whole,
        };
        let three = m.get("default").and_then(Value::list).is_some_and(|l| l.len() == 3);
        let named = [&**id, &*text("label")].iter().any(|n| is_color(n));
        if yes("vector") && three && named && text("unit").is_empty() {
            Kind::Color(range)
        } else if yes("vector") {
            Kind::Numbers(range)
        } else {
            Kind::Number(range)
        }
    };
    Some(Setting {
        id: id.clone(),
        name: text("label"),
        help: text("help"),
        unit: text("unit"),
        kind,
        default: m.get("default")?.clone(),
    })
}
