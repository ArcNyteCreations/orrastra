// SPDX-License-Identifier: GPL-3.0-or-later
//! What was cut with last, and the shapes a person keeps to cut with. Both are on this PC, for all scenes. A cutter is written down
//! as the settings of a cut without its place, in the meters of the world.

use orrastra_field::outline::{LIFTED, LinePoint, bounds};
use orrastra_scene::{Map, Name, OutlinePoint, Value, write_outline};

use crate::preferences::{Kept, PreferenceChange, Preferences};

/// So many of the last ones are kept.
const LAST: usize = 8;
const USED: &str = "last_cutters";

/// How it cuts when it is pulled this deep: what is drawn out of the face puts something on. Where its end doesn't hang on the
/// depth, that says nothing.
pub fn way_of<'a>(mode: &'a str, until: &str, depth: f64) -> &'a str {
    match mode {
        _ if ["through", "wall", "face"].contains(&until) => mode,
        "cut" if depth < 0.0 => "add",
        "add" if depth < 0.0 => "cut",
        "slice" | "extract" if depth < 0.0 => "make",
        "make" if depth < 0.0 => "extract",
        mode => mode,
    }
}

/// The lines of a drawn outline, each a list of points.
pub(crate) type Lines = Vec<Vec<OutlinePoint>>;

pub(crate) fn read_lines(text: &str) -> Option<Lines> {
    Value::read(text).ok()?.outline()
}

/// The same as the shapes take them.
pub(crate) fn one_line(lines: &Lines) -> Vec<LinePoint> {
    let point = |p: &OutlinePoint| [p.at[0], p.at[1], p.bend];
    if let [one] = &lines[..] {
        return one.iter().map(point).collect();
    }
    let closed = |line: &Vec<OutlinePoint>| {
        let first = line.first().map(|p| [p.at[0], p.at[1], LIFTED]);
        line.iter().map(point).chain(first).collect::<Vec<_>>()
    };
    lines.iter().flat_map(closed).collect()
}

/// An outline about the middle of the box around it, and where that was.
pub(crate) fn about_middle(mut lines: Lines) -> (Lines, [f64; 2]) {
    let [low, high] = bounds(&one_line(&lines));
    let middle = [0, 1].map(|k| 0.5 * (low[k] + high[k]));
    if middle.iter().all(|x| x.is_finite()) {
        let all = lines.iter_mut().flatten();
        all.for_each(|p| p.at = [p.at[0] - middle[0], p.at[1] - middle[1]]);
        return (lines, middle);
    }
    (lines, [0.0; 2])
}

/// What to keep of the inputs of `draw_cut`, or of the settings of a cut whose object is `scale` times as big.
pub fn cutter_of(settings: &Map, scale: f64) -> Map {
    const PLACE: [&str; 11] = [
        "objects", "location", "off", "rotation", "center", "centered", "across", "on", "up_to", "stays", "new",
    ];
    let known = orrastra_scene::kind("cut").expect("it is in the list");
    let number = |name: &str| settings.get(name).and_then(Value::number).unwrap_or_default();
    let text = |name: &str| settings.get(name).and_then(Value::text).unwrap_or_default();
    let meters = |value: &Value| match value {
        Value::List(all) => Value::List(
            all.iter()
                .map(|x| (x.number().unwrap_or_default() * scale).into())
                .collect(),
        ),
        one => (one.number().unwrap_or_default() * scale).into(),
    };
    let mut all: Map = settings
        .iter()
        .filter(|(name, _)| !PLACE.contains(&&***name))
        .filter_map(|(name, value)| {
            let is_length = *known.setting(name)?.unit == *"m";
            Some((name.clone(), if is_length { meters(value) } else { value.clone() }))
        })
        .collect();
    let mode = if text("mode").is_empty() { "cut" } else { text("mode") };
    all.set("mode", way_of(mode, text("until"), number("depth")).into());
    all.set("depth", (number("depth") * scale).abs().into());
    if let Some([x, y]) = settings.get("size").and_then(Value::numbers::<2>) {
        let round = ["circle", "ngon"].contains(&text("shape"));
        let is = |name: &str, what: bool| settings.get(name) == Some(&what.into());
        let size = match round {
            true if is("across", true) => [x.hypot(y); 2],
            true if is("centered", false) => [2.0 * x.hypot(y); 2],
            _ => [x.abs(), y.abs()],
        };
        all.set("size", size.map(|x| x * scale).into());
    }
    if let Some(lines) = read_lines(text("points")) {
        let (mut lines, _) = about_middle(lines);
        lines.iter_mut().flatten().for_each(|p| p.at = p.at.map(|x| x * scale));
        all.set("points", write_outline(&lines).write_short().as_str().into());
    }
    if *all.text("until").map_or("", |t| t) == *"face" {
        all.set("until", "depth".into()); // that face is another part's
    }
    all
}

impl Preferences {
    /// What was cut with, the last first.
    pub fn last_cutters(&self) -> Vec<Map> {
        let all = self.of_tool(USED);
        let all = all.get("all").and_then(Value::list).unwrap_or_default();
        all.iter().filter_map(|c| c.map().cloned()).collect()
    }

    /// The shapes a person keeps, by name.
    pub fn cutters(&self) -> impl Iterator<Item = (&Name, &Map)> {
        let all = self.section(Kept::Cutters).into_iter().flat_map(Map::iter);
        all.filter_map(|(name, cutter)| Some((name, cutter.map()?)))
    }

    /// This one is the last now.
    pub fn cut_with(&self, cutter: Map) -> PreferenceChange {
        let mut all = self.last_cutters();
        all.retain(|c| *c != cutter);
        all.insert(0, cutter);
        all.truncate(LAST);
        let all = Value::List(all.into_iter().map(Value::Map).collect());
        let all = [("all".into(), all)].into_iter().collect();
        PreferenceChange::Set(Kept::Tools, USED.into(), Some(Value::Map(all)))
    }
}

/// What a cutter is called in a list, when it has no name: "Box 0.4 x 0.3 m". `unit` says a length as the scene does.
pub fn cutter_says(cutter: &Map, unit: impl Fn(f64) -> String) -> String {
    let text = |name: &str| cutter.text(name).map_or("", |t| t);
    let size = cutter.get("size").and_then(Value::numbers::<2>).unwrap_or_default();
    let sides = cutter.get("sides").and_then(Value::number).unwrap_or(6.0);
    let shape = match text("shape") {
        "circle" => format!("Circle {}", unit(size[0])),
        "ngon" => format!("{sides} Sides {}", unit(size[0])),
        "drawn" => "Drawn".into(),
        "line" => "Line".into(),
        _ => format!("Box {} x {}", unit(size[0]), unit(size[1])),
    };
    let depth = || unit(cutter.get("depth").and_then(Value::number).unwrap_or(0.02));
    let deep = match text("until") {
        _ if text("mode") == "face" => "flat".into(),
        "through" => "through".into(),
        "wall" => "through the first wall".into(),
        "both" => format!("{} both ways", depth()),
        _ => format!("{} deep", depth()),
    };
    let band = match cutter.get("band").and_then(Value::number) {
        Some(wide) if wide > 0.0 => format!(", a band of {}", unit(wide)),
        _ => String::new(),
    };
    let mode = match text("mode") {
        "" | "cut" => String::new(),
        "face" => ", a face of its own".into(),
        mode => format!(", {mode}"),
    };
    format!("{shape}{band}, {deep}{mode}")
}
