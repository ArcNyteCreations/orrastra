// SPDX-License-Identifier: GPL-3.0-or-later
//! Faces that a material moves for real: cut finer, each point moved by what the material says there.
//!
//! What a side is cut into depends on that side alone, and points in one place move alike, so nothing tears: not between triangles, not where
//! a flat map has a seam, not at hard edges, not where another material begins that moves the same way.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::vector::{Vector as V3, cross, dot, less, plus, times, unit};
use orrastra_geometry::{Bench, Evaluator, Formula, Numbers, ValueKind};
use orrastra_scene::{back, way};

pub(crate) mod shapes;
mod spots;

use crate::materials::Asks;
use orrastra_render::{Column, KNOWN, Object, Point};

/// About so many triangles what is moved is cut into, all of one material in a geometry together. How large it is in a picture doesn't count
/// yet.
const TRIANGLES: f64 = 524_288.0;
/// So many corners that is at most, unless there were more before.
pub(crate) const CORNERS: u64 = 3 << 20;

/// How a material moves the surface.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Moves {
    /// The way, in the world, in meters.
    pub by: Formula,
    /// Light falls on it as on a bump besides, so that what is finer than the triangles is seen too.
    pub and_bumps: bool,
}

/// The same on an object.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Moved {
    moves: Moves,
    object: Object,
}

/// The faces of a geometry: its corners and the rows of numbers at them, as [`crate::columns`] has them.
pub(crate) struct Faces<'a> {
    /// The places of points, in meters.
    pub place: &'a [V3],
    /// The point of each corner.
    pub point: &'a [usize],
    /// Which way the surface faces at a corner. None where it is flat.
    pub up: &'a dyn Fn(usize) -> Option<[f32; 3]>,
    pub parts: Vec<Part<'a>>,
}

/// Those of one material. All come together, or there would be gaps between one that moves and another beside it.
pub(crate) struct Part<'a> {
    pub triangles: &'a [[usize; 3]],
    /// Each column, corner by corner of the triangles.
    pub laid: Vec<Vec<[f32; 3]>>,
    /// What they are, one after the other.
    pub columns: Vec<Column>,
    /// How many of them go on into the form. The others are only read to move it.
    pub many: usize,
    pub how: Option<Arc<Moved>>,
}

pub(crate) struct Made {
    pub points: Vec<Point>,
    pub triangles: Vec<[u32; 3]>,
    pub laid: Vec<Vec<[f32; 3]>>,
}

/// Corners that are the same in all they say. Those in one place, whatever they say, have a place together.
struct Corners {
    place: Vec<u32>,
    up: Vec<[f32; 3]>,
    /// All columns of each.
    rows: Vec<[f32; 3]>,
    wide: usize,
}

impl Corners {
    fn row(&self, i: u32) -> &[[f32; 3]] {
        &self.rows[i as usize * self.wide..][..self.wide]
    }

    /// One halfway between two.
    fn between(&mut self, a: u32, b: u32, place: u32) -> u32 {
        let half = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|k| 0.5 * (a[k] + b[k]));
        let row: Vec<_> = self.row(a).iter().zip(self.row(b)).map(|(a, b)| half(*a, *b)).collect();
        self.rows.extend(row);
        let up = half(self.up[a as usize], self.up[b as usize]);
        self.up
            .push(unit(up.map(f64::from), up.map(f64::from)).map(|x| x as f32));
        self.place.push(place);
        self.place.len() as u32 - 1
    }
}

impl Moved {
    pub fn new(moves: Moves, object: &Object) -> Moved {
        let all = Formula::all_attributes(std::slice::from_ref(&moves.by));
        let asks = |names: &[&str]| all.iter().any(|(name, _)| names.contains(&&**name));
        let turns = |r: usize, c: usize| (0..3).map(|k| object.place[r][k] * object.place[c][k]).sum::<f64>();
        let is_stiff = (0..3).all(|r| (0..3).all(|c| (turns(r, c) - f64::from(u8::from(r == c))).abs() < 1e-9));
        // objects that differ only in what the formula doesn't ask for share what becomes of a shape
        let mut own = Object::default();
        if asks(&["P", "obj_place"]) {
            own.place = object.place;
        } else {
            let axes = ["obj_x", "obj_y", "obj_z", "obj_back_x", "obj_back_y", "obj_back_z"];
            // what goes along the surface turns with the object, and anything else is a way in the world
            if !is_stiff || asks(&axes) || !moves.by.goes_along(&["N", "sh_ng", crate::columns::ALONG]) {
                own.place = object.place.map(|[x, y, z, _]| [x, y, z, 0.0]);
            }
        }
        if asks(&["obj_low", "obj_size"]) {
            (own.low, own.high) = (object.low, object.high);
        }
        if asks(&["obj_color", "obj_alpha"]) {
            own.color = object.color;
        }
        if asks(&["obj_index", "index"]) {
            own.index = object.index;
        }
        if asks(&["obj_random", "random"]) {
            own.random = object.random;
        }
        Moved { moves, object: own }
    }

