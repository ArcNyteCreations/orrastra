// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything between a scene and a window: docs/DESIGN.md. Knows no toolkit and no graphics card, so a test drives
//! it just as the window does.

mod addons;
pub mod ai;
mod brushes;
mod camera;
mod canvas;
mod check;
mod clocks;
mod commands;
mod complete;
mod cutters;
mod desk;
mod drawings;
mod edit;
mod events;
mod family;
mod finals;
mod folders;
mod follow;
mod forest;
mod gltf_out;
mod graph;
mod home;
mod journal;
mod keyed;
mod kit;
mod leaving;
mod lengths;
mod lines;
mod look;
mod memory;
mod near;
mod open_pbr_out;
mod outliner;
mod paper;
mod performance;
mod picks;
mod practice;
mod preferences;
mod pulse;
mod python;
mod recover;
mod remake;
mod rights;
mod rulers;
mod scripts;
mod search;
mod sessions;
mod sheets;
mod simulations;
mod solid;
mod steps;
mod surface;
mod tools;
mod town;
mod trial;
mod view_settings;
mod worker;

pub use addons::{Addon, Addons, Offer, Panel as AddonPanel, PanelRow};
pub use brushes::{Brushes, Kit};
pub use camera::{Camera, SIDES};
pub use canvas::{
    CARD_WIDTH, CARD_WIDTHS, Canvas, CanvasNote, CardKind, CardRow, CardWire, LINE, NodeCard, NodeFrame, Plug, ROW,
    SPREAD, TITLE, in_file, on_canvas, shown_settings,
};
pub use check::{Checked, Fault, FaultKind, Limits, Report, check};
pub use clocks::{Answers, Clocks, Speeds, WindowMeter};
pub use commands::drops::{Falling, FinishedShapes, GivenUp};
pub use commands::material_out::{SIZES as PICTURE_SIZES, leave as leaving, meant as material_meant};
pub use commands::{AXES, HasSections, sections_of};
pub use commands::{
    Adding, Args, BEVEL, Command, EXAMPLES, Image, LoopLines, MOST_CUTS, MirrorPlane, Repeats, Run, STEPS, Unseen,
    Where, WhichStep, adding, bevel_of, beveled_by, chance, command, commands, copies_now, count_pattern, curve_of,
    custom_values, has_mirrors, help, hidden_as_written, hidden_parts, is_left_over, is_masked, is_off, kept_planes,
    layers_stay, link, loop_lines, mirror_plane, names_things, nearby, onto_now, onto_what_is_gone, painted_by,
    projected_by, read_curve, read_hidden, repeats, saved, sculpted_by, unused, went_onto, with_ids, with_labels,
};
pub use complete::{Offered, complete};
pub use cutters::{cutter_of, cutter_says, way_of};
pub use desk::{
    Ask, Broken, Copied, Desk, Dragged, History, Last, LooseDesk, Notice, PickParts, Start, State, Who, change,
};
pub use edit::Edit;
pub use events::{Allow, SceneScript, scene_scripts, scripts_of_render};
pub use finals::{
    Codec, Eye, Final, FinalNow, Finals, Format, HAND_RESTS, KeptPicture, Progress, RENDER, SLOTS, Slot, Slots, Stage,
    VideoOf, Wanted, Wish, apart, encoder, file_of, frames_in, how_made, is_full, is_whole, long, made_apart,
    now_in_words, sound_of_video, step, unfinished,
};
pub use folders::Folders;
pub use forest::{Woods, forest};
pub use home::{Home, Recent};
pub use kit::KitPiece;
pub use leaving::{Leaving, MaterialFile};
pub use lengths::{FarOff, far_off};
pub use lines::{line, lines, python as python_value};
pub use look::{
    Aim, Alone, Arrange, Channel, Colors, Compare, Editor, Go, Kinds, Look, Navigation, Only, Opens, Outline, Pie,
    RenderAsk, Seen, Shading, Task, Through, View, Ways, shown_mask,
};
pub use memory::Use;
pub use orrastra_jobs::{Job, Jobs, Urgency};
pub use orrastra_store::{CardMemory, CardShare, CardUse, Short, size};
pub use outliner::{Filter, Hides, Outliner, Row, RowKind, Sort, hidden_by};
pub use performance::{Average, Load, PerformanceLog, Rendered};
pub use picks::{Among, Body, Item, Known, Nets, On, Sizes};
pub use practice::{hall, panel};
pub use preferences::{Kept, Preference, PreferenceChange, Preferences, import, plain_name, preferences};
pub use pulse::Pulse;
pub use python::{CONSOLE, Line, LineKind, Mistake, Python, Running, Script, wall_is_at};
pub use recover::Conflict;
pub use rulers::{Reading, ReadingKind, Ruler, Standpoint, Stood, Tip, TipSpot, rulers};
pub use scripts::{Page, Scripts};
pub use search::{Found, FoundKind, Search, more_words, search, zone_of};
pub use sessions::Session;
pub use simulations::{Going, Simulating};
pub use solid::{MATCAPS, SolidLook, solid_settings};
pub use steps::{StepRow, Steps, lost_parts};
pub use tools::{
    Axes, Base, CURSOR, Handling, MEASURE, PAINT, Pivot, Pointer, SCULPT, SHAPE, Snapping, Target, Targets, round_to,
};
pub use town::{district, write as write_town};
pub use trial::{Cutting, From, Part, Trial};
pub use view_settings::{ViewSetting, Viewing, view_settings};
pub use worker::{SIMULATE, simulate_here};

/// Takes a lock, also after a thread broke while it held it: what is kept under ours is whole at every step.
pub(crate) fn lock<T>(what: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
