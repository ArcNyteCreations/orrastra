// SPDX-License-Identifier: GPL-3.0-or-later
//! Geometry for a material that reads what its points, corners and faces say, such as where a flat map runs.

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use orrastra_geometry::vector::{Vector as V3, cross, dot, less, plus, unit};
use orrastra_geometry::{Bench, Column as Kept, ColumnKind, Domain, Formula, Geometry, Held, ValueKind};
use orrastra_nodes::tangents;
use orrastra_render::{Column, Form, Kind, Point};

use crate::materials::Asks;
use crate::parts::MM;

const ALONG: &str = "sh_tangent";
const SIDE: &str = "sh_tangent_sign";
const MAP: &str = "uv";
/// These are worked out from the faces.
const OF_FACES: [&str; 4] = [PARTS, EDGES, ISLAND, POINTED];
/// How much the first and the second corner of its triangle count.
const PARTS: &str = "sh_bary";
/// How far it is to each side of the triangle.
const EDGES: &str = "sh_edges";
/// A number from 0 to 1 for each piece that hangs together.
const ISLAND: &str = "sh_island";
/// Half on flat ground, more on what stands out, less in hollows.
const POINTED: &str = "sh_pointiness";

/// Which of what a material asks for this geometry says. The way along its flat map and which side that shows are worked out.
pub(crate) fn columns(geometry: &Geometry, asks: &Asks) -> Vec<Column> {
    let has = |name: &str| kept(geometry, name).is_some_and(|c| c.kind != ColumnKind::Text);
    let mapped = kept(geometry, MAP).is_some_and(|c| matches!(c.kind, ColumnKind::Real(2 | 3)));
    let faces = geometry.faces.many() > 0;
    let there = |name: &str| has(name) || mapped && [ALONG, SIDE].contains(&name) || faces && OF_FACES.contains(&name);
    let made = asks.iter().filter(|(name, _)| there(name)).map(|(name, size)| Column {
        name: name.clone(),
        size: *size,
        is_way: **name == *ALONG,
    });
    made.collect()
}

fn kept<'a>(geometry: &'a Geometry, name: &str) -> Option<&'a Kept> {
    let all = [&geometry.corners, &geometry.points, &geometry.faces, &geometry.whole];
    // dots have no corners and no faces that could say anything
    all.into_iter()
        .filter(|rows| rows.many() > 0)
        .find_map(|rows| rows.get(name))
}

