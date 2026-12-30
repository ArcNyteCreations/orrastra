// SPDX-License-Identifier: GPL-3.0-or-later
//! What `qml` sees of Orrastra: `App`, with what to show and what the hand can do. Lives on the window's thread, and only
//! passes things on: the scene's thread and the jobs do the work.

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cxx_qt::{CxxQtThread, CxxQtType, Threading};
use cxx_qt_lib::{QList, QString};
use orrastra_core::{
    Args, Ask, CARD_WIDTH, Clocks, Command, Desk, Drag, Look, Panel, Pointer, Reading, RowKind, Run, SPREAD, Seen,
    Shading, State, Tool, Trial, Where, Workspace, command, commands, search,
};
use orrastra_scene::{Kind, Name, Setting, Value};
use orrastra_view::{Eye, Part, Parts, Shown};

use crate::keys;
use crate::lists::SEEN;
use crate::{graph, pictures, settings};

#[cxx_qt::bridge]
pub mod ffi {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qlist.h");
        type QList_f64 = cxx_qt_lib::QList<f64>;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        // the scene
        #[qproperty(QString, name)]
        #[qproperty(bool, changed)]
        #[qproperty(QString, undo)]
        #[qproperty(QString, redo)]
        #[qproperty(i32, version)]
        #[qproperty(QString, picked)]
        #[qproperty(i32, picked_count)]
        #[qproperty(i32, objects)]
        #[qproperty(i32, nodes)]
        // the window
        #[qproperty(i32, workspace)]
        #[qproperty(i32, panel)]
        #[qproperty(bool, sidebar)]
        #[qproperty(bool, tools)]
        #[qproperty(bool, searching)]
        #[qproperty(bool, meter)]
        #[qproperty(bool, colors)]
        #[qproperty(bool, grid)]
        #[qproperty(bool, flat)]
        #[qproperty(i32, opened)]
        #[qproperty(i32, saved)]
        #[qproperty(bool, trial)]
        #[qproperty(i32, tool)]
        // what goes on
        #[qproperty(QString, notice)]
        #[qproperty(bool, notice_bad)]
        #[qproperty(i32, notice_number)]
        #[qproperty(QString, jobs)]
        #[qproperty(bool, running)]
        #[qproperty(QString, log)]
        #[qproperty(QString, speed)]
        #[qproperty(QString, hint)]
        // The handles on what is picked: the middle and the ends of the three axes, in pixels. Empty without.
        #[qproperty(QList_f64, handles)]
        // Which way X, Y and Z go in the view: right, up and toward the person.
        #[qproperty(QList_f64, axes)]
        type App = super::AppRust;

        /// The view needs a new picture.
        #[qsignal]
        fn view_changed(self: Pin<&mut App>);
        #[qsignal]
        fn graph_changed(self: Pin<&mut App>);
        #[qsignal]
        fn objects_changed_all(self: Pin<&mut App>);
        #[qsignal]
        fn settings_changed_all(self: Pin<&mut App>);
        /// The node editor is to show this box.
        #[qsignal]
        fn frame_nodes(self: Pin<&mut App>, left: f64, top: f64, width: f64, height: f64);
        /// A command needs its inputs from the person.
        #[qsignal]
        fn ask_for(self: Pin<&mut App>, id: QString);
        /// What is being typed counts now: the scene is about to be saved.
        #[qsignal]
        fn finish_typing(self: Pin<&mut App>);
        /// The window is to close, after what isn't saved was asked about.
        #[qsignal]
        fn leaves(self: Pin<&mut App>);
        /// This command replaces the scene. The person is asked first what becomes of changes that are not saved.
        #[qsignal]
        fn losing(self: Pin<&mut App>, id: QString);
        /// The object list is to show this row.
        #[qsignal]
        fn show_row(self: Pin<&mut App>, row: i32);

        /// Every command there is, for the menus.
        #[qinvokable]
        fn commands(self: &App) -> QString;
        /// Why a command can't be used now; empty when it can.
        #[qinvokable]
        fn refuses(self: &App, id: &QString) -> QString;
        /// Runs a command, or asks for its inputs first.
        #[qinvokable]
        fn run(self: Pin<&mut App>, id: &QString);
        /// The same for one that replaces the scene, when the person has been asked.
        #[qinvokable]
        fn run_surely(self: Pin<&mut App>, id: &QString);
        /// Something was asked for that does not show yet, not in `changed` either.
        #[qinvokable]
        fn behind(self: &App) -> bool;
        /// The same with inputs, as texts in JSON.
        #[qinvokable]
        fn run_with(self: Pin<&mut App>, id: &QString, inputs: &QString);
        #[qinvokable]
        fn find(self: &App, query: &QString) -> QString;
        #[qinvokable]
        fn run_found(self: Pin<&mut App>, query: &QString, place: i32);
        /// A key that no field wanted. `over` is what the mouse is over: 1 the view, 2 the nodes.
        #[qinvokable]
        fn key(self: Pin<&mut App>, key: i32, held: i32, over: i32) -> bool;
        #[qinvokable]
        fn stop_search(self: Pin<&mut App>);
        #[qinvokable]
        fn pick_tool(self: Pin<&mut App>, tool: i32);

        /// The view, in pixels.
        #[qinvokable]
        fn view_size(self: Pin<&mut App>, width: f64, height: f64);
        /// Gives what the drag is: 0 nothing, 1 it moves what is picked, 2 a box to pick with.
        #[qinvokable]
        fn view_press(self: Pin<&mut App>, x: f64, y: f64, button: i32, held: i32) -> i32;
        #[qinvokable]
        fn view_move(self: Pin<&mut App>, x: f64, y: f64, held: i32);
        #[qinvokable]
        fn view_release(self: Pin<&mut App>, x: f64, y: f64, held: i32);
        #[qinvokable]
        fn view_box(self: Pin<&mut App>, x: f64, y: f64, width: f64, height: f64, held: i32);
        #[qinvokable]
        fn view_wheel(self: Pin<&mut App>, steps: f64);
        /// By the buttons over the view, and the ball of axes: parts of the view's height.
        #[qinvokable]
        fn view_turn(self: Pin<&mut App>, x: f64, y: f64);
        #[qinvokable]
        fn view_pan(self: Pin<&mut App>, x: f64, y: f64);
        /// Looks along X, Y or Z.
        #[qinvokable]
        fn view_from(self: Pin<&mut App>, axis: i32, back: bool);

        /// Among the cards. Gives 0 for nothing, 1 for a card, 2 for a plug.
        #[qinvokable]
        fn nodes_press(self: Pin<&mut App>, x: f64, y: f64, reach: f64, held: i32) -> i32;
        #[qinvokable]
        fn nodes_drag(self: Pin<&mut App>, x: f64, y: f64);
        /// Where the pulled wire starts, and which way it leaves.
        #[qinvokable]
        fn nodes_wire(self: &App) -> QList_f64;
        #[qinvokable]
        fn nodes_release(self: Pin<&mut App>, x: f64, y: f64, reach: f64, held: i32);
        #[qinvokable]
        fn nodes_box(self: Pin<&mut App>, x: f64, y: f64, width: f64, height: f64, held: i32);
        #[qinvokable]
        fn nodes_frame(self: Pin<&mut App>);
        /// Where a new card goes.
        #[qinvokable]
        fn nodes_middle(self: Pin<&mut App>, x: f64, y: f64);

