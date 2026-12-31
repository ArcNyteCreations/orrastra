// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that move, join, sort, repeat and take away points and faces.

use std::cmp::Ordering;
use std::sync::Arc;

use anyhow::{Result, bail, ensure};
use orrastra_geometry::copies::{AXES, Turn, both, turned};
use orrastra_geometry::near::Points;
use orrastra_geometry::vector::{Vector, less, long, plus, times};
use orrastra_geometry::{Bench, Bits, Build, Column, ColumnKind, Domain, Formula, Geometry, Held, Take, ValueKind};

use super::{code, domain, filled_texts, group, only, only_bits, worked};
use crate::{Call, Data, NodeCode, Sort};

pub(super) const CODES: &[NodeCode] = &[
    code("blast", Sort::Rows, blast),
    code("list_filter", Sort::Rows, filter),
    code("merge_geometry", Sort::Rows, |call| {
        let all: Vec<Geometry> = call.geometries("geometry").map(|g| (**g).clone()).collect();
        Ok(vec![Geometry::joined(call.bench, &all)?.into()])
    }),
    code("shading_normals", Sort::Whole(normals_need), normals),
    code(
        "shape_join",
        Sort::Whole(|call| Ok(call.geometry("geometry")?.held_needs(8))),
        join,
    ),
    code("shape_name", Sort::Rows, |call| {
        let mut new = call.with_copies("geometry")?.clone();
        let name = filled_texts(call, &new.whole, (None, None), call.word("name"))?;
        new.whole.set("name", name);
        Ok(vec![new.into()])
    }),
    code("shape_repeat", Sort::Whole(repeat_needs), repeat),
    code("shape_sort", Sort::Whole(sort_needs), sort),
    code("transform_geometry", Sort::Rows, transform),
    code("value_position_set", Sort::Rows, position_set),
];

/// Moves points: to a place, and by an offset. The pattern for a node that goes row by row.
fn position_set(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let place = call.wired("position", ValueKind::Vector).unwrap_or_else(Formula::place);
    let place = place + call.vector("offset");
    let only = call.wired("where", ValueKind::Yes);
    let moved = geometry.set(call.bench, Domain::Point, &[("P", place)], only.as_ref())?;
    Ok(vec![moved.into()])
}

/// Takes points or faces away, or all but them.
fn blast(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let on = domain(call, "element");
    let keep = call.on("keep");
    let stays = match group(call, geometry, on)? {
        None if keep => return Ok(vec![geometry.clone().into()]),
        None => Bits::same(false, geometry.rows(on).many()),
        Some(group) if keep => group.bits(call.bench)?,
        Some(group) => group.bits(call.bench)?.not(),
    };
    Ok(vec![geometry.kept(call.bench, on, stays)?.into()])
}

/// The points or faces where a value is yes, and the others.
fn filter(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let on = domain(call, "on");
    let some = only_bits(call, geometry, on)?;
    let rest = some.not();
    let part = |stays| geometry.kept(call.bench, on, stays).map(Data::from);
    Ok(vec![part(some)?, part(rest)?])
}

/// The rows of a matrix that turns about x, then y, then z, by angles in degrees.
pub(super) fn turn_by(degrees: Vector) -> Turn {
    turn_round(degrees.map(f64::to_radians))
}

/// The same for angles in radians.
pub(super) fn turn_round(angles: Vector) -> Turn {
    let [(sx, cx), (sy, cy), (sz, cz)] = angles.map(f64::sin_cos);
    [
        [cy * cz, sx * sy * cz - cx * sz, cx * sy * cz + sx * sz],
        [cy * sz, sx * sy * sz + cx * cz, cx * sy * sz - sx * cz],
        [-sy, sx * cy, cx * cy],
    ]
}

/// A loop of its own for each thing to do, which goes several times as fast.
#[inline]
fn all_changed(rows: &[[f32; 3]], each: impl Fn(Vector) -> Vector) -> Vec<[f32; 3]> {
    let new = rows.iter().map(|v| each(v.map(f64::from)).map(|x| x as f32));
    new.collect()
}