    /// What it reads of the geometry.
    pub fn asks(&self) -> Asks {
        let mut all = Formula::all_attributes(std::slice::from_ref(&self.moves.by));
        all.retain(|(name, _)| !KNOWN.iter().any(|k| *k.0 == **name) && !["random", "index"].contains(&&**name));
        Arc::new(all)
    }

    /// How far each corner goes, in the object's own space.
    fn ways(&self, places: &[V3], corners: &Corners, columns: &[Column], step: f64, bench: &Bench) -> Result<Vec<V3>> {
        let size = columns
            .iter()
            .scan(0, |next, c| Some(std::mem::replace(next, *next + c.threes())));
        let firsts: Vec<usize> = size.collect();
        let here = Here {
            rows: corners.rows.clone(),
            wide: corners.wide,
            columns: columns.iter().cloned().zip(firsts).collect(),
            ..match self.here(
                corners.place.iter().map(|p| places[*p as usize]).collect(),
                corners.up.clone(),
                step,
            ) {
                Some(here) => here,
                None => return Ok(vec![[0.0; 3]; corners.place.len()]),
            }
        };
        let (many, moves) = (here.places.len(), self.reading(&here));
        const AT_ONCE: usize = 1 << 14;
        let made = bench.job.share(many.div_ceil(AT_ONCE), move |i| {
            Ok(here.goes(&moves, i * AT_ONCE..((i + 1) * AT_ONCE).min(many)))
        })?;
        Ok(made.concat())
    }

    fn reading(&self, here: &Here) -> Evaluator {
        Evaluator::new(&[self.moves.by.to(ValueKind::Vector)], |name| here.has(name))
    }

    /// None for an object that is flat.
    fn here(&self, places: Vec<V3>, up: Vec<[f32; 3]>, step: f64) -> Option<Here> {
        let turn = self.object.place.map(|row| [row[0], row[1], row[2]]);
        Some(Here {
            places,
            up,
            rows: vec![],
            wide: 0,
            columns: vec![],
            object: self.object,
            back: back(&turn)?,
            turn,
            step,
        })
    }

    /// The same for places on a surface without numbers of its own.
    fn at(&self, places: Vec<V3>, up: Vec<[f32; 3]>, step: f64) -> Vec<V3> {
        let many = places.len();
        let here = self.here(places, up, step);
        here.map_or_else(|| vec![[0.0; 3]; many], |here| here.goes(&self.reading(&here), 0..many))
    }

    /// Whether its material has to look without the bumps that stand for it elsewhere.
    pub fn is_smooth(&self) -> bool {
        !self.moves.and_bumps
    }
}

/// A part while it is cut.
struct Cut {
    corners: Corners,
    triangles: Vec<[u32; 3]>,
    /// Of each, whether it stays flat.
    is_flat: Vec<bool>,
    /// The corner halfway between two.
    between: HashMap<[u32; 2], u32>,
    moves: bool,
}

