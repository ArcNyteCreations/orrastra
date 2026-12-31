// SPDX-License-Identifier: GPL-3.0-or-later
//! The inside of the window: takes what the person does, gives what to draw. It opens no window itself, so a test uses it
//! just as the program does.

mod bars;
mod form;
mod list;
mod memory;
mod messages;
mod navigate;
mod nodes;
mod overlays;
mod pen;
mod preferences;
mod recover;
mod rules;
mod same;
mod script;
mod search;
mod side;
mod thumbnail;
mod time;
mod view;
mod view_pen;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_core::{
    Args, Command, Desk, Drag, Job, Look, Panel, Preferences, Reading, Run, Speeds, State, Tool, Urgency, Ways, Where,
    command, commands, plain_name,
};
use orrastra_nodes::{Data, Engine, Facts, Time, Want, Wrong};
use orrastra_scene::{Name, Scene, Value};
use orrastra_ui::accesskit::TreeUpdate;
use orrastra_ui::{Button, Frame, Id, Input, Rect, Ui, rect, theme as t};
use orrastra_view::{HOLD, Parts, Shown};

use crate::side::{is_id, title};

use form::Form;
use list::List;
use memory::Memory;
pub use messages::Cards;
use messages::{Help, Said};
use nodes::Nodes;
pub use pen::Pen;
use preferences::{Page, blender_key, stays};
use same::{Named, Same};
use side::Dropper;

/// All of Orrastra's window but the window.
pub struct Window {
    pub ui: Ui,
    inside: Inside,
}

/// One picture of the window, for [`Pen`].
#[derive(Clone)]
pub struct Picture {
    frame: Arc<Frame>,
    views: Vec<(Shown, [u32; 2])>,
    /// What the frame shows at the places after the view's.
    thumbnails: Vec<Arc<thumbnail::Thumbnail>>,
    wanted: Option<Arc<thumbnail::Wanted>>,
}

impl Picture {
    /// What the 3D view shows, for tests.
    pub fn shown(&self) -> Option<&Shown> {
        self.views.first().map(|(shown, _)| shown)
    }
}

/// What a file is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Open,
    Save,
    /// Preferences from a file, and into one.
    Import,
    Export,
}

struct Inside {
    desk: Desk,
    /// What the person chose, as it was when this picture began.
    chosen: Arc<Preferences>,
    page: Page,
    said: Said,
    help: Option<Help>,
    /// The command under the mouse.
    over: Option<&'static Command>,
    /// The one its own menu is open for.
    menu_about: Option<&'static Command>,
    cards: Cards,
    /// How Orrastra broke last time, and whether that is still to be told.
    broke: Option<String>,
    broke_new: bool,
    /// Whether Windows is to open scenes with this Orrastra. The window around it does that and clears it.
    opens_files: Option<bool>,
    /// The objects that search found, for a version and a query.
    objects_found: Worked<Named>,
    objects_for: (u64, (u64, String)),
    side_area: Rect,
    look: Look,
    now: Arc<State>,
    reading: Arc<Reading>,
    parts: Worked<Parts>,
    /// The version that was asked for last, its moment, and the node.
    wanted: (u64, Time, Option<Name>),
    clock: time::Clock,
    told: Worked<Told>,
    nodes: Nodes,
    hand: navigate::Hand,
    /// What the tool that was asked for last works on, when that is not all that is picked.
    on: Option<Value>,
    /// What is dragged in the view, and whether the mouse was in the view yet.
    drag: Option<(Drag, bool)>,
    /// Ctrl and Shift, as the drag last saw them.
    held: (bool, bool),
    view_area: Rect,
    /// The 3D views of the picture that is being made.
    drawn: Vec<(Shown, [u32; 2])>,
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
    settings_filter: String,
    changed_only: bool,
    /// What lengths and angles are shown in.
    units: orrastra_scene::Units,
    /// Which settings differ among what is picked. The number counts what it was worked out for.
    same: Worked<Same>,
    same_for: (u64, Option<same::Asked>),
    /// The objects a field that takes one offers, for a version and a query.
    named: Worked<Named>,
    named_for: (u64, (u64, String)),
    /// What the numbers on screen are called in scripts, and whose they are.
    fields: std::collections::HashMap<Id, orrastra_scene::Name>,
    fields_of: orrastra_scene::Name,
    /// Whose setting is being typed: its id and its name.
    typed_for: Option<(orrastra_scene::Name, orrastra_scene::Name)>,
    /// The switches the mouse was swept over, in which drag and of whom.
    swept: ((u64, orrastra_scene::Name), Vec<orrastra_scene::Name>),
    dropper: Option<Dropper>,
    /// Which of several numbers the open menu is about.
    menu_part: Option<usize>,
    /// What is being pasted goes to the other side.
    mirrors: bool,
    list: List,
    /// Parts of the settings that were folded or unfolded by hand.
    folded: std::collections::HashMap<Id, bool>,
    /// A constraint is on its way to this object, which had so many: the settings go to it once it is there.
    adding: Option<(Name, usize)>,
    picked: Arc<[orrastra_scene::Name]>,
    is_picked: std::collections::HashSet<orrastra_scene::Name>,
    nodes_picked: std::collections::HashSet<orrastra_scene::Name>,
    /// A tool that begins once the copies are there. What was picked before says when.
    next: Option<(Tool, Arc<[orrastra_scene::Name]>)>,
    /// The list of undo steps is on screen.
    listing: bool,
    memory: Memory,
    script: String,
    side: f32,
    /// How much of the side the scene list has.
    list_part: f32,
    panel: f32,
    /// What waits because it would take away a scene that may not be saved.
    leaving: Option<Leaving>,
    recover: recover::Recover,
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
    /// A session, by its folder.
    Recover(std::path::PathBuf),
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
    /// Of the scene, what else it is made from, and the frame.
    version: (u64, u64, u64),
    done: Arc<Mutex<Arc<T>>>,
    /// A job holds this too until it is over.
    works: Arc<()>,
}