        #[qinvokable]
        fn filter(self: &App, query: &QString);
        #[qinvokable]
        fn pick_row(self: Pin<&mut App>, row: i32, held: i32);
        #[qinvokable]
        fn step_row(self: Pin<&mut App>, by: i32, held: i32);
        /// The eye or the camera of a row: for all that is picked when the row is.
        #[qinvokable]
        fn toggle_row(self: Pin<&mut App>, row: i32, render: bool);

        /// A new number for a drag. Steps with the same number are one step to undo.
        #[qinvokable]
        fn new_drag(self: Pin<&mut App>) -> i32;
        /// Changes a setting, or tells why not and gives false. No drag is 0.
        #[qinvokable]
        fn set(self: &App, node: &QString, setting: &QString, part: i32, value: &QString, drag: i32) -> bool;
        #[qinvokable]
        fn rename(self: &App, node: &QString, label: &QString);
        /// Where an object is in the list now, and a setting on its page. -1 when it isn't there.
        #[qinvokable]
        fn object_row(self: &App, node: &QString) -> i32;
        #[qinvokable]
        fn setting_row(self: &App, node: &QString, setting: &QString, part: i32) -> i32;
        /// Puts a setting back to what it is without anyone's doing.
        #[qinvokable]
        fn reset(self: &App, node: &QString, setting: &QString);
        /// Opens or closes a box of settings.
        #[qinvokable]
        fn turn_box(self: Pin<&mut App>, node: &QString);

        #[qinvokable]
        fn stop_job(self: &App, name: &QString);
        /// Asked twice a second while the meter shows.
        #[qinvokable]
        fn measure(self: Pin<&mut App>);

        /// The part of the trial and how far it is; empty at the end.
        #[qinvokable]
        fn trial_now(self: Pin<&mut App>) -> QList_f64;
        #[qinvokable]
        fn hand_mouse(self: &App, x: f64, y: f64, button: i32, down: bool, moves: bool);
        #[qinvokable]
        fn hand_types(self: &App, text: &QString);
    }

    impl cxx_qt::Threading for App {}
    impl cxx_qt::Initialize for App {}
}

pub struct AppRust {
    name: QString,
    changed: bool,
    undo: QString,
    redo: QString,
    version: i32,
    picked: QString,
    picked_count: i32,
    objects: i32,
    nodes: i32,
    workspace: i32,
    panel: i32,
    sidebar: bool,
    tools: bool,
    searching: bool,
    meter: bool,
    colors: bool,
    grid: bool,
    flat: bool,
    opened: i32,
    saved: i32,
    told_broken: bool,
    trial: bool,
    tool: i32,
    notice: QString,
    notice_bad: bool,
    notice_number: i32,
    jobs: QString,
    running: bool,
    log: QString,
    speed: QString,
    hint: QString,
    handles: QList<f64>,
    axes: QList<f64>,

    look: Look,
    state: Arc<State>,
    reading: Arc<Reading>,
    parts: Parts,
    /// The scene the parts were made of.
    parts_of: u64,
    newest: u64,
    size: [f64; 2],
    drag: Hold,
    /// Where the pointer was last, in pixels of the view.
    at: [f64; 2],
    drags: u64,
    cards: Option<Cards>,
    row: i32,
    turned: std::collections::HashSet<Name>,
    lines: u64,
    drawn: (u64, Arc<[Name]>),
    middle: [f64; 2],
    frame_new: bool,
    playing: Option<Trial>,
}

/// What the mouse does in the view.
enum Hold {
    None,
    Turn,
    Pan,
    /// Pressed, and not moved yet: where, and what it was on.
    Click([f64; 2]),
    Box,
    /// `held` by a button; else it follows the mouse until a click. `sent` when it has changed something.
    Tool {
        drag: Drag,
        held: bool,
        sent: bool,
    },
}

/// What the mouse does among the cards.
enum Cards {
    Move {
        from: [f64; 2],
        number: u64,
        moved: bool,
        node: Name,
    },
    /// A wire from an output, or from an input when `into`.
    Wire {
        node: Name,
        plug: Name,
        into: bool,
        from: [f32; 2],
    },
}

const SHIFT: i32 = 0x0200_0000;
const CTRL: i32 = 0x0400_0000;
const LEFT: i32 = 1;
const RIGHT: i32 = 2;
const HANDLE: f64 = 80.0; // pixels

type Waker = CxxQtThread<ffi::App>;
static WAKER: Mutex<Option<Waker>> = Mutex::new(None);
static WAKES: AtomicBool = AtomicBool::new(false);
static DESK: LazyLock<Desk> = LazyLock::new(|| Desk::open(wake));
/// Made by a job, and not taken by the window yet: what is seen, and of which scene.
static PARTS: Mutex<Option<(u64, Parts)>> = Mutex::new(None);
static MAKING: AtomicBool = AtomicBool::new(false);
static DRAWING: AtomicBool = AtomicBool::new(false);
static DRAWN: AtomicBool = AtomicBool::new(false);

/// Says that a job is on, until it is done or stopped.
struct Busy(&'static AtomicBool);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
        wake();
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// There is something new to see. From any thread; many at once come as one.
pub fn wake() {
    let waker = lock(&WAKER);
    let Some(waker) = &*waker else { return };
    if !WAKES.swap(true, Ordering::AcqRel) {
        let _ = waker.queue(|app| {
            WAKES.store(false, Ordering::Release);
            app.look_again();
        }); // fails only while closing
    }
}

/// Waits until everything that is being saved is on the disk.
pub fn close() {
    DESK.close();
}

fn text(what: &str) -> QString {
    QString::from(what)
}

fn args<const N: usize>(all: [(&str, Value); N]) -> Args {
    all.into_iter().map(|(n, v)| (n.into(), v)).collect()
}

fn names<'a>(all: impl Iterator<Item = &'a Name>) -> Value {
    Value::List(all.map(|n| Value::Text(n.clone())).collect())
}

fn how(held: i32) -> Value {
    (if held & SHIFT != 0 { "toggle" } else { "new" }).into()
}

