// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything between a scene and a window: docs/DESIGN.md. Knows no toolkit and no graphics card, so a test drives
//! it just as the window does.

mod camera;
mod canvas;
mod clocks;
mod commands;
mod desk;
mod edit;
mod family;
mod folders;
mod graph;
mod home;
mod look;
mod outliner;
mod practice;
mod pulse;
mod python;
mod tools;
mod trial;

pub use camera::{Camera, SIDES};
pub use canvas::{
    CARD_WIDTH, CARD_WIDTHS, Canvas, CanvasNote, CardKind, CardRow, CardWire, LINE, NodeCard, NodeFrame, Plug, ROW,
    SPREAD, TITLE, in_file, on_canvas, shown_settings,
};
pub use clocks::{Clocks, Speeds};
pub use commands::{Args, Command, Found, Run, STEPS, Where, WhichStep, command, commands, rate, search, unused};
pub use desk::{Ask, Broken, Copied, Desk, History, Last, Notice, State, Who, change};
pub use edit::Edit;
pub use folders::Folders;
pub use home::{Home, Recent};
pub use look::{Alone, Kinds, Look, Navigation, Panel, Seen, Shading, Task, Through, View, Ways, Workspace};
pub use orrastra_jobs::{Job, Jobs, Urgency};
pub use outliner::{Filter, Hides, Outliner, Row, RowKind, Sort, hidden_by};
pub use practice::hall;
pub use pulse::Pulse;
pub use python::Python;
pub use tools::{Drag, Pointer, Tool};
pub use trial::{Part, Trial};

/// Takes a lock, also after a thread broke while it held it: what is kept under ours is whole at every step.
pub(crate) fn lock<T>(what: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