/// Its own faces, curves and points, counted from `middle`, with these columns. Not its copies.
pub(crate) fn forms(geometry: &Geometry, middle: [f64; 3], columns: &[Column], bench: &Bench) -> Result<Vec<Form>> {
    let own = |c: &Column| kept(geometry, &c.name).is_some();
    let mut read: Vec<Formula> = vec![];
    for c in columns {
        let f = match &*c.name {
            ALONG | SIDE if !own(c) => {
                let [along, side] = tangents(&Formula::attribute(MAP, ValueKind::Vector, [0.0; 3]));
                if *c.name == *ALONG { along } else { side }
            }
            // worked out below
            PARTS | EDGES | ISLAND | POINTED if !own(c) => Formula::number(0.0).sized(c.size),
            _ => Formula::attribute(&c.name, ValueKind::of(c.size), [0.0; 3]),
        };
        read.extend((0..c.threes()).map(|k| {
            let all = (3 * k..3 * k + 3).map(|i| if i < c.size { f.pick(i) } else { 0.0.into() });
            Formula::together(&all.collect::<Vec<_>>())
        }));
    }
    let rows = |domain| -> Result<Vec<Vec<[f32; 3]>>> {
        let mut all = vec![vec![]; read.len()];
        for block in geometry.worked_out(bench, domain, &read, |_, made| Ok(made))? {
            all.iter_mut()
                .zip(block)
                .for_each(|(all, block)| all.extend_from_slice(block.as_chunks::<3>().0));
        }
        Ok(all)
    };
    let held = geometry.held(bench)?;
    let at = |p: usize| std::array::from_fn(|k| ((held.place[p][k] - middle[k]) * MM) as f32);
    let normals = |c: Option<&Kept>| match c.filter(|c| c.kind == ColumnKind::Real(3)) {
        Some(c) => c.all::<f32>().map(Some),
        None => Ok(None),
    };
    let there = |n: [f32; 3]| (n.iter().any(|x| *x != 0.0) && n.iter().all(|x| x.is_finite())).then_some(n);
    let point = |p: usize, up: Option<&[f32]>, row: usize| {
        Point::new(at(p), up.and_then(|up| there(up.as_chunks::<3>().0[row])))
    };
    // a point for each corner only where the corners differ in how they face
    let by_corner = normals(geometry.corners.get("N"))?;
    let by_point = normals(geometry.points.get("N"))?;
    let points: Vec<Point> = match &by_corner {
        Some(up) => (0..held.point.len())
            .map(|c| point(held.point[c], Some(up), c))
            .collect(),
        None => (0..held.place.len())
            .map(|p| point(p, by_point.as_deref(), p))
            .collect(),
    };
    let of = |c: usize| {
        if by_corner.is_some() {
            c as u32
        } else {
            held.point[c] as u32
        }
    };
    let is_there = |p: &usize| held.place[*p].iter().all(|x| x.is_finite());
    let (mut triangles, mut lines) = (vec![], vec![]);
    let mut used = vec![false; held.place.len()];
    for i in 0..held.faces() {
        bench.job.check()?;
        let all = held.face(i);
        if all.len() > 1 || held.closed[i] {
            held.points(i).iter().for_each(|p| used[*p] = true);
        }
        match held.closed[i] && all.len() > 2 {
            true => held.triangles(i, &mut |t| triangles.push(t)),
            false => lines.extend(all.clone().skip(1).map(|c| [c - 1, c])),
        }
    }
    triangles.retain(|t| t.iter().all(|c| is_there(&held.point[*c])));
    lines.retain(|t| t.iter().all(|c| is_there(&held.point[*c])));
    let mut made = vec![];
    if !triangles.is_empty() || !lines.is_empty() {
        let mut rows = rows(Domain::Corner)?;
        let mut firsts = columns
            .iter()
            .scan(0, |next, c| Some(std::mem::replace(next, *next + c.threes())));
        let made_here: Vec<(&str, usize)> = columns
            .iter()
            .map(|c| (&*c.name, firsts.next().expect("one each")))
            .collect();
        let made_here = made_here
            .iter()
            .zip(columns)
            .filter(|(_, c)| !own(c))
            .map(|(at, _)| *at);
        for (name, at) in made_here.clone() {
            let by_point = match name {
                ISLAND => islands(&held),
                POINTED => pointed(&held),
                _ => continue,
            };
            let all = rows[at].iter_mut().zip(&held.point);
            all.for_each(|(to, p)| *to = [by_point[*p]; 3]);
        }
        let mut laid = laid(&triangles, &rows);
        for (name, at) in made_here {
            if ![PARTS, EDGES].contains(&name) {
                continue;
            }
            for (i, t) in triangles.iter().enumerate() {
                let far = heights(t.map(|c| held.place[held.point[c]]));
                for k in 0..3 {
                    let is = |other: usize| if other == k { 1.0 } else { 0.0 };
                    laid[at][3 * i + k] = match name {
                        PARTS => [is(0), is(1), 0.0],
                        _ => std::array::from_fn(|side| is(side) * far[k]),
                    };
                }
            }
        }
        made.extend(form(Kind::Triangles, &points, &triangles, of, &laid)?);
        made.extend(form(Kind::Lines, &points, &lines, of, &self::laid(&lines, &rows))?);
    }
    let dots: Vec<_> = (0..used.len())
        .filter(|p| !used[*p] && is_there(p))
        .map(|p| [p])
        .collect();
    if !dots.is_empty() && !geometry.may_have_copies() {
        let points: Vec<_> = (0..used.len()).map(|p| Point::new(at(p), None)).collect();
        let laid = laid(&dots, &rows(Domain::Point)?);
        made.extend(form(Kind::Dots, &points, &dots, |p| p as u32, &laid)?);
    }
    Ok(made)
}

/// Each column, corner by corner of these.
fn laid<const EACH: usize>(each: &[[usize; EACH]], rows: &[Vec<[f32; 3]>]) -> Vec<Vec<[f32; 3]>> {
    let one = |rows: &Vec<[f32; 3]>| each.as_flattened().iter().map(|c| rows[*c]).collect();
    rows.iter().map(one).collect()
}

