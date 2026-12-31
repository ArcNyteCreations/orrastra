// SPDX-License-Identifier: GPL-3.0-or-later
//! A geometry in a few bytes: what it is made of, with the sums of its blocks in place of what is in them. So it can be kept, and
//! found again when its blocks are there.
//!
//! Whoever changes what is written here raises [`FORM`] and goes on reading form 2 and all after it: the frames of simulations are
//! kept in them for years (`nodes/tests/runs` has one of each).

use std::sync::Arc;

use orrastra_store::{Block, Store, Sum};

use crate::column::{Column, ColumnKind, Cuts};
use crate::geometry::{Domain, Faces, Geometry};
use crate::rows::{Ids, Rows};

const FORM: u64 = 2;
/// Things of things of things: a file with more could use up the stack.
pub const MOST_LEVELS: usize = 100;

impl Geometry {
    pub fn write(&self, to: &mut Vec<u8>) {
        number(to, FORM);
        for domain in Domain::ALL {
            let rows = self.rows(domain);
            number(to, rows.cuts.blocks() as u64);
            (0..rows.cuts.blocks()).for_each(|i| number(to, rows.cuts.of(i).end));
            match &rows.ids {
                Ids::Places => number(to, 0),
                Ids::Kept(ids) => {
                    number(to, 1);
                    column(to, ids);
                }
            }
            named(to, &rows.attributes);
            named(to, &rows.groups);
        }
        for one in [&self.build.point, &self.build.start, &self.build.closed] {
            column(to, one);
        }
        number(to, self.things.len() as u64);
        self.things.iter().for_each(|thing| thing.write(to));
    }

    /// The geometry that was written, and what comes behind it goes on in `from`. None when it can't be read, or a block is not
    /// there any more.
    pub fn read(from: &mut &[u8], store: &Store) -> Option<Geometry> {
        Geometry::read_level(from, store, MOST_LEVELS)
    }

    /// Whether it can be read again when it was written.
    pub fn can_be_read(&self) -> bool {
        fn fits(geometry: &Geometry, levels: usize) -> bool {
            levels > 0 && geometry.things.iter().all(|thing| fits(thing, levels - 1))
        }
        fits(self, MOST_LEVELS)
    }

    fn read_level(from: &mut &[u8], store: &Store, levels: usize) -> Option<Geometry> {
        if levels == 0 || take(from)? != FORM {
            return None;
        }
        let mut geometry = Geometry::empty();
        for domain in Domain::ALL {
            let mut ends = vec![];
            for _ in 0..take(from)? {
                ends.push(take(from)?);
            }
            let mut rows = Rows::new(Cuts::from_ends(ends)?);
            if take(from)? == 1 {
                rows.ids = Ids::Kept(read_column(from, store, &rows.cuts)?);
            }
            rows.attributes = read_named(from, store, &rows.cuts)?;
            rows.groups = read_named(from, store, &rows.cuts)?;
            *geometry.rows_mut(domain) = rows;
        }
        geometry.build = Faces {
            point: read_column(from, store, &geometry.corners.cuts)?,
            start: read_column(from, store, &geometry.faces.cuts)?,
            closed: read_column(from, store, &geometry.faces.cuts)?,
        };
        geometry.points.get("P")?;
        let things = (0..take(from)?).map(|_| Geometry::read_level(from, store, levels - 1).map(Arc::new));
        geometry.things = things.collect::<Option<_>>()?;
        Some(geometry)
    }
}

fn number(to: &mut Vec<u8>, x: u64) {
    to.extend_from_slice(&x.to_le_bytes());
}

fn take(from: &mut &[u8]) -> Option<u64> {
    let bytes = from.split_off(..8)?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

fn named(to: &mut Vec<u8>, all: &[(Arc<str>, Column)]) {
    number(to, all.len() as u64);
    for (name, one) in all {
        number(to, name.len() as u64);
        to.extend_from_slice(name.as_bytes());
        column(to, one);
    }
}

fn read_named(from: &mut &[u8], store: &Store, cuts: &Cuts) -> Option<Vec<(Arc<str>, Column)>> {
    let many = take(from)?;
    let one = |_| {
        let long = usize::try_from(take(from)?).ok()?;
        let name = std::str::from_utf8(from.split_off(..long)?).ok()?.into();
        Some((name, read_column(from, store, cuts)?))
    };
    (0..many).map(one).collect()
}

/// Its kind and its blocks. There are as many as its rows are cut into.
fn column(to: &mut Vec<u8>, column: &Column) {
    number(to, column.kind.number());
    for block in column.blocks() {
        if column.kind == ColumnKind::Text {
            number(to, block.len() as u64); // its rows don't tell
        }
        to.extend_from_slice(&block.sum().0);
    }
}

fn read_column(from: &mut &[u8], store: &Store, cuts: &Cuts) -> Option<Column> {
    let kind = ColumnKind::from_number(take(from)?)?;
    let wide = match kind {
        ColumnKind::Whole => 8,
        ColumnKind::Yes => 1,
        ColumnKind::Text => 0,
        ColumnKind::Real(size) => (size as u64).checked_mul(4)?,
    };
    let blocks = (0..cuts.blocks()).map(|i| {
        let rows = cuts.of(i);
        let long = match kind {
            ColumnKind::Text => take(from)?,
            _ => (rows.end - rows.start).checked_mul(wide)?,
        };
        let sum = Sum(from.split_off(..32)?.try_into().ok()?);
        store.find(sum, long).filter(|b| b.len() as u64 == long)
    });
    let blocks: Vec<Block> = blocks.collect::<Option<_>>()?;
    Some(Column::from_blocks(kind, blocks))
}
