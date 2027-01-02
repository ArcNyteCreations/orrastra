// SPDX-License-Identifier: GPL-3.0-or-later
//! Points, faces and curves as columns of blocks, and the formulas that run over them. Everything counts in 64 bits and goes
//! block by block, so what it can hold is not bound by memory.

mod between;
mod bits;
mod carry;
mod coat;
mod column;
pub mod copies;
mod evaluator;
mod formula;
#[allow(clippy::module_inception)]
mod geometry;
mod grain;
mod held;
mod light_picture;
mod lines;
mod look;
pub mod near;
pub mod noise;
mod one_copy;
mod picture;
mod pieces;
mod radial;
pub mod random;
mod reader;
mod record;
mod row_math;
mod rows;
mod smoke;
mod textures;
pub mod vector;

use std::sync::Arc;

use anyhow::Result;
use orrastra_jobs::Job;
use orrastra_store::{Block, Store};

pub use between::{ANYTHING, Span};
pub use bits::Bits;
pub use coat::{Coat, Words};
pub use column::{BLOCK, Column, ColumnKind, Cuts, Element};
pub use evaluator::{Evaluator, Line, Numbers, Source, What};
pub use formula::{Compare, Formula, Math, MathTwo, Sees, Shared, ValueKind, angles_of, from_angles, rows_of};
pub use geometry::{Build, Domain, Faces, Geometry, Take};
pub use grain::SpotPart;
pub use held::{Edges, Held};
pub use light_picture::{LightPicture, height_of};
pub use lines::{Between, Lines};
pub use look::{First, Here, Loaded, Look};
pub use one_copy::CopyChange;
pub use picture::{Dots, MISSING, Picture, Tiles, Wrap, light};
pub use reader::Reader;
pub use record::MOST_LEVELS;
pub use row_math::{BitMath, Rays, RowMath, Stretch, VoronoiPart};
pub use rows::{Ids, Rows, mixed_id};
pub use smoke::{Brick, CELLS, CORNERS, Fire, IN_BRICK, NOTHING, Smoke};
pub use textures::{Feature, Fractal, Metric};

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

    /// Keeps a result for the next time, see [`Store::keep`], on all threads that are free: one alone can't keep up with the
    /// others in a large scene. What was written stays when the job is stopped, so the next one goes on from there.
    pub fn keep(&self, key: &[u8; 32], record: &[u8], blocks: Vec<Block>) -> Result<()> {
        let (store, blocks) = (self.store.clone(), Arc::new(blocks));
        let all = blocks.clone();
        self.job.share(all.len(), move |i| store.write(&all[i]))?;
        self.store.keep(key, record, blocks.iter())
    }
}