/// What came of nodes, for the panels.
#[derive(Default)]
struct Told {
    /// Those without a result, and why, in words.
    wrong: HashMap<Name, (Wrong, String)>,
    /// What the last picked node made.
    facts: Option<(Name, Facts)>,
    /// How many objects show how they were before a node failed, and how many don't show for want of a result.
    objects: [usize; 2],
}

impl Told {
    fn of(scene: &Scene, engine: &Engine) -> Told {
        let (view, picked) = (engine.results("view"), engine.results("picked"));
        let facts = picked.all.iter().find_map(|(want, outcome)| {
            let facts = outcome
                .data
                .iter()
                .flat_map(|all| all.iter())
                .find_map(|data| match data {
                    Data::Facts(facts) => Some(*facts),
                    _ => None,
                });
            Some((want.node.clone(), facts?))
        });
        let words = |wrong: &Wrong| match wrong {
            Wrong::Waits(id) => match scene.nodes().get(id) {
                Some(node) if is_id(id) => format!("Waits for {}", title(node)),
                Some(node) => format!("Waits for {} {id}", title(node)),
                None => wrong.to_string(),
            },
            _ => wrong.to_string(),
        };
        let wrong = view.wrong.iter().chain(&picked.wrong);
        let wrong = wrong
            .map(|(node, wrong)| (node.clone(), (wrong.clone(), words(wrong))))
            .collect();
        let short = view.all.iter().filter(|(_, outcome)| outcome.wrong.is_some());
        let short: HashMap<&Name, bool> = short.map(|(want, o)| (&want.node, o.data.is_some())).collect();
        let mut objects = [0; 2];
        if !short.is_empty() {
            let nodes = scene.objects().iter().filter_map(|(_, object)| object.node());
            nodes
                .filter_map(|node| short.get(node))
                .for_each(|old| objects[usize::from(!old)] += 1);
        }
        Told { wrong, facts, objects }
    }
}

impl<T: Default + Send + Sync + 'static> Default for Worked<T> {
    fn default() -> Self {
        Worked {
            version: (0, 0, 0),
            done: Arc::default(),
            works: Arc::default(),
        }
    }
}

