// SPDX-License-Identifier: GPL-3.0-or-later
use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use anyhow::Result;
use bytemuck::Pod;
use orrastra_store::Block;

use crate::Bench;

/// The most rows in a block.
pub const BLOCK: u64 = 65_536;

/// What a row of a column holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    /// This many numbers with decimals: 3 for a place.
    Real(usize),
    Whole,
    /// Yes or no.
    Yes,
}

impl ColumnKind {
    /// As it is written down.
    pub fn number(self) -> u64 {
        match self {
            ColumnKind::Whole => 0,
            ColumnKind::Yes => 1,
            ColumnKind::Real(size) => 1 + size as u64,
        }
    }

    pub fn from_number(number: u64) -> Option<ColumnKind> {
        Some(match number {
            0 => ColumnKind::Whole,
            1 => ColumnKind::Yes,
            more => ColumnKind::Real(usize::try_from(more - 1).ok()?),
        })
    }
}

/// A number as blocks hold it.
pub trait Element: Pod + Send + Sync {
    /// The kind of column with `size` of them in a row.
    fn kind(size: usize) -> ColumnKind;
}

impl Element for f32 {
    fn kind(size: usize) -> ColumnKind {
        ColumnKind::Real(size)
    }
}

impl Element for i64 {
    fn kind(_: usize) -> ColumnKind {
        ColumnKind::Whole
    }
}

/// 1 for yes, 0 for no.
impl Element for u8 {
    fn kind(_: usize) -> ColumnKind {
        ColumnKind::Yes
    }
}

/// How rows are cut into blocks: the end of each. All columns of the same rows are cut alike.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cuts(Arc<[u64]>);

impl Cuts {
    pub fn even(rows: u64) -> Cuts {
        Cuts((1..=rows.div_ceil(BLOCK)).map(|i| (i * BLOCK).min(rows)).collect())
    }

    /// The end of each block. None when they don't go up.
    pub(crate) fn from_ends(ends: Vec<u64>) -> Option<Cuts> {
        ends.is_sorted().then(|| Cuts(ends.into()))
    }

    pub fn rows(&self) -> u64 {
        self.0.last().copied().unwrap_or(0)
    }

    pub fn blocks(&self) -> usize {
        self.0.len()
    }

    pub fn of(&self, block: usize) -> Range<u64> {
        let from = if block == 0 { 0 } else { self.0[block - 1] };
        from..self.0[block]
    }

    pub(crate) fn joined<'a>(all: impl Iterator<Item = &'a Cuts>) -> Cuts {
        let mut before = 0;
        let mut ends = vec![];
        for cuts in all {
            ends.extend(cuts.0.iter().map(|end| before + end));
            before += cuts.rows();
        }
        Cuts(ends.into())
    }
}

/// One value for each row, in blocks. A copy shares them.
#[derive(Clone)]
pub struct Column {
    pub kind: ColumnKind,
    blocks: Arc<[Block]>,
}

impl Column {
    /// Made block by block, on all threads that are free. `make` gives the rows it is asked for, `size` numbers each.
    pub fn make<T: Element>(
        bench: &Bench,
        cuts: &Cuts,
        size: usize,
        make: impl Fn(Range<u64>) -> Result<Vec<T>> + Send + Sync + 'static,
    ) -> Result<Column> {
        let (store, cut) = (bench.store.clone(), cuts.clone());
        let blocks = bench.job.share(cuts.blocks(), move |i| {
            let rows = cut.of(i);
            let many = (rows.end - rows.start) as usize * size;
            let made = make(rows)?;
            assert_eq!(made.len(), many, "a block has all of its rows");
            store.put(bytemuck::cast_slice(&made))
        })?;
        Ok(Column {
            kind: T::kind(size),
            blocks: blocks.into(),
        })
    }

    /// From blocks that were put for these rows, one after the other.
    pub(crate) fn from_blocks(kind: ColumnKind, blocks: Vec<Block>) -> Column {
        Column {
            kind,
            blocks: blocks.into(),
        }
    }

    /// The columns one under the other, with the blocks they have. All are of one kind.
    pub(crate) fn joined(all: &[Column]) -> Column {
        Column {
            kind: all[0].kind,
            blocks: all.iter().flat_map(|c| c.blocks.iter().cloned()).collect(),
        }
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Bytes for all of it.
    pub fn bytes(&self) -> u64 {
        self.blocks.iter().map(|b| b.len() as u64).sum()
    }

    /// Does something with the rows of one block.
    pub fn block<T: Element, R>(&self, i: usize, with: impl FnOnce(&[T]) -> R) -> Result<R> {
        debug_assert_eq!(T::kind(self.size()), self.kind);
        let bytes = self.blocks[i].read()?;
        Ok(with(bytemuck::cast_slice(&bytes)))
    }

    /// Does something with the rows of one block as numbers with decimals, whatever they are.
    pub fn reals<R>(&self, i: usize, with: impl FnOnce(&[f32]) -> R) -> Result<R> {
        let bytes = self.blocks[i].read()?;
        let all: Cow<[f32]> = match self.kind {
            ColumnKind::Real(_) => Cow::Borrowed(bytemuck::cast_slice(&bytes)),
            ColumnKind::Whole => bytemuck::cast_slice::<_, i64>(&bytes)
                .iter()
                .map(|x| *x as f32)
                .collect(),
            ColumnKind::Yes => bytes.iter().map(|x| f32::from(*x)).collect(),
        };
        Ok(with(&all))
    }

    /// How many numbers a row has.
    pub fn size(&self) -> usize {
        match self.kind {
            ColumnKind::Real(n) => n,
            _ => 1,
        }
    }

    /// All of it in memory at once. Ask [`Bench::needs`] first.
    pub fn all<T: Element>(&self) -> Result<Vec<T>> {
        let mut all = Vec::with_capacity((self.bytes() / size_of::<T>() as u64) as usize);
        for i in 0..self.blocks.len() {
            self.block(i, |rows| all.extend_from_slice(rows))?;
        }
        Ok(all)
    }

    pub(crate) fn all_reals(&self) -> Result<Vec<f32>> {
        let mut all = vec![];
        for i in 0..self.blocks.len() {
            self.reals(i, |rows| all.extend_from_slice(rows))?;
        }
        Ok(all)
    }
}
