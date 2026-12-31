// SPDX-License-Identifier: GPL-3.0-or-later
//! Sorts more things than memory holds into heaps of what lies together.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::Result;
use bytemuck::Pod;
use orrastra_geometry::Bench;
use orrastra_store::Block;

use crate::soup::{V3, morton};

/// So many things are in a heap at most, or about.
pub(crate) const HEAP: u64 = 1 << 16;
/// Cells along each side of all, as a power of two.
const SIDES: u32 = 7;

/// About so many bytes a worker holds while it sorts a block of rows.
const HOLDS: u64 = 16 << 20;

/// Things that lie together, a part of them in each block.
pub(crate) type Heap = Vec<Block>;

/// `each` gives the things of a block of rows, and where each is, always in the same order. About `most` are in a heap. Fewer than
/// two heaps of them come back as one.
pub(crate) fn heaps<T: Pod + Send>(
    bench: &Bench,
    blocks: usize,
    [low, high]: [V3; 2],
    most: u64,
    each: impl Fn(usize, &mut dyn FnMut(V3, T)) -> Result<()> + Send + Sync + 'static,
) -> Result<Vec<Heap>> {
    let long = (0..3).map(|k| high[k] - low[k]).fold(f32::MIN_POSITIVE, f32::max);
    let cell = move |at: V3| {
        let side = (1u32 << SIDES) as f32;
        let at = std::array::from_fn(|k| (((at[k] - low[k]) / long * side).max(0.0) as u32).min((1 << SIDES) - 1));
        morton(at) as u32
    };
    let each = Arc::new(each);
    let look = each.clone();
    let counts = bench.job.share(blocks, move |i| {
        let mut counts = BTreeMap::<u32, u64>::new();
        look(i, &mut |at, _| *counts.entry(cell(at)).or_default() += 1)?;
        Ok(counts)
    })?;
    let mut all = BTreeMap::<u32, u64>::new();
    for (cell, many) in counts.into_iter().flatten() {
        *all.entry(cell).or_default() += many;
    }
    // cells along a line that visits neighbors one after the other, as many as fill a heap; a full one is several heaps
    let (mut heap, mut full) = (0u32, 0);
    let mut of = BTreeMap::<u32, (u32, u32)>::new();
    for (cell, many) in all {
        if full > 0 && full + many > most {
            (heap, full) = (heap + 1, 0);
        }
        let parts = many.div_ceil(most).max(1) as u32;
        of.insert(cell, (heap, parts));
        (heap, full) = if parts > 1 {
            (heap + parts, 0)
        } else {
            (heap, full + many)
        };
    }
    let many = heap as usize + 1;
    let store = bench.store.clone();
    let found = bench.job.share_holding(HOLDS, blocks, move |i| {
        let mut heaps = BTreeMap::<u32, Vec<T>>::new();
        each(i, &mut |at, thing| {
            let (heap, parts) = of[&cell(at)];
            heaps.entry(heap + i as u32 % parts).or_default().push(thing);
        })?;
        let put = |(heap, things): (u32, Vec<T>)| Ok((heap, store.put(bytemuck::cast_slice(&things))?));
        heaps.into_iter().map(put).collect::<Result<Vec<_>>>()
    })?;
    let mut heaps = vec![Heap::new(); many];
    for (heap, block) in found.into_iter().flatten() {
        heaps[heap as usize].push(block);
    }
    heaps.retain(|heap| !heap.is_empty());
    Ok(heaps)
}

pub(crate) fn read<T: Pod>(heap: &Heap) -> Result<Vec<T>> {
    let mut all = Vec::with_capacity(heap.iter().map(Block::len).sum::<usize>() / size_of::<T>());
    for block in heap {
        all.extend_from_slice(bytemuck::cast_slice(&block.read()?));
    }
    Ok(all)
}
