// SPDX-License-Identifier: GPL-3.0-or-later
//! What changes only what this window shows.

use super::{Args, Command, PICKED, Run, Where, plain};
use crate::look::{Look, Panel, Seen, Shading, Workspace};

pub(super) fn list() -> Vec<Command> {
    let window = Run::Window;
    let mut all = vec![
        Command {
            keys: &["Ctrl+Q"],
            words: "exit close",
            ..plain(
                "quit",
                "Quit",
                ("File", 9),
                "Close Orrastra",
                window(|l, _| l.quit = true),
            )
        },
        Command {
            keys: &["Ctrl+K", "F3"],
            words: "find command",
            ..plain(
                "search",
                "Search...",
                ("Edit", 2),
                "Find any tool by name",
                window(|l, _| l.search = true),
            )
        },
        Command {
            keys: &["Num ."],
            words: "zoom to focus",
            at: Where::Anywhere,
            refuses: PICKED,
            ..plain(
                "frame_picked",
                "Frame Selected",
                ("View", 0),
                "Show what is picked",
                window(|l, _| l.frame = Some(Seen::Picked)),
            )
        },
        Command {
            keys: &["Home"],
            words: "zoom fit everything",
            ..plain(
                "frame_all",
                "Frame All",
                ("View", 0),
                "Show everything",
                window(|l, _| l.frame = Some(Seen::All)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Num 1"],
            ..plain(
                "view_front",
                "Front",
                ("View", 1),
                "Look from the front, without perspective",
                window(|l, _| l.camera.from(-90.0, 0.0)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Num 3"],
            words: "side",
            ..plain(
                "view_right",
                "Right",
                ("View", 1),
                "Look from the right, without perspective",
                window(|l, _| l.camera.from(0.0, 0.0)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Num 7"],
            words: "above",
            ..plain(
                "view_top",
                "Top",
                ("View", 1),
                "Look from above, without perspective",
                window(|l, _| l.camera.from(-90.0, 90.0)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Ctrl+Num 1"],
            words: "behind",
            ..plain(
                "view_back",
                "Back",
                ("View", 1),
                "Look from behind, without perspective",
                window(|l, _| l.camera.from(90.0, 0.0)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Ctrl+Num 3"],
            words: "side",
            ..plain(
                "view_left",
                "Left",
                ("View", 1),
                "Look from the left, without perspective",
                window(|l, _| l.camera.from(180.0, 0.0)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Ctrl+Num 7"],
            words: "below under",
            ..plain(
                "view_bottom",
                "Bottom",
                ("View", 1),
                "Look from below, without perspective",
                window(|l, _| l.camera.from(-90.0, -90.0)),
            )
        },
        Command {
            at: Where::View,
            keys: &["Num 5"],
            words: "orthographic",
            ..plain(
                "view_flat",
                "Perspective",
                ("View", 1),
                "Turn perspective on or off",
                window(|l, _| l.camera.flat = !l.camera.flat),
            )
        },
        Command {
            words: "shading",
            ..plain(
                "shade_solid",
                "Solid",
                ("View", 2),
                "Every object in the same gray",
                window(|l, _| l.shading = Shading::Solid),
            )
        },
        Command {
            words: "shading random",
            ..plain(
                "shade_color",
                "Color",
                ("View", 2),
                "Each object in a color of its own",
                window(|l, _| l.shading = Shading::Color),
            )
        },
        Command {
            words: "ground floor",
            ..plain(
                "toggle_grid",
                "Grid",
                ("View", 2),
                "Show or hide the grid",
                window(|l, _| l.grid = !l.grid),
            )
        },
        Command {
            keys: &["N"],
            words: "properties panel outliner",
            ..plain(
                "toggle_sidebar",
                "Sidebar",
                ("Window", 0),
                "Show or hide the object list and settings",
                window(|l, _| l.sidebar = !l.sidebar),
            )
        },
        Command {
            keys: &["T"],
            words: "tools column",
            ..plain(
                "toggle_tools",
                "Toolbar",
                ("Window", 0),
                "Show or hide the tool column",
                window(|l, _| l.tools = !l.tools),
            )
        },
        Command {
            keys: &["Shift+F3"],
            words: "graph network",
            ..plain(
                "toggle_nodes",
                "Node Editor",
                ("Window", 1),
                "Show or hide the nodes",
                window(|l, _| l.toggle(Panel::Nodes)),
            )
        },
        Command {
            keys: &["Shift+F4"],
            words: "script console",
            ..plain(
                "toggle_python",
                "Python",
                ("Window", 1),
                "Show or hide the place to write scripts",
                window(|l, _| l.toggle(Panel::Python)),
            )
        },
        Command {
            words: "speed fps measure stop",
            ..plain(
                "toggle_meter",
                "Speed",
                ("Window", 2),
                "Show how fast the window is",
                window(|l, _| l.meter = !l.meter),
            )
        },
        Command {
            words: "benchmark fps measure",
            ..plain(
                "run_trial",
                "Speed Trial",
                ("Window", 2),
                "Play half a minute of work in the storage hall and show how fast the window was",
                window(|l, _| l.trial = true),
            )
        },
    ];
    for (id, name, to) in [
        ("go_layout", "Layout", |l: &mut Look, _: &Args| l.go(Workspace::Layout)),
        ("go_modeling", "Modeling", |l: &mut Look, _: &Args| {
            l.go(Workspace::Modeling)
        }),
        ("go_shading", "Shading", |l: &mut Look, _: &Args| {
            l.go(Workspace::Shading)
        }),
    ] as [(_, _, fn(&mut Look, &Args)); 3]
    {
        all.push(Command {
            words: "workspace tab",
            ..plain(id, name, ("Window", 3), "Go to this workspace", window(to))
        });
    }
    all
}
