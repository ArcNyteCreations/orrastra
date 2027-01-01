// SPDX-License-Identifier: GPL-3.0-or-later
//! A free shape: a solid of points that a hand put anywhere, and the faces between them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, ensure};
use orrastra_field::{Cage, CageFace, CagePoint, ShapeKind};
use orrastra_scene::{Map, Value};

use super::there;
use crate::{Call, Data};

pub(super) fn cage(call: &Call) -> Result<Vec<Data>> {
    let (points, faces) = read_cage(call.setting("cage"))?;
    there(call, ShapeKind::Cage(Arc::new(Cage::new(points, faces))))
}

/// The points and faces of a free shape as a scene keeps them: `points` as `[x, y, z, "id"]`, and `faces` with an `id`, their `points` by
/// id, and the same for their `flats` where they are folded.
pub fn read_cage(value: &Value) -> Result<(Vec<CagePoint>, Vec<CageFace>)> {
    let all = value.map().context("This free shape has no points and faces")?;
    let list = |name: &str| {
        let list = all.get(name).and_then(Value::list);
        list.with_context(|| format!("This free shape has no list of {name}"))
    };
    let mut points = vec![];
    let mut places = HashMap::new();
    for point in list("points")? {
        let [x, y, z, id] = point.list().unwrap_or_default() else {
            return Err(anyhow!("A point of this free shape can't be read"));
        };
        let at = [x, y, z].map(|x| x.number().filter(|x| x.is_finite()).unwrap_or(f64::NAN));
        let id: Arc<str> = id.text().context("A point of this free shape has no id")?.into();
        ensure!(
            at.iter().all(|x| x.is_finite()),
            "Point {id} of this free shape is no place"
        );
        let twice = places.insert(id.clone(), points.len() as u32).is_some();
        ensure!(!twice, "Two points of this free shape are both called {id}");
        points.push(CagePoint { id, at });
    }
    let mut names = HashSet::new();
    let mut faces = vec![];
    for face in list("faces")? {
        let id = face.map().and_then(|f| f.text("id"));
        let id = id.context("A face of this free shape has no id")?.clone();
        ensure!(
            names.insert(id.clone()),
            "Two faces of this free shape are both called {id}"
        );
        let round = |of: Option<&Value>| -> Result<Vec<u32>> {
            let all = of.and_then(Value::list).unwrap_or_default().iter();
            let all: Option<Vec<u32>> = all.map(|p| places.get(p.text()?).copied()).collect();
            let all = all.with_context(|| format!("Face {id} of this free shape lies on a point that isn't there"))?;
            ensure!(all.len() > 2, "Face {id} of this free shape has fewer than 3 points");
            Ok(all)
        };
        let of = face.map().expect("it has an id");
        let around = round(of.get("points"))?;
        let flats = of.get("flats").and_then(Value::list).unwrap_or_default();
        let flats: Vec<Vec<u32>> = flats.iter().map(|flat| round(Some(flat))).collect::<Result<_>>()?;
        let mut face = CageFace { id, around, flats };
        // pieces that don't fill it would leave a hole
        if !face.flats.is_empty() && !is_closed(face.flats.iter().map(|f| (f, 1)).chain([(&face.around, -1)])) {
            face.fold(&points, true);
        }
        faces.push(face);
    }
    ensure!(
        is_closed(faces.iter().map(|f| (&f.around, 1))),
        "The faces of this free shape leave a hole, so it has no inside"
    );
    Ok((points, faces))
}

/// Whether each side of these outlines has another that runs back along it.
fn is_closed<'a>(all: impl Iterator<Item = (&'a Vec<u32>, i32)>) -> bool {
    let mut open: HashMap<[u32; 2], i32> = HashMap::new();
    for (around, way) in all {
        for (i, a) in around.iter().enumerate() {
            let b = around[(i + 1) % around.len()];
            *open.entry([*a.min(&b), *a.max(&b)]).or_default() += if *a < b { way } else { -way };
        }
    }
    open.values().all(|n| *n == 0)
}

/// The opposite of [`read_cage`].
pub fn write_cage(points: &[CagePoint], faces: &[CageFace]) -> Value {
    let place = |p: &CagePoint| {
        Value::List(
            p.at.iter()
                .map(|x| (*x).into())
                .chain([Value::Text(p.id.clone())])
                .collect(),
        )
    };
    let round = |all: &Vec<u32>| {
        Value::List(
            all.iter()
                .map(|i| Value::Text(points[*i as usize].id.clone()))
                .collect(),
        )
    };
    let face = |f: &CageFace| {
        let flats = (!f.flats.is_empty()).then(|| ("flats".into(), Value::List(f.flats.iter().map(round).collect())));
        let all = [
            ("id".into(), Value::Text(f.id.clone())),
            ("points".into(), round(&f.around)),
        ];
        Value::Map(all.into_iter().chain(flats).collect::<Map>())
    };
    let all = [
        ("points".into(), Value::List(points.iter().map(place).collect())),
        ("faces".into(), Value::List(faces.iter().map(face).collect())),
    ];
    Value::Map(all.into_iter().collect())
}
