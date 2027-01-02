// SPDX-License-Identifier: GPL-3.0-or-later
//! Loft: a solid through outlines one over the other.

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::{Loft, Section, SectionForm, ShapeKind, outline as line};
use orrastra_scene::Value;

use super::{list, outline, there};
use crate::{Call, Data};

pub(super) fn loft(call: &Call) -> Result<Vec<Data>> {
    let mut sections: Vec<Section> = list(call.word("sections"))?
        .iter()
        .enumerate()
        .map(|(i, value)| section(value).with_context(|| format!("Section {} can't be used", i + 1)))
        .collect::<Result<_>>()?;
    ensure!(sections.len() >= 2, "A loft needs at least two sections");
    sections.sort_by(|a, b| a.at[2].total_cmp(&b.at[2]));
    let least = sections[1..].iter().zip(&sections).map(|(b, a)| b.at[2] - a.at[2]);
    ensure!(
        least.fold(f64::INFINITY, f64::min) > 1e-9,
        "Two sections are at the same height. Give each a z of its own"
    );
    let square = ["start", "end"].map(|id| call.word(id) == "square");
    there(call, ShapeKind::Loft(Loft { sections, square }))
}

fn section(value: &Value) -> Result<Section> {
    let Value::Map(map) = value else {
        bail!("it isn't written in curly brackets, like {{\"z\": 1, \"shape\": \"circle\", \"size\": [1, 1]}}")
    };
    let number = |id: &str, without: Option<f64>| match map.get(id) {
        Some(value) => value.number().filter(|x| x.is_finite()),
        None => without,
    };
    let pair = |id: &str| match map.get(id) {
        Some(value) => match value.numbers::<2>().filter(|p| p.iter().all(|x| x.is_finite())) {
            Some(pair) => Ok(Some(pair)),
            None => bail!("its {id} needs two numbers"),
        },
        None => Ok(None),
    };
    let z = number("z", None).context("it needs its height, z")?;
    let turn = number("turn", Some(0.0)).context("its turn is no number")?;
    let (mut at, size) = (pair("at")?.unwrap_or_default(), pair("size")?);
    let (form, own) = match map.text("shape").map_or("circle", |shape| shape) {
        "circle" => (SectionForm::Circle, None),
        "box" => (SectionForm::Box, None),
        "drawn" => {
            let points = map.get("points").context("a drawn one needs its points")?;
            let points = outline::joined(outline::drawn(&points.write_short())?).points;
            let [low, high] = line::bounds(&points);
            // drawn beside the middle it stays there
            let (sin, cos) = libm::sincos(turn.to_radians());
            let [x, y] = [0, 1].map(|k| 0.5 * (low[k] + high[k]));
            at = [at[0] + cos * x - sin * y, at[1] + sin * x + cos * y];
            (SectionForm::Drawn(points), Some([0, 1].map(|k| high[k] - low[k])))
        }
        other => bail!("its shape is circle, box or drawn, not {other}"),
    };
    let size = size.or(own).context("it needs a size, its width and height")?;
    ensure!(size.iter().all(|x| *x > 0.0), "its width and height have to be above 0");
    Ok(Section {
        form,
        at: [at[0], at[1], z],
        half: size.map(|x| 0.5 * x),
        turn: turn.to_radians(),
    })
}