impl Default for AppRust {
    fn default() -> Self {
        let look = Look::default();
        AppRust {
            name: text(""),
            changed: false,
            undo: text(""),
            redo: text(""),
            version: 0,
            picked: text(""),
            picked_count: 0,
            objects: 0,
            nodes: 0,
            workspace: 0,
            panel: 0,
            sidebar: true,
            tools: true,
            searching: false,
            meter: false,
            colors: false,
            grid: true,
            flat: false,
            opened: 0,
            saved: 0,
            told_broken: false,
            trial: false,
            tool: 0,
            notice: text(""),
            notice_bad: false,
            notice_number: 0,
            jobs: text("[]"),
            running: false,
            log: text(""),
            speed: text(""),
            hint: text(""),
            handles: QList::default(),
            axes: QList::default(),
            look,
            state: Arc::default(),
            reading: Arc::default(),
            parts: Parts::default(),
            parts_of: 0,
            newest: 1,
            size: [1.0, 1.0],
            drag: Hold::None,
            at: [0.0; 2],
            drags: 0,
            cards: None,
            row: -1,
            turned: Default::default(),
            lines: 0,
            drawn: (0, Arc::default()),
            middle: [0.0; 2],
            frame_new: false,
            playing: None,
        }
    }
}

impl cxx_qt::Initialize for ffi::App {
    fn initialize(mut self: Pin<&mut Self>) {
        *lock(&WAKER) = Some(self.qt_thread());
        if let Some(path) = std::env::args_os()
            .skip(1)
            .find(|a| !a.to_string_lossy().starts_with("--"))
        {
            let path = path.to_string_lossy();
            DESK.run("load_scene", [("path", (&*path).into())]);
        }
        if std::env::args().any(|a| a == "--trial") {
            self.as_mut().rust_mut().look.trial = true;
        }
        self.as_mut().show_look();
        self.look_again();
    }
}

// ---- what is new ----

impl ffi::App {
    fn look_again(mut self: Pin<&mut Self>) {
        let state = DESK.now();
        let new = !Arc::ptr_eq(&state, &self.state);
        if new {
            let old = std::mem::replace(&mut self.as_mut().rust_mut().state, state.clone());
            // a scene that was just opened is shown whole; one that comes back with undo is not
            let newest = state.version > self.newest;
            self.as_mut().rust_mut().newest = state.version.max(self.newest);
            if newest && !state.changed() && state.undo.as_deref() == Some("Open") {
                self.as_mut().rust_mut().frame_new = true;
            }
            let other = old.picked != state.picked;
            DESK.used(old);
            self.as_mut().new_state(&state, other);
        }
        let reading = DESK.reading();
        if !Arc::ptr_eq(&reading, &self.reading) {
            let old = std::mem::replace(&mut self.as_mut().rust_mut().reading, reading.clone());
            DESK.used(old);
            SEEN.with_borrow_mut(|s| DESK.used(std::mem::replace(&mut s.reading, reading.clone())));
            self.as_mut().set_objects(reading.objects as i32);
            self.as_mut().objects_changed_all();
        }
        if DRAWN.swap(false, Ordering::AcqRel) {
            self.as_mut().graph_changed();
        }
        self.as_mut().make_graph();
        self.as_mut().make_parts();
        self.as_mut().frame();
        self.as_mut().show_work();
        if pictures::has_broken() && !std::mem::replace(&mut self.as_mut().rust_mut().told_broken, true) {
            self.as_mut().leaves();
        }
        self.view_changed();
    }

    fn new_state(mut self: Pin<&mut Self>, state: &Arc<State>, other: bool) {
        self.as_mut().set_opened(state.opened as i32);
        self.as_mut().set_name(text(&state.name()));
        self.as_mut().set_changed(state.changed());
        self.as_mut().set_saved(state.saved as i32);
        self.as_mut().set_undo(text(state.undo.as_deref().unwrap_or("")));
        self.as_mut().set_redo(text(state.redo.as_deref().unwrap_or("")));
        self.as_mut().set_nodes(state.scene.nodes().len() as i32);
        self.as_mut().set_picked_count(state.picked.len() as i32);
        let last = state.picked.last();
        let object = last.and_then(|n| state.scene.object_of(n));
        let label = object.map(|o| state.scene.objects().get(o).and_then(|r| r.text("label")).unwrap_or(o));
        let kind = last
            .and_then(|n| state.scene.nodes().get(n))
            .and_then(|n| orrastra_scene::kind(&n.kind));
        let name = label.cloned().or(kind.map(|k| k.name.clone())).unwrap_or_default();
        self.as_mut().set_picked(text(&name));
        let version = self.version.wrapping_add(1);
        self.as_mut().set_version(version);
        let entries = settings::entries(state, &self.turned);
        SEEN.with_borrow_mut(|s| {
            s.entries = entries;
            if other {
                s.picked = state.picked.iter().cloned().collect();
                s.last = state.picked.last().cloned();
            }
        });
        self.as_mut().settings_changed_all();
        if other {
            self.as_mut().objects_changed_all();
        }
        self.show_view();
    }