fn transform(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let bench = call.bench;
    let [pivot, by, scale] = ["pivot", "translate", "scale"].map(|id| call.numbers::<3>(id));
    let turn = turn_by(call.numbers("rotate"));
    let sized: Turn = turn.map(|row| std::array::from_fn(|k| row[k] * scale[k]));
    let away: Turn = turn.map(|row| std::array::from_fn(|k| if scale[k] == 0.0 { 0.0 } else { row[k] / scale[k] }));
    let only = group(call, geometry, Domain::Point)?;
    // a corner moves with its point, and a face when all of its corners do
    let on = |domain: Domain| -> Result<Option<Column>> {
        let (Some(only), false) = (&only, domain == Domain::Point) else {
            return Ok(only.clone());
        };
        let (picked, cuts) = (Arc::new(only.bits(bench)?), &geometry.rows(domain).cuts);
        if domain == Domain::Corner {
            let point = geometry.build.point.clone();
            let made = Column::make_each(bench, cuts, 1, move |i, _| {
                point.block(i, |all: &[i64]| {
                    all.iter().map(|p| u8::from(picked.get(*p as u64))).collect()
                })
            });
            return made.map(Some);
        }
        let blocks = geometry.each_faces(bench, move |_, starts, points| {
            let all = starts.windows(2).map(|ends| {
                let own = &points[(ends[0] - starts[0]) as usize..(ends[1] - starts[0]) as usize];
                u8::from(own.iter().all(|p| picked.get(*p as u64)))
            });
            Ok(all.collect::<Vec<_>>())
        })?;
        Column::from_vec(bench, cuts, 1, blocks.concat()).map(Some)
    };
    let mut new = geometry.clone();
    // where the origin goes, so that a place takes one turn and one sum
    let start = plus(plus(pivot, turned(&sized, pivot), -1.0), by, 1.0);
    for part in [Domain::Point, Domain::Corner, Domain::Face] {
        let vector = |name: &str| geometry.rows(part).get(name).filter(|c| c.kind == ColumnKind::Real(3));
        let names: Vec<&str> = ["P", "N", "v"]
            .into_iter()
            .filter(|name| vector(name).is_some())
            .collect();
        if names.is_empty() {
            continue;
        }
        let only = on(part)?;
        for name in names {
            let from = [vector(name).cloned(), only.clone()].into_iter().flatten().collect();
            let is_place = name == "P" && part == Domain::Point;
            let normal = name == "N";
            if name == "P" && !is_place {
                continue;
            }
            let cuts = &geometry.rows(part).cuts;
            let made = Column::make_from(bench, cuts, 3, from, move |_, all| {
                let rows = all[0].as_chunks::<3>().0;
                let mut new = match (is_place, normal) {
                    (true, _) => all_changed(rows, |p| plus(turned(&sized, p), start, 1.0)),
                    (_, true) => all_changed(rows, |n| {
                        let n = turned(&away, n);
                        times(n, 1.0 / long(n).max(1e-300))
                    }),
                    _ => all_changed(rows, |v| turned(&turn, v)),
                };
                if let Some(only) = all.get(1) {
                    let stay = new.iter_mut().zip(rows).zip(only.iter());
                    stay.filter(|(_, only)| **only == 0.0)
                        .for_each(|((new, old), _)| *new = *old);
                }
                Ok(new.into_flattened())
            })?;
            new.rows_mut(part).set(name, made);
        }
    }
    if geometry.may_have_copies() {
        new = with_turns(call, geometry, new, only, move |turn| both(&sized, turn))?;
    }
    Ok(vec![new.into()])
}

/// `new` with the copies of `geometry` turned as `each` says, those that `only` picks. The turns of the others stay.
fn with_turns(
    call: &Call,
    geometry: &Geometry,
    mut new: Geometry,
    only: Option<Column>,
    each: impl Fn(&Turn) -> Turn + Send + Sync + Clone + 'static,
) -> Result<Geometry> {
    for (row, name) in AXES.into_iter().enumerate() {
        let (geometry, only, each) = (geometry.clone(), only.clone(), each.clone());
        let made = Column::make_each(call.bench, &new.points.cuts, 3, move |i, _| {
            let picked = only
                .as_ref()
                .map(|c| c.block(i, |all: &[u8]| all.to_vec()))
                .transpose()?;
            let copies = geometry.copies_in(i)?.into_iter().enumerate();
            let turn = |(k, copy): (usize, orrastra_geometry::copies::Copy)| {
                let moves = copy.thing.is_some() && picked.as_ref().is_none_or(|p| p[k] != 0);
                let turn = if moves { each(&copy.turn) } else { copy.turn };
                turn[row].map(|x| x as f32)
            };
            Ok(copies.flat_map(turn).collect())
        })?;
        new.points.set(name, made);
    }
    Ok(new)
}