/// `each`: by the numbers for which `point` says the point.
fn form<const EACH: usize>(
    kind: fn(orrastra_render::Plain) -> Kind,
    points: &[Point],
    each: &[[usize; EACH]],
    point: impl Fn(usize) -> u32,
    laid: &[Vec<[f32; 3]>],
) -> Result<Option<Form>> {
    let corners: Vec<_> = each.iter().map(|all| all.map(&point)).collect();
    Form::with_columns(kind, points, &corners, laid)
}

/// How far each corner of a triangle is from the side opposite. A place in it is so far from that side times what the corner counts there.
fn heights(t: [V3; 3]) -> [f32; 3] {
    let up = cross(less(t[1], t[0]), less(t[2], t[0]));
    let twice = dot(up, up).sqrt();
    std::array::from_fn(|k| {
        let side = less(t[(k + 2) % 3], t[(k + 1) % 3]);
        (twice / dot(side, side).sqrt().max(1e-30)) as f32
    })
}

/// For each point a number by chance, the same for all that hangs together.
fn islands(held: &Held) -> Vec<f32> {
    let mut of: Vec<usize> = (0..held.place.len()).collect();
    fn first(of: &mut [usize], mut i: usize) -> usize {
        while of[i] != i {
            of[i] = of[of[i]];
            i = of[i];
        }
        i
    }
    for i in 0..held.faces() {
        let points = held.points(i);
        for two in points.windows(2) {
            let [a, b] = [first(&mut of, two[0]), first(&mut of, two[1])];
            of[a.max(b)] = a.min(b);
        }
    }
    let chance = |i: usize| (orrastra_geometry::mixed_id(i as i64, 7) as u64 >> 40) as f32 / (1u32 << 24) as f32;
    (0..of.len()).map(|p| chance(first(&mut of, p))).collect()
}

/// As Cycles works it out for each point (blender/mesh.cpp, attr_create_pointiness): by the way to its neighbors against the way it faces.
/// Points at the same place count as one.
fn pointed(held: &Held) -> Vec<f32> {
    let mut known = HashMap::new();
    let one: Vec<usize> = (0..held.place.len())
        .map(|p| *known.entry(held.place[p].map(|x| (x + 0.0).to_bits())).or_insert(p))
        .collect();
    let many = one.len();
    let mut up = vec![[0.0; 3]; many];
    for i in (0..held.faces()).filter(|i| held.closed[*i]) {
        let (points, normal) = (held.points(i), unit(held.normal(i), [0.0; 3]));
        for (k, p) in points.iter().enumerate() {
            let to = |k: usize| unit(less(held.place[points[k % points.len()]], held.place[*p]), [0.0; 3]);
            let angle = dot(to(k + 1), to(k + points.len() - 1)).clamp(-1.0, 1.0).acos();
            up[one[*p]] = plus(up[one[*p]], normal, angle);
        }
    }
    let ends: BTreeSet<[usize; 2]> = held.edges().ends.iter().map(|e| e.map(|p| one[p])).collect();
    let ends: BTreeSet<[usize; 2]> = ends
        .into_iter()
        .map(|[a, b]| [a.min(b), a.max(b)])
        .filter(|[a, b]| a != b)
        .collect();
    let (mut ways, mut counts) = (vec![[0.0; 3]; many], vec![0.0f64; many]);
    for [a, b] in &ends {
        let way = unit(less(held.place[*b], held.place[*a]), [0.0; 3]);
        (ways[*a], ways[*b]) = (plus(ways[*a], way, 1.0), plus(ways[*b], way, -1.0));
        [a, b].iter().for_each(|p| counts[**p] += 1.0);
    }
    let angle = |p: usize| match counts[p] > 0.0 {
        true => {
            (dot(unit(up[p], [0.0; 3]), ways[p]) / counts[p])
                .clamp(-1.0, 1.0)
                .acos()
                / std::f64::consts::PI
        }
        false => 0.0,
    };
    let own: Vec<f64> = (0..many).map(angle).collect();
    let mut sums = own.clone();
    for [a, b] in &ends {
        sums[*a] += own[*b];
        sums[*b] += own[*a];
    }
    one.iter().map(|p| (sums[*p] / (counts[*p] + 1.0)) as f32).collect()
}
