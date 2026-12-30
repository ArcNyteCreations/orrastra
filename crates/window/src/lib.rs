// SPDX-License-Identifier: GPL-3.0-or-later
//! The inside of the window: takes what the person does, gives what to draw. It opens no window itself, so a test uses it
//! just as the program does.

mod bars;
mod form;
mod nodes;
mod script;
mod side;
mod view;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_core::{
    Args, Ask, Command, Desk, Drag, Look, Panel, Reading, Run, Speeds, State, Tool, Where, command, commands,
};
use orrastra_gpu::{Card, Image, Work};
use orrastra_scene::Value;
use orrastra_ui::accesskit::TreeUpdate;
use orrastra_ui::{Brush, Frame, Id, Input, Rect, Ui, rect, theme as t};
use orrastra_view::{Parts, Shown, Viewer};

use form::Form;
use nodes::Nodes;

/// All of Orrastra's window but the window.
pub struct Window {
    pub ui: Ui,
    inside: Inside,
}

/// One picture of the window, for [`Pen`].
#[derive(Clone)]
pub struct Picture {
    frame: Arc<Frame>,
    view: Option<(Shown, [u32; 2])>,
}

/// What a file is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Open,
    Save,
}

struct Inside {
    desk: Desk,
    look: Look,
    now: Arc<State>,
    reading: Arc<Reading>,
    parts: Worked<Parts>,
    nodes: Nodes,
    /// What is dragged in the view, and whether the mouse was in the view yet.
    drag: Option<(Drag, bool)>,
    /// Ctrl and Shift, as the drag last saw them.
    held: (bool, bool),
    view_area: Rect,
    list_area: Rect,
    /// The last number among the settings.
    number_area: Rect,
    report: Option<String>,
    printed: u64,
    /// The mouse went down in the view here: a click, or the start of a box.
    start: Option<[f32; 2]>,
    form: Option<Form>,
    file: Option<File>,
    /// The search is on screen, not only asked for.
    searching: bool,
    search: String,
    found: usize,
    filter: String,
    settings_filter: String,
    renaming: Option<orrastra_scene::Name>,
    /// Parts of the settings that were folded or unfolded by hand.
    folded: std::collections::HashMap<Id, bool>,
    /// Where the last pick in the list was, for Shift.
    anchor: Option<usize>,
    picked: Arc<[orrastra_scene::Name]>,
    is_picked: std::collections::HashSet<orrastra_scene::Name>,
    script: String,
    side: f32,
    list: f32,
    panel: f32,
    /// What waits because it would take away a scene that may not be saved.
    leaving: Option<Leaving>,
    closed: bool,
    speeds: Speeds, // measured by whoever opened the window
}

struct Leaving {
    then: Then,
    at: At,
}

/// What comes once nothing can be lost.
enum Then {
    Close,
    Do(&'static str),
    Open(std::path::PathBuf),
}

enum At {
    /// Waits until the scene has all the person did, then sees whether it is saved.
    Looks,
    Asks,
    /// Since when, and the version that was saved before.
    Saves(Instant, u64),
}

/// Something a job works out from the scene, a moment behind it.
struct Worked<T> {
    version: u64,
    done: Arc<Mutex<Arc<T>>>,
    /// A job holds this too until it is over.
    works: Arc<()>,
}

impl<T: Default + Send + Sync + 'static> Default for Worked<T> {
    fn default() -> Self {
        Worked {
            version: 0,
            done: Arc::default(),
            works: Arc::default(),
        }
    }
}

