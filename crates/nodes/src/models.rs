// SPDX-License-Identifier: GPL-3.0-or-later
//! Model files of other programs, as geometry.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use anyhow::{Result, anyhow, ensure};
use orrastra_exchange::{Form, Model, Piece};
use orrastra_geometry::{Column, Cuts, Faces, Geometry};
use orrastra_scene::{Frames, Map};

use crate::linked::{self, Seen};
use crate::{Call, Data, NodeCode, Reads, Sort, Time};

pub(crate) const CODES: &[NodeCode] = &[NodeCode {
    of: "file_geometry",
    version: 2,
    reads: &[Reads::Model("path")],
    sort: Sort::Whole(needs),
    work,
}];

/// As wide as what has no width of its own is drawn, in meters.
const DOT: f64 = 0.01;
const LINE: f64 = 0.001;
/// Of a face without a material.
const GREY: [f32; 3] = [0.8; 3];

/// A model file that was opened not long ago is not looked through again while it stays the same: its points are read at each frame.
/// Some kinds are read as a whole. Of those that were not asked for last, no more than `MOST` bytes stay in memory.
pub(crate) fn opened(path: &Path, fps: f64) -> Result<Arc<Model>> {
    const MANY: usize = 256;
    const MOST: u64 = 1 << 30;
    type Known = (PathBuf, u64, Vec<Seen>, Arc<Model>);
    static ALL: LazyLock<Mutex<Vec<Known>>> = LazyLock::new(Mutex::default);
    let all = || ALL.lock().unwrap_or_else(PoisonError::into_inner);
    let of = |model: &Model| -> Vec<Seen> { model.files.iter().map(|file| linked::seen(file)).collect() };
    let known = {
        let mut all = all();
        let at = all.iter().position(|(p, f, ..)| p == path && *f == fps.to_bits());
        at.map(|at| {
            let one = all.remove(at);
            let found = (one.2.clone(), one.3.clone());
            all.push(one);
            let mut held = 0;
            for (_, _, _, model) in all.iter().rev() {
                let own = model.held();
                held += own;
                if own > 0 && held > MOST && own < held {
                    model.let_go();
                    held -= own;
                }
            }
            found
        })
    };
    if let Some((seen, model)) = known
        && of(&model) == seen
    {
        return Ok(model);
    }
    let model = Arc::new(Model::open(path, fps)?);
    let one = (path.to_path_buf(), fps.to_bits(), of(&model), model.clone());
    let mut all = all();
    all.retain(|(p, f, ..)| p != path || *f != one.1);
    if all.len() >= MANY {
        all.remove(0);
    }
    all.push(one);
    Ok(model)
}

/// The moment whose picture of the file is the one of `now`, and for which frames that is so. It goes by the file's frames, moved by
/// `offset` and `speed` times as fast.
pub(crate) fn plays(model: &Model, [names, part]: [&str; 2], [offset, speed]: [f64; 2], now: Time) -> (Time, Frames) {
    let [first, last] = model.frames;
    let moves = || match part {
        "" => model.moves(&model.chosen(names)),
        part => model.called(part).is_some_and(|i| model.things[i].bends),
    };
    if speed <= 0.0 || last <= first || !moves() {
        return (now.at(0.0), Frames::ALL);
    }
    let from = first + offset;
    let to = from + (last - first) / speed;
    let (before, after) = (f64::NEG_INFINITY, f64::INFINITY);
    match now.frame {
        frame if frame <= from => (now.at(from), Frames { from: before, to: from }),
        frame if frame >= to => (now.at(to), Frames { from: to, to: after }),
        _ => (now, Frames::NONE),
    }
}

/// The other files that one goes by, also when it can't be read for want of them.
pub(crate) fn beside(path: &Path) -> Vec<PathBuf> {
    orrastra_exchange::beside(path).unwrap_or_default()
}

/// A file, which of its things are wanted, and the one that is wanted alone, as it is seen from itself.
type Wanted = (PathBuf, Arc<Model>, Vec<bool>, Option<usize>);