    /// Notices, jobs, and what scripts say.
    fn show_work(mut self: Pin<&mut Self>) {
        thread_local!(static LAST: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) });
        if let Some(notice) = DESK.notice().filter(|n| LAST.get() != Some(n.at)) {
            LAST.set(Some(notice.at));
            self.as_mut().set_notice(text(&notice.text));
            self.as_mut().set_notice_bad(notice.bad);
            let number = self.notice_number + 1;
            self.as_mut().set_notice_number(number);
        }
        let jobs = DESK.jobs().now();
        // short work in the background is nobody's concern
        let long = jobs.iter().filter(|j| j.since() > Duration::from_millis(300));
        let jobs = long.map(|j| {
            let done = Value::Real(j.done().map_or(-1.0, |d| (f64::from(d) * 100.0).round() / 100.0));
            object([
                ("name", Value::Text(j.name.clone())),
                ("done", done),
                ("must", j.must.into()),
            ])
        });
        let jobs = Value::List(jobs.collect()).write_short();
        self.as_mut().set_jobs(text(&jobs));
        self.as_mut().set_running(DESK.python().running());
        let lines = DESK.python().lines();
        if lines != self.lines {
            let (all, lines) = DESK.python().log();
            self.as_mut().rust_mut().lines = lines;
            self.set_log(text(&all.join("\n")));
        }
    }

    /// Works out what is seen, one at a time: while a hand drags, each is finished and shown before the next.
    fn make_parts(mut self: Pin<&mut Self>) {
        if let Some((version, parts)) = lock(&PARTS).take() {
            let old = std::mem::replace(&mut self.as_mut().rust_mut().parts, parts);
            DESK.used(old);
            self.as_mut().rust_mut().parts_of = version;
            self.as_mut().show_view();
        }
        if self.parts_of == self.state.version || MAKING.swap(true, Ordering::AcqRel) {
            return;
        }
        let (state, old) = (self.state.clone(), self.parts.clone());
        let (busy, stays) = (Busy(&MAKING), (self.state.version, self.parts.clone()));
        DESK.jobs().start(
            "3D view",
            "3D View",
            move |_| {
                let parts = Parts::of(&state.scene, &old, || Ok(()))?;
                Ok((state.version, parts))
            },
            move |did| {
                let _busy = busy;
                *lock(&PARTS) = Some(did.unwrap_or_else(|e| {
                    DESK.tell(&format!("{e:#}"), true);
                    stays // tried again when the scene changes, not before
                }));
            },
        );
    }

    fn make_graph(mut self: Pin<&mut Self>) {
        if self.panel != 1 {
            return;
        }
        let same = self.drawn.0 == Arc::as_ptr(&self.reading) as u64 && self.drawn.1 == self.state.picked;
        if same || DRAWING.swap(true, Ordering::AcqRel) {
            return;
        }
        let (state, reading) = (self.state.clone(), self.reading.clone());
        self.as_mut().rust_mut().drawn = (Arc::as_ptr(&reading) as u64, state.picked.clone());
        let busy = Busy(&DRAWING);
        DESK.jobs().start(
            "cards",
            "Node Editor",
            move |job| graph::make(&state.scene, &reading, &state.picked, &graph::newest(), job),
            move |did| {
                let _busy = busy;
                if let Ok(made) = did {
                    DESK.used(graph::put(made));
                    DRAWN.store(true, Ordering::Release);
                }
            },
        );
    }

    fn show_look(mut self: Pin<&mut Self>) {
        let look = self.look.clone();
        let workspace = Workspace::ALL.iter().position(|(w, _)| *w == look.workspace);
        self.as_mut().set_workspace(workspace.unwrap_or(0) as i32);
        self.as_mut().set_panel(match look.panel {
            None => 0,
            Some(Panel::Nodes) => 1,
            Some(Panel::Python) => 2,
        });
        self.as_mut().set_sidebar(look.sidebar);
        self.as_mut().set_tools(look.tools);
        self.as_mut().set_searching(look.search);
        self.as_mut().set_colors(look.shading == Shading::Color);
        self.as_mut().set_grid(look.grid);
        if std::mem::take(&mut self.as_mut().rust_mut().look.quit) {
            self.as_mut().leaves();
        }
        if std::mem::take(&mut self.as_mut().rust_mut().look.trial) && !self.trial {
            self.as_mut().start_trial();
        }
        if look.meter != self.meter {
            self.as_mut().set_meter(look.meter);
            self.as_mut().set_speed(text("Speed"));
            if !self.trial {
                pictures::set_clocks(look.meter.then(clocks));
            }
        }
        self.as_mut().frame();
        self.as_mut().make_graph();
        self.show_view();
    }

    /// The camera and what goes with it.
    fn show_view(mut self: Pin<&mut Self>) {
        let camera = self.look.camera;
        let ([right, up, back], flat) = (camera.axes(), camera.flat);
        self.as_mut().set_flat(flat);
        let axes = (0..3).flat_map(|i| [right[i], up[i], back[i]]).collect::<Vec<_>>();
        self.as_mut().set_axes(QList::from(axes));
        let handles = QList::from(self.handles_at());
        self.as_mut().set_handles(handles);
        pictures::show(Shown {
            parts: self.parts.clone(),
            picked: self.state.picked.clone(),
            eye: Eye {
                at: camera.eye(),
                axes: camera.axes(),
                half: if flat {
                    camera.half()
                } else {
                    orrastra_core::Camera::spread()
                },
                flat,
            },
            colors: self.colors,
            grid: self.grid,
        });
        self.view_changed();
    }

    fn picked_parts(&self) -> impl Iterator<Item = &Arc<Part>> {
        let places = self.state.picked.iter().filter_map(|n| self.parts.places.get(n));
        places.map(|p| &self.parts.all[*p as usize])
    }

    fn middle(&self) -> Option<[f64; 3]> {
        let (low, high) = Parts::bounds(self.picked_parts())?;
        Some(std::array::from_fn(|i| (low[i] + high[i]) / 2.0))
    }

    /// From -1 to 1 up, and the same measure across.
    fn in_view(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [w, h] = self.size;
        [(x * 2.0 - w) / h, (h - y * 2.0) / h]
    }

    fn in_pixels(&self, at: [f64; 3]) -> Option<[f64; 2]> {
        let [x, y, far] = self.look.camera.place(at);
        let [w, h] = self.size;
        (far > 0.0 || self.look.camera.flat).then_some([(x * h + w) / 2.0, (h - y * h) / 2.0])
    }

    fn handles_at(&self) -> Vec<f64> {
        if self.tool == 0 {
            return vec![];
        }
        let Some(middle) = self.middle() else { return vec![] };
        let Some(at) = self.in_pixels(middle) else {
            return vec![];
        };
        let [right, up, _] = self.look.camera.axes();
        let ends = (0..3).flat_map(|i| [at[0] + right[i] * HANDLE, at[1] - up[i] * HANDLE]);
        at.into_iter().chain(ends).collect()
    }

    /// Shows all, or what is picked, when that was asked for.
    fn frame(mut self: Pin<&mut Self>) {
        if self.frame_new && self.parts_of == self.state.version {
            self.as_mut().rust_mut().frame_new = false;
            let mut me = self.as_mut().rust_mut();
            (me.look.frame, me.look.nodes_seen) = (Some(Seen::All), Some(Seen::All));
        }
        if let Some(seen) = self.as_mut().rust_mut().look.nodes_seen.take() {
            self.as_mut().frame_cards(seen);
        }
        let Some(seen) = self.as_mut().rust_mut().look.frame.take() else {
            return;
        };
        let bounds = match seen {
            Seen::All => Parts::bounds(self.parts.all.iter()),
            Seen::Picked => Parts::bounds(self.picked_parts()),
        };
        if let Some((low, high)) = bounds {
            let mut look = self.as_mut().rust_mut();
            look.look.camera.frame(low, high);
            self.show_view();
        }
    }

    fn frame_cards(self: Pin<&mut Self>, seen: Seen) {
        let cards = &self.reading.cards;
        let mut bounds: Option<[f32; 4]> = None;
        let mut add = |i: usize| {
            let Some(card) = cards.get(i) else { return };
            let ([x, y], h) = (card.at, card.height());
            let [a, b, c, d] = bounds.unwrap_or([x, y, x, y]);
            bounds = Some([a.min(x), b.min(y), c.max(x + CARD_WIDTH), d.max(y + h)]);
        };
        match seen {
            Seen::All => (0..cards.len()).for_each(add),
            Seen::Picked => {
                let places = self.state.picked.iter().filter_map(|n| self.reading.places.get(n));
                places.for_each(|p| add(*p as usize));
            }
        }
        if let Some([a, b, c, d]) = bounds.map(|b| b.map(f64::from)) {
            self.frame_nodes(a, b, c - a, d - b);
        }
    }
}

fn clocks() -> Clocks {
    Clocks::start(|| {
        if let Some(waker) = &*lock(&WAKER) {
            let _ = waker.queue(|_| {
                pictures::clocks(|c| c.beat());
            });
        }
    })
}

fn object<const N: usize>(all: [(&str, Value); N]) -> Value {
    Value::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect())
}

