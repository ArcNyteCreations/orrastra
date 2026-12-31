// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use bytemuck::Pod;
use orrastra_store::Bytes;

use crate::{Column, Cuts};

/// Reads rows here and there in a column, and has the last few blocks at hand.
pub struct Reader<'a> {
    column: &'a Column,
    cuts: &'a Cuts,
    held: Vec<(usize, u64, Arc<Bytes>)>,
    last: usize,
}

impl<'a> Reader<'a> {
    pub fn new(column: &'a Column, cuts: &'a Cuts) -> Reader<'a> {
        Reader {
            column,
            cuts,
            held: vec![],
            last: 0,
        }
    }

    pub fn row<T: Pod>(&mut self, row: u64) -> Result<T> {
        let size = size_of::<T>();
        let there = |(_, first, bytes): &(usize, u64, Arc<Bytes>)| {
            let at = usize::try_from(row.checked_sub(*first)?).ok()? * size;
            bytes.get(at..at + size).map(|b| *bytemuck::from_bytes(b))
        };
        if let Some(found) = self.held.get(self.last).and_then(there) {
            return Ok(found);
        }
        if let Some(i) = self.held.iter().position(|held| there(held).is_some()) {
            self.last = i;
        } else {
            ensure!(row < self.cuts.rows(), "a face goes through a point that isn't there");
            let block = self.cuts.block_of(row);
            let held = (block, self.cuts.of(block).start, self.column.blocks()[block].read()?);
            if self.held.len() >= 16 {
                self.held.remove(0);
            }
            self.held.push(held);
            self.last = self.held.len() - 1;
        }
        there(&self.held[self.last]).context("a row that isn't there")
    }
}