fn model(call: &Call) -> Result<Wanted> {
    ensure!(!call.word("path").trim().is_empty(), "Choose a file");
    let path = call.file("path")?;
    let model = opened(&path, call.time().fps)?;
    let part = call.word("part");
    if !part.is_empty() {
        let at = model.called(part);
        let at = at.ok_or_else(|| anyhow!("Nothing in {} is called {part}", model.name()))?;
        let chosen = (0..model.things.len()).map(|i| i == at).collect();
        return Ok((path, model, chosen, Some(at)));
    }
    let names = call.word("objects");
    let chosen = model.chosen(names);
    ensure!(
        chosen.contains(&true) || names.trim().is_empty(),
        "Nothing in {} is called {names}",
        model.name()
    );
    Ok((path, model, chosen, None))
}

fn needs(call: &Call) -> Result<u64> {
    let (_, model, chosen, _) = model(call)?;
    let size = model.size(&chosen);
    // a piece as it is read, and all pieces as they are put together
    let parts = [(size.points, 60), (size.corners, 60), (size.faces, 16)];
    Ok(parts.iter().fold(0, |sum: u64, (many, each)| {
        sum.saturating_add(many.saturating_mul(*each))
    }))
}

/// Faces that came together.
struct Run {
    /// The first face behind them.
    end: u64,
    name: Arc<str>,
    material: Arc<str>,
    /// The one of the scene that stands for it, by its id.
    ours: Arc<str>,
    color: [f32; 3],
    closed: bool,
}

/// The one that a face came with.
fn run(all: &[Run], face: u64) -> &Run {
    &all[all.partition_point(|run| run.end <= face)]
}

#[derive(Default)]
struct Made {
    place: Vec<f32>,
    radius: Vec<f32>,
    loose: bool,
    point: Vec<i64>,
    normal: Vec<f32>,
    uv: Vec<f32>,
    start: Vec<i64>,
    runs: Vec<Run>,
}

impl Made {
    fn take(&mut self, piece: Piece, model: &Model, slots: Option<&Map>, scale: f64) {
        let first = self.place.len() as i64 / 3;
        self.place.reserve(3 * piece.points.len());
        let scaled = |x: &f32| (f64::from(*x) * scale) as f32;
        self.place.extend(piece.points.as_flattened().iter().map(scaled));
        let solid = piece.form == Form::Faces;
        let wide = match piece.form {
            Form::Faces => 0.0,
            Form::Curves => LINE,
            Form::Dots => DOT,
        };
        self.loose |= !solid;
        self.radius.resize(self.place.len() / 3, (0.5 * wide * scale) as f32);
        if piece.corners.is_empty() {
            return;
        }

        let before = self.point.len();
        self.point.extend(piece.corners.iter().map(|c| first + i64::from(*c)));
        let many = self.point.len();
        if piece.uv.is_empty() {
            self.uv.resize(if self.uv.is_empty() { 0 } else { 2 * many }, 0.0);
        } else {
            self.uv.resize(2 * before, 0.0); // for those before it, which had none
            self.uv.extend(piece.uv.as_flattened());
        }
        let of_each = |i: usize| piece.many.get(i).map_or(3, |many| *many as usize);
        let faces = if piece.many.is_empty() {
            piece.corners.len() / 3
        } else {
            piece.many.len()
        };
        self.normal.reserve(3 * piece.corners.len());
        self.start.reserve(faces);
        let mut at = 0;
        for i in 0..faces {
            let corners = &piece.corners[at..at + of_each(i)];
            self.start.push((before + at) as i64);
            at += corners.len();
            if solid && piece.normals.is_empty() {
                let up = facing(corners.iter().map(|c| piece.points[*c as usize]));
                corners.iter().for_each(|_| self.normal.extend(up));
            }
        }
        self.normal.extend(piece.normals.as_flattened());
        self.normal.resize(3 * many, 0.0);

        let mut end = self.start.len() - faces;
        for (many, material) in &piece.materials {
            end += many;
            let material = material.map(|m| &model.materials[m]);
            self.runs.push(Run {
                end: end as u64,
                name: model.things[piece.thing].name.clone(),
                material: material.map_or_else(|| "".into(), |m| m.name.clone()),
                ours: material
                    .and_then(|m| slots?.text(&m.name))
                    .map_or_else(|| "".into(), |id| Arc::from(&**id)),
                color: material.map_or(GREY, |m| m.color),
                closed: solid,
            });
        }
    }
}

