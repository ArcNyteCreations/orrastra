// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies that stay light. A geometry has a list of things, and each of its points can stand for one of them: the attribute
//! `instance` says which (-1 for a point that is only a point), and `axes_x`, `axes_y` and `axes_z` how it is turned and sized, as
//! the rows of a matrix. So whatever moves, sorts or deletes points does it to copies, and a million copies cost a million points.
//! The names are the old app's.

use std::sync::Arc;

use anyhow::{Result, ensure};

use crate::bits::BitsMaker;
use crate::vector::{Vector, cross, dot, plus};
use crate::{Bench, Bits, Column, ColumnKind, Cuts, Domain, Geometry, Rows};

pub const WHICH: &str = "instance";
/// Of a whole geometry: it only stands for something that is lost, which was called so.
pub const LOST: &str = "lost";
pub const AXES: [&str; 3] = ["axes_x", "axes_y", "axes_z"];
/// How fast points move, in meters for each second. Copies hand it on turned.
const VELOCITY: &str = "velocity";
/// Copies of copies of copies: more levels than this stay as they are.
pub const DEEPEST: usize = 16;
/// The most points that copies may become. Past that they would fill the disk before anyone could stop it.
pub const MOST: u64 = 1_000_000_000;

/// How something is turned and sized: the rows of a matrix.
pub type Turn = [Vector; 3];
pub const NO_TURN: Turn = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

pub fn turned(by: &Turn, v: Vector) -> Vector {
    by.map(|row| dot(row, v))
}

/// First `b`, then `a`.
pub fn both(a: &Turn, b: &Turn) -> Turn {
    a.map(|row| std::array::from_fn(|k| row[0] * b[0][k] + row[1] * b[1][k] + row[2] * b[2][k]))
}

/// Below 0 for one that mirrors.
pub fn volume(a: &Turn) -> f64 {
    dot(a[0], cross(a[1], a[2]))
}

/// How normals turn when a surface turns so.
pub fn for_normals(a: &Turn) -> Turn {
    let by = volume(a);
    if by.abs() < 1e-30 {
        return NO_TURN;
    }
    [cross(a[1], a[2]), cross(a[2], a[0]), cross(a[0], a[1])].map(|row| row.map(|x| x / by))
}

/// One copy, or a point that is none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Copy {
    /// Which of the things.
    pub thing: Option<usize>,
    pub place: Vector,
    pub turn: Turn,
}

impl Geometry {
    /// The copies of one block of points.
    pub fn copies_in(&self, i: usize) -> Result<Vec<Copy>> {
        let range = self.points.cuts.of(i);
        self.some_copies(i, 0..(range.end - range.start) as usize)
    }

    /// These points of a block, counted from its first.
    pub fn some_copies(&self, i: usize, rows: impl Iterator<Item = usize> + Clone) -> Result<Vec<Copy>> {
        let place = self.points.get("P").expect("points have a place");
        let mut all: Vec<Copy> = place.block(i, |all: &[f32]| {
            let all = all.as_chunks::<3>().0;
            let copy = |row: usize| Copy {
                thing: None,
                place: all[row].map(f64::from),
                turn: NO_TURN,
            };
            rows.clone().map(copy).collect()
        })?;
        if let Some(which) = self.points.get(WHICH).filter(|_| !self.things.is_empty()) {
            let there = |which: i64| (0..self.things.len() as i64).contains(&which).then_some(which as usize);
            let copies = all.iter_mut().zip(rows.clone());
            match which.kind {
                ColumnKind::Whole => which.block(i, |all: &[i64]| {
                    copies.for_each(|(copy, row)| copy.thing = there(all[row]));
                })?,
                _ => which.reals(i, |all| {
                    copies.for_each(|(copy, row)| copy.thing = there(all[row * which.size()] as i64));
                })?,
            }
        }
        for (k, name) in AXES.iter().enumerate() {
            let Some(axis) = self.points.get(name).filter(|c| c.size() == 3) else {
                continue;
            };
            axis.reals(i, |all_rows| {
                let axes = all_rows.as_chunks::<3>().0;
                let copies = all.iter_mut().zip(rows.clone());
                copies.for_each(|(copy, row)| copy.turn[k] = axes[row].map(f64::from));
            })?;
        }
        Ok(all)
    }

