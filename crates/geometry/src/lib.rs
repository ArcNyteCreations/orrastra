// SPDX-License-Identifier: GPL-3.0-or-later
//! Points, faces and curves as columns of blocks, and the formulas that run over them. Everything counts in 64 bits and goes
//! block by block, so what it can hold is not bound by memory.

mod carry;
mod column;
mod formula;
#[allow(clippy::module_inception)]
mod geometry;
mod pieces;
mod record;

use std::sync::Arc;

use anyhow::Result;
use orrastra_jobs::Job;
use orrastra_store::Store;

pub use column::{BLOCK, Column, ColumnKind, Cuts, Element};
pub use formula::{Compare, Evaluator, Formula, Math, MathTwo, Numbers, ValueKind};
pub use geometry::{Domain, Faces, Geometry, Ids, Rows};

/// Where data is worked out: the job that does it, and the store its blocks go to.
#[derive(Clone)]
pub struct Bench {
    pub job: Arc<Job>,
    pub store: Store,
}

impl Bench {
    /// To be asked before that many bytes are held at once. Fails, in words, when it is more than there may be. When others
    /// have it now, the job ends here and starts anew once there is room, so give the error on as it is.
    pub fn needs(&self, bytes: u64) -> Result<()> {
        self.job.needs(bytes)?;
        self.store.make_room()
    }
}
