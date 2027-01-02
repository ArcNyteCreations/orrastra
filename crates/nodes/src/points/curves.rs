// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that make curves or change them.

use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_geometry::vector::{Vector, cross, dot, less, long, plus, times, unit};
use orrastra_geometry::{
    Between, Bits, Build, Column, ColumnKind, Cuts, Domain, Faces, Formula, Geometry, Held, Here, Lines, Rows, Take,
    ValueKind,
};

use super::code;
use super::make::with_quads;
use crate::{Call, Data, NodeCode, Sort};

pub(super) const CODES: &[NodeCode] = &[
    code("curve_fillet", Sort::Whole(needs), fillet),
    code("curve_from_edges", Sort::Whole(needs), from_edges),
    code("curve_make", Sort::Whole(needs), make),
    code("curve_normal", Sort::Whole(needs), normal),
    code("curve_radius", Sort::Whole(needs), radius),
    code("curve_resample", Sort::Whole(needs), resample),
    code("curve_reverse", Sort::Whole(needs), reverse),
    code("curve_to_points", Sort::Whole(needs), to_points),
    code("curve_trim", Sort::Whole(needs), trim),
    code("curve_tube", Sort::Whole(needs), tube),
    code("edge_paths_curves", Sort::Whole(needs), paths),
];

/// How thick a curve or a ball is at a point, in meters.
const RADIUS: &str = "radius";

fn needs(call: &Call) -> Result<u64> {
    let one = call.geometries("geometry").next();
    Ok(one.map_or(0, |g| g.held_needs(16)))
}

/// Curves whose points come one after the other: this many in each.
fn strung(points: Vec<u64>, sizes: &[usize]) -> Build {
    let many = points.len() as u64;
    Build {
        points: Take::These(points),
        corners: Take::These(vec![]),
        faces: Take::These(vec![]),
        point: (0..many).collect(),
        start: starts(sizes),
        closed: vec![false; sizes.len()],
    }
}

fn starts(sizes: &[usize]) -> Vec<u64> {
    let mut start = vec![0];
    start.extend(sizes.iter().scan(0, |sum, size| {
        *sum += *size as u64;
        Some(*sum)
    }));
    start
}

/// Through all points in their order, or a curve for each number of a group, in the order of a value.
fn make(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let here = Here::new(&geometry, call.bench, Domain::Point);
    let group = call.wired("group", ValueKind::Whole);
    let group = group.unwrap_or_else(|| call.value("group").to(ValueKind::Whole));
    let group = here.whole(&group)?;
    let by = match call.wired("by", ValueKind::Number) {
        Some(by) => Some(here.read(&by)?),
        None => None,
    };
    let only = here.mask(call.wired("where", ValueKind::Yes).as_ref())?;
    let picked = |row: &u64| only.as_ref().is_none_or(|only| only[*row as usize]);
    let mut rows: Vec<u64> = (0..geometry.points.many()).filter(picked).collect();
    rows.sort_by(|a, b| {
        let (a, b) = (*a as usize, *b as usize);
        let by = by
            .as_ref()
            .map_or(std::cmp::Ordering::Equal, |by| by[a].total_cmp(&by[b]));
        group[a].cmp(&group[b]).then(by)
    });
    let same = rows.chunk_by(|a, b| group[*a as usize] == group[*b as usize]);
    let mut sizes: Vec<usize> = same.map(<[u64]>::len).collect();
    let mut build = strung(rows, &sizes);
    if call.on("loop") {
        let mut first = 0;
        build.point.clear();
        for size in &mut sizes {
            build.point.extend((first..first + *size as u64).chain([first]));
            first += *size as u64;
            *size += 1;
        }
        build.start = starts(&sizes);
    }
    Ok(vec![geometry.rebuilt(call.bench, build)?.into()])
}

