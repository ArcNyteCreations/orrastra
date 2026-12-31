// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows with their columns, and how they are picked, thrown out, repeated and joined.

use std::ops::Range;
use std::sync::Arc;

use anyhow::{Result, bail};
use orrastra_store::Block;

use crate::column::{Column, ColumnKind, Cuts, Element};
use crate::copies::{Turned, corner_of};
use crate::{BLOCK, Bench, Bits};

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

    /// Of these rows of one block, counted from its first.
    pub fn some(&self, cuts: &Cuts, i: usize, rows: impl Iterator<Item = usize>) -> Result<Vec<i64>> {
        match self {
            Ids::Places => Ok(rows.map(|row| (cuts.of(i).start + row as u64) as i64).collect()),
            Ids::Kept(ids) => ids.block(i, |ids: &[i64]| rows.map(|row| ids[row]).collect()),
        }
    }

    /// Of all rows at once.
    pub fn all(&self, rows: u64) -> Result<Vec<i64>> {
        match self {
            Ids::Places => Ok((0..rows as i64).collect()),
            Ids::Kept(ids) => ids.all(),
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
    /// Which rows are in each named group, by name. Of kind [`ColumnKind::Yes`].
    pub groups: Vec<(Arc<str>, Column)>,
}

fn put(all: &mut Vec<(Arc<str>, Column)>, name: &str, column: Column) {
    match all.binary_search_by(|(n, _)| (**n).cmp(name)) {
        Ok(i) => all[i].1 = column,
        Err(i) => all.insert(i, (name.into(), column)),
    }
}

fn find<'a>(all: &'a [(Arc<str>, Column)], name: &str) -> Option<&'a Column> {
    let i = all.binary_search_by(|(n, _)| (**n).cmp(name)).ok()?;
    Some(&all[i].1)
}

impl Rows {
    pub fn new(cuts: Cuts) -> Rows {
        Rows {
            cuts,
            ids: Ids::Places,
            attributes: vec![],
            groups: vec![],
        }
    }

    pub fn many(&self) -> u64 {
        self.cuts.rows()
    }

    pub fn get(&self, name: &str) -> Option<&Column> {
        find(&self.attributes, name)
    }

    pub fn set(&mut self, name: &str, column: Column) {
        put(&mut self.attributes, name, column);
    }

    pub fn remove(&mut self, name: &str) {
        self.attributes.retain(|(n, _)| **n != *name);
    }

    pub fn group(&self, name: &str) -> Option<&Column> {
        find(&self.groups, name)
    }

    pub fn set_group(&mut self, name: &str, column: Column) {
        debug_assert_eq!(column.kind, ColumnKind::Yes);
        put(&mut self.groups, name, column);
    }

    pub(crate) fn columns(&self) -> impl Iterator<Item = &Column> {
        let ids = match &self.ids {
            Ids::Kept(ids) => Some(ids),
            Ids::Places => None,
        };
        let named = self.attributes.iter().chain(&self.groups);
        named.map(|(_, c)| c).chain(ids)
    }

    /// The bytes of the biggest column.
    pub(crate) fn biggest(&self) -> u64 {
        self.columns().map(Column::bytes).max().unwrap_or(0)
    }

    fn each_column(&self, cuts: Cuts, ids: Column, new: impl Fn(&Column) -> Result<Column>) -> Result<Rows> {
        let all = |old: &[(Arc<str>, Column)]| -> Result<Vec<_>> {
            old.iter()
                .map(|(name, column)| Ok((name.clone(), new(column)?)))
                .collect()
        };
        Ok(Rows {
            cuts,
            ids: Ids::Kept(ids),
            attributes: all(&self.attributes)?,
            groups: all(&self.groups)?,
        })
    }

    /// These rows in another order, some of them, or some of them more than once: `from` says for each new row which it was.
    /// Each row again has an id of its own. Holds a column at a time.
    pub fn picked(&self, bench: &Bench, from: &Arc<Vec<u64>>) -> Result<Rows> {
        let cuts = Cuts::even(from.len() as u64);
        let mut again: Vec<u32> = vec![0; self.many() as usize];
        let mut ids = self.ids.all(self.many())?;
        let new = from.iter().map(|row| {
            let (id, times) = (ids[*row as usize], &mut again[*row as usize]);
            *times += 1;
            if *times == 1 {
                id
            } else {
                mixed_id(id, u64::from(*times))
            }
        });
        ids = new.collect();
        let ids = Column::from_vec(bench, &cuts, 1, ids)?;
        self.each_column(cuts.clone(), ids, |column| column.picked(bench, &cuts, from))
    }

