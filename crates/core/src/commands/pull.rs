// SPDX-License-Identifier: GPL-3.0-or-later
//! Pushing and pulling faces, edges and points. What a part belongs to decides what changes: a number of the step that made it, or a
//! point of its outline. So all of it stays changeable, and what hangs on the other sides stays where it is.

use std::collections::HashSet;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_field::HandleKind;
use orrastra_nodes::Anchor;
use orrastra_scene::{
    Kind, Name, Node, NodeKind, Setting, V3, Value, after, back, flipped, minus, neat, turned, unit, way,
};

use super::settings::free;
use super::{Args, Command, Run, expressions::is_said, places, plain, three};
use crate::Edit;

/// A cut that is pushed shut keeps this much depth, in meters: so its floor is still there to be pulled again.
const SHALLOW: f64 = 1e-5;

pub(super) fn list() -> Vec<Command> {
    let by = three("by", "Move", "m", 10.0);
    let distance = Setting {
        id: "distance".into(),
        name: "Distance".into(),
        help: "How far each face goes, out of the shape. Below 0 it goes in".into(),
        kind: match &by.kind {
            Kind::Numbers(range) => Kind::Number(*range),
            other => other.clone(),
        },
        default: 0.0.into(),
        ..by.clone()
    };
    vec![Command {
        words: "extrude push pull face edge corner vertex offset grow shrink fatten size resize depth press",
        inputs: vec![
            Setting {
                id: "parts".into(),
                name: "Parts".into(),
                help: "Points, edges and faces, as app.get_parts() gives them. Left out: those that are picked".into(),
                unit: "".into(),
                kind: Kind::Parts,
                default: Value::Null,
            },
            distance,
            Setting {
                help: "How far they go. Of a face only what is out of it counts, of an edge only what is across it"
                    .into(),
                ..by
            },
            places::orientation(&["GLOBAL", "AXES"]),
            places::axes(),
        ],
        ..plain(
            "pull",
            "Push/Pull",
            ("Object", 4),
            "Push or pull the picked points, edges and faces. The solid they belong to follows, and its other sides stay",
            Run::Change(pull),
        )
    }]
}

fn pull(edit: &mut Edit, args: &Args) -> Result<()> {
    let parts: Vec<Anchor> = match args.0.get("parts").and_then(Value::list) {
        Some(all) => all.iter().map(Anchor::read).collect::<Result<_>>()?,
        None => edit.state.parts.to_vec(),
    };
    ensure!(!parts.is_empty(), "No points, edges or faces are picked");
    let distance = args.0.get("distance").and_then(Value::number).unwrap_or_default();
    let axes = places::axes_of(args).expect("these two are the same for all");
    let by = way(&axes, args.three("by"));
    let mut done = HashSet::new();
    for part in &parts {
        let object = part.object.clone().or_else(|| edit.state.active.clone());
        let object = object.ok_or_else(|| anyhow!("Say which object the part is on"))?;
        let Pulled { step, sides, goes } = Pulled::of(edit, part, &object, distance, by)?;
        // two corners of one side move it once
        let mut fresh = |s: &&str| done.insert((step.clone(), part.handle.of[part.on].solid, (*s).to_owned()));
        let sides: Vec<&str> = sides.iter().copied().filter(|s| fresh(s)).collect();
        if sides.is_empty() {
            continue;
        }
        let mut node = edit.node(&step)?;
        let mut solid = Solid::new(edit, &mut node, part)?;
        solid.pull(&sides, goes)?;
        let stopped = solid.stopped.then_some(solid.title);
        edit.put_node(&step, node);
        if let Some(title) = stopped {
            edit.say(format!("{title} is as small as it can be, so it stopped there"));
        }
    }
    Ok(())
}

/// What one part asks of the solid that made it.
struct Pulled<'a> {
    step: Name,
    /// The sides of this solid that meet there.
    sides: Vec<&'a str>,
    /// How far, along the solid's own axes.
    goes: V3,
}

