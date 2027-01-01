// SPDX-License-Identifier: GPL-3.0-or-later
//! Every corner of a shape changed at once: filled in, rounded or blurred. What no formula describes is kept as distances in
//! tiles near the surface.

use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_field::{
    Bend, Change, Contour, Gauge, Operation, Probe, Pulled, Seam, ShapeKind, Tiles, Within, add, cross, dot, long,
    scale, sub, unit,
};
use orrastra_geometry::near::Points;

use super::between::Lattice;
use super::{P3, changed, flat, joined, shape, straight, weighed};
use crate::{Call, Data};

/// The finest grid, along the longest side.
const MOST: f64 = 768.0;
/// Things worked out at a time.
const PIECE: usize = 256;
/// Bytes for each place near the surface and for each point of a crease, with all that is made of them, measured.
const PLACE: usize = 200;
const CREASED: usize = 1000;

pub(super) fn needs(call: &Call) -> Result<u64> {
    let [low, high] = Gauge::new(&call.shape("field")?).whole();
    let cell = cell(call, [low, high]);
    let sides = (0..3).map(|k| ((high[k] - low[k] + 2.0 * room(call, cell)) / cell).min(MOST));
    Ok(match call.word("filter") {
        "fillet" | "round" | "chamfer" | "chamfer_inside" | "chamfer_corners" => {
            1000 * sides.fold(1.0, f64::max).powi(2) as u64
        }
        _ => 40 * sides.product::<f64>() as u64,
    })
}

fn cell(call: &Call, [low, high]: [P3; 2]) -> f64 {
    match call.number("cell") {
        0.0 => (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max) / 128.0,
        cell => cell,
    }
}

/// How far around the shape the grid room on.
fn room(call: &Call, cell: f64) -> f64 {
    2.0 * call.number("radius") + 8.0 * cell
}

pub(super) fn filter(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let gauge = Arc::new(Gauge::new(&of));
    let all = Vec::from([Data::Field(of.clone())]);
    if gauge.is_empty() {
        return Ok(all);
    }
    let bounds = gauge.whole();
    let (radius, angle, cell) = (call.number("radius"), call.number("angle"), cell(call, bounds));
    let around = room(call, cell);
    let first: [i64; 3] = bounds[0].map(|x| ((x - around) / cell).floor() as i64);
    let many: [usize; 3] =
        std::array::from_fn(|k| (((bounds[1][k] + around) / cell).ceil() as i64 - first[k] + 1) as usize);
    let most = many.into_iter().max().expect("three sides");
    ensure!(
        most as f64 <= MOST,
        "This cell size needs {most} cells along the longest side, and {MOST} is the most: use a larger one"
    );
    let grid = Grid { first, many, cell };
    let mut room = gauge.tight(); // a fillet and a bevel stay in the shape's own box
    let work = Work { call, gauge, sign: 1.0 };
    let tiles = match call.word("filter") {
        "fillet" => work.rounded(grid, radius)?,
        "round" => work.inside_out().rounded(grid, radius)?,
        "chamfer" => flat::bevels(&work, grid, radius, angle)?,
        "chamfer_inside" => flat::bevels(&work.inside_out(), grid, radius, angle)?,
        "chamfer_corners" => {
            let corners = if radius > 0.0 {
                flat::corners(&work, grid, radius, angle)?
            } else {
                vec![]
            };
            if corners.is_empty() {
                return Ok(all);
            }
            let cuts = corners.into_iter().map(|(at, normal, offset)| {
                // what is past the plane, near this corner only
                let size = 1.05 * radius;
                let ball = Pulled {
                    at,
                    ..straight(Contour::Circle, [size; 2], size, Bend { size, flat: false })
                };
                let (normal, offset) = (scale(normal, -1.0), -offset);
                let a = shape(call, ShapeKind::HalfSpace { normal, offset });
                let (b, seam) = (vec![shape(call, ShapeKind::Pulled(ball))], Seam::SHARP);
                let how = Operation::Intersect;
                shape(call, ShapeKind::Joined { a, b, how, seam })
            });
            return joined(call, Operation::Subtract, of, cuts.collect());
        }
        kind => {
            let by = 2.0 * radius + 6.0 * cell;
            room = [room[0].map(|x| x - by), room[1].map(|x| x + by)];
            work.blurred(grid, kind, radius, by)?
        }
    };
    if tiles.is_empty() {
        return Ok(all);
    }
    Ok(vec![Data::Field(changed(call, of, Change::Tiles { all: tiles, room }))])
}

