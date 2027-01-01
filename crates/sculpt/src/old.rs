// SPDX-License-Identifier: GPL-3.0-or-later
//! Strokes of the old app: places and pressure, and a brush by its name. How each face lay was not written down, so it is asked
//! of the shape.

use anyhow::{Context, Result, bail};
use orrastra_field::{Gauge, unit};
use orrastra_scene::{Map, Value};
use orrastra_strokes::{Point, Stroke};

use crate::brushes;

/// All strokes of an old sculpt, from the one text that they were.
pub(crate) fn strokes(text: &str, gauge: &Gauge) -> Result<Vec<Stroke>> {
    let all = Value::read(text).context("The strokes of the old app can't be read")?;
    let all = all.list().context("The strokes of the old app are a list")?;
    all.iter()
        .map(|one| stroke(one.map().context("A stroke of the old app is a map")?, gauge))
        .collect()
}

fn stroke(old: &Map, gauge: &Gauge) -> Result<Stroke> {
    let number = |id: &str, usual: f64| old.get(id).and_then(Value::number).unwrap_or(usual);
    let Some(does) = old.text("brush") else {
        let what = old.text("op").map_or("", |op| &**op);
        bail!("The old app's \"{what}\" on a whole sculpt can't be done yet");
    };
    // both names of the few that are called otherwise here
    let ours = match &**does {
        "draw_sharp" => "Draw Sharp",
        "clay_strips" => "Clay Strips",
        "snake_hook" => "Snake Hook",
        "layer" => "Draw",
        name => name,
    };
    let known = |b: &&orrastra_strokes::Brush| b.get("name").text().is_some_and(|n| n.eq_ignore_ascii_case(ours));
    let Some(brush) = brushes().iter().find(known) else {
        bail!("The old app's brush \"{does}\" is not here yet");
    };
    let mut brush = brush.clone();
    brush.set("strength", number("strength", 0.5).clamp(0.0, 1.0).into())?;
    brush.set("falloff", old.text("falloff").map_or("smooth", |t| &**t).into())?;
    // each dab laid the same, however near the next one was
    brush.set("even", false.into())?;
    if &**does == "layer" {
        let high = number("height", 0.0) / number("radius", 1.0);
        brush.set("height", if high > 0.0 { high } else { 0.2 }.into())?;
    } else {
        brush.set("build_up", true.into())?;
        brush.set("height", 0.04.into())?;
    }
    if let Some(curve) = old.get("curve") {
        brush.set("curve", curve.clone())?;
    }
    if old.get("pressure_radius") == Some(&Value::Bool(true)) {
        brush.set("pressure_size", true.into())?;
    }
    let mut stroke = Stroke::new(brush);
    stroke.invert = old.get("invert") == Some(&Value::Bool(true));
    let mirror = old.text("symmetry").cloned().unwrap_or_default();
    stroke.symmetry.mirror = ["x", "y", "z"].map(|axis| mirror.contains(axis));
    let axis = old
        .text("radial_axis")
        .map_or(2, |a| ["x", "y", "z"].iter().position(|b| *b == &**a).unwrap_or(2));
    stroke.symmetry.around = (axis, number("radial", 1.0) as u32);
    stroke.symmetry.origin = old.get("origin").and_then(Value::numbers).unwrap_or_default();
    let radius = number("radius", 0.0);
    if !(radius > 0.0 && radius.is_finite()) {
        bail!("A stroke of the old app has no radius");
    }
    let dabs = old.get("dabs").and_then(Value::list).unwrap_or_default();
    let mut probe = gauge.probe();
    for (i, dab) in dabs.iter().enumerate() {
        let of = |k: usize| dab.list().and_then(|l| l.get(k)).and_then(Value::number);
        let at = [of(0), of(1), of(2)].map(|x| x.unwrap_or(f64::NAN));
        if at.iter().any(|x| !x.is_finite()) {
            bail!("A dab of the old app has no place");
        }
        let out = unit(probe.normal(at, 0.05 * radius));
        stroke.points.push(Point {
            at,
            out: if out.iter().all(|x| x.is_finite()) {
                out
            } else {
                [0.0, 0.0, 1.0]
            },
            radius,
            apart: 0.2 * radius,
            pressure: of(3).unwrap_or(1.0).clamp(0.0, 1.0),
            tilt: [0.0; 2],
            turn: 0.0,
            time: 0.01 * i as f64,
        });
    }
    Ok(stroke)
}