/// What a new geometry takes when it keeps nothing of faces and curves.
pub(super) fn only_points(rows: Vec<u64>) -> Build {
    Build {
        points: Take::These(rows),
        corners: Take::These(vec![]),
        faces: Take::These(vec![]),
        point: vec![],
        start: vec![0],
        closed: vec![],
    }
}

fn repeat_needs(call: &Call) -> Result<u64> {
    let geometry = call.geometry("geometry")?;
    Ok(geometry.held_needs(0) + geometry.order_needs(domain(call, "on")))
}

/// Each point or face as many times as a value says.
fn repeat(call: &Call) -> Result<Vec<Data>> {
    let (geometry, on) = (call.geometry("geometry")?, domain(call, "on"));
    let times = call.wired("times", ValueKind::Whole);
    let times = times.unwrap_or_else(|| call.value("times").to(ValueKind::Whole));
    let mut times = worked(call, &geometry, on, &times)?.all::<i64>()?;
    times.iter_mut().for_each(|x| *x = (*x).max(0));
    if let Some(only) = only(call, &geometry, on)? {
        let only = only.all::<u8>()?;
        times.iter_mut().zip(only).for_each(|(x, only)| *x *= i64::from(only));
    }
    let starts = geometry.starts()?;
    let size = |i: usize| match on {
        Domain::Point => 1,
        _ => starts[i + 1] - starts[i],
    };
    let many: u128 = times
        .iter()
        .enumerate()
        .map(|(i, x)| *x as u128 * u128::from(size(i)))
        .sum();
    ensure!(
        many <= 1 << 40,
        "That would make {many} points or corners, too many to hold"
    );
    call.bench.needs(32 * many as u64)?;
    let each = times.iter().enumerate();
    let (rows, copy): (Vec<u64>, Vec<i64>) = each.flat_map(|(i, x)| (0..*x).map(move |k| (i as u64, k))).unzip();
    let mut new = if on == Domain::Point {
        geometry.rebuilt(call.bench, only_points(rows))?
    } else {
        // every new face gets points of its own
        let held = geometry.held(call.bench)?;
        let (mut points, mut corners, mut point, mut start) = (vec![], vec![], vec![], vec![0]);
        for face in &rows {
            let mut own = held.points(*face as usize).to_vec();
            own.sort_unstable();
            own.dedup();
            for corner in held.face(*face as usize) {
                let at = own.binary_search(&held.point[corner]).expect("one of them");
                corners.push(corner as u64);
                point.push((points.len() + at) as u64);
            }
            points.extend(own.into_iter().map(|p| p as u64));
            start.push(corners.len() as u64);
        }
        let closed = rows.iter().map(|face| held.closed[*face as usize]).collect();
        let build = Build {
            points: Take::These(points),
            corners: Take::These(corners),
            faces: Take::These(rows),
            point,
            start,
            closed,
        };
        geometry.rebuilt(call.bench, build)?
    };
    let copy = Column::from_vec(call.bench, &new.rows(on).cuts, 1, copy)?;
    new.rows_mut(on).set("copy", copy);
    let number = Formula::attribute("copy", ValueKind::Whole, [0.0; 3]);
    Ok(vec![new.into(), Data::Value(number)])
}

/// For each point the lowest number of those it becomes one with.
struct Joined(Vec<usize>);

impl Joined {
    fn new(points: usize) -> Joined {
        Joined((0..points).collect())
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }

    fn all(mut self) -> Vec<usize> {
        (0..self.0.len()).map(|i| self.root(i)).collect()
    }
}

/// Points that are close become one with the first of them: a point that nobody took yet takes all after it that are no farther
/// than `reach`. With `chain`, those near one of them too, and so on. `rows` are the points that take part.
pub(super) fn close(bench: &Bench, held: &Held, rows: &[u64], reach: f64, chain: bool) -> Result<Vec<usize>> {
    const PART: usize = 4096;
    const PARTS: usize = 256;
    let rows: Arc<Vec<usize>> = Arc::new(rows.iter().map(|row| *row as usize).collect());
    let place: Arc<Vec<Vector>> = Arc::new(rows.iter().map(|row| held.place[*row]).collect());
    let points = Arc::new(Points::new(place.to_vec(), &|| bench.job.check())?);
    let mut to = Joined::new(held.place.len());
    // what is near is found for many at once, but who takes whom goes by their order
    for first in (0..rows.len()).step_by(PART * PARTS) {
        let (points, place) = (points.clone(), place.clone());
        let parts = (rows.len() - first).div_ceil(PART).min(PARTS);
        let near = bench.job.share(parts, move |part| {
            let from = first + part * PART;
            let mut all = vec![];
            for i in from..(from + PART).min(place.len()) {
                points.within(place[i], reach, |j| {
                    if j > i {
                        all.push((i, j));
                    }
                });
            }
            Ok(all)
        })?;
        for (i, j) in near.into_iter().flatten() {
            let (i, j) = (rows[i], rows[j]);
            if chain {
                to.join(i, j);
            } else if to.0[i] == i && to.0[j] == j {
                to.0[j] = i;
            }
        }
    }
    Ok(to.all())
}

