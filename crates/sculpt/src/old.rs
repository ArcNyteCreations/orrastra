// SPDX-License-Identifier: GPL-3.0-or-later
//! Strokes of the old app: places and pressure, and a brush by its name. How each face lay was not written down, so it is asked
//! of the shape.

use anyhow::{Context, Result, bail};
use orrastra_field::{Gauge, unit};
use orrastra_scene::{Map, Value};
use orrastra_strokes::{Curve, Point, Stroke};

use crate::brushes;

/// All strokes of an old sculpt, from the one text that they were.
pub(crate) fn strokes(text: &str, gauge: &Gauge) -> Result<Vec<Stroke>> {
    let all = Value::read(text).context("The strokes of the old app can't be read")?;
    let all = all.list().context("The strokes of the old app are a list")?;
    let all = all.iter().map(|one| {
        let old = one.map().context("A stroke of the old app is a map")?;
        Ok(repeated(old, stroke(old, gauge)?))
    });
    Ok(all.collect::<Result<Vec<_>>>()?.concat())
}

/// A stroke and its copies, each so much further on. With a place go the mirrors around it.
fn repeated(old: &Map, stroke: Stroke) -> Vec<Stroke> {
    let many = old
        .get("tile_count")
        .and_then(Value::number)
        .unwrap_or(1.0)
        .clamp(1.0, 64.0) as u32;
    let by: [f64; 3] = old.get("tile_offset").and_then(Value::numbers).unwrap_or_default();
    let many = if by == [0.0; 3] { 1 } else { many };
    let one = |k: u32| {
        let on = |p: [f64; 3]| std::array::from_fn(|i| p[i] + f64::from(k) * by[i]);
        let mut stroke = stroke.clone();
        stroke.symmetry.origin = on(stroke.symmetry.origin);
        stroke.points.iter_mut().for_each(|p| p.at = on(p.at));
        stroke
    };
    (0..many).map(one).collect()
}

/// A falloff of the old app times itself, which its Draw Sharp laid.
fn squared(falloff: &str, curve: Option<&Value>) -> Value {
    let curve = curve.and_then(|c| Curve::read(c).ok());
    let at = |t: f64| match falloff {
        "sphere" => (1.0 - t * t).sqrt(),
        "root" => 1.0 - t.sqrt(),
        "sharp" => (1.0 - t) * (1.0 - t),
        "linear" => 1.0 - t,
        "constant" => 1.0,
        "curve" if curve.is_some() => curve.as_ref().map_or(0.0, |c| c.at(t)),
        _ => 1.0 - t * t * (3.0 - 2.0 * t),
    };
    let points = (0..=32).map(|i| f64::from(i) / 32.0);
    Value::List(
        points
            .map(|t| Value::from([t, at(t).clamp(0.0, 1.0).powi(2)]))
            .collect(),
    )
}

fn stroke(old: &Map, gauge: &Gauge) -> Result<Stroke> {
    let number = |id: &str, usual: f64| old.get(id).and_then(Value::number).unwrap_or(usual);
    let Some(does) = old.text("brush") else {
        let what = old.text("op").map_or("", |op| &**op);
        bail!("The old app's \"{what}\" on a whole sculpt can't be done yet");
    };
    // both names of the few that are called otherwise here
    let ours = match &**does {
        "layer" => "Draw".into(),
        "cloth" => "Gather".into(),
        name => name.replace('_', " "),
    };
    let known = |b: &&orrastra_strokes::Brush| b.get("name").text().is_some_and(|n| n.eq_ignore_ascii_case(&ours));
    let Some(brush) = brushes().iter().find(known) else {
        bail!("The old app's brush \"{does}\" is not here yet");
    };
    let mut brush = brush.clone();
    brush.set("strength", number("strength", 0.5).clamp(0.0, 1.0).into())?;
    let falloff = old.text("falloff").map_or("smooth", |t| &**t);
    match &**does {
        "elastic_grab" => {} // it has one of its own
        "draw_sharp" => {
            brush.set("falloff", "curve".into())?;
            brush.set("falloff_curve", squared(falloff, old.get("curve")))?;
        }
        _ => brush.set("falloff", falloff.into())?,
    }
    // each dab laid the same, however near the next one was
    brush.set("even", false.into())?;
    if &**does == "layer" {
        let high = number("height", 0.0) / number("radius", 1.0);
        brush.set("height", if high > 0.0 { high } else { 0.2 }.into())?;
    } else {
        brush.set("build_up", true.into())?;
        brush.set("height", if &**does == "draw_sharp" { 0.08 } else { 0.04 }.into())?;
    }
    if let Some(curve) = old
        .get("curve")
        .filter(|_| falloff == "curve" && &**does != "draw_sharp")
    {
        brush.set("falloff_curve", curve.clone())?;
    }
    if let Some(grain) = old.text("stamp") {
        brush.set("grain", (&**grain).into())?;
    }
    brush.set(
        "grain_size",
        (0.25 * number("stamp_scale", 1.0).clamp(0.004, 40.0)).into(),
    )?;
    brush.set("connected", false.into())?;
    brush.set("cavity", number("cavity", 0.0).clamp(-1.0, 1.0).into())?;
    brush.set("ridge", number("angle", 60.0).clamp(1.0, 179.0).into())?;
    if &**does == "thickness" {
        let wall = number("height", 0.0);
        let wall = if wall > 0.0 { wall } else { number("radius", 0.0) };
        brush.set("wall", wall.into())?;
    }
    if &**does == "boolean" {
        let cube = old.text("shape").is_some_and(|s| &**s == "cube");
        brush.set("solid", if cube { "cube" } else { "sphere" }.into())?;
        brush.set("seam", (0.1 * number("strength", 0.5).clamp(0.05, 1.0)).into())?;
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
    // rings that were not as large as what the brush did
    let radius = number("radius", 0.0)
        * match &**does {
            "elastic_grab" => 2.5,
            "boolean" => 0.6,
            _ => 1.0,
        };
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
        let out = match &**does {
            "boolean" => [0.0, 0.0, 1.0], // its cube stood along the axes
            _ => unit(probe.normal(at, 0.05 * radius)),
        };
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

#[cfg(test)]
mod tests {
    use orrastra_field::{Shape, ShapeKind};

    use super::*;

    #[test]
    fn strokes_of_the_old_apps_brushes_can_be_read() {
        let ring = ShapeKind::Torus {
            at: [0.0; 3],
            degrees: [0.0; 3],
            size: [1.0, 0.2],
        };
        let gauge = Gauge::new(&Shape::new(ring, &"ring".into()));
        let one = |more: &str| format!(r#"[{{"radius": 0.2, "dabs": [[0, 0, 1, 1]], {more}}}]"#);
        let names = "draw inflate clay clay_strips layer flatten smooth pinch crease grab elastic_grab snake_hook cloth boolean \
                     thickness draw_sharp blob fill scrape multiplane_scrape thumb clay_thumb nudge rotate twist pose edge relax \
                     fillet erase randomize";
        for name in names.split_whitespace() {
            strokes(
                &one(&format!(r#""brush": "{name}", "stamp": "pores", "cavity": 0.5"#)),
                &gauge,
            )
            .unwrap();
        }
        // what goes along comes again, and its mirror with it
        let tiled = r#""brush": "draw", "symmetry": "x", "tile_count": 3, "tile_offset": [0.5, 0, 0]"#;
        let all = strokes(&one(tiled), &gauge).unwrap();
        let places = all.iter().map(|s| (s.points[0].at[0], s.symmetry.origin[0]));
        assert!(places.eq([(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)]));
    }
}
