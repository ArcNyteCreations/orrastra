// SPDX-License-Identifier: GPL-3.0-or-later
//! Bevels by hand: the edges are picked first, and the way from them to the pointer is the size.

use orrastra_core::command;

use crate::{Follows, Number, Tool};

pub(crate) fn tool() -> Tool {
    Tool {
        command: command("bevel").expect("it is in the list"),
        numbers: vec![Number {
            input: "size",
            follows: Follows::Away,
            from: 0.0,
        }],
        keys: vec![("F", "style"), ("C", "held")],
        keeps: vec!["style", "ratio", "held", "copies"],
        leaves: false,
    }
}
