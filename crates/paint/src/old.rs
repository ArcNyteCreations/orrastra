// SPDX-License-Identifier: GPL-3.0-or-later
//! Strokes of the old app, and its paths: dabs that are round in space, on whatever lies there.

use anyhow::{Context, Result, bail, ensure};
use orrastra_scene::{Map, V3, Value, from_base64};
use orrastra_strokes::{Brush, Point, Stroke};

use crate::laid::CHANNELS;

/// The most dabs of one path.
const MOST: usize = 65_536;

/// Where a dab lies, its radius, its hardness and its flow.
type Dab = [f64; 6];

/// All strokes of an old layer, from the one text that they were.
pub(crate) fn strokes(text: &str) -> Result<Vec<Stroke>> {
    if text.trim().is_empty() {
        return Ok(vec![]);
    }
    let all = Value::read(text).context("The strokes of the old app can't be read")?;
    let all = all.list().context("The strokes of the old app are a list")?;
    let one = |one: &Value| stroke(one.map().context("A stroke of the old app is a map")?);
    all.iter().map(one).collect()
}

fn stroke(old: &Map) -> Result<Stroke> {
    if let Some(op) = old.text("op") {
        bail!("The old app's \"{op}\" on paint can't be done yet");
    }
    let dabs = match old.map("path") {
        Some(path) => Path::read(path).dabs()?,
        None => dabs(old)?,
    };
    laid(old, &dabs)
}

/// A stroke of these dabs, with what else the old app says of one.
pub(crate) fn laid(old: &Map, dabs: &[Dab]) -> Result<Stroke> {
    let mut brush = Brush::default();
    let mut paint = old.map("channels").cloned().unwrap_or_default();
    for (name, _) in CHANNELS.iter().filter(|(_, many)| *many == 3) {
        // one number is a gray
        if let Some(gray) = paint.get(name).and_then(Value::number) {
            paint.set(name, [gray; 3].into());
        }
    }
    let tip = old.text("tip").map_or("round", |t| &**t);
    brush.set("name", "Old".into())?;
    brush.set(
        "does",
        if old.get("erase") == Some(&Value::Bool(true)) {
            "erase"
        } else {
            "paint"
        }
        .into(),
    )?;
    // each dab as it is, and the strongest counts
    brush.set("method", "dots".into())?;
    brush.set("even", false.into())?;
    brush.set("strength", 1.0.into())?;
    brush.set("roundness", if tip == "square" { 0.0 } else { 1.0 }.into())?;
    brush.set("hardness", dabs.first().map_or(0.5, |d| d[4].clamp(0.0, 1.0)).into())?;
    brush.set("all_sides", true.into())?;
    brush.set("paint", Value::Map(paint))?;
    let mut stroke = Stroke::new(brush);
    let mirror = old.text("mirror").cloned().unwrap_or_default();
    stroke.symmetry.mirror = ["x", "y", "z"].map(|axis| mirror.contains(axis));
    stroke.symmetry.origin = old.get("origin").and_then(Value::numbers).unwrap_or_default();
    if let Some(radial) = old.map("radial") {
        let axis = radial.text("axis").map_or("z", |a| &**a);
        let axis = ["x", "y", "z"].iter().position(|a| *a == axis).unwrap_or(2);
        let many = radial.get("count").and_then(Value::number).unwrap_or(1.0);
        stroke.symmetry.around = (axis, many.clamp(1.0, 64.0) as u32);
    }
    for (i, [x, y, z, radius, _, flow]) in dabs.iter().enumerate() {
        ensure!(
            [x, y, z, radius, flow].iter().all(|v| v.is_finite()) && *radius > 0.0,
            "A dab of the old app has no place or no size"
        );
        stroke.points.push(Point {
            at: [*x, *y, *z],
            out: [0.0, 0.0, 1.0],
            radius: *radius,
            apart: 0.25 * radius,
            pressure: flow.clamp(0.0, 1.0),
            tilt: [0.0; 2],
            turn: 0.0,
            time: 0.01 * i as f64,
        });
    }
    Ok(stroke)
}

