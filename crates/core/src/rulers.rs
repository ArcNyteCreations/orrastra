// SPDX-License-Identifier: GPL-3.0-or-later
//! Rulers: what lies between two places of the scene, or how long or round one edge is. A ruler holds on to parts of shapes by
//! their lasting names, so it goes along with them and always says what is true now. Knows no window and no jobs.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::{Bearing, HandleKind, Reached, Standing, Twin};
use orrastra_nodes::Anchor;
use orrastra_scene::{Map, Matrix, Name, Scene, V3, Value, flipped, minus, unit};

/// Where a scene keeps them, by their ids.
const RULERS: &str = "rulers";
/// Two ways are the same when the sine of what is between them is no more than this.
const LEVEL: f64 = 1e-7;
/// A place that is off a line by this part of the whole is still on it.
const NEAR: f64 = 1e-6;

/// Which place of a part a ruler holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipSpot {
    /// The one that was shown.
    Here,
    /// Halfway along an edge, or the middle of a flat side.
    Middle,
    /// Of a round edge.
    Center,
    /// Where the object's origin stands.
    Origin,
}

const SPOTS: [(TipSpot, &str); 4] = [
    (TipSpot::Here, "here"),
    (TipSpot::Middle, "middle"),
    (TipSpot::Center, "center"),
    (TipSpot::Origin, "origin"),
];

/// One end of a ruler. In a file it is a part as [`Anchor`] writes it, with `"spot": "middle"` when it is not that very place.
/// Without `kind` it is only a place: of an `object` in its own space, else of the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Tip {
    pub object: Option<Name>,
    pub part: Option<Anchor>,
    pub spot: TipSpot,
    /// Where it was when it was written: in the space of the object, or the scene's.
    pub at: V3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ruler {
    pub start: Tip,
    /// None: how long the edge at the start is, or how far a round one is from its middle.
    pub end: Option<Tip>,
    /// The angle there, between the ways to both ends.
    pub corner: Option<Tip>,
    /// From place to place, also between faces and edges.
    pub straight: bool,
}

/// What a tip is held against: an object as it is now.
pub struct Standpoint<'a> {
    /// None when it is made of points and faces, or has no shape.
    pub twin: Option<&'a Twin>,
    pub place: Matrix,
    pub origin: V3,
}

/// Where a tip is now, in the world.
#[derive(Clone, Debug)]
pub struct Stood {
    pub at: V3,
    /// Only for the very place on an edge or a face. A middle is a place like any other.
    pub bearing: Bearing,
    /// Something else lies over it, or it was cut away there.
    pub covered: bool,
    own: Option<Own>,
}

/// How much of an edge or a round wall there is.
#[derive(Clone, Debug)]
struct Own {
    kind: ReadingKind,
    value: f64,
    ends: [V3; 2],
    about: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadingKind {
    Length,
    Radius,
    Angle,
}

/// What a ruler says.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub kind: ReadingKind,
    /// In meters, or degrees.
    pub value: f64,
    /// Between which places, in the world.
    pub ends: [V3; 2],
    pub corner: Option<V3>,
    /// Where the hand put the ends, when it is measured beside them: square to a face that ends before, for example.
    pub held: [V3; 2],
    /// How much the two are turned against each other, in degrees, when that says something beside the length.
    pub turned: Option<f64>,
    /// One of the ends is covered.
    pub covered: bool,
    /// The edge bends in a way that is only followed closely.
    pub about: bool,
}

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn cross(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}