impl<T: Send + Sync + 'static> Worked<T> {
    fn get(&self) -> Arc<T> {
        self.done.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Has it worked out anew when `version` is new. What is being worked out gets done first: in a drag there is always a
    /// newer version, and stopping for each would show none of them.
    fn keep_up(
        &mut self,
        desk: &Desk,
        name: &str,
        version: u64,
        work: impl FnOnce(&T, &orrastra_core::Job) -> Result<T> + Send + 'static,
    ) {
        if self.version == version || Arc::strong_count(&self.works) > 1 {
            return;
        }
        self.version = version;
        let (old, done, works, waker) = (self.get(), self.done.clone(), self.works.clone(), desk.clone());
        desk.jobs().start(
            name,
            name,
            move |job| work(&old, job),
            move |new| {
                let new = new.map(|new| {
                    std::mem::replace(&mut *done.lock().unwrap_or_else(PoisonError::into_inner), Arc::new(new))
                });
                drop(works); // before the window looks again
                match new {
                    Ok(old) => {
                        waker.used(old);
                        waker.wake();
                    }
                    Err(e) => waker.tell(&format!("{e:#}"), true),
                }
            },
        );
    }
}

impl Window {
    pub fn new(desk: Desk) -> Window {
        let now = desk.now();
        Window {
            ui: Ui::default(),
            inside: Inside {
                look: Look::default(),
                reading: desk.reading(),
                parts: Worked::default(),
                nodes: Nodes::default(),
                drag: None,
                held: (false, false),
                view_area: Rect::default(),
                list_area: Rect::default(),
                number_area: Rect::default(),
                report: None,
                printed: 0,
                start: None,
                form: None,
                file: None,
                searching: false,
                search: String::new(),
                found: 0,
                filter: String::new(),
                settings_filter: String::new(),
                renaming: None,
                folded: Default::default(),
                anchor: None,
                picked: now.picked.clone(),
                is_picked: now.picked.iter().cloned().collect(),
                script: script::FIRST.into(),
                side: 320.0,
                list: 0.42,
                panel: 0.5,
                leaving: None,
                closed: false,
                speeds: Speeds::default(),
                now,
                desk,
            },
        }
    }

    pub fn desk(&self) -> &Desk {
        &self.inside.desk
    }

    /// What this window shows, for tests and for whoever opened it.
    pub fn look(&mut self) -> &mut Look {
        &mut self.inside.look
    }

    /// The person wants to close. Goes on in pictures until [`Window::closed`].
    pub fn close(&mut self) {
        self.inside.look.quit = true;
        self.ui.focus = None; // what is still being typed goes into the scene first
    }

    /// Nothing is left to ask: the window can go.
    pub fn closed(&self) -> bool {
        self.inside.closed
    }

    /// A file has to be chosen. Answer with [`Window::chosen`].
    pub fn wants_file(&mut self) -> Option<File> {
        self.inside.file.take()
    }

    /// The person chose a file, or none.
    pub fn chosen(&mut self, file: File, path: Option<&std::path::Path>) {
        match (file, path) {
            (File::Open, Some(path)) => self.inside.leave_for(&mut self.ui, Then::Open(path.into())),
            (File::Save, Some(path)) => self.inside.with_file("save_scene", path),
            (File::Save, None) => self.inside.leaving = None,
            (File::Open, None) => {}
        }
    }

    /// How fast the window was of late.
    pub fn measured(&mut self, speeds: Speeds) {
        self.inside.speeds = speeds;
    }

    /// The view, the node editor and a number among the settings, for the hand of the speed trial. Empty when not shown.
    pub fn places(&self) -> [Rect; 3] {
        [self.inside.view_area, self.inside.nodes.area, self.inside.number_area]
    }

    /// Shows how the speed trial went.
    pub fn report(&mut self, text: String) {
        self.inside.report = Some(text);
        self.ui.open(Id::of("report"), Rect::default());
    }

    /// The text that names the window.
    pub fn title(&self) -> String {
        let now = &self.inside.now;
        let star = if now.changed() { "*" } else { "" };
        format!("{star}{} - Orrastra", now.name())
    }

    /// Takes what happened, and gives the picture that shows it.
    pub fn picture(&mut self, input: Input) -> (Picture, Option<TreeUpdate>) {
        self.ui.begin(input);
        self.inside.number_area = Rect::default();
        let view = self.inside.show(&mut self.ui);
        let title = self.title();
        let (frame, access) = self.ui.end(&title);
        let frame = Arc::new(frame);
        (Picture { frame, view }, access)
    }
}