impl<'a> Pulled<'a> {
    fn of(edit: &Edit, part: &'a Anchor, object: &Name, distance: f64, by: V3) -> Result<Pulled<'a>> {
        let on = &part.handle.of[part.on];
        let step = on.by.clone();
        if let Some((asset, _)) = step.split_once('/') {
            bail!(
                "This is inside of {}. Open that to change it",
                edit.state.scene.title(asset)
            );
        }
        ensure!(
            edit.state.scene.nodes().get(&step).is_some(),
            "The step that made this {} is gone",
            part.kind()
        );
        let own = |f: &&orrastra_field::Face| f.by == on.by && f.solid == on.solid && f.copies == on.copies;
        let sides: Vec<&str> = part.handle.of.iter().filter(own).map(|f| f.side.as_str()).collect();
        let mut node = edit.node(&step)?;
        let axes = part.axes.map_or_else(
            || turned(node.setting("rotation").and_then(Value::numbers).unwrap_or_default()),
            |axes| flipped(&axes),
        );
        // from the solid's own axes to the scene, and back
        let there = after(&edit.world(object).turn, &axes);
        let label = edit.label(object);
        let to_own = back(&there).ok_or_else(|| anyhow!("{label} is scaled flat, so nothing on it can be pulled"))?;
        let mut goes = way(&to_own, by);
        if part.handle.kind == HandleKind::Face && distance != 0.0 {
            let solid = Solid::new(edit, &mut node, part)?;
            let faces = solid.faces(sides[0])?;
            // how far apart two sides are in the scene that are one meter apart in the solid: it may be scaled or slanted
            let apart = way(&flipped(&to_own), faces);
            let apart = dot(apart, apart).sqrt();
            // what is cut out faces the other way
            let in_shape = way(&axes, faces);
            let is_out = part.out.map_or(!solid.is_taken_out(), |out| dot(in_shape, out) > 0.0);
            let far = distance * apart * if is_out { 1.0 } else { -1.0 };
            goes = std::array::from_fn(|i| goes[i] + far * faces[i]);
        }
        Ok(Pulled { step, sides, goes })
    }
}

fn dot<const N: usize>(a: [f64; N], b: [f64; N]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// A step that makes one solid, and the part of it that is held.
struct Solid<'a> {
    node: &'a mut Node,
    kind: &'static NodeKind,
    title: String,
    handle: HandleKind,
    /// Where it is held, in its own axes.
    rest: V3,
    /// It would have got smaller than it can be.
    stopped: bool,
}

/// The two ends of the outline of an axis: which axis and which way.
fn along(side: &str) -> Option<(usize, f64)> {
    let (sign, axis) = match side.as_bytes() {
        [b'+', axis] => (1.0, axis),
        [b'-', axis] => (-1.0, axis),
        _ => return None,
    };
    Some((b"xyz".iter().position(|a| a == axis)?, sign))
}

/// The end of the name of a side that is the inside of a wall.
const INSIDE: &str = ", inside";

impl<'a> Solid<'a> {
    fn new(edit: &Edit, node: &'a mut Node, part: &Anchor) -> Result<Solid<'a>> {
        let title = edit.state.scene.title(&part.handle.of[part.on].by);
        let kind = orrastra_scene::kind(&node.kind);
        let kind = kind.ok_or_else(|| anyhow!("{title} is of a type Orrastra doesn't have"))?;
        Ok(Solid {
            node,
            kind,
            title,
            handle: part.handle.kind,
            rest: part.rest,
            stopped: false,
        })
    }

    fn value(&self, name: &str) -> Value {
        let default = || self.kind.setting(name).map(|s| s.default.clone());
        self.node.setting(name).cloned().or_else(default).unwrap_or(Value::Null)
    }

    fn number(&self, name: &str) -> f64 {
        self.value(name).number().unwrap_or_default()
    }

    fn word(&self, name: &str) -> String {
        self.value(name).text().unwrap_or_default().into()
    }

    /// Not when it is locked or an expression says it.
    fn set(&mut self, name: &str, value: Value) -> Result<()> {
        if self.value(name) == value {
            return Ok(());
        }
        let setting = self.kind.setting(name).expect("a solid has it");
        let said = is_said(self.node.all(), setting, name, None);
        free(&self.title, &setting.name, self.node.locked(name), said)?;
        self.node.set(name, value);
        Ok(())
    }

    /// One number, no smaller than it can be. Says how far it went.
    fn grow(&mut self, name: &str, by: f64) -> Result<f64> {
        let was = self.number(name);
        let new = self.within(name, was + by);
        self.stopped |= new > neat(was + by);
        self.set(name, new.into())?;
        Ok(new - was)
    }

    fn within(&self, name: &str, x: f64) -> f64 {
        let range = match self.kind.setting(name).map(|s| &s.kind) {
            Some(Kind::Number(r) | Kind::Numbers(r)) => (r.min, r.max),
            _ => (f64::MIN, f64::MAX),
        };
        neat(x.max(range.0).min(range.1))
    }

    fn list(&self, name: &str) -> Vec<f64> {
        let value = self.value(name);
        value
            .list()
            .unwrap_or_default()
            .iter()
            .filter_map(Value::number)
            .collect()
    }

    /// One of several numbers.
    fn grow_one(&mut self, name: &str, i: usize, by: f64) -> Result<f64> {
        let mut all = self.list(name);
        let was = all[i];
        all[i] = self.within(name, was + by);
        self.stopped |= all[i] > neat(was + by);
        let went = all[i] - was;
        self.set(name, Value::List(all.into_iter().map(Value::from).collect()))?;
        Ok(went)
    }

    /// The middle goes half of the way with a side, so that the other side stays.
    fn shift(&mut self, axis: usize, by: f64) -> Result<()> {
        self.grow_one("off", axis, 0.5 * by).map(|_| ())
    }

    /// Whether it takes something out of a shape.
    fn is_taken_out(&self) -> bool {
        *self.node.kind == *"cut" && self.word("mode") == "cut"
    }

    /// Which outline it is pulled from, if any: "box", "circle", "ngon" or "drawn".
    fn outline(&self) -> Option<&'static str> {
        if !["cut", "field_outline"].contains(&&*self.node.kind) {
            return None;
        }
        Some(match &*self.word("shape") {
            "circle" => "circle",
            "ngon" => "ngon",
            "drawn" | "lasso" => "drawn",
            _ => "box",
        })
    }