/// Even steps in all directions from 0, some of which are around the shape.
#[derive(Clone, Copy)]
pub(super) struct Grid {
    first: [i64; 3],
    many: [usize; 3],
    pub cell: f64,
}

/// A shape that many questions are asked about, on all cores.
pub(super) struct Work<'a> {
    call: &'a Call<'a>,
    gauge: Arc<Gauge>,
    /// -1: the shape inside out. Its outside corners are the inside corners of the shape.
    pub sign: f64,
}

pub(super) struct Ask<'a> {
    probe: Probe<'a>,
    sign: f64,
}

impl Ask<'_> {
    pub fn value(&mut self, p: P3) -> f64 {
        self.sign * self.probe.value(p)
    }

    /// Which way the surface faces, read `h` away on every side.
    pub fn normal(&mut self, p: P3, h: f64) -> P3 {
        let n: P3 = std::array::from_fn(|k| {
            let beside = |by: f64| std::array::from_fn(|i| if i == k { p[i] + by } else { p[i] });
            self.value(beside(h)) - self.value(beside(-h))
        });
        scale(n, 1.0 / long(n).max(1e-30))
    }
}

/// A place on a surface, and which way it faces there.
type Facing = (P3, P3);

/// A place where two faces of a surface meet: which way the edge room, how the faces are turned, and whether it sticks out.
#[derive(Clone, Copy)]
pub(super) struct Crease {
    pub at: P3,
    pub along: P3,
    pub normals: [P3; 2],
    pub outside: bool,
}

/// Two faces that turn by more than 20 degrees have an edge between them.
pub(super) const CREASE: f64 = 0.939_692_620_785_908_4;

