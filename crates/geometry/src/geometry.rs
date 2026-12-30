// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_store::Block;

use crate::Bench;
use crate::bits::{Bits, BitsMaker};
use crate::column::{Column, ColumnKind, Cuts, Element};
use crate::formula::{Evaluator, Formula, Numbers, ValueKind};
use crate::rows::Rows;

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

    /// What one row is called.
    pub fn said(self) -> &'static str {
        match self {
            Domain::Point => "point",
            Domain::Corner => "corner",
            Domain::Face => "face",
            Domain::Whole => "whole",
        }
    }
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
    /// What its points can stand for: see [`crate::copies`].
    pub things: Arc<[Arc<Geometry>]>,
}

/// Which rows of an old geometry a new one takes.
pub enum Take {
    All,
    /// Each new row, by which it was. None at all leaves the new rows without attributes.
    These(Vec<u64>),
}

/// How a geometry is built from the rows of another.
pub struct Build {
    pub points: Take,
    pub corners: Take,
    pub faces: Take,
    /// The new point of each new corner.
    pub point: Vec<u64>,
    /// The first corner of each new face, and behind the last one the number of corners.
    pub start: Vec<u64>,
    pub closed: Vec<bool>,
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
            things: [].into(),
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
    pub fn blocks(&self) -> Box<dyn Iterator<Item = &Block> + '_> {
        let build = [&self.build.point, &self.build.start, &self.build.closed];
        let rows = Domain::ALL.into_iter().flat_map(|d| self.rows(d).columns());
        let own = rows.chain(build).flat_map(|c| c.blocks());
        Box::new(own.chain(self.things.iter().flat_map(|thing| thing.blocks())))
    }

    /// The box around its points, whatever they stand for.
    pub(crate) fn bounds_of_points(&self, bench: &Bench) -> Result<Option<[[f32; 3]; 2]>> {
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
        let kinds: Vec<ValueKind> = formulas.iter().map(Formula::kind).collect();
        let sizes: Vec<usize> = formulas.iter().map(Formula::size).collect();
        let (store, whole) = (bench.store.clone(), kinds.clone());
        let blocks: Vec<Vec<Block>> = self.worked_out(bench, domain, &formulas, move |_, made| {
            let put = made.iter().zip(&whole).map(|(numbers, kind)| match kind {
                ValueKind::Whole | ValueKind::Yes => store.put(bytemuck::cast_slice(&as_whole(numbers))),
                _ => store.put(bytemuck::cast_slice(numbers)),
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

    /// Works formulas out on every row and does something with the numbers of each block, for which it gets the first row too.
    /// Goes block by block.
    pub fn worked_out<T: Send + 'static>(
        &self,
        bench: &Bench,
        domain: Domain,
        formulas: &[Formula],
        with: impl Fn(u64, Vec<Vec<f32>>) -> Result<T> + Send + Sync + 'static,
    ) -> Result<Vec<T>> {
        let evaluator = Evaluator::new(formulas);
        let reads: Vec<Option<Column>> = evaluator
            .reads
            .iter()
            .map(|name| self.seen_from(bench, domain, name))
            .collect::<Result<_>>()?;
        let cuts = self.rows(domain).cuts.clone();
        bench.job.share(cuts.blocks(), move |i| {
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
            ensure!(
                made.iter().flatten().all(|x| x.is_finite()),
                "a value is not a number or is infinite somewhere (a power that is too large?)"
            );
            with(rows.start, made)
        })
    }

    /// What formulas give, all rows at once. Ask [`Bench::needs`] first.
    pub fn numbers<const N: usize>(&self, bench: &Bench, domain: Domain, of: [Formula; N]) -> Result<[Vec<f32>; N]> {
        let mut all: [Vec<f32>; N] = std::array::from_fn(|_| vec![]);
        for block in self.worked_out(bench, domain, &of, |_, made| Ok(made))? {
            all.iter_mut().zip(block).for_each(|(all, block)| all.extend(block));
        }
        Ok(all)
    }

    /// The rows where a formula is above 0.
    pub fn where_yes(&self, bench: &Bench, domain: Domain, only: &Formula) -> Result<Bits> {
        let blocks = self.worked_out(bench, domain, &[only.to(ValueKind::Yes)], |_, made| {
            Ok(BitsMaker::of(made[0].iter().map(|x| *x > 0.5)))
        })?;
        Ok(BitsMaker::joined(blocks))
    }

    /// The rows that a text names, as in the old app: `left` a group, `!left` what is not in it, `5`, `0-9` and `0-99:2` numbers,
    /// several of them with spaces between. A column of yes and no, or None when the text is empty, which means all.
    pub fn chosen(&self, bench: &Bench, domain: Domain, text: &str) -> Result<Option<Column>> {
        enum Word {
            Group(Column),
            Numbers(u64, u64, u64),
        }
        let rows = self.rows(domain);
        let mut words = vec![];
        for word in text.split_whitespace() {
            let name = word.strip_prefix('!').unwrap_or(word);
            let found = if name.starts_with(|c: char| c.is_ascii_digit()) {
                let numbers = numbers_in(name).ok_or_else(|| {
                    anyhow!("{name} is neither the name of a group nor numbers like 5, 0-9 or 0-99:2")
                })?;
                Word::Numbers(numbers.0, numbers.1, numbers.2)
            } else {
                let group = rows.group(name).cloned();
                Word::Group(group.ok_or_else(|| {
                    let there: Vec<&str> = rows.groups.iter().map(|(name, _)| &**name).collect();
                    let there = match there[..] {
                        [] => "there are none".into(),
                        _ => format!("there are: {}", there.join(", ")),
                    };
                    anyhow!("There is no {} group called {name}; {there}", domain.said())
                })?)
            };
            words.push((found, name.len() < word.len()));
        }
        if words.is_empty() {
            return Ok(None);
        }
        let made = Column::make_each(bench, &rows.cuts, 1, move |i, rows| {
            let mut all = vec![0u8; (rows.end - rows.start) as usize];
            for (word, not) in &words {
                let not = u8::from(*not);
                match word {
                    Word::Group(group) => group.block(i, |group: &[u8]| {
                        all.iter_mut().zip(group).for_each(|(a, g)| *a |= g ^ not);
                    })?,
                    Word::Numbers(from, to, step) => all.iter_mut().zip(rows.clone()).for_each(|(a, row)| {
                        let in_it = row >= *from && row <= *to && (row - from).is_multiple_of(*step);
                        *a |= u8::from(in_it) ^ not;
                    }),
                }
            }
            Ok(all)
        });
        made.map(Some)
    }

    /// Goes through the faces block by block: `with` gets the number of the first, the first corner of each and behind the last
    /// one where the next begins, and the points of all their corners.
    pub fn each_faces<T: Send + 'static>(
        &self,
        bench: &Bench,
        with: impl Fn(u64, &[u64], &[i64]) -> Result<T> + Send + Sync + 'static,
    ) -> Result<Vec<T>> {
        let (start, point) = (self.build.start.clone(), self.build.point.clone());
        let (faces, corners) = (self.faces.cuts.clone(), self.corners.cuts.clone());
        bench.job.share(faces.blocks(), move |i| {
            let mut starts: Vec<u64> = start.block(i, |all: &[i64]| all.iter().map(|s| *s as u64).collect())?;
            starts.push(if i + 1 < faces.blocks() {
                start.block(i + 1, |all: &[i64]| all[0] as u64)?
            } else {
                corners.rows()
            });
            let (from, to) = (starts[0], starts[starts.len() - 1]);
            let mut points = Vec::with_capacity((to - from) as usize);
            let mut at = from;
            while at < to {
                let block = corners.block_of(at);
                let here = corners.of(block);
                let end = here.end.min(to);
                point.block(block, |all: &[i64]| {
                    points.extend_from_slice(&all[(at - here.start) as usize..(end - here.start) as usize]);
                })?;
                at = end;
            }
            with(faces.of(i).start, &starts, &points)
        })
    }

    /// Without the points or faces that `keep` leaves out. A face goes with any of its points, and points go when all faces that
    /// used them do. Goes block by block.
    pub fn kept(&self, bench: &Bench, domain: Domain, keep: Bits) -> Result<Geometry> {
        let keep = Arc::new(keep);
        let mut new = self.clone();
        if domain == Domain::Point && self.faces.many() == 0 {
            new.points = self.points.kept(bench, &keep)?;
            return Ok(new);
        }
        let marks = || -> Arc<Vec<AtomicU64>> {
            let words = (self.points.many() as usize).div_ceil(64);
            Arc::new((0..words).map(|_| AtomicU64::new(0)).collect())
        };
        let (used, was_used) = (marks(), marks());
        let (on_points, keep_these, u, w) = (domain == Domain::Point, keep.clone(), used.clone(), was_used.clone());
        let blocks = self.each_faces(bench, move |first, starts, points| {
            let (mut faces, mut corners) = (BitsMaker::default(), BitsMaker::default());
            for (i, ends) in starts.windows(2).enumerate() {
                let own = &points[(ends[0] - starts[0]) as usize..(ends[1] - starts[0]) as usize];
                let stays = match on_points {
                    true => own.iter().all(|p| keep_these.get(*p as u64)),
                    false => keep_these.get(first + i as u64),
                };
                faces.push(stays);
                own.iter().for_each(|_| corners.push(stays));
                for p in own.iter().filter(|_| !on_points) {
                    let bit = 1 << (p % 64);
                    w[*p as usize / 64].fetch_or(bit, Ordering::Relaxed);
                    if stays {
                        u[*p as usize / 64].fetch_or(bit, Ordering::Relaxed);
                    }
                }
            }
            Ok((faces, corners))
        })?;
        let (faces, corners): (Vec<_>, Vec<_>) = blocks.into_iter().unzip();
        let (faces, corners) = (Arc::new(BitsMaker::joined(faces)), Arc::new(BitsMaker::joined(corners)));
        let points = match on_points {
            true => keep,
            false => {
                let words = used.iter().zip(was_used.iter());
                let words = words.map(|(u, w)| u.load(Ordering::Relaxed) | !w.load(Ordering::Relaxed));
                Arc::new(Bits::new(words.collect(), self.points.many()))
            }
        };
        new.points = self.points.kept(bench, &points)?;
        new.corners = self.corners.kept(bench, &corners)?;
        new.faces = self.faces.kept(bench, &faces)?;
        let point = self
            .build
            .point
            .kept(bench, &self.corners.cuts, &new.corners.cuts, &corners)?;
        let start = self
            .build
            .start
            .kept(bench, &self.faces.cuts, &new.faces.cuts, &faces)?;
        new.build = Faces {
            point: each_block(bench, &point, &new.corners.cuts, move |p: &i64| {
                points.before(*p as u64) as i64
            })?,
            start: each_block(bench, &start, &new.faces.cuts, move |s: &i64| {
                corners.before(*s as u64) as i64
            })?,
            closed: self
                .build
                .closed
                .kept(bench, &self.faces.cuts, &new.faces.cuts, &faces)?,
        };
        Ok(new)
    }

    /// Another geometry from rows of this one.
    pub fn rebuilt(&self, bench: &Bench, build: Build) -> Result<Geometry> {
        let take = |rows: &Rows, take: Take, many: usize| match take {
            Take::All => Ok(rows.clone()),
            Take::These(from) if from.is_empty() => Ok(Rows::new(Cuts::even(many as u64))),
            Take::These(from) => rows.picked(bench, &Arc::new(from)),
        };
        let mut new = self.clone();
        new.points = take(&self.points, build.points, 0)?;
        if new.points.many() == 0 {
            new.points = Geometry::empty().points;
        }
        new.corners = take(&self.corners, build.corners, build.point.len())?;
        new.faces = take(&self.faces, build.faces, build.closed.len())?;
        let whole = |all: Vec<u64>| all.into_iter().map(|x| x as i64).collect::<Vec<_>>();
        let mut start = whole(build.start);
        start.pop();
        new.build = Faces {
            point: Column::from_vec(bench, &new.corners.cuts, 1, whole(build.point))?,
            start: Column::from_vec(bench, &new.faces.cuts, 1, start)?,
            closed: Column::from_vec(
                bench,
                &new.faces.cuts,
                1,
                build.closed.into_iter().map(u8::from).collect::<Vec<_>>(),
            )?,
        };
        Ok(new)
    }

    /// Several as one. An attribute that some don't have is 0 or empty there.
    pub fn joined(bench: &Bench, all: &[Geometry]) -> Result<Geometry> {
        match all {
            [] => return Ok(Geometry::empty()),
            [one] => return Ok(one.clone()),
            _ => {}
        }
        let mut new = Geometry::empty();
        for domain in [Domain::Point, Domain::Corner, Domain::Face] {
            let rows: Vec<&Rows> = all.iter().map(|g| g.rows(domain)).collect();
            *new.rows_mut(domain) = Rows::joined(bench, &rows)?;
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
        new.join_copies(bench, all)?;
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
                    point: self.build.point.picked(bench, &new.corners.cuts, &corners)?,
                    start: Column::make(bench, &new.faces.cuts, 1, move |rows| {
                        Ok(start[rows.start as usize..rows.end as usize].to_vec())
                    })?,
                    closed: self.build.closed.picked(bench, &new.faces.cuts, &from)?,
                };
            }
            _ => bail!("only points and faces have an order"),
        }
        Ok(new)
    }

    /// The bytes [`Geometry::in_order`] holds at once, about.
    pub fn order_needs(&self, domain: Domain) -> u64 {
        match domain {
            Domain::Point => 16 * self.points.many() + self.points.biggest(),
            _ => {
                let rows = 16 * self.faces.many() + 16 * self.corners.many();
                rows + self.faces.biggest().max(self.corners.biggest())
            }
        }
    }

    /// The first corner of each face, and behind the last one the number of corners.
    pub fn starts(&self) -> Result<Vec<u64>> {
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

/// Numbers rounded, halves up.
fn as_whole(numbers: &[f32]) -> Vec<i64> {
    numbers.iter().map(|x| (f64::from(*x) + 0.5).floor() as i64).collect()
}

/// `5`, `0-9` or `0-99:2`: the first, the last and how far apart.
fn numbers_in(word: &str) -> Option<(u64, u64, u64)> {
    let number = |text: &str| -> Option<u64> {
        let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| text.parse().unwrap_or(u64::MAX))
    };
    let (ends, step) = match word.split_once(':') {
        Some((ends, step)) => (ends, number(step).filter(|s| *s > 0)?),
        None => (word, 1),
    };
    let (from, to) = match ends.split_once('-') {
        Some((from, to)) => (number(from)?, number(to)?),
        None => (number(ends)?, number(ends)?),
    };
    Some((from, to, step))
}
