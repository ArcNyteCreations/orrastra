// SPDX-License-Identifier: GPL-3.0-or-later
//! Bevels on edges that a person picked. Each edge is named by its two faces, so it goes along with them.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::outline::{area, in_pieces, side as line_side, straight_line};
use orrastra_field::{
    Bend, Bevel, Bevels, Contour, Operation, Pulled, Seam, SeamKind, Shape, ShapeKind, Spot, add, cross, dot, long,
    scale, sub, unit,
};
use orrastra_scene::{Map, Value};

use super::{P3, ZERO, list, shape, straight};
use crate::{Anchor, Call, Data};

type P2 = [f64; 2];

/// A flat face: which way it faces, a point on it, and from there half its width and its height.
struct Flat {
    normal: P3,
    on: P3,
    half: [P3; 2],
}

pub(super) fn bevels(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let (mut cuts, mut fills) = (vec![], vec![]);
    let edges = call.setting("edges").list().unwrap_or_default();
    // one that a script or a later build wrote in another way costs only its own bevel
    let edges: Vec<_> = edges.iter().filter_map(|e| Anchor::read(e).ok()).collect();
    if !edges.is_empty() {
        let want = Bevels {
            size: call.number("size"),
            flat: call.word("style") == "flat",
            ratio: call.number("ratio"),
            held: call.on("held"),
            follow: call.on("follow"),
        };
        let places: Vec<_> = edges.iter().map(Anchor::place).collect();
        [fills, cuts] = solids(of.bevels(&places, want).all.clone(), call.id());
    }
    // those of scenes of the old app
    for (i, edit) in list(call.word("edits"))?.iter().enumerate() {
        let one = || -> Result<_> {
            let Value::Map(edit) = edit else {
                bail!("It can't be read")
            };
            let parts = edit.map("nodes").context("It has no parts")?;
            let root = edit.text("part").context("It doesn't say which part it starts from")?;
            let made = Parts { call, of: &of, parts }.make(root, 0)?;
            Ok((edit.get("convex") == Some(&Value::Bool(true)), made))
        };
        let (outside, made) = one().with_context(|| format!("Bevel {} can't be made", i + 1))?;
        if outside { cuts.push(made) } else { fills.push(made) }
    }
    Ok(vec![Data::Field(put_on(of, call.id(), [fills, cuts]))])
}

/// What is filled in, and what is cut off.
pub(super) fn solids(all: Vec<Bevel>, by: &Arc<str>) -> [Vec<Arc<Shape>>; 2] {
    let (cuts, fills): (Vec<_>, Vec<_>) = all.into_iter().partition(|bevel| bevel.outside);
    let solid = |bevel| Shape::new(ShapeKind::Bevel(Box::new(bevel)), by);
    [fills, cuts].map(|all| all.into_iter().map(solid).collect())
}

/// What is filled in comes first, so a cut goes through it.
pub(super) fn put_on(mut shape: Arc<Shape>, by: &Arc<str>, [fills, cuts]: [Vec<Arc<Shape>>; 2]) -> Arc<Shape> {
    for (b, how) in [(fills, Operation::Union), (cuts, Operation::Subtract)] {
        if !b.is_empty() {
            let (a, seam) = (shape, Seam::SHARP);
            shape = Shape::new(ShapeKind::Joined { a, b, how, seam }, by);
        }
    }
    shape
}

/// What one bevel is made from, as Bevel mode wrote it down.
struct Parts<'a> {
    call: &'a Call<'a>,
    of: &'a Arc<Shape>,
    parts: &'a Map,
}