/// Draws pictures. Lives on the thread that draws; its letters come from [`orrastra_ui::Text::letters`].
pub struct Pen {
    brush: Brush,
    viewer: Viewer,
    gray: Image,
    last: Option<Last>,
    /// While the view moves only one of so many pixels is drawn, each way, when all of them would take the card too long.
    fewer: u32,
    /// What all pixels would take, in milliseconds.
    whole: f32,
}

/// The 3D view of the last picture, since when it is that one, and how it was drawn.
struct Last {
    shown: Shown,
    size: [u32; 2],
    since: Instant,
    fewer: u32,
    /// How many parts of the whole picture are drawn, and of how many. A long one comes in parts, so keys needn't wait for it.
    parts: Option<(u32, u32)>,
}

/// By `fewer`, what the card's times are kept under.
const VIEWS: [&str; 4] = ["", "view", "half view", "third view"];
/// The longest a moving view may keep the card busy, in milliseconds.
const MOVING: f32 = 12.0;
/// A view that rests this long is drawn whole.
const RESTS: Duration = Duration::from_millis(150);

impl Pen {
    pub fn new(card: &Arc<Card>, letters: orrastra_ui::Letters) -> Result<Pen> {
        Ok(Pen {
            brush: Brush::new(card, letters)?,
            viewer: Viewer::new(card)?,
            gray: Image::new(card, [1, 1], orrastra_gpu::Format::Gray)?,
            last: None,
            fewer: 1,
            whole: 0.0,
        })
    }

    /// Gives a time when the view is only drawn roughly: if nothing changes until then, drawing the same again draws all of it.
    pub fn draw(&mut self, work: &mut Work, canvas: &Image, picture: &Picture) -> Result<Option<Duration>> {
        let Some((shown, size)) = &picture.view else {
            self.brush.draw(work, canvas, &picture.frame, &[&self.gray])?;
            return Ok(None);
        };
        for (name, took) in work.times() {
            if let Some(n) = VIEWS.iter().position(|v| v == name) {
                // Pixels are what costs. It takes more pixels again only once that is surely quick enough.
                let whole = took * (n * n) as f32;
                self.whole = whole;
                let enough = |n: u32, most: f32| n == 3 || whole <= most * (n * n) as f32;
                let need = |most| (1..=3).find(|n| enough(*n, most)).unwrap_or(3);
                self.fewer = self.fewer.clamp(need(MOVING), need(0.7 * MOVING));
            }
        }
        let same = self.last.take().filter(|l| l.shown.same(shown) && l.size == *size);
        let fresh = same.is_none();
        let mut last = same.unwrap_or_else(|| Last {
            shown: shown.clone(),
            size: *size,
            since: Instant::now(),
            fewer: self.fewer,
            parts: None,
        });
        let left = RESTS.saturating_sub(last.since.elapsed());
        if last.fewer > 1 && left.is_zero() && !self.viewer.waits() {
            let (part, parts) = last
                .parts
                .unwrap_or((0, (self.whole / MOVING).ceil().clamp(1.0, 32.0) as u32));
            work.part("part of the view");
            self.viewer.draw_part(work, shown, *size, part, parts)?;
            last.parts = Some((part + 1, parts));
            if part + 1 == parts {
                last.fewer = 1;
            }
        }
        let rough = last.fewer > 1;
        // one that is there already takes no time, which says nothing
        work.part(if fresh { VIEWS[last.fewer as usize] } else { "window" });
        let view = self.viewer.draw(work, shown, size.map(|s| s.div_ceil(last.fewer)))?;
        self.last = Some(last);
        work.part("window");
        self.brush.draw(work, canvas, &picture.frame, &[view])?;
        Ok(if self.viewer.waits() {
            Some(Duration::ZERO)
        } else {
            rough.then_some(left)
        })
    }
}

