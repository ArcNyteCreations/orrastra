// SPDX-License-Identifier: GPL-3.0-or-later
//! Model files of other programs, as geometry.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use anyhow::{Result, ensure};
use orrastra_exchange::{Form, Model, Piece};
use orrastra_geometry::{Column, Cuts, Faces, Geometry};
use orrastra_scene::{Frames, Map};

use crate::linked::{self, Seen};
use crate::{Call, Data, NodeCode, Reads, Sort, Time};

pub(crate) const CODES: &[NodeCode] = &[NodeCode {
    of: "file_geometry",
    version: 1,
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
pub(crate) fn opened(path: &Path, fps: f64) -> Result<Arc<Model>> {
    const MANY: usize = 16;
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
pub(crate) fn plays(model: &Model, names: &str, [offset, speed]: [f64; 2], now: Time) -> (Time, Frames) {
    let [first, last] = model.frames;
    if speed <= 0.0 || last <= first || !model.moves(&model.chosen(names)) {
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

fn model(call: &Call) -> Result<(PathBuf, Arc<Model>, Vec<bool>)> {
    ensure!(!call.word("path").trim().is_empty(), "Choose a file");
    let path = call.file("path")?;
    let model = opened(&path, call.time().fps)?;
    let names = call.word("objects");
    let chosen = model.chosen(names);
    ensure!(
        chosen.contains(&true) || names.trim().is_empty(),
        "Nothing in {} is called {names}",
        model.name()
    );
    Ok((path, model, chosen))
}

fn needs(call: &Call) -> Result<u64> {
    let (_, model, chosen) = model(call)?;
    let size = model.size(&chosen);
    // a piece as it is read, and all pieces as they are put together
    let parts = [(size.points, 60), (size.corners, 40), (size.faces, 16)];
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
        let wide = match piece.form {
            Form::Triangles => 0.0,
            Form::Curves => LINE,
            Form::Dots => DOT,
        };
        self.loose |= piece.form != Form::Triangles;
        self.radius.resize(self.place.len() / 3, (0.5 * wide * scale) as f32);
        if piece.corners.is_empty() {
            return;
        }

        let corners = || piece.corners.iter().map(|c| *c as usize);
        let before = self.point.len();
        self.point.extend(corners().map(|c| first + c as i64));
        let many = self.point.len();
        if piece.uv.is_empty() {
            self.uv.resize(if self.uv.is_empty() { 0 } else { 2 * many }, 0.0);
        } else {
            self.uv.resize(2 * before, 0.0); // for those before it, which had none
            self.uv.extend(corners().flat_map(|c| piece.uv[c]));
        }
        self.normal.reserve(3 * piece.corners.len());
        match piece.form {
            Form::Triangles if !piece.normals.is_empty() => {
                self.normal.extend(corners().flat_map(|c| piece.normals[c]));
            }
            Form::Triangles => {
                for triangle in piece.corners.as_chunks::<3>().0 {
                    let up = facing(triangle.map(|c| piece.points[c as usize]));
                    self.normal.extend([up; 3].as_flattened());
                }
            }
            _ => self.normal.resize(3 * many, 0.0),
        }
        if piece.form == Form::Triangles {
            self.start.extend((before..many).step_by(3).map(|c| c as i64));
        } else {
            let mut at = before as i64;
            for many in &piece.curves {
                self.start.push(at);
                at += i64::from(*many);
            }
        }
        let material = piece.material.map(|m| &model.materials[m]);
        self.runs.push(Run {
            end: self.start.len() as u64,
            name: model.things[piece.thing].name.clone(),
            material: material.map_or_else(|| "".into(), |m| m.name.clone()),
            ours: material
                .and_then(|m| slots?.text(&m.name))
                .map_or_else(|| "".into(), |id| Arc::from(&**id)),
            color: material.map_or(GREY, |m| m.color),
            closed: piece.form == Form::Triangles,
        });
    }
}

/// The way a triangle faces, as long as 1.
fn facing([a, b, c]: [[f32; 3]; 3]) -> [f32; 3] {
    let way = |p: [f32; 3]| [0, 1, 2].map(|k| f64::from(p[k]) - f64::from(a[k]));
    let (b, c) = (way(b), way(c));
    let up = [
        b[1] * c[2] - b[2] * c[1],
        b[2] * c[0] - b[0] * c[2],
        b[0] * c[1] - b[1] * c[0],
    ];
    let long = up.iter().map(|x| x * x).sum::<f64>().sqrt();
    up.map(|x| if long > 0.0 { (x / long) as f32 } else { 0.0 })
}

fn work(call: &Call) -> Result<Vec<Data>> {
    let bench = call.bench;
    let (path, model, chosen) = model(call)?;
    let [offset, speed] = ["offset", "speed"].map(|id| call.number(id));
    let first = model.frames[0];
    let frame = first + (call.time().frame - offset - first) * speed.max(0.0);
    let mut made = Made::default();
    let scale = call.number("scale");
    let slots = call.setting("materials").map();
    model.read(frame, &chosen, |piece| {
        bench.job.check()?;
        made.take(piece, &model, slots, scale);
        Ok(())
    })?;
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
