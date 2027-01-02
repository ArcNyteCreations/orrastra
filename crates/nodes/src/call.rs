// SPDX-License-Identifier: GPL-3.0-or-later
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_field::{Shape, ShapeKind, Spot};
use orrastra_geometry::{Bench, Formula, Geometry, ValueKind};
use orrastra_scene::{Map, Matrix as Placing, Name, NodeKind, Scene, Time, Value, outside};

use crate::plan::Seen;
use crate::values::{identity, taken_apart};
use crate::{Data, Matrix, Step, Upstream};

/// How a type of node is worked out.
pub struct NodeCode {
    /// The id of the type.
    pub of: &'static str,
    /// To be raised with every change of what comes out. Results of another version don't count any more, on disk too.
    pub version: u32,
    pub reads: &'static [Reads],
    pub sort: Sort,
    /// Gives what comes out of each output, in their order.
    pub work: fn(&Call) -> Result<Vec<Data>>,
}

/// What a type reads besides its settings and wires. It is given nothing else, so nothing can be missing from its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    Time,
    /// The time, but only for as long as [`orrastra_scene::motion`] makes another place of its settings at another frame.
    Motion,
    /// Its own id: a shape says who made each of its faces.
    Id,
    /// Only when this setting isn't 0, or not all of its numbers are: how fast something moves.
    TimeUnless0(&'static str),
    /// The file that this setting names, or a text wired into the input of the same name. With `####` in it, the one of the frame.
    File(&'static str),
    /// The same for a picture: it may be one of a film, by the settings of [`film_frame`], or stand for tiles.
    Picture(&'static str),
    /// The same for a model file, with the files it keeps its points in. Reads the time too while what its settings choose of it moves:
    /// they are called `objects`, `offset` and `speed`.
    Model(&'static str),
    /// Not what is wired into this input: whoever draws the result asks for that itself. So nothing is worked out anew when it changes.
    Not(&'static str),
    /// The scene file that this setting names, with all that it reads and links itself.
    Scene(&'static str),
    /// The camera that the scene is rendered with.
    Camera,
    /// The solids of the objects that its settings `object` and `collection` name, as they stand from the one that `from` names.
    Objects,
    /// Where the origins of the objects stand that these settings name, as seen from the one that `from` names. What they look like doesn't count.
    Places(&'static [&'static str]),
    /// What these settings were at every half frame from frame 0 to now, when one of them has keys: for what shows its own past.
    Past(&'static [&'static str]),
    /// How long the pass of the simulation it is in is, or one frame.
    Step,
    /// The same, and all simulations that feel each other as they were a pass before. That makes the one it is in one of them. It
    /// may give one output more than its type has: a geometry with what it wants to know in the next pass.
    World,
}

/// The number in the file's name at a frame, as Blender counts: a film of so many pictures that begins at a frame. Without a number of
/// pictures it is the frame itself.
pub(crate) fn film_frame(setting: &dyn Fn(&str) -> f64, frame: f64) -> f64 {
    let many = setting("frames").floor();
    let offset = setting("offset").floor();
    if many < 1.0 {
        return frame.floor() + offset;
    }
    let at = frame.floor() - setting("start").floor();
    let at = if setting("cyclic") != 0.0 {
        at.rem_euclid(many)
    } else {
        at.clamp(0.0, many - 1.0)
    };
    at + 1.0 + offset
}

/// How much a node holds and how long it may take.
pub enum Sort {
    /// Done in microseconds, whatever comes in: it makes formulas and shapes and touches no rows.
    Quick,
    /// Goes block by block, through [`Geometry::set`] or [`orrastra_geometry::Column::make`], so any size will do.
    Rows,
    /// Needs all of its input at once: this many bytes. When there may not be that many it is not begun.
    Whole(fn(&Call) -> Result<u64>),
    /// Has what comes before it worked out itself, as often as it wants and with things given, by [`Call::upstream`].
    Upstream,
    /// Passes on what comes in as it is at another frame, which this tells from the settings and the moment.
    Held(HeldAt),
    /// The end of a camera's nodes: it takes what comes in at every frame of a shot, by [`Upstream::over`]. [`Call::time`] is the last
    /// one.
    Shot,
    /// The end of a simulation: a process of its own makes its frames, and here they are only looked up.
    Simulated,
}

/// The frame a node of [`Sort::Held`] shows.
pub type HeldAt = fn(setting: &dyn Fn(&str) -> Value, now: Time) -> f64;

/// What settings were before. Empty when none of them has keys.
#[derive(Clone, Default)]
pub struct Past {
    /// The moments, from frame 0 to now.
    pub seconds: Vec<f64>,
    /// Each setting at all of them.
    pub of: Vec<(&'static str, Vec<f64>)>,
}

/// All that a node's function gets.
pub struct Call<'a> {
    pub bench: &'a Bench,
    pub(crate) kind: &'static NodeKind,
    pub(crate) settings: &'a [Value],
    /// The input, and what comes in there. Several with the same for one that takes several wires.
    pub(crate) inputs: &'a [(usize, Data)],
    pub(crate) time: Option<Time>,
    pub(crate) id: Option<&'a Name>,
    pub(crate) frame: f64,
    /// The settings that name files, and where those are at this moment.
    pub(crate) files: &'a [(&'static str, String)],
    pub(crate) camera: Option<&'a Seen>,
    /// Where the objects stand that it reads. What they are made of comes in behind its own inputs, one input each.
    pub(crate) placed: &'a [Option<Placing>],
    pub(crate) past: &'a Past,
    /// The scene, when the name of a file comes in by a wire: it says which may be opened.
    pub(crate) names: Option<&'a Scene>,
    pub(crate) upstream: Option<Upstream<'a>>,
    pub(crate) step: Option<&'a Step>,
    pub(crate) node: &'a Name,
}

impl Call<'_> {
    pub fn setting(&self, id: &str) -> &Value {
        let i = self.kind.settings.iter().position(|s| *s.id == *id);
        &self.settings[i.expect("a setting of this type")]
    }

    pub fn number(&self, id: &str) -> f64 {
        self.setting(id).number().unwrap_or_default()
    }

    pub fn numbers<const N: usize>(&self, id: &str) -> [f64; N] {
        self.setting(id).numbers().unwrap_or([0.0; N])
    }

    pub fn word(&self, id: &str) -> &str {
        self.setting(id).text().unwrap_or_default()
    }

    pub fn on(&self, id: &str) -> bool {
        *self.setting(id) == Value::Bool(true)
    }

    /// The moment, for a type that says it reads it.
    pub fn time(&self) -> Time {
        self.time.expect("its code says it reads the time")
    }

    /// The pass it is worked out for, for a type that says it reads it.
    pub fn step(&self) -> &Step {
        self.step.expect("its code says it reads the pass")
    }

    /// What this node gave as its last output in the pass before.
    pub fn carried(&self) -> Option<&Arc<Geometry>> {
        self.step().carried.get(self.node)
    }

    /// Its own id, for a type that says it reads it.
    pub fn id(&self) -> &Name {
        self.id.expect("its code says it reads its id")
    }

    /// The seconds, or 0 for a type that doesn't read them now.
    pub fn seconds(&self) -> f64 {
        self.time.map_or(0.0, Time::seconds)
    }

    /// Where the file is that a setting names, for a type that says it reads it.
    pub fn file(&self, setting: &str) -> Result<PathBuf> {
        let file = self.files.iter().find(|(s, _)| *s == setting);
        there(&file.expect("its code says it reads this file").1)
    }

    /// The tiles that a setting or a wired text with [`outside::TILE`] in it names.
    pub fn tiles(&self, name: &str) -> Result<Vec<(u32, PathBuf)>> {
        let name = &outside::at_frame(name.trim(), self.frame);
        let all = outside::tiles(name);
        ensure!(!all.is_empty(), "None of the tiles {name} are there");
        let mut paths = all.iter().map(|(_, path)| path.to_string_lossy());
        ensure!(
            self.names.is_none_or(
                |scene| scene.may_open(name, self.frame) || paths.all(|path| scene.may_open(&path, self.frame))
            ),
            "{name} is not in the scene's folder. A name that comes by a wire opens only files there"
        );
        Ok(all)
    }

    /// Where the file is that a text names which came in by a wire. The type says it reads the setting of that input's name. Opens
    /// only what [`Scene::may_open`] lets it.
    pub fn file_named(&self, name: &str) -> Result<PathBuf> {
        ensure!(!self.files.is_empty(), "This type of node reads no files");
        let name = name.trim();
        ensure!(
            self.names.is_none_or(|scene| scene.may_open(name, self.frame)),
            "{name} is not in the scene's folder. A name that comes by a wire opens only files there. For any other, type its whole \
             path into one text"
        );
        there(&outside::at_frame(name, self.frame))
    }

    /// The camera that the scene is rendered with: `eye`, `target`, `up`, `fov`, and the `width` and `height` of the picture. When it is
    /// made of nodes, `lens` too, for one that is not plain.
    pub fn camera(&self) -> Result<Cow<'_, Map>> {
        let seen = self
            .camera
            .ok_or_else(|| anyhow!("The scene has no camera yet. Add one"))?;
        let Some(carried) = &seen.carried else {
            return Ok(Cow::Borrowed(&seen.camera));
        };
        let path = self.inputs.iter().find_map(|(_, data)| match data {
            Data::CameraPath(path) => Some(path),
            _ => None,
        });
        let shot = path
            .context("The camera in use can't be worked out")?
            .at(self.frame)
            .carried(carried);
        let mut all = shot.written();
        let own = shot.size.map(|size| size.map(|x| Value::from(i64::from(x))));
        for (i, id) in ["width", "height"].into_iter().enumerate() {
            let size = own.as_ref().map(|own| own[i].clone());
            all.set(id, size.or_else(|| seen.camera.get(id).cloned()).unwrap_or(Value::Null));
        }
        Ok(Cow::Owned(all))
    }

    /// The solids of the objects it reads, and where each stands, for a type that says it reads them.
    pub fn placed(&self) -> impl Iterator<Item = (&Placing, &Arc<Shape>)> {
        let own = self.kind.inputs.len();
        self.inputs.iter().filter_map(move |(into, data)| match data {
            Data::Field(shape) => Some((self.placed.get(into.checked_sub(own)?)?.as_ref()?, shape)),
            _ => None,
        })
    }

    /// Where the objects stand that it reads the places of, in the order its code names the settings. None where there is no such object.
    pub fn places(&self) -> impl Iterator<Item = Option<[f64; 3]>> {
        self.placed.iter().map(|place| place.map(|place| place.at))
    }

    /// What its settings were before, for a type that says it reads it.
    pub fn past(&self) -> &Past {
        self.past
    }

    /// The graph before it, for a type that has it worked out itself.
    pub fn upstream(&self) -> &Upstream<'_> {
        self.upstream.as_ref().expect("its code says it works that out itself")
    }

    /// All that comes into an input.
    pub fn all(&self, input: &str) -> impl Iterator<Item = &Data> {
        let i = self.kind.inputs.iter().position(|s| *s.id == *input);
        let i = i.expect("an input of this type");
        let here = self.inputs.iter().filter(move |(to, _)| *to == i);
        here.map(|(_, data)| data).filter(|data| !matches!(data, Data::Nothing))
    }

    /// Whether something is wired into it, and nothing comes: the object that it was is gone.
    pub fn is_gone(&self, input: &str) -> bool {
        let i = self.kind.inputs.iter().position(|s| *s.id == *input);
        self.all(input).next().is_none() && self.inputs.iter().any(|(to, _)| Some(*to) == i)
    }

    /// A value that is wired in, as this kind. A matrix is no number: only its rotation can be used as one.
    pub fn wired(&self, input: &str, kind: ValueKind) -> Option<Formula> {
        match self.all(input).next() {
            Some(Data::Matrix(matrix)) if kind == ValueKind::Rotation => Some(taken_apart(matrix)[1].clone()),
            _ => self.any(input).map(|formula| formula.to(kind)),
        }
    }

    /// A value that is wired in, of whatever kind.
    pub fn any(&self, input: &str) -> Option<Formula> {
        self.all(input).find_map(|data| match data {
            Data::Value(formula) => Some(formula.clone()),
            Data::Matrix(_) => Some(Formula::wrong(
                "A matrix can't be used as a number or vector; take it apart first",
            )),
            _ => None,
        })
    }

    /// The number that is wired in, else the setting of the same name.
    pub fn value(&self, id: &str) -> Formula {
        let wired = self.wired(id, ValueKind::Number);
        wired.unwrap_or_else(|| Formula::number(self.number(id)))
    }

    pub fn whole(&self, id: &str) -> Formula {
        let wired = self.wired(id, ValueKind::Whole);
        wired.unwrap_or_else(|| Formula::fixed(&[self.number(id)], ValueKind::Whole))
    }

    pub fn yes(&self, id: &str) -> Formula {
        let wired = self.wired(id, ValueKind::Yes);
        wired.unwrap_or_else(|| Formula::yes(self.on(id)))
    }

    /// The vector that is wired in, else the setting of the same name.
    pub fn vector(&self, id: &str) -> Formula {
        let wired = self.wired(id, ValueKind::Vector);
        wired.unwrap_or_else(|| Formula::vector(self.numbers(id)))
    }

    pub fn color(&self, id: &str) -> Formula {
        let wired = self.wired(id, ValueKind::Color);
        wired.unwrap_or_else(|| Formula::fixed(&self.numbers::<3>(id), ValueKind::Color))
    }

    /// The vector that is wired in, else where each row is.
    pub fn place(&self, id: &str) -> Formula {
        self.wired(id, ValueKind::Vector).unwrap_or_else(Formula::place)
    }

    /// Where a texture is read: the vector that is wired in, else the place of each row. In a material that is the place in the object's
    /// own space, so that a pattern goes along when the object moves.
    pub fn at(&self) -> Formula {
        let own = || Formula::attribute_or("obj_own", &Formula::place());
        self.wired("at", ValueKind::Vector).unwrap_or_else(own)
    }

    /// An angle in radians. Settings have degrees, wires radians, as in Blender.
    pub fn angle(&self, id: &str) -> Formula {
        let wired = self.wired(id, ValueKind::Number);
        wired.unwrap_or_else(|| Formula::number(self.number(id).to_radians()))
    }

    /// The rotation that is wired in, else the setting with its three angles.
    pub fn turn(&self, id: &str) -> Formula {
        self.wired(id, ValueKind::Rotation).unwrap_or_else(|| {
            let half = self.numbers::<3>(id).map(|x| x.to_radians() * 0.5);
            let ([x, y, z], [a, b, c]) = (half.map(libm::sin), half.map(libm::cos));
            let all = [
                a * b * c + x * y * z,
                x * b * c - a * y * z,
                a * y * c + x * b * z,
                a * b * z - x * y * c,
            ];
            Formula::fixed(&all, ValueKind::Rotation)
        })
    }

    /// The matrix that is wired in, else one that changes nothing.
    pub fn matrix(&self, input: &str) -> Result<Box<Matrix>> {
        match self.all(input).next() {
            Some(Data::Matrix(matrix)) => Ok(matrix.clone()),
            Some(_) => bail!("{input} takes a matrix"),
            None => Ok(Box::new(identity())),
        }
    }

    /// All texts that come into an input.
    pub fn texts(&self, input: &str) -> impl Iterator<Item = &Arc<str>> {
        self.all(input).filter_map(|data| match data {
            Data::Text(text) => Some(text),
            _ => None,
        })
    }

    /// The text that is wired in, else the setting of the same name.
    pub fn text(&self, id: &str) -> Arc<str> {
        let wired = self.texts(id).next().cloned();
        wired.unwrap_or_else(|| self.word(id).into())
    }

    /// All geometries that come into an input, their copies as they are.
    pub fn geometries(&self, input: &str) -> impl Iterator<Item = &Arc<Geometry>> {
        self.all(input).filter_map(|data| match data {
            Data::Geometry(geometry) => Some(geometry),
            _ => None,
        })
    }

    /// What comes in there, its copies as they are: for a node that goes by points, or knows copies.
    pub fn with_copies(&self, input: &str) -> Result<&Geometry> {
        let found = self.geometries(input).next();
        found
            .map(|geometry| &**geometry)
            .ok_or_else(|| anyhow!("Nothing is wired into {input}"))
    }

    /// What comes in there, with copies made real.
    pub fn geometry(&self, input: &str) -> Result<Cow<'_, Geometry>> {
        let found = self.with_copies(input)?;
        Ok(match found.may_have_copies() {
            true => Cow::Owned(found.real(self.bench)?),
            false => Cow::Borrowed(found),
        })
    }

    pub fn shapes(&self, input: &str) -> impl Iterator<Item = &Arc<Shape>> {
        self.all(input).filter_map(|data| match data {
            Data::Field(shape) => Some(shape),
            _ => None,
        })
    }

    pub fn shape(&self, input: &str) -> Result<Arc<Shape>> {
        let found = self.shapes(input).next().cloned();
        found.ok_or_else(|| anyhow!("Nothing is wired into {input}"))
    }
}

