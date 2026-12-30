// SPDX-License-Identifier: GPL-3.0-or-later
//! Points, faces and curves as columns of blocks, and the formulas that run over them. Everything counts in 64 bits and goes
//! block by block, so what it can hold is not bound by memory.

mod bits;
mod carry;
mod column;
pub mod copies;
mod formula;
#[allow(clippy::module_inception)]
mod geometry;
mod held;
pub mod near;
pub mod noise;
pub mod random;
mod rows;
pub mod vector;

use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_jobs::Job;
use orrastra_store::Store;

pub use bits::Bits;
pub use column::{BLOCK, Column, ColumnKind, Cuts, Element};
pub use formula::{Compare, Evaluator, Formula, Math, MathTwo, Numbers, ValueKind};
pub use geometry::{Build, Domain, Faces, Geometry, Take};
pub use held::{Edges, Held};
pub use rows::{Ids, Rows, mixed_id};

/// Where data is worked out: the job that does it, and the store its blocks go to.
#[derive(Clone)]
pub struct Bench {
    pub job: Arc<Job>,
    pub store: Store,
}

impl Bench {
    /// To be asked before that many bytes are held at once. Fails, in words, when it is more than there may be.
    pub fn needs(&self, bytes: u64) -> Result<()> {
        let most = self.store.hold();
        let (needed, may) = (size(bytes), size(most));
        let more = if needed == may { "a little more than " } else { "" };
        ensure!(
            bytes <= most,
            "it needs {more}{needed} of memory at once, and Orrastra may use {may}"
        );
        Ok(())
    }
}

/// So many bytes, in words.
fn size(bytes: u64) -> String {
    match bytes as f64 {
        b if b < 1e6 => format!("{:.0} KB", (b / 1e3).ceil()),
        b if b < 1e9 => format!("{:.0} MB", b / 1e6),
        b => format!("{:.1} GB", b / 1e9),
    }
}
