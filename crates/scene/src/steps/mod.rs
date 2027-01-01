// SPDX-License-Identifier: GPL-3.0-or-later
//! One file for each time the form of a scene file changed. Each makes the form after it from the one before, on plain data, and
//! never changes again: the scenes that were saved don't either.

mod energy;
mod keys;
mod looks;
mod old_app;

pub(crate) use old_app::from_old_app;

use crate::{FORMAT, Map};

/// From each form to the one after it, the first from 1 to 2. For each there is a scene in `tests/scenes`.
const STEPS: [fn(Map) -> Map; FORMAT as usize - 1] = [
    keys::from_1, // big texts beside the file (`data`) and the table of outside files (`outside`) came with 2 too, and only add
    looks::from_2,
    energy::from_3,
];

/// Makes the newest form from an older one. One that is newer than ours stays as it is.
pub(crate) fn up_from(version: i64, scene: Map) -> Map {
    let done = usize::try_from(version - 1).unwrap_or(0).min(STEPS.len());
    STEPS[done..].iter().fold(scene, |scene, step| step(scene))
}