impl Parts<'_> {
    fn make(&self, name: &str, deep: usize) -> Result<Arc<Shape>> {
        ensure!(deep < 32, "Its parts are made from each other");
        let part = self
            .parts
            .map(name)
            .with_context(|| format!("Its part {name} is missing"))?;
        let number = |id: &str| part.get(id).and_then(Value::number);
        let point = |part: &Map, id: &str| part.get(id).and_then(Value::numbers::<3>);
        let kind = part.text("kind").map_or("", |k| &**k);
        let size = number("radius").unwrap_or(0.0);
        let flat = |id: &str| match part.text(id).map(|t| &**t) {
            None | Some("round") => Ok(false),
            Some("chamfer") => Ok(true),
            Some(other) => bail!("There is no bevel {other}"),
        };
        let how = match kind {
            "edge" => {
                ensure!(size > 0.0, "It needs a radius above 0");
                let outside = part.get("convex") != Some(&Value::Bool(false));
                return Ok(shape(self.call, self.edge(part, size, flat("mode")?, outside)?));
            }
            "halfspace" => {
                let normal = point(part, "normal").context("A face of it has no direction")?;
                let offset = number("offset").unwrap_or(0.0);
                return Ok(shape(self.call, ShapeKind::HalfSpace { normal, offset }));
            }
            "box" => {
                let [x, y, z] = point(part, "size").context("Its box has no size")?.map(|s| s / 2.0);
                let to = part.map("transform");
                let to = |id: &str| to.and_then(|to| point(to, id)).unwrap_or(ZERO);
                let made = Pulled {
                    at: to("translate"),
                    degrees: to("rotate"),
                    ..straight(Contour::Box, [x, y], z, Bend::default())
                };
                return Ok(shape(self.call, ShapeKind::Pulled(made)));
            }
            "union" => Operation::Union,
            "subtract" => Operation::Subtract,
            "intersect" => Operation::Intersect,
            other => bail!("A bevel can't have a part of the kind {other}"),
        };
        let from = part.get("children").and_then(Value::list).unwrap_or_default();
        let mut from = from.iter().map(|child| {
            let name = child.text().context("The names of its parts can't be read")?;
            self.make(name, deep + 1)
        });
        let a = from.next().context("A part of it is empty")??;
        let seam = match flat("blend")? {
            _ if size <= 0.0 => Seam::SHARP,
            true => Seam {
                kind: SeamKind::Chamfer,
                size,
                steps: 0,
            },
            false if part.get("blend").is_some() => Seam {
                kind: SeamKind::Round,
                size,
                steps: 0,
            },
            false => Seam::SHARP,
        };
        let b = from.collect::<Result<_>>()?;
        Ok(shape(self.call, ShapeKind::Joined { a, b, how, seam }))
    }

    fn edge(&self, part: &Map, size: f64, flat: bool, outside: bool) -> Result<ShapeKind> {
        let faces = part.get("faces").and_then(Value::list).unwrap_or_default();
        let [Value::Map(a), Value::Map(b)] = faces else {
            bail!("An edge lies between two faces");
        };
        let is_wall = |face: &Map| face.text("face").is_some_and(|f| &**f == "wall");
        let (face, wall) = match (is_wall(a), is_wall(b)) {
            (true, false) => (b, a),
            (false, true) => (a, b),
            _ => {
                let [a, b] = [self.flat(a)?, self.flat(b)?];
                let faces = [[a.normal, a.on], [b.normal, b.on]];
                let ends = ends(&a, &b).context("Its two faces are parallel")?;
                return Ok(ShapeKind::Edge {
                    faces,
                    ends,
                    size,
                    flat,
                    outside,
                });
            }
        };
        let (solid, spot) = self.solid(wall)?;
        ensure!(
            matches!(solid.outline, Contour::Circle),
            "Its round wall has to belong to a cylinder"
        );
        let Flat { normal, on, .. } = self.flat(face)?;
        ensure!(
            dot(normal, spot.axes[2]).abs() >= 0.999,
            "Its flat face has to be square to the cylinder"
        );
        Ok(ShapeKind::Rim {
            face: [normal, on],
            middle: spot.at,
            radius: solid.half[0],
            hole: wall.get("inside") == Some(&Value::Bool(true)),
            size,
            flat,
            outside,
        })
    }

    /// The solid a face belongs to, and where it is.
    fn solid(&self, face: &Map) -> Result<(&Pulled, Spot)> {
        let name = face
            .text("shape")
            .context("A face doesn't say which shape it belongs to")?;
        let solid = solid(self.of, name).with_context(|| {
            format!("It is on a flat face of {name}, and there is no such face in this shape any more")
        })?;
        let by = face.get("offset").and_then(Value::numbers).unwrap_or(ZERO);
        let spot = solid.spot();
        let at = add(spot.at, by);
        Ok((solid, Spot { at, ..spot }))
    }

    fn flat(&self, face: &Map) -> Result<Flat> {
        let (solid, spot) = self.solid(face)?;
        let name = face.text("face").map_or("", |f| &**f);
        let (mut normal, on, half) = side(solid, name).with_context(|| format!("There is no flat face {name}"))?;
        if face.get("inside") == Some(&Value::Bool(true)) {
            normal = scale(normal, -1.0); // of a hole, seen from the hole
        }
        Ok(Flat {
            normal: spot.turn(normal),
            on: spot.outside(on),
            half: half.map(|h| spot.turn(h)),
        })
    }
}

/// The solid that a node made, wherever it is in a shape.
fn solid<'a>(of: &'a Arc<Shape>, by: &str) -> Option<&'a Pulled> {
    let (mut left, mut seen) = (vec![of], HashSet::new());
    while let Some(next) = left.pop() {
        if !seen.insert(Arc::as_ptr(next)) {
            continue;
        }
        match &next.kind {
            ShapeKind::Pulled(solid) if *next.by == *by => return Some(solid),
            _ => left.extend(next.from().into_iter().rev()),
        }
    }
    None
}