    /// Only the rows that `keep` says, block by block.
    pub fn kept(&self, bench: &Bench, keep: &Arc<Bits>) -> Result<Rows> {
        let cuts = Cuts::even(keep.many());
        let ids = match &self.ids {
            Ids::Kept(ids) => ids.kept(bench, &self.cuts, &cuts, keep)?,
            Ids::Places => {
                let keep = keep.clone();
                Column::make(bench, &cuts, 1, move |rows| {
                    Ok(keep.rows(rows).into_iter().map(|r| r as i64).collect())
                })?
            }
        };
        self.each_column(cuts.clone(), ids, |column| column.kept(bench, &self.cuts, &cuts, keep))
    }

    /// All rows, `ids.len()` times one after the other. Those of each time are known by the id given for it.
    /// `back`: for corners of copies that are mirrored.
    pub(crate) fn repeated(&self, bench: &Bench, times: &Arc<Vec<i64>>, back: Option<Turned>) -> Result<Rows> {
        let cuts = Cuts::even(self.many() * times.len() as u64);
        let (own, times, many) = (self.ids.all(self.many())?, times.clone(), self.many());
        let turn = back.clone();
        let ids = Column::make(bench, &cuts, 1, move |rows| {
            let id = |row| {
                let time = row / many;
                let own = own[corner_of(&turn, time, row % many) as usize];
                mixed_id(own, times[time as usize] as u64)
            };
            Ok(rows.map(id).collect())
        })?;
        self.each_column(cuts.clone(), ids, |c| c.repeated(bench, &cuts, many, back.clone()))
    }

    /// Several one under the other. An attribute that some don't have is 0 or empty there.
    pub(crate) fn joined(bench: &Bench, all: &[&Rows]) -> Result<Rows> {
        let mut new = Rows::new(Cuts::joined(all.iter().map(|r| &r.cuts)));
        let mut ids = vec![];
        for (input, rows) in all.iter().enumerate() {
            let (old, cuts) = (rows.ids.clone(), rows.cuts.clone());
            let store = bench.store.clone();
            let blocks = bench.job.share(rows.cuts.blocks(), move |i| {
                let ids = old
                    .block(&cuts, i)?
                    .into_iter()
                    .map(|id| mixed_id(id, input as u64 + 1));
                store.put(bytemuck::cast_slice(&ids.collect::<Vec<i64>>()))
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
                        kind.said(),
                        c.kind.said()
                    ),
                    None => Column::nothing(bench, kind, &rows.cuts)?,
                });
            }
            new.set(name, Column::joined(&columns));
        }
        for (name, _) in all.iter().flat_map(|r| &r.groups) {
            if new.group(name).is_some() {
                continue;
            }
            let part = |rows: &&Rows| match rows.group(name) {
                Some(c) => Ok(c.clone()),
                None => Column::nothing(bench, ColumnKind::Yes, &rows.cuts),
            };
            let columns: Vec<Column> = all.iter().map(part).collect::<Result<_>>()?;
            new.set_group(name, Column::joined(&columns));
        }
        Ok(new)
    }
}

/// What a new column takes from an old one: for each row of a range, the row it was.
pub trait Taking: Fn(Range<u64>) -> Vec<u64> + Send + Sync + 'static {}
impl<T: Fn(Range<u64>) -> Vec<u64> + Send + Sync + 'static> Taking for T {}

impl Column {
    /// From numbers that are all here.
    pub fn from_vec<T: Element>(bench: &Bench, cuts: &Cuts, size: usize, all: Vec<T>) -> Result<Column> {
        assert_eq!(
            all.len() as u64,
            cuts.rows() * size as u64,
            "a column has all of its rows"
        );
        Column::make(bench, cuts, size, move |rows| {
            Ok(all[rows.start as usize * size..rows.end as usize * size].to_vec())
        })
    }

    /// The same value in each row, or 0, no or nothing.
    pub fn nothing(bench: &Bench, kind: ColumnKind, cuts: &Cuts) -> Result<Column> {
        let row = match kind {
            ColumnKind::Real(n) => 4 * n,
            ColumnKind::Whole => 8,
            ColumnKind::Yes => 1,
            ColumnKind::Text => {
                let empty: Arc<str> = "".into();
                return Column::texts(bench, cuts, move |rows| Ok(rows.map(|_| empty.clone()).collect()));
            }
        };
        let zeros = vec![0u8; BLOCK as usize * row];
        let blocks: Vec<Block> = (0..cuts.blocks())
            .map(|i| {
                let rows = cuts.of(i);
                bench.store.put(&zeros[..(rows.end - rows.start) as usize * row])
            })
            .collect::<Result<_>>()?;
        Ok(Column::from_blocks(kind, blocks))
    }

    /// Other rows than before, from any place in the old column, which is all in memory for that. One that the old column hasn't
    /// got becomes 0, no or nothing.
    pub fn picked(&self, bench: &Bench, cuts: &Cuts, from: &Arc<Vec<u64>>) -> Result<Column> {
        let from = from.clone();
        self.taken(bench, cuts, move |rows| {
            from[rows.start as usize..rows.end as usize].to_vec()
        })
    }