fn long(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn along(p: V3, way: V3, far: f64) -> V3 {
    std::array::from_fn(|i| p[i] + way[i] * far)
}

/// In degrees, as exact for small angles as for big ones.
fn between(a: V3, b: V3) -> f64 {
    long(cross(a, b)).atan2(dot(a, b)).to_degrees()
}

impl Tip {
    /// A place of the scene, on nothing.
    pub fn free(at: V3) -> Tip {
        Tip {
            object: None,
            part: None,
            spot: TipSpot::Here,
            at,
        }
    }

    /// A place on an object that has no named parts, in its own space.
    pub fn on(object: &Name, at: V3) -> Tip {
        Tip {
            object: Some(object.clone()),
            ..Tip::free(at)
        }
    }

    /// Of a part that was found on a shape.
    pub fn of(object: &Name, part: &Reached, spot: TipSpot, at: V3) -> Tip {
        let anchor = Anchor {
            object: Some(object.clone()),
            handle: part.handle.clone(),
            on: part.on,
            rest: part.rest,
            at: part.at,
            axes: None,
            out: None,
        };
        Tip {
            part: Some(anchor),
            spot,
            ..Tip::on(object, at)
        }
    }

    pub fn write(&self) -> Value {
        let mut all = match self.part.as_ref().map(Anchor::write) {
            Some(Value::Map(all)) => all,
            _ => Map::default(),
        };
        if let Some(object) = &self.object {
            all.set("object", Value::Text(object.clone()));
        }
        if self.spot != TipSpot::Here {
            let name = SPOTS.iter().find(|(spot, _)| *spot == self.spot);
            all.set("spot", name.expect("all of them are there").1.into());
        }
        if self.part.is_none() {
            all.set("at", self.at.into());
        }
        Value::Map(all)
    }

    /// Says what is wrong with it: a script may have written it. Three numbers are a place of the scene.
    pub fn read(value: &Value) -> Result<Tip> {
        if let Some(at) = value.numbers::<3>() {
            ensure!(at.iter().all(|x| x.is_finite()), "A place is three numbers");
            return Ok(Tip::free(at));
        }
        let all = value.map().context(
            "An end of a ruler is a part as app.get_parts() gives it, three numbers, or a map with object and at",
        )?;
        // which way its solid and its face stood then is nothing to a ruler: it asks the shape
        let part = all
            .get("kind")
            .map(|_| Anchor::read(value))
            .transpose()?
            .map(|part| Anchor {
                axes: None,
                out: None,
                ..part
            });
        let word = all.text("spot").map_or("here", |s| s);
        let spot = SPOTS.iter().find(|(_, name)| *name == word);
        let spot = spot.context("The spot of an end is here, middle, center or origin")?.0;
        let at = match (&part, all.get("at")) {
            (Some(part), _) => part.at,
            (None, None) if spot == TipSpot::Origin => [0.0; 3],
            (None, at) => {
                let at = at.and_then(Value::numbers::<3>);
                let at = at.filter(|at| at.iter().all(|x| x.is_finite()));
                at.context("The at of an end is three numbers")?
            }
        };
        let object = all.text("object").cloned();
        ensure!(
            object.is_some() || part.is_none() && spot == TipSpot::Here,
            "An end that is a part, a middle or an origin needs its object"
        );
        Ok(Tip { object, part, spot, at })
    }

    /// Where it is now. The error says what became of the part.
    pub fn stands(&self, on: Option<&Standpoint>) -> Result<Stood> {
        let place = |at: V3| Stood {
            at,
            bearing: Bearing::Place,
            covered: false,
            own: None,
        };
        if self.object.is_none() {
            return Ok(place(self.at));
        }
        let on = on.context("Its object is gone")?;
        if self.spot == TipSpot::Origin {
            return Ok(place(on.origin));
        }
        let Some(part) = &self.part else {
            return Ok(place(on.place.point(self.at)));
        };
        let twin = on.twin.context("Its object has no such parts any more")?;
        let part = match twin.stands(&part.handle, part.on, part.rest) {
            Standing::Here(part) => *part,
            Standing::Covered(at) if self.spot == TipSpot::Here => {
                return Ok(Stood {
                    covered: true,
                    ..place(on.place.point(at))
                });
            }
            Standing::Covered(_) => bail!("What it was put on is covered"),
            Standing::Several(_) => bail!("What it was put on is there more than once"),
            Standing::Gone(_) => bail!("What it was put on is gone"),
        };
        let at = match self.spot {
            TipSpot::Middle if part.handle.kind == HandleKind::Face => twin.middle(&part),
            TipSpot::Middle => twin.course(&part).middle,
            TipSpot::Center => twin.course(&part).center,
            _ => return Ok(on.stood(twin, &part)),
        };
        Ok(place(
            on.place.point(at.context("What it was put on has no middle any more")?),
        ))
    }
}

/// The middle of the circle through three places of a line, far apart. Whether the others are on it is another question.
fn center_of(line: &[V3]) -> Option<V3> {
    let many = line.len().checked_sub(1).filter(|many| *many > 2)?;
    let [a, b, c] = [0, many / 3, 2 * many / 3].map(|i| line[i]);
    let (u, v) = (minus(b, a), minus(c, a));
    let out = cross(u, v);
    let much = 2.0 * dot(out, out);
    let (p, q) = (cross(out, u), cross(v, out));
    let at = std::array::from_fn(|i| a[i] + (dot(v, v) * p[i] + dot(u, u) * q[i]) / much);
    at.iter().all(|x: &f64| x.is_finite()).then_some(at)
}

impl Standpoint<'_> {
    /// A part of its shape as it is in the world: sized and slanted things have other ways out and other middles there.
    fn stood(&self, twin: &Twin, part: &Reached) -> Stood {
        let to = |p: V3| self.place.point(p);
        if let Some([at, _]) = twin.drawn(part) {
            // on a round: neither the flat side nor the wall it began as is there
            return Stood {
                at: to(at),
                bearing: Bearing::Place,
                covered: false,
                own: None,
            };
        }
        let at = to(part.at);
        let line = |way: V3| unit(self.place.way(way));
        let out = |n: V3| {
            let back = self.place.back()?;
            unit(orrastra_scene::way(&flipped(&back.turn), n))
        };
        let radius = |center: V3, rim: V3| Own {
            kind: ReadingKind::Radius,
            value: long(minus(rim, center)),
            ends: [center, rim],
            about: false,
        };
        let bearing = twin.bearing(part);
        let (bearing, own) = match bearing {
            Bearing::Place => (Bearing::Place, None),
            Bearing::Plane(n) => (out(n).map_or(Bearing::Place, Bearing::Plane), None),
            Bearing::Line(way) => (line(way).map_or(Bearing::Place, Bearing::Line), None),
            Bearing::Round(p, way, quarter) => {
                // sized unevenly it is an oval, in the shape or in the world
                let (center, axis) = (to(p), line(way));
                let arms = [at, to(quarter)].map(|q| minus(q, center));
                let r = arms.map(long);
                let level = |v: V3, w: V3| dot(v, w).abs() <= NEAR * long(v) * long(w);
                let is_square = level(arms[0], arms[1]) && axis.is_some_and(|a| arms.iter().all(|v| level(*v, a)));
                let is_round = (r[0] - r[1]).abs() <= NEAR * r[0] && is_square;
                match axis.filter(|_| is_round) {
                    Some(axis) => (Bearing::Round(center, axis, to(quarter)), Some(radius(center, at))),
                    None => (Bearing::Place, None),
                }
            }
        };
        let own = own.or_else(|| {
            if part.handle.kind != HandleKind::Edge {
                return None;
            }
            let course = twin.course(part);
            let line: Vec<V3> = course.line.iter().map(|p| to(*p)).collect();
            let [first, last] = [*line.first()?, *line.last()?];
            if let Some(center) = center_of(&line) {
                let one = radius(center, at);
                let is_round = |p: &V3| (long(minus(*p, center)) - one.value).abs() <= NEAR * one.value;
                if line.iter().all(is_round) {
                    return Some(one);
                }
            }
            let length = line.windows(2).map(|w| long(minus(w[1], w[0]))).sum();
            (length > 0.0).then_some(Own {
                kind: ReadingKind::Length,
                value: length,
                ends: [first, last],
                about: !course.is_straight(),
            })
        });
        Stood {
            at,
            bearing,
            covered: false,
            own,
        }
    }
}