    /// Whether any of its points could stand for something.
    pub fn may_have_copies(&self) -> bool {
        !self.things.is_empty() && self.points.get(WHICH).is_some()
    }

    /// Which points stand for something.
    pub fn copied(&self, bench: &Bench) -> Result<Bits> {
        if !self.may_have_copies() {
            return Ok(Bits::same(false, self.points.many()));
        }
        let of = self.clone();
        let blocks = bench.job.share(self.points.cuts.blocks(), move |i| {
            let copies = of.copies_in(i)?;
            Ok(BitsMaker::of(copies.iter().map(|copy| copy.thing.is_some())))
        })?;
        Ok(BitsMaker::joined(blocks))
    }

    /// All points as copies, in memory at once.
    pub fn copies(&self, bench: &Bench) -> Result<Vec<Copy>> {
        bench.needs(self.points.many() * size_of::<Copy>() as u64)?;
        let of = self.clone();
        let blocks = bench.job.share(self.points.cuts.blocks(), move |i| of.copies_in(i))?;
        Ok(blocks.concat())
    }

    /// How many points stand for each thing.
    pub fn many_copies(&self, bench: &Bench) -> Result<Vec<u64>> {
        let mut many = vec![0; self.things.len()];
        if self.may_have_copies() {
            let of = self.clone();
            let blocks = bench.job.share(self.points.cuts.blocks(), move |i| {
                let mut many = vec![0; of.things.len()];
                for copy in of.copies_in(i)? {
                    copy.thing.into_iter().for_each(|thing| many[thing] += 1);
                }
                Ok(many)
            })?;
            blocks
                .into_iter()
                .flatten()
                .enumerate()
                .for_each(|(i, n)| many[i % self.things.len()] += n);
        }
        Ok(many)
    }

    /// Points, corners and faces when all copies are made real, without making them.
    pub fn real_rows(&self, bench: &Bench) -> Result<[u64; 3]> {
        self.real_rows_in(bench, DEEPEST)
    }

    fn real_rows_in(&self, bench: &Bench, depth: usize) -> Result<[u64; 3]> {
        let mut rows = [self.points.many(), self.corners.many(), self.faces.many()];
        if depth == 0 {
            return Ok(rows);
        }
        for (many, thing) in self.many_copies(bench)?.into_iter().zip(&*self.things) {
            rows[0] = rows[0].saturating_sub(many);
            if many > 0 {
                let each = thing.real_rows_in(bench, depth - 1)?;
                (0..3).for_each(|k| rows[k] = rows[k].saturating_add(each[k].saturating_mul(many)));
            }
        }
        Ok(rows)
    }

    /// The box around it, its copies too.
    pub fn bounds(&self, bench: &Bench) -> Result<Option<[[f32; 3]; 2]>> {
        if !self.may_have_copies() {
            return self.bounds_of_points(bench);
        }
        let boxes = self.things.iter().map(|thing| thing.bounds(bench));
        let (boxes, of) = (boxes.collect::<Result<Vec<_>>>()?, self.clone());
        let parts = bench.job.share(self.points.cuts.blocks(), move |i| {
            let mut all = [[f64::MAX; 3], [f64::MIN; 3]];
            for copy in of.copies_in(i)? {
                let around = match copy.thing {
                    None => Some([copy.place; 2]),
                    Some(thing) => boxes[thing].map(|b| copy.around(b)),
                };
                if let Some([low, high]) = around {
                    all[0] = std::array::from_fn(|k| all[0][k].min(low[k]));
                    all[1] = std::array::from_fn(|k| all[1][k].max(high[k]));
                }
            }
            Ok(all)
        })?;
        let all = parts.into_iter().reduce(|a, b| {
            [
                std::array::from_fn(|k| a[0][k].min(b[0][k])),
                std::array::from_fn(|k| a[1][k].max(b[1][k])),
            ]
        });
        Ok(all
            .filter(|b| b[0][0] <= b[1][0])
            .map(|b| b.map(|c| c.map(|x| x as f32))))
    }

