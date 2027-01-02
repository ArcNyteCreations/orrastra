// SPDX-License-Identifier: GPL-3.0-or-later
//! Pushing and pulling faces, edges and points. What a part belongs to decides what changes: a number of the step that made it, or a
//! point of its outline. So all of it stays changeable, and what hangs on the other sides stays where it is.

mod cages;
mod parted;
mod raised;

use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_field::HandleKind;
use orrastra_field::outline::{self, LinePoint};
use orrastra_nodes::{Anchor, drawn_names};
use orrastra_scene::{
    Kind, Name, Node, NodeKind, OutlinePoint, Setting, V3, Value, after, back, flipped, minus, neat, turned, unit, way,
    write_outline,
};

use super::extrude::{EXTRUDE, pulled};
use super::move_faces::{self, MOVE};
use super::settings::free;
use super::{Args, Command, Run, Where, expressions::is_said, places, plain, switch, three};
use crate::Edit;
use crate::cutters::{Lines, one_line, read_lines};

pub use parted::{LoopLines, MOST_CUTS, loop_lines};
pub use raised::folded_room;
pub(super) use raised::{Asked, raise};

/// A cut that is pushed shut keeps this much depth, in meters: so its floor is still there to be pulled again.
const SHALLOW: f64 = 1e-5;

/// The end of a side goes along the side beside it while that is at most so many times as far as the side goes.
const STEEPEST: f64 = 3.0;

/// How far from its other sides a point of an outline stops, in meters.
const APART: f64 = 1e-3;

pub(super) fn list() -> Vec<Command> {
    let by = three("by", "Move", "m", 10.0);
    let nodes = Setting {
        help: "The steps, by their ids; those of the picked objects when left out".into(),
        ..super::nodes()
    };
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
    let pull = Command {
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
            switch(
                "alone",
                "Alone",
                "A corner or an edge goes by itself, and all others stay. A box becomes a free shape for that",
            ),
            switch(
                "turn_fold",
                "Turn Fold",
                "A face that is not flat any more folds along its other diagonal: in instead of out",
            ),
        ],
        ..plain(
            "pull",
            "Push/Pull",
            ("Object", 4),
            "Push or pull the picked points, edges and faces. The solid they belong to follows, and its other sides stay",
            Run::Change(pull),
        )
    };
    let back = Command {
        at: Where::View,
        words: "cage free shape reset restore cube size",
        inputs: vec![nodes],
        ..plain(
            "back_to_box",
            "Back to a Box",
            ("Object", 4),
            "Make a free shape a box again, as large as what is there now. Keys and expressions of its size work again",
            Run::Change(cages::back_to_box),
        )
    };
    vec![pull, back].into_iter().chain(parted::list()).collect()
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
    let on = |id: &str| args.0.get(id) == Some(&Value::Bool(true));
    let mut done = HashSet::new();
    let mut cages: BTreeMap<Name, Vec<cages::Held>> = BTreeMap::new();
    for part in &parts {
        let object = part.object.clone().or_else(|| edit.state.active.clone());
        let object = object.ok_or_else(|| anyhow!("Say which object the part is on"))?;
        match on("alone") {
            true => cages::frees(edit, part, by)?,
            false => draws(edit, part, by)?,
        }
        let Pulled { step, sides, goes } = Pulled::of(edit, part, &object, distance, by)?;
        if *edit.node(&step)?.kind == *cages::CAGE {
            let (kind, rest) = (part.handle.kind, part.rest);
            let all = cages.entry(step).or_default();
            all.push(cages::Held {
                kind,
                sides,
                rest,
                goes,
            });
            continue;
        }
        // two corners of one side move it once
        let mut fresh = |s: &&String| done.insert((step.clone(), part.handle.of[part.on].solid, (*s).clone()));
        let sides: Vec<&str> = sides.iter().filter(|s| fresh(s)).map(String::as_str).collect();
        if sides.is_empty() {
            continue;
        }
        let mut node = edit.node(&step)?;
        let mut solid = Solid::new(edit, &mut node, part)?;
        solid.pull(&sides, goes)?;
        let stopped = solid.stopped.then_some(solid.title);
        edit.put_node(&step, node);
        if let Some(title) = stopped {
            edit.say(format!("{title} can't go any further that way, so it stopped there"));
        }
    }
    for (step, held) in cages {
        cages::pull(edit, &step, &held, on("turn_fold"))?;
    }
    Ok(())
}