impl Work<'_> {
    pub fn inside_out(self) -> Self {
        Work {
            sign: -self.sign,
            ..self
        }
    }

    pub fn ask(&self) -> Ask<'_> {
        Ask {
            probe: self.gauge.probe(),
            sign: self.sign,
        }
    }

    /// Asks about each of them.
    pub fn each<T, U>(
        &self,
        of: &Arc<Vec<T>>,
        one: impl Fn(&mut Ask, &T) -> U + Send + Sync + 'static,
    ) -> Result<Vec<U>>
    where
        T: Send + Sync + 'static,
        U: Send + 'static,
    {
        self.each_of(of, |_| 0, one)
    }

    /// The same, where what comes of one is `heavy` bytes in the end, and nobody knows before how many those are.
    fn each_of<T, U>(
        &self,
        of: &Arc<Vec<T>>,
        heavy: fn(&U) -> usize,
        one: impl Fn(&mut Ask, &T) -> U + Send + Sync + 'static,
    ) -> Result<Vec<U>>
    where
        T: Send + Sync + 'static,
        U: Send + 'static,
    {
        let (gauge, of, sign) = (self.gauge.clone(), of.clone(), self.sign);
        let all = weighed(
            self.call.bench,
            of.len().div_ceil(PIECE),
            move |made: &Vec<U>| made.iter().map(heavy).sum(),
            move |piece| {
                let mut ask = Ask {
                    probe: gauge.probe(),
                    sign,
                };
                let some = of.iter().skip(piece * PIECE).take(PIECE);
                let made: Vec<U> = some.map(|item| one(&mut ask, item)).collect();
                ask.probe.check()?;
                Ok(made)
            },
        )?;
        Ok(all.into_iter().flatten().collect())
    }

    pub fn tree(&self, place: Vec<P3>) -> Result<Points> {
        Points::new(place, &|| self.call.bench.job.check())
    }

    /// The places of the grid whose value is less than a cell from `level`.
    pub fn near(&self, grid: Grid, level: f64) -> Result<Arc<Vec<P3>>> {
        const SIDE: usize = 8;
        let blocks: Vec<[usize; 3]> = every(grid.many.map(|n| n.div_ceil(SIDE))).collect();
        let found = self.each_of(
            &Arc::new(blocks),
            |found: &Vec<P3>| PLACE * found.len(),
            move |ask, block| {
                let Grid { first, many, cell } = grid;
                let half = 0.5 * (SIDE - 1) as f64;
                let place =
                    |at: P3| std::array::from_fn(|k| (first[k] as f64 + (block[k] * SIDE) as f64 + at[k]) * cell);
                let [low, high] = ask.probe.look(place([half; 3]), half * cell * 3f64.sqrt());
                let level = level * ask.sign;
                if low - level >= cell || high - level <= -cell {
                    return vec![];
                }
                every([SIDE; 3])
                    .filter(|i| (0..3).all(|k| block[k] * SIDE + i[k] < many[k]))
                    .map(|i| place(i.map(|x| x as f64)))
                    .filter(|p| (ask.probe.value(*p) - level).abs() < cell)
                    .collect()
            },
        )?;
        Ok(Arc::new(found.concat()))
    }

    /// Points on the surface where the value is `level`, near these places, each with the way it faces there, and its creases.
    /// All are found on the shape itself, not between corners of a grid.
    pub fn surface(&self, level: f64, near: &Arc<Vec<P3>>, cell: f64) -> Result<(Vec<Facing>, Vec<Crease>)> {
        let h = 0.01 * cell;
        let on = self.each(near, move |ask, p| {
            let mut p = *p;
            for _ in 0..3 {
                let n = ask.normal(p, h);
                p = sub(p, scale(n, ask.value(p) - level));
            }
            ((ask.value(p) - level).abs() < 0.01 * cell).then(|| (p, ask.normal(p, h)))
        })?;
        let on: Arc<Vec<Facing>> = Arc::new(on.into_iter().flatten().collect());
        let tree = self.tree(on.iter().map(|(p, _)| *p).collect())?;
        let all = on.clone();
        let numbers: Arc<Vec<usize>> = Arc::new((0..on.len()).collect());
        let heavy = |creases: &Vec<Crease>| PLACE + CREASED * creases.len();
        let creases = self.each_of(&numbers, heavy, move |ask, i| {
            let (a, na) = all[*i];
            let beside = within(&tree, a, 1.25 * cell).into_iter().filter(|k| k > i);
            let turned = beside.map(|k| all[k]).filter(|(_, nb)| dot(na, *nb) < CREASE);
            turned
                .filter_map(|b| ask.crease([(a, na), b], level, cell))
                .collect::<Vec<_>>()
        })?;
        let on = Arc::try_unwrap(on).unwrap_or_else(|on| on.to_vec());
        Ok((on, creases.concat()))
    }
}