    /// Points that stand for these things: which of them, and how each is turned.
    pub fn standing_for(
        mut self,
        bench: &Bench,
        things: Vec<Arc<Geometry>>,
        which: Vec<i64>,
        turns: &[Turn],
    ) -> Result<Geometry> {
        self.points
            .set(WHICH, Column::from_vec(bench, &self.points.cuts, 1, which)?);
        self.things = things.into();
        self.with_turns(bench, turns)
    }

    pub fn with_turns(mut self, bench: &Bench, turns: &[Turn]) -> Result<Geometry> {
        for (row, name) in AXES.iter().enumerate() {
            let axis = turns.iter().flat_map(|turn| turn[row].map(|x| x as f32)).collect();
            self.points
                .set(name, Column::from_vec(bench, &self.points.cuts, 3, axis)?);
        }
        Ok(self)
    }

    /// Only points again, with what is left of the attributes.
    pub fn without_copies(mut self) -> Geometry {
        self.things = [].into();
        for name in AXES.iter().chain([&WHICH]) {
            self.points.remove(name);
        }
        self
    }

    /// With all copies as points and faces of their own.
    pub fn real(&self, bench: &Bench) -> Result<Geometry> {
        self.real_in(bench, None, DEEPEST)
    }

    /// With the copies that `only` says as points and faces of their own, through so many levels of copies of copies.
    pub fn real_in(&self, bench: &Bench, only: Option<&Bits>, levels: usize) -> Result<Geometry> {
        if self.things.is_empty() {
            return Ok(self.clone());
        }
        let copies = self.copies(bench)?;
        let mut rows: Vec<Vec<u64>> = vec![vec![]; self.things.len()];
        for (row, copy) in copies.iter().enumerate() {
            if let Some(thing) = copy.thing.filter(|_| only.is_none_or(|only| only.get(row as u64))) {
                rows[thing].push(row as u64);
            }
        }
        let some = copies.iter().any(|copy| copy.thing.is_some());
        if rows.iter().all(Vec::is_empty) {
            let stay = some || only.is_some();
            return Ok(if stay {
                self.clone()
            } else {
                self.clone().without_copies()
            });
        }
        let many = self.real_rows(bench)?.into_iter().max().unwrap_or(0);
        ensure!(
            many <= MOST,
            "These copies would become {many} points or corners of their own; {MOST} is the most. Keep them as copies"
        );
        let mut parts = vec![];
        let mut stays = vec![true; copies.len()];
        rows.iter().flatten().for_each(|row| stays[*row as usize] = false);
        if stays.iter().any(|s| *s) || self.faces.many() > 0 {
            let rest = self.kept(bench, Domain::Point, Bits::of(stays.iter().copied()))?;
            let more = copies
                .iter()
                .zip(&stays)
                .any(|(copy, stays)| *stays && copy.thing.is_some());
            if rest.points.many() > 0 {
                parts.push(if more { rest } else { rest.without_copies() });
            }
        }
        let ids = self.points.ids.all(self.points.many())?;
        for (thing, rows) in self.things.iter().zip(rows) {
            let thing = match levels {
                0 | 1 => (**thing).clone(),
                _ => thing.real_in(bench, None, levels - 1)?,
            };
            if !rows.is_empty() && thing.points.many() > 0 {
                parts.push(self.spread(bench, &thing, &rows, &copies, &ids)?);
            }
        }
        alike(bench, &mut parts)?;
        let mut new = Geometry::joined(bench, &parts)?;
        for (name, column) in &self.whole.attributes {
            new.whole.set(name, column.clone());
        }
        Ok(new)
    }