/// Edges joined end to end into curves that stop where not exactly two meet: the points, and how many in each. A loop ends on the
/// point it starts from.
fn chains(edges: &[[usize; 2]], points: usize) -> (Vec<usize>, Vec<usize>) {
    // the edges at each point, first those that begin there
    let mut start = vec![0usize; points + 1];
    edges.iter().flatten().for_each(|p| start[p + 1] += 1);
    (0..points).for_each(|p| start[p + 1] += start[p]);
    let (mut next, mut there) = (start.clone(), vec![0usize; 2 * edges.len()]);
    for end in 0..2 {
        for (k, edge) in edges.iter().enumerate() {
            there[next[edge[end]]] = k;
            next[edge[end]] += 1;
        }
    }
    let at = |p: usize| &there[start[p]..start[p + 1]];
    let (mut line, mut sizes, mut used) = (vec![], vec![], vec![false; edges.len()]);
    let mut walk = |mut p: usize, mut k: usize, used: &mut Vec<bool>| {
        let before = line.len();
        line.push(p);
        loop {
            used[k] = true;
            let [a, b] = edges[k];
            p = if a == p { b } else { a };
            line.push(p);
            let [i, j] = at(p) else { break };
            k = if used[*i] { *j } else { *i };
            if used[k] {
                break;
            }
        }
        sizes.push(line.len() - before);
    };
    for p in (0..points).filter(|p| at(*p).len() != 2) {
        for k in at(p) {
            if !used[*k] {
                walk(p, *k, &mut used);
            }
        }
    }
    for k in 0..edges.len() {
        if !used[k] {
            walk(edges[k][0], k, &mut used);
        }
    }
    (line, sizes)
}

/// The edges of a mesh as curves. `where` chooses by points: both ends have to be in it.
fn from_edges(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let held = geometry.held(call.bench)?;
    let only = call.wired("where", ValueKind::Yes);
    let mask = |on| Here::new(&geometry, call.bench, on).mask(only.as_ref());
    let how = call.word("edges");
    let (line, sizes) = if how == "around faces" {
        let only = mask(Domain::Face)?;
        let (mut line, mut sizes) = (vec![], vec![]);
        for face in 0..held.faces() {
            let points = held.points(face);
            if held.closed[face] && !points.is_empty() && only.as_ref().is_none_or(|only| only[face]) {
                line.extend(points.iter().chain(points.first()));
                sizes.push(points.len() + 1);
            }
        }
        (line, sizes)
    } else {
        let edges = held.edges();
        let (mut faces, most) = (vec![vec![]; edges.ends.len()], call.number("angle"));
        for [edge, face] in &edges.sides {
            if held.closed[*face] && how != "all" {
                faces[*edge].push(*face);
            }
        }
        let normal = |face: usize| unit(held.normal(face), [0.0, 0.0, 1.0]);
        let fits = |faces: &[usize]| match how {
            "all" => true,
            "borders" => faces.len() == 1,
            _ => {
                let angle = match faces {
                    [a, b] => dot(normal(*a), normal(*b)).clamp(-1.0, 1.0).acos(),
                    _ => 0.0,
                };
                angle.to_degrees() > most
            }
        };
        let only = mask(Domain::Point)?;
        let both = |ends: &[usize; 2]| only.as_ref().is_none_or(|only| ends.iter().all(|p| only[*p]));
        let ends = edges.ends.iter().zip(&faces);
        let ends = ends.filter(|(ends, faces)| fits(faces) && both(ends));
        let ends: Vec<[usize; 2]> = ends.map(|(ends, _)| *ends).collect();
        chains(&ends, held.place.len())
    };
    let mut used = vec![false; held.place.len()];
    line.iter().for_each(|p| used[*p] = true);
    let used = Bits::of(used);
    let mut build = strung(used.rows(0..used.many()), &sizes);
    build.point = line.iter().map(|p| used.before(*p as u64)).collect();
    Ok(vec![geometry.rebuilt(call.bench, build)?.into()])
}

/// The ways of Shortest Edge Paths as curves, one from each start point.
fn paths(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let here = Here::new(&geometry, call.bench, Domain::Point);
    let next = call.wired("next", ValueKind::Whole);
    let next = here.whole(&next.unwrap_or_else(|| call.value("next").to(ValueKind::Whole)))?;
    let only = here.mask(call.wired("start", ValueKind::Yes).as_ref())?;
    let (mut points, mut sizes, mut known) = (vec![], vec![], 1 << 16);
    for start in 0..next.len() {
        if only.as_ref().is_some_and(|only| !only[start]) {
            continue;
        }
        let (first, mut now) = (points.len(), start);
        points.push(now as u64);
        while let Ok(then) = usize::try_from(next[now]) {
            // a way that goes round for ever ends when it was at every point
            if then >= next.len() || then == now || points.len() - first > next.len() {
                break;
            }
            now = then;
            points.push(now as u64);
        }
        match points.len() - first {
            1 => _ = points.pop(),
            many => sizes.push(many),
        }
        if points.len() >= known {
            known = 2 * points.len();
            call.bench.needs(80 * known as u64)?;
        }
    }
    Ok(vec![geometry.rebuilt(call.bench, strung(points, &sizes))?.into()])
}

