// SPDX-License-Identifier: GPL-3.0-or-later
use std::borrow::Cow;
use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use orrastra_field::{Shape, ShapeKind};
use orrastra_geometry::{Bench, Formula, Geometry, ValueKind};
use orrastra_scene::{NodeKind, Scene, Value};

use crate::Data;
use crate::Upstream;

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
    /// Only when this setting isn't 0: how fast something moves.
    TimeUnless0(&'static str),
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
}

/// The moment a scene is worked out for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Time {
    pub frame: f64,
    pub fps: f64,
}

impl Time {
    /// The frame the scene opens at.
    pub fn first(scene: &Scene) -> Time {
        let general = |name: &str| match scene.top("settings") {
            Some(Value::Map(all)) => all.get(name)?.number(),
            _ => None,
        };
        Time {
            frame: general("frame_start").unwrap_or(0.0),
            fps: general("fps").unwrap_or(24.0),
        }
    }

    pub fn seconds(self) -> f64 {
        self.frame / self.fps.max(1e-6) // a file can say 0
    }
}

/// All that a node's function gets.
pub struct Call<'a> {
    pub bench: &'a Bench,
    pub(crate) kind: &'static NodeKind,
    pub(crate) settings: &'a [Value],
    /// The input, and what comes in there. Several with the same for one that takes several wires.
    pub(crate) inputs: &'a [(usize, Data)],
    pub(crate) time: Option<Time>,
    pub(crate) upstream: Option<Upstream<'a>>,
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

    /// The seconds, or 0 for a type that doesn't read them now.
    pub fn seconds(&self) -> f64 {
        self.time.map_or(0.0, Time::seconds)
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

    /// A value that is wired in, as this kind.
    pub fn wired(&self, input: &str, kind: ValueKind) -> Option<Formula> {
        self.any(input).map(|formula| formula.to(kind))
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

    /// The vector that is wired in, else the setting of the same name.
    pub fn vector(&self, id: &str) -> Formula {
        let wired = self.wired(id, ValueKind::Vector);
        wired.unwrap_or_else(|| Formula::vector(self.numbers(id)))
    }

    /// The rotation that is wired in, else the angles of the setting, which are in degrees.
    pub fn turn(&self, id: &str) -> Formula {
        self.wired(id, ValueKind::Rotation).unwrap_or_else(|| {
            let angles = self.numbers::<3>(id).map(f64::to_radians);
            Formula::vector(angles).to(ValueKind::Rotation)
        })
    }

    /// The matrix that is wired in, else one that changes nothing.
    pub fn matrix(&self, input: &str) -> Result<Box<[[Formula; 4]; 4]>> {
        match self.all(input).next() {
            Some(Data::Matrix(matrix)) => Ok(matrix.clone()),
            Some(_) => bail!("The input {input} takes a matrix"),
            None => Ok(Box::new(std::array::from_fn(|row| {
                std::array::from_fn(|k| Formula::number(f64::from(u8::from(row == k))))
            }))),
        }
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

/// What a muted node gives: for each output, the first input that carries the same.
pub(crate) fn muted(call: &Call) -> Result<Vec<Data>> {
    let outputs = call.kind.outputs.iter().map(|out| {
        let same = call.kind.inputs.iter().filter(|i| i.carries == out.carries);
        for input in same {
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
    reads: &[],
    sort: Sort::Quick,
    work: |call| {
        let first = call.kind.inputs.iter().find_map(|i| call.shapes(&i.id).next());
        let kind = match first.cloned() {
            Some(of) => ShapeKind::Placed {
                at: [0.0; 3],
                degrees: [0.0; 3],
                size: 1.0,
                of,
            },
            None => ShapeKind::Unknown,
        };
        let shape = Data::Field(Shape::new(kind, true));
        Ok(vec![shape; call.kind.outputs.len()])
    },
};

/// Whether [`SKIPPED`] can stand for a type.
pub(crate) fn skips(kind: &NodeKind) -> bool {
    kind.outputs.iter().all(|out| *out.carries == *"field")
}