fn there(path: &str) -> Result<PathBuf> {
    ensure!(!path.is_empty(), "No file is chosen");
    ensure!(outside::is_full(path), "Where is {path}? Give the whole path");
    if let Some(server) = outside::waits(path) {
        bail!("{path} is on the server {server}, which is not looked at yet. File, Outside Files asks about it");
    }
    ensure!(
        Path::new(path).is_file(),
        "The file {path} is missing. File, Outside Files finds it where it is now"
    );
    Ok(path.into())
}

/// What a muted node gives: for each output, the first input that carries the same.
pub(crate) fn muted(call: &Call) -> Result<Vec<Data>> {
    let outputs = call.kind.outputs.iter().map(|out| {
        // what a folder holds goes with it
        let only = matches!(&*out.carries, "layers" | "mask");
        let same = call.kind.inputs.iter().filter(|i| i.carries == out.carries);
        for input in same.take(if only { 1 } else { usize::MAX }) {
            let all: Vec<&Data> = call.all(&input.id).collect();
            match all[..] {
                [] => continue,
                [Data::Geometry(_), _, ..] => {
                    let all: Vec<Geometry> = call.geometries(&input.id).map(|g| (**g).clone()).collect();
                    return Ok(Geometry::joined(call.bench, &all)?.into());
                }
                [first, ..] => return Ok(first.clone()),
            }
        }
        Ok(match &*out.carries {
            "geometry" => Geometry::empty().into(),
            _ => Data::Nothing,
        })
    });
    outputs.collect()
}

/// Stands for a type of node that makes a shape and is not here yet: the first shape that comes in goes on without it, marked as
/// not all there.
pub(crate) static SKIPPED: NodeCode = NodeCode {
    of: "",
    version: 0,
    reads: &[Reads::Id],
    sort: Sort::Quick,
    work: |call| {
        let first = call.kind.inputs.iter().find_map(|i| call.shapes(&i.id).next());
        let kind = match first.cloned() {
            Some(of) => ShapeKind::Placed(Spot::new([0.0; 3], [0.0; 3], 1.0), of),
            None => ShapeKind::Unknown,
        };
        let shape = Data::Field(Shape::partly(kind, call.id()));
        Ok(vec![shape; call.kind.outputs.len()])
    },
};

/// Whether [`SKIPPED`] can stand for a type.
pub(crate) fn skips(kind: &NodeKind) -> bool {
    kind.outputs.iter().all(|out| *out.carries == *"field")
}
