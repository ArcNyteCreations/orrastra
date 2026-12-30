// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Arc;

use anyhow::{Result, bail, ensure};
use orrastra_store::Block;

use crate::column::{Column, ColumnKind, Cuts, Element};
use crate::formula::{Evaluator, Formula, Numbers, ValueKind};
use crate::{BLOCK, Bench};

/// Which part of a geometry an attribute belongs to. Blender's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    Point,
    /// A corner of a face or a point of a curve: a point as one of them uses it.
    Corner,
    /// A face or a curve.
    Face,
    /// One value for all of it.
    Whole,
}

impl Domain {
    pub const ALL: [Domain; 4] = [Domain::Point, Domain::Corner, Domain::Face, Domain::Whole];
}

/// A number for each row that stays with it, whatever is moved, sorted or taken away before it.
#[derive(Clone)]
pub enum Ids {
    /// The number each row was made with is its place.
    Places,
    Kept(Column),
}

impl Ids {
    /// Of the rows of one block.
    pub fn block(&self, cuts: &Cuts, i: usize) -> Result<Vec<i64>> {
        match self {
            Ids::Places => Ok(cuts.of(i).map(|row| row as i64).collect()),
            Ids::Kept(ids) => ids.block(i, |ids: &[i64]| ids.to_vec()),
        }
    }
}

/// The points, corners or faces of a geometry with their attributes.
#[derive(Clone)]
pub struct Rows {
    pub cuts: Cuts,
    pub ids: Ids,
    /// By name.
    pub attributes: Vec<(Arc<str>, Column)>,
}

impl Rows {
    pub fn new(cuts: Cuts) -> Rows {
        Rows {
            cuts,
            ids: Ids::Places,
            attributes: vec![],
        }
    }

    pub fn many(&self) -> u64 {
        self.cuts.rows()
    }

    pub fn get(&self, name: &str) -> Option<&Column> {
        self.attributes.iter().find(|(n, _)| **n == *name).map(|(_, c)| c)
    }

    pub fn set(&mut self, name: &str, column: Column) {
        match self.attributes.binary_search_by(|(n, _)| (**n).cmp(name)) {
            Ok(i) => self.attributes[i].1 = column,
            Err(i) => self.attributes.insert(i, (name.into(), column)),
        }
    }

    fn columns(&self) -> impl Iterator<Item = &Column> {
        let ids = match &self.ids {
            Ids::Kept(ids) => Some(ids),
            Ids::Places => None,
        };
        self.attributes.iter().map(|(_, c)| c).chain(ids)
    }

    /// These rows in another order, or some of them: `from` says for each new row which it was. Holds a column at a time.
    fn picked(&self, bench: &Bench, from: &Arc<Vec<u64>>) -> Result<Rows> {
        let cuts = Cuts::even(from.len() as u64);
        let attributes = self.attributes.iter().map(|(name, column)| {
            let column = match column.kind {
                ColumnKind::Real(_) => picked::<f32>(bench, column, &cuts, from),
                ColumnKind::Whole => picked::<i64>(bench, column, &cuts, from),
                ColumnKind::Yes => picked::<u8>(bench, column, &cuts, from),
            };
            Ok((name.clone(), column?))
        });
        let attributes = attributes.collect::<Result<_>>()?;
        let ids = match &self.ids {
            Ids::Kept(ids) => picked::<i64>(bench, ids, &cuts, from)?,
            Ids::Places => {
                let from = from.clone();
                let ids = move |rows: std::ops::Range<u64>| {
                    Ok(from[rows.start as usize..rows.end as usize]
                        .iter()
                        .map(|r| *r as i64)
                        .collect())
                };
                Column::make::<i64>(bench, &cuts, 1, ids)?
            }
        };
        Ok(Rows {
            cuts,
            ids: Ids::Kept(ids),
            attributes,
        })
    }
}

fn picked<T: Element>(bench: &Bench, column: &Column, cuts: &Cuts, from: &Arc<Vec<u64>>) -> Result<Column> {
    let (all, from, size) = (column.all::<T>()?, from.clone(), column.size());
    Column::make(bench, cuts, size, move |rows| {
        let from = &from[rows.start as usize..rows.end as usize];
        Ok(from
            .iter()
            .flat_map(|r| &all[*r as usize * size..][..size])
            .copied()
            .collect())
    })
}

/// How points make faces and curves.
#[derive(Clone)]
pub struct Faces {
    /// For each corner, its point.
    pub point: Column,
    /// For each face, its first corner. The others follow it.
    pub start: Column,
    /// For each face, whether its end joins its start. A curve that doesn't is open.
    pub closed: Column,
}