fn dabs(old: &Map) -> Result<Vec<Dab>> {
    if let Some(text) = old.text("d64") {
        let bytes = from_base64(text).context("The dabs of an old stroke are damaged")?;
        let (all, left) = bytes.as_chunks::<4>();
        ensure!(left.is_empty(), "The dabs of an old stroke are damaged");
        let all: Vec<f64> = all.iter().map(|b| f32::from_le_bytes(*b).into()).collect();
        let (all, left) = all.as_chunks::<6>();
        ensure!(left.is_empty(), "The dabs of an old stroke are damaged");
        return Ok(all.to_vec());
    }
    let rows = old.get("dabs").and_then(Value::list).unwrap_or_default();
    let row = |row: &Value| {
        let of = |k: usize| row.list().and_then(|l| l.get(k)).and_then(Value::number);
        let usual = [f64::NAN, f64::NAN, f64::NAN, f64::NAN, 0.5, 1.0];
        std::array::from_fn(|k| of(k).unwrap_or(usual[k]))
    };
    Ok(rows.iter().map(row).collect())
}

/// Dabs along a line through a few places.
#[derive(Debug)]
pub struct Path {
    pub points: Vec<V3>,
    pub closed: bool,
    /// A curve through them, and not straight lines.
    pub smooth: bool,
    pub radius: f64,
    pub hardness: f64,
    pub flow: f64,
    /// From one dab to the next, in radii.
    pub spacing: f64,
}

impl Path {
    fn read(path: &Map) -> Path {
        let number = |id: &str, usual: f64| path.get(id).and_then(Value::number).unwrap_or(usual);
        let points = path.get("points").and_then(Value::list).unwrap_or_default();
        Path {
            points: points.iter().filter_map(Value::numbers).collect(),
            closed: path.get("closed") == Some(&Value::Bool(true)),
            smooth: path.get("smooth") != Some(&Value::Bool(false)),
            radius: number("radius", 0.005),
            hardness: number("hardness", 0.5),
            flow: number("flow", 1.0),
            spacing: number("spacing", 0.25),
        }
    }

    /// A stroke along it. `more` says what it paints (`channels`), its `tip`, and its copies.
    pub fn stroke(&self, more: &Map) -> Result<Stroke> {
        laid(more, &self.dabs()?)
    }

    fn dabs(&self) -> Result<Vec<Dab>> {
        let line = self.line();
        let Some(last) = line.last() else { return Ok(vec![]) };
        let mut at = vec![0.0];
        for two in line.windows(2) {
            at.push(at[at.len() - 1] + distance(two[0], two[1]));
        }
        let all = at[at.len() - 1];
        let many = (all / (self.spacing * self.radius).max(1e-9)).ceil() as usize;
        let many = many.saturating_add(1);
        ensure!(
            many <= MOST,
            "The path needs {many} dabs, and {MOST} is the most. Use a larger spacing or radius"
        );
        let mut i = 0;
        let place = |k: usize| {
            if all <= 0.0 {
                return *last;
            }
            let along = all * k as f64 / (many - 1) as f64;
            while i + 2 < line.len() && at[i + 1] < along {
                i += 1;
            }
            let t = ((along - at[i]) / (at[i + 1] - at[i]).max(1e-300)).min(1.0);
            std::array::from_fn(|a| line[i][a] + (line[i + 1][a] - line[i][a]) * t)
        };
        let dab = |[x, y, z]: V3| [x, y, z, self.radius, self.hardness, self.flow];
        Ok((0..many).map(place).map(dab).collect())
    }

    /// Places along it: 16 from each point to the next where it is a curve (Catmull-Rom).
    fn line(&self) -> Vec<V3> {
        const EACH: usize = 16;
        let points = &self.points;
        let many = points.len();
        if many < 2 {
            return points.clone();
        }
        let mut ring = points.clone();
        if self.closed {
            ring.push(points[0]);
        }
        if !self.smooth || many < 3 {
            return ring;
        }
        let past = |a: V3, b: V3| std::array::from_fn(|k| 2.0 * a[k] - b[k]);
        let (before, after) = if self.closed {
            (points[many - 1], points[1])
        } else {
            (past(points[0], points[1]), past(points[many - 1], points[many - 2]))
        };
        let all: Vec<V3> = [before].into_iter().chain(ring).chain([after]).collect();
        let mut line = vec![];
        for four in all.windows(4) {
            line.extend((0..EACH).map(|i| {
                let t = i as f64 / EACH as f64;
                std::array::from_fn(|k| {
                    let [a, b, c, d] = [four[0][k], four[1][k], four[2][k], four[3][k]];
                    let two = 2.0 * a - 5.0 * b + 4.0 * c - d;
                    let three = 3.0 * b - a - 3.0 * c + d;
                    0.5 * (2.0 * b + (c - a) * t + two * t * t + three * t * t * t)
                })
            }));
        }
        line.push(all[all.len() - 2]);
        line
    }
}

fn distance(a: V3, b: V3) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}