    /// `thing` once for each of these rows, turned, sized and moved.
    fn spread(&self, bench: &Bench, thing: &Geometry, rows: &[u64], copies: &[Copy], ids: &[i64]) -> Result<Geometry> {
        let times: Arc<Vec<i64>> = Arc::new(rows.iter().map(|row| ids[*row as usize]).collect());
        let at: Arc<Vec<Copy>> = Arc::new(rows.iter().map(|row| copies[*row as usize]).collect());
        let mut new = thing.clone();
        // a mirrored copy goes round its faces the other way, so that they still look out
        let turn_back: Option<Turned> = match at.iter().any(|copy| volume(&copy.turn) < 0.0) {
            false => None,
            true => {
                let mut back = Vec::with_capacity(thing.corners.many() as usize);
                for ends in thing.starts()?.windows(2) {
                    back.extend((ends[0]..ends[1]).rev());
                }
                Some((at.iter().map(|copy| volume(&copy.turn) < 0.0).collect(), back.into()))
            }
        };
        new.points = thing.points.repeated(bench, &times, None)?;
        new.corners = thing.corners.repeated(bench, &times, turn_back.clone())?;
        new.faces = thing.faces.repeated(bench, &times, None)?;
        let (points, corners, faces) = (thing.points.many(), thing.corners.many(), thing.faces.many());
        let back = turn_back.clone();
        let (old, start) = (thing.build.point.all::<i64>()?, thing.build.start.all::<i64>()?);
        new.build.point = Column::make(bench, &new.corners.cuts, 1, move |rows| {
            let point = |row| {
                let (time, corner) = (row / corners, row % corners);
                old[corner_of(&back, time, corner) as usize] + (time * points) as i64
            };
            Ok(rows.map(point).collect())
        })?;
        new.build.start = Column::make(bench, &new.faces.cuts, 1, move |rows| {
            let start = |row| start[(row % faces) as usize] + (row / faces * corners) as i64;
            Ok(rows.map(start).collect())
        })?;
        new.build.closed = thing.build.closed.repeated(bench, &new.faces.cuts, faces, None)?;
        // places and directions
        let place = thing.points.get("P").expect("points have a place");
        new.points.set(
            "P",
            directed(bench, place, (&new.points.cuts, points, None), &at, |copy, p| {
                plus(copy.place, turned(&copy.turn, p), 1.0)
            })?,
        );
        for (domain, many) in [
            (Domain::Point, points),
            (Domain::Corner, corners),
            (Domain::Face, faces),
        ] {
            let vector = |name| thing.rows(domain).get(name).filter(|c| c.kind == ColumnKind::Real(3));
            let cuts = new.rows(domain).cuts.clone();
            let back = turn_back.clone().filter(|_| domain == Domain::Corner);
            if let Some(normal) = vector("N") {
                let away: Arc<Vec<Copy>> = Arc::new(
                    at.iter()
                        .map(|copy| Copy {
                            turn: for_normals(&copy.turn),
                            ..*copy
                        })
                        .collect(),
                );
                let normal = directed(bench, normal, (&cuts, many, back.clone()), &away, |copy, n| {
                    let n = turned(&copy.turn, n);
                    n.map(|x| x / dot(n, n).sqrt().max(1e-30))
                })?;
                new.rows_mut(domain).set("N", normal);
            }
            if let Some(speed) = vector("v") {
                let speed = directed(bench, speed, (&cuts, many, back), &at, |copy, v| turned(&copy.turn, v))?;
                new.rows_mut(domain).set("v", speed);
            }
        }
        let own = thing.points.get(VELOCITY).filter(|c| c.kind == ColumnKind::Real(3));
        let outer = self.points.get(VELOCITY).filter(|c| c.kind == ColumnKind::Real(3));
        if own.is_some() || outer.is_some() {
            let own = own.map(|c| c.all::<f32>()).transpose()?;
            let outer = outer.map(|c| c.all::<f32>()).transpose()?;
            let (at, rows) = (at.clone(), rows.to_vec());
            let speed = Column::make(bench, &new.points.cuts, 3, move |range| {
                let speed = |row: u64| {
                    let time = (row / points) as usize;
                    let mut speed = own.as_ref().map_or([0.0; 3], |own| {
                        turned(&at[time].turn, three(own, (row % points) as usize))
                    });
                    if let Some(outer) = &outer {
                        speed = plus(speed, three(outer, rows[time] as usize), 1.0);
                    }
                    speed.map(|x| x as f32)
                };
                Ok(range.flat_map(speed).collect())
            })?;
            new.points.set(VELOCITY, speed);
        }
        if thing.may_have_copies() {
            for name in AXES {
                if new.points.get(name).is_none() {
                    let row = AXES.iter().position(|n| *n == name).expect("one of them");
                    let same = Column::make(bench, &new.points.cuts, 3, move |rows| {
                        Ok(rows.flat_map(|_| NO_TURN[row].map(|x| x as f32)).collect())
                    })?;
                    new.points.set(name, same);
                }
            }
            let (inner, at) = (new.clone(), at.clone());
            let turns = bench.job.share(new.points.cuts.blocks(), move |i| {
                let from = inner.points.cuts.of(i).start;
                let turn = |(k, copy): (usize, Copy)| both(&at[((from + k as u64) / points) as usize].turn, &copy.turn);
                Ok(inner
                    .copies_in(i)?
                    .into_iter()
                    .enumerate()
                    .map(turn)
                    .collect::<Vec<Turn>>())
            })?;
            new = new.with_turns(bench, &turns.concat())?;
        }
        // what the point says goes to all of its copy, where the thing does not say it itself
        let has = |name: &str| {
            [Domain::Point, Domain::Corner, Domain::Face]
                .iter()
                .any(|d| thing.rows(*d).get(name).is_some())
        };
        let to: Arc<Vec<u64>> = Arc::new(rows.to_vec());
        for (name, column) in &self.points.attributes {
            let own = AXES.contains(&&**name) || [WHICH, "P", "N", VELOCITY].contains(&&**name);
            if !own && !has(name) {
                new.points
                    .set(name, column.spread_to(bench, &new.points.cuts, points, &to)?);
            }
        }
        for (name, column) in &self.points.groups {
            if thing.points.group(name).is_none() {
                new.points
                    .set_group(name, column.spread_to(bench, &new.points.cuts, points, &to)?);
            }
        }
        Ok(new)
    }