/// Takes corners of the old geometry for the new ones, which stay on their points.
fn with_corners(held: &Held, corners: Vec<u64>, sizes: &[usize], closed: Vec<bool>) -> Build {
    Build {
        points: Take::All,
        point: corners.iter().map(|c| held.point[*c as usize] as u64).collect(),
        corners: Take::These(corners),
        faces: Take::All,
        start: starts(sizes),
        closed,
    }
}

/// Turns curves round, so that they run the other way.
fn reverse(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let only = Here::new(&geometry, call.bench, Domain::Face).mask(call.wired("where", ValueKind::Yes).as_ref())?;
    let (start, point) = (geometry.starts()?, geometry.build.point.all::<i64>()?);
    let mut corners = Vec::with_capacity(point.len());
    for (face, ends) in start.windows(2).enumerate() {
        match only.as_ref().is_none_or(|only| only[face]) {
            true => corners.extend((ends[0]..ends[1]).rev()),
            false => corners.extend(ends[0]..ends[1]),
        }
    }
    let build = Build {
        points: Take::All,
        point: corners.iter().map(|c| point[*c as usize] as u64).collect(),
        corners: Take::These(corners),
        faces: Take::All,
        start,
        closed: geometry.build.closed.all::<u8>()?.into_iter().map(|c| c != 0).collect(),
    };
    Ok(vec![geometry.rebuilt(call.bench, build)?.into()])
}

/// Rounds the corners of curves and flat faces. Each becomes an arc that touches both its sides.
fn fillet(call: &Call) -> Result<Vec<Data>> {
    let mut geometry = call.geometry("geometry")?.into_owned();
    let mut held = geometry.held(call.bench)?;
    let loops: Vec<bool> = (0..held.faces()).map(|i| held.meets(i)).collect();
    if loops.contains(&true) {
        // as closed shapes, and open again in the end
        let (mut corners, mut sizes) = (vec![], vec![]);
        for (face, round) in loops.iter().enumerate() {
            let own = held.face(face);
            let own = own.start..own.end - usize::from(*round);
            sizes.push(own.len());
            corners.extend(own.map(|c| c as u64));
        }
        let closed = held.closed.iter().zip(&loops).map(|(a, b)| *a || *b).collect();
        let build = with_corners(&held, corners, &sizes, closed);
        geometry = geometry.rebuilt(call.bench, build)?;
        held = geometry.held(call.bench)?;
    }
    let radius = Here::new(&geometry, call.bench, Domain::Corner).read(&call.value("radius"))?;
    let (count, limit) = (call.number("count") as usize, call.on("limit"));
    call.bench.needs(100 * held.point.len() as u64 * (count as u64 + 1))?;
    let (mut from, mut place, mut sizes) = (vec![], vec![], vec![]);
    let mut point = vec![];
    for (face, open) in loops.iter().enumerate() {
        let (first, begin) = (held.face(face).start, from.len());
        round_corners(&held, face, (&radius, count, limit), |k, p| {
            from.push((first + k) as u64);
            place.extend(p.map(|x| x as f32));
        });
        point.extend(begin as u64..from.len() as u64);
        if *open && from.len() > begin {
            point.push(begin as u64);
        }
        sizes.push(point.len() - sizes.iter().sum::<usize>());
    }
    let mut used = vec![true; held.place.len()];
    held.point.iter().for_each(|p| used[*p] = false);
    let mut corners = from.clone();
    if loops.contains(&true) {
        // the corner that closes a curve again is as the one it starts with
        corners = point.iter().map(|p| from[*p as usize]).collect();
    }
    let build = Build {
        points: Take::These(from.iter().map(|c| held.point[*c as usize] as u64).collect()),
        corners: Take::These(corners),
        faces: Take::All,
        point,
        start: starts(&sizes),
        closed: held.closed.iter().zip(&loops).map(|(a, b)| *a && !b).collect(),
    };
    let mut made = geometry.rebuilt(call.bench, build)?;
    made.points
        .set("P", Column::from_vec(call.bench, &made.points.cuts, 3, place)?);
    if used.contains(&true) {
        let loose = geometry.kept(call.bench, Domain::Point, Bits::of(used))?;
        made = Geometry::joined(call.bench, &[made, loose])?;
    }
    Ok(vec![made.into()])
}