    /// Straight out from the middle of the outline to where it is held.
    fn away(&self) -> V3 {
        let off = self.list("off");
        let at = |i: usize| self.rest[i] - off.get(i).copied().unwrap_or_default();
        unit([at(0), at(1), 0.0]).unwrap_or([1.0, 0.0, 0.0])
    }

    /// Which way a side faces where it is held, along the solid's own axes.
    fn faces(&self, side: &str) -> Result<V3> {
        if let Some(outer) = side.strip_suffix(INSIDE) {
            return Ok(self.faces(outer)?.map(|x| -x));
        }
        let side = self.known(side);
        if let Some((axis, sign)) = along(&side) {
            return Ok(std::array::from_fn(|i| if i == axis { sign } else { 0.0 }));
        }
        Ok(match (&*self.node.kind, self.outline()) {
            ("field_sphere", _) => unit(self.rest).unwrap_or([0.0, 0.0, 1.0]),
            ("field_torus", _) => {
                let ring = self.away().map(|x| x * self.number("major_radius"));
                unit(minus(self.rest, ring)).unwrap_or([0.0, 0.0, 1.0])
            }
            ("field_cone", _) => {
                let slope = (self.number("bottom_radius") - self.number("top_radius")) / self.number("height");
                let [x, y, _] = self.away();
                unit([x, y, slope]).expect("it has a side")
            }
            ("field_half_space", _) => [0.0, 0.0, 1.0],
            (_, Some("ngon")) => {
                let slice = std::f64::consts::PI / self.number("sides").max(3.0);
                let i: f64 = side.trim_start_matches('s').parse().unwrap_or_default();
                let (sin, cos) = libm::sincos(slice * (2.0 * i + 1.0));
                // a cut counts them to the right, an outline to the left
                [if *self.node.kind == *"cut" { sin } else { -sin }, cos, 0.0]
            }
            (_, Some("drawn")) => {
                let points = self.points()?;
                let (_, out) = points.side(&side)?;
                [out[0], out[1], 0.0]
            }
            _ => self.away(),
        })
    }

    /// An outline that is a box calls its sides by numbers when it has round corners.
    fn known(&self, side: &str) -> String {
        const SIDES: [(&str, &str); 4] = [("s0", "-y"), ("s1", "+x"), ("s2", "+y"), ("s3", "-x")];
        let is_box = self.outline() == Some("box");
        let axis = SIDES.iter().find(|(name, _)| is_box && *name == side);
        axis.map_or(side, |(_, axis)| axis).to_owned()
    }