/// Points, and the faces and curves they make.
#[derive(Clone)]
pub struct Geometry {
    pub points: Rows,
    pub corners: Rows,
    pub faces: Rows,
    pub whole: Rows,
    pub build: Faces,
}

impl Geometry {
    /// Nothing but these points, which stand at `place`.
    pub fn points(place: Column, cuts: Cuts) -> Geometry {
        let mut points = Rows::new(cuts);
        points.set("P", place);
        let none = |kind| Column::from_blocks(kind, vec![]);
        Geometry {
            points,
            corners: Rows::new(Cuts::default()),
            faces: Rows::new(Cuts::default()),
            whole: Rows::new(Cuts::even(1)),
            build: Faces {
                point: none(ColumnKind::Whole),
                start: none(ColumnKind::Whole),
                closed: none(ColumnKind::Yes),
            },
        }
    }

    pub fn empty() -> Geometry {
        Geometry::points(Column::from_blocks(ColumnKind::Real(3), vec![]), Cuts::default())
    }

    pub fn with_faces(mut self, build: Faces, corners: Cuts, faces: Cuts) -> Geometry {
        (self.corners, self.faces, self.build) = (Rows::new(corners), Rows::new(faces), build);
        self
    }

    pub fn rows(&self, domain: Domain) -> &Rows {
        match domain {
            Domain::Point => &self.points,
            Domain::Corner => &self.corners,
            Domain::Face => &self.faces,
            Domain::Whole => &self.whole,
        }
    }

    pub fn rows_mut(&mut self, domain: Domain) -> &mut Rows {
        match domain {
            Domain::Point => &mut self.points,
            Domain::Corner => &mut self.corners,
            Domain::Face => &mut self.faces,
            Domain::Whole => &mut self.whole,
        }
    }

