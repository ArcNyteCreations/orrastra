// SPDX-License-Identifier: GPL-3.0-or-later
//! Preferences, help, and what helps to find things.

use super::{Command, Run, Where, plain};
use crate::look::{Look, Opens, Pie};

pub(super) fn list() -> Vec<Command> {
    let window = Run::Window;
    vec![
        Command {
            keys: &["Ctrl+,"],
            words: "settings options keys shortcuts hotkeys keymap config setup theme",
            ..plain(
                "preferences",
                "Preferences",
                ("Edit", 3),
                "How Orrastra behaves, and its keys",
                window(|l, _| l.preferences = !l.preferences),
            )
        },
        Command {
            keys: &["Q"],
            words: "own menu shelf pinned",
            ..plain(
                "favorites",
                "Quick Favorites",
                ("Edit", 2),
                "Your own menu. Right-click any tool to put it in",
                window(|l, _| l.opens = Some(Opens::Favorites)),
            )
        },
        Command {
            keys: &["Shift+A"],
            at: Where::View,
            words: "new object create primitive mesh",
            ..plain(
                "add_menu",
                "Add Menu",
                ("Object", 9),
                "The Add menu, under the mouse",
                window(|l, _| l.opens = Some(Opens::Add)),
            )
        },
        Command {
            keys: &["Shift+Q"],
            at: Where::View,
            words: "new object create primitive pie radial flick",
            ..plain(
                "add_ring",
                "Add Ring",
                ("Object", 9),
                "What can be added, round the mouse and always in the same places. Hold the key, flick and let go; or press it and pick one",
                window(|l, _| l.opens = Some(Opens::AddRing)),
            )
        },
        Command {
            keys: &["`"],
            at: Where::View,
            words: "front side top flick radial",
            ..plain(
                "view_pie",
                "View Pie",
                ("View", 1),
                "Hold the key, flick the mouse and let go to look from a side; or press it and pick one",
                window(|l, _| l.opens = Some(Opens::Pie(Pie::View))),
            )
        },
        Command {
            keys: &["F1"],
            words: "manual documentation explain what is this",
            ..plain(
                "help_here",
                "Help",
                ("Help", 0),
                "Explains what is under the mouse: a tool, a node or a setting",
                window(|l, _| l.opens = Some(Opens::Help)),
            )
        },
        Command {
            keys: &["F10"],
            words: "keyboard alt",
            ..plain(
                "menus",
                "Menus",
                ("Help", 0),
                "Opens the first menu. The arrow keys go on from there, and letters look for a line",
                window(|l, _| l.opens = Some(Opens::Menus)),
            )
        },
        Command {
            words: "log errors warnings info history said",
            ..plain(
                "messages",
                "Messages",
                ("Help", 1),
                "Everything Orrastra has told you since it was started",
                window(|l, _| l.opens = Some(Opens::Messages)),
            )
        },
        Command {
            words: "work background progress stop cancel tasks",
            ..plain(
                "running_jobs",
                "Running Jobs",
                ("Help", 1),
                "What Orrastra is working on now, and stopping it",
                window(|l, _| l.opens = Some(Opens::Jobs)),
            )
        },
        Command {
            words: "bug crash error trace driver version performance log slow cpu gpu",
            ..plain(
                "copy_report",
                "Copy Report",
                ("Help", 2),
                "Copies what someone who looks for a mistake needs: version, graphics card, the last messages and how busy the PC was. Nothing is sent",
                window(|l, _| l.opens = Some(Opens::Report)),
            )
        },
        Command {
            words: "version licence license credits graphics card",
            ..plain(
                "about",
                "About Orrastra",
                ("Help", 2),
                "Which Orrastra this is, and on what it runs",
                window(|l: &mut Look, _| l.opens = Some(Opens::About)),
            )
        },
    ]
}