/// Cuts and moves them, one for each part. Places come in meters, and go as points in millimeters from `middle`.
pub(crate) fn moved(of: Faces, middle: V3, bench: &Bench) -> Result<Vec<Made>> {
    let (mut places, mut known) = (vec![], HashMap::new());
    let mut cuts: Vec<Cut> = vec![];
    for part in &of.parts {
        let mut same: HashMap<Vec<u32>, u32> = HashMap::new();
        let mut cut = Cut {
            corners: Corners {
                place: vec![],
                up: vec![],
                rows: vec![],
                wide: part.laid.len(),
            },
            triangles: vec![],
            is_flat: vec![],
            between: HashMap::new(),
            moves: part.how.is_some(),
        };
        for (i, t) in part.triangles.iter().enumerate() {
            let at = t.map(|c| of.place[of.point[c]]);
            let over = unit(cross(less(at[1], at[0]), less(at[2], at[0])), [0.0; 3]).map(|x| x as f32);
            cut.is_flat.push(t.iter().any(|c| (of.up)(*c).is_none()));
            let corners = &mut cut.corners;
            cut.triangles.push(std::array::from_fn(|k| {
                let place = *known.entry(at[k].map(|x| (x + 0.0).to_bits())).or_insert_with(|| {
                    places.push(at[k]);
                    places.len() as u32 - 1
                });
                let up = (of.up)(t[k]).map_or(over, |up| unit(up.map(f64::from), [0.0; 3]).map(|x| x as f32));
                let row = part.laid.iter().map(|all| all[3 * i + k]);
                let said = std::iter::once(up).chain(row.clone()).flatten().map(f32::to_bits);
                let said = std::iter::once(place).chain(said).collect();
                *same.entry(said).or_insert_with(|| {
                    corners.place.push(place);
                    corners.up.push(up);
                    corners.rows.extend(row);
                    corners.place.len() as u32 - 1
                })
            }));
        }
        cuts.push(cut);
    }
    drop(known);
    let step = cut(&mut places, &mut cuts, bench)?;

    // points in one place go the same way, whatever they are made of
    let mut sums = vec![([0.0; 3], 0.0); places.len()];
    for (part, cut) in of.parts.iter().zip(&cuts) {
        let corners = &cut.corners;
        let ways = match &part.how {
            Some(how) => how.ways(&places, corners, &part.columns, step, bench)?,
            None => vec![[0.0; 3]; corners.place.len()],
        };
        for (place, way) in corners.place.iter().zip(&ways) {
            let (sum, count) = &mut sums[*place as usize];
            (*sum, *count) = (plus(*sum, *way, 1.0), *count + 1.0);
        }
    }
    for (place, (sum, count)) in places.iter_mut().zip(&sums) {
        *place = plus(*place, *sum, 1.0 / f64::max(*count, 1.0));
    }

    let mut round: HashMap<(u32, [u32; 3]), V3> = HashMap::new();
    let key = |of: &Corners, c: u32| (of.place[c as usize], of.up[c as usize].map(f32::to_bits));
    for cut in &cuts {
        for t in &cut.triangles {
            let at = t.map(|c| places[cut.corners.place[c as usize] as usize]);
            let over = cross(less(at[1], at[0]), less(at[2], at[0]));
            for c in t {
                let sum = round.entry(key(&cut.corners, *c)).or_insert([0.0; 3]);
                *sum = plus(*sum, over, 1.0);
            }
        }
    }
    let made = of.parts.iter().zip(cuts).map(|(part, cut)| {
        let Cut {
            corners,
            mut triangles,
            is_flat,
            ..
        } = cut;
        // with bumps the light takes what is moved from the surface as it was
        let and_bumps = part.how.as_ref().is_some_and(|how| how.moves.and_bumps);
        let at = |c: u32| {
            let at = less(places[corners.place[c as usize] as usize], middle);
            at.map(|x| (x * crate::parts::MM) as f32)
        };
        let up = |c: u32| {
            let stays = !cut.moves && sums[corners.place[c as usize] as usize].0 == [0.0; 3];
            match and_bumps || stays {
                true => corners.up[c as usize],
                false => unit(round[&key(&corners, c)], [0.0; 3]).map(|x| x as f32),
            }
        };
        let all = corners.place.len() as u32;
        let mut points: Vec<Point> = (0..all).map(|c| Point::new(at(c), Some(up(c)))).collect();
        if is_flat.iter().any(|flat| *flat) && !and_bumps {
            // flat faces stay flat: points of their own, which say no way
            points.extend((0..all).map(|c| Point::new(at(c), None)));
            for (t, _) in triangles.iter_mut().zip(&is_flat).filter(|(_, flat)| **flat) {
                *t = t.map(|c| c + all);
            }
        }
        let laid = (0..part.many).map(|k| {
            let each = triangles.as_flattened().iter();
            each.map(|c| corners.row(c % all)[k]).collect()
        });
        let laid = laid.collect();
        Made {
            points,
            triangles,
            laid,
        }
    });
    Ok(made.collect())
}