/// One edge of a box goes alone: for that the box becomes an outline drawn across this edge. It is the same solid, and keeps its names.
fn draws(edit: &mut Edit, part: &Anchor, by: V3) -> Result<()> {
    let on = &part.handle.of[part.on];
    let id = on.by.clone();
    if part.handle.kind != HandleKind::Edge || by == [0.0; 3] || id.contains('/') {
        return Ok(());
    }
    let Ok(mut node) = edit.node(&id) else { return Ok(()) };
    let own = |f: &&orrastra_field::Face| f.by == on.by && f.solid == on.solid && f.copies == on.copies;
    let sides: Vec<&str> = part.handle.of.iter().filter(own).map(|f| f.side.as_str()).collect();
    let mut solid = Solid::new(edit, &mut node, part)?;
    if !solid.is_block() {
        return Ok(());
    }
    let sides = solid.sides(&sides)?;
    let [Some((i, _)), Some((k, _))] = [0, 1].map(|n| sides.get(n).and_then(|s| along(s))) else {
        return Ok(()); // the other side is another solid's, and stays
    };
    solid.draw(3 - i - k)?;
    let title = solid.title;
    edit.put_node(&id, node);
    edit.say(format!(
        "{title} is a drawn outline now, so that one edge can go alone. Its points are in the settings"
    ));
    Ok(())
}

/// What one part asks of the solid that made it.
struct Pulled {
    step: Name,
    /// The sides of this solid that meet there.
    sides: Vec<String>,
    /// How far, along the solid's own axes.
    goes: V3,
}