/// The corners of a face or curve with those between two sides made round: `with` gets the corner each new one comes from, and its
/// place.
fn round_corners(
    held: &Held,
    face: usize,
    (radius, count, limit): (&[f32], usize, bool),
    mut with: impl FnMut(usize, Vector),
) {
    struct Corner {
        /// The directions to the corner before and the one behind, and how far they are.
        ways: [Vector; 2],
        far: [f64; 2],
        turn: f64,
        tan: f64,
        /// How far from the corner the arc begins.
        cut: f64,
    }
    let (points, closed) = (held.points(face), held.closed[face]);
    let many = points.len();
    let place = |k: usize| held.place[points[k]];
    let first = held.face(face).start;
    let corner = |k: usize| {
        let ways = [(k + many - 1) % many, (k + 1) % many].map(|to| less(place(to), place(k)));
        let far = ways.map(long);
        let inner = (closed || (k > 0 && k + 1 < many)) && far[0] > 0.0 && far[1] > 0.0;
        let ways = [0, 1].map(|i| times(ways[i], 1.0 / far[i].max(1e-30)));
        let turn = std::f64::consts::PI - dot(ways[0], ways[1]).clamp(-1.0, 1.0).acos();
        let tan = (turn.min(std::f64::consts::PI - 1e-6) / 2.0).tan();
        let radius = f64::from(radius[first + k]).max(0.0);
        Corner {
            ways,
            far,
            turn,
            tan,
            cut: if inner { radius * tan } else { 0.0 },
        }
    };
    let corners: Vec<Corner> = (0..many).map(corner).collect();
    for (k, corner) in corners.iter().enumerate() {
        let mut cut = corner.cut;
        if limit {
            // neighbours share a side: both shrink by the same part
            let share = |side: f64, other: usize| {
                let both = cut + corners[other].cut;
                if both > side { side / both.max(1e-30) } else { 1.0 }
            };
            cut *= share(corner.far[0], (k + many - 1) % many).min(share(corner.far[1], (k + 1) % many));
        }
        if cut <= 1e-12 || corner.turn <= 1e-6 {
            with(k, place(k));
            continue;
        }
        // round the center from the first touching place to the second
        let radius = if corner.tan > 1e-9 { cut / corner.tan } else { 0.0 };
        let [a, b] = corner.ways;
        let middle = plus(a, b, 1.0);
        let middle = times(middle, 1.0 / long(middle).max(1e-30));
        let center = plus(place(k), middle, radius / (corner.turn / 2.0).cos().max(1e-9));
        let along = plus(b, middle, -dot(b, middle));
        let along = times(along, 1.0 / long(along).max(1e-30));
        for i in 0..=count {
            let (sin, cos) = ((i as f64 / count as f64 - 0.5) * corner.turn).sin_cos();
            with(k, plus(plus(center, middle, -cos * radius), along, sin * radius));
        }
    }
}

/// What comes in, with its curves as lines. None when it has no points at all, as a trimmed curve that has not begun to grow.
fn curves<'a>(call: &'a Call) -> Result<(std::borrow::Cow<'a, Geometry>, Option<Lines>)> {
    let geometry = call.geometry("geometry")?;
    if geometry.points.many() == 0 {
        return Ok((geometry, None));
    }
    ensure!(
        geometry.faces.many() > 0,
        "It needs curves: Curve Shape, Line, or Mesh to Curve"
    );
    let lines = geometry.held(call.bench)?.lines();
    Ok((geometry, Some(lines)))
}