/// Points with the same number in `to` as one, in their middle. Faces and curves that shrink to nothing go.
pub(super) fn as_one(bench: &Bench, geometry: &Geometry, held: &Held, to: &[usize]) -> Result<Geometry> {
    let mut new = vec![0; to.len()];
    let mut first: Vec<u64> = vec![];
    for (i, root) in to.iter().enumerate() {
        if *root == i {
            new[i] = first.len();
            first.push(i as u64);
        } else {
            new[i] = new[*root];
        }
    }
    if first.len() == to.len() {
        return Ok(geometry.clone());
    }
    let (mut corners, mut faces, mut start) = (vec![], vec![], vec![0]);
    for face in 0..held.faces() {
        let (own, closed) = (held.face(face), held.closed[face]);
        let point = |corner: usize| new[held.point[corner]];
        let before = corners.len();
        for corner in own.clone() {
            let last = corner + 1 == own.end;
            let next = if last { own.start } else { corner + 1 };
            if point(corner) != point(next) || last && !closed {
                corners.push(corner as u64);
            }
        }
        if corners.len() - before >= if closed { 3 } else { 2 } {
            faces.push(face as u64);
            start.push(corners.len() as u64);
        } else {
            corners.truncate(before);
        }
    }
    let build = Build {
        points: Take::These(first.clone()),
        point: corners.iter().map(|c| new[held.point[*c as usize]] as u64).collect(),
        closed: faces.iter().map(|f| held.closed[*f as usize]).collect(),
        corners: Take::These(corners),
        faces: Take::These(faces),
        start,
    };
    let mut made = geometry.rebuilt(bench, build)?;
    let mut many = vec![0u32; first.len()];
    new.iter().for_each(|i| many[*i] += 1);
    for (name, column) in &geometry.points.attributes {
        let ColumnKind::Real(size) = column.kind else { continue };
        let mut sums = vec![0f64; first.len() * size];
        for (row, to) in column.all::<f32>()?.chunks_exact(size).zip(&new) {
            (0..size).for_each(|k| sums[to * size + k] += f64::from(row[k]));
        }
        let mean = |(i, x): (usize, &f64)| (x / f64::from(many[i / size])) as f32;
        let mean = sums.iter().enumerate().map(mean).collect();
        let mean = Column::from_vec(bench, &made.points.cuts, size, mean)?;
        made.points.set(name, mean);
    }
    for (name, column) in &geometry.points.groups {
        let mut any = vec![0u8; first.len()];
        column.all::<u8>()?.iter().zip(&new).for_each(|(x, to)| any[*to] |= x);
        let any = Column::from_vec(bench, &made.points.cuts, 1, any)?;
        made.points.set_group(name, any);
    }
    Ok(made)
}

fn join(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let picked = only_bits(call, &geometry, Domain::Point)?;
    let held = geometry.held(call.bench)?;
    let rows = picked.rows(0..picked.many());
    let reach = call.number("distance");
    let to = match call.word("by") {
        "number" => {
            let of = call.wired("group", ValueKind::Whole);
            let of = of.unwrap_or_else(|| call.value("group").to(ValueKind::Whole));
            let of = worked(call, &geometry, Domain::Point, &of)?.all::<i64>()?;
            let mut first = std::collections::HashMap::new();
            let mut to = Joined::new(of.len());
            for row in rows {
                to.0[row as usize] = *first.entry(of[row as usize]).or_insert(row as usize);
            }
            to.0
        }
        "along edges" => {
            let mut to = Joined::new(held.place.len());
            for [a, b] in held.edges().ends {
                let way = less(held.place[a], held.place[b]);
                if picked.get(a as u64) && picked.get(b as u64) && long(way) <= reach {
                    to.join(a, b);
                }
            }
            to.all()
        }
        _ => close(call.bench, &held, &rows, reach, false)?,
    };
    Ok(vec![as_one(call.bench, &geometry, &held, &to)?.into()])
}

