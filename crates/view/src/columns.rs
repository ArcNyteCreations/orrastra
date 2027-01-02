// SPDX-License-Identifier: GPL-3.0-or-later
//! Geometry for a material that reads what its points, corners and faces say, such as where a flat map runs.

mod hair;

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::vector::{Vector as V3, cross, dot, less, plus, unit};
use orrastra_geometry::{Bench, Column as Kept, ColumnKind, Domain, Formula, Geometry, Held, ValueKind};
use orrastra_nodes::{UPWARD, tangents};
use orrastra_render::{Column, Form, Kind, Point};

use crate::materials::Asks;
use crate::moved::{self, Faces, Moved};
use crate::parts::MM;

pub(crate) const ALONG: &str = "sh_tangent";
const SIDE: &str = "sh_tangent_sign";
const MAP: &str = "uv";
const RADIUS: &str = "radius";
const MATERIAL: &str = "material";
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
    let there = |name: &str| {
        let on_map = mapped && ([ALONG, SIDE].contains(&name) || faces && UPWARD.contains(&name));
        has(name) || on_map || faces && (OF_FACES.contains(&name) || hair::ALL.contains(&name))
    };
    let made = asks.iter().filter(|(name, _)| there(name)).map(|(name, size)| Column {
        name: name.clone(),
        size: *size,
        is_way: **name == *ALONG || hair::WAYS.contains(&&**name),
    });
    made.collect()
}

/// Whether its points say how wide they are, in meters, as Blender's do: each that stands alone is a ball then, not a dot, and a curve is as
/// thick as they say.
/// (`pscale` is not asked: it says how large a copy on a point gets, and is 1 where nobody thought of balls.)
pub(crate) fn has_balls(geometry: &Geometry) -> bool {
    let radius = geometry.points.get(RADIUS);
    geometry.points.many() > 0 && radius.is_some_and(|c| c.kind == ColumnKind::Real(1))
}

fn kept<'a>(geometry: &'a Geometry, name: &str) -> Option<&'a Kept> {
    let all = [&geometry.corners, &geometry.points, &geometry.faces, &geometry.whole];
    // dots have no corners and no faces that could say anything
    all.into_iter()
        .filter(|rows| rows.many() > 0)
        .find_map(|rows| rows.get(name))
}

/// What faces are made of, as they say it themselves: each once, in the order they come. Nothing where they don't say.
pub(crate) fn said(geometry: &Geometry) -> Result<Vec<Arc<str>>> {
    let mut all: Vec<Arc<str>> = vec![];
    if let Some(column) = says(geometry) {
        for i in 0..column.blocks().len() {
            let block = column.text_block(i)?;
            for (k, text) in block.iter().enumerate() {
                // most faces have what the one before them had
                if (k == 0 || *text != block[k - 1]) && !all.contains(text) {
                    all.push(text.clone());
                }
            }
        }
    }
    Ok(all)
}

fn says(geometry: &Geometry) -> Option<&Kept> {
    // dots have no faces: all of them are of one
    let rows = match geometry.faces.many() {
        0 => &geometry.whole,
        _ => &geometry.faces,
    };
    rows.get(MATERIAL).filter(|c| c.kind == ColumnKind::Text)
}

/// What is of one material: what its faces say, unless all is of this one, and the columns that material reads.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Of {
    pub said: Option<Arc<str>>,
    pub columns: Vec<Column>,
    /// How that moves its faces, and what it reads for it.
    pub moved: Option<(Known, Vec<Column>)>,
}

/// A way to move faces, by a number of its own: what is worked out with formulas can only be compared, not looked up.
#[derive(Clone)]
pub(crate) struct Known(pub usize, pub Arc<Moved>);

impl PartialEq for Known {
    fn eq(&self, other: &Known) -> bool {
        self.0 == other.0
    }
}

impl Eq for Known {}

impl std::hash::Hash for Known {
    fn hash<H: std::hash::Hasher>(&self, into: &mut H) {
        self.0.hash(into);
    }
}

