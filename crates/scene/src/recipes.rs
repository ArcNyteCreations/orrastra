// SPDX-License-Identifier: GPL-3.0-or-later
//! What can be told of a shape from the settings of its nodes alone: where they put it, and the box around it.

use std::cell::Cell;

use crate::matrix::{Matrix, V3, stretched, turned};
use crate::motion::pivoted;
use crate::{Map, Name, OutlinePoint, Scene, Value, kind};

/// Nodes that only put a shape somewhere else. The last can mirror it and make it lean too.
pub(crate) const PLACES: [&str; 3] = ["field_transform", "transform_geometry", "field_stretch"];
/// Nodes that move a shape in the course of time.
pub(crate) const MOVES: [&str; 2] = ["field_move", "geometry_move"];
/// Shows what comes into it only every so many frames.
pub(crate) const HOLDS: &str = "hold_frames";
pub(crate) const DEEPEST: usize = 200;
/// How many nodes are looked at for one box. A shape used twice counts twice, and so on: that can grow without end.
pub(crate) const LOOKS: usize = 20_000;

/// What is left at the least of a part that is pushed away as a whole, as the node that does it has it.
const LEFT: f64 = 1e-3;

/// Where one of [`PLACES`] puts a shape, by its settings.
pub(crate) fn put(kind: &str, of: impl Fn(&str) -> V3) -> Matrix {
    match kind {
        "field_stretch" => Matrix {
            turn: stretched(of("rotate"), of("scale"), of("shear")),
            at: of("translate"),
        },
        _ => pivoted(of("pivot"), of("translate"), of("rotate"), of("scale")),
    }
}

/// Nodes and their wires, in a scene or in a file that is being read.
pub(crate) trait Recipes {
    fn node(&self, node: &str) -> Option<&Map>;