fn normals_need(call: &Call) -> Result<u64> {
    let needs = |id: &str| Ok(call.geometries(id).next().map_or(0, |g| g.held_needs(16)));
    needs("geometry").and_then(|a: u64| Ok(a + needs("from")?))
}

/// `v` with a length of 1, or `other` when it has none.
fn unit_or(v: Vector, other: Vector) -> Vector {
    let far = long(v);
    if far > 1e-12 { times(v, 1.0 / far) } else { other }
}

/// Changes which way points face, and so how light falls on them, but not their shape.
fn normals(call: &Call) -> Result<Vec<Data>> {
    let Some(_) = call.geometries("geometry").next() else {
        return Ok(vec![Geometry::empty().into()]);
    };
    let geometry = call.geometry("geometry")?;
    if geometry.points.many() == 0 {
        return Ok(vec![geometry.into_owned().into()]);
    }
    let bench = call.bench;
    let vectors = |geometry: &Geometry, name: &str, none: Vector| -> Result<Vec<Vector>> {
        let Some(column) = geometry.seen_from(bench, Domain::Point, name)? else {
            return Ok(vec![none; geometry.points.many() as usize]);
        };
        let all = column.all_reals()?;
        Ok(all.as_chunks::<3>().0.iter().map(|v| v.map(f64::from)).collect())
    };
    let up = [0.0, 0.0, 1.0];
    let (place, was) = (vectors(&geometry, "P", up)?, vectors(&geometry, "N", up)?);
    let new: Vec<Vector> = match call.word("how") {
        "round" => {
            let [low, high] = geometry
                .bounds(bench)?
                .expect("there are points")
                .map(|p| p.map(f64::from));
            let center = call.numbers::<3>("centre");
            let half: Vector = std::array::from_fn(|k| (0.5 * (high[k] - low[k])).max(1e-9));
            let one = |p: &Vector| {
                std::array::from_fn(|k| (p[k] - 0.5 * (low[k] + high[k]) - center[k]) / (half[k] * half[k]))
            };
            place.iter().map(one).collect()
        }
        "flat" => vec![call.numbers("way"); place.len()],
        "copy" => {
            let other = match call.geometries("from").next() {
                Some(_) => call.geometry("from")?,
                None => bail!("Wire the geometry to copy from into from"),
            };
            ensure!(other.points.many() > 0, "Wire the geometry to copy from into from");
            let n = vectors(&other, "N", up)?;
            let near = Points::new(vectors(&other, "P", up)?, &|| bench.job.check())?;
            let (all, parts) = (Arc::new(place.clone()), place.len().div_ceil(4096));
            let blocks = bench.job.share(parts, move |part| {
                let mix = |p: &Vector| {
                    let near = near.nearest(*p, 4).into_iter();
                    near.fold([0.0; 3], |sum, (far, i)| {
                        plus(sum, n[i], 1.0 / far.sqrt().max(1e-9).powi(2))
                    })
                };
                Ok(all[part * 4096..].iter().take(4096).map(mix).collect::<Vec<_>>())
            })?;
            blocks.concat()
        }
        _ => evened(&geometry, bench, &was, call.number("passes") as usize)?,
    };
    let share = match call.wired("where", ValueKind::Number) {
        Some(share) => worked(call, &geometry, Domain::Point, &share)?.all::<f32>()?,
        None => vec![1.0; place.len()],
    };
    let amount = call.number("amount");
    let mixed = was.iter().zip(&new).zip(share).flat_map(|((was, new), share)| {
        let k = amount * f64::from(share.clamp(0.0, 1.0));
        let mix = plus(times(*was, 1.0 - k), unit_or(*new, *was), k);
        unit_or(mix, *was).map(|x| x as f32)
    });
    let mixed = Column::from_vec(bench, &geometry.points.cuts, 3, mixed.collect())?;
    let mut made = geometry.into_owned();
    made.corners.remove("N");
    made.faces.remove("N");
    made.points.set("N", mixed);
    Ok(vec![made.into()])
}