/// A face of a solid, with its outline in X and Y: `+x` to `-z`, or as [`Pulled::side`] reads it.
fn side(solid: &Pulled, name: &str) -> Option<(P3, P3, [P3; 2])> {
    if let (Contour::Drawn(points), Some(i)) = (&solid.outline, solid.side(name)) {
        points.get(i)?;
        let ([a, b], bend) = line_side(points, i);
        if bend != 0.0 {
            return None;
        }
        let to = [b[0] - a[0], b[1] - a[1]];
        let out = if area(points) > 0.0 {
            [to[1], -to[0], 0.0]
        } else {
            [-to[1], to[0], 0.0]
        };
        let on = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1]), 0.0];
        let along = [0.5 * to[0], 0.5 * to[1], 0.0];
        return Some((unit(out), on, [along, [0.0, 0.0, solid.tall]]));
    }
    let (up, axis) = match name.as_bytes() {
        [sign @ (b'+' | b'-'), axis @ b'x'..=b'z'] => {
            let axis = solid.ways().iter().position(|k| *k == usize::from(axis - b'x'))?;
            (if *sign == b'+' { 1.0 } else { -1.0 }, axis)
        }
        _ => return None,
    };
    let (middle, wide) = match &solid.outline {
        Contour::Box => ([0.0; 2], solid.half),
        _ if axis != 2 => return None,
        Contour::Circle | Contour::Sides(_) => ([0.0; 2], [solid.half[0]; 2]),
        Contour::Drawn(points) => {
            let points = in_pieces(points, std::f64::consts::FRAC_PI_8);
            let c = inside(&points);
            // as far as the outline goes either way
            let far = |k: usize| points.iter().map(|p| (p[k] - c[k]).abs()).fold(0.0, f64::max);
            (c, [far(0), far(1)])
        }
    };
    let half = [wide[0], wide[1], solid.tall];
    let one = |k: usize, long: f64| std::array::from_fn(|i| if i == k { long } else { 0.0 });
    let on = add([middle[0], middle[1], 0.0], one(axis, up * half[axis]));
    let [u, v] = [[1, 2], [0, 2], [0, 1]][axis];
    Some((one(axis, up), on, [one(u, half[u]), one(v, half[v])]))
}

/// A point inside an outline: its center of mass if it is, else the middle of the widest stretch beside that.
fn inside(points: &[P2]) -> P2 {
    let sides = || points.iter().zip(points.iter().cycle().skip(1));
    let all = area(&straight_line(points.iter().copied()));
    let mut c = [0.0; 2];
    for (a, b) in sides() {
        let by = if all.abs() > 1e-18 {
            (a[0] * b[1] - b[0] * a[1]) / (3.0 * all)
        } else {
            0.5 / points.len() as f64
        };
        c = [c[0] + by * (a[0] + b[0]), c[1] + by * (a[1] + b[1])];
    }
    let mut y = c[1];
    if points.iter().any(|p| (p[1] - y).abs() <= 1e-12) {
        let high = points.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
        let low = points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        y += 1e-6 * if high > low { high - low } else { 1.0 };
    }
    let mut crossed: Vec<f64> = sides()
        .filter(|(a, b)| (a[1] > y) != (b[1] > y))
        .map(|(a, b)| a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]))
        .collect();
    crossed.sort_unstable_by(f64::total_cmp);
    let runs = crossed.as_chunks::<2>().0;
    if runs.is_empty() || runs.iter().any(|[a, b]| (*a..=*b).contains(&c[0])) {
        return c;
    }
    let [a, b] = runs
        .iter()
        .copied()
        .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
        .expect("there is one");
    [0.5 * (a + b), y]
}

/// The edge where two faces would meet, as far as both go. None when they are parallel.
fn ends(a: &Flat, b: &Flat) -> Option<[P3; 2]> {
    let along = cross(a.normal, b.normal);
    if long(along) < 1e-9 {
        return None;
    }
    let along = unit(along);
    // on both planes, and halfway between the two points along the edge
    let middle = scale(add(a.on, b.on), 0.5);
    let [da, db] = [a, b].map(|f| dot(f.normal, sub(f.on, middle)));
    let c = dot(a.normal, b.normal);
    let by = 1.0 - c * c;
    let from = add(
        middle,
        add(scale(a.normal, (da - c * db) / by), scale(b.normal, (db - c * da) / by)),
    );
    let [(low, high), (low2, high2)] = [a, b].map(|f| {
        let (at, far) = (
            dot(sub(f.on, from), along),
            f.half.iter().map(|h| dot(*h, along).abs()).sum::<f64>(),
        );
        (at - far, at + far)
    });
    Some([low.max(low2), high.min(high2)].map(|s| add(from, scale(along, s))))
}