/// Until no side of what moves is longer than gives about as many triangles as there may be. What doesn't move is cut only where it touches
/// that, along the same sides. Says how long a side is at most.
fn cut(places: &mut Vec<V3>, cuts: &mut [Cut], bench: &Bench) -> Result<f64> {
    let area = |cut: &Cut, t: &[u32; 3]| {
        let [a, b, c] = t.map(|c| places[cut.corners.place[c as usize] as usize]);
        let over = cross(less(b, a), less(c, a));
        0.5 * dot(over, over).sqrt()
    };
    let moving = cuts.iter().filter(|cut| cut.moves);
    let whole: f64 = moving
        .map(|cut| cut.triangles.iter().map(|t| area(cut, t)).sum::<f64>())
        .sum();
    // halved again and again, the sides end between half of this and all of it
    let most = (4.0 * whole / TRIANGLES).sqrt();
    if most <= 0.0 || !most.is_finite() {
        return Ok(0.0);
    }
    let mut halves: HashMap<[u32; 2], u32> = HashMap::new();
    loop {
        let mut is_done = true;
        for moves in [true, false] {
            for cut in cuts.iter_mut().filter(|cut| cut.moves == moves) {
                bench.job.check()?;
                is_done &= !once(places, cut, &mut halves, most);
            }
        }
        if is_done {
            return Ok(most);
        }
    }
}

/// Whether any was cut.
fn once(places: &mut Vec<V3>, cut: &mut Cut, halves: &mut HashMap<[u32; 2], u32>, most: f64) -> bool {
    let Cut {
        corners,
        triangles,
        is_flat,
        between,
        moves,
    } = cut;
    let before = triangles.len();
    let (mut next, mut flat) = (Vec::with_capacity(before), Vec::with_capacity(before));
    for (t, is_flat) in triangles.iter().zip(&*is_flat) {
        let mut mid = [None; 3];
        for k in 0..3 {
            let two = [t[k], t[(k + 1) % 3]];
            let key = |[a, b]: [u32; 2]| [a.min(b), a.max(b)];
            let ends = key(two.map(|c| corners.place[c as usize]));
            let [a, b] = ends.map(|p| places[p as usize]);
            let way = less(a, b);
            let place = match *moves && dot(way, way) > most * most {
                true => *halves.entry(ends).or_insert_with(|| {
                    places.push(times(plus(a, b, 1.0), 0.5));
                    places.len() as u32 - 1
                }),
                false => match halves.get(&ends) {
                    Some(place) => *place,
                    None => continue,
                },
            };
            let [a, b] = key(two);
            mid[k] = Some(*between.entry([a, b]).or_insert_with(|| corners.between(a, b, place)));
        }
        let first = next.len();
        let at = |k: usize| t[k % 3];
        match mid {
            [None, None, None] => next.push(*t),
            [Some(m), Some(n), Some(o)] => next.extend([[t[0], m, o], [m, t[1], n], [o, n, t[2]], [m, n, o]]),
            _ => {
                let whole = mid.iter().position(Option::is_none).unwrap_or(0);
                match (mid[(whole + 1) % 3], mid[(whole + 2) % 3]) {
                    (Some(n), Some(m)) => {
                        let [a, b, c] = [at(whole), at(whole + 1), at(whole + 2)];
                        next.extend([[a, b, n], [a, n, m], [m, n, c]]);
                    }
                    _ => {
                        let k = mid.iter().position(Option::is_some).unwrap_or(0);
                        let [a, b, c] = [at(k), at(k + 1), at(k + 2)];
                        next.extend(mid[k].map(|m| [[a, m, c], [m, b, c]]).into_iter().flatten());
                    }
                }
            }
        }
        flat.extend((first..next.len()).map(|_| *is_flat));
    }
    (*triangles, *is_flat) = (next, flat);
    triangles.len() > before
}

/// What a formula can read at the corners: see [`KNOWN`]. What hangs on who looks is 0.
struct Here {
    places: Vec<V3>,
    up: Vec<[f32; 3]>,
    rows: Vec<[f32; 3]>,
    wide: usize,
    columns: Vec<(Column, usize)>,
    object: Object,
    turn: [V3; 3],
    back: [V3; 3],
    step: f64,
}