fn shown_as(setting: &Setting) -> Value {
    let (kind, choices) = match &setting.kind {
        Kind::Number(_) => ("number", &[][..]),
        Kind::Numbers(_) => ("numbers", &[][..]),
        Kind::Choice(all) => ("choice", &all[..]),
        Kind::Switch => ("switch", &[][..]),
        Kind::Text => ("text", &[][..]),
    };
    let default = match &setting.default {
        Value::Text(t) => Value::Text(t.clone()),
        Value::List(all) => {
            let all: Vec<_> = all.iter().map(Value::write_short).collect();
            all.join(" ").as_str().into()
        }
        _ => "".into(),
    };
    object([
        ("id", Value::Text(setting.id.clone())),
        ("name", Value::Text(setting.name.clone())),
        ("help", Value::Text(setting.help.clone())),
        ("kind", kind.into()),
        ("choices", names(choices.iter())),
        ("default", default),
    ])
}

// ---- commands ----

/// Whether a person has to say something first.
fn asks(command: &Command) -> bool {
    command.name.ends_with("...") && !command.inputs.is_empty()
}

impl ffi::App {
    fn commands(&self) -> QString {
        let all = commands().iter().filter_map(|c| {
            let (menu, group) = c.menu?;
            Some(object([
                ("id", c.id.into()),
                ("name", c.name.into()),
                ("help", c.help.into()),
                ("key", keys::shown(c).as_str().into()),
                ("menu", menu.into()),
                ("group", Value::Int(group.into())),
                ("icon", c.icon.unwrap_or("").into()),
                ("inputs", Value::List(c.inputs.iter().map(shown_as).collect())),
            ]))
        });
        text(&Value::List(all.collect()).write_short())
    }

    fn refuses(&self, id: &QString) -> QString {
        let why = command(&id.to_string()).and_then(|c| (c.refuses)(&self.state));
        text(why.unwrap_or(""))
    }

    fn run(self: Pin<&mut Self>, id: &QString) {
        if let Some(command) = command(&id.to_string()) {
            self.start(command, Args::default());
        }
    }

    fn run_surely(self: Pin<&mut Self>, id: &QString) {
        if let Some(command) = command(&id.to_string()) {
            self.ask_or_go(command, Args::default());
        }
    }

    fn behind(&self) -> bool {
        DESK.behind() || self.state.version != DESK.now().version
    }

    fn run_with(self: Pin<&mut Self>, id: &QString, inputs: &QString) {
        let Some(command) = command(&id.to_string()) else {
            return;
        };
        let Ok(Value::Map(inputs)) = Value::read(&inputs.to_string()) else {
            return;
        };
        let given = command.inputs.iter().filter_map(|i| {
            let text = inputs.text(&i.id)?;
            let value = settings::input(i, text);
            (value != i.default).then(|| (i.id.clone(), value))
        });
        let given: Args = given.collect();
        self.go(command, given);
    }

    fn start(mut self: Pin<&mut Self>, mut command: &'static Command, args: Args) {
        if command.id == "save" && self.state.file.is_none() {
            command = orrastra_core::command("save_scene").expect("it is in the list");
        }
        match command.id {
            "save" | "save_scene" => self.as_mut().finish_typing(),
            "new_scene" | "load_scene" | "open_practice" | "run_trial" => return self.losing(text(command.id)),
            _ => {}
        }
        self.ask_or_go(command, args);
    }

    fn ask_or_go(self: Pin<&mut Self>, command: &'static Command, args: Args) {
        if asks(command) && args.0.is_empty() {
            match (command.refuses)(&self.state) {
                Some(why) => DESK.tell(why, true),
                None => self.ask_for(text(command.id)),
            }
        } else {
            self.go(command, args);
        }
    }

    fn go(mut self: Pin<&mut Self>, command: &'static Command, mut args: Args) {
        if let Run::Window(what) = command.run {
            what(&mut self.as_mut().rust_mut().look, &args);
            self.show_look();
            return;
        }
        if command.id == "add_node" && args.0.get("at").is_none() {
            args.0.set("at", self.middle.into());
        }
        DESK.ask(Ask {
            id: command.id.into(),
            args,
            drag: None,
        });
    }

    fn find(&self, query: &QString) -> QString {
        let all = search(&query.to_string()).into_iter().take(50).map(|f| {
            let place = f.command.menu.map_or("", |m| m.0);
            object([
                ("name", Value::Text(f.name)),
                ("help", f.command.help.into()),
                ("menu", place.into()),
                ("key", keys::shown(f.command).as_str().into()),
                ("why", (f.command.refuses)(&self.state).unwrap_or("").into()),
            ])
        });
        text(&Value::List(all.collect()).write_short())
    }

    fn run_found(self: Pin<&mut Self>, query: &QString, place: i32) {
        if let Some(found) = search(&query.to_string()).into_iter().nth(place as usize) {
            self.start(found.command, found.args);
        }
    }

    fn stop_search(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().look.search = false;
        self.set_searching(false);
    }

    fn key(mut self: Pin<&mut Self>, key: i32, held: i32, over: i32) -> bool {
        const ESCAPE: i32 = 0x0100_0000;
        if let Hold::Tool { drag, .. } = &mut self.as_mut().rust_mut().drag {
            match key {
                0x58..=0x5a if held & (CTRL | SHIFT) == 0 => {
                    drag.hold((key - 0x58) as usize);
                    self.pull(held);
                }
                ESCAPE => self.drop_tool(false),
                0x0100_0004 | 0x0100_0005 => self.drop_tool(true),
                _ => {}
            }
            return true;
        }
        let place = match over {
            1 => Where::View,
            2 => Where::Nodes,
            _ => Where::Anywhere,
        };
        let fits = |c: &&Command| (c.at == Where::Anywhere || c.at == place) && keys::fits(c, key, held);
        let Some(command) = commands().iter().find(fits) else {
            return false;
        };
        match command.id {
            "frame_all" if over == 2 => self.frame_cards(Seen::All),
            "frame_picked" if over == 2 => self.frame_cards(Seen::Picked),
            "move" => self.grab(Tool::Move),
            "rotate" => self.grab(Tool::Rotate),
            "run_script" => return false, // the panel has the code
            _ => self.start(command, Args::default()),
        }
        true
    }

    fn pick_tool(mut self: Pin<&mut Self>, tool: i32) {
        self.as_mut().set_tool(tool);
        self.show_view();
    }
}

// ---- the hand in the view ----

impl ffi::App {
    fn number(self: Pin<&mut Self>) -> u64 {
        let mut me = self.rust_mut();
        me.drags += 1;
        me.drags
    }

    fn new_drag(self: Pin<&mut Self>) -> i32 {
        self.number() as i32
    }

    fn view_size(mut self: Pin<&mut Self>, width: f64, height: f64) {
        self.as_mut().rust_mut().size = [width.max(1.0), height.max(1.0)];
        self.show_view();
    }

    fn pointer(&self, held: i32) -> Pointer {
        Pointer {
            at: self.in_view(self.at),
            steps: held & CTRL != 0,
            fine: held & SHIFT != 0,
        }
    }