/// The way a face looks, as long as 1. One that isn't flat looks where most of it does.
fn facing(mut points: impl Iterator<Item = [f32; 3]>) -> [f32; 3] {
    let Some(a) = points.next() else { return [0.0; 3] };
    let from_a = points.map(|p| [0, 1, 2].map(|k| f64::from(p[k]) - f64::from(a[k])));
    let (mut up, mut last) = ([0.0; 3], [0.0; 3]);
    for p in from_a {
        up[0] += last[1] * p[2] - last[2] * p[1];
        up[1] += last[2] * p[0] - last[0] * p[2];
        up[2] += last[0] * p[1] - last[1] * p[0];
        last = p;
    }
    let long = up.iter().map(|x| x * x).sum::<f64>().sqrt();
    up.map(|x| if long > 0.0 { (x / long) as f32 } else { 0.0 })
}

fn work(call: &Call) -> Result<Vec<Data>> {
    let bench = call.bench;
    let (path, model, chosen, alone) = model(call)?;
    let [offset, speed] = ["offset", "speed"].map(|id| call.number(id));
    let first = model.frames[0];
    let frame = first + (call.time().frame - offset - first) * speed.max(0.0);
    let mut made = Made::default();
    let scale = call.number("scale");
    let slots = call.setting("materials").map();
    let each = |piece| {
        bench.job.check()?;
        made.take(piece, &model, slots, scale);
        Ok(())
    };
    match alone {
        Some(thing) => model.read_own(frame, thing, call.on("plain"), each)?,
        None => model.read(frame, &chosen, each)?,
    }
    if made.place.is_empty() {
        return Ok(vec![Geometry::empty().into()]);
    }

    let points = Cuts::even(made.place.len() as u64 / 3);
    let mut geometry = Geometry::points(Column::from_vec(bench, &points, 3, made.place)?, points.clone());
    if made.loose {
        geometry
            .points
            .set("pscale", Column::from_vec(bench, &points, 1, made.radius)?);
    }
    if !made.runs.is_empty() {
        let (corners, faces) = (Cuts::even(made.point.len() as u64), Cuts::even(made.start.len() as u64));
        let runs = Arc::new(made.runs);
        let has_ours = runs.iter().any(|run| !run.ours.is_empty());
        let [closed, name, material, ours, color] = std::array::from_fn(|_| runs.clone());
        let build = Faces {
            point: Column::from_vec(bench, &corners, 1, made.point)?,
            start: Column::from_vec(bench, &faces, 1, made.start)?,
            closed: Column::make(bench, &faces, 1, move |all| {
                all.map(|f| Ok(u8::from(run(&closed, f).closed))).collect()
            })?,
        };
        geometry = geometry.with_faces(build, corners.clone(), faces.clone());
        let path: Arc<str> = path.to_string_lossy().into();
        let texts = [
            (
                "name",
                Column::texts(bench, &faces, move |all| {
                    all.map(|f| Ok(run(&name, f).name.clone())).collect()
                })?,
            ),
            (
                "file",
                Column::texts(bench, &faces, move |all| Ok(all.map(|_| path.clone()).collect()))?,
            ),
            (
                "file_material",
                Column::texts(bench, &faces, move |all| {
                    all.map(|f| Ok(run(&material, f).material.clone())).collect()
                })?,
            ),
        ];
        for (id, texts) in texts {
            geometry.faces.set(id, texts);
        }
        if has_ours {
            let ours = Column::texts(bench, &faces, move |all| {
                all.map(|f| Ok(run(&ours, f).ours.clone())).collect()
            })?;
            geometry.faces.set("material", ours);
        }
        let color = Column::make(bench, &faces, 3, move |all| {
            Ok(all.flat_map(|f| run(&color, f).color).collect())
        })?;
        geometry.faces.set("Cd", color);
        geometry
            .corners
            .set("N", Column::from_vec(bench, &corners, 3, made.normal)?);
        if !made.uv.is_empty() {
            geometry
                .corners
                .set("uv", Column::from_vec(bench, &corners, 2, made.uv)?);
        }
    }
    Ok(vec![geometry.into()])
}