impl Here {
    /// How far these go, in the object's own space.
    fn goes(&self, moves: &Evaluator, some: std::ops::Range<usize>) -> Vec<V3> {
        let reads: Vec<(Vec<f32>, usize)> = (0..moves.attributes())
            .map(|which| self.read(moves.attribute(which).unwrap_or_default(), some.clone()))
            .collect();
        let reads: Vec<Numbers> = (reads.iter())
            .map(|(numbers, size)| Numbers { numbers, size: *size })
            .collect();
        let all = moves
            .run(some.start as u64, some.len(), self.places.len() as u64, &reads)
            .remove(0);
        let own = |by: &[f32; 3]| {
            let by = way(&self.back, by.map(f64::from));
            if by.iter().all(|x| x.is_finite()) { by } else { [0.0; 3] }
        };
        all.as_chunks::<3>().0.iter().map(own).collect()
    }

    fn has(&self, name: &str) -> bool {
        KNOWN.iter().any(|k| k.0 == name)
            || ["random", "index"].contains(&name)
            || self.columns.iter().any(|(c, _)| *c.name == *name)
    }

    fn read(&self, name: &str, some: std::ops::Range<usize>) -> (Vec<f32>, usize) {
        let single = |v: V3| v.map(|x| x as f32);
        if let Some((column, first)) = self.columns.iter().find(|(c, _)| *c.name == *name) {
            let each = some.flat_map(|i| {
                let all = &self.rows[i * self.wide + first..][..column.threes()];
                let turned = |v: &[f32; 3]| match column.is_way {
                    true => single(way(&self.turn, v.map(f64::from))),
                    false => *v,
                };
                all.iter().flat_map(turned).take(column.size).collect::<Vec<_>>()
            });
            return (each.collect(), column.size);
        }
        let object = &self.object;
        let over = [0, 1, 2].map(|c| [0, 1, 2].map(|r| self.back[r][c]));
        let off = [0, 1, 2].map(|r| object.place[r][3]);
        let long = [0, 1, 2].map(|c| self.turn.iter().map(|r| r[c] * r[c]).sum::<f64>().sqrt());
        let world = |i: usize| -> Vec<f32> { single(plus(way(&self.turn, self.places[i]), off, 1.0)).into() };
        let faces = |i: usize| -> Vec<f32> { single(unit(way(&over, self.up[i].map(f64::from)), [0.0; 3])).into() };
        let all: Vec<Vec<f32>> = match name {
            "P" => some.map(world).collect(),
            "N" | "sh_ng" => some.map(faces).collect(),
            "obj_own" => some.map(|i| single(self.places[i]).into()).collect(),
            "sh_own" => some
                .map(|i| (0..3).map(|k| (self.places[i][k] * long[k]) as f32).collect())
                .collect(),
            _ => {
                let size = KNOWN.iter().find(|k| k.0 == name).map_or(1, |k| k.2.size());
                let one: Vec<f32> = match name {
                    "sh_step" => vec![self.step as f32],
                    "obj_place" => single(off).into(),
                    "obj_low" => object.low.into(),
                    "obj_size" => (0..3).map(|k| object.high[k] - object.low[k]).collect(),
                    "obj_color" => object.color[..3].into(),
                    "obj_alpha" => vec![object.color[3]],
                    "obj_index" | "index" => vec![object.index],
                    "obj_random" | "random" => vec![object.random],
                    "obj_x" => single(self.back[0]).into(),
                    "obj_y" => single(self.back[1]).into(),
                    "obj_z" => single(self.back[2]).into(),
                    "obj_back_x" => single(self.turn[0]).into(),
                    "obj_back_y" => single(self.turn[1]).into(),
                    "obj_back_z" => single(self.turn[2]).into(),
                    _ => vec![0.0; size],
                };
                some.map(|_| one.clone()).collect()
            }
        };
        let size = all.first().map_or(1, Vec::len);
        (all.concat(), size)
    }
}

