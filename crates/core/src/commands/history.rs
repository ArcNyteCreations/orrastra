// SPDX-License-Identifier: GPL-3.0-or-later
//! Going back and forth, which the scene's own thread does (`desk.rs`), because only it has the steps. And what Orrastra holds.

use anyhow::Result;
use orrastra_scene::{Kind, Range, Setting, Value};

use super::{Args, Command, Run, plain, text};
use crate::look::Look;
use crate::{Desk, State};

pub(super) fn list() -> Vec<Command> {
    let desk: Run = Run::Outside(|_: &Desk, _: &State, _: &Args| -> Result<()> { Ok(()) });
    vec![
        Command {
            keys: &["Ctrl+Z"],
            words: "back",
            refuses: |s| s.undo.is_none().then_some("There is nothing to undo"),
            ..plain("undo", "Undo", ("Edit", 0), "Take back the last change", desk)
        },
        Command {
            keys: &["Ctrl+Shift+Z", "Ctrl+Y"],
            words: "again forward",
            refuses: |s| s.redo.is_none().then_some("There is nothing to redo"),
            ..plain("redo", "Redo", ("Edit", 0), "Bring back what was undone", desk)
        },
        Command {
            keys: &["Ctrl+Alt+Z"],
            words: "steps list back",
            ..plain(
                "undo_history",
                "Undo History...",
                ("Edit", 0),
                "Every step, to go back or forth to",
                Run::Window(|l: &mut Look, _| l.history = true),
            )
        },
        Command {
            words: "redo dropped lost branch",
            refuses: |s| (s.spare == 0).then_some("No undone steps were dropped by the last change"),
            ..plain(
                "restore_undone",
                "Bring Back Undone Steps",
                ("Edit", 0),
                "Return the undone steps that the last change dropped. Again: return that change",
                desk,
            )
        },
        Command {
            words: "mark keep checkpoint remember",
            inputs: vec![text("mark", "Name", "What to call it; a number when left out")],
            ..plain(
                "hold",
                "Hold...",
                ("Edit", 2),
                "Keep the scene as it is now under a name, to come back to it whatever happens after",
                desk,
            )
        },
        Command {
            words: "mark back checkpoint return",
            inputs: vec![text("mark", "Name", "What it was called; the last one when left out")],
            ..plain(
                "fetch",
                "Fetch...",
                ("Edit", 2),
                "Bring the scene back to how it was held, as one step",
                desk,
            )
        },
        Command {
            words: "history back jump",
            inputs: vec![step("How many steps of the undo history are done then")],
            ..plain(
                "go_to_step",
                "Go to Step...",
                ("Edit", 0),
                "Undo or redo to a step of the history",
                desk,
            )
        },
        Command {
            keys: &["F9"],
            words: "change last tool inputs redo",
            inputs: vec![text("inputs", "Inputs", "The inputs to change")],
            refuses: |s| s.last.is_none().then_some("The last thing done has nothing to adjust"),
            ..plain(
                "adjust_last",
                "Adjust Last Operation...",
                ("Edit", 1),
                "Do the last thing over with other inputs, in place of what it did",
                desk,
            )
        },
        Command {
            keys: &["Shift+R"],
            words: "again same",
            refuses: |s| s.repeat.is_none().then_some("Nothing was done yet"),
            ..plain(
                "repeat_last",
                "Repeat Last",
                ("Edit", 1),
                "Do the last thing again, with what is picked now",
                desk,
            )
        },
        Command {
            words: "again same history list",
            inputs: vec![step(
                "Which step of the undo history, counted from 1; the last one is 0",
            )],
            refuses: |s| s.repeat.is_none().then_some("Nothing was done yet"),
            ..plain(
                "repeat_step",
                "Repeat Step...",
                ("Edit", 1),
                "Do a step of the undo history again, with what is picked now",
                desk,
            )
        },
        Command {
            keys: &["Ctrl+T"],
            words: "again inputs last operation pick",
            ..plain(
                "select_used",
                "What the Last Step Used",
                ("Select", 2),
                "Pick again what was picked when the last step was done; again: the step before it",
                desk,
            )
        },
        Command {
            keys: &["Ctrl+Shift+T"],
            words: "again inputs forward operation pick",
            ..plain(
                "select_used_later",
                "What a Later Step Used",
                ("Select", 2),
                "Go forward again after What the Last Step Used",
                desk,
            )
        },
        Command {
            words: "back pick undo",
            ..plain(
                "select_previous",
                "Previous Selection",
                ("Select", 2),
                "Pick again what was picked before",
                desk,
            )
        },
        Command {
            words: "forward pick redo",
            ..plain(
                "select_next",
                "Next Selection",
                ("Select", 2),
                "Go forward again after Previous Selection",
                desk,
            )
        },
        Command {
            words: "ram cache limit budget usage preferences gigabytes",
            ..plain(
                "memory_and_disk",
                "Memory and Disk...",
                ("Edit", 2),
                "What Orrastra uses, how much it may, and what takes the most",
                Run::Window(|l: &mut Look, _| l.memory = true),
            )
        },
        Command {
            words: "purge delete results disk space",
            ..plain(
                "clear_cache",
                "Clear Cache",
                ("Edit", 2),
                "Free the disk of results that the open scene doesn't need. They are worked out again when they are needed",
                Run::Outside(|d, _, _| {
                    d.clear_cache();
                    Ok(())
                }),
            )
        },
    ]
}

fn step(help: &str) -> Setting {
    Setting {
        kind: Kind::Number(Range {
            min: 0.0,
            max: 1e9,
            usual: None,
            step: 1.0,
            decimals: 0,
            whole: true,
        }),
        default: Value::Int(0),
        ..text("step", "Step", help)
    }
}