    /// Takes what is picked in hand, by a key: it follows the mouse until a click.
    fn grab(mut self: Pin<&mut Self>, tool: Tool) {
        let Some(middle) = self.middle() else {
            DESK.tell("Pick an object first", true);
            return;
        };
        let number = self.as_mut().number();
        let drag = Drag::new(tool, middle, self.pointer(0), number);
        self.as_mut().rust_mut().drag = Hold::Tool {
            drag,
            held: false,
            sent: false,
        };
        self.tell_drag(0);
    }

    fn pull(mut self: Pin<&mut Self>, held: i32) {
        let (camera, to) = (self.look.camera, self.pointer(held));
        if let Hold::Tool { drag, sent, .. } = &mut self.as_mut().rust_mut().drag {
            *sent = true;
            DESK.ask(drag.ask(&camera, to));
        }
        self.tell_drag(held);
    }

    /// Lets go. What is not kept is undone.
    fn drop_tool(mut self: Pin<&mut Self>, keep: bool) {
        let was = std::mem::replace(&mut self.as_mut().rust_mut().drag, Hold::None);
        if let Hold::Tool { drag, sent: true, .. } = was
            && !keep
        {
            DESK.take_back(drag.number);
        }
        self.set_hint(text(""));
    }

    fn tell_drag(self: Pin<&mut Self>, held: i32) {
        let Hold::Tool { drag, .. } = &self.drag else { return };
        let by = drag.by(&self.look.camera, self.pointer(held));
        let (what, unit, digits) = match drag.tool {
            Tool::Move => ("Move", "m", 3),
            Tool::Rotate => ("Rotate", "°", 1),
        };
        let only = (0..3).filter(|i| match (drag.axis, drag.tool) {
            (Some(axis), _) => axis == *i,
            (None, Tool::Rotate) => by[*i] != 0.0,
            _ => true,
        });
        let mut told = what.to_owned();
        for i in only {
            told += &format!("   {} {:.digits$} {unit}", ["X", "Y", "Z"][i], by[i]);
        }
        self.set_hint(text(&told));
    }

    /// The handle under the pointer: an axis, or 3 for the middle.
    fn handle(&self, [x, y]: [f64; 2]) -> Option<usize> {
        let at = self.handles_at();
        let [cx, cy] = [*at.first()?, *at.get(1)?];
        let ends: [[f64; 2]; 3] = std::array::from_fn(|i| [at[2 + i * 2] - cx, at[3 + i * 2] - cy]);
        let (x, y) = (x - cx, y - cy);
        let reach = 8.0;
        if self.tool == 1 {
            let along = |i: &usize| {
                let [ex, ey] = ends[*i];
                let long = (ex * ex + ey * ey).max(1.0);
                let t = ((x * ex + y * ey) / long).clamp(0.2, 1.05);
                (x - ex * t).hypot(y - ey * t)
            };
            if x.hypot(y) < reach + 2.0 {
                return Some(3);
            }
            let near = (0..3).filter(|i| ends[*i][0].hypot(ends[*i][1]) > 12.0);
            return near
                .min_by(|a, b| along(a).total_cmp(&along(b)))
                .filter(|i| along(i) < reach);
        }
        // a ring goes around its axis, through the ends of the other two
        let from_ring = |i: usize| {
            let ([ax, ay], [bx, by]) = (ends[(i + 1) % 3], ends[(i + 2) % 3]);
            let steps = (0..64).map(|k| {
                let (s, c) = (f64::from(k) * std::f64::consts::TAU / 64.0).sin_cos();
                (x - ax * c - bx * s).hypot(y - ay * c - by * s)
            });
            steps.fold(f64::MAX, f64::min)
        };
        let near = (0..3).map(|i| (i, from_ring(i))).min_by(|a, b| a.1.total_cmp(&b.1))?;
        (near.1 < reach).then_some(near.0)
    }

    fn view_press(mut self: Pin<&mut Self>, x: f64, y: f64, button: i32, held: i32) -> i32 {
        if matches!(self.drag, Hold::Tool { .. }) {
            self.drop_tool(button == LEFT);
            return 0;
        }
        self.as_mut().rust_mut().at = [x, y];
        let alt = held & 0x0800_0000 != 0;
        let hold = if button == LEFT && !alt {
            match self.handle([x, y]).zip(self.middle()) {
                Some((handle, middle)) => {
                    let tool = if self.tool == 1 { Tool::Move } else { Tool::Rotate };
                    let number = self.as_mut().number();
                    let mut drag = Drag::new(tool, middle, self.pointer(held), number);
                    if handle < 3 {
                        drag.hold(handle);
                    }
                    Hold::Tool {
                        drag,
                        held: true,
                        sent: false,
                    }
                }
                None => Hold::Click([x, y]),
            }
        } else if button == RIGHT {
            return 0;
        } else if held & SHIFT != 0 {
            Hold::Pan
        } else {
            Hold::Turn
        };
        let tool = i32::from(matches!(hold, Hold::Tool { .. }));
        self.as_mut().rust_mut().drag = hold;
        tool
    }

    fn view_move(mut self: Pin<&mut Self>, x: f64, y: f64, held: i32) {
        let [ox, oy] = std::mem::replace(&mut self.as_mut().rust_mut().at, [x, y]);
        let by = [(x - ox) / self.size[1], (y - oy) / self.size[1]];
        match self.drag {
            Hold::None | Hold::Box => {}
            Hold::Turn => self.view_turn(by[0], by[1]),
            Hold::Pan => self.view_pan(by[0], by[1]),
            Hold::Click([sx, sy]) => {
                if (x - sx).hypot(y - sy) > 4.0 {
                    self.as_mut().rust_mut().drag = Hold::Box;
                }
            }
            Hold::Tool { .. } => self.pull(held),
        }
    }

    fn view_release(mut self: Pin<&mut Self>, x: f64, y: f64, held: i32) {
        match self.drag {
            Hold::Tool { held: false, .. } => return,
            Hold::Tool { .. } => return self.drop_tool(true),
            Hold::Click(_) => {
                let [from, way] = self.look.camera.ray(self.in_view([x, y]));
                let hit = self.parts.hit(from, way).map(|p| p.node.clone());
                if hit.is_some() || held & SHIFT == 0 {
                    let nodes = names(hit.iter());
                    DESK.run("select", [("nodes", nodes), ("how", how(held))]);
                }
                if let Some(row) = hit.and_then(|n| self.reading.rows.iter().position(|r| r.node == n)) {
                    self.as_mut().rust_mut().row = row as i32;
                    self.as_mut().show_row(row as i32);
                }
            }
            _ => {}
        }
        self.rust_mut().drag = Hold::None;
    }

