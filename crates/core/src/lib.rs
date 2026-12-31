// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything between a scene and a window: docs/DESIGN.md. Knows no toolkit and no graphics card, so a test drives
//! it just as the window does.

mod addons;
pub mod ai;
mod camera;
mod canvas;
mod clocks;
mod commands;
mod complete;
mod desk;
mod edit;
mod events;
mod family;
mod folders;
mod graph;
mod home;
mod journal;
mod keyed;
mod lines;
mod look;
mod memory;
mod near;
mod outliner;
mod paper;
mod performance;
mod practice;
mod preferences;
mod pulse;
mod python;
mod recover;
mod remake;
mod rights;
mod scripts;
mod search;
mod sessions;
mod tools;
mod trial;

pub use addons::{Addon, Addons, Offer, Panel as AddonPanel, PanelRow};
pub use camera::{Camera, SIDES};
pub use canvas::{
    CARD_WIDTH, CARD_WIDTHS, Canvas, CanvasNote, CardKind, CardRow, CardWire, LINE, NodeCard, NodeFrame, Plug, ROW,
    SPREAD, TITLE, in_file, on_canvas, shown_settings,
};
pub use clocks::{Clocks, Speeds, WindowMeter};
pub use commands::{
    Args, Command, EXAMPLES, Run, STEPS, Where, WhichStep, command, commands, count_pattern, custom_values, help, link,
    saved, unused, with_ids, with_labels,
};
pub use complete::{Offered, complete};
pub use desk::{Ask, Broken, Copied, Desk, History, Last, Notice, Start, State, Who, change};
pub use edit::Edit;
pub use events::{Allow, SceneScript, scene_scripts};
pub use folders::Folders;
pub use home::{Home, Recent};
pub use lines::{line, lines, python as python_value};
pub use look::{
    Alone, Arrange, Colors, Editor, Go, Kinds, Look, Navigation, Opens, Outline, Seen, Shading, Task, Through, View,
    Ways,
};
pub use memory::Use;
pub use orrastra_jobs::{Job, Jobs, Urgency};
pub use orrastra_store::{CardMemory, size};
pub use outliner::{Filter, Hides, Outliner, Row, RowKind, Sort, hidden_by};
pub use performance::{Average, Load, PerformanceLog};
pub use practice::hall;
pub use preferences::{Kept, Preference, PreferenceChange, Preferences, import, plain_name, preferences};
pub use pulse::Pulse;
pub use python::{CONSOLE, Line, LineKind, Mistake, Python, Running, Script, wall_is_at};
pub use recover::Conflict;
pub use scripts::{Page, Scripts};
pub use search::{Found, FoundKind, Search, search};
pub use sessions::Session;
pub use tools::{Drag, Handling, Hold, Lock, Pivot, Pointer, Tool};
pub use trial::{Part, Trial};

/// For every program that uses this crate. Results are large and come and go many times a second: the allocator of Windows gives each
/// back to the system and asks for it anew, and all workers wait for each other there. This one keeps some for the next.
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Takes a lock, also after a thread broke while it held it: what is kept under ours is whole at every step.
pub(crate) fn lock<T>(what: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
