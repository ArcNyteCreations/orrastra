// SPDX-License-Identifier: GPL-3.0-or-later
//! The nodes of a camera. A wire between them carries the settings of all that came before; only the last one, Camera, makes a path
//! of them, over the whole shot. None of them ever changes a simulation.

mod optics;
mod path;
mod rigs;
mod shots;

use std::cell::LazyCell;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use orrastra_geometry::vector::Vector;
use orrastra_geometry::{Formula, Geometry, ValueKind};
use orrastra_scene::{Kind, Map, Matrix, Name, Node, NodeKind, Scene, Time, Value};

pub use optics::{Lens, fisheye_polynomial, shutter_curve};
pub(crate) use path::{Chain, long_enough};
pub use path::{FIRST, Path, Shot, Stage};
pub use shots::{Around, READY_SHOTS, ReadyShot, Step as ShotStep};

use crate::channels::places;
use crate::key::KeyMaker;
use crate::{Call, Data, Key, NodeCode, Sort};

/// The type a camera ends in: the node that stands for all of it.
pub const CAMERA: &str = "camera_output";

const fn stage(of: &'static str) -> NodeCode {
    NodeCode {
        of,
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: staged,
    }
}

pub(crate) const CODES: &[NodeCode] = &[
    stage("camera_body"),
    stage("camera_focus"),
    stage("camera_impact"),
    stage("camera_lens"),
    stage("camera_move"),
    stage("camera_operator"),
    NodeCode {
        of: CAMERA,
        version: 1,
        reads: &[],
        sort: Sort::Shot,
        work: camera,
    },
    NodeCode {
        // it reads the points of a track
        sort: Sort::Rows,
        ..stage("camera_rig")
    },
    stage("camera_shake"),
    stage("camera_stereo"),
];

/// Where the body of a camera stands by itself, without a lens or anything that moves it.
pub fn body(node: &Node) -> Result<Shot> {
    let kind = orrastra_scene::kind("camera_body").context("There is no Camera Body")?;
    let settings = kind
        .settings
        .iter()
        .map(|s| node.setting(&s.id).unwrap_or(&s.default).clone());
    let stage = Stage {
        kind,
        settings: settings.collect(),
        track: None,
    };
    let set = path::Set {
        many: 2,
        aspect: 1.0,
        fps: 24.0,
        places: &|_| None,
    };
    Ok(path::path(&[[stage].into()], &set)?.at(FIRST as f64))
}

/// Puts a node behind those that come in.
fn staged(call: &Call) -> Result<Vec<Data>> {
    let mut all = vec![];
    if &*call.kind.id != "camera_body" {
        match call.all("camera").next() {
            Some(Data::Camera(before)) => all.extend_from_slice(before),
            _ => bail!("Wire a camera into it. A camera begins with Camera Body"),
        }
    }
    let mut settings = call.settings.to_vec();
    for (setting, value) in call.kind.settings.iter().zip(&mut settings) {
        let input = call
            .kind
            .inputs
            .iter()
            .find(|i| i.id == setting.id && &*i.carries == "value");
        if let Some(wired) = input.and_then(|i| call.any(&i.id)) {
            *value = one_value(&wired, &setting.kind).with_context(|| {
                format!(
                    "{} takes one value for the whole camera, not one for each point",
                    setting.name
                )
            })?;
        }
    }
    let track = match call.kind.inputs.iter().any(|i| &*i.id == "track") {
        true => call
            .geometries("track")
            .next()
            .map(|track| line(call, track))
            .transpose()?,
        false => None,
    };
    let stage = Stage {
        kind: call.kind,
        settings,
        track,
    };
    check(&stage)?;
    all.push(stage);
    Ok(vec![Data::Camera(all.into())])
}

/// What a wire gives as a setting, when it is the same everywhere.
fn one_value(wired: &Formula, kind: &Kind) -> Option<Value> {
    let as_kind = |kind| wired.to(kind).everywhere();
    let within = |range: &orrastra_scene::Range, x: f32| f64::from(x).clamp(range.min, range.max);
    Some(match kind {
        Kind::Numbers(range) => {
            let all = as_kind(ValueKind::Vector)?;
            Value::List(all.iter().map(|x| within(range, *x).into()).collect())
        }
        Kind::Number(range) => within(range, *as_kind(ValueKind::Number)?.first()?).into(),
        _ => return None,
    })
}