impl Ruler {
    /// How thick the material is under a place on a face, straight through to the other side.
    pub fn through(start: &Tip, on: &Standpoint) -> Result<Ruler> {
        let why = "Only a shape has a thickness: point at one of its faces";
        let (object, twin) = start.object.as_ref().zip(on.twin).context(why)?;
        let is_face = start.part.as_ref().is_some_and(|p| p.handle.kind == HandleKind::Face);
        ensure!(is_face, why);
        let start = Tip {
            spot: TipSpot::Here,
            at: start.part.as_ref().expect("it is a face").at,
            ..start.clone()
        };
        let part = start.part.as_ref().expect("it is a face");
        let Standing::Here(face) = twin.stands(&part.handle, part.on, part.rest) else {
            bail!("What it was put on is covered");
        };
        // straight in as the world has it: a slanted object has another way there
        let back = on.place.back().context("Its object has no size")?;
        let [from, out] = twin.drawn(&face).unwrap_or([face.at, face.out[0]]);
        let end = twin.through(
            from,
            back.way(orrastra_scene::way(&flipped(&back.turn), out)).map(|x| -x),
        );
        let end = end.context("There is no other side here")?;
        let level = long(cross(out, end.out[0])) <= NEAR;
        Ok(Ruler {
            end: Some(Tip::of(object, &end, TipSpot::Here, end.at)),
            corner: None,
            straight: !level,
            start,
        })
    }