impl Inside {
    fn show(&mut self, ui: &mut Ui) -> Option<(Shown, [u32; 2])> {
        let now = self.desk.now();
        if !Arc::ptr_eq(&now, &self.now) {
            self.desk.used(std::mem::replace(&mut self.now, now));
        }
        let reading = self.desk.reading();
        if !Arc::ptr_eq(&reading, &self.reading) {
            self.desk.used(std::mem::replace(&mut self.reading, reading));
        }
        let scene = self.now.scene.clone();
        self.parts
            .keep_up(&self.desk, "View", self.now.version, move |old, job| {
                Parts::of(&scene, old, || job.check())
            });
        if !Arc::ptr_eq(&self.picked, &self.now.picked) {
            self.picked = self.now.picked.clone();
            self.is_picked = self.picked.iter().cloned().collect();
            self.show_picked(ui);
        }

        let [w, h] = ui.input.size;
        let whole = rect(0.0, 0.0, w, h);
        ui.fill(whole, t::APP, 0.0);
        let mut rest = whole.inside(5.0);
        self.top_bar(ui, rest.top(44.0));
        self.bottom_bar(ui, rest.cut_bottom(42.0));
        rest.top(3.0);
        rest.cut_bottom(3.0);
        if self.look.sidebar {
            self.side = self.side.clamp(220.0, (w - 400.0).max(220.0));
            let side = rest.cut_right(self.side);
            let gap = rest.cut_right(5.0);
            self.side -= ui.split(Id::of("side"), gap, true);
            self.sidebar(ui, side);
        }
        if self.look.tools {
            self.tool_column(ui, rest.left(44.0));
            rest.left(3.0);
        }
        if let Some(panel) = self.look.panel {
            let tall = (rest.h * self.panel).clamp(120.0, (rest.h - 100.0).max(120.0));
            let area = rest.cut_bottom(tall);
            let gap = rest.cut_bottom(5.0);
            self.panel -= ui.split(Id::of("panel"), gap, false) / (rest.h + tall + 5.0).max(1.0);
            match panel {
                Panel::Nodes => self.node_editor(ui, area),
                Panel::Python => self.python(ui, area),
            }
        }
        let view = self.view(ui, rest);
        self.messages(ui, rest);
        self.over_everything(ui, whole);
        self.shortcuts(ui, rest);
        self.leave(ui, whole);
        view
    }

    /// Does a command as a button, a menu or a key asks for it.
    fn go(&mut self, ui: &mut Ui, id: &str) {
        let Some(command) = command(id) else { return };
        match (command.id, command.run) {
            ("move", _) => self.begin_drag(ui, Tool::Move),
            ("rotate", _) => self.begin_drag(ui, Tool::Rotate),
            ("new_scene" | "open_practice" | "run_trial", _) => self.leave_for(ui, Then::Do(command.id)),
            _ => self.go_now(ui, command),
        }
    }

    /// The same when nothing can be lost any more.
    fn go_now(&mut self, ui: &mut Ui, command: &'static Command) {
        match (command.id, command.run) {
            ("load_scene", _) => self.file = Some(File::Open),
            ("save_scene", _) => self.file = Some(File::Save),
            ("save", _) if self.now.file.is_none() => self.file = Some(File::Save),
            ("run_script", _) => self.desk.run("run_script", [("code", self.script.as_str().into())]),
            (_, Run::Window(run)) => {
                let args = command.fill(&Args::default()).unwrap_or_default();
                run(&mut self.look, &args);
                ui.again(0.0);
            }
            _ if command.name.ends_with("...") => {
                self.form = Some(Form::new(command, &self.now));
                ui.again(0.0);
            }
            _ => self.desk.run(command.id, []),
        }
    }