    /// After a join: the points of each input still stand for their own things.
    pub(crate) fn join_copies(&mut self, bench: &Bench, all: &[Geometry]) -> Result<()> {
        if all.iter().all(|g| g.things.is_empty()) {
            return Ok(());
        }
        let (mut things, mut which) = (vec![], vec![]);
        let mut turns: [Vec<Column>; 3] = Default::default();
        for g in all {
            let (of, before) = (g.clone(), things.len());
            let blocks = bench.job.share(g.points.cuts.blocks(), {
                let store = bench.store.clone();
                move |i| {
                    let copies = of.copies_in(i)?;
                    let which = copies
                        .iter()
                        .map(|copy| copy.thing.map_or(-1, |thing| (before + thing) as i64));
                    let mut put = vec![store.put(bytemuck::cast_slice(&which.collect::<Vec<i64>>()))?];
                    for row in 0..3 {
                        let axis = copies.iter().flat_map(|copy| copy.turn[row].map(|x| x as f32));
                        put.push(store.put(bytemuck::cast_slice(&axis.collect::<Vec<f32>>()))?);
                    }
                    Ok(put)
                }
            })?;
            let column = |k: usize, kind| Column::from_blocks(kind, blocks.iter().map(|b| b[k].clone()).collect());
            which.push(column(0, ColumnKind::Whole));
            (0..3).for_each(|row| turns[row].push(column(row + 1, ColumnKind::Real(3))));
            things.extend(g.things.iter().cloned());
        }
        self.things = things.into();
        self.points.set(WHICH, Column::joined(&which));
        for (name, column) in AXES.iter().zip(&turns) {
            self.points.set(name, Column::joined(column));
        }
        Ok(())
    }
}

impl Copy {
    /// The box round a box that is turned and placed so.
    pub fn around(&self, [low, high]: [[f32; 3]; 2]) -> [Vector; 2] {
        let middle = std::array::from_fn(|k| (f64::from(low[k]) + f64::from(high[k])) / 2.0);
        let half: Vector = std::array::from_fn(|k| (f64::from(high[k]) - f64::from(low[k])) / 2.0);
        let at = plus(self.place, turned(&self.turn, middle), 1.0);
        let reach = turned(&self.turn.map(|row| row.map(f64::abs)), half);
        [plus(at, reach, -1.0), plus(at, reach, 1.0)]
    }
}