/// Points on lines, each this far along one. They have what the points there have, numbers mixed and the rest from the nearer
/// one, and `tangent` and `u`, how far along they are from 0 to 1.
fn sampled(call: &Call, geometry: &Geometry, lines: &Lines, places: &[(usize, f64)]) -> Result<Rows> {
    let bench = call.bench;
    bench.needs(80 * places.len() as u64)?;
    let mut rows = Rows::new(Cuts::even(places.len() as u64));
    let at: Arc<Vec<Between>> = Arc::new(places.iter().map(|(line, far)| lines.at(*line, *far)).collect());
    let points = |i: usize| lines.point[i] as u64;
    let near: Arc<Vec<u64>> = Arc::new(at.iter().map(|at| points(at.near())).collect());
    let ends: Arc<Vec<[u64; 2]>> = Arc::new(at.iter().map(|at| [points(at.from), points(at.to)]).collect());
    for (name, column) in &geometry.points.attributes {
        let ColumnKind::Real(size) = column.kind else {
            rows.set(name, column.picked(bench, &rows.cuts, &near)?);
            continue;
        };
        let (all, at, ends) = (column.all::<f32>()?, at.clone(), ends.clone());
        let mixed = Column::make(bench, &rows.cuts, size, move |rows| {
            let mix = |row: u64| {
                let (row, all) = (row as usize, &all);
                let (share, [a, b]) = (at[row].share, ends[row].map(|p| p as usize * size));
                (0..size).map(move |k| (f64::from(all[a + k]) * (1.0 - share) + f64::from(all[b + k]) * share) as f32)
            };
            Ok(rows.flat_map(mix).collect())
        })?;
        rows.set(name, mixed);
    }
    let tangent = at.iter().flat_map(|at| {
        let way = less(lines.place[at.to], lines.place[at.from]);
        way.map(|x| (x / long(way).max(1e-12)) as f32)
    });
    rows.set("tangent", Column::from_vec(bench, &rows.cuts, 3, tangent.collect())?);
    let u = places.iter().map(|(line, far)| match lines.length(*line) {
        length if length > 0.0 => (far / length) as f32,
        _ => 0.0,
    });
    rows.set("u", Column::from_vec(bench, &rows.cuts, 1, u.collect::<Vec<f32>>())?);
    Ok(rows)
}

/// Curves of so many points each, which are all of `points`. `of`: what the curves were, which had one effect of its own that
/// stays behind.
fn strings(call: &Call, points: Rows, sizes: &[usize], of: &Rows) -> Result<Geometry> {
    let (bench, cuts) = (call.bench, points.cuts.clone());
    let mut start: Vec<i64> = starts(sizes).into_iter().map(|s| s as i64).collect();
    start.pop();
    let as_before = of.many() == sizes.len() as u64;
    let faces = if as_before {
        of.cuts.clone()
    } else {
        Cuts::even(sizes.len() as u64)
    };
    let build = Faces {
        point: Column::make(bench, &cuts, 1, |rows| Ok(rows.map(|row| row as i64).collect()))?,
        start: Column::from_vec(bench, &faces, 1, start)?,
        closed: Column::from_vec(bench, &faces, 1, vec![0u8; sizes.len()])?,
    };
    let mut made = Geometry::empty();
    made.points = points;
    made = made.with_faces(build, cuts, faces);
    if as_before {
        made.faces = of.clone();
        made.faces.groups.clear();
        made.faces.remove("effect");
    }
    Ok(made)
}

/// Evenly spaced points along each curve.
fn resample(call: &Call) -> Result<Vec<Data>> {
    let (geometry, lines) = curves(call)?;
    let Some(lines) = lines else {
        return Ok(vec![geometry.into_owned().into()]);
    };
    let count = call.number("count") as usize;
    let spacing = call.number("spacing");
    let by_count = call.word("by") == "count";
    let many = |line: usize| match by_count {
        true => count,
        false => ((lines.length(line) / spacing).ceil() as usize + 1).max(2),
    };
    let sizes: Vec<usize> = (0..lines.many()).map(many).collect();
    let all = sizes.iter().fold(0u64, |sum, size| sum.saturating_add(*size as u64));
    call.bench.needs(all.saturating_mul(100))?;
    let mut places = Vec::with_capacity(all as usize);
    for (line, size) in sizes.iter().enumerate() {
        let length = lines.length(line);
        places.extend((0..*size).map(|k| (line, length * k as f64 / (size - 1) as f64)));
    }
    let points = sampled(call, &geometry, &lines, &places)?;
    Ok(vec![strings(call, points, &sizes, &geometry.faces)?.into()])
}

/// A part of each curve, from and to a share of its length.
fn trim(call: &Call) -> Result<Vec<Data>> {
    let (geometry, lines) = curves(call)?;
    let Some(lines) = lines else {
        return Ok(vec![geometry.into_owned().into()]);
    };
    let (a, b) = (call.number("start"), call.number("end"));
    let (a, b) = (a.min(b), a.max(b));
    if b - a < 1e-9 {
        return Ok(vec![Geometry::empty().into()]);
    }
    let (mut places, mut sizes) = (vec![], vec![]);
    for line in 0..lines.many() {
        let (length, before) = (lines.length(line), places.len());
        let whole = if length > 0.0 { length } else { 1.0 };
        places.push((line, a * length));
        let inside = lines.along[lines.steps(line)].iter();
        let inside = inside.filter(|s| (a + 1e-9..b - 1e-9).contains(&(**s / whole)) && **s / whole > a + 1e-9);
        places.extend(inside.map(|s| (line, *s)));
        places.push((line, b * length));
        sizes.push(places.len() - before);
    }
    let points = sampled(call, &geometry, &lines, &places)?;
    Ok(vec![strings(call, points, &sizes, &geometry.faces)?.into()])
}