impl Pulled {
    fn of(edit: &Edit, part: &Anchor, object: &Name, distance: f64, by: V3) -> Result<Pulled> {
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
        let sides = Solid::new(edit, &mut node, part)?.sides(&sides)?;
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
            let faces = solid.faces(&sides[0])?;
            // how far apart two sides are in the scene that are one meter apart in the solid: it may be scaled or slanted
            let apart = way(&flipped(&to_own), faces);
            let apart = dot(apart, apart).sqrt();
            // what is cut out faces the other way
            let in_shape = way(&axes, faces);
            let is_out = part.out.map_or(!solid.is_taken_out(), |out| dot(in_shape, out) > 0.0);
            let far = distance * apart / solid.lean(&sides[0]) * if is_out { 1.0 } else { -1.0 };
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
    /// Of a face, the way out of the shape, in its own axes.
    out: Option<V3>,
    /// The settings that have keys, or that an expression says.
    driven: Vec<String>,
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
        let driven = edit.state.scene.driven(node.all());
        let driven = driven.into_iter().map(|s| s.to_string()).collect();
        Ok(Solid {
            driven,
            node,
            kind,
            title,
            handle: part.handle.kind,
            rest: part.rest,
            out: part.axes.zip(part.out).map(|(axes, out)| way(&axes, out)),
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

    /// Several numbers. What can't be read counts as nothing, as it does for the shape.
    fn list(&self, name: &str) -> Vec<f64> {
        let many = self
            .kind
            .setting(name)
            .and_then(|s| s.default.list())
            .map_or(0, <[_]>::len);
        let value = self.value(name);
        let all: Option<Vec<f64>> = value.list().and_then(|all| all.iter().map(Value::number).collect());
        all.filter(|all| all.len() == many).unwrap_or_else(|| vec![0.0; many])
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
    fn shift(&mut self, size: &str, axis: usize, by: f64) -> Result<()> {
        // a key at this frame says nothing of the others, and the middle would be off at all of them
        if let Some(keyed) = self.driven.iter().find(|s| ***s == *size || ***s == *"off") {
            let name = self.kind.setting(keyed).map_or(&**keyed, |s| &s.name);
            bail!(
                "{name} of {} has keys, and one side alone can't be pulled then: it would move at the other frames too. Change {name} in \
                 the settings",
                self.title
            );
        }
        self.grow_one("off", axis, 0.5 * by).map(|_| ())
    }

    /// Whether it takes something out of a shape.
    fn is_taken_out(&self) -> bool {
        *self.node.kind == *"cut" && ["cut", "slice"].contains(&&*self.word("mode"))
    }

    /// It has the size of a box, and no other outline.
    fn is_block(&self) -> bool {
        *self.node.kind == *"field_box" || *self.node.kind == *"field_outline" && self.outline() == Some("box")
    }

    /// Which of its axes its outline lies in, and which it is pulled along.
    fn ways(&self) -> [usize; 3] {
        let along = match &*self.node.kind {
            "field_outline" => ["x", "y"].iter().position(|a| *a == self.word("along")),
            _ => None,
        };
        [1, 2, 3].map(|i| (along.unwrap_or(2) + i) % 3)
    }

    /// From the axes of the outline to its own.
    fn own(&self, [u, v, w]: V3) -> V3 {
        let mut all = [0.0; 3];
        self.ways().into_iter().zip([u, v, w]).for_each(|(k, x)| all[k] = x);
        all
    }

    /// Makes a box an outline that is pulled along this axis.
    fn draw(&mut self, axis: usize) -> Result<()> {
        let name = ["x", "y", "z"][axis];
        let is_box = *self.node.kind == *"field_box";
        ensure!(
            is_box || self.ways()[2] == axis,
            "{} is an outline, and only its edges along {} can go alone yet",
            self.title,
            ["X", "Y", "Z"][self.ways()[2]]
        );
        ensure!(
            !is_box || self.word("corner_style") != "flat" || self.number("corner_radius") == 0.0,
            "{} has flat bevels of its own, and one edge can't go alone then. Set its Corner Radius to 0, and bevel it in a step after it",
            self.title
        );
        ensure!(
            is_box || self.word("mirror") == "none",
            "An outline that is mirrored can't be pulled yet. Its numbers are in the settings"
        );
        if self.driven.iter().any(|s| s == "size") || self.node.locked("size") {
            bail!(
                "The size of {} has keys, an expression or a lock, and an outline has no such number. Take that off first",
                self.title
            );
        }
        // an outline that is more than a slab has numbers for names already
        let is_slab = is_box
            || ["corner", "cap", "wall", "turn"]
                .iter()
                .all(|id| self.number(id) == 0.0)
                && self.word("copies") == "none";
        let size = self.list("size");
        let [u, v] = [1, 2].map(|i| (axis + i) % 3);
        let [w, h] = [u, v].map(|k| 0.5 * size[k]);
        let letter = |k: usize| ["x", "y", "z"][k];
        let corners = [
            ([-w, -h], "-", v),
            ([w, -h], "+", u),
            ([w, h], "+", v),
            ([-w, h], "-", u),
        ];
        let points = corners.map(|(at, sign, k)| {
            let id = is_slab.then(|| Value::from(format!("{sign}{}", letter(k)).as_str()));
            Value::List(at.map(|x| neat(x).into()).into_iter().chain(id).collect())
        });
        let size = Value::List(size.into_iter().map(Value::from).collect());
        self.node.set_kind("field_outline");
        self.kind = orrastra_scene::kind("field_outline").expect("it is in the list");
        self.node.set("size", size);
        self.node.set("shape", "lasso".into());
        self.node.set(
            "points",
            Value::List(points.to_vec().into()).write_short().as_str().into(),
        );
        self.node.set("along", name.into());
        Ok(())
    }

    /// Which outline it is pulled from, if any: "box", "circle", "ngon", "drawn" or "line".
    fn outline(&self) -> Option<&'static str> {
        if !["cut", "field_outline"].contains(&&*self.node.kind) {
            return None;
        }
        Some(match &*self.word("shape") {
            "circle" => "circle",
            "ngon" => "ngon",
            "drawn" | "lasso" => "drawn",
            "line" => "line",
            _ => "box",
        })
    }

    /// Straight out from the middle of the outline to where it is held.
    fn away(&self) -> V3 {
        let (off, [u, v, _]) = (self.list("off"), self.ways());
        let at = |i: usize| self.rest[i] - off.get(i).copied().unwrap_or_default();
        self.own(unit([at(u), at(v), 0.0]).unwrap_or([1.0, 0.0, 0.0]))
    }

    /// Which way a side faces where it is held, along the solid's own axes.
    fn faces(&self, side: &str) -> Result<V3> {
        if self.outline() == Some("line") && along(side).is_none() {
            return self
                .points()?
                .beside_line(self.on_outline())
                .map(|[x, y]| self.own([x, y, 0.0]));
        }
        if let Some(outer) = side.strip_suffix(INSIDE) {
            return Ok(self.faces(outer)?.map(|x| -x));
        }
        if *self.node.kind == *cages::CAGE {
            return cages::faces(self, side);
        }
        if [EXTRUDE, MOVE].contains(&&*self.node.kind) {
            return Ok(self.out.unwrap_or([0.0, 0.0, 1.0]));
        }
        if let Some((axis, sign)) = along(side).filter(|_| !self.is_drawn(side)) {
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
                self.own([if *self.node.kind == *"cut" { sin } else { -sin }, cos, 0.0])
            }
            (_, Some("drawn")) => {
                let out = self.points()?.faces(side, self.on_outline())?;
                self.own([out[0], out[1], 0.0])
            }
            _ => self.away(),
        })
    }

    /// Where it is held, from the middle of the outline.
    fn on_outline(&self) -> [f64; 2] {
        let (off, [u, v, _]) = (self.list("off"), self.ways());
        [u, v].map(|i| self.rest[i] - off.get(i).copied().unwrap_or_default())
    }

    /// A side of a drawn outline that was one of a box, and still is called so.
    fn is_drawn(&self, side: &str) -> bool {
        let axis = along(side.strip_suffix(INSIDE).unwrap_or(side)).map(|(axis, _)| axis);
        *self.node.kind == *"field_outline"
            && self.outline() == Some("drawn")
            && axis.is_some_and(|a| a != self.ways()[2])
    }

    /// The sides of the solid that these names of the shape stand for, each once.
    fn sides(&self, all: &[&str]) -> Result<Vec<String>> {
        let mut sides: Vec<String> = vec![];
        for side in all {
            let (outer, inside) = match side.strip_suffix(INSIDE) {
                Some(outer) => (outer, INSIDE),
                None => (*side, ""),
            };
            let outer = self.known(outer)?;
            for one in self.meeting(&outer) {
                let one = format!("{one}{inside}");
                if !sides.contains(&one) {
                    sides.push(one);
                }
            }
        }
        // two sides of what was a box are the point where they meet
        let drawn: Vec<String> = sides.iter().filter(|s| self.is_drawn(s)).cloned().collect();
        if let [a, b] = &drawn[..]
            && !a.ends_with(INSIDE)
            && !b.ends_with(INSIDE)
        {
            let points = self.points()?;
            let (i, k, n) = (points.find(a)?, points.find(b)?, points.at.len());
            let at = match () {
                () if (i + 1) % n == k => Some(b),
                () if (k + 1) % n == i => Some(a),
                () => None,
            };
            if let Some(at) = at {
                let point = format!("p{at}");
                sides.retain(|s| s != a && s != b);
                sides.insert(0, point);
            }
        }
        Ok(sides)
    }

    /// What a side or a point of an outline is called in the settings: the shape counts them its own way round, and where corners
    /// are cut flat it has two points for each.
    fn known(&self, side: &str) -> Result<String> {
        const SIDES: [&str; 4] = ["-y", "+x", "+y", "-x"];
        let Some(outline) = self.outline().filter(|_| side.starts_with(['s', 'p'])) else {
            return Ok(side.into());
        };
        let (what, name) = side.split_at(1);
        let is_flat = self.word("corner_style") == "flat" && self.number("corner") > 0.0;
        let cut_flat = || {
            anyhow!(
                "A corner of {} that is cut flat has no number of its own. Change Corners",
                self.title
            )
        };
        let mut name = name.to_owned();
        if outline == "drawn" {
            let flat = if is_flat { self.number("corner") } else { 0.0 };
            let ([sides, points], has_names) = drawn_names(&self.word("points"), flat)?;
            if !has_names {
                let all = if what == "s" { sides } else { points };
                let found = name.parse().ok().and_then(|i: usize| all.get(i));
                name = found
                    .ok_or_else(|| anyhow!("The outline has no point {name} any more"))?
                    .to_string();
            }
        } else if is_flat && *self.node.kind == *"field_outline" {
            let i: usize = name.parse()?;
            if what == "s" && i.is_multiple_of(2) {
                return Err(cut_flat());
            }
            name = (i / 2).to_string();
        }
        if let Some(corner) = name.strip_suffix(", corner") {
            if what == "s" {
                return Err(cut_flat());
            }
            name = corner.into();
        }
        let axis = name.parse().ok().and_then(|i: usize| SIDES.get(i));
        Ok(match axis.filter(|_| outline == "box" && what == "s") {
            Some(axis) => (*axis).into(),
            None => format!("{what}{name}"),
        })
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
        ensure!(
            !(is_edge && sides.len() > 1 && (self.is_block() || sides.iter().any(|s| self.is_drawn(s)))),
            "{} is an outline, and only its edges along {} can go alone yet",
            self.title,
            ["X", "Y", "Z"][self.ways()[2]]
        );
        if *kind == *"field_outline" && self.word("mirror") != "none" {
            bail!("An outline that is mirrored can't be pulled yet. Its numbers are in the settings");
        }
        // two sides of an outline that meet are its point
        let around = sides.iter().filter(|s| along(s).is_none()).count();
        let [u, v, _] = self.ways();
        if self.outline() == Some("line") && sides.iter().all(|side| along(side).is_none()) {
            let (mut points, goes) = (self.points()?, self.upright(sides[0], goes));
            points.pull_line(self.on_outline(), [goes[u], goes[v]], self.number("band"))?;
            return self.set("points", points.write());
        }
        for side in sides {
            if let Some(outer) = side.strip_suffix(INSIDE) {
                let faces = self.faces(outer)?;
                self.grow("wall", -dot(faces, goes))?;
                continue;
            }
            let side = side.to_string();
            let goes = self.upright(&side, goes);
            let far = |solid: &Solid| Ok::<f64, anyhow::Error>(dot(solid.faces(&side)?, goes));
            match (&*kind, along(&side)) {
                (EXTRUDE | MOVE, _) => {
                    let found = self.out.and_then(|out| match &*kind {
                        MOVE => move_faces::pulled(goes, out),
                        _ => pulled(self.node.all(), &side, goes, out),
                    });
                    let (name, by) = found.ok_or_else(|| {
                        anyhow!(
                            "This part of {} has no number of its own. Pull one of its faces",
                            self.title
                        )
                    })?;
                    let new = self.within(name, self.number(name) + by);
                    self.set(name, new.into())?;
                }
                ("field_box", Some((axis, sign))) => {
                    let went = self.grow_one("size", axis, sign * goes[axis])?;
                    self.shift("size", axis, sign * went)?;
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
                    self.shift("height", axis, sign * went)?;
                }
                ("field_cylinder", Some((axis, sign))) => {
                    let went = self.grow("height", sign * goes[axis])?;
                    self.shift("height", axis, sign * went)?;
                }
                ("field_capsule", Some((axis, sign))) => {
                    let went = self.grow("length", sign * goes[axis])?;
                    self.shift("length", axis, sign * went)?;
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
                // out of the surface it stands on it, and below that it lies in it
                ("cut", Some((2, sign))) if self.word("mode") == "face" => {
                    let high = self.within("height", self.number("height") + sign * goes[2]);
                    self.set("height", high.into())?;
                }
                ("cut", Some((2, sign))) => {
                    // the other end lies in the face, or in the air over it
                    let adds = ["add", "make"].contains(&&*self.word("mode"));
                    let (floor, until) = (if adds { 1.0 } else { -1.0 }, self.word("until"));
                    ensure!(
                        sign == floor || until == "both",
                        "This side of {} has no number of its own",
                        self.title
                    );
                    if until == "face" {
                        // it ends by that face, so what changes is how far beyond it
                        let past = self.within("past", self.number("past") + sign * goes[2]);
                        self.set("past", past.into())?;
                        continue;
                    }
                    let deep = self.number("depth") + sign * goes[2];
                    self.stopped |= deep < SHALLOW;
                    let deep = deep.max(SHALLOW);
                    let deep = self.within("depth", deep);
                    self.set("depth", deep.into())?;
                }
                ("cut" | "field_outline", Some((axis, sign))) if !self.is_drawn(&side) => {
                    let went = self.grow_one("size", axis, sign * goes[axis])?;
                    self.shift("size", axis, sign * went)?;
                }
                ("cut" | "field_outline", _) if self.outline() == Some("drawn") => {
                    let mut points = self.points()?;
                    let was = points.clone();
                    if side.starts_with('p') {
                        points.pull_point(&side, [goes[u], goes[v]])?;
                    } else {
                        let by = far(self)?;
                        points.pull_side(&side, by)?;
                    }
                    self.stopped |= points.stop(&was);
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
                    let went = self.grow_one("size", u, 2.0 * by)?;
                    self.grow_one("size", v, went)?;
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

    /// How much of what a side goes along the outline, or the floor up or down, it goes square to itself: 1 unless it leans.
    fn lean(&self, side: &str) -> f64 {
        match along(side) {
            _ if *self.node.kind != *"cut" => 1.0,
            Some((2, _)) => self.out.map_or(1.0, |[_, _, z]| z.abs().max(0.1)),
            _ => libm::cos(self.number("taper").to_radians()),
        }
    }

    /// A face of a cut that leans goes square to itself: how far its walls go along the outline then, and its floor up or down.
    fn upright(&self, side: &str, goes: V3) -> V3 {
        let leans = *self.node.kind == *"cut" && self.handle == HandleKind::Face;
        let [x, y, z] = goes;
        let (all, flat) = (dot(goes, goes), x * x + y * y);
        match along(side) {
            _ if !leans || z == 0.0 || flat == 0.0 => goes,
            Some((2, _)) => [0.0, 0.0, all / z],
            _ => [x * all / flat, y * all / flat, 0.0],
        }
    }

    fn points(&self) -> Result<Points> {
        let lines = read_lines(&self.word("points")).filter(|lines| lines.iter().all(|line| line.len() > 1));
        let lines = lines.ok_or_else(|| anyhow!("The points of {} can't be read", self.title))?;
        let at = lines.iter().flatten().map(|p| p.at).collect();
        Ok(Points { lines, at })
    }
}

/// A drawn outline as it is written down.
#[derive(Clone)]
struct Points {
    lines: Lines,
    /// Where the points of all lines are, one after the other.
    at: Vec<[f64; 2]>,
}

impl Points {
    /// The number of the point that a side or a point is called after.
    fn find(&self, name: &str) -> Result<usize> {
        let id = if name.starts_with('p') || along(name).is_none() {
            name.get(1..).unwrap_or_default()
        } else {
            name
        };
        let is = |p: &OutlinePoint| p.id.as_deref() == Some(id);
        let by_id = self.lines.iter().flatten().position(is);
        let found = by_id.or_else(|| id.parse().ok().filter(|i| *i < self.at.len()));
        found.ok_or_else(|| {
            anyhow!("The outline has no point {id} any more. It may be the end of a corner that was cut flat")
        })
    }

    /// The side of a line that is nearest to a place: its line, its number there, and how far on it that is, from 0 to 1.
    fn near_line(&self, at: [f64; 2]) -> Result<(usize, usize, f64)> {
        let mut near = (f64::INFINITY, None);
        for (k, line) in self.lines.iter().enumerate() {
            for (i, two) in line.windows(2).enumerate() {
                let bend = two[0].bend;
                let of = |t| {
                    let [x, y] = outline::along([two[0].at, two[1].at], bend, t)[0];
                    libm::hypot(x - at[0], y - at[1])
                };
                let on = match bend == 0.0 {
                    true => {
                        let (to, off) = (less(two[1].at, two[0].at), less(at, two[0].at));
                        (dot(to, off) / dot(to, to).max(1e-300)).clamp(0.0, 1.0)
                    }
                    false => {
                        let all = (0..=64).map(|k| f64::from(k) / 64.0);
                        all.min_by(|a, b| of(*a).total_cmp(&of(*b))).unwrap_or_default()
                    }
                };
                if of(on) < near.0 {
                    near = (of(on), Some((k, i, on)));
                }
            }
        }
        near.1.ok_or_else(|| anyhow!("The line has no sides"))
    }

    /// Which way out of a line a place beside it is.
    fn beside_line(&self, at: [f64; 2]) -> Result<[f64; 2]> {
        let (k, i, on) = self.near_line(at)?;
        let [a, b] = [0, 1].map(|n| &self.lines[k][i + n]);
        let [p, way] = outline::along([a.at, b.at], a.bend, on);
        let to = less(at, p);
        let long = libm::hypot(to[0], to[1]);
        Ok(match long > 1e-9 {
            true => to.map(|x| x / long),
            false => [-way[1], way[0]],
        })
    }

    /// A line goes along with the hand where it is held: near a point that point, else the side with both its ends. What is round stays
    /// as much so.
    fn pull_line(&mut self, at: [f64; 2], by: [f64; 2], wide: f64) -> Result<()> {
        let (k, i, on) = self.near_line(at)?;
        let line = &mut self.lines[k];
        let n = line.len();
        let is_closed = n > 2 && line[0].at == line[n - 1].at;
        let long = outline::long([line[i].at, line[i + 1].at], line[i].bend);
        let near = (wide / long.max(1e-300)).clamp(0.15, 0.34);
        let mut goes: Vec<usize> = match on {
            on if on < near => vec![i],
            on if on > 1.0 - near => vec![i + 1],
            _ => vec![i, i + 1],
        };
        if is_closed && goes.iter().any(|p| *p == 0 || *p == n - 1) {
            goes.retain(|p| *p != 0 && *p != n - 1);
            goes.extend([0, n - 1]);
        }
        goes.into_iter()
            .for_each(|p| line[p].at = [0, 1].map(|k| line[p].at[k] + by[k]));
        self.at = self.lines.iter().flatten().map(|p| p.at).collect();
        Ok(())
    }

    /// One line of straight sides.
    fn is_plain(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].iter().all(|p| p.bend == 0.0)
    }

    /// The line as shapes take it, and there the number of a point.
    fn line(&self, i: usize) -> (Vec<LinePoint>, usize) {
        let (mut first, mut before) = (0, 0);
        for (k, line) in self.lines.iter().enumerate() {
            if i < first + line.len() {
                break;
            }
            (first, before) = (first + line.len(), k + 1);
        }
        (one_line(&self.lines), i + before)
    }

    /// Which way a side faces at a place on it.
    fn faces(&self, name: &str, at: [f64; 2]) -> Result<[f64; 2]> {
        if self.is_plain() {
            return Ok(self.side(name)?.1);
        }
        let (line, i) = self.line(self.find(name)?);
        let (ends, bend) = outline::side(&line, i);
        let [x, y] = match outline::circle(ends, bend) {
            Some((middle, _)) => {
                let to = less(at, middle);
                [to[0] * bend.signum(), to[1] * bend.signum()]
            }
            None => {
                let to = less(ends[1], ends[0]);
                [to[1], -to[0]]
            }
        };
        let long = libm::hypot(x, y) * if self.has_inside_left(&line, i) { 1.0 } else { -1.0 };
        ensure!(long != 0.0, "This side of the outline has no length");
        Ok([x / long, y / long])
    }

    fn has_inside_left(&self, line: &[LinePoint], i: usize) -> bool {
        let (ends, bend) = outline::side(line, i);
        let [at, way] = outline::along(ends, bend, 0.5);
        let off = 1e-6 * outline::long(ends, bend);
        outline::is_inside(line, [at[0] - off * way[1], at[1] + off * way[0]])
    }

    /// As [`Points::pull_side`], where sides are round or there are holes.
    fn pull_round(&mut self, name: &str, by: f64) -> Result<()> {
        let (line, i) = self.line(self.find(name)?);
        let by = if self.has_inside_left(&line, i) { by } else { -by };
        let moved = outline::pulled(&line, i, by);
        let moved: Vec<_> = moved.into_iter().filter(|p| !outline::is_lifted(p[2])).collect();
        for (p, [x, y, bend]) in self.lines.iter_mut().flatten().zip(&moved) {
            (p.at, p.bend) = ([*x, *y], *bend);
        }
        self.at = moved.iter().map(|[x, y, _]| [*x, *y]).collect();
        Ok(())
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
        for (p, at) in self.lines.iter_mut().flatten().zip(&self.at) {
            p.at = *at;
        }
        Ok(())
    }

    /// Its ends go along the sides beside it, so these keep the way they face, unless they are too steep for that.
    fn pull_side(&mut self, name: &str, by: f64) -> Result<()> {
        if !self.is_plain() {
            return self.pull_round(name, by);
        }
        let ((i, out), n) = (self.side(name)?, self.at.len());
        let end = |p: usize, beside: usize| {
            let (p, q) = (self.at[p], self.at[beside]);
            let to = [p[0] - q[0], p[1] - q[1]];
            let (goes, long) = (dot(to, out), libm::hypot(to[0], to[1]));
            // one that goes nearly the same way would throw the end far off
            let way = match goes.abs() * STEEPEST > long {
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

    /// Goes from `was` only as far as no point comes onto another side, so the outline never crosses itself or loses a side. Says
    /// whether it stopped.
    fn stop(&mut self, before: &Points) -> bool {
        if !self.is_plain() {
            return self.stop_round(before);
        }
        if self.at.len() > MOST_HELD {
            return false;
        }
        let was = &before.at[..];
        let n = was.len();
        if crosses(was) {
            return false; // it may well be on its way to get sound again
        }
        let goes: Vec<[f64; 2]> = was.iter().zip(&self.at).map(|(a, b)| less(*b, *a)).collect();
        let far = goes.iter().map(|by| libm::hypot(by[0], by[1])).fold(0.0, f64::max);
        let mut first = f64::INFINITY;
        for i in 0..n {
            let j = (i + 1) % n;
            for k in (0..n).filter(|k| *k != i && *k != j) {
                if [i, j, k].iter().any(|p| goes[*p] != [0.0; 2]) {
                    first = first.min(meets([was[i], was[j], was[k]], [goes[i], goes[j], goes[k]]));
                }
            }
        }
        let most = first - APART / far;
        if far == 0.0 || most >= 1.0 {
            return false;
        }
        let there = |t: f64| -> Vec<[f64; 2]> {
            let all = was.iter().zip(&goes);
            all.map(|(was, by)| [0, 1].map(|k| was[k] + by[k] * t)).collect()
        };
        // coming in at a slant, less than that is left between them
        let (mut fits, mut most) = (0.0, most.max(0.0));
        let enough = APART.min(narrowest(was) * (1.0 - 1e-6)); // rounding is no narrowing
        if narrowest(&there(most)) < enough {
            for _ in 0..40 {
                let half = 0.5 * (fits + most);
                *(if narrowest(&there(half)) < enough {
                    &mut most
                } else {
                    &mut fits
                }) = half;
            }
            most = fits;
        }
        self.at = there(most);
        true
    }

    /// The same where sides are round or there are holes: the last step that leaves it sound, looked for by halves.
    fn stop_round(&mut self, before: &Points) -> bool {
        let pieces = |points: &Points| -> Vec<_> {
            let ends = |line: &Vec<OutlinePoint>| {
                let pieces = outline::in_pieces(&one_line(&vec![line.clone()]), 0.2);
                let next = pieces.iter().cycle().skip(1);
                pieces.iter().zip(next).map(|(a, b)| (*a, *b)).collect::<Vec<_>>()
            };
            points.lines.iter().flat_map(ends).collect()
        };
        if pieces(before).len() > MOST_HELD {
            return false;
        }
        let sound = |points: &Points| {
            let all = pieces(points);
            all.iter()
                .all(|(a, b)| libm::hypot(b[0] - a[0], b[1] - a[1]) > 0.1 * APART)
                && !(0..all.len()).any(|i| (0..i).any(|k| cross(all[i], all[k])))
        };
        if !sound(before) || sound(self) {
            return false;
        }
        let there = |t: f64| {
            let mut lines = before.lines.clone();
            for (p, to) in lines.iter_mut().flatten().zip(self.lines.iter().flatten()) {
                p.at = [0, 1].map(|k| p.at[k] + t * (to.at[k] - p.at[k]));
                p.bend += t * (to.bend - p.bend);
            }
            let at = lines.iter().flatten().map(|p| p.at).collect();
            Points { lines, at }
        };
        let (mut fits, mut most) = (0.0, 1.0);
        for _ in 0..20 {
            let half = 0.5 * (fits + most);
            *(if sound(&there(half)) { &mut fits } else { &mut most }) = half;
        }
        *self = there(fits);
        true
    }

    fn write(&self) -> Value {
        let mut lines = self.lines.clone();
        for (p, at) in lines.iter_mut().flatten().zip(&self.at) {
            p.at = at.map(neat);
        }
        write_outline(&lines).write_short().as_str().into()
    }
}

fn less(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn turn(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// Every side is held against every other, so an outline with more of them than this, out of a file, goes as far as it is pulled.
const MOST_HELD: usize = 1000;

/// Whether two sides of an outline cross.
fn crosses(at: &[[f64; 2]]) -> bool {
    let side = |i: usize| (at[i], at[(i + 1) % at.len()]);
    (0..at.len()).any(|i| (0..i).any(|j| cross(side(i), side(j))))
}

fn cross(one: ([f64; 2], [f64; 2]), other: ([f64; 2], [f64; 2])) -> bool {
    let apart = |(a, b): ([f64; 2], [f64; 2]), (c, d): ([f64; 2], [f64; 2])| {
        turn(less(b, a), less(c, a)) * turn(less(b, a), less(d, a)) < 0.0
    };
    apart(one, other) && apart(other, one)
}

/// The smallest gap between a point of an outline and a side that doesn't end there.
fn narrowest(at: &[[f64; 2]]) -> f64 {
    let n = at.len();
    let gaps = (0..n).flat_map(|i| {
        let j = (i + 1) % n;
        let others = (0..n).filter(move |k| *k != i && *k != j);
        others.map(move |k| off_side(at[i], at[j], at[k]))
    });
    gaps.fold(f64::INFINITY, f64::min)
}

/// How far a point lies from the side between two others.
fn off_side(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    let (side, to) = (less(b, a), less(p, a));
    let long = dot(side, side);
    let part = if long > 0.0 {
        (dot(to, side) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let off = less(to, side.map(|x| x * part));
    libm::hypot(off[0], off[1])
}

/// When the third point first comes onto the side between the other two, where each goes evenly: 1 is the end of the way.
fn meets(at: [[f64; 2]; 3], goes: [[f64; 2]; 3]) -> f64 {
    let when = |t: f64| std::array::from_fn::<_, 3, _>(|i| [0, 1].map(|k| at[i][k] + t * goes[i][k]));
    let (side, side_goes) = (less(at[1], at[0]), less(goes[1], goes[0]));
    let (to, to_goes) = (less(at[2], at[0]), less(goes[2], goes[0]));
    // the three lie on one line where this is 0
    let (a, b, c) = (
        turn(side_goes, to_goes),
        turn(side, to_goes) + turn(side_goes, to),
        turn(side, to),
    );
    let half = -0.5 * (b + (b * b - 4.0 * a * c).max(0.0).sqrt().copysign(b));
    let mut times = vec![half / a, c / half];
    // all the way on one line: where it comes to an end of the side
    for (from, by) in [(to, to_goes), (less(at[2], at[1]), less(goes[2], goes[1]))] {
        times.push(-dot(from, by) / dot(by, by));
    }
    let on = |t: &f64| {
        let [a, b, p] = when(*t);
        off_side(a, b, p) < 1e-7
    };
    let all = times.into_iter().filter(|t| *t > 0.0 && *t < f64::INFINITY && on(t));
    all.fold(f64::INFINITY, f64::min)
}