impl Ask<'_> {
    /// The crease between two points on two faces, if there is one.
    fn crease(&mut self, [(mut a, na), (mut b, nb)]: [Facing; 2], level: f64, cell: f64) -> Option<Crease> {
        let h = 0.01 * cell;
        for _ in 0..8 {
            let middle = scale(add(a, b), 0.5);
            let n = self.normal(middle, h);
            if dot(n, na) > dot(n, nb) {
                a = middle
            } else {
                b = middle
            }
        }
        // onto both faces at once, each read a little to its own side
        let mut at = scale(add(a, b), 0.5);
        let mut normals = [na, nb];
        for _ in 0..3 {
            let to = sub(na, nb);
            let side = scale(to, 4.0 * h / long(to).max(1e-12));
            let (q0, q1) = (add(at, side), sub(at, side));
            let [n0, n1] = [self.normal(q0, h), self.normal(q1, h)];
            let r0 = self.value(q0) - level - dot(n0, side);
            let r1 = self.value(q1) - level + dot(n1, side);
            let c = dot(n0, n1);
            let by = (1.0 - c * c).max(1e-4);
            at = sub(at, add(scale(n0, (r0 - c * r1) / by), scale(n1, (r1 - c * r0) / by)));
            normals = [n0, n1];
        }
        let [n0, n1] = normals;
        let along = cross(n0, n1);
        let good = dot(n0, n1) < CREASE && (self.value(at) - level).abs() < 0.02 * cell && long(along) > 1e-3;
        good.then(|| Crease {
            at,
            along: unit(along),
            normals,
            outside: dot(sub(n0, n1), sub(na, nb)) > 0.0,
        })
    }
}

/// Every place in a box of so many, the last axis the fastest.
pub(super) fn every([x, y, z]: [usize; 3]) -> impl Iterator<Item = [usize; 3]> {
    (0..x).flat_map(move |i| (0..y).flat_map(move |j| (0..z).map(move |k| [i, j, k])))
}

/// The points that are at most so far away, in their order.
pub(super) fn within(of: &Points, p: P3, far: f64) -> Vec<usize> {
    let mut all = vec![];
    of.within(p, far, |i| {
        all.push(i);
        true
    });
    all.sort_unstable();
    all
}

/// The tiles in a box.
pub(super) fn tiles(low: P3, high: P3, size: f64) -> Vec<[i64; 3]> {
    let [low, high] = [low, high].map(|p| p.map(|x| (x / size).floor() as i64));
    let many = std::array::from_fn(|k| (high[k] - low[k] + 1).max(0) as usize);
    every(many)
        .map(|i| std::array::from_fn(|k| low[k] + i[k] as i64))
        .collect()
}

/// A box round points.
pub(super) fn round(points: impl Iterator<Item = P3>, room: f64) -> [P3; 2] {
    let mut all = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for p in points {
        for k in 0..3 {
            all[0][k] = all[0][k].min(p[k] - room);
            all[1][k] = all[1][k].max(p[k] + room);
        }
    }
    all
}

/// How many corners of tiles there are, and where one is.
pub(super) fn corners(tile: [i64; 3], cell: f64) -> impl Iterator<Item = P3> {
    (0..Tiles::CORNERS).map(move |i| Tiles::corner(tile, i).map(|x| x as f64 * cell))
}