/// Which times of a repeat go round their faces backwards, and the corner that takes the place of each one then.
pub(crate) type Turned = (Arc<[bool]>, Arc<[u64]>);

pub(crate) fn corner_of(turn: &Option<Turned>, time: u64, corner: u64) -> u64 {
    match turn {
        Some((back, corners)) if back[time as usize] => corners[corner as usize],
        _ => corner,
    }
}

fn three(all: &[f32], row: usize) -> Vector {
    std::array::from_fn(|k| f64::from(all[3 * row + k]))
}

/// The vectors of `many` rows, once for each copy and changed by it.
fn directed(
    bench: &Bench,
    column: &Column,
    (cuts, many, back): (&Cuts, u64, Option<Turned>),
    at: &Arc<Vec<Copy>>,
    each: impl Fn(&Copy, Vector) -> Vector + Send + Sync + 'static,
) -> Result<Column> {
    let (all, at) = (column.all_reals()?, at.clone());
    Column::make(bench, cuts, 3, move |rows| {
        let new = |row: u64| {
            let (time, row) = (row / many, row % many);
            each(&at[time as usize], three(&all, corner_of(&back, time, row) as usize)).map(|x| x as f32)
        };
        Ok(rows.flat_map(new).collect())
    })
}

impl Column {
    /// Each of these rows `many` times.
    fn spread_to(&self, bench: &Bench, cuts: &Cuts, many: u64, rows: &Arc<Vec<u64>>) -> Result<Column> {
        let from: Arc<Vec<u64>> = Arc::new(rows.to_vec());
        self.taken(bench, cuts, move |rows| {
            rows.map(|row| from[(row / many) as usize]).collect()
        })
    }

    /// The same numbers as another kind, as far as that goes: a number fills all of several, decimals are cut off, and between text
    /// and numbers nothing is left.
    fn as_kind(&self, bench: &Bench, kind: ColumnKind, cuts: &Cuts) -> Result<Column> {
        let (old, size) = (self.clone(), self.size());
        let new_size = match kind {
            ColumnKind::Real(n) => n,
            _ => 1,
        };
        if self.kind == ColumnKind::Text || kind == ColumnKind::Text {
            return Column::nothing(bench, kind, cuts);
        }
        let store = bench.store.clone();
        let blocks = bench.job.share(cuts.blocks(), move |i| {
            let new: Vec<f32> = old.reals(i, |all| {
                let row = |row: &[f32]| -> Vec<f32> {
                    let one = |k| {
                        if size == 1 {
                            row[0]
                        } else {
                            row.get(k).copied().unwrap_or(0.0)
                        }
                    };
                    (0..new_size).map(one).collect()
                };
                all.chunks_exact(size).flat_map(row).collect()
            })?;
            match kind {
                ColumnKind::Real(_) => store.put(bytemuck::cast_slice(&new)),
                ColumnKind::Whole => {
                    store.put(bytemuck::cast_slice(&new.iter().map(|x| *x as i64).collect::<Vec<_>>()))
                }
                _ => store.put(&new.iter().map(|x| u8::from(*x != 0.0)).collect::<Vec<_>>()),
            }
        })?;
        Ok(Column::from_blocks(kind, blocks))
    }
}

/// Attributes of one name become one kind, that of the first part, so that the parts can be joined.
fn alike(bench: &Bench, parts: &mut [Geometry]) -> Result<()> {
    for domain in [Domain::Point, Domain::Corner, Domain::Face] {
        let mut kinds: Vec<(Arc<str>, ColumnKind)> = vec![];
        for part in parts.iter_mut() {
            let rows: &mut Rows = part.rows_mut(domain);
            for (name, column) in rows.attributes.clone() {
                match kinds.iter().find(|(n, _)| *n == name) {
                    None => kinds.push((name, column.kind)),
                    Some((_, kind)) if *kind == column.kind => {}
                    Some((_, kind)) => rows.set(&name, column.as_kind(bench, *kind, &rows.cuts)?),
                }
            }
        }
    }
    Ok(())
}
