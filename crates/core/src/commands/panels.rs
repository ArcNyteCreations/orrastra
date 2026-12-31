// SPDX-License-Identifier: GPL-3.0-or-later
//! Panels, windows and workspaces. They only say what is wanted; the window does it with the panel that was last under the
//! mouse.

use super::{Command, Run, plain, text};
use crate::look::{Arrange, Colors, Editor, Look};

/// The name of a command, its id, keys, menu, other words for it, its help and what it asks of the window.
type Row = (
    &'static str,
    &'static str,
    &'static [&'static str],
    (&'static str, u8),
    &'static str,
    &'static str,
    fn(&mut Look, &super::Args),
);

macro_rules! ask {
    ($what:expr) => {
        |l, _| l.arrange.push($what)
    };
}

pub(super) fn list() -> Vec<Command> {
    const WINDOW: &str = "Window";
    const PANEL: &str = "Panel";
    const SPACE: &str = "Workspace";
    let rows: [Row; 40] = [
        (
            "Sidebar",
            "toggle_sidebar",
            &["N"],
            (WINDOW, 0),
            "properties panel outliner",
            "Show or hide the object list and settings",
            ask!(Arrange::Sidebar),
        ),
        (
            "Steps",
            "toggle_steps",
            &["Shift+F5"],
            (WINDOW, 1),
            "modifier stack history cuts operations",
            "Show or hide the steps the active object is made of",
            ask!(Arrange::Toggle(Editor::Steps)),
        ),
        (
            "Node Editor",
            "toggle_nodes",
            &["Shift+F3"],
            (WINDOW, 1),
            "graph network",
            "Show or hide the nodes",
            ask!(Arrange::Toggle(Editor::Nodes)),
        ),
        (
            "Python",
            "toggle_python",
            &["Shift+F4"],
            (WINDOW, 1),
            "script console",
            "Show or hide the place to write scripts",
            ask!(Arrange::Toggle(Editor::Python)),
        ),
        (
            "Next Panel",
            "next_panel",
            &["F6"],
            (WINDOW, 2),
            "focus keyboard",
            "Go to the next panel with the keyboard: keys work there until the mouse moves",
            ask!(Arrange::Next(true)),
        ),
        (
            "Previous Panel",
            "previous_panel",
            &["Shift+F6"],
            (WINDOW, 2),
            "focus keyboard",
            "Go to the panel before with the keyboard",
            ask!(Arrange::Next(false)),
        ),
        (
            "Bring All Windows Here",
            "gather_windows",
            &[],
            (WINDOW, 2),
            "monitor screen lost off",
            "Put every window on the screen this one is on",
            ask!(Arrange::Gather),
        ),
        (
            "Reset Layout",
            "reset_layout",
            &[],
            (WINDOW, 3),
            "default panels workspace",
            "Put the panels of this workspace back where they were at first",
            ask!(Arrange::Reset),
        ),
        (
            "Reset All Layouts",
            "reset_layouts",
            &[],
            (WINDOW, 3),
            "default factory panels workspaces",
            "The same for every workspace that came with Orrastra, and close the other windows",
            ask!(Arrange::ResetAll),
        ),
        (
            "Larger Interface",
            "interface_larger",
            &["Ctrl+Shift+Num +"],
            (WINDOW, 4),
            "ui scale text size big zoom",
            "Make text, icons and buttons larger",
            ask!(Arrange::Size(1)),
        ),
        (
            "Smaller Interface",
            "interface_smaller",
            &["Ctrl+Shift+Num -"],
            (WINDOW, 4),
            "ui scale text size zoom",
            "Make text, icons and buttons smaller",
            ask!(Arrange::Size(-1)),
        ),
        (
            "Normal Interface Size",
            "interface_normal",
            &[],
            (WINDOW, 4),
            "ui scale text size reset",
            "The size that Windows has set for this screen",
            ask!(Arrange::Size(0)),
        ),
        (
            "Dark",
            "theme_dark",
            &[],
            (WINDOW, 5),
            "theme colors look",
            "Light text on dark ground",
            ask!(Arrange::Colors(Colors::Dark)),
        ),
        (
            "Light",
            "theme_light",
            &[],
            (WINDOW, 5),
            "theme colors look bright",
            "Dark text on light ground",
            ask!(Arrange::Colors(Colors::Light)),
        ),
        (
            "High Contrast",
            "theme_contrast",
            &[],
            (WINDOW, 5),
            "theme colors look accessibility",
            "Black, white and strong edges",
            ask!(Arrange::Colors(Colors::Contrast)),
        ),
        (
            "Same as Windows",
            "theme_system",
            &[],
            (WINDOW, 5),
            "theme colors look system automatic",
            "Dark, light or high contrast, as Windows is set",
            ask!(Arrange::Colors(Colors::System)),
        ),
        (
            "Reduce Motion",
            "toggle_still",
            &[],
            (WINDOW, 5),
            "animation glide accessibility",
            "The view jumps where it would glide. Always so when Windows' own animations are off",
            ask!(Arrange::Still),
        ),
        (
            "3D View Here",
            "panel_view",
            &[],
            (PANEL, 0),
            "editor type viewport",
            "Show the 3D view in this panel",
            ask!(Arrange::Become(Editor::View)),
        ),
        (
            "Objects Here",
            "panel_objects",
            &[],
            (PANEL, 0),
            "editor type outliner list",
            "Show the object list in this panel",
            ask!(Arrange::Become(Editor::Objects)),
        ),
        (
            "Settings Here",
            "panel_settings",
            &[],
            (PANEL, 0),
            "editor type properties",
            "Show the settings in this panel",
            ask!(Arrange::Become(Editor::Settings)),
        ),
        (
            "Steps Here",
            "panel_steps",
            &[],
            (PANEL, 0),
            "editor type modifier stack history",
            "Show the steps of the active object in this panel",
            ask!(Arrange::Become(Editor::Steps)),
        ),
        (
            "Nodes Here",
            "panel_nodes",
            &[],
            (PANEL, 0),
            "editor type graph",
            "Show the node editor in this panel",
            ask!(Arrange::Become(Editor::Nodes)),
        ),
        (
            "Python Here",
            "panel_python",
            &[],
            (PANEL, 0),
            "editor type script",
            "Show the place to write scripts in this panel",
            ask!(Arrange::Become(Editor::Python)),
        ),
        (
            "Add-ons Here",
            "panel_addons",
            &[],
            (PANEL, 0),
            "editor type plugin extension",
            "Show the add-ons in this panel",
            ask!(Arrange::Become(Editor::Addons)),
        ),
        (
            "AI Here",
            "panel_ai",
            &[],
            (PANEL, 0),
            "editor type claude mcp agent",
            "Show in this panel what AI programs do",
            ask!(Arrange::Become(Editor::Ai)),
        ),
        (
            "Pin",
            "panel_pin",
            &[],
            (PANEL, 1),
            "lock keep follow",
            "Settings keep showing this object, and nodes stay where they are, whatever is picked",
            ask!(Arrange::Pin),
        ),
        (
            "Maximize Panel",
            "maximize_panel",
            &["Ctrl+Space"],
            (PANEL, 2),
            "full screen fill",
            "Fill the window with the panel under the mouse. Again: everything is back as it was",
            ask!(Arrange::Maximize),
        ),
        (
            "Split Side by Side",
            "split_side",
            &[],
            (PANEL, 3),
            "vertical area divide",
            "Make two panels of this one, one beside the other",
            ask!(Arrange::Split { wide: true }),
        ),
        (
            "Split Top and Bottom",
            "split_top",
            &[],
            (PANEL, 3),
            "horizontal area divide",
            "Make two panels of this one, one above the other",
            ask!(Arrange::Split { wide: false }),
        ),
        (
            "Swap with Next Panel",
            "swap_panels",
            &[],
            (PANEL, 3),
            "exchange areas",
            "This panel and the next one change places",
            ask!(Arrange::Swap),
        ),
        (
            "Move to New Window",
            "panel_to_window",
            &[],
            (PANEL, 4),
            "tear off monitor detach",
            "Give this panel a window of its own. Closing that brings it back",
            ask!(Arrange::Out { copy: false }),
        ),
        (
            "Copy to New Window",
            "panel_copy_to_window",
            &[],
            (PANEL, 4),
            "duplicate area monitor",
            "Open a window with a panel like this one",
            ask!(Arrange::Out { copy: true }),
        ),
        (
            "Close Panel",
            "close_panel",
            &[],
            (PANEL, 5),
            "join area remove hide",
            "Give this panel's room to the one beside it",
            ask!(Arrange::Close),
        ),
        (
            "Next Workspace",
            "next_workspace",
            &["Ctrl+PageDown"],
            (SPACE, 0),
            "tab layout",
            "Go to the workspace after this one",
            ask!(Arrange::Along(true)),
        ),
        (
            "Previous Workspace",
            "previous_workspace",
            &["Ctrl+PageUp"],
            (SPACE, 0),
            "tab layout",
            "Go to the workspace before this one",
            ask!(Arrange::Along(false)),
        ),
        (
            "New Workspace...",
            "new_workspace",
            &[],
            (SPACE, 1),
            "save layout add tab",
            "Keep the panels as they are now under a name of their own",
            |l, a| l.arrange.push(Arrange::Add(a.text("name").into())),
        ),
        (
            "Rename Workspace...",
            "rename_workspace",
            &[],
            (SPACE, 1),
            "layout tab name",
            "Call this workspace something else",
            |l, a| l.arrange.push(Arrange::Rename(a.text("name").into())),
        ),
        (
            "Move Workspace Left",
            "workspace_left",
            &[],
            (SPACE, 2),
            "reorder tab layout",
            "Put this workspace before the one at its left",
            ask!(Arrange::Shift(false)),
        ),
        (
            "Move Workspace Right",
            "workspace_right",
            &[],
            (SPACE, 2),
            "reorder tab layout",
            "Put this workspace after the one at its right",
            ask!(Arrange::Shift(true)),
        ),
        (
            "Delete Workspace",
            "delete_workspace",
            &[],
            (SPACE, 3),
            "remove tab layout",
            "Take away a workspace you made. The three that came with Orrastra stay",
            ask!(Arrange::Delete),
        ),
    ];
    let mut all: Vec<Command> = rows
        .into_iter()
        .map(|(name, id, keys, menu, words, help, run)| Command {
            keys,
            words,
            ..plain(id, name, menu, help, Run::Window(run))
        })
        .collect();
    for (id, name, run) in [
        ("go_layout", "Layout", ask!(Arrange::Go("Layout"))),
        ("go_modeling", "Modeling", ask!(Arrange::Go("Modeling"))),
        ("go_shading", "Shading", ask!(Arrange::Go("Shading"))),
    ] as [(_, _, fn(&mut Look, &super::Args)); 3]
    {
        all.push(Command {
            words: "workspace tab",
            ..plain(id, name, (SPACE, 4), "Go to this workspace", Run::Window(run))
        });
    }
    for command in &mut all {
        if ["new_workspace", "rename_workspace"].contains(&command.id) {
            command.inputs = vec![text("name", "Name", "What its tab says")];
        }
    }
    all
}