impl Work<'_> {
    /// Fills every inside corner until a ball of this radius fits: the surface moved out by it, and that one's distances taken
    /// back. The tiles hold the new surface's own distances, and only where it is another, so all other corners stay as they are.
    fn rounded(&self, grid: Grid, radius: f64) -> Result<Vec<(Within, Arc<Tiles>)>> {
        let (cell, sign) = (grid.cell, self.sign);
        if radius <= 0.0 {
            return Ok(vec![]);
        }
        let (faces, edges) = self.surface(radius, &self.near(grid, radius)?, cell)?;
        if edges.is_empty() {
            return Ok(vec![]);
        }
        let fine = 0.5 * cell;
        let size = Tiles::CELLS as f64 * fine;
        // farther in than this nobody reads the surface: the tiles stay level there, so they have no steps
        let deep = 6.0 * cell;
        let reach = radius + deep;
        // what changes is nearer to a crease of the moved surface than to its faces
        let far = reach + 0.9 * size;
        let [low, high] = round(edges.iter().map(|e| e.at), far);
        let edges: Vec<_> = edges.into_iter().map(|e| (e.at, e.along)).collect();
        let [faces, edges] = [faces, edges].map(|all| {
            let near = self.tree(all.iter().map(|(p, _)| *p).collect());
            near.map(|near| (all, near))
        });
        let moved = Moved {
            faces: faces?,
            edges: edges?,
        };
        let made = self.each(&Arc::new(tiles(low, high, size)), move |ask, tile| {
            let middle = tile.map(|x| (x as f64 + 0.5) * size);
            if moved.edges.1.nearest(middle, 1)[0].0 > far * far {
                return None;
            }
            let v = ask.value(middle);
            if v >= radius + 0.9 * size || v <= -reach - 0.9 * size {
                return None;
            }
            let mut new = false;
            let one = |p: P3| {
                let v = ask.value(p);
                if v >= radius || v <= -reach {
                    return v;
                }
                let closed = (radius - moved.distance(ask, radius, p, cell)).max(-deep);
                let is_new = v - closed > 0.02 * cell;
                new |= is_new;
                if is_new { closed } else { v }
            };
            let all: Vec<f64> = corners(*tile, fine).map(one).collect();
            new.then(|| (*tile, all.iter().map(|v| (sign * v.max(-deep)) as f32).collect()))
        })?;
        let mut tiles = Tiles::new(fine);
        made.into_iter().flatten().for_each(|(tile, all)| tiles.set(tile, all));
        Ok(match tiles.is_empty() {
            true => vec![],
            false => vec![(self.within(), tiles.into())],
        })
    }

    /// What the tiles made from it do to the shape.
    pub fn within(&self) -> Within {
        if self.sign > 0.0 { Within::Add } else { Within::Cut }
    }

    fn blurred(&self, grid: Grid, kind: &str, radius: f64, reach: f64) -> Result<Vec<(Within, Arc<Tiles>)>> {
        let Grid { first, many, cell } = grid;
        let low = first.map(|x| x as f64 * cell);
        let place = Lattice { low, step: cell, many };
        let base = Arc::new(place.values(self.call, &self.gauge)?);
        let block = Block { work: self, many, cell };
        let band = 2.0 * radius + 8.0 * cell;
        let steps = self.call.number("steps").max(1.0) as u32;
        let new = match kind {
            "smooth" => {
                // a blur moves a surface as fast as it is bent there, as long as its distances are measured again in between
                let by = radius.max(cell) / f64::from(steps).sqrt() / cell;
                let mut now = base.clone();
                for i in 1..=steps {
                    let band = if i == steps { band } else { (3.0 * by + 3.0) * cell };
                    now = block.measured(&block.blurred(&now, by)?, band)?;
                }
                now
            }
            "laplacian" => {
                let mut now = base.clone();
                for _ in 0..steps {
                    let old = now.clone();
                    now = block.each(move |at, i| {
                        let beside = (0..3).map(|k| old[at.beside(i, k, 1)] + old[at.beside(i, k, -1)] - 2.0 * old[i]);
                        old[i] + 0.15 * beside.sum::<f64>()
                    })?;
                }
                block.measured(&now, band)?
            }
            "gaussian" => block.measured(&block.blurred(&base, (radius / cell).max(0.5))?, band)?,
            "median" => {
                let half = ((2.0 * radius / cell).round_ties_even() as usize | 1).max(3) as isize / 2;
                let old = base.clone();
                let new = block.each(move |at, i| {
                    let mut all = vec![];
                    for x in -half..=half {
                        for y in -half..=half {
                            let from = at.beside(at.beside(i, 0, x), 1, y);
                            all.extend((-half..=half).map(|z| old[at.beside(from, 2, z)]));
                        }
                    }
                    let middle = all.len() / 2;
                    *all.select_nth_unstable_by(middle, f64::total_cmp).1
                })?;
                block.measured(&new, band)?
            }
            _ => block.measured(&base, band)?,
        };
        // these two leave the corners there are, so they only move the surface
        let shift = matches!(kind, "median" | "redistance");
        let mut tiles = Tiles::new(cell);
        let last: [i64; 3] = std::array::from_fn(|k| first[k] + many[k] as i64 - 1);
        let ends = [first, last].map(|x| x.map(|x| x as f64));
        for tile in self::tiles(ends[0], ends[1], Tiles::CELLS as f64) {
            let from: [i64; 3] = std::array::from_fn(|k| tile[k] * Tiles::CELLS as i64 - first[k]);
            if (0..3).any(|k| from[k] < 0 || from[k] as usize + Tiles::SIDE > many[k]) {
                continue; // far from the surface: the grid goes on around it
            }
            let from = from.map(|x| x as usize);
            let mut some = false;
            let all = every([Tiles::SIDE; 3]).map(|i| {
                let i = ((from[0] + i[0]) * many[1] + from[1] + i[1]) * many[2] + from[2] + i[2];
                let (old, new) = (base[i], new[i]);
                // less and less of it toward the end
                let fade = ((reach - old.abs().min(new.abs())) / (2.0 * cell)).clamp(0.0, 1.0);
                let by = (new - old) * fade;
                some |= if shift { by.abs() >= 1e-7 } else { fade >= 1e-7 };
                if shift { by as f32 } else { (old + by) as f32 }
            });
            let all = all.collect();
            if some {
                tiles.set(tile, all);
            }
        }
        Ok(match tiles.is_empty() {
            true => vec![],
            false => vec![(if shift { Within::Shift } else { Within::Instead }, tiles.into())],
        })
    }
}