/// The points of the first curve, in order; of all points when there is none.
fn line(call: &Call, track: &Geometry) -> Result<Arc<[Vector]>> {
    let track = track.real(call.bench)?;
    let track = track.held(call.bench)?;
    let line: Vec<Vector> = if track.faces() == 0 {
        track.place
    } else {
        let points = track.points(0);
        let round = points.first().filter(|_| track.closed[0]);
        points.iter().chain(round).map(|p| track.place[*p]).collect()
    };
    ensure!(line.len() > 1, "The track needs a curve with two points or more");
    Ok(line.into())
}

/// What no range of a single setting can say.
fn check(stage: &Stage) -> Result<()> {
    match &*stage.kind.id {
        "camera_body" => drop(shutter_curve(stage.word("shutter_curve"))?),
        "camera_focus" => {
            let named = |on, object| stage.word(on) != "object" || !stage.word(object).is_empty();
            let named = named("on", "object") && (!stage.on("pull") || named("to_on", "to_object"));
            ensure!(named, "Say which object to focus on");
        }
        "camera_impact" => drop(path::blows(stage.word("frames"))?),
        "camera_lens" => {
            fisheye_polynomial(stage.word("fisheye_poly"))?;
            let written = stage.word("kind") != "custom" || !stage.word("code").is_empty();
            ensure!(written, "The type Custom needs its Camera Script");
        }
        "camera_move" => {
            let kind = stage.word("move");
            let grows = matches!(kind, "zoom" | "dolly zoom" | "rack focus");
            ensure!(
                !grows || stage.number("amount") > 0.0,
                "A {kind} needs an Amount above 0"
            );
        }
        "camera_stereo" => {
            let fits = !stage.on("pole_merge") || stage.number("pole_from") <= stage.number("pole_to");
            ensure!(fits, "Pole Merge can't end below the angle where it starts");
        }
        _ => {}
    }
    Ok(())
}

/// The path of a camera, for as many frames as its key says.
fn camera(call: &Call) -> Result<Vec<Data>> {
    let last = call.time();
    let many = (last.frame as i64 - FIRST + 1) as usize;
    let upstream = call.upstream();
    let scene = upstream.scene();
    let frames = frames(last.fps, many);
    let chains = upstream.over()?.into_iter().filter_map(|data| match data {
        Data::Camera(chain) => Some(chain),
        _ => None,
    });
    let chains: Vec<Chain> = chains.collect();
    ensure!(
        !chains.is_empty(),
        "Wire a camera into it. A camera begins with Camera Body"
    );
    let set = path::Set {
        many,
        aspect: aspect(scene, call.setting("width"), call.setting("height")),
        fps: last.fps,
        places: &|name| places_of(scene, upstream.node, name, &frames),
    };
    let mut path = path::path(&chains, &set)?;
    path.size = own_size(call.setting("width"), call.setting("height"));
    Ok(vec![Data::CameraPath(path.into())])
}

/// The moments a path of so many frames is made of.
pub(crate) fn frames(fps: f64, many: usize) -> Vec<Time> {
    let frame = |i: usize| (FIRST + i as i64) as f64;
    (0..many).map(|i| Time { frame: frame(i), fps }).collect()
}

fn own_size(width: &Value, height: &Value) -> Option<[u32; 2]> {
    let size = [width, height].map(|x| x.number().unwrap_or(0.0) as u32);
    size.iter().all(|x| *x > 0).then_some(size)
}

/// The width over the height of the picture that a camera with these settings makes, as seen.
pub fn aspect(scene: &Scene, width: &Value, height: &Value) -> f64 {
    let render = scene.top("render").and_then(Value::map);
    let number = |id: &str, without: f64| render.and_then(|r| r.get(id)?.number()).unwrap_or(without);
    let [w, h] = match own_size(width, height) {
        Some(size) => size.map(f64::from),
        None => [number("width", 1920.0), number("height", 1080.0)],
    };
    let pixel = render.and_then(|r| r.map("options")?.get("pixel_aspect")?.number());
    w * pixel.unwrap_or(1.0) / h.max(1.0)
}