    /// The two sides at a corner of an outline that is a box, when it is called as a point.
    fn meeting<'s>(&self, side: &'s str) -> Vec<&'s str> {
        match (self.outline(), side) {
            (Some("box"), "p0") => vec!["-x", "-y"],
            (Some("box"), "p1") => vec!["+x", "-y"],
            (Some("box"), "p2") => vec!["+x", "+y"],
            (Some("box"), "p3") => vec!["-x", "+y"],
            _ => vec![side],
        }
    }

    fn pull(&mut self, sides: &[&str], goes: V3) -> Result<()> {
        let is_edge = self.handle == HandleKind::Edge;
        let kind = self.node.kind.clone();
        let is_block = *kind == *"field_box" || *kind == *"field_outline" && self.outline() == Some("box");
        ensure!(
            !(is_edge && is_block),
            "One edge of a box can't go alone yet. Pull a face or a corner of it"
        );
        if *kind == *"field_outline" && self.word("mirror") != "none" {
            bail!("An outline that is mirrored can't be pulled yet. Its numbers are in the settings");
        }
        let sides: Vec<&str> = sides.iter().flat_map(|s| self.meeting(s)).collect();
        // two sides of an outline that meet are its point
        let around = sides.iter().filter(|s| along(s).is_none()).count();
        for side in &sides {
            if let Some(outer) = side.strip_suffix(INSIDE) {
                let faces = self.faces(outer)?;
                self.grow("wall", -dot(faces, goes))?;
                continue;
            }
            let side = self.known(side);
            let far = |solid: &Solid| Ok::<f64, anyhow::Error>(dot(solid.faces(&side)?, goes));
            match (&*kind, along(&side)) {
                ("field_box", Some((axis, sign))) => {
                    let went = self.grow_one("size", axis, sign * goes[axis])?;
                    self.shift(axis, sign * went)?;
                }
                ("field_cone", Some((axis, sign))) => {
                    let ends = ["bottom_radius", "top_radius"].map(|end| self.number(end));
                    // the wall goes on as it was, at most to where it comes to a tip
                    let narrows = sign * (ends[1] - ends[0]) / self.number("height");
                    let (end, was) = if sign > 0.0 {
                        ("top_radius", ends[1])
                    } else {
                        ("bottom_radius", ends[0])
                    };
                    let most = if narrows < 0.0 { -was / narrows } else { f64::INFINITY };
                    self.stopped |= sign * goes[axis] > most;
                    let went = self.grow("height", (sign * goes[axis]).min(most))?;
                    self.grow(end, narrows * went)?;
                    self.shift(axis, sign * went)?;
                }
                ("field_cylinder", Some((axis, sign))) => {
                    let went = self.grow("height", sign * goes[axis])?;
                    self.shift(axis, sign * went)?;
                }
                ("field_capsule", Some((axis, sign))) => {
                    let went = self.grow("length", sign * goes[axis])?;
                    self.shift(axis, sign * went)?;
                }
                ("field_cylinder" | "field_capsule", None) | ("field_sphere", _) => {
                    let by = far(self)?;
                    self.grow("radius", by)?;
                }
                ("field_torus", None) => {
                    let by = far(self)?;
                    self.grow("minor_radius", by)?;
                }
                ("field_half_space", None) => {
                    self.grow("offset", goes[2])?;
                }
                // its rim goes alone, a side as a whole
                ("field_cone", None) if sides.contains(&"+z") || sides.contains(&"-z") => {
                    let by = dot(self.away(), goes);
                    let end = if sides.contains(&"+z") {
                        "top_radius"
                    } else {
                        "bottom_radius"
                    };
                    self.grow(end, by)?;
                }
                ("field_cone", None) => {
                    let faces = self.faces(&side)?;
                    let by = dot(faces, goes) / dot(faces, self.away());
                    // both alike, so that it keeps its slope
                    let least = self.number("bottom_radius").min(self.number("top_radius"));
                    for end in ["bottom_radius", "top_radius"] {
                        self.grow(end, by.max(-least))?;
                    }
                }
                ("cut", Some((2, sign))) => {
                    // the other end lies in the face, or in the air over it
                    let floor = if self.word("mode") == "add" { 1.0 } else { -1.0 };
                    ensure!(sign == floor, "This side of {} has no number of its own", self.title);
                    let deep = self.number("depth") + sign * goes[2];
                    self.stopped |= deep < SHALLOW;
                    let deep = deep.max(SHALLOW);
                    let deep = self.within("depth", deep);
                    self.set("depth", deep.into())?;
                }
                ("cut" | "field_outline", Some((axis, sign))) => {
                    let went = self.grow_one("size", axis, sign * goes[axis])?;
                    self.shift(axis, sign * went)?;
                }
                ("cut" | "field_outline", None) if self.outline() == Some("drawn") => {
                    let mut points = self.points()?;
                    if side.starts_with('p') {
                        points.pull_point(&side, [goes[0], goes[1]])?;
                    } else {
                        let by = far(self)?;
                        points.pull_side(&side, by)?;
                    }
                    self.set("points", points.write())?;
                }
                ("cut" | "field_outline", None) => {
                    let by = match self.outline() {
                        Some("ngon") if around < 2 && !side.starts_with('p') => {
                            let slice = std::f64::consts::PI / self.number("sides").max(3.0);
                            far(self)? / libm::cos(slice)
                        }
                        _ => dot(self.away(), goes),
                    };
                    let went = self.grow_one("size", 0, 2.0 * by)?;
                    self.grow_one("size", 1, went)?;
                    break; // both sides of a corner are one number
                }
                _ => bail!(
                    "{} can't be pulled by hand yet. Its numbers are in the settings",
                    self.title
                ),
            }
        }
        Ok(())
    }

    fn points(&self) -> Result<Points> {
        let all = Value::read(&self.word("points")).ok();
        let all = all.as_ref().and_then(Value::list).map(<[_]>::to_vec);
        let all = all.ok_or_else(|| anyhow!("The points of {} can't be read", self.title))?;
        let read = |p: &Value| p.outline_point().map(|(at, _)| at);
        let at: Option<Vec<[f64; 2]>> = all.iter().map(read).collect();
        let at = at.filter(|at| at.len() > 2);
        let at = at.ok_or_else(|| anyhow!("The points of {} can't be read", self.title))?;
        Ok(Points { all, at })
    }
}