/// Points on a moved surface and along its creases, each with its normal or the way the crease room.
struct Moved {
    faces: (Vec<(P3, P3)>, Points),
    edges: (Vec<(P3, P3)>, Points),
}

impl Moved {
    /// How far a place is from the surface: to the plane of the nearest point of a face and the line of the nearest crease,
    /// where the surface really room there, else to the points.
    fn distance(&self, ask: &mut Ask, level: f64, q: P3, cell: f64) -> f64 {
        let mut best = f64::INFINITY;
        for (is_edge, (points, near)) in [(false, &self.faces), (true, &self.edges)] {
            for (far, i) in near.nearest(q, 2) {
                let (p, way) = points[i];
                let v = sub(q, p);
                let along = scale(way, dot(v, way));
                let slide = if is_edge { along } else { sub(v, along) };
                let foot = add(p, slide);
                let to = long(sub(q, foot));
                let holds = long(slide) < 1.5 * cell && to < best && (ask.value(foot) - level).abs() < 0.05 * cell;
                best = best.min(if holds { to } else { far.sqrt() });
            }
        }
        best
    }
}

/// Numbers in a grid, worked out again and again.
struct Block<'a> {
    work: &'a Work<'a>,
    many: [usize; 3],
    cell: f64,
}

/// How the numbers of a [`Block`] lie one after the other.
#[derive(Clone, Copy)]
struct At([usize; 3]);

impl At {
    fn step(self, axis: usize) -> usize {
        [self.0[1] * self.0[2], self.0[2], 1][axis]
    }

    fn on(self, i: usize, axis: usize) -> usize {
        i / self.step(axis) % self.0[axis]
    }

    /// The one so many steps away, or the last one before the end.
    fn beside(self, i: usize, axis: usize, by: isize) -> usize {
        let on = self.on(i, axis);
        let to = on.saturating_add_signed(by).min(self.0[axis] - 1);
        i + to * self.step(axis) - on * self.step(axis)
    }

    fn place(self, i: usize) -> P3 {
        std::array::from_fn(|k| self.on(i, k) as f64)
    }

    /// The change from one to the next.
    fn slope(self, d: &[f64], i: usize) -> P3 {
        std::array::from_fn(|k| {
            let (a, b) = (self.beside(i, k, -1), self.beside(i, k, 1));
            let both = self.on(i, k) > 0 && self.on(i, k) + 1 < self.0[k];
            (d[b] - d[a]) * if both { 0.5 } else { 1.0 }
        })
    }

