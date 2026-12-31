// SPDX-License-Identifier: GPL-3.0-or-later
//! One file for each time the form of a scene file changed. Each makes the form after it from the one before, on plain data, and
//! never changes again: the scenes that were saved don't either.

mod keys;
mod old_app;

pub(crate) use old_app::from_old_app;

use crate::Map;

/// From one of our own forms to the newest.
pub(crate) fn up_from(mut top: Map, version: i64) -> Map {
    if version < 2 {
        top = keys::from_1(top);
    }
    top
}
