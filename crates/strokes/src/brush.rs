// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person sets of a brush.

use std::sync::LazyLock;

use anyhow::{Context, Result, bail, ensure};
use orrastra_scene::{Map, Setting, Value, read_setting};

static SETTINGS: LazyLock<Vec<Setting>> = LazyLock::new(|| {
    let all = Value::read(include_str!("settings.json")).expect("it is JSON");
    let all = all.map().expect("it is a map").iter();
    all.map(|(id, m)| read_setting(id, m.map().expect("each is a map")).expect("it has a default"))
        .collect()
});

/// The settings every brush has, in the order they are shown. The curves are beside them, see [`CURVES`].
pub fn brush_settings() -> &'static [Setting] {
    &SETTINGS
}

/// The curves of a brush: how it gets weaker toward the rim, and what the pressure of the pen makes of each thing it drives. The
/// second is the switch that has it count.
pub const CURVES: [(&str, &str); 7] = [
    ("falloff_curve", "falloff"),
    ("pressure_size_curve", "pressure_size"),
    ("pressure_strength_curve", "pressure_strength"),
    ("pressure_flow_curve", "pressure_flow"),
    ("pressure_hardness_curve", "pressure_hardness"),
    ("pressure_spacing_curve", "pressure_spacing"),
    ("pressure_place_curve", "pressure_place"),
];

/// A brush: all its settings by name. What isn't set is as it comes; what we don't know is kept, so whoever has more settings for
/// what a dab does keeps them here too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brush(Map);

impl Brush {
    /// Says what can't be taken: a script or a file from elsewhere may have written it.
    pub fn read(all: &Map) -> Result<Brush> {
        let mut brush = Brush::default();
        for (id, value) in all.iter() {
            brush.set(id, value.clone())?;
        }
        Ok(brush)
    }

    /// All of it, also what is as it comes: then a later build, where that may be something else, changes nothing.
    pub fn write(&self) -> Map {
        let mut all: Map = SETTINGS.iter().map(|s| (s.id.clone(), self.get(&s.id))).collect();
        for (curve, _) in CURVES {
            all.set(curve, self.curve(curve).write());
        }
        for (id, value) in self.0.iter() {
            all.set(id, value.clone());
        }
        all
    }

    /// Null for what no brush has.
    pub fn get(&self, id: &str) -> Value {
        let usual = || SETTINGS.iter().find(|s| &*s.id == id).map(|s| s.default.clone());
        self.0.get(id).cloned().or_else(usual).unwrap_or(Value::Null)
    }

    pub fn set(&mut self, id: &str, value: Value) -> Result<()> {
        if let Some(setting) = SETTINGS.iter().find(|s| &*s.id == id) {
            if let Some(why) = setting.refuses(&value) {
                bail!(why);
            }
            // a file can hold such a number, and no limit catches it
            ensure!(
                value.number().is_none_or(f64::is_finite),
                "{} takes a number",
                setting.name
            );
        } else if CURVES.iter().any(|(curve, _)| *curve == id) {
            Curve::read(&value)?;
        }
        self.0.set(id, value);
        Ok(())
    }

    pub fn number(&self, id: &str) -> f64 {
        self.get(id).number().unwrap_or_default()
    }

    pub fn is(&self, id: &str) -> bool {
        self.get(id) == Value::Bool(true)
    }

    /// Whether this choice is taken.
    pub fn has(&self, id: &str, choice: &str) -> bool {
        self.get(id).text() == Some(choice)
    }

    /// As the person made it, or as it comes: even along pressure, and like *smooth* for the falloff.
    pub fn curve(&self, id: &str) -> Curve {
        let own = self.0.get(id).and_then(|v| Curve::read(v).ok());
        own.unwrap_or_else(|| {
            if id == "falloff_curve" {
                Curve(vec![
                    [0.0, 1.0],
                    [0.25, 0.84375],
                    [0.5, 0.5],
                    [0.75, 0.15625],
                    [1.0, 0.0],
                ])
            } else {
                Curve(vec![[0.0, 0.0], [1.0, 1.0]])
            }
        })
    }
}

/// A line through points, both ways from 0 to 1, that never swings past them.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve(Vec<[f64; 2]>);

const MOST_POINTS: usize = 64;

impl Curve {
    /// `[[x, y], ...]`, from left to right.
    pub fn read(value: &Value) -> Result<Curve> {
        let points = value.list().context("A curve is a list of points")?;
        let points: Option<Vec<[f64; 2]>> = points.iter().map(Value::numbers).collect();
        let points = points.context("Each point of a curve is two numbers")?;
        ensure!(
            (2..=MOST_POINTS).contains(&points.len()),
            "A curve has 2 to {MOST_POINTS} points"
        );
        let inside = |p: &[f64; 2]| p.iter().all(|x| (0.0..=1.0).contains(x));
        ensure!(points.iter().all(inside), "The points of a curve lie between 0 and 1");
        let in_order = points.windows(2).all(|p| p[0][0] < p[1][0]);
        ensure!(in_order, "The points of a curve go from left to right");
        Ok(Curve(points))
    }

    pub fn write(&self) -> Value {
        Value::List(self.0.iter().map(|p| Value::from(*p)).collect())
    }

    pub fn points(&self) -> &[[f64; 2]] {
        &self.0
    }

    pub fn at(&self, x: f64) -> f64 {
        let p = &self.0;
        let last = p.len() - 1;
        if x <= p[0][0] {
            return p[0][1];
        }
        if x >= p[last][0] {
            return p[last][1];
        }
        let i = p.partition_point(|p| p[0] <= x) - 1;
        let steep = |i: usize| (p[i + 1][1] - p[i][1]) / (p[i + 1][0] - p[i][0]);
        // Level at a top or a bottom, and never steeper than three times the flatter side: so it can't swing past a point.
        let slope = |i: usize| match i {
            0 => steep(0),
            i if i == last => steep(last - 1),
            i => {
                let (a, b) = (steep(i - 1), steep(i));
                if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
            }
        };
        let long = p[i + 1][0] - p[i][0];
        let t = (x - p[i][0]) / long;
        let (a, b) = (slope(i) * long, slope(i + 1) * long);
        let (from, to) = (p[i][1], p[i + 1][1]);
        let bend = |t: f64| t * t * (3.0 - 2.0 * t);
        let y = from + (to - from) * bend(t) + a * t * (1.0 - t) * (1.0 - t) - b * t * t * (1.0 - t);
        y.clamp(0.0, 1.0)
    }
}
