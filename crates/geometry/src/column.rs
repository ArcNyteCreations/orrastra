// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use anyhow::{Result, bail, ensure};
use bytemuck::Pod;
use orrastra_store::Block;

use crate::bits::BitsMaker;
use crate::look::Loaded;
use crate::{Bench, Bits};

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
    /// A text, which most rows share with others. Goes in and out through [`Column::texts`].
    Text,
}

impl ColumnKind {
    /// As it is written down.
    pub fn number(self) -> u64 {
        match self {
            ColumnKind::Whole => 0,
            ColumnKind::Yes => 1,
            ColumnKind::Text => u64::MAX,
            ColumnKind::Real(size) => 1 + size as u64,
        }
    }

    pub fn from_number(number: u64) -> Option<ColumnKind> {
        Some(match number {
            0 => ColumnKind::Whole,
            1 => ColumnKind::Yes,
            u64::MAX => ColumnKind::Text,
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

    /// In which block a row is.
    pub fn block_of(&self, row: u64) -> usize {
        self.0.partition_point(|end| *end <= row)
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
        Column::make_each(bench, cuts, size, move |_, rows| make(rows))
    }

    /// As [`Column::make`], for what needs the number of the block too.
    pub fn make_each<T: Element>(
        bench: &Bench,
        cuts: &Cuts,
        size: usize,
        make: impl Fn(usize, Range<u64>) -> Result<Vec<T>> + Send + Sync + 'static,
    ) -> Result<Column> {
        let (store, cut) = (bench.store.clone(), cuts.clone());
        let blocks = bench.job.share(cuts.blocks(), move |i| {
            let rows = cut.of(i);
            let many = (rows.end - rows.start) as usize * size;
            let made = make(i, rows)?;
            assert_eq!(made.len(), many, "a block has all of its rows");
            store.put(bytemuck::cast_slice(&made))
        })?;
        Ok(Column {
            kind: T::kind(size),
            blocks: blocks.into(),
        })
    }

    /// From other columns of the same rows, block by block. `make` gets the first row and the numbers of each.
    pub fn make_from<T: Element>(
        bench: &Bench,
        cuts: &Cuts,
        size: usize,
        from: Vec<Column>,
        make: impl Fn(u64, &[Loaded]) -> Result<Vec<T>> + Send + Sync + 'static,
    ) -> Result<Column> {
        Column::make_each(bench, cuts, size, move |i, rows| {
            let columns: Vec<Loaded> = from.iter().map(|c| c.hold(i)).collect::<Result<_>>()?;
            make(rows.start, &columns)
        })
    }

    /// Several columns at once, for numbers that are worked out together. `make` gets the block, its rows and the numbers of the
    /// columns in `from`, and gives the bytes of each new one.
    pub fn several<const N: usize>(
        bench: &Bench,
        cuts: &Cuts,
        kinds: [ColumnKind; N],
        from: Vec<Column>,
        make: impl Fn(usize, Range<u64>, &[Loaded]) -> Result<[Vec<u8>; N]> + Send + Sync + 'static,
    ) -> Result<[Column; N]> {
        let (store, cut) = (bench.store.clone(), cuts.clone());
        let blocks = bench.job.share(cuts.blocks(), move |i| {
            let from: Vec<Loaded> = from.iter().map(|c| c.hold(i)).collect::<Result<_>>()?;
            let made = make(i, cut.of(i), &from)?;
            made.iter()
                .map(|bytes| store.put(bytes))
                .collect::<Result<Vec<Block>>>()
        })?;
        Ok(std::array::from_fn(|k| {
            Column::from_blocks(kinds[k], blocks.iter().map(|b| b[k].clone()).collect())
        }))
    }

    /// The rows of a group, or those where a number is above 0.
    pub fn bits(&self, bench: &Bench) -> Result<Bits> {
        let of = self.clone();
        let blocks = bench.job.share(self.blocks.len(), move |i| {
            of.reals(i, |rows| BitsMaker::of(rows.iter().map(|x| *x > 0.0)))
        })?;
        Ok(BitsMaker::joined(blocks))
    }

    /// A column of texts, made block by block.
    pub fn texts(
        bench: &Bench,
        cuts: &Cuts,
        make: impl Fn(Range<u64>) -> Result<Vec<Arc<str>>> + Send + Sync + 'static,
    ) -> Result<Column> {
        Column::texts_each(bench, cuts, move |_, rows| make(rows))
    }

    /// As [`Column::texts`], for what needs the number of the block too.
    pub fn texts_each(
        bench: &Bench,
        cuts: &Cuts,
        make: impl Fn(usize, Range<u64>) -> Result<Vec<Arc<str>>> + Send + Sync + 'static,
    ) -> Result<Column> {
        let (store, cut) = (bench.store.clone(), cuts.clone());
        let blocks = bench.job.share(cuts.blocks(), move |i| {
            let made = make(i, cut.of(i))?;
            assert_eq!(
                made.len() as u64,
                cut.of(i).end - cut.of(i).start,
                "a block has all of its rows"
            );
            store.put(&packed(&made)?)
        })?;
        Ok(Column {
            kind: ColumnKind::Text,
            blocks: blocks.into(),
        })
    }

    /// The texts of one block.
    pub fn text_block(&self, i: usize) -> Result<Vec<Arc<str>>> {
        debug_assert_eq!(self.kind, ColumnKind::Text);
        Ok(unpacked(&self.blocks[i].read()?))
    }

    /// All texts in memory at once, 16 bytes for each row. Ask [`Bench::needs`] first.
    pub fn all_texts(&self) -> Result<Vec<Arc<str>>> {
        let mut all = vec![];
        for i in 0..self.blocks.len() {
            all.extend(self.text_block(i)?);
        }
        Ok(all)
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

    /// Its first block alone.
    pub fn beginning(&self) -> Column {
        Column::from_blocks(self.kind, self.blocks.first().cloned().into_iter().collect())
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
        Ok(with(&self.hold(i)?))
    }

    /// The rows of one block as numbers with decimals, whatever they are.
    pub(crate) fn hold(&self, i: usize) -> Result<Loaded> {
        let bytes = self.blocks[i].read()?;
        Ok(match self.kind {
            ColumnKind::Real(_) => Loaded::There(bytes),
            ColumnKind::Whole => {
                let whole: &[i64] = bytemuck::cast_slice(&bytes);
                Loaded::Made(whole.iter().map(|x| *x as f32).collect())
            }
            ColumnKind::Yes => Loaded::Made(bytes.iter().map(|x| f32::from(*x)).collect()),
            ColumnKind::Text => bail!("it holds text, not numbers"),
        })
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

    /// All of it as numbers with decimals.
    pub fn all_reals(&self) -> Result<Vec<f32>> {
        let mut all = vec![];
        for i in 0..self.blocks.len() {
            self.reals(i, |rows| all.extend_from_slice(rows))?;
        }
        Ok(all)
    }
}

/// Each text once, and which of them each row has: how many texts, how many rows, where each text ends, the number of the text of
/// each row, the texts.
pub(crate) fn packed(rows: &[Arc<str>]) -> Result<Vec<u8>> {
    let (mut known, mut ends, mut which, mut texts) = (HashMap::new(), vec![], vec![], vec![]);
    for row in rows {
        let number = *known.entry(&**row).or_insert_with(|| {
            texts.extend_from_slice(row.as_bytes());
            ends.push(texts.len() as u32);
            ends.len() as u32 - 1
        });
        which.push(number);
    }
    ensure!(texts.len() < u32::MAX as usize, "the texts are too long to keep");
    let mut all: Vec<u8> = vec![];
    for part in [&[ends.len() as u32, rows.len() as u32][..], &ends, &which] {
        all.extend_from_slice(bytemuck::cast_slice(part));
    }
    all.extend(texts);
    Ok(all)
}

fn unpacked(block: &[u8]) -> Vec<Arc<str>> {
    let numbers = |from: usize, many: usize| -> &[u32] { bytemuck::cast_slice(&block[4 * from..4 * (from + many)]) };
    let [texts, rows] = [0, 1].map(|i| numbers(i, 1)[0] as usize);
    let bytes = &block[4 * (2 + texts + rows)..];
    let mut from = 0;
    let each = numbers(2, texts).iter().map(|end| {
        let text = String::from_utf8_lossy(&bytes[from..*end as usize]).into();
        from = *end as usize;
        text
    });
    let known: Vec<Arc<str>> = each.collect();
    numbers(2 + texts, rows)
        .iter()
        .map(|i| known[*i as usize].clone())
        .collect()
}
