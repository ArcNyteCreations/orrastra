// SPDX-License-Identifier: GPL-3.0-or-later
//! A geometry in a few bytes: what it is made of, with the sums of its blocks in place of what is in them. So it can be kept, and
//! found again when its blocks are there.
//!
//! Whoever changes what is written here raises [`FORM`]: a record of another form is no record.

use std::sync::Arc;

use orrastra_store::{Block, Store, Sum};

use crate::column::{Column, ColumnKind, Cuts};
use crate::geometry::{Domain, Faces, Geometry, Ids, Rows};

const FORM: u64 = 1;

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
            number(to, rows.attributes.len() as u64);
            for (name, one) in &rows.attributes {
                number(to, name.len() as u64);
                to.extend_from_slice(name.as_bytes());
                column(to, one);
            }
        }
        for one in [&self.build.point, &self.build.start, &self.build.closed] {
            column(to, one);
        }
    }

    /// The geometry that was written, and what comes behind it goes on in `from`. None when it can't be read, or a block is not
    /// there any more.
    pub fn read(from: &mut &[u8], store: &Store) -> Option<Geometry> {
        if take(from)? != FORM {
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
            for _ in 0..take(from)? {
                let long = usize::try_from(take(from)?).ok()?;
                let name: Arc<str> = std::str::from_utf8(from.split_off(..long)?).ok()?.into();
                let one = read_column(from, store, &rows.cuts)?;
                rows.attributes.push((name, one));
            }
            *geometry.rows_mut(domain) = rows;
        }
        geometry.build = Faces {
            point: read_column(from, store, &geometry.corners.cuts)?,
            start: read_column(from, store, &geometry.faces.cuts)?,
            closed: read_column(from, store, &geometry.faces.cuts)?,
        };
        geometry.points.get("P")?;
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

/// Its kind and its blocks. There are as many as its rows are cut into.
fn column(to: &mut Vec<u8>, column: &Column) {
    number(
        to,
        match column.kind {
            ColumnKind::Whole => 0,
            ColumnKind::Yes => 1,
            ColumnKind::Real(size) => 1 + size as u64,
        },
    );
    for block in column.blocks() {
        to.extend_from_slice(&block.sum().0);
    }
}

fn read_column(from: &mut &[u8], store: &Store, cuts: &Cuts) -> Option<Column> {
    let (kind, wide) = match take(from)? {
        0 => (ColumnKind::Whole, 8),
        1 => (ColumnKind::Yes, 1),
        size => (ColumnKind::Real(usize::try_from(size - 1).ok()?), 4 * (size - 1)),
    };
    let blocks = (0..cuts.blocks()).map(|i| {
        let sum = Sum(from.split_off(..32)?.try_into().ok()?);
        let rows = cuts.of(i);
        let long = (rows.end - rows.start).checked_mul(wide)?;
        store.find(sum, long).filter(|b| b.len() as u64 == long)
    });
    let blocks: Vec<Block> = blocks.collect::<Option<_>>()?;
    Some(Column::from_blocks(kind, blocks))
}
