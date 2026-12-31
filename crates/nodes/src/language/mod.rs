// SPDX-License-Identifier: GPL-3.0-or-later
//! What people type as code: an expression in a setting, and Point Code, which is also the language of the Expression node.
//! Both are read by one reader, with the grammar of Python, for that is what old scenes hold. Nothing in it can read a file,
//! start a program or go on for ever: it only does sums.

mod expression;
mod point_code;
mod reader;
#[cfg(test)]
mod tests;
mod words;

pub use expression::Expression;
pub(crate) use point_code::{Given, PointCode};