    /// Every end it has, by its name in a file.
    pub fn tips(&self) -> impl Iterator<Item = (&'static str, &Tip)> {
        let more = [("end", self.end.as_ref()), ("corner", self.corner.as_ref())];
        let more = more.into_iter().filter_map(|(name, tip)| Some((name, tip?)));
        std::iter::once(("start", &self.start)).chain(more)
    }

    /// Into what the scene had, so that what a newer version wrote there stays: beside the ends, and in each that is the same.
    pub fn write(&self, mut all: Map) -> Value {
        for name in ["start", "end", "corner"] {
            let now = self.tips().find(|(n, _)| *n == name).map(|(_, tip)| tip);
            let was = all.get(name).and_then(|was| Tip::read(was).ok());
            match now {
                Some(now) if was.as_ref() == Some(now) => {}
                Some(now) => all.set(name, now.write()),
                None => _ = all.take(name),
            }
        }
        if !self.straight {
            all.take("straight");
        } else if all.get("straight") != Some(&Value::Bool(true)) {
            all.set("straight", true.into());
        }
        Value::Map(all)
    }

    pub fn read(all: &Map) -> Result<Ruler> {
        let tip = |name: &str| {
            let tip = all.get(name).filter(|v| **v != Value::Null);
            tip.map(Tip::read).transpose()
        };
        let ruler = Ruler {
            start: tip("start")?.context("A ruler needs a start")?,
            end: tip("end")?,
            corner: tip("corner")?,
            straight: all.get("straight") == Some(&Value::Bool(true)),
        };
        ensure!(
            ruler.end.is_some() || ruler.corner.is_none(),
            "A ruler with a corner needs an end"
        );
        Ok(ruler)
    }

    /// As a person means it who points at two places: how far it is from one to the other. Between faces or edges that lie side by
    /// side that is square to them; where that would be nothing, or an angle, it is straight from place to place.
    pub fn between_places(mut self, stands: impl FnMut(&Tip) -> Result<Stood>) -> Result<Ruler> {
        if self.end.is_none() || self.corner.is_some() || self.straight {
            return Ok(self);
        }
        let says = self.says(stands)?;
        let far = long(minus(says.held[1], says.held[0]));
        self.straight = says.kind == ReadingKind::Angle || says.value <= LEVEL * far;
        Ok(self)
    }

    /// What it says, with each end held against its object.
    pub fn says(&self, mut stands: impl FnMut(&Tip) -> Result<Stood>) -> Result<Reading> {
        let start = stands(&self.start)?;
        let end = self.end.as_ref().map(&mut stands).transpose()?;
        let corner = self.corner.as_ref().map(&mut stands).transpose()?;
        // two places on one and the same face have nothing between them but the way there
        let name = |tip: &Tip| tip.part.as_ref().map(|part| (part.object.clone(), part.handle.clone()));
        let is_one = self
            .end
            .as_ref()
            .is_some_and(|end| name(end).is_some() && name(end) == name(&self.start));
        read(start, end, corner, self.straight || is_one)
    }
}