    /// Where each wire into a node comes from, and into which input it goes.
    fn wires_to<'a>(&'a self, node: &str) -> impl Iterator<Item = (&'a Name, &'a Name)>;

    /// Whether the piece of a cut comes into it, which is somewhere in what was cut.
    fn takes_piece(&self, _node: &str) -> bool {
        false
    }

    /// The settings of the whole scene.
    fn general(&self) -> Option<&Map>;

    fn kind(&self, node: &str) -> &str {
        self.node(node).and_then(|n| n.text("type")).map_or("", |t| t)
    }

    /// What a node is made from first: the shape it places, cuts or bends.
    fn first(&self, node: &str) -> Option<&Name> {
        let known = kind(self.kind(node))?;
        let place = |w: &(&Name, &Name)| known.inputs.iter().position(|i| i.id == *w.1).unwrap_or(99);
        self.wires_to(node).min_by_key(place).map(|w| w.0)
    }

    fn setting(&self, node: &str, name: &str) -> Option<&Value> {
        let own = self.node(node)?.map("params").and_then(|p| p.get(name));
        own.or_else(|| Some(&kind(self.kind(node))?.setting(name)?.default))
    }

    fn number(&self, node: &str, name: &str) -> f64 {
        self.setting(node, name).and_then(Value::number).unwrap_or_default()
    }

    /// Three numbers, or one three times.
    fn three(&self, node: &str, name: &str) -> V3 {
        let value = self.setting(node, name);
        let one = value.and_then(Value::number).map(|x| [x; 3]);
        one.or_else(|| value?.numbers()).unwrap_or_default()
    }

    fn word(&self, node: &str, name: &str) -> &str {
        self.setting(node, name).and_then(Value::text).unwrap_or_default()
    }

    /// Whether a kit piece only takes away.
    fn piece_cuts(&self, node: &str) -> bool {
        let joins = || self.wires_to(node).any(|w| **w.1 == *"joins");
        self.kind(node) == "kit_piece"
            && match self.word(node, "mode") {
                "cut" => true,
                "join" => false,
                _ => !joins(),
            }
    }

    fn is_off(&self, node: &str) -> bool {
        let flags = self.node(node).and_then(|n| n.map("flags"));
        flags.and_then(|f| f.get("bypass")) == Some(&Value::Bool(true))
    }

    /// The node, the ones it comes from first, and the shape they start with.
    fn chain(&self, node: &Name) -> Vec<Name> {
        let mut all = vec![node.clone()];
        while let Some(next) = self.first(&all[all.len() - 1]) {
            if all.len() == DEEPEST || all.contains(next) || self.kind(&all[all.len() - 1]) == "hang_along" {
                break;
            }
            all.push(next.clone());
        }
        all
    }

    /// What one node does to where its shape is.
    fn moved(&self, node: &str) -> Matrix {
        let kind = self.kind(node);
        if self.is_off(node) {
            return Matrix::NONE;
        }
        if PLACES.contains(&kind) {
            return put(kind, |id| self.three(node, id));
        }
        if MOVES.contains(&kind) {
            let general = |name| self.general()?.get(name)?.number();
            let long = (general("fps").unwrap_or(24.0) * self.number(node, "seconds")).max(1e-6);
            let gone = (0.0 - self.number(node, "start_frame")) / long;
            let on = gone.clamp(0.0, 1.0);
            let (start, end) = (self.three(node, "start"), self.three(node, "end"));
            let at = std::array::from_fn(|i| start[i] + (end[i] - start[i]) * on);
            let turn = turned(self.three(node, "turn").map(|d| d * on));
            let there = Matrix { turn, at };
            return there.of(&Matrix::moved(self.three(node, "pivot").map(|x| 0.0 - x)));
        }
        Matrix::NONE
    }

    /// Whether a cut puts something on: also a drawn face that stands out.
    fn puts_on(&self, cut: &str) -> bool {
        match self.word(cut, "mode") {
            "face" => self.number(cut, "height") > 0.0,
            mode => mode == "add",
        }
    }

    /// Whether this is a box to which nothing was done but whole sides moved straight, so each of its flat faces is a
    /// whole side.
    fn whole_sides(&self, node: &str) -> bool {
        let mut node = node;
        for _ in 0..DEEPEST {
            let plain = match self.kind(node) {
                "field_box" => {
                    return self.number(node, "corner_radius") == 0.0 && self.three(node, "rotation") == [0.0; 3];
                }
                _ if self.is_off(node) => true,
                "extrude_faces" => self.number(node, "inset") == 0.0,
                "move_faces" => self.number(node, "tilt_x") == 0.0 && self.number(node, "tilt_y") == 0.0,
                _ => false,
            };
            match self.first(node) {
                Some(next) if plain => node = next,
                _ => break,
            }
        }
        false
    }

    /// The box after the sides that a step moves. None when one of its faces looks along no axis.
    fn sides_moved(&self, node: &str, mut low: V3, mut high: V3) -> Option<(V3, V3)> {
        if self.is_off(node) {
            return Some((low, high));
        }
        let far = self.number(node, "distance");
        let mut moved = [false; 6];
        for face in self.setting(node, "faces").and_then(Value::list)? {
            let out: V3 = face.map()?.get("out")?.numbers()?;
            let axis = (0..3).find(|&i| out[i].abs() > 1.0 - 1e-6)?;
            let up = out[axis] > 0.0;
            // one that is picked twice goes once
            if std::mem::replace(&mut moved[2 * axis + usize::from(up)], true) {
                continue;
            }
            // something of the part stays, as where the shape is made
            let thick = high[axis] - low[axis];
            let far = far.max(LEFT.min(0.01 * thick) - thick);
            if up {
                high[axis] += far;
            } else {
                low[axis] -= far;
            }
        }
        Some((low, high))
    }

    /// The box around a shape, as the old app reckoned it where its middle was the origin. None where that takes more than
    /// looking at its settings.
    fn bounds(&self, node: &str, deep: usize, left: &Cell<usize>) -> Option<(V3, V3)> {
        if deep == DEEPEST || left.replace(left.get().saturating_sub(1)) == 0 {
            return None;
        }
        if self.takes_piece(node) {
            return None;
        }
        let kind = self.kind(node);
        let round = |frame: &Matrix, low: V3, high: V3| {
            let corners =
                (0..8).map(|i| frame.point(std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] })));
            let first = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            corners.fold(first, |(a, b), c| {
                (
                    std::array::from_fn(|i| a[i].min(c[i])),
                    std::array::from_fn(|i| b[i].max(c[i])),
                )
            })
        };
        if PLACES.contains(&kind) || MOVES.contains(&kind) {
            let (low, high) = self.bounds(self.first(node)?, deep + 1, left)?;
            return Some(round(&self.moved(node), low, high));
        }
        // a cut takes away, so the box of what it cuts is one around it; and what it makes is a piece of its own
        if kind == "cut" && !self.puts_on(node) {
            return self.bounds(self.first(node)?, deep + 1, left);
        }
        if kind == "hardware" && ["hole", "vent"].contains(&self.word(node, "what")) || self.piece_cuts(node) {
            return self.bounds(self.first(node)?, deep + 1, left);
        }
        let tilts = |id| self.number(node, id) != 0.0;
        // a side of a box pushed or pulled as a whole takes the box with it
        if matches!(kind, "extrude_faces" | "move_faces")
            && self.whole_sides(node)
            && let Some((low, high)) = self.bounds(self.first(node)?, deep + 1, left)
            && let Some(moved) = self.sides_moved(node, low, high)
        {
            return Some(moved);
        }
        // faces that go in leave less
        if kind == "extrude_faces" && self.number(node, "distance") <= 0.0
            || kind == "move_faces"
                && self.number(node, "distance") <= 0.0
                && !["tilt_x", "tilt_y"].into_iter().any(tilts)
        {
            return self.bounds(self.first(node)?, deep + 1, left);
        }
        // and so does what is cut out again and again
        if kind == "pattern" {
            let taken = |from: Option<&str>| match from.map(|from| (from, self.kind(from))) {
                Some((from, "cut")) => !self.puts_on(from),
                Some((from, "extrude_faces")) => self.number(from, "distance") <= 0.0,
                Some((from, "hardware")) => ["hole", "vent"].contains(&self.word(from, "what")),
                Some((from, "kit_piece")) => self.piece_cuts(from),
                Some((from, "field_boolean")) => self.word(from, "mode") == "subtract",
                _ => false,
            };
            let steps = self.setting(node, "steps").and_then(Value::list).unwrap_or_default();
            let mut steps = steps.iter().map(|one| one.map()?.text("step").map(|id| &**id));
            return match steps.all(taken) {
                true => self.bounds(self.first(node)?, deep + 1, left),
                false => None,
            };
        }
        // it rounds edges, and leaves the faces where they are
        if kind == "field_edge_bevel" {
            return self.bounds(self.first(node)?, deep + 1, left);
        }
        if kind == "field_boolean" {
            let wires = |into: &'static str| self.wires_to(node).filter(move |w| **w.1 == *into).map(|w| w.0);
            let mut all = self.bounds(wires("a").next()?, deep + 1, left)?;
            let mode = self.word(node, "mode");
            for from in wires("b").filter(|_| mode != "subtract") {
                let (low, high) = self.bounds(from, deep + 1, left)?;
                type Two = fn(f64, f64) -> f64;
                let (most, least): (Two, Two) = match mode {
                    "union" => (f64::min, f64::max),
                    _ => (f64::max, f64::min),
                };
                all = (
                    std::array::from_fn(|i| most(all.0[i], low[i])),
                    std::array::from_fn(|i| least(all.1[i], high[i])),
                );
            }
            return Some(all);
        }
        let (r, tall) = (self.number(node, "radius"), self.number(node, "height") / 2.0);
        let (low, high) = match kind {
            "field_box" => both(self.three(node, "size").map(|s| s / 2.0)),
            "field_sphere" => both([r; 3]),
            "field_cylinder" => both([r, r, tall]),
            "field_capsule" => both([r, r, self.number(node, "length") / 2.0 + r]),
            "field_cone" => {
                let r = self.number(node, "bottom_radius").max(self.number(node, "top_radius"));
                both([r, r, tall])
            }
            "field_torus" => {
                let (r, thin) = (self.number(node, "major_radius"), self.number(node, "minor_radius"));
                both([r + thin, r + thin, thin])
            }
            "field_outline" if self.word(node, "copies") == "none" && self.word(node, "mirror") == "none" => {
                let size = self.three(node, "size").map(|s| s / 2.0);
                let points = Value::read(self.word(node, "points")).ok();
                let lines = points.as_ref().and_then(Value::outline).unwrap_or_default();
                let points: Vec<[f64; 2]> = lines.iter().flat_map(|line| around(line)).collect();
                if self.word(node, "shape") != "lasso" || points.is_empty() {
                    both(size)
                } else {
                    let along = ["x", "y", "z"].iter().position(|a| *a == self.word(node, "along"));
                    let along = along.unwrap_or(2);
                    let (mut low, mut high) = both(size);
                    for i in 0..2 {
                        let all = points.iter().map(|p| p[i]);
                        let k = (along + 1 + i) % 3;
                        low[k] = all.clone().reduce(f64::min).unwrap_or_default();
                        high[k] = all.reduce(f64::max).unwrap_or_default();
                    }
                    (low, high)
                }
            }
            "cage" => {
                let points = self
                    .setting(node, "cage")
                    .and_then(|cage| cage.map()?.get("points")?.list());
                let points = points.unwrap_or_default().iter().filter_map(|p| {
                    let [x, y, z, _] = p.list()? else { return None };
                    Some([x.number()?, y.number()?, z.number()?])
                });
                let wide = |(low, high): (V3, V3), p: V3| {
                    (
                        std::array::from_fn(|i| low[i].min(p[i])),
                        std::array::from_fn(|i| high[i].max(p[i])),
                    )
                };
                points.fold(None, |all, p| Some(wide(all.unwrap_or((p, p)), p)))?
            }
            _ => return None,
        };
        let own = Matrix {
            turn: turned(self.three(node, "rotation")),
            at: self.three(node, "center"),
        };
        // of a cage that is what was left of the solid it was made from
        let off = if kind == "cage" {
            [0.0; 3]
        } else {
            self.three(node, "off")
        };
        let own = own.of(&Matrix::moved(off));
        Some(round(&own, low, high))
    }
}