impl Of {
    /// How many threes of numbers its form has at each corner.
    fn many(&self) -> usize {
        self.columns.iter().map(Column::threes).sum()
    }

    fn all(&self) -> impl Iterator<Item = &Column> {
        self.columns
            .iter()
            .chain(self.moved.iter().flat_map(|(_, reads)| reads))
    }
}

/// Its own faces, curves and points, counted from `middle`, each form with the number of the part it is of. Not its copies. Points that
/// stand alone are of the first part.
pub(crate) fn forms(geometry: &Geometry, middle: [f64; 3], parts: &[Of], bench: &Bench) -> Result<Vec<(usize, Form)>> {
    // each column once, whoever reads it
    let mut columns: Vec<Column> = vec![];
    for c in parts.iter().flat_map(Of::all) {
        if !columns.contains(c) {
            columns.push(c.clone());
        }
    }
    let columns = &columns[..];
    let own = |c: &Column| kept(geometry, &c.name).is_some();
    let mut read: Vec<Formula> = vec![];
    for c in columns {
        let f = match &*c.name {
            ALONG | SIDE if !own(c) => {
                let [along, side] = tangents(&Formula::attribute(MAP, ValueKind::Vector, [0.0; 3]));
                if *c.name == *ALONG { along } else { side }
            }
            // worked out below
            name if !own(c) && (OF_FACES.contains(&name) || hair::ALL.contains(&name) || UPWARD.contains(&name)) => {
                Formula::number(0.0).sized(c.size)
            }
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
    let of_part = match says(geometry).filter(|_| parts.len() > 1) {
        Some(column) => {
            let number: HashMap<&str, usize> = (0..)
                .zip(parts)
                .filter_map(|(i, of)| Some((&**of.said.as_ref()?, i)))
                .collect();
            let all = column.all_texts()?;
            all.iter()
                .map(|text| number.get(&**text).copied().unwrap_or(0))
                .collect()
        }
        None => vec![],
    };
    let wide = match has_balls(geometry) {
        true => geometry.points.get(RADIUS).expect("it has one").all::<f32>()?,
        false => vec![],
    };
    // in millimeters, or 0 for what is only a dot or a line
    let wide = |p: usize| wide.get(p).map_or(0.0, |r| r * MM as f32);
    let is_ball = |p: usize| wide(p) > 0.0 && wide(p).is_finite();
    let (mut triangles, mut lines) = (vec![vec![]; parts.len()], vec![vec![]; parts.len()]);
    // the corners of each curve that is as thick as it says
    let mut strands: Vec<Vec<Range<usize>>> = vec![vec![]; parts.len()];
    let mut used = vec![false; held.place.len()];
    for i in 0..held.faces() {
        bench.job.check()?;
        let all = held.face(i);
        let part = of_part.get(i).copied().unwrap_or(0);
        if all.len() > 1 || held.closed[i] {
            held.points(i).iter().for_each(|p| used[*p] = true);
        }
        match held.closed[i] && all.len() > 2 {
            true => held.triangles(i, &mut |t| triangles[part].push(t)),
            false if !held.closed[i] && all.len() > 1 && held.points(i).iter().any(|p| is_ball(*p)) => {
                // one that isn't there parts it in two
                let there = |c: &usize| is_there(&held.point[*c]);
                let mut from = all.start;
                for c in all.clone().filter(|c| !there(c)).chain([all.end]) {
                    if c > from + 1 {
                        strands[part].push(from..c);
                    }
                    from = c + 1;
                }
            }
            false => lines[part].extend(all.clone().skip(1).map(|c| [c - 1, c])),
        }
    }
    for part in 0..parts.len() {
        triangles[part].retain(|t: &[usize; 3]| t.iter().all(|c| is_there(&held.point[*c])));
        lines[part].retain(|t: &[usize; 2]| t.iter().all(|c| is_there(&held.point[*c])));
    }
    // which of the rows, three numbers each, a part reads
    let firsts: Vec<usize> = columns
        .iter()
        .scan(0, |next, c| Some(std::mem::replace(next, *next + c.threes())))
        .collect();
    let reads = |part: usize| -> Vec<usize> {
        parts[part]
            .all()
            .flat_map(|c| {
                let at = columns.iter().position(|o| o == c).expect("all are there");
                firsts[at]..firsts[at] + c.threes()
            })
            .collect()
    };
    let mut made = vec![];
    if !(triangles.iter().all(Vec::is_empty) && lines.iter().all(Vec::is_empty) && strands.iter().all(Vec::is_empty)) {
        let mut rows = rows(Domain::Corner)?;
        let made_here: Vec<(&str, usize)> = (columns.iter().zip(&firsts))
            .filter(|(c, _)| !own(c))
            .map(|(c, at)| (&*c.name, *at))
            .collect();
        for &(name, at) in &made_here {
            if hair::ALL.contains(&name) {
                rows[at] = hair::worked_out(name, &held, |p| wide(p) / MM as f32);
                continue;
            }
            let by_point = match name {
                ISLAND => islands(&held),
                POINTED => pointed(&held),
                _ => continue,
            };
            let all = rows[at].iter_mut().zip(&held.point);
            all.for_each(|(to, p)| *to = [by_point[*p]; 3]);
        }
        let balls: Vec<Point> = match strands.iter().all(Vec::is_empty) {
            true => vec![],
            false => (0..held.place.len())
                .map(|p| Point::ball(at(p), if is_ball(p) { wide(p) } else { 0.0 }))
                .collect(),
        };
        for (part, strands) in strands.iter().enumerate().filter(|(_, all)| !all.is_empty()) {
            let through = |one: &Range<usize>| one.clone().map(|c| held.point[c] as u32).collect();
            let through: Vec<Vec<u32>> = strands.iter().map(through).collect();
            let corners = || strands.iter().flat_map(Range::clone);
            let reads = &reads(part)[..parts[part].many()];
            let laid: Vec<Vec<_>> = reads.iter().map(|r| corners().map(|c| rows[*r][c]).collect()).collect();
            made.extend(Form::strands(&balls, &through, &laid)?.map(|form| (part, form)));
        }
        let map = match made_here.iter().any(|(name, _)| UPWARD.contains(name)) {
            true => {
                let map = Formula::attribute(MAP, ValueKind::Vector, [0.0; 3]);
                let [map] = geometry.numbers(bench, Domain::Corner, [map])?;
                map
            }
            false => vec![],
        };
        let mut faces = vec![];
        for (part, (triangles, lines)) in triangles.iter().zip(&lines).enumerate() {
            let reads = reads(part);
            let mut laid = laid(triangles, &rows, &reads);
            for &(name, at) in made_here
                .iter()
                .filter(|(name, _)| [PARTS, EDGES].contains(name) || UPWARD.contains(name))
            {
                let Some(at) = reads.iter().position(|r| *r == at) else {
                    continue;
                };
                for (i, t) in triangles.iter().enumerate() {
                    let places = t.map(|c| held.place[held.point[c]]);
                    if let Some(k) = UPWARD.iter().position(|one| *one == name) {
                        let up = rises(places, t.map(|c| f64::from(map[3 * c + k])));
                        laid[at][3 * i..3 * i + 3].fill(up);
                        continue;
                    }
                    let far = heights(places);
                    for k in 0..3 {
                        let is = |other: usize| if other == k { 1.0 } else { 0.0 };
                        laid[at][3 * i + k] = match name {
                            PARTS => [is(0), is(1), 0.0],
                            _ => std::array::from_fn(|side| is(side) * far[k]),
                        };
                    }
                }
            }
            made.extend(
                form(
                    Kind::Lines,
                    &points,
                    lines,
                    of,
                    &self::laid(lines, &rows, &reads[..parts[part].many()]),
                )?
                .map(|form| (part, form)),
            );
            faces.push(moved::Part {
                triangles,
                laid,
                columns: parts[part].all().cloned().collect(),
                many: parts[part].many(),
                how: parts[part].moved.as_ref().map(|(how, _)| how.1.clone()),
            });
        }
        if faces
            .iter()
            .any(|part| part.how.is_some() && !part.triangles.is_empty())
        {
            let up = |c: usize| match (&by_corner, &by_point) {
                (Some(up), _) => there(up.as_chunks::<3>().0[c]),
                (None, Some(up)) => there(up.as_chunks::<3>().0[held.point[c]]),
                (None, None) => None,
            };
            let faces = Faces {
                place: &held.place,
                point: &held.point,
                up: &up,
                parts: faces,
            };
            for (part, all) in moved::moved(faces, middle, bench)?.into_iter().enumerate() {
                let form = Form::with_columns(Kind::Triangles, &all.points, &all.triangles, &all.laid)?;
                made.extend(form.map(|form| (part, form)));
            }
        } else {
            for (i, part) in faces.iter().enumerate() {
                let form = form(Kind::Triangles, &points, part.triangles, of, &part.laid[..part.many])?;
                made.extend(form.map(|form| (i, form)));
            }
        }
    }
    let dots: Vec<_> = (0..used.len())
        .filter(|p| !used[*p] && is_there(p))
        .map(|p| [p])
        .collect();
    if !dots.is_empty() && !geometry.may_have_copies() {
        let (balls, dots): (Vec<_>, Vec<_>) = dots.into_iter().partition(|[p]| is_ball(*p));
        let point = |p: usize| match is_ball(p) {
            true => Point::ball(at(p), wide(p)),
            false => Point::new(at(p), None),
        };
        let points: Vec<_> = (0..used.len()).map(point).collect();
        let rows = rows(Domain::Point)?;
        for (kind, some) in [(Kind::Balls as fn(_) -> _, balls), (Kind::Dots, dots)] {
            if !some.is_empty() {
                let form = form(
                    kind,
                    &points,
                    &some,
                    |p| p as u32,
                    &laid(&some, &rows, &reads(0)[..parts[0].many()]),
                )?;
                made.extend(form.map(|form| (0, form)));
            }
        }
    }
    Ok(made)
}

/// Those of the rows that are read, corner by corner of these.
fn laid<const EACH: usize>(each: &[[usize; EACH]], rows: &[Vec<[f32; 3]>], reads: &[usize]) -> Vec<Vec<[f32; 3]>> {
    let one = |rows: &Vec<[f32; 3]>| each.as_flattened().iter().map(|c| rows[*c]).collect();
    reads.iter().map(|r| one(&rows[*r])).collect()
}

/// `each`: by the numbers for which `point` says the point.
fn form<const EACH: usize>(
    kind: fn(orrastra_render::Plain) -> Kind,
    points: &[Point],
    each: &[[usize; EACH]],
    point: impl Fn(usize) -> u32,
    laid: &[Vec<[f32; 3]>],
) -> Result<Option<Form>> {
    let mut corners: Vec<_> = each.iter().map(|all| all.map(&point)).collect();
    // one of many parts holds no points of the others
    if EACH * each.len() < points.len() {
        let mut new = HashMap::new();
        let mut own = vec![];
        for p in corners.as_flattened_mut() {
            *p = *new.entry(*p).or_insert_with(|| {
                own.push(points[*p as usize]);
                own.len() as u32 - 1
            });
        }
        return Form::with_columns(kind, &own, &corners, laid);
    }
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

/// Which way in a triangle a number that its corners say grows, and how much by the meter.
fn rises(t: [V3; 3], [a, b, c]: [f64; 3]) -> [f32; 3] {
    let (one, two) = (less(t[1], t[0]), less(t[2], t[0]));
    let up = cross(one, two);
    let twice = dot(up, up);
    if twice <= 0.0 || !twice.is_finite() {
        return [0.0; 3];
    }
    let (along, across) = (cross(two, up), cross(up, one));
    std::array::from_fn(|k| (((b - a) * along[k] + (c - a) * across[k]) / twice) as f32)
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