    /// Between the eight around a place, which is counted in steps.
    fn mix<const N: usize>(self, p: P3, of: impl Fn(usize) -> [f64; N]) -> [f64; N] {
        let p: P3 = std::array::from_fn(|k| p[k].clamp(0.0, (self.0[k] - 1) as f64));
        let low: [usize; 3] = std::array::from_fn(|k| (p[k] as usize).min(self.0[k].saturating_sub(2)));
        let mut all = [0.0; N];
        for [x, y, z] in every([2; 3]) {
            let by: f64 = [x, y, z]
                .iter()
                .enumerate()
                .map(|(k, up)| {
                    let part = p[k] - low[k] as f64;
                    if *up == 1 { part } else { 1.0 - part }
                })
                .product();
            if by > 0.0 {
                let i = (low[0] + x) * self.step(0) + (low[1] + y) * self.step(1) + low[2] + z;
                let one = of(i);
                all = std::array::from_fn(|n| all[n] + by * one[n]);
            }
        }
        all
    }
}

impl Block<'_> {
    fn each(&self, one: impl Fn(At, usize) -> f64 + Send + Sync + 'static) -> Result<Arc<Vec<f64>>> {
        let at = At(self.many);
        let some = at.step(0);
        let all = self.work.call.bench.job.share(self.many[0], move |x| {
            Ok((x * some..(x + 1) * some).map(|i| one(at, i)).collect::<Vec<_>>())
        })?;
        Ok(Arc::new(all.concat()))
    }

    fn blurred(&self, d: &Arc<Vec<f64>>, by: f64) -> Result<Arc<Vec<f64>>> {
        let half = (4.0 * by + 0.5) as isize;
        let weights: Vec<f64> = (0..=half)
            .map(|i| libm::exp(-0.5 * (i * i) as f64 / (by * by)))
            .collect();
        let all = weights[0] + 2.0 * weights[1..].iter().sum::<f64>();
        let weights: Arc<Vec<f64>> = Arc::new(weights.iter().map(|w| w / all).collect());
        (0..3).try_fold(d.clone(), |d, axis| {
            let weights = weights.clone();
            self.each(move |at, i| {
                let both = |k: isize| d[at.beside(i, axis, -k)] + d[at.beside(i, axis, k)];
                let sides = weights.iter().enumerate().skip(1);
                weights[0] * d[i] + sides.map(|(k, w)| w * both(k as isize)).sum::<f64>()
            })
        })
    }

    /// The true distances to where the numbers go through 0, up to `band`.
    fn measured(&self, d: &Arc<Vec<f64>>, band: f64) -> Result<Arc<Vec<f64>>> {
        let cell = self.cell;
        let at = At(self.many);
        let from = d.clone();
        let some = at.step(0);
        let on = self.work.call.bench.job.share(self.many[0], move |x| {
            let near = (x * some..(x + 1) * some).filter(|i| from[*i].abs() < 1.5 * cell);
            let on = near.filter_map(|i| {
                // in steps, not meters
                let slope = at.slope(&from, i);
                let steep = long(slope);
                let normal = scale(slope, 1.0 / steep);
                let first = at.place(i);
                let p = sub(first, scale(normal, from[i] / steep));
                let [v] = at.mix(p, |i| [from[i]]);
                let steep = long(at.mix(p, |i| at.slope(&from, i)));
                let p = sub(p, scale(normal, v / steep));
                // halfway between two faces there is no slope, and it would end up anywhere
                (long(sub(p, first)) < 3.0).then(|| scale(p, cell))
            });
            Ok(on.collect::<Vec<P3>>())
        })?;
        let on = on.concat();
        if on.is_empty() {
            return Ok(d.clone());
        }
        let (near, d) = (self.work.tree(on)?, d.clone());
        self.each(move |at, i| {
            let v = d[i];
            if v == 0.0 || v.abs() > band {
                return v;
            }
            let far = near.nearest(scale(at.place(i), cell), 1)[0].0.sqrt();
            v.signum() * if far < band { far } else { v.abs() }
        })
    }
}