/// The points of curves without the curves.
fn to_points(call: &Call) -> Result<Vec<Data>> {
    let (geometry, lines) = curves(call)?;
    let Some(lines) = lines else {
        return Ok(vec![geometry.into_owned().into()]);
    };
    let steps = |line: usize| lines.along[lines.steps(line)].iter().map(move |s| (line, *s));
    let places: Vec<(usize, f64)> = (0..lines.many()).flat_map(steps).collect();
    let mut made = Geometry::empty();
    made.points = sampled(call, &geometry, &lines, &places)?;
    Ok(vec![made.into()])
}

/// A direction square to `t`, that lies level.
fn level(t: Vector) -> Vector {
    let side = [t[1], -t[0], 0.0];
    let size = long(side);
    if size > 1e-6 {
        times(side, 1.0 / size)
    } else {
        [1.0, 0.0, 0.0]
    }
}

/// `v` turned round `axis`, which is as long as 1.
fn spun(v: Vector, axis: Vector, (sin, cos): (f64, f64)) -> Vector {
    let round = plus(times(v, cos), cross(axis, v), sin);
    plus(round, axis, dot(axis, v) * (1.0 - cos))
}

/// Which way a line runs at each step, the mean of what comes before and behind, each as long as 1.
pub(crate) fn directions(lines: &Lines, line: usize) -> Vec<Vector> {
    let steps = lines.steps(line);
    let short = |v: Vector| times(v, 1.0 / long(v).max(1e-30));
    let place = &lines.place[steps.clone()];
    let each: Vec<Vector> = place.windows(2).map(|p| short(less(p[1], p[0]))).collect();
    let (many, round) = (steps.len(), lines.round[line]);
    let direction = |k: usize| {
        let none = [0.0; 3];
        let last = each.last().copied().unwrap_or(none);
        let before = match k {
            0 if round => last,
            0 => none,
            _ => each[k - 1],
        };
        let behind = match k + 1 < many {
            true => each[k],
            false if round => each.first().copied().unwrap_or(none),
            false => none,
        };
        let both = plus(before, behind, 1.0);
        short(match long(both) > 1e-6 {
            true => both,
            false if behind != none => behind,
            false => before,
        })
    };
    (0..many).map(direction).collect()
}

/// A direction square to a line at each step, carried along with the least twist.
pub(crate) fn sides(ways: &[Vector], round: bool) -> Vec<Vector> {
    let mut all: Vec<Vector> = Vec::with_capacity(ways.len());
    for (k, way) in ways.iter().enumerate() {
        let Some(last) = all.last().copied() else {
            all.push(level(*way));
            continue;
        };
        // turned as the line turns here
        let axis = cross(ways[k - 1], *way);
        let sin = long(axis);
        let new = match sin > 1e-9 {
            true => spun(last, times(axis, 1.0 / sin), (sin, dot(ways[k - 1], *way))),
            false => last,
        };
        let new = plus(new, *way, -dot(new, *way));
        all.push(times(new, 1.0 / long(new).max(1e-30)));
    }
    if let (true, Some(last), Some(axis)) = (round, all.last(), ways.last()) {
        // what is missing to meet the start again is spread over the whole loop
        let off = dot(cross(*last, all[0]), *axis).atan2(dot(*last, all[0]));
        let many = all.len();
        for (k, side) in all.iter_mut().enumerate() {
            let (sin, cos) = (off * k as f64 / (many.max(2) - 1) as f64).sin_cos();
            *side = plus(times(*side, cos), cross(ways[k], *side), sin);
        }
    }
    all
}