    /// All the blocks it is made of. Some may be there more than once.
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        let build = [&self.build.point, &self.build.start, &self.build.closed];
        let rows = Domain::ALL.into_iter().flat_map(|d| self.rows(d).columns());
        rows.chain(build).flat_map(|c| c.blocks())
    }

    /// The box around its points.
    pub fn bounds(&self, bench: &Bench) -> Result<Option<[[f32; 3]; 2]>> {
        let place = self.points.get("P").expect("points have a place").clone();
        let boxes = bench.job.share(place.blocks().len(), move |i| {
            place.block(i, |rows: &[f32]| {
                let mut all = [[f32::MAX; 3], [f32::MIN; 3]];
                for row in rows.as_chunks::<3>().0 {
                    for k in 0..3 {
                        (all[0][k], all[1][k]) = (all[0][k].min(row[k]), all[1][k].max(row[k]));
                    }
                }
                all
            })
        })?;
        Ok(boxes.into_iter().reduce(|a, b| {
            [
                std::array::from_fn(|k| a[0][k].min(b[0][k])),
                std::array::from_fn(|k| a[1][k].max(b[1][k])),
            ]
        }))
    }

    /// What formulas give on each row, or a formula on `only` the rows where it is not 0, as attributes of these names. Goes
    /// block by block, so any number of rows will do; only what one of the formulas reads from another domain has to be there
    /// as a whole.
    pub fn set(
        &self,
        bench: &Bench,
        domain: Domain,
        all: &[(&str, Formula)],
        only: Option<&Formula>,
    ) -> Result<Geometry> {
        let mut formulas = vec![];
        for (name, formula) in all {
            formula.check()?;
            let formula = match *name {
                "P" if domain == Domain::Point && formula.size() != 3 => formula.to(ValueKind::Vector),
                _ => formula.clone(),
            };
            formulas.push(match only {
                None => formula,
                // what is left out keeps what it had
                Some(only) => {
                    let had = Formula::attribute(name, formula.kind(), [0.0; 3]);
                    only.to(ValueKind::Yes).choose(&formula, &had)
                }
            });
        }
        let evaluator = Evaluator::new(&formulas);
        let reads: Vec<Option<Column>> = evaluator
            .reads
            .iter()
            .map(|name| self.seen_from(bench, domain, name))
            .collect::<Result<_>>()?;
        let kinds: Vec<ValueKind> = formulas.iter().map(Formula::kind).collect();
        let sizes: Vec<usize> = formulas.iter().map(Formula::size).collect();
        let (cuts, store, whole) = (self.rows(domain).cuts.clone(), bench.store.clone(), kinds.clone());
        let blocks: Vec<Vec<Block>> = bench.job.share(cuts.blocks(), move |i| {
            let mut held = vec![];
            for column in &reads {
                held.push(match column {
                    Some(c) => Some((c.reals(i, <[f32]>::to_vec)?, c.size())),
                    None => None,
                });
            }
            let inputs: Vec<Option<Numbers>> = held
                .iter()
                .map(|h| {
                    let (numbers, size) = h.as_ref()?;
                    Some(Numbers { numbers, size: *size })
                })
                .collect();
            let rows = cuts.of(i);
            let made = evaluator.run(rows.start, (rows.end - rows.start) as usize, &inputs);
            let put = made.iter().zip(&whole).map(|(numbers, kind)| {
                ensure!(
                    numbers.iter().all(|x| x.is_finite()),
                    "a value is not a number or is infinite somewhere (a power that is too large?)"
                );
                match kind {
                    ValueKind::Whole | ValueKind::Yes => {
                        let whole: Vec<i64> = numbers.iter().map(|x| (f64::from(*x) + 0.5).floor() as i64).collect();
                        store.put(bytemuck::cast_slice(&whole))
                    }
                    _ => store.put(bytemuck::cast_slice(numbers)),
                }
            });
            put.collect()
        })?;
        let mut new = self.clone();
        for (k, (name, _)) in all.iter().enumerate() {
            let kind = match kinds[k] {
                ValueKind::Whole | ValueKind::Yes => ColumnKind::Whole,
                _ => ColumnKind::Real(sizes[k]),
            };
            let column = Column::from_blocks(kind, blocks.iter().map(|b| b[k].clone()).collect());
            new.rows_mut(domain).set(name, column);
        }
        Ok(new)
    }

    /// Several as one. An attribute that some don't have is 0 there.
    pub fn joined(bench: &Bench, all: &[Geometry]) -> Result<Geometry> {
        match all {
            [] => return Ok(Geometry::empty()),
            [one] => return Ok(one.clone()),
            _ => {}
        }
        let mut new = Geometry::empty();
        for domain in [Domain::Point, Domain::Corner, Domain::Face] {
            let rows: Vec<&Rows> = all.iter().map(|g| g.rows(domain)).collect();
            *new.rows_mut(domain) = join_rows(bench, &rows)?;
        }
        for (name, column) in all.iter().rev().flat_map(|g| &g.whole.attributes) {
            new.whole.set(name, column.clone()); // of several that have it, the first counts
        }
        let (mut point, mut start, mut closed) = (vec![], vec![], vec![]);
        let (mut points, mut corners) = (0, 0);
        for g in all {
            point.push(moved(bench, &g.build.point, &g.corners.cuts, points)?);
            start.push(moved(bench, &g.build.start, &g.faces.cuts, corners)?);
            closed.push(g.build.closed.clone());
            (points, corners) = (points + g.points.many() as i64, corners + g.corners.many() as i64);
        }
        new.build = Faces {
            point: Column::joined(&point),
            start: Column::joined(&start),
            closed: Column::joined(&closed),
        };
        Ok(new)
    }

    /// Its points or its faces in the order of `from`, which says for each new one which it was.
    pub fn in_order(&self, bench: &Bench, domain: Domain, from: Vec<u64>) -> Result<Geometry> {
        let from = Arc::new(from);
        let mut new = self.clone();
        match domain {
            Domain::Point => {
                new.points = self.points.picked(bench, &from)?;
                let mut back = vec![0; from.len()];
                for (new, old) in from.iter().enumerate() {
                    back[*old as usize] = new as i64;
                }
                let old = self.build.point.clone();
                let cuts = self.corners.cuts.clone();
                new.build.point = Column::make(bench, &cuts.clone(), 1, move |rows| {
                    let i = (0..cuts.blocks()).find(|i| cuts.of(*i) == rows).expect("cut alike");
                    old.block(i, |all: &[i64]| all.iter().map(|p| back[*p as usize]).collect())
                })?;
            }
            Domain::Face => {
                let starts = self.starts()?;
                let mut corners = Vec::with_capacity(self.corners.many() as usize);
                let mut start = Vec::with_capacity(from.len());
                for face in from.iter() {
                    start.push(corners.len() as i64);
                    corners.extend(starts[*face as usize]..starts[*face as usize + 1]);
                }
                let corners = Arc::new(corners);
                new.faces = self.faces.picked(bench, &from)?;
                new.corners = self.corners.picked(bench, &corners)?;
                new.build = Faces {
                    point: picked::<i64>(bench, &self.build.point, &new.corners.cuts, &corners)?,
                    start: Column::make(bench, &new.faces.cuts, 1, move |rows| {
                        Ok(start[rows.start as usize..rows.end as usize].to_vec())
                    })?,
                    closed: picked::<u8>(bench, &self.build.closed, &new.faces.cuts, &from)?,
                };
            }
            _ => bail!("only points and faces have an order"),
        }
        Ok(new)
    }

    /// The bytes [`Geometry::in_order`] holds at once, about.
    pub fn order_needs(&self, domain: Domain) -> u64 {
        let biggest = |rows: &Rows| rows.columns().map(Column::bytes).max().unwrap_or(0);
        match domain {
            Domain::Point => 16 * self.points.many() + biggest(&self.points),
            _ => {
                let rows = 16 * self.faces.many() + 16 * self.corners.many();
                rows + biggest(&self.faces).max(biggest(&self.corners))
            }
        }
    }

    /// The first corner of each face, and behind the last one the number of corners.
    pub(crate) fn starts(&self) -> Result<Vec<u64>> {
        let starts: Vec<i64> = self.build.start.all()?;
        let end = self.corners.many();
        Ok(starts.into_iter().map(|s| s as u64).chain([end]).collect())
    }
}