impl<T: Send + Sync + 'static> Worked<T> {
    fn get(&self) -> Arc<T> {
        self.done.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Whether what is there is of this version.
    fn is_done(&self, version: (u64, u64, u64)) -> bool {
        self.version == version && Arc::strong_count(&self.works) == 1
    }

    /// Has it worked out anew when `version` is new. What is being worked out gets done first: in a drag there is always a
    /// newer version, and stopping for each would show none of them.
    fn keep_up(
        &mut self,
        desk: &Desk,
        name: &str,
        version: (u64, u64, u64),
        work: impl FnOnce(&T, &Job) -> Result<T> + Send + 'static,
    ) {
        if self.version == version || Arc::strong_count(&self.works) > 1 {
            return;
        }
        self.version = version;
        let (old, done, works, waker) = (self.get(), self.done.clone(), self.works.clone(), desk.clone());
        desk.jobs().start(
            name,
            name,
            Urgency::Window,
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
                    // what was lost on the disk is made again, and then this is done anew
                    Err(e) if waker.engine().mend(&e) => {}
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
                chosen: desk.preferences(),
                page: Page::default(),
                said: Said::default(),
                help: None,
                over: None,
                menu_about: None,
                cards: Cards::default(),
                broke: None,
                broke_new: false,
                opens_files: None,
                objects_found: Worked::default(),
                objects_for: (0, (0, String::new())),
                side_area: Rect::default(),
                look: Look::default(),
                reading: desk.reading(),
                parts: Worked::default(),
                wanted: (0, Time::default(), None),
                clock: time::Clock::default(),
                told: Worked::default(),
                nodes: Nodes::default(),
                hand: navigate::Hand::default(),
                on: None,
                drag: None,
                held: (false, false),
                view_area: Rect::default(),
                drawn: vec![],
                number_area: Rect::default(),
                report: None,
                printed: 0,
                start: None,
                form: None,
                file: None,
                searching: false,
                search: String::new(),
                found: 0,
                settings_filter: String::new(),
                changed_only: false,
                units: now.scene.units(),
                same: Worked::default(),
                same_for: (0, None),
                named: Worked::default(),
                named_for: (0, (0, String::new())),
                fields: Default::default(),
                fields_of: "".into(),
                typed_for: None,
                swept: ((0, "".into()), vec![]),
                dropper: None,
                menu_part: None,
                mirrors: false,
                list: List::default(),
                folded: Default::default(),
                adding: None,
                picked: now.picked.clone(),
                is_picked: now.picked.iter().cloned().collect(),
                nodes_picked: now.nodes.iter().cloned().collect(),
                next: None,
                listing: false,
                memory: Memory::default(),
                script: script::FIRST.into(),
                side: 320.0,
                list_part: 0.42,
                panel: 0.5,
                leaving: None,
                recover: Default::default(),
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

    /// Offers the work that a crash left behind, if there is some.
    pub fn offer(&mut self) {
        self.inside.offer();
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
            (File::Import | File::Export, Some(path)) => self.inside.preferences_file(file, path),
            (File::Open | File::Import | File::Export, None) => {}
        }
    }

    /// Something was dropped on the window.
    pub fn dropped(&mut self, path: &std::path::Path) {
        let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if ["orrastra", "orrun"].contains(&&*ending) {
            return self.chosen(File::Open, Some(path));
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let text = format!("{name} is no scene, and only scenes can be dropped here yet");
        self.inside.desk.tell(&text, true);
    }

    /// Which cards there are, and which one draws.
    pub fn draws_on(&mut self, cards: Cards) {
        self.inside.cards = cards;
    }

    /// How Orrastra broke when it ran last: it offers a report.
    pub fn broke(&mut self, how: String) {
        (self.inside.broke, self.inside.broke_new) = (Some(how), true);
    }

    /// Whether scenes are to be opened with this Orrastra from now on, when the person asked for one of both.
    pub fn wants_opening(&mut self) -> Option<bool> {
        self.inside.opens_files.take()
    }

    /// How fast the window was of late.
    pub fn measured(&mut self, speeds: Speeds) {
        self.inside.speeds = speeds;
    }

    /// The view, the node editor and a number of the picked node, for the hand of the speed trial. Empty when not shown.
    pub fn places(&self) -> [Rect; 3] {
        // with nothing picked the numbers are the scene's, and gone as soon as something is
        let number = match self.inside.now.nodes.is_empty() {
            true => Rect::default(),
            false => self.inside.number_area,
        };
        [self.inside.view_area, self.inside.nodes.area, number]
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
        let views = self.inside.show(&mut self.ui);
        let (thumbnails, wanted) = self.inside.recover.thumbnails();
        let title = self.title();
        let (frame, access) = self.ui.end(&title);
        let frame = Arc::new(frame);
        let picture = Picture {
            frame,
            views,
            thumbnails,
            wanted,
        };
        (picture, access)
    }
}

impl Inside {
    fn show(&mut self, ui: &mut Ui) -> Vec<(Shown, [u32; 2])> {
        self.chosen = self.desk.preferences();
        ui.tips = self.chosen.is("tooltips");
        self.over = None;
        let now = self.desk.now();
        if !Arc::ptr_eq(&now, &self.now) {
            if !Arc::ptr_eq(&now.nodes, &self.now.nodes) {
                self.nodes_picked = now.nodes.iter().cloned().collect();
            }
            self.units = now.scene.units();
            self.desk.used(std::mem::replace(&mut self.now, now));
        }
        let reading = self.desk.reading();
        if !Arc::ptr_eq(&reading, &self.reading) {
            self.desk.used(std::mem::replace(&mut self.reading, reading));
        }
        self.keep_time(ui);
        let (scene, engine) = (self.now.scene.clone(), self.desk.engine().clone());
        let (number, time) = (self.now.version, self.time());
        let new = (self.wanted.0, self.wanted.1) != (number, time);
        if new {
            let held = ui.held(Button::Left);
            let urgency = if held { Urgency::Hand } else { Urgency::View };
            engine.want("view", number, &scene, time, urgency, move |scene| {
                Parts::wants(scene, time)
            });
        }
        let last = self.now.nodes.last();
        if new || self.wanted.2.as_ref() != last {
            let node = last.cloned();
            engine.want("picked", number, &scene, time, Urgency::Panel, |_| {
                node.map(|node| Want { node, facts: true }).into_iter().collect()
            });
        }
        self.wanted = (number, time, last.cloned());
        let version = (number, engine.number(), time.frame.to_bits());
        let of = (scene.clone(), engine.clone());
        let held = self.parts.get().waits.map(|since| HOLD.saturating_sub(since.elapsed()));
        if let Some(left) = held.filter(|left| !left.is_zero()) {
            ui.again(left.as_secs_f64());
        }
        self.told
            .keep_up(&self.desk, "Told", version, move |_, _| Ok(Told::of(&of.0, &of.1)));
        let version = (
            number,
            version.1 * 2 + u64::from(held == Some(Duration::ZERO)),
            version.2,
        );
        self.parts.keep_up(&self.desk, "View", version, move |old, job| {
            Parts::of(&scene, time, &engine.results("view"), old, || job.check())
        });
        if !Arc::ptr_eq(&self.picked, &self.now.picked) {
            self.picked = self.now.picked.clone();
            self.is_picked = self.picked.iter().cloned().collect();
            self.show_picked(ui);
        }
        if let Some((tool, before)) = self.next.take_if(|_| !self.desk.behind())
            && !Arc::ptr_eq(&before, &self.now.picked)
        {
            self.on = None; // the copies, all of them
            self.begin_drag(ui, tool);
        }

        self.keep_picture(ui);
        self.views_go();

        let [w, h] = ui.input.size;
        let whole = rect(0.0, 0.0, w, h);
        ui.fill(whole, t::APP, 0.0);
        let mut rest = whole.inside(5.0);
        self.top_bar(ui, rest.top(44.0));
        self.bottom_bar(ui, rest.cut_bottom(42.0));
        rest.top(3.0);
        rest.cut_bottom(3.0);
        self.message_clicked(ui);
        if self.look.preferences {
            (self.view_area, self.side_area, self.nodes.area) = Default::default();
            self.preferences_page(ui, rest);
            self.messages(ui, rest);
            self.over_everything(ui, whole);
            self.shortcuts(ui, rest);
            self.leave(ui, whole);
            return vec![]; // no view
        }
        self.time_bar(ui, rest.cut_bottom(40.0));
        rest.cut_bottom(3.0);
        self.side_area = Rect::default();
        if self.look.sidebar {
            self.side = self.side.clamp(220.0, (w - 400.0).max(220.0));
            let side = rest.cut_right(self.side);
            self.side_area = side;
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
        self.view(ui, 0, rest);
        self.messages(ui, rest);
        self.say_trouble(ui, rest);
        self.over_everything(ui, whole);
        self.recover_box(ui, whole);
        self.shortcuts(ui, rest);
        self.leave(ui, whole);
        self.desk.keep(self.now.opened, "look", self.look.write());
        std::mem::take(&mut self.drawn)
    }

    /// Does a command as a button, a menu or a key asks for it.
    fn go(&mut self, ui: &mut Ui, id: &str) {
        let Some(command) = command(id) else { return };
        let Ok(objects) = self.not_hidden(command) else { return };
        self.go_for(ui, command, objects);
    }

    /// What a command works on when it is not asked for in the scene list: hidden things are left alone, and that is said.
    /// None is all that is picked. An error is told already.
    fn not_hidden(&self, command: &Command) -> Result<Option<Value>, ()> {
        let shown = command
            .in_view(&self.now)
            .map_err(|why| self.desk.tell(&why.to_string(), true))?;
        Ok(shown.map(|shown| {
            let what = match self.now.picked.len() - shown.len() {
                1 => "1 hidden object is".to_owned(),
                many => format!("{many} hidden objects are"),
            };
            self.desk
                .tell(&format!("{what} picked too, and left alone here"), false);
            names(&shown)
        }))
    }

    /// The same for these objects, or for all that is picked.
    fn go_for(&mut self, ui: &mut Ui, command: &'static Command, objects: Option<Value>) {
        if !stays(command) {
            self.look.preferences = false;
        }
        // Shift+D does what the person chose for it. In a script each name does one thing.
        let command = match command.id {
            "duplicate" if self.chosen.is("duplicate_shares") => {
                orrastra_core::command("duplicate_linked").unwrap_or(command)
            }
            _ => command,
        };
        self.on = objects;
        match (command.id, command.run) {
            ("move", _) => self.begin_drag(ui, Tool::Move),
            ("rotate", _) => self.begin_drag(ui, Tool::Rotate),
            ("scale", _) => self.begin_drag(ui, Tool::Scale),
            ("duplicate" | "duplicate_linked", _) => {
                self.next = Some((Tool::Move, self.now.picked.clone()));
                self.run_on(command.id);
            }
            ("save_view", _) => self.save_view(),
            ("align_to_view", _) => self.align_to_view(),
            (id, _) if self.list_does(ui, id) => {}
            ("new_scene" | "open_practice" | "run_trial", _) => self.leave_for(ui, Then::Do(command.id)),
            _ => self.go_now(ui, command),
        }
    }

    /// The same when nothing can be lost any more.
    fn go_now(&mut self, ui: &mut Ui, command: &'static Command) {
        match (command.id, command.run) {
            ("load_scene", _) => self.file = Some(File::Open),
            ("save_scene", _) => self.file = Some(File::Save),
            // a file of the old app is never written over
            ("save", _)
                if self
                    .now
                    .file
                    .as_ref()
                    .is_none_or(|f| f.extension() == Some("orrun".as_ref())) =>
            {
                self.file = Some(File::Save)
            }
            ("run_script", _) => self.desk.run("run_script", [("code", self.script.as_str().into())]),
            (_, Run::Window(run)) => {
                let args = command.fill(&Args::default()).unwrap_or_default();
                run(&mut self.look, &args);
                ui.again(0.0);
            }
            ("adjust_last", _) => {
                self.form = Form::of_last(&self.now);
                ui.again(0.0);
            }
            _ if command.name.ends_with("...") => {
                self.form = Some(Form::new(command, &self.now));
                ui.again(0.0);
            }
            _ => self.run_on(command.id),
        }
    }

    /// Runs a command on what [`Inside::go_for`] was told.
    fn run_on(&self, id: &str) {
        match self.on.clone() {
            Some(objects) => self.desk.run(id, [("objects", objects)]),
            None => self.desk.run(id, []),
        }
    }

    fn shortcuts(&mut self, ui: &mut Ui, view: Rect) {
        // What lies over the window has the keys to itself.
        let walks = self.hand.walk.is_some();
        if walks || self.form.is_some() || self.look.search || ui.something_open() {
            return;
        }
        let drags = self.drag.is_some();
        let at = match () {
            () if self.nodes.area.has(ui.mouse().unwrap_or([-1.0; 2])) && self.look.panel == Some(Panel::Nodes) => {
                Where::Nodes
            }
            () if ui.mouse().is_some_and(|m| view.has(m)) => Where::View,
            () => Where::Anywhere,
        };
        let chosen = self.chosen.clone();
        for command in commands() {
            // The view's keys also work where nothing else wants them.
            let here = command.at == Where::Anywhere || command.at == at || at == Where::Anywhere;
            let here = here && (!self.look.preferences || stays(command));
            // while a tool is dragged only the view goes on
            let moves = matches!(command.menu, Some(("View" | "Navigate", _))) && matches!(command.run, Run::Window(_));
            if drags && !moves {
                continue;
            }
            let digits = self.look.navigation.digits && at == Where::View;
            let numbers = command.keys.len() == 10; // a key for each number
            if numbers && digits {
                continue; // they turn the view
            }
            // in the Houdini way Space and a button turn the view
            let turns = at == Where::View && self.look.navigation.ways == Ways::Houdini;
            let mut pressed = |k: &str| {
                if turns && k == "Space" {
                    return false;
                }
                !k.is_empty() && ui.key(k) || digits && k.contains("Num ") && ui.key(&k.replace("Num ", ""))
            };
            let Some(key) = chosen.keys(command).iter().position(|k| here && pressed(k)) else {
                continue;
            };
            match (command.refuses)(&self.now) {
                Some(why) => self.desk.tell(&format!("{}: {why}", plain_name(command)), true),
                None if numbers => {
                    self.desk.run(command.id, [("number", (key as i64 + 1).into())]);
                }
                None if self.look.sidebar && ui.over(self.list.area) => self.go_for(ui, command, None),
                None => self.go(ui, command.id),
            }
        }
        let missed = ui
            .keys
            .iter()
            .map(|k| k.name())
            .find_map(|k| Some((blender_key(&k)?, k)));
        if let Some((what, key)) = missed.filter(|_| at == Where::View) {
            self.desk.tell(&format!("{key}: {what}"), false);
        }
    }

    fn select(&mut self, objects: &[orrastra_scene::Name], how: &str) {
        if self.drop_on(objects.last()) {
            return;
        }
        self.desk
            .run("select", [("objects", names(objects)), ("how", how.into())]);
    }

    fn select_nodes(&self, nodes: &[orrastra_scene::Name], how: &str) {
        self.desk
            .run("select_nodes", [("nodes", names(nodes)), ("how", how.into())]);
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
        match self.ask_about_conflict(ui, whole) {
            Some(recover::Conflicted::Over) => self.desk.run("save", [("replace", true.into())]),
            Some(recover::Conflicted::Elsewhere) => self.file = Some(File::Save),
            Some(recover::Conflicted::Cancel) => self.leaving = None,
            None => {}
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
            Some(Then::Recover(folder)) => self.desk.recover(&folder, self.desk.now().version),
            None => {}
        }
    }

    /// What a menu shows, in its parts.
    fn menu_of(&self, menu: &str) -> Vec<Vec<&'static Command>> {
        let mut parts: std::collections::BTreeMap<u8, Vec<_>> = Default::default();
        for command in commands() {
            if let Some((_, part)) = command.menu.filter(|m| m.0 == menu) {
                parts.entry(part).or_default().push(command);
            }
        }
        parts.into_values().collect()
    }
}

fn names(all: &[orrastra_scene::Name]) -> Value {
    Value::List(all.iter().map(|n| Value::Text(n.clone())).collect())
}