fn read(a: Stood, b: Option<Stood>, corner: Option<Stood>, straight: bool) -> Result<Reading> {
    let Some(b) = b else {
        let covered = a.covered;
        ensure!(!covered || a.own.is_some(), "What it was put on is covered");
        let own = a.own.context("Only an edge or something round has a size of its own")?;
        return Ok(Reading {
            kind: own.kind,
            value: own.value,
            ends: own.ends,
            corner: None,
            held: own.ends,
            turned: None,
            covered,
            about: own.about,
        });
    };
    let covered = a.covered || b.covered || corner.as_ref().is_some_and(|c| c.covered);
    let held = [a.at, b.at];
    let length = |ends: [V3; 2], turned: Option<f64>| Reading {
        kind: ReadingKind::Length,
        value: long(minus(ends[1], ends[0])),
        ends,
        corner: None,
        held,
        turned,
        covered,
        about: false,
    };
    let angle = |value: f64, corner: Option<V3>| Reading {
        kind: ReadingKind::Angle,
        value,
        corner,
        ..length(held, None)
    };
    if let Some(c) = corner {
        let ways = [minus(a.at, c.at), minus(b.at, c.at)];
        ensure!(
            ways.iter().all(|w| long(*w) > 0.0),
            "The corner lies on one of the ends"
        );
        return Ok(angle(between(ways[0], ways[1]), Some(c.at)));
    }
    if straight {
        return Ok(length(held, None));
    }
    let onto_line = |p: V3, on: V3, way: V3| along(on, way, dot(minus(p, on), way));
    let onto_plane = |p: V3, on: V3, out: V3| along(p, out, dot(minus(on, p), out));
    use Bearing::{Line, Place, Plane, Round};
    // the middle of a round wall is a line, and a ruler goes to that
    let flat = |s: &Stood| match s.bearing {
        Round(center, axis, _) => (center, Line(axis)),
        bearing => (s.at, bearing),
    };
    let ((p, one), (q, other)) = (flat(&a), flat(&b));
    let found = match (one, other) {
        (Place, Place) => length([p, q], None),
        (Place, Line(way)) => length([p, onto_line(p, q, way)], None),
        (Line(way), Place) => length([onto_line(q, p, way), q], None),
        (Place, Plane(out)) => length([p, onto_plane(p, q, out)], None),
        (Plane(out), Place) => length([onto_plane(q, p, out), q], None),
        (Plane(n), Plane(m)) if long(cross(n, m)) <= LEVEL => length([p, onto_plane(p, q, m)], None),
        // the angle of the material between them, or of the gap when they look at each other
        (Plane(n), Plane(m)) => angle(180.0 - between(n, m), None),
        (Line(way), Plane(out)) | (Plane(out), Line(way)) => {
            let lean = dot(way, out).abs();
            if lean > LEVEL {
                return Ok(angle(lean.atan2(long(cross(way, out))).to_degrees(), None));
            }
            match one {
                Line(_) => length([p, onto_plane(p, q, out)], None),
                _ => length([onto_plane(q, p, out), q], None),
            }
        }
        (Line(v), Line(w)) => {
            let out = cross(v, w);
            let much = dot(out, out);
            if much.sqrt() <= LEVEL {
                return Ok(length([p, onto_line(p, q, w)], None));
            }
            // where the two come closest
            let to = minus(q, p);
            let far = |other: V3| dot(cross(to, other), out) / much;
            let (c, d) = (along(p, v, far(w)), along(q, w, far(v)));
            let size = long(to).max(long(minus(c, p))).max(long(minus(d, q)));
            let turn = between(v, w);
            if long(minus(c, d)) > NEAR * size {
                return Ok(length([c, d], Some(turn.min(180.0 - turn))));
            }
            // they meet: the angle on the side where the hand is
            let ways = [(p, c, v), (q, d, w)].map(|(at, corner, way)| {
                let off = minus(at, corner);
                if long(off) > NEAR * size { off } else { way }
            });
            angle(between(ways[0], ways[1]), Some(c))
        }
        (Round(..), _) | (_, Round(..)) => length(held, None), // they were taken as lines
    };
    // a place that lies on the face or the edge it is measured to: only the way there says something
    let is_nothing = found.kind == ReadingKind::Length && found.value <= LEVEL * long(minus(held[1], held[0]));
    let faces = matches!((one, other), (Plane(_), Plane(_)));
    Ok(if is_nothing && !faces {
        length(held, None)
    } else {
        found
    })
}

impl Reading {
    /// How far it goes along X, Y and Z.
    pub fn parts(&self) -> V3 {
        minus(self.ends[1], self.ends[0]).map(f64::abs)
    }

    /// As a script gets it.
    pub fn value(&self) -> Map {
        let kind = match self.kind {
            ReadingKind::Length => "length",
            ReadingKind::Radius => "radius",
            ReadingKind::Angle => "angle",
        };
        let mut all = Map::default();
        all.set("kind", kind.into());
        all.set("value", self.value.into());
        all.set("from", self.ends[0].into());
        all.set("to", self.ends[1].into());
        if self.kind == ReadingKind::Length {
            all.set("parts", self.parts().into());
        }
        if let Some(turned) = self.turned {
            all.set("angle", turned.into());
        }
        for (name, is) in [("covered", self.covered), ("about", self.about)] {
            if is {
                all.set(name, true.into());
            }
        }
        all
    }
}

/// The rulers as the scene has them, by their ids. As long as this is the same map, none was changed.
pub(crate) fn as_written(scene: &Scene) -> Map {
    match scene.top(RULERS) {
        Some(Value::Map(all)) => all.clone(),
        _ => Map::default(),
    }
}

/// The same, to change them and write them back. Not when there is something else, which that would write over.
pub(crate) fn to_change(scene: &Scene) -> Result<Map> {
    let is_map = scene.top(RULERS).is_none_or(|all| all.map().is_some());
    ensure!(
        is_map,
        "A newer version of Orrastra wrote the rulers of this scene, so they can't be changed here"
    );
    Ok(as_written(scene))
}