/// Which way is sideways along a curve, as its `N`.
fn normal(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    ensure!(
        geometry.faces.many() > 0,
        "It needs curves: Curve Shape, Line, or Mesh to Curve"
    );
    let here = Here::new(&geometry, call.bench, Domain::Point);
    let want = here.rows_of::<3>(&call.vector("side"))?;
    let tilt = call.wired("tilt", ValueKind::Number);
    let tilt = here.read(&tilt.unwrap_or_else(|| Formula::number(call.number("tilt").to_radians())))?;
    let only = here.mask(call.wired("where", ValueKind::Yes).as_ref())?;
    let mut normal = match geometry.points.get("N").filter(|n| n.kind == ColumnKind::Real(3)) {
        Some(n) => n.all::<f32>()?,
        None => vec![0.0; 3 * want.len()],
    };
    let lines = geometry.held(call.bench)?.lines();
    let how = call.word("how");
    for line in 0..lines.many() {
        let ways = directions(&lines, line);
        let sides = match how {
            "level" => ways.iter().map(|way| level(*way)).collect(),
            _ => sides(&ways, lines.round[line]),
        };
        for (k, i) in lines.steps(line).enumerate() {
            let (p, way, mut side) = (lines.point[i], ways[k], sides[k]);
            if only.as_ref().is_some_and(|only| !only[p]) {
                continue;
            }
            if how == "free" {
                let own = want[p].map(f64::from);
                let own = plus(own, way, -dot(own, way));
                let size = long(own);
                if size > 1e-6 {
                    side = times(own, 1.0 / size);
                }
            }
            let (sin, cos) = f64::from(tilt[p]).sin_cos();
            let side = plus(times(side, cos), cross(way, side), sin);
            (0..3).for_each(|k| normal[3 * p + k] = side[k] as f32);
        }
    }
    let mut made = geometry.clone().into_owned();
    made.points.set("N", here.column(normal, 3)?);
    Ok(vec![made.into()])
}

/// How thick each curve is from its first point to its last, in the column pictures read.
fn radius(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let here = Here::new(&geometry, call.bench, Domain::Point);
    let wide = call.wired("radius", ValueKind::Number);
    let wide = here.read(&wide.unwrap_or_else(|| Formula::number(call.number("radius"))))?;
    let only = here.mask(call.wired("where", ValueKind::Yes).as_ref())?;
    let (tip, shape) = (call.number("tip"), call.number("shape"));
    // what Blender's hair does with its Strand Shape
    let power = if shape < 0.0 { 1.0 + shape } else { 1.0 / (1.0 - shape) };
    let mut all = match geometry.points.get(RADIUS).filter(|c| c.kind == ColumnKind::Real(1)) {
        Some(c) => c.all::<f32>()?,
        None => vec![0.0; wide.len()],
    };
    let lines = geometry.held(call.bench)?.lines();
    for line in 0..lines.many() {
        let length = lines.length(line);
        for i in lines.steps(line) {
            let p = lines.point[i];
            if only.as_ref().is_some_and(|only| !only[p]) {
                continue;
            }
            let left = 1.0 - if length > 0.0 { lines.along[i] / length } else { 0.0 };
            let share = tip + (1.0 - tip) * left.max(0.0).powf(power);
            all[p] = (f64::from(wide[p]) * share).max(0.0) as f32;
        }
    }
    let mut made = geometry.clone().into_owned();
    made.points.set(RADIUS, here.column(all, 1)?);
    Ok(vec![made.into()])
}

/// The outline a tube has, where one is wired in: its places across and up, and whether it goes all round.
fn outline(call: &Call) -> Result<Option<(Vec<[f64; 2]>, bool)>> {
    if call.geometries("outline").next().is_none() {
        return Ok(None);
    }
    let shape = call.geometry("outline")?;
    if shape.faces.many() == 0 {
        return Ok(None);
    }
    let held = shape.held(call.bench)?;
    let mut places: Vec<Vector> = held.points(0).iter().map(|p| held.place[*p]).collect();
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-8 + 1e-5 * b.abs();
    let mut round = held.closed[0];
    if let (false, [first, .., last]) = (round, &places[..])
        && (0..3).all(|k| near(first[k], last[k]))
    {
        round = true;
        places.pop();
    }
    ensure!(places.len() >= 2, "The outline needs two points or more");
    let radius = call.number("radius");
    let flat = places.iter().map(|p| [p[0] * radius, p[1] * radius]);
    Ok(Some((flat.collect(), round)))
}

const MOST: u64 = 1_000_000_000; // points of a tube