/// The object that a camera means by a name: its id or its label. "hero/head" is a joint of one; until characters are here, all of it.
pub fn followed<'a>(scene: &'a Scene, name: &str) -> Option<&'a Name> {
    let find = |name: &str| {
        let known = scene.objects().full(name).map(|(id, _)| id);
        known.or_else(|| scene.called(name).next())
    };
    find(name).or_else(|| find(name.split_once('/')?.0))
}

/// Where the origin of an object is at each of these moments, as this camera's nodes see it: they don't know what takes the camera along.
pub(crate) fn places_of(scene: &Scene, camera: &str, name: &str, frames: &[Time]) -> Option<Arc<[Vector]>> {
    let id = followed(scene, name)?;
    let own = scene.objects_of(camera).next();
    let mut places = places(scene, *frames.first()?);
    let at = |time: &Time| {
        places.go_to(time.frame);
        let at = places.frame(id)?.at;
        let back = own.and_then(|own| places.world(own)?.back());
        Some(back.map_or(at, |back| back.point(at)))
    };
    frames.iter().map(at).collect()
}

/// Where an object that a camera goes by is at each frame, and what that hangs on.
pub(crate) struct Track {
    /// The object, and the one that takes the camera along.
    of: (Name, Option<Name>),
    fps: f64,
    at: Vec<Vector>,
    pub key: Key,
    /// Those two and their parents.
    by: Vec<Name>,
    /// One of the parents shows nodes, which can move what goes along with it.
    by_nodes: bool,
    /// An expression or a constraint has a say, which can look at anything.
    by_all: bool,
}

impl Track {
    /// Takes what it can from the one it had.
    pub fn of(scene: &Scene, camera: &str, name: &str, fps: f64, many: usize, old: Option<Track>) -> Option<Track> {
        let of = (followed(scene, name)?.clone(), scene.objects_of(camera).next().cloned());
        let old = old.filter(|old| old.of == of && old.fps == fps);
        if old.as_ref().is_some_and(|old| old.at.len() == many) {
            return old;
        }
        let mut at = old.map_or(vec![], |old| old.at);
        at.truncate(many);
        if at.len() < many {
            at.extend(places_of(scene, camera, name, &frames(fps, many)[at.len()..])?.iter());
        }
        let mut key = KeyMaker::new("track");
        at.iter().flatten().for_each(|x| {
            key.number(x.to_bits());
        });
        let mut track = Track {
            of,
            fps,
            at,
            key: key.done(),
            by: vec![],
            by_nodes: false,
            by_all: false,
        };
        track.look(scene);
        Some(track)
    }

    /// Finds what it hangs on.
    fn look(&mut self, scene: &Scene) {
        let mut left: Vec<Name> = self.of.1.iter().chain([&self.of.0]).cloned().collect();
        while let Some(id) = left.pop() {
            if self.by.contains(&id) {
                continue;
            }
            let Some(object) = scene.objects().get(&id) else {
                self.by_all = true;
                return;
            };
            let all = object.all();
            self.by_all |= ["expr", "constraints", "parent_later"]
                .iter()
                .any(|k| all.get(k).is_some());
            if let Some(parent) = object.parent() {
                let parent = scene.objects().full(parent).map_or(parent, |(id, _)| id);
                self.by_nodes |= scene.objects().get(parent).is_some_and(|p| p.node().is_some());
                left.push(parent.clone());
            }
            self.by.push(id);
        }
    }

    /// Whether it is still right in another version of the scene, where these objects are the same or not.
    pub fn holds(&self, nodes_differ: bool, stays: impl Fn(&Name) -> bool) -> bool {
        !self.by_all && !(self.by_nodes && nodes_differ) && self.by.iter().all(stays)
    }
}

/// The objects that a node of a camera goes by, with these settings.
pub(crate) fn follows<'a>(kind: &'static NodeKind, settings: &'a [Value]) -> Vec<&'a str> {
    path::follows(kind, settings).collect()
}

/// A camera of a scene: the node its nodes end in, which stands for all of them.
#[derive(Clone, Copy)]
pub struct Camera<'a> {
    pub id: &'a Name,
    pub node: &'a Node,
    /// The object that shows where it is, when there is one.
    pub object: Option<&'a Name>,
    pub name: &'a Name,
}