    pub(crate) fn repeated(&self, bench: &Bench, cuts: &Cuts, many: u64, back: Option<Turned>) -> Result<Column> {
        self.taken(bench, cuts, move |rows| {
            rows.map(|row| corner_of(&back, row / many, row % many)).collect()
        })
    }

    /// As [`Column::picked`], with a function that says for each range of new rows which the old ones are.
    pub fn taken(&self, bench: &Bench, cuts: &Cuts, take: impl Taking) -> Result<Column> {
        fn of<T: Element>(old: &Column, bench: &Bench, cuts: &Cuts, take: impl Taking) -> Result<Column> {
            let (all, size) = (old.all::<T>()?, old.size());
            Column::make(bench, cuts, size, move |rows| {
                let from = take(rows);
                let mut new = Vec::with_capacity(from.len() * size);
                for row in from {
                    match all
                        .get((row as usize).saturating_mul(size)..)
                        .and_then(|all| all.get(..size))
                    {
                        Some(row) => new.extend_from_slice(row),
                        None => new.resize(new.len() + size, T::zeroed()),
                    }
                }
                Ok(new)
            })
        }
        match self.kind {
            ColumnKind::Real(_) => of::<f32>(self, bench, cuts, take),
            ColumnKind::Whole => of::<i64>(self, bench, cuts, take),
            ColumnKind::Yes => of::<u8>(self, bench, cuts, take),
            ColumnKind::Text => {
                let (all, none): (_, Arc<str>) = (self.all_texts()?, "".into());
                Column::texts(bench, cuts, move |rows| {
                    let text = |row| all.get(row as usize).unwrap_or(&none).clone();
                    Ok(take(rows).into_iter().map(text).collect())
                })
            }
        }
    }

    pub(crate) fn kept(&self, bench: &Bench, old: &Cuts, new: &Cuts, keep: &Arc<Bits>) -> Result<Column> {
        fn of<T: Element>(column: &Column, bench: &Bench, old: &Cuts, new: &Cuts, keep: &Arc<Bits>) -> Result<Column> {
            let (column, old, keep, size) = (column.clone(), old.clone(), keep.clone(), column.size());
            Column::make(bench, new, size, move |rows| {
                let mut all = Vec::with_capacity((rows.end - rows.start) as usize * size);
                old.each(&keep.rows(rows), |i, first, rows| {
                    column.block(i, |block: &[T]| {
                        for row in rows {
                            all.extend_from_slice(&block[(row - first) as usize * size..][..size]);
                        }
                    })
                })?;
                Ok(all)
            })
        }
        match self.kind {
            ColumnKind::Real(_) => of::<f32>(self, bench, old, new, keep),
            ColumnKind::Whole => of::<i64>(self, bench, old, new, keep),
            ColumnKind::Yes => of::<u8>(self, bench, old, new, keep),
            ColumnKind::Text => {
                let (column, old, keep) = (self.clone(), old.clone(), keep.clone());
                Column::texts(bench, new, move |rows| {
                    let mut all = vec![];
                    old.each(&keep.rows(rows), |i, first, rows| {
                        let block = column.text_block(i)?;
                        all.extend(rows.iter().map(|row| block[(row - first) as usize].clone()));
                        Ok(())
                    })?;
                    Ok(all)
                })
            }
        }
    }
}

impl Cuts {
    /// Rows in their order, by the block they are in: its number, its first row, and those of the rows it has.
    pub(crate) fn each(&self, mut rows: &[u64], mut with: impl FnMut(usize, u64, &[u64]) -> Result<()>) -> Result<()> {
        while let Some(first) = rows.first() {
            let i = self.block_of(*first);
            let (here, more) = rows.split_at(rows.partition_point(|row| *row < self.of(i).end));
            with(i, self.of(i).start, here)?;
            rows = more;
        }
        Ok(())
    }
}

impl ColumnKind {
    /// What a row holds, in words.
    pub fn said(self) -> String {
        match self {
            ColumnKind::Real(1) => "a number".into(),
            ColumnKind::Real(n) => format!("{n} numbers"),
            ColumnKind::Whole => "a whole number".into(),
            ColumnKind::Yes => "yes or no".into(),
            ColumnKind::Text => "text".into(),
        }
    }
}

/// The id of a row that is there several times or came from one of several inputs, which `other` tells apart. Rows with the same
/// `other` keep different ids, for nothing here loses anything; two with different ones get the same by chance only (for a
/// hundred million rows, once in 4,000 joins).
pub fn mixed_id(id: i64, other: u64) -> i64 {
    // the end of SplitMix64, a stir that can be undone
    let mut x = (id as u64).wrapping_add(other.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) as i64
}