/// Places that a line goes between: its points, and where a side is round some on a slightly larger circle.
fn around(line: &[OutlinePoint]) -> Vec<[f64; 2]> {
    const PIECES: u32 = 32;
    let mut all = vec![];
    for (p, next) in line.iter().zip(line.iter().cycle().skip(1)) {
        all.push(p.at);
        if p.bend == 0.0 {
            continue;
        }
        let (a, to) = (p.at, [next.at[0] - p.at[0], next.at[1] - p.at[1]]);
        let half = 2.0 * p.bend.atan();
        for i in 1..PIECES {
            let t = f64::from(i) / f64::from(PIECES);
            let (sin, cos) = ((t - 1.0) * half).sin_cos();
            let long = (t * half).sin() / half.sin();
            let more = to[0].hypot(to[1]) / half.sin().abs() / 2.0 * (1.0 / (half / f64::from(PIECES)).cos() - 1.0);
            let at = [
                a[0] + long * (to[0] * cos - to[1] * sin),
                a[1] + long * (to[0] * sin + to[1] * cos),
            ];
            all.extend([[-more, -more], [more, more]].map(|by| [at[0] + by[0], at[1] + by[1]]));
        }
    }
    all
}

fn both(half: V3) -> (V3, V3) {
    (half.map(|x| 0.0 - x), half)
}