    fn view_box(self: Pin<&mut Self>, x: f64, y: f64, width: f64, height: f64, held: i32) {
        let inside = |p: &&Arc<Part>| {
            let (low, high) = p.bounds();
            let at = self.in_pixels(std::array::from_fn(|i| (low[i] + high[i]) / 2.0));
            at.is_some_and(|[px, py]| px >= x && py >= y && px <= x + width && py <= y + height)
        };
        let all: Vec<&Name> = self.parts.all.iter().filter(inside).map(|p| &p.node).collect();
        let how = if held & SHIFT != 0 { "more" } else { "new" };
        DESK.run("select", [("nodes", names(all.into_iter())), ("how", how.into())]);
    }

    fn view_wheel(mut self: Pin<&mut Self>, steps: f64) {
        self.as_mut().rust_mut().look.camera.zoom(steps);
        self.show_view();
    }

    fn view_turn(mut self: Pin<&mut Self>, x: f64, y: f64) {
        self.as_mut().rust_mut().look.camera.orbit([x, y]);
        self.show_view();
    }

    fn view_pan(mut self: Pin<&mut Self>, x: f64, y: f64) {
        self.as_mut().rust_mut().look.camera.pan([x, y]);
        self.show_view();
    }

    fn view_from(mut self: Pin<&mut Self>, axis: i32, back: bool) {
        let (turn, tilt) = match (axis, back) {
            (0, false) => (0.0, 0.0),
            (0, true) => (180.0, 0.0),
            (1, false) => (90.0, 0.0),
            (1, true) => (-90.0, 0.0),
            (_, false) => (-90.0, 90.0),
            (_, true) => (-90.0, -90.0),
        };
        self.as_mut().rust_mut().look.camera.from(turn, tilt);
        self.show_view();
    }
}

// ---- the hand among the cards ----

/// What is at a place in the node editor.
enum At {
    Card(Name),
    Plug {
        node: Name,
        plug: Name,
        into: bool,
        at: [f32; 2],
    },
}

impl ffi::App {
    fn card_at(&self, x: f64, y: f64, reach: f64) -> Option<At> {
        let (x, y, reach) = (x as f32, y as f32, reach as f32);
        // the last drawn is on top
        for card in self.reading.cards.iter().rev() {
            let [cx, cy] = card.at;
            let (px, py) = (x - cx, y - cy);
            let inside = |by: f32| px >= -by && py >= -by && px <= CARD_WIDTH + by && py <= card.height() + by;
            if !inside(reach) {
                continue;
            }
            for (plugs, into) in [(&card.outputs, false), (&card.inputs, true)] {
                for (i, plug) in plugs.iter().enumerate() {
                    let at = card.plug(!into, i as u32);
                    if (at[0] - px).hypot(at[1] - py) < reach {
                        return Some(At::Plug {
                            node: card.name.clone(),
                            plug: plug.clone(),
                            into,
                            at: [cx + at[0], cy + at[1]],
                        });
                    }
                }
            }
            if inside(0.0) {
                return Some(At::Card(card.name.clone()));
            }
        }
        None
    }

    fn nodes_press(mut self: Pin<&mut Self>, x: f64, y: f64, reach: f64, held: i32) -> i32 {
        let (cards, what) = match self.card_at(x, y, reach) {
            None => (None, 0),
            Some(At::Card(node)) => {
                let picked = self.state.picked.contains(&node);
                if !picked || held & SHIFT != 0 {
                    DESK.run("select", [("nodes", names([&node].into_iter())), ("how", how(held))]);
                }
                let number = self.as_mut().number();
                (
                    Some(Cards::Move {
                        from: [x, y],
                        number,
                        moved: false,
                        node,
                    }),
                    1,
                )
            }
            Some(At::Plug { node, plug, into, at }) => {
                // a wire that is there comes off its input
                let wire = self.state.scene.wires_in(&node).find(|w| into && w.into == plug);
                let from = wire.map(|w| (w.from.clone(), w.out.clone()));
                let cards = match from {
                    Some((from, out)) => {
                        let input = [("target", Value::Text(node)), ("input", Value::Text(plug))];
                        DESK.run("disconnect", input);
                        let place = self.reading.places.get(&from).map(|p| &self.reading.cards[*p as usize]);
                        let i = place.and_then(|c| c.outputs.iter().position(|o| *o == out));
                        let at = place.zip(i).map_or(at, |(c, i)| {
                            let [px, py] = c.plug(true, i as u32);
                            [c.at[0] + px, c.at[1] + py]
                        });
                        Cards::Wire {
                            node: from,
                            plug: out,
                            into: false,
                            from: at,
                        }
                    }
                    None => Cards::Wire {
                        node,
                        plug,
                        into,
                        from: at,
                    },
                };
                (Some(cards), 2)
            }
        };
        self.rust_mut().cards = cards;
        what
    }

    fn nodes_drag(mut self: Pin<&mut Self>, x: f64, y: f64) {
        if let Some(Cards::Move {
            from, number, moved, ..
        }) = &mut self.as_mut().rust_mut().cards
        {
            *moved = true;
            let by = [
                ((x - from[0]) / f64::from(SPREAD[0])).round(),
                ((y - from[1]) / f64::from(SPREAD[1])).round(),
                0.0,
            ];
            DESK.ask(Ask {
                id: "move_nodes".into(),
                args: args([("by", by.into())]),
                drag: Some(*number),
            });
        }
    }

    fn nodes_wire(&self) -> QList<f64> {
        match &self.cards {
            Some(Cards::Wire { from, into, .. }) => {
                QList::from(vec![from[0].into(), from[1].into(), if *into { -1.0 } else { 1.0 }])
            }
            _ => QList::default(),
        }
    }

    fn nodes_release(mut self: Pin<&mut Self>, x: f64, y: f64, reach: f64, held: i32) {
        match self.as_mut().rust_mut().cards.take() {
            // a click on one of many picks it alone
            Some(Cards::Move { moved: false, node, .. }) if held & SHIFT == 0 && self.state.picked.len() > 1 => {
                DESK.run("select", [("nodes", names([&node].into_iter()))]);
            }
            Some(Cards::Wire { node, plug, into, .. }) => {
                let end = self.card_at(x, y, reach * 2.0);
                let Some(At::Plug {
                    node: other,
                    plug: its,
                    into: other_into,
                    ..
                }) = end
                else {
                    return;
                };
                if into == other_into {
                    return;
                }
                let [from, out, to, end] = if into {
                    [other, its, node, plug]
                } else {
                    [node, plug, other, its]
                };
                let ends = [("source", from), ("output", out), ("target", to), ("input", end)];
                DESK.run("connect", ends.map(|(n, v)| (n, Value::Text(v))));
            }
            _ => {}
        }
    }

    fn nodes_box(self: Pin<&mut Self>, x: f64, y: f64, width: f64, height: f64, held: i32) {
        let [x, y, w, h] = [x, y, width, height].map(|v| v as f32);
        let cards = self.reading.cards.iter().filter(|c| {
            let [cx, cy] = c.at;
            cx < x + w && cx + CARD_WIDTH > x && cy < y + h && cy + c.height() > y
        });
        let how = if held & SHIFT != 0 { "more" } else { "new" };
        DESK.run(
            "select",
            [("nodes", names(cards.map(|c| &c.name))), ("how", how.into())],
        );
    }