/// These numbers and `by` more.
fn moved(bench: &Bench, numbers: &Column, cuts: &Cuts, by: i64) -> Result<Column> {
    if by == 0 {
        return Ok(numbers.clone());
    }
    each_block(bench, numbers, cuts, move |x: &i64| x + by)
}

fn each_block<T: Element>(
    bench: &Bench,
    column: &Column,
    cuts: &Cuts,
    each: impl Fn(&T) -> T + Send + Sync + 'static,
) -> Result<Column> {
    let (old, store) = (column.clone(), bench.store.clone());
    debug_assert_eq!(cuts.blocks(), old.blocks().len());
    let blocks = bench.job.share(cuts.blocks(), move |i| {
        let new: Vec<T> = old.block(i, |all: &[T]| all.iter().map(&each).collect())?;
        store.put(bytemuck::cast_slice(&new))
    })?;
    Ok(Column::from_blocks(column.kind, blocks))
}

fn join_rows(bench: &Bench, all: &[&Rows]) -> Result<Rows> {
    let mut new = Rows::new(Cuts::joined(all.iter().map(|r| &r.cuts)));
    let mut ids = vec![];
    for (input, rows) in all.iter().enumerate() {
        let (old, cuts) = (rows.ids.clone(), rows.cuts.clone());
        let store = bench.store.clone();
        let blocks = bench.job.share(rows.cuts.blocks(), move |i| {
            let ids: Vec<i64> = old
                .block(&cuts, i)?
                .into_iter()
                .map(|id| joined_id(id, input))
                .collect();
            store.put(bytemuck::cast_slice(&ids))
        })?;
        ids.push(Column::from_blocks(ColumnKind::Whole, blocks));
    }
    new.ids = Ids::Kept(Column::joined(&ids));
    let kinds = all.iter().flat_map(|r| &r.attributes).map(|(n, c)| (n, c.kind));
    for (name, kind) in kinds {
        if new.get(name).is_some() {
            continue;
        }
        let mut columns = vec![];
        for rows in all {
            columns.push(match rows.get(name) {
                Some(c) if c.kind == kind => c.clone(),
                Some(c) => bail!(
                    "{name} holds {} on one input and {} on another; make them the same first",
                    said(kind),
                    said(c.kind)
                ),
                None => nothing(bench, kind, &rows.cuts)?,
            });
        }
        new.set(name, Column::joined(&columns));
    }
    Ok(new)
}

fn said(kind: ColumnKind) -> String {
    match kind {
        ColumnKind::Real(1) => "a number".into(),
        ColumnKind::Real(n) => format!("{n} numbers"),
        ColumnKind::Whole => "a whole number".into(),
        ColumnKind::Yes => "yes or no".into(),
    }
}

/// Zeros. Blocks of the same length are one block.
fn nothing(bench: &Bench, kind: ColumnKind, cuts: &Cuts) -> Result<Column> {
    let row = match kind {
        ColumnKind::Real(n) => 4 * n,
        ColumnKind::Whole => 8,
        ColumnKind::Yes => 1,
    };
    let zeros = vec![0u8; BLOCK as usize * row];
    let blocks = (0..cuts.blocks()).map(|i| {
        let rows = cuts.of(i);
        bench.store.put(&zeros[..(rows.end - rows.start) as usize * row])
    });
    Ok(Column::from_blocks(kind, blocks.collect::<Result<_>>()?))
}

/// The id of a row that came from this input of a join. Rows of one input keep different ids, for nothing here loses anything;
/// two of different inputs get the same by chance only (for a hundred million rows, once in 4,000 joins).
fn joined_id(id: i64, input: usize) -> i64 {
    // the end of SplitMix64, a stir that can be undone
    let mut x = (id as u64).wrapping_add((input as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) as i64
}