/// Each normal as the middle of its own and those of the points beside it, so many times.
fn evened(geometry: &Geometry, bench: &Bench, normals: &[Vector], passes: usize) -> Result<Vec<Vector>> {
    let held = geometry.held(bench)?;
    let mut sides: Vec<[usize; 2]> = vec![];
    for face in 0..held.faces() {
        // here the end of a curve is beside its start too
        let points = held.points(face);
        for (k, a) in points.iter().enumerate() {
            let b = points[(k + 1) % points.len()];
            sides.push([*a, b]);
            sides.push([b, *a]);
        }
    }
    sides.sort_unstable();
    sides.dedup();
    let mut now = normals.to_vec();
    for _ in 0..passes {
        bench.job.check()?;
        let mut sums = now.clone();
        for [a, b] in &sides {
            sums[*a] = plus(sums[*a], now[*b], 1.0);
        }
        now = sums.iter().zip(&now).map(|(sum, was)| unit_or(*sum, *was)).collect();
    }
    Ok(now)
}

fn sort_needs(call: &Call) -> Result<u64> {
    let (geometry, domain) = (call.with_copies("geometry")?, domain(call, "on"));
    Ok(geometry.order_needs(domain) + 24 * geometry.rows(domain).many())
}

/// Points or faces in the order of a value, those with a lower group first. What `where` leaves out keeps its place. The
/// pattern for a node that needs all of its input at once.
fn sort(call: &Call) -> Result<Vec<Data>> {
    let (geometry, domain) = (call.with_copies("geometry")?, domain(call, "on"));
    let by = call.wired("by", ValueKind::Number).unwrap_or_else(Formula::index);
    let group = call.value("group").to(ValueKind::Whole);
    let only = call.wired("where", ValueKind::Yes);
    let only = only.unwrap_or_else(|| Formula::number(1.0).to(ValueKind::Yes));
    let read = [("by", by.to(ValueKind::Number)), ("group", group), ("where", only)];
    let read = geometry.set(call.bench, domain, &read, None)?;
    let read = |name| read.rows(domain).get(name).expect("just set");
    let (mut weight, group, only) = (
        read("by").all::<f32>()?,
        read("group").all::<i64>()?,
        read("where").all::<i64>()?,
    );
    if call.on("down") {
        weight.iter_mut().for_each(|x| *x = -*x);
    }
    let rows: Vec<u64> = (0..weight.len() as u64).filter(|i| only[*i as usize] != 0).collect();
    let before = Arc::new((weight, group));
    let order = in_order(call.bench, rows.clone(), move |a, b| {
        let [a, b] = [a, b].map(|i| *i as usize);
        let (weight, group) = &*before;
        let weights = weight[a].partial_cmp(&weight[b]).unwrap_or(Ordering::Equal); // so 0 and -0 are the same
        group[a].cmp(&group[b]).then(weights).then(a.cmp(&b))
    })?;
    let mut from: Vec<u64> = (0..only.len() as u64).collect();
    rows.iter().zip(order).for_each(|(at, was)| from[*at as usize] = was);
    Ok(vec![geometry.in_order(call.bench, domain, from)?.into()])
}

/// Sorts on all threads that are free, in pieces so small that it can stop at any time.
fn in_order(
    bench: &Bench,
    all: Vec<u64>,
    order: impl Fn(&u64, &u64) -> Ordering + Send + Sync + Clone + 'static,
) -> Result<Vec<u64>> {
    const PIECE: usize = 1 << 16;
    let (many, all, by) = (all.len().div_ceil(PIECE), Arc::new(all), order.clone());
    let mut runs = bench.job.share(many, move |i| {
        let mut run = all[i * PIECE..((i + 1) * PIECE).min(all.len())].to_vec();
        run.sort_unstable_by(&by);
        Ok(run)
    })?;
    while runs.len() > 1 {
        let (two, by, job) = (Arc::new(runs), order.clone(), bench.job.clone());
        runs = bench.job.share(two.len().div_ceil(2), move |i| {
            let (a, b) = (&two[2 * i], two.get(2 * i + 1).map_or(&[][..], |b| b));
            let (mut x, mut y) = (0, 0);
            let mut run = Vec::with_capacity(a.len() + b.len());
            while x < a.len() || y < b.len() {
                if run.len() % PIECE == 0 {
                    job.check()?;
                }
                if y == b.len() || x < a.len() && by(&a[x], &b[y]).is_le() {
                    run.push(a[x]);
                    x += 1;
                } else {
                    run.push(b[y]);
                    y += 1;
                }
            }
            Ok(run)
        })?;
    }
    Ok(runs.pop().unwrap_or_default())
}