    fn nodes_frame(self: Pin<&mut Self>) {
        self.frame_cards(Seen::All);
    }

    fn nodes_middle(self: Pin<&mut Self>, x: f64, y: f64) {
        self.rust_mut().middle = [(x / f64::from(SPREAD[0])).round(), (y / f64::from(SPREAD[1])).round()];
    }
}

// ---- the lists ----

impl ffi::App {
    fn filter(&self, query: &QString) {
        DESK.filter(&query.to_string());
    }

    fn pick_row(mut self: Pin<&mut Self>, row: i32, held: i32) {
        let rows = &self.reading.rows;
        let Some(clicked) = rows.get(row as usize) else { return };
        let (nodes, how) = if held & SHIFT != 0 && self.row >= 0 {
            let (a, b) = (self.row.min(row) as usize, self.row.max(row) as usize);
            (
                names(
                    rows[a..=b]
                        .iter()
                        .filter(|r| r.kind == RowKind::Object)
                        .map(|r| &r.node),
                ),
                "more",
            )
        } else if clicked.kind == RowKind::Light {
            return; // a light has no node yet, so nothing to pick
        } else {
            let how = if held & CTRL != 0 { "toggle" } else { "new" };
            (names([&clicked.node].into_iter()), how)
        };
        DESK.run("select", [("nodes", nodes), ("how", how.into())]);
        self.as_mut().rust_mut().row = row;
    }

    fn step_row(mut self: Pin<&mut Self>, by: i32, held: i32) {
        let row = (self.row + by).clamp(0, self.reading.rows.len() as i32 - 1);
        if row >= 0 {
            self.as_mut().pick_row(row, held);
            self.show_row(row);
        }
    }

    fn toggle_row(self: Pin<&mut Self>, row: i32, render: bool) {
        let Some(row) = self.reading.rows.get(row as usize) else {
            return;
        };
        let nodes = match self.state.picked.contains(&row.node) {
            true => names(self.state.picked.iter()),
            false => names([&row.name].into_iter()),
        };
        DESK.run(if render { "toggle_render" } else { "toggle_view" }, [("nodes", nodes)]);
    }

    fn rename(&self, node: &QString, label: &QString) {
        let node = Name::from(node.to_string());
        let picked = DESK.now().picked.clone();
        let other = picked.last() != Some(&node);
        let pick = |all: Value| DESK.run("select", [("nodes", all), ("how", "new".into())]);
        if other {
            pick(names([&node].into_iter())); // the command is for what is picked last
        }
        DESK.run("rename", [("label", label.to_string().as_str().into())]);
        if other {
            pick(names(picked.iter()));
        }
    }

    fn object_row(&self, node: &QString) -> i32 {
        let node = node.to_string();
        let mut rows = self.reading.rows.iter();
        rows.position(|r| *r.node == *node).map_or(-1, |i| i as i32)
    }

    fn setting_row(&self, node: &QString, setting: &QString, part: i32) -> i32 {
        let (node, setting) = (node.to_string(), setting.to_string());
        SEEN.with_borrow(|s| {
            let mut all = s.entries.iter();
            all.position(|e| *e.node == *node && *e.setting == *setting && e.part == part)
        })
        .map_or(-1, |i| i as i32)
    }

    fn set(&self, node: &QString, setting: &QString, part: i32, value: &QString, drag: i32) -> bool {
        let (node, setting) = (node.to_string(), setting.to_string());
        match settings::typed(&DESK.now(), &node, &setting, part, &value.to_string()) {
            Ok(value) => {
                DESK.ask(Ask {
                    id: "set_node_param".into(),
                    args: args([
                        ("node", (&*node).into()),
                        ("param", (&*setting).into()),
                        ("value", value),
                    ]),
                    drag: (drag > 0).then_some(drag as u64),
                });
                true
            }
            Err(why) => {
                DESK.tell(&why, true);
                false
            }
        }
    }

    fn reset(&self, node: &QString, setting: &QString) {
        let (node, setting) = (node.to_string(), setting.to_string());
        let kind = self
            .state
            .scene
            .nodes()
            .get(&node)
            .and_then(|n| orrastra_scene::kind(&n.kind));
        if let Some(default) = kind.and_then(|k| k.setting(&setting)).map(|s| s.default.clone()) {
            let args = [
                ("node", (&*node).into()),
                ("param", (&*setting).into()),
                ("value", default),
            ];
            DESK.run("set_node_param", args);
        }
    }

    fn turn_box(mut self: Pin<&mut Self>, node: &QString) {
        let node: Name = node.to_string().into();
        let mut me = self.as_mut().rust_mut();
        if !me.turned.remove(&node) {
            me.turned.insert(node);
        }
        let entries = settings::entries(&self.state, &self.turned);
        SEEN.with_borrow_mut(|s| s.entries = entries);
        self.settings_changed_all();
    }

    fn stop_job(&self, name: &QString) {
        let name = name.to_string();
        let all = DESK.jobs().now();
        all.iter()
            .filter(|j| *j.name == *name && !j.must)
            .for_each(|j| j.stop());
    }
}

// ---- measuring ----

impl ffi::App {
    fn measure(self: Pin<&mut Self>) {
        let Some(s) = pictures::clocks(|c| c.take()) else {
            return;
        };
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let told = format!(
            "stop {:.0} · gap {:.0} · hand {:.0} ms",
            ms(s.stop),
            ms(s.gap),
            ms(s.lag)
        );
        self.set_speed(text(&told));
    }

    fn start_trial(self: Pin<&mut Self>) {
        pictures::set_clocks(Some(clocks()));
        self.set_trial(true);
    }

    fn trial_now(mut self: Pin<&mut Self>) -> QList<f64> {
        let mut me = self.as_mut().rust_mut();
        let trial = me.playing.get_or_insert_default();
        if let Some((part, far)) = pictures::clocks(|c| trial.now(c)).flatten() {
            return QList::from(vec![part as i32 as f64, far.into()]);
        }
        let report = trial.report().to_owned();
        me.playing = None;
        let meter = me.look.meter;
        pictures::set_clocks(meter.then(clocks));
        println!("{report}");
        self.as_mut().set_log(text(&report));
        if std::env::args().any(|a| a == "--trial") {
            self.as_mut().leaves(); // while the trial is on, closing asks nothing
        }
        self.as_mut().set_trial(false);
        self.as_mut().rust_mut().look.panel = Some(Panel::Python);
        self.show_look();
        QList::default()
    }

    fn hand_mouse(&self, x: f64, y: f64, button: i32, down: bool, moves: bool) {
        crate::glue::ffi::mouse(x, y, button, down, moves);
    }

    fn hand_types(&self, what: &QString) {
        crate::glue::ffi::type_text(&what.to_string());
    }
}