    fn shortcuts(&mut self, ui: &mut Ui, view: Rect) {
        // What lies over the window has the keys to itself.
        if self.drag.is_some() || self.form.is_some() || self.look.search || ui.something_open() {
            return;
        }
        let at = match () {
            () if self.nodes.area.has(ui.mouse().unwrap_or([-1.0; 2])) && self.look.panel == Some(Panel::Nodes) => {
                Where::Nodes
            }
            () if ui.mouse().is_some_and(|m| view.has(m)) => Where::View,
            () => Where::Anywhere,
        };
        for command in commands() {
            // The view's keys also work where nothing else wants them.
            let here = command.at == Where::Anywhere || command.at == at || at == Where::Anywhere;
            if here && command.keys.iter().any(|k| ui.key(k)) {
                match (command.refuses)(&self.now) {
                    Some(why) => self.desk.tell(why, true),
                    None => self.go(ui, command.id),
                }
            }
        }
    }

    /// Changes a setting, from any field that shows it.
    fn set(&self, node: &str, setting: &str, value: Value, drag: Option<u64>) {
        let args = [("node", node.into()), ("param", setting.into()), ("value", value)];
        self.desk.ask(Ask {
            id: "set_node_param".into(),
            args: args.into_iter().map(|(n, v)| (n.into(), v)).collect(),
            drag,
        });
    }

    fn select(&self, nodes: &[orrastra_scene::Name], how: &str) {
        let nodes = Value::List(nodes.iter().map(|n| Value::Text(n.clone())).collect());
        self.desk.run("select", [("nodes", nodes), ("how", how.into())]);
    }

    fn with_file(&self, id: &str, path: &std::path::Path) {
        self.desk.run(id, [("path", path.to_string_lossy().as_ref().into())]);
    }

    /// For all that takes the scene away: first asks about what is not saved.
    fn leave_for(&mut self, ui: &mut Ui, then: Then) {
        if self.leaving.as_ref().is_some_and(|l| matches!(l.at, At::Saves(..))) {
            return; // the answer is given and being done
        }
        ui.focus = None;
        ui.again(0.0);
        self.leaving = Some(Leaving { then, at: At::Looks });
    }

    /// Takes the next step of what waits in `leaving`.
    fn leave(&mut self, ui: &mut Ui, whole: Rect) {
        if std::mem::take(&mut self.look.quit) {
            self.leave_for(ui, Then::Close);
        }
        let Some(leaving) = &mut self.leaving else { return };
        match leaving.at {
            At::Looks if self.desk.behind() => ui.again(0.0),
            At::Looks if self.desk.now().changed() => {
                leaving.at = At::Asks;
                ui.open(Id::of("leave"), whole);
            }
            At::Looks => self.left(ui),
            At::Asks => {
                let first = match leaving.then {
                    Then::Close => "before closing",
                    _ => "first",
                };
                let answer = self.ask_to_save(ui, whole, first);
                let Some(leaving) = &mut self.leaving else { return };
                match answer {
                    Some(form::Answer::Save) => {
                        leaving.at = At::Saves(Instant::now(), self.now.saved);
                        self.go(ui, "save");
                    }
                    Some(form::Answer::DontSave) => self.left(ui),
                    Some(form::Answer::Cancel) => self.leaving = None,
                    None => {}
                }
            }
            // It is on disk. What was changed meanwhile is asked about again.
            At::Saves(_, before) if self.now.saved != before => {
                leaving.at = At::Looks;
                ui.again(0.0);
            }
            // it could not be saved: the scene stays, and the window says why
            At::Saves(since, _) if self.desk.notice().is_some_and(|n| n.bad && n.at > since) => self.leaving = None,
            At::Saves(..) => {}
        }
    }

    fn left(&mut self, ui: &mut Ui) {
        match self.leaving.take().map(|l| l.then) {
            Some(Then::Close) => {
                self.closed = true;
                ui.again(0.0);
            }
            Some(Then::Do(id)) => command(id).into_iter().for_each(|c| self.go_now(ui, c)),
            Some(Then::Open(path)) => self.with_file("load_scene", &path),
            None => {}
        }
    }

    /// What a menu shows.
    fn menu_of(&self, menu: &str) -> Vec<&'static Command> {
        let mut all: Vec<_> = commands()
            .iter()
            .filter(|c| c.menu.is_some_and(|m| m.0 == menu))
            .collect();
        all.sort_by_key(|c| c.menu.map(|m| m.1));
        all
    }
}
