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
use std::time::Instant;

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
    dragged: bool,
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
    /// Closing waits for an answer, or for a save.
    closing: Closing,
    speeds: Speeds, // measured by whoever opened the window
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Closing {
    No,
    Asks,
    Saves(Instant),
    Yes,
}

/// Something a job works out from the scene, a moment behind it.
struct Worked<T> {
    version: u64,
    done: Arc<Mutex<Arc<T>>>,
}

impl<T: Default + Send + Sync + 'static> Default for Worked<T> {
    fn default() -> Self {
        Worked {
            version: 0,
            done: Arc::default(),
        }
    }
}

impl<T: Send + Sync + 'static> Worked<T> {
    fn get(&self) -> Arc<T> {
        self.done.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Has it worked out anew when `version` is new.
    fn keep_up(
        &mut self,
        desk: &Desk,
        name: &str,
        version: u64,
        work: impl FnOnce(&T, &orrastra_core::Job) -> Result<T> + Send + 'static,
    ) {
        if self.version == version {
            return;
        }
        self.version = version;
        let (old, done, waker) = (self.get(), self.done.clone(), desk.clone());
        desk.jobs().start(
            name,
            name,
            move |job| work(&old, job),
            move |new| match new {
                Ok(new) => {
                    let old =
                        std::mem::replace(&mut *done.lock().unwrap_or_else(PoisonError::into_inner), Arc::new(new));
                    waker.used(old);
                    waker.wake();
                }
                Err(e) => waker.tell(&format!("{e:#}"), true),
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
                dragged: false,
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
                closing: Closing::No,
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
    }

    /// Nothing is left to ask: the window can go.
    pub fn closed(&self) -> bool {
        self.inside.closing == Closing::Yes
    }

    /// A file has to be chosen. Answer with [`Window::chosen`].
    pub fn wants_file(&mut self) -> Option<File> {
        self.inside.file.take()
    }

    /// The person chose a file, or none.
    pub fn chosen(&mut self, file: File, path: Option<&std::path::Path>) {
        let Some(path) = path else {
            self.inside.closing = Closing::No;
            return;
        };
        let id = match file {
            File::Open => "load_scene",
            File::Save => "save_scene",
        };
        self.inside
            .desk
            .run(id, [("path", path.to_string_lossy().as_ref().into())]);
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
}

impl Pen {
    pub fn new(card: &Arc<Card>, letters: orrastra_ui::Letters) -> Result<Pen> {
        Ok(Pen {
            brush: Brush::new(card, letters)?,
            viewer: Viewer::new(card)?,
            gray: Image::new(card, [1, 1], orrastra_gpu::Format::Gray)?,
        })
    }

    pub fn draw(&mut self, work: &mut Work, canvas: &Image, picture: &Picture) -> Result<()> {
        let view = match &picture.view {
            Some((shown, size)) => self.viewer.draw(work, shown, *size)?,
            None => &self.gray,
        };
        self.brush.draw(work, canvas, &picture.frame, &[view])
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
        if self.drag.is_some() || self.form.is_some() || self.look.search {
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

    /// Closing, with a question when something is not saved.
    fn leave(&mut self, ui: &mut Ui, whole: Rect) {
        if std::mem::take(&mut self.look.quit) && self.closing == Closing::No {
            self.closing = if self.now.changed() {
                Closing::Asks
            } else {
                Closing::Yes
            };
            if self.closing == Closing::Asks {
                ui.open(Id::of("leave"), whole);
            }
        }
        match self.closing {
            Closing::Asks => match self.ask_to_save(ui, whole) {
                Some(form::Answer::Save) => {
                    self.closing = Closing::Saves(Instant::now());
                    self.go(ui, "save");
                }
                Some(form::Answer::DontSave) => self.closing = Closing::Yes,
                Some(form::Answer::Cancel) => self.closing = Closing::No,
                None => {}
            },
            Closing::Saves(_) if !self.now.changed() => self.closing = Closing::Yes,
            // it could not be saved: the window stays, and says why
            Closing::Saves(since) if self.desk.notice().is_some_and(|n| n.bad && n.at > since) => {
                self.closing = Closing::No;
            }
            _ => {}
        }
        if self.closing == Closing::Yes {
            ui.again(0.0);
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