pub(crate) fn put_rulers(scene: &mut Scene, all: Map) {
    if all.is_empty() {
        scene.take_top(RULERS);
    } else {
        scene.set_top(RULERS, Value::Map(all));
    }
}

/// All rulers of a scene. One that this version can't read only stays in the file.
pub fn rulers(scene: &Scene) -> Vec<(Name, Ruler)> {
    let Some(Value::Map(all)) = scene.top(RULERS) else {
        return vec![];
    };
    let read = |(id, one): (&Name, &Value)| Some((id.clone(), Ruler::read(one.map()?).ok()?));
    all.iter().filter_map(read).collect()
}

/// Has each end written as `new` gives it, where it gives something. What it leaves alone stays as it is in the file.
fn change_tips(edit: &mut crate::Edit, new: impl Fn(&Tip, &Value) -> Option<Value>) {
    let mut all = as_written(&edit.state.scene);
    let mut any = false;
    for (id, ruler) in rulers(&edit.state.scene) {
        let mut one = all.map(&id).cloned().unwrap_or_default();
        let mut is_new = false;
        for (name, tip) in ruler.tips() {
            if let Some(tip) = one.get(name).and_then(|was| new(tip, was)) {
                one.set(name, tip);
                is_new = true;
            }
        }
        if is_new {
            all.set(&id, Value::Map(one));
            any = true;
        }
    }
    if any {
        put_rulers(edit.scene(), all);
    }
}

/// Has them go by other ids of nodes, and with them the objects that go along with a part, as in the next three.
pub(crate) fn rename(edit: &mut crate::Edit, new: impl Fn(&str) -> Option<Name> + Copy) {
    crate::follow::rename(edit, new);
    change_tips(edit, |tip, was| {
        tip.part.as_ref()?;
        Anchor::rename_written(was, new)
    });
}

/// The shape of an object becomes a part of another one, where `place` leads from the one to the other: rulers on it go along.
pub(crate) fn go_over(edit: &mut crate::Edit, from: &Name, to: &Name, place: &Matrix) {
    crate::follow::go_over(edit, from, to, place);
    change_tips(edit, |tip, was| {
        let is_on = tip.object.as_ref() == Some(from) && tip.spot != TipSpot::Origin;
        let mut now = was.map().filter(|_| is_on)?.clone();
        now.set("object", Value::Text(to.clone()));
        now.set("at", place.point(tip.at).into());
        Some(Value::Map(now))
    });
}

/// This one object got a shape of its own, whose nodes have other ids now. Rulers on others that had the same shape stay on that.
pub(crate) fn own_copy(edit: &mut crate::Edit, object: &Name, copies: &HashMap<Name, Name>) {
    crate::follow::own_copy(edit, object, copies);
    change_tips(edit, |tip, was| {
        tip.part.as_ref().filter(|_| tip.object.as_ref() == Some(object))?;
        Anchor::rename_written(was, |id| crate::follow::copy_of(copies, id))
    });
}

/// A plain solid took a scale into its own numbers, along its own axes: the places on it go along.
pub(crate) fn resized(edit: &mut crate::Edit, node: &Name, by: V3) {
    crate::follow::resized(edit, node, by);
    change_tips(edit, |tip, was| {
        let part = tip.part.as_ref()?;
        part.handle.of.get(part.on).filter(|face| *face.by == **node)?;
        let mut now = was.map()?.clone();
        now.set(
            "rest",
            std::array::from_fn::<f64, 3, _>(|i| part.rest[i] * by[i]).into(),
        );
        Some(Value::Map(now))
    });
}

/// Takes the rulers along that were on objects that are gone now. Undo brings back both.
pub(crate) fn leave(edit: &mut crate::Edit) {
    let gone: HashSet<Name> = std::mem::take(&mut edit.gone).into_iter().collect();
    let is_gone = |id: &Name| gone.contains(id) && edit.state.scene.objects().get(id).is_none();
    let mut all = as_written(&edit.state.scene);
    let many = all.len();
    if !gone.is_empty() && many > 0 {
        for (id, ruler) in rulers(&edit.state.scene) {
            if ruler.tips().any(|(_, tip)| tip.object.as_ref().is_some_and(is_gone)) {
                all.take(&id);
            }
        }
    }
    if all.len() < many {
        put_rulers(&mut edit.state.scene, all);
    }
}