impl Recipes for Scene {
    fn node(&self, node: &str) -> Option<&Map> {
        self.nodes().get(node).map(|n| n.all())
    }

    fn wires_to<'a>(&'a self, node: &str) -> impl Iterator<Item = (&'a Name, &'a Name)> {
        self.wires_in(node)
            .map(|w| (self.giver(&w.from, Some(&w.out)).0, &w.into))
    }

    fn takes_piece(&self, node: &str) -> bool {
        self.wires_in(node)
            .any(|w| self.is_piece(self.giver(&w.from, Some(&w.out))))
    }

    fn general(&self) -> Option<&Map> {
        match self.top("settings") {
            Some(Value::Map(all)) => Some(all),
            _ => None,
        }
    }
}

impl Scene {
    /// The box around what a node makes, in the shape's own space, from its settings alone. None where that takes working the
    /// shape out.
    pub fn bounds(&self, node: &Name) -> Option<(V3, V3)> {
        self.bounds_here(node)
            .or_else(|| self.with_assets_opened()?.bounds_here(node))
    }

    /// The same for a scene that has its assets opened up already.
    pub fn bounds_here(&self, node: &Name) -> Option<(V3, V3)> {
        let (node, out) = self.giver(node, None);
        (!self.is_piece((node, out)))
            .then(|| Recipes::bounds(self, node, 0, &Cell::new(LOOKS)))
            .flatten()
    }

    fn is_piece(&self, (node, out): (&Name, Option<&Name>)) -> bool {
        out.is_some_and(|out| **out == *"piece") && self.nodes().get(node).is_some_and(|n| *n.kind == *"cut")
    }
}