#[cfg(test)]
pub(crate) fn bench() -> (Bench, impl Sized) {
    use orrastra_jobs::{Job, Jobs, Urgency};
    use orrastra_store::{Budget, Store};
    let folder = tempfile::tempdir().unwrap();
    let budget = Budget::new(1 << 30);
    let store = Store::new(folder.path().into(), false, &budget, 1 << 30, |_| None);
    let jobs = Jobs::new(4, &budget);
    let (to, from) = std::sync::mpsc::channel();
    let work = move |job: &Arc<Job>| Ok(to.send(job.clone())?);
    jobs.start("", "Test", Urgency::Hand, work, |_| {});
    let job = from.recv().unwrap();
    (Bench { job, store }, (folder, jobs))
}

/// A box of hard edges, of two materials that only one moves, has no gap anywhere, and lies as far out as the material says.
#[test]
fn what_is_moved_stays_closed() {
    let (bench, _all) = bench();
    let place: Vec<V3> = (0..8).map(|i| [i & 1, i >> 1 & 1, i >> 2].map(f64::from)).collect();
    let sides = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let triangles: Vec<[usize; 3]> = sides
        .iter()
        .flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]])
        .collect();
    let point: Vec<usize> = (0..8).collect();
    let by = Formula::attribute("N", ValueKind::Vector, [0.0; 3]) * 0.25;
    for and_bumps in [false, true] {
        let moves = Moves {
            by: by.clone(),
            and_bumps,
        };
        let how = Arc::new(Moved::new(moves, &Object::default()));
        let part = |triangles, how| Part {
            triangles,
            laid: vec![],
            columns: vec![],
            many: 0,
            how,
        };
        let faces = Faces {
            place: &place,
            point: &point,
            up: &|_| None,
            parts: vec![part(&triangles[2..], Some(how)), part(&triangles[..2], None)],
        };
        let made = moved(faces, [0.0; 3], &bench).unwrap();
        assert!(
            made[0].triangles.len() > 100_000 && made[1].triangles.len() > 500,
            "{}",
            made[1].triangles.len()
        );
        // each side of a triangle is there once more, the other way around
        let mut sides: HashMap<[[u32; 3]; 2], i32> = HashMap::new();
        let mut reach = [0f32; 3];
        for made in &made {
            for t in &made.triangles {
                let at = t.map(|p| made.points[p as usize].at);
                at.iter()
                    .for_each(|p| (0..3).for_each(|k| reach[k] = reach[k].max(p[k])));
                let at = at.map(|p| p.map(|x| (x + 0.0).to_bits()));
                for k in 0..3 {
                    let (a, b) = (at[k], at[(k + 1) % 3]);
                    *sides.entry([a.min(b), a.max(b)]).or_default() += if a < b { 1 } else { -1 };
                }
            }
        }
        assert!(sides.values().all(|n| *n == 0));
        assert!(reach.iter().all(|x| (x - 1250.0).abs() < 0.01), "{reach:?}");
    }
}

/// Objects that stand or are turned otherwise share what a material makes of their shape, where it can't be another one.
#[test]
fn what_is_the_same_everywhere_is_made_once() {
    let vector = |name: &str| Formula::attribute(name, ValueKind::Vector, [0.0; 3]);
    let (n, own) = (&vector("N"), vector("obj_own").pick(0));
    let turned = Object {
        place: [[0.0, -1.0, 0.0, 5.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0]],
        random: 0.3,
        ..Object::default()
    };
    let mut moved = Object::default();
    moved.place[0][3] = 2.0;
    let aside = Formula::vector([0.3, 0.0, 0.1]);
    let random = Formula::attribute("obj_random", ValueKind::Number, [0.0; 3]);
    for (by, moves, turns) in [
        (n * 0.1, true, true),
        (-(0.1 * own.clone()) * n + n * (own + 0.5), true, true),
        (aside.clone(), true, false),
        (n * 0.1 + aside, true, false),
        (n * n.pick(2), true, false),
        (n * vector("sh_tangent").pick(1), true, false),
        (n * vector("P").pick(0), false, false),
        (n * random, true, false),
    ] {
        let of = |object: &Object| {
            let by = by.to(ValueKind::Vector);
            Moved::new(Moves { by, and_bumps: false }, object)
        };
        let usual = of(&Object::default());
        assert_eq!((of(&moved) == usual, of(&turned) == usual), (moves, turns), "{by:?}");
    }
}
