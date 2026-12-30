// SPDX-License-Identifier: GPL-3.0-or-later
//! One file for each time the form of a scene file changed. Each makes the form after it from the one before, on plain data, and
//! never changes again: the scenes that were saved don't either.

mod old_app;

pub(crate) use old_app::from_old_app;