/// The cameras of a scene that have something wired in, by their names.
pub fn cameras(scene: &Scene) -> Vec<Camera<'_>> {
    let mut all = vec![];
    let ends = scene.nodes().iter().filter(|(_, node)| *node.kind == *CAMERA);
    for (id, node) in ends.filter(|(id, _)| is_camera(scene, id).is_some()) {
        let object = scene.objects_of(id).next();
        let label = object.and_then(|object| scene.objects().get(object)?.label());
        let own = match node.setting("name") {
            Some(Value::Text(name)) => Some(name),
            _ => None,
        };
        let name = label.or(own).filter(|name| !name.is_empty()).unwrap_or(id);
        all.push(Camera { id, node, object, name });
    }
    all.sort_by(|a, b| (a.name, a.id).cmp(&(b.name, b.id)));
    all
}

/// The camera that is looked through at a frame: the one that the last marker before it cuts to, and before the first cut the one of
/// the render settings. None when that is the settings' own camera.
pub fn in_use(scene: &Scene, frame: f64) -> Option<Name> {
    let known = LazyCell::new(|| cameras(scene)); // that looks at all nodes, and most scenes name their cameras by id
    let render = scene.top("render").and_then(Value::map)?;
    let active = render.text("active_camera").and_then(|id| is_camera(scene, id));
    let has_own = render.map("camera").is_some_and(|camera| !camera.is_empty());
    let active = match active {
        Some(active) => active,
        None if has_own => return None,
        None => match &known[..] {
            [only] => only.id, // nothing else to look through
            _ => return None,
        },
    };
    let cut = |marker| cut(scene, &known, marker);
    let cuts = markers(scene).filter_map(|marker| Some((marker.get("frame")?.number()?, cut(marker)?)));
    let past = cuts.filter(|(at, _)| *at <= frame);
    let last = past.fold(None, |last: Option<(f64, &Name)>, next| match last {
        Some(last) if last.0 >= next.0 => Some(last),
        _ => Some(next),
    });
    Some(last.map_or(active, |(_, id)| id).clone())
}

fn markers(scene: &Scene) -> impl Iterator<Item = &Map> {
    let all = scene.top("markers").and_then(Value::list).unwrap_or_default();
    all.iter().filter_map(Value::map)
}

/// The camera that a marker cuts to: the one it was made for, else one of its name.
fn cut<'a>(
    scene: &'a Scene,
    known: &LazyCell<Vec<Camera<'a>>, impl FnOnce() -> Vec<Camera<'a>>>,
    marker: &Map,
) -> Option<&'a Name> {
    let by_id = marker.text("camera").and_then(|id| is_camera(scene, id));
    let name = marker.text("name");
    by_id.or_else(|| is_camera(scene, name?)).or_else(|| {
        let mut called = known.iter().filter(|camera| Some(camera.name) == name);
        called.next().map(|camera| camera.id)
    })
}

/// The id as the scene has it, when a camera with something wired in has it.
pub fn is_camera<'a>(scene: &'a Scene, id: &str) -> Option<&'a Name> {
    let (id, node) = scene.nodes().full(id)?;
    let is = *node.kind == *CAMERA && !node.muted() && !scene.wires_in(id).all(|wire| wire.muted());
    is.then_some(id)
}

/// The first frame after each cut from one camera to another.
pub fn cuts(scene: &Scene) -> Vec<f64> {
    let mut frames: Vec<f64> = markers(scene).filter_map(|m| m.get("frame")?.number()).collect();
    frames.push(scene.frames()[0].min(0.0));
    frames.sort_by(f64::total_cmp);
    frames.dedup();
    let used: Vec<_> = frames.iter().map(|frame| in_use(scene, *frame)).collect();
    let cuts = used.windows(2).zip(&frames[1..]).filter(|(two, _)| two[0] != two[1]);
    cuts.map(|(_, frame)| *frame).collect()
}

/// How the object of a camera, and what that hangs on, take it along from where its nodes put it.
pub fn carried(scene: &Scene, camera: &str, time: Time) -> Matrix {
    let object = scene.objects_of(camera).next();
    let world = object.and_then(|object| places(scene, time).world(object));
    world.unwrap_or(Matrix::NONE)
}