/// A surface round each curve, or a flat outline carried along it.
fn tube(call: &Call) -> Result<Vec<Data>> {
    let (geometry, lines) = curves(call)?;
    let Some(lines) = lines else {
        return Ok(vec![geometry.into_owned().into()]);
    };
    let (bench, outline) = (call.bench, outline(call)?);
    let (round, is_circle) = (outline.as_ref().is_none_or(|(_, round)| *round), outline.is_none());
    let (radius, outline) = match outline {
        Some((outline, _)) => (1.0, outline),
        None => {
            let sides = call.number("sides") as usize;
            let angle = |k: usize| std::f64::consts::TAU * k as f64 / sides as f64;
            let circle = (0..sides).map(|k| [angle(k).cos(), angle(k).sin()]);
            (call.number("radius"), circle.collect())
        }
    };
    let many = outline.len() as u64;
    let all = lines.place.len() as u64 * many;
    ensure!(
        all <= MOST,
        "This tube would get {all} points, and {MOST} is the most. Use fewer points on the curve or its outline"
    );
    let twist = call.number("twist").to_radians();
    let rows = &geometry.points;
    let real = |name: &str, size| rows.get(name).filter(|c| c.kind == ColumnKind::Real(size));
    let normal = real("N", 3).map(Column::all::<f32>).transpose()?;
    let scale = rows.get("pscale").map(Column::all_reals).transpose()?;
    // a frame for each step, that is carried along without turning
    let mut frames: Vec<[Vector; 2]> = Vec::with_capacity(lines.place.len());
    let (mut sizes, mut far, mut steps) = (vec![], vec![], vec![]);
    for line in 0..lines.many() {
        let across = |t: Vector| match t[2].abs() < 0.9 {
            true => cross([0.0, 0.0, 1.0], t),
            false => cross([0.0, 1.0, 0.0], t),
        };
        let short = |v: Vector| times(v, 1.0 / long(v).max(1e-12));
        let mut last: Option<Vector> = None;
        let all = lines.steps(line);
        for (way, i) in lines.ways(line).into_iter().zip(all.clone()) {
            let t = short(way);
            let mut x = match last {
                None => across(t),
                Some(x) => plus(x, t, -dot(x, t)),
            };
            if last.is_some() && long(x) < 1e-4 {
                x = across(t); // the curve turned right along the old side: any other side will do
            }
            let carried = short(x);
            last = Some(carried);
            let p = lines.point[i];
            let own = normal
                .as_ref()
                .map(|n| -> Vector { std::array::from_fn(|k| f64::from(n[3 * p + k])) });
            let own = own.map(|n| plus(n, t, -dot(n, t))).filter(|n| long(*n) > 1e-6);
            let x = own.map_or(carried, |n| times(n, 1.0 / long(n)));
            frames.push([x, cross(t, x)]);
            let length = lines.length(line);
            far.push(lines.along[i] / if length > 0.0 { length } else { 1.0 });
            sizes.push(radius * scale.as_ref().map_or(1.0, |s| f64::from(s[p])));
            if i + 1 < all.end {
                steps.push(i as u64);
            }
        }
    }
    let cuts = Cuts::even(all);
    let (centers, from) = (lines.place, Arc::new(lines.point));
    let u = Arc::new(far);
    let three = ColumnKind::Real(3);
    let turns = u.clone();
    let kinds = [three, three, ColumnKind::Real(1)];
    let [place, normal, u] = Column::several(bench, &cuts, kinds, vec![], move |_, rows, _| {
        let (mut place, mut normal, mut far) = (vec![], vec![], vec![]);
        for row in rows {
            let (i, k) = ((row / many) as usize, (row % many) as usize);
            let ([x, y], [a, b]) = (frames[i], outline[k]);
            let (sin, cos) = (twist * turns[i]).sin_cos();
            let out = plus(times(x, a * cos - b * sin), y, a * sin + b * cos);
            place.extend(plus(centers[i], out, sizes[i]).map(|x| x as f32));
            normal.extend(out.map(|x| x as f32));
            far.push(turns[i] as f32);
        }
        Ok([place, normal, far].map(|all: Vec<f32>| bytemuck::cast_slice(&all).to_vec()))
    })?;
    let mut made = Geometry::points(place, cuts);
    if is_circle {
        made.points.set("N", normal);
    }
    made.points.set("u", u);
    for (name, column) in &rows.attributes {
        if !["P", "N", "u", "pscale"].contains(&&**name) {
            let from = from.clone();
            let column = column.taken(bench, &made.points.cuts, move |rows| {
                rows.map(|row| from[(row / many) as usize] as u64).collect()
            })?;
            made.points.set(name, column);
        }
    }
    let round = if round { many } else { many - 1 };
    let faces = steps.len() as u64 * round;
    let face = move |i: u64| {
        let (step, j) = (steps[(i / round) as usize], i % round);
        let next = (j + 1) % many;
        [
            step * many + j,
            step * many + next,
            (step + 1) * many + next,
            (step + 1) * many + j,
        ]
    };
    Ok(vec![with_quads(bench, made, faces, face)?.into()])
}