/// A drawn outline as it is written down.
struct Points {
    all: Vec<Value>,
    at: Vec<[f64; 2]>,
}

impl Points {
    /// The number of the point that a side or a point is called after.
    fn find(&self, name: &str) -> Result<usize> {
        let id = name.get(1..).unwrap_or_default();
        let is = |p: &Value| {
            p.outline_point()
                .is_some_and(|(_, own)| own.is_some_and(|own| *own == *id))
        };
        let by_id = self.all.iter().position(is);
        let found = by_id.or_else(|| id.parse().ok().filter(|i| *i < self.at.len()));
        found.ok_or_else(|| {
            anyhow!("The outline has no point {id} any more. It may be the end of a corner that was cut flat")
        })
    }

    /// The point a side begins at, and which way it faces.
    fn side(&self, name: &str) -> Result<(usize, [f64; 2])> {
        let (i, n) = (self.find(name)?, self.at.len());
        let turns: f64 = (0..n)
            .map(|k| {
                let (a, b) = (self.at[k], self.at[(k + 1) % n]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        let (a, b) = (self.at[i], self.at[(i + 1) % n]);
        let to = [b[0] - a[0], b[1] - a[1]];
        let long = libm::hypot(to[0], to[1]) * turns.signum();
        ensure!(long != 0.0, "This side of the outline has no length");
        Ok((i, [to[1] / long, -to[0] / long]))
    }

    fn pull_point(&mut self, name: &str, by: [f64; 2]) -> Result<()> {
        let i = self.find(name)?;
        self.at[i] = [0, 1].map(|k| self.at[i][k] + by[k]);
        Ok(())
    }

    /// Its ends go along the sides beside it, so these keep the way they face.
    fn pull_side(&mut self, name: &str, by: f64) -> Result<()> {
        let ((i, out), n) = (self.side(name)?, self.at.len());
        let end = |p: usize, beside: usize| {
            let (p, q) = (self.at[p], self.at[beside]);
            let to = [p[0] - q[0], p[1] - q[1]];
            let (goes, long) = (dot(to, out), libm::hypot(to[0], to[1]));
            let way = match goes.abs() > 1e-3 * long {
                true => to.map(|x| x / goes),
                false => out,
            };
            [0, 1].map(|k| p[k] + by * way[k])
        };
        let next = (i + 1) % n;
        let (a, b) = (end(i, (i + n - 1) % n), end(next, (next + 1) % n));
        (self.at[i], self.at[next]) = (a, b);
        Ok(())
    }

    fn write(&self) -> Value {
        let one = |(p, at): (&Value, &[f64; 2])| {
            let rest = p.list().unwrap_or_default().iter().skip(2).cloned();
            Value::List(at.map(|x| neat(x).into()).into_iter().chain(rest).collect())
        };
        let all: Vec<Value> = self.all.iter().zip(&self.at).map(one).collect();
        Value::List(all.into()).write_short().as_str().into()
    }
}
