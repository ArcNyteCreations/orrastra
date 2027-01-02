// SPDX-License-Identifier: GPL-3.0-or-later
//! The inside of the window: takes what the person does, gives what to draw. It opens no window itself, so a test uses it
//! just as the program does.

mod addons;
mod ai;
mod ai_eyes;
mod bars;
mod bevels;
mod brushing;
mod cameras;
mod compare;
mod cutting;
mod dragging;
mod drawn;
pub mod drops;
mod extruding;
mod faults;
mod files;
mod form;
mod gizmo;
mod grab;
mod kit;
mod layout;
mod left;
mod list;
mod looping;
mod many;
mod many_marks;
mod masking;
mod material;
mod measuring;
mod memory;
mod messages;
mod mirror;
mod navigate;
mod nodes;
mod numbers;
mod overlays;
mod painting;
mod panels;
mod pen;
mod picking;
mod preferences;
mod pulling;
mod recover;
mod rendering;
mod renders;
mod repeating;
mod rules;
mod same;
mod script;
mod sculpting;
mod search;
mod sectioning;
mod sending;
mod side;
mod sight;
mod simulations;
mod slot_pen;
mod slots;
mod snapping;
mod solid;
mod sooner;
mod steps;
mod strip;
mod thumbnail;
mod time;
mod view;
mod view_pen;
mod worked_out;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_core::{
    Adding, Answers, Args, Ask, Brushes, Command, Desk, Editor, Job, Kit, Look, Navigation, Preferences, RenderAsk,
    Run, SLOTS, Speeds, State, Urgency, Ways, Where, adding, command, commands, plain_name,
};
use orrastra_nodes::{Data, Facts, Time, Want, Wrong};
use orrastra_scene::{Name, Scene, V3, Value};
use orrastra_ui::accesskit::TreeUpdate;
use orrastra_ui::{Button, Frame, Id, Input, Rect, Theme, Ui, rect, theme as t};
use orrastra_view::{HOLD, Parts, Shown, Surfaces, reach};

use crate::nodes::in_words;
use crate::simulations::Simulation;

use files::Files;
use form::Form;
pub use layout::Spot;
use layout::{Layout, Placed};
use list::{Destination, List};
use memory::Memory;
pub use messages::Cards;
use messages::{Help, Said};
use nodes::{Canvases, Nodes};
pub use panels::Inner;
use panels::{Held, Keeper, Kept, Pin};
pub use pen::Pen;
use preferences::{Page, blender_key, stays};
use same::{Named, Same};
use side::{Dropper, SettingsSheet};
use steps::{Made, StepList};

/// All of Orrastra's windows but the windows. The main one is number 0; a panel can have one of its own.
pub struct Window {
    /// The main window's.
    pub ui: Ui,
    beside: BTreeMap<u32, Ui>,
    inside: Inside,
}

/// How the system is set to look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct System {
    pub theme: Theme,
    /// Nothing is to glide or slide.
    pub still: bool,
}

/// One picture of the window, for [`Pen`].
#[derive(Clone)]
pub struct Picture {
    frame: Arc<Frame>,
    /// The 3D views in it and their sizes, by the number the frame has them under.
    views: Vec<(Shown, [u32; 2])>,
    /// What the frame shows at the places after the view's.
    thumbnails: Vec<Arc<thumbnail::Thumbnail>>,
    /// The pictures of render windows, after those.
    slots: Vec<slot_pen::ShownSlots>,
    wanted: Option<Arc<thumbnail::Wanted>>,
    /// A hand did something for it. Without, it is drawn because work came in or a clock went on.
    hand: bool,
}

impl Picture {
    /// What the first 3D view shows, for tests.
    pub fn shown(&self) -> Option<&Shown> {
        self.all_shown().next()
    }

    /// What each 3D view shows, for tests.
    pub fn all_shown(&self) -> impl Iterator<Item = &Shown> {
        self.views.iter().map(|(shown, _)| shown)
    }

    /// What is drawn around the 3D views, for tests.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }
}

/// What a file is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Open,
    Save,
    /// Where a copy goes.
    Copy,
    /// Where the scene goes with all it uses.
    Pack,
    /// A scene to take something from.
    Bring,
    /// A scene to show in this one.
    Link,
    /// A model file of another program.
    Model,
    /// The same, for its materials alone.
    Material,
    /// Where a material goes.
    SendMaterial,
    /// A picture of a sky.
    Sky,
    /// Where a made-up town goes.
    Town,
    /// A version from before.
    Older,
    /// The folder to look for missing files in.
    Folder,
    /// Any file, in place of a missing one.
    Other,
    /// Any file, for a setting that names one.
    Setting,
    OpenScript,
    SaveScript,
    SaveOutput,
    /// The picture of a render.
    SaveRender,
    Addon,
    /// A drawing to cut with.
    Drawing,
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
    /// The window that shows the preferences in place of its panels.
    page_in: Option<u32>,
    /// How large everything is drawn.
    size: f32,
    look: Look,
    now: Arc<State>,
    parts: Worked<Parts>,
    surfaces: Worked<Surfaces>,
    /// For the views that are rendered.
    rendering: rendering::Prepared,
    slots: slots::SlotPictures,
    /// The window that is being described, and the one that shows what lies over a window: search, forms, questions.
    window: u32,
    front: u32,
    /// The numbers of the windows, the one that was used last at the end.
    order: Vec<u32>,
    inners: HashMap<u32, Inner>,
    layout: Layout,
    keeper: Keeper,
    /// Where the panels and borders of each window were in its last picture.
    placed: HashMap<u32, Placed>,
    /// What each panel remembers. The fields after it are that of the panel being drawn.
    kept: HashMap<u64, Kept>,
    /// What was asked for last.
    wanted: Wanted,
    /// The cameras that views look through, as they were asked for: the version of the scene, when, and which.
    cameras_wanted: Option<(u64, Time, Vec<Name>)>,
    clock: time::Clock,
    told: Worked<Told>,
    /// How many objects the pattern that is being typed finds.
    counted: Worked<usize>,
    nodes: Nodes,
    looked: slots::Looked,
    sheet: SettingsSheet,
    steps: StepList,
    made: Made,
    pin: Option<Pin>,
    canvases: Canvases,
    holds: Option<Held>,
    /// The panel the mouse was in last, and the one the keyboard went to.
    last: u64,
    keyed: Option<u64>,
    menu_at: [f32; 2],
    /// Every window is to come to the screen of the front one.
    gather: bool,
    system: System,
    hand: navigate::Hand,
    /// What the tool that was asked for last works on, when that is not all that is picked.
    on: Option<Value>,
    /// Where what is picked is to be moved or linked to.
    to: Destination,
    /// The tool that runs in the view.
    drag: Option<dragging::Running>,
    left: left::Left,
    shorts: bevels::Shorts,
    picking: picking::Picking,
    grab: grab::Grab,
    strips: strip::Strips,
    sooner: sooner::Sooner,
    face_room: extruding::FaceRoom,
    bridging: Option<extruding::Bridging>,
    brushing: brushing::Brushing,
    /// Looks for the edge that loops are cut across.
    loops: Option<looping::Looping>,
    sections: Option<sectioning::Sectioning>,
    masking: masking::Masking,
    snaps: snapping::Snaps,
    measuring: measuring::Measuring,
    faults: faults::Faults,
    cutter: cutting::Cutter,
    gizmo: gizmo::Gizmo,
    /// What can be added, round the mouse.
    ring: orrastra_tools::Ring,
    /// The keys and buttons that were down last, and when.
    pressed: (String, f64),
    view_area: Rect,
    /// What each part of the last picture took to make, for the performance log.
    took: Vec<(&'static str, std::time::Duration)>,
    /// Where the mouse was at each window's last picture.
    mouse: std::collections::HashMap<u32, Option<[f32; 2]>>,
    /// The 3D views of the picture that is being made.
    drawn: Vec<(Shown, [u32; 2])>,
    /// The last number that shows among the settings.
    number_area: Rect,
    report: Option<String>,
    form: Option<Form>,
    /// What was asked for with the last form, until it is done.
    sent: Option<Form>,
    file: Option<File>,
    /// The node and the setting that [`File::Setting`] is for.
    file_for: Option<(Name, Name)>,
    files: Files,
    sending: sending::Sending,
    pastes: bool,
    /// It is asked for as a place.
    pastes_place: bool,
    /// How things were added last: where the origin was, by command, and under no name along which axes.
    added: BTreeMap<&'static str, Value>,
    mirror: mirror::Mirror,
    plane: mirror::Plane,
    /// The search is on screen, not only asked for.
    searching: bool,
    /// It was opened over the node editor.
    search_in_nodes: bool,
    search: String,
    found: usize,
    /// The panel that is being drawn.
    panel: Option<u64>,
    /// What lengths and angles are shown in.
    units: orrastra_scene::Units,
    /// Which settings differ among what is picked. The number counts what it was worked out for.
    same: Worked<Same>,
    /// Which numbers of an object's place a constraint puts others in the stead of, at a moment of a scene.
    overruled: RefCell<side::Overruled>,
    same_for: (u64, Option<same::Asked>),
    /// What the picked objects weigh.
    weighed: Worked<material::Weighed>,
    /// Which material of a model file is open in the settings: the node that reads it, and its name there.
    slot: Option<(Name, Name)>,
    /// Those of what is picked, for Statistics.
    numbers: Worked<numbers::Numbers>,
    /// The objects a field that takes one offers, for a version and a query.
    named: Worked<Named>,
    named_for: (u64, (u64, String)),
    /// The switches the mouse was swept over, in which drag and of whom.
    swept: ((u64, orrastra_scene::Name), Vec<orrastra_scene::Name>),
    dropper: Option<Dropper>,
    carrying: Option<list::Carrying>,
    /// Which of several numbers the open menu is about.
    menu_part: Option<usize>,
    /// What is being pasted goes to the other side.
    mirrors: bool,
    list: List,
    /// Parts of the settings that were folded or unfolded by hand.
    folded: std::collections::HashMap<Id, bool>,
    picked: Arc<[orrastra_scene::Name]>,
    /// The windows whose lists have not yet gone to what was picked last.
    to_show: Vec<u32>,
    is_picked: std::collections::HashSet<orrastra_scene::Name>,
    nodes_picked: std::collections::HashSet<orrastra_scene::Name>,
    /// A tool that begins once the one before it is taken back.
    next: Option<repeating::Next>,
    /// A step that the hand gets to repeat.
    repeating: Option<repeating::Begins>,
    /// The list of undo steps is on screen.
    listing: bool,
    /// That list is there to do one of its steps again.
    repeats: bool,
    memory: Memory,
    scripting: script::Scripting,
    ai: ai::Page,
    /// The add-on that is shown.
    addon: Option<Name>,
    /// The ramp in the settings, as it looks.
    shown_ramp: drawn::ShownRamp,
    /// What waits because it would take away a scene that may not be saved.
    leaving: Option<Leaving>,
    recover: recover::Recover,
    kit: kit::Kit,
    sight: sight::Sight,
    /// The 3D views this window has drawn in this picture: from where, and in which part of it.
    seen: Vec<(orrastra_core::Camera, Rect)>,
    /// This version of the scene may go: the person said so before choosing what to open instead.
    given_up: Option<u64>,
    closed: bool,
    speeds: Speeds, // measured by whoever opened the window
}

/// What the engine works out for the view and the panels: this version at this moment, with this node in the view for now, and
/// with what is told about those.
#[derive(Default, PartialEq)]
struct Wanted {
    version: Option<u64>,
    time: Time,
    preview: Option<Name>,
    nodes: Vec<Name>,
}

struct Leaving {
    then: Then,
    at: At,
}

/// What comes once nothing can be lost.
enum Then {
    /// These scripts and add-ons stop.
    Close(Vec<String>),
    Do(&'static str),
    Open(std::path::PathBuf),
    /// A session, by its folder.
    Recover(std::path::PathBuf),
    Older(std::path::PathBuf),
}

enum At {
    /// Waits until the scene has all the person did, then sees whether it is saved.
    Looks,
    Asks,
    /// Since when, and the version that was saved before.
    Saves(Instant, u64),
}

/// One number for all of this. An [`Id`] won't do: the same things give another one in each panel.
fn version_of(what: impl Hash) -> u64 {
    let mut all = std::hash::DefaultHasher::new();
    what.hash(&mut all);
    all.finish()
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
    /// The version of the scene whose simulations these are, or an older one than that.
    version: u64,
    /// Those without a result, and why, in words.
    wrong: HashMap<Name, (Wrong, String)>,
    /// What the nodes made whose settings are shown.
    facts: HashMap<Name, Arc<Facts>>,
    /// How big they came out, where the scene alone doesn't say it.
    sizes: HashMap<Name, [V3; 2]>,
    /// How many objects show how they were before a node failed, and how many don't show for want of a result.
    objects: [usize; 2],
    lacks: Lacks,
    /// That is only because frames are not simulated yet.
    waits_for_frames: bool,
    simulations: Vec<Simulation>,
}

/// The types of node that Orrastra can't work out yet and that something in the scene is made with.
#[derive(Default)]
struct Lacks {
    /// By name, the one that most objects need first.
    types: Vec<Name>,
    /// How many objects are made with any of them.
    objects: usize,
    /// Those nodes, and all that come after them.
    nodes: HashSet<Name>,
}

impl Lacks {
    fn of(scene: &Scene) -> Lacks {
        let ready: HashSet<&str> = orrastra_nodes::codes().map(|code| code.of).collect();
        let mut from: HashMap<&Name, Vec<&Name>> = HashMap::new();
        for (id, node) in scene.nodes().iter() {
            if !ready.contains(&*node.kind) && !node.muted() && scene.asset(node).is_none() {
                from.entry(&node.kind).or_default().push(id);
            }
        }
        let (mut types, mut objects, mut nodes) = (vec![], HashSet::new(), HashSet::new());
        for (kind, mut next) in from {
            let (mut seen, mut needs) = (HashSet::new(), 0);
            while let Some(node) = next.pop() {
                if seen.insert(node.clone()) {
                    let shows = scene.objects_of(node);
                    shows.for_each(|object| {
                        needs += 1;
                        objects.insert(object);
                    });
                    next.extend(scene.wires_out(node).filter(|w| !w.muted()).map(|w| &w.to));
                }
            }
            if needs > 0 {
                let name = scene.kind_of(kind).map_or(kind, |kind| &kind.name);
                types.push((std::cmp::Reverse(needs), name.clone()));
                nodes.extend(seen);
            }
        }
        types.sort();
        Lacks {
            types: types.into_iter().map(|(_, name)| name).collect(),
            objects: objects.len(),
            nodes,
        }
    }

    fn said(&self) -> Option<String> {
        const MOST: usize = 4;
        let some = self.types.iter().take(MOST).map(|name| &**name).collect::<Vec<_>>();
        let more = match self.types.len().saturating_sub(MOST) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let some = some.join(", ");
        (self.objects > 0).then(|| {
            format!(
                "{} not shown or only in part, for want of nodes that are not here yet: {some}{more}",
                self.objects
            )
        })
    }
}

impl Told {
    fn of(scene: &Scene, desk: &Desk) -> Told {
        let engine = desk.engine();
        let (view, picked) = (engine.results("view"), engine.results("picked"));
        let facts = picked.all.iter().filter_map(|(want, outcome)| {
            let facts = outcome
                .data
                .iter()
                .flat_map(|all| all.iter())
                .find_map(|data| match data {
                    Data::Facts(facts) => Some(facts.clone()),
                    _ => None,
                });
            Some((want.node.clone(), facts?))
        });
        let facts: HashMap<Name, Arc<Facts>> = facts.collect();
        let sizes = picked.all.iter().filter_map(|(want, outcome)| {
            let known = facts.get(&want.node).and_then(|f| f.bounds);
            let known = known.map(|b| b.map(|p| p.map(f64::from)));
            let shape = || {
                let asked = scene.bounds_here(&want.node).is_none();
                outcome.data.as_ref().filter(|_| asked)?.iter().find_map(reach)
            };
            Some((want.node.clone(), known.or_else(shape)?))
        });
        let sizes = sizes.collect();
        let wrong = view.wrong.iter().chain(picked.wrong.iter());
        let wrong = wrong
            .map(|(node, wrong)| (node.clone(), (wrong.clone(), in_words(scene, wrong))))
            .collect();
        let short = view.all.iter().filter(|(_, outcome)| outcome.wrong.is_some());
        let short: HashMap<&Name, bool> = short.map(|(want, o)| (&want.node, o.data.is_some())).collect();
        let lacks = Lacks::of(scene);
        let mut objects = [0; 2];
        if !short.is_empty() {
            let nodes = scene.objects().iter().filter_map(|(_, object)| object.node());
            nodes
                .filter(|node| !lacks.nodes.contains(*node))
                .filter_map(|node| short.get(node))
                .for_each(|old| objects[usize::from(!old)] += 1);
        }
        let waits = |wrong: &Wrong| matches!(wrong, Wrong::NotMade(_) | Wrong::Waits(_));
        Told {
            version: view.version,
            wrong,
            facts,
            sizes,
            objects,
            lacks,
            waits_for_frames: !view.wrong.is_empty() && view.wrong.iter().all(|(_, wrong)| waits(wrong)),
            simulations: simulations::simulations(scene, desk),
        }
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
        name: &'static str,
        version: (u64, u64, u64),
        work: impl FnOnce(&T, &Arc<Job>) -> Result<T> + Send + 'static,
    ) {
        self.keep_up_at(Urgency::Window, desk, name, version, work);
    }

    fn keep_up_at(
        &mut self,
        urgency: Urgency,
        desk: &Desk,
        name: &'static str,
        version: (u64, u64, u64),
        work: impl FnOnce(&T, &Arc<Job>) -> Result<T> + Send + 'static,
    ) {
        if self.version == version || Arc::strong_count(&self.works) > 1 {
            return;
        }
        self.version = version;
        let (old, done, works, waker) = (self.get(), self.done.clone(), self.works.clone(), desk.clone());
        let window = std::thread::current();
        desk.jobs().start(
            name,
            name,
            urgency,
            move |job| work(&old, job),
            move |new| {
                let new = new.map(|new| {
                    std::mem::replace(&mut *done.lock().unwrap_or_else(PoisonError::into_inner), Arc::new(new))
                });
                drop(works); // before the window looks again
                window.unpark();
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

    /// Whether what the short way makes of this command was begun.
    fn is_asked(&self, command: u64) -> bool {
        (self.version.0, self.version.1) == (command, u64::MAX)
    }

    /// Waits until the job is over, if one runs, but no longer than `most`.
    fn wait(&self, most: Duration) {
        let end = Instant::now() + most;
        while Arc::strong_count(&self.works) > 1 {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            std::thread::park_timeout(left);
        }
    }
}

impl Window {
    pub fn new(desk: Desk) -> Window {
        Window::open(desk, None)
    }

    /// `layout` is the file that keeps the panels and windows from one sitting to the next.
    pub fn open(desk: Desk, layout: Option<std::path::PathBuf>) -> Window {
        let now = desk.now();
        let (keeper, layout, trouble) = Keeper::open(layout);
        if let Some(trouble) = trouble {
            desk.tell(&trouble, true);
        }
        let (surfaces, parts) = (Worked::<Surfaces>::default(), Worked::<Parts>::default());
        let known = drops::Known {
            surfaces: surfaces.done.clone(),
            parts: parts.done.clone(),
        };
        drops::open(&desk, known);
        Window {
            ui: Ui::new(),
            beside: BTreeMap::new(),
            inside: Inside {
                look: Look {
                    tools: layout.tools,
                    navigation: Navigation::of(&desk.preferences()),
                    sculpts: Brushes::read(Kit::Sculpt, &desk.preferences()),
                    paints: Brushes::read(Kit::Paint, &desk.preferences()),
                    ..Look::default()
                },
                window: 0,
                front: 0,
                order: vec![0],
                inners: HashMap::new(),
                layout,
                keeper,
                placed: HashMap::new(),
                kept: HashMap::new(),
                pin: None,
                canvases: Canvases::default(),
                holds: None,
                last: 0,
                keyed: None,
                menu_at: [0.0; 2],
                gather: false,
                system: System::default(),
                chosen: desk.preferences(),
                page: Page::default(),
                page_in: None,
                size: desk.preferences().number("interface_size") as f32,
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
                parts,
                wanted: Wanted::default(),
                cameras_wanted: None,
                surfaces,
                rendering: Default::default(),
                slots: Default::default(),
                clock: time::Clock::default(),
                told: Worked::default(),
                counted: Worked::default(),
                nodes: Nodes::default(),
                looked: Default::default(),
                hand: navigate::Hand::default(),
                on: None,
                drag: None,
                left: left::Left::default(),
                shorts: bevels::Shorts::default(),
                picking: picking::Picking::default(),
                grab: grab::Grab::default(),
                strips: strip::Strips::default(),
                sooner: sooner::Sooner::default(),
                face_room: Default::default(),
                bridging: None,
                brushing: brushing::Brushing::default(),
                loops: None,
                sections: None,
                masking: masking::Masking::default(),
                snaps: snapping::Snaps::default(),
                measuring: measuring::Measuring::default(),
                faults: faults::Faults::default(),
                cutter: Default::default(),
                gizmo: gizmo::Gizmo::default(),
                added: BTreeMap::new(),
                ring: orrastra_tools::Ring {
                    places: [
                        Some("add_cube"),
                        Some("add_cylinder"),
                        Some("add_sphere"),
                        Some("add_cone"),
                        Some("add_torus"),
                        Some("add_capsule"),
                        Some("add_empty"),
                        None,
                    ],
                    last: vec![],
                },
                pressed: (String::new(), 0.0),
                view_area: Rect::default(),
                drawn: vec![],
                number_area: Rect::default(),
                took: vec![],
                mouse: Default::default(),
                report: None,
                form: None,
                sent: None,
                file: None,
                file_for: None,
                files: Files::default(),
                sending: Default::default(),
                pastes: false,
                pastes_place: false,
                mirror: mirror::Mirror::default(),
                plane: mirror::Plane::default(),
                searching: false,
                search_in_nodes: false,
                search: String::new(),
                found: 0,
                sheet: SettingsSheet::default(),
                steps: StepList::default(),
                made: Made::default(),
                units: now.scene.units(),
                same: Worked::default(),
                overruled: RefCell::default(),
                weighed: Worked::default(),
                slot: None,
                numbers: Worked::default(),
                same_for: (0, None),
                named: Worked::default(),
                named_for: (0, (0, String::new())),
                swept: ((0, "".into()), vec![]),
                dropper: None,
                carrying: None,
                menu_part: None,
                mirrors: false,
                list: List::default(),
                to: Destination::default(),
                panel: None,
                folded: Default::default(),
                picked: now.picked.clone(),
                to_show: vec![],
                is_picked: now.picked.iter().cloned().collect(),
                nodes_picked: now.nodes.iter().cloned().collect(),
                next: None,
                repeating: None,
                listing: false,
                repeats: false,
                memory: Memory::default(),
                scripting: Default::default(),
                ai: ai::Page::new(&desk),
                addon: None,
                shown_ramp: drawn::ShownRamp::default(),
                leaving: None,
                sight: sight::Sight::default(),
                seen: vec![],
                given_up: None,
                recover: Default::default(),
                kit: Default::default(),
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
    pub fn offer_sessions(&mut self) {
        self.inside.offer_sessions();
    }

    /// The person wants to close. Goes on in pictures until [`Window::closed`].
    pub fn close(&mut self) {
        self.inside.look.quit = true;
        self.inside.front = 0;
        // what is still being typed goes into the scene first
        self.ui.focus = None;
        self.beside.values_mut().for_each(|ui| ui.focus = None);
    }

    /// The windows there are to be, the main one first.
    pub fn windows(&self) -> Vec<(u32, Spot)> {
        let all = &self.inside.layout;
        let beside = all.beside.iter().map(|b| (b.number, b.spot));
        std::iter::once((0, all.main)).chain(beside).collect()
    }

    /// A window is here now. `inner` is None where the system doesn't say.
    pub fn placed(&mut self, window: u32, spot: Spot, inner: Option<Inner>) {
        let all = &mut self.inside;
        let mine = match window {
            0 => Some(&mut all.layout.main),
            _ => all
                .layout
                .beside
                .iter_mut()
                .find(|b| b.number == window)
                .map(|b| &mut b.spot),
        };
        let Some(mine) = mine else { return };
        if spot.maximized {
            mine.maximized = true; // and where it was before stays, to go back there
        } else {
            *mine = spot;
        }
        match inner {
            Some(inner) => drop(all.inners.insert(window, inner)),
            None => drop(all.inners.remove(&window)),
        }
    }

    /// The person went to this window.
    pub fn used(&mut self, window: u32) {
        self.inside.order.retain(|w| *w != window);
        self.inside.order.push(window);
    }

    /// A window beside the main one was closed. Its panels go back to where they came from.
    pub fn gone(&mut self, window: u32) {
        self.inside.layout.close_window(window);
        self.forget_windows();
    }

    fn forget_windows(&mut self) {
        let there: Vec<u32> = self.inside.layout.windows().collect();
        self.beside.retain(|w, _| there.contains(w));
        let all = &mut self.inside;
        all.order.retain(|w| there.contains(w));
        all.inners.retain(|w, _| there.contains(w));
        all.placed.retain(|w, _| there.contains(w));
        if !there.contains(&all.front) {
            all.front = 0;
        }
        if all.holds.as_ref().is_some_and(|h| !there.contains(&h.window())) {
            all.holds = None;
        }
    }

    /// The window whose screen every other has to come to now.
    pub fn gathers(&mut self) -> Option<u32> {
        std::mem::take(&mut self.inside.gather).then_some(self.inside.front)
    }

    /// The window whose mouse holds a panel: every other shows where it would go.
    pub fn carries(&self) -> Option<u32> {
        self.inside.holds.as_ref().map(Held::window)
    }

    /// Another number each time the panels, windows or colors changed.
    pub fn arranged(&self) -> u64 {
        self.inside.keeper.changes
    }

    /// How the system is set, for who wants the window to look the same.
    pub fn system(&mut self, system: System) {
        self.inside.system = system;
    }

    pub fn theme(&self) -> Theme {
        self.inside.theme()
    }

    /// How large everything is, on top of the screen's own scale.
    pub fn size(&self) -> f32 {
        self.inside.size
    }

    /// Writes down where everything is, when the windows are gone.
    pub fn keep(&mut self) {
        self.inside.keep_now();
    }

    /// Shows an editor in the main window or hides it, for the hand of the speed trial and for tests.
    pub fn show(&mut self, editor: Editor, on: bool) {
        self.inside.layout.show(&[editor], on);
    }

    pub fn ui_of(&mut self, window: u32) -> &mut Ui {
        self.parts(window).0
    }

    /// What a window describes itself with, and what is in all of them.
    fn parts(&mut self, window: u32) -> (&mut Ui, &mut Inside) {
        let ui = match window {
            0 => &mut self.ui,
            _ => self.beside.entry(window).or_insert_with(|| {
                let mut ui = Ui::new();
                ui.drag = u64::from(window) << 40; // no two windows give a drag the same number
                ui
            }),
        };
        (ui, &mut self.inside)
    }

    /// Nothing is left to ask: the window can go.
    pub fn closed(&self) -> bool {
        self.inside.closed
    }

    /// A file has to be chosen. Answer with [`Window::chosen`].
    pub fn wants_file(&mut self) -> Option<File> {
        self.inside.file.take()
    }

    /// What a file for a material is called when nobody says so.
    pub fn material_file_name(&self) -> String {
        self.inside.sent_name()
    }

    /// Objects are to be pasted. Answer with [`Window::paste`].
    pub fn wants_objects(&mut self) -> bool {
        std::mem::take(&mut self.inside.pastes)
    }

    /// What is on the clipboard: a piece of a scene, or anything else.
    pub fn paste(&mut self, piece: &str) {
        if std::mem::take(&mut self.inside.pastes_place) {
            return self.inside.does("paste_place", [("piece", piece.into())]);
        }
        let at = self.inside.pasted_where();
        let args = std::iter::once(("piece", piece.into())).chain(at);
        self.inside.does("paste", args);
    }

    /// The person chose a file, or none.
    pub fn chosen(&mut self, file: File, path: Option<&std::path::Path>) {
        let (ui, inside) = self.parts(self.inside.front);
        match (file, path) {
            (File::Open, Some(path)) if inside.given_up == Some(inside.desk.now().version) => {
                inside.with_file("load_scene", path);
            }
            (File::Open, Some(path)) => inside.leave_for(ui, Then::Open(path.into())),
            (File::Older, Some(path)) => inside.leave_for(ui, Then::Older(path.into())),
            (File::Save, Some(path)) => inside.with_file("save_scene", path),
            (File::Save, None) => inside.leaving = None,
            (File::Copy, Some(path)) => inside.with_file("save_copy", path),
            (File::Pack, Some(path)) => inside.pack_into(path),
            (File::Bring, Some(path)) => inside.bring_from(ui, path),
            (File::Drawing, Some(path)) => inside.with_file("cut_like_file", path),
            (File::Link, Some(path)) => inside.with_file("link_scene", path),
            (File::Model, Some(path)) => inside.import_model(path),
            (File::Material, Some(path)) => inside.import_material(path),
            (File::SendMaterial, Some(path)) => inside.send_material(path),
            (File::Sky, Some(path)) => inside.sky_picture(path),
            (File::Town, Some(path)) => {
                let command = orrastra_core::command("make_town").expect("one of ours");
                let path = Value::from(path.to_string_lossy().as_ref());
                inside.form = Some(Form::with(command, &inside.now, [("path", path)]));
                ui.again(0.0);
            }
            (File::Folder, Some(path)) => {
                let folder = path.to_string_lossy();
                inside.desk.run("find_files", [("folder", folder.as_ref().into())]);
            }
            (File::Other, Some(path)) => inside.relinked(path),
            (File::Setting, Some(path)) => inside.file_chosen(path),
            (File::Import | File::Export, Some(path)) => inside.preferences_file(file, path),
            (File::OpenScript, Some(path)) => inside.with_file("open_script", path),
            (File::SaveScript, Some(path)) => inside.with_file("save_script_as", path),
            (File::SaveOutput, Some(path)) => inside.with_file("save_output", path),
            (File::SaveRender, Some(path)) => inside.save_render(path),
            (File::Addon, Some(path)) => inside.with_file("install_addon", path),
            (_, None) => {}
        }
    }

    /// Something was dropped on the window.
    pub fn dropped(&mut self, path: &std::path::Path) {
        self.inside.front = 0; // one beside it can be too small for the question
        self.inside.dropped(&mut self.ui, path);
    }

    /// Which cards there are, and which one draws.
    pub fn draws_on(&mut self, cards: Cards) {
        self.inside.ai.draws_on(&cards.name);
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

    /// What the node editor shows, for tests.
    pub fn canvas(&self) -> Arc<orrastra_core::Canvas> {
        let all = &self.inside;
        let shown = all.panels_of(Editor::Nodes).first().and_then(|id| all.kept.get(id));
        shown.map(|kept| kept.nodes.canvas.get()).unwrap_or_default()
    }

    /// What each panel of the last picture took to make, and all of it.
    pub fn took(&self) -> &[(&'static str, std::time::Duration)] {
        &self.inside.took
    }

    /// What a hand just moved can be in a picture made right now, and isn't in the last one. So that one needn't be shown.
    pub fn hand_is_ahead(&self) -> bool {
        self.inside.hand_is_ahead()
    }

    /// What the last picture has to do with a drag, for the clocks. Asked once for each picture.
    pub fn answers(&mut self) -> Answers {
        let dragged = self.inside.desk.dragged().filter(|d| d.from.is_some());
        self.inside.sooner.answers(dragged.map(|d| d.asked))
    }

    /// What moves now, for the performance log.
    pub fn doing(&self) -> Option<&'static str> {
        let all = &self.inside;
        match &all.drag {
            _ if all.look.plays => Some("playing"),
            Some(_) => Some("a tool is dragged"),
            None if all.holds_view() => Some("a view is moved"),
            None => None,
        }
    }

    /// The view, the node editor and a number of the picked node, for the hand of the speed trial. Empty when not shown.
    pub fn places(&self) -> [Rect; 3] {
        let all = &self.inside;
        let of = |editor| {
            let placed = all.placed.get(&0)?.0.iter().find(|p| p.0.editor == editor)?;
            Some(placed.1)
        };
        // the canvas, not the bar over it
        let canvas = |mut r: Rect| {
            r.top(38.0);
            r
        };
        // with nothing picked the numbers are the scene's, and gone as soon as something is
        let number = match all.now.nodes.is_empty() {
            true => Rect::default(),
            false => all.number_area,
        };
        [all.view_area, of(Editor::Nodes).map(canvas).unwrap_or_default(), number]
    }

    /// Shows how the speed trial went.
    pub fn report(&mut self, text: String) {
        self.inside.report = Some(text);
        self.ui.open(Id::of("report"), Rect::default());
    }

    /// The window with the 3D view the person is in.
    pub fn looks_in(&self) -> u32 {
        let panel = self.inside.look.view().panel;
        self.inside.layout.window_of(panel).unwrap_or(0)
    }

    /// The text that names the window.
    pub fn title(&self, window: u32) -> String {
        self.inside.title(window)
    }

    /// Takes what happened, and gives the picture that shows it.
    pub fn picture(&mut self, input: Input) -> (Picture, Option<TreeUpdate>) {
        self.picture_in(0, input)
    }

    /// The same for one of the [`Window::windows`].
    pub fn picture_in(&mut self, window: u32, input: Input) -> (Picture, Option<TreeUpdate>) {
        let (began, theme) = (std::time::Instant::now(), self.theme());
        let (ui, inside) = self.parts(window);
        inside.took.clear();
        ui.theme = theme;
        let moved = inside.mouse.insert(window, input.mouse) != Some(input.mouse);
        let hand = moved || !input.events.is_empty() || !input.down.is_empty() || input.push != [0.0; 6];
        ui.begin(input);
        if window == 0 {
            inside.number_area = Rect::default();
        }
        inside.window = window;
        let views = inside.show(ui);
        // a button that is held still gives no events
        let hand = hand
            || [Button::Left, Button::Middle, Button::Right]
                .into_iter()
                .any(|b| ui.held(b));
        if let Some((color, on)) = ui.asks.swatch.take() {
            inside.desk.prefer([Preferences::keep_swatch(color, on)]);
        }
        let (thumbnails, wanted) = inside.recover.thumbnails(!views.is_empty());
        let slots = std::mem::take(&mut inside.slots.drawn);
        let (mut frame, access) = ui.end(&inside.title(window));
        let others = (views.len().max(1) + thumbnails.len()) as u32;
        for quad in frame
            .quads
            .iter_mut()
            .filter(|q| q.kind == 3 && q.image >= slots::PLACES)
        {
            quad.image = quad.image - slots::PLACES + others;
        }
        self.forget_windows();
        let frame = Arc::new(frame);
        let picture = Picture {
            frame,
            views,
            thumbnails,
            slots,
            wanted,
            hand,
        };
        self.inside.took.push(("a picture", began.elapsed()));
        (picture, access)
    }
}

impl Inside {
    /// What the 3D view is worked out for: the scene, these results and meshes, whether shapes were held back long
    /// enough, the node on show, and the frame.
    fn parts_version(&self, results: u64, surfaces: u64, held: bool) -> (u64, u64, u64) {
        let views: Vec<_> = self.leave_out().iter().map(|h| Arc::as_ptr(h).addr()).collect();
        let by_rays = self.parts.get().plain.by_rays.is_all();
        let of = version_of((results, surfaces, held, &self.wanted.preview, views, by_rays));
        (self.now.version, of, self.wanted.time.frame.to_bits())
    }

    /// The version of what the 3D view shows: that of the scene, and another one for each node on show in its place.
    fn shown_version(&self) -> u64 {
        match &self.wanted.preview {
            None => self.now.version,
            Some(node) => version_of((self.now.version, node)),
        }
    }

    /// Another one when there is something new in the results or in the frames of simulations.
    fn results_number(&self) -> u64 {
        let engine = self.desk.engine();
        engine.number() + engine.runs().number()
    }

    fn title(&self, window: u32) -> String {
        if window != 0 {
            let shown = self.layout.panels(window);
            return format!("{} - Orrastra", shown.first().map_or("", |p| panels::title(p.editor)));
        }
        let star = if self.now.changed() { "*" } else { "" };
        format!("{star}{} - Orrastra", self.now.name())
    }
    fn show(&mut self, ui: &mut Ui) -> Vec<(Shown, [u32; 2])> {
        let chosen = self.desk.preferences();
        if !Arc::ptr_eq(&chosen, &self.chosen) {
            self.look.navigation = Navigation::of(&chosen);
            self.chosen = chosen;
        }
        ui.tips = self.chosen.is("tooltips");
        ui.swatches = self.chosen.swatches();
        self.over = None;
        let done = self.desk.done(); // first: what is done meanwhile counts with the next picture
        let now = self.desk.now();
        if !Arc::ptr_eq(&now, &self.now) {
            if !Arc::ptr_eq(&now.nodes, &self.now.nodes) {
                self.nodes_picked = now.nodes.iter().cloned().collect();
            }
            self.units = now.scene.units();
            if now.opened != self.now.opened {
                // they keep shapes of the scene from before
                self.desk.used(std::mem::take(&mut self.grab));
                self.sooner.forget(&self.desk);
                self.look.only = None;
                self.message_is_old();
                self.forget_snaps();
                (self.gizmo, self.look.pivot_at) = (gizmo::Gizmo::default(), None);
                (self.look.only_origins, self.look.mirrors) = (false, false);
            }
            if let Some(last) = now.last.as_ref().filter(|l| l.args.0.get("stands_along").is_some()) {
                for (of, input) in [(last.command.id, "origin"), ("", "stands_along")] {
                    if let Some(value) = last.args.0.get(input) {
                        self.added.insert(of, value.clone());
                    }
                }
            }
            if now.picked != self.now.picked && !self.look.pivot_pinned {
                self.look.pivot_at = None;
            }
            self.desk.used(std::mem::replace(&mut self.now, now));
            self.look_after_pins();
        }
        // what a script asked of the window
        for (command, args) in self.desk.for_window() {
            match command.run {
                Run::Window(_) if command.id == "run_trial" => self.go(ui, command.id),
                // a script that closes Orrastra knows that it runs
                Run::Window(_) if command.id == "quit" => self.leave_for(ui, Then::Close(vec![])),
                Run::Window(run) => run(&mut self.look, &args),
                _ => {}
            }
        }
        self.render_asks(ui);
        self.slots_rest();
        if self.window == 0 {
            self.render_opens();
        }
        if std::mem::take(&mut self.look.run_selection) {
            self.run_page(true);
        }
        self.ai_goes_on(ui);
        self.keep_time(ui);
        self.keep_steps();
        self.tells_what_is_left();
        let (scene, engine) = (self.canvases.shown(&self.now), self.desk.engine().clone());
        let (number, time) = (self.now.version, self.time_asked());
        let mut nodes = self.nodes_shown();
        // what is not loaded isn't worked out to tell how large it is
        let is_away = |n: &Name| {
            let mut all = scene.objects_of(n).filter_map(|id| scene.objects().get(id)).peekable();
            all.peek().is_some() && all.all(|o| o.unloaded().is_some())
        };
        nodes.retain(|n| scene.nodes().get(n).is_some() && !is_away(n));
        let wanted = Wanted {
            version: Some(number),
            time,
            preview: self.canvases.previewed().cloned(),
            nodes,
        };
        if wanted != self.wanted && self.canvases.works_out(number) {
            let of = |w: &Wanted| (w.version, w.time, w.preview.clone());
            if of(&wanted) != of(&self.wanted) {
                let held = ui.held(Button::Left) || self.drag.is_some();
                let urgency = if held { Urgency::Hand } else { Urgency::View };
                self.clock.asked = Instant::now();
                engine.want("view", number, &scene, time, urgency, move |scene| {
                    Parts::wants(scene, time)
                });
            }
            let nodes = wanted.nodes.clone();
            engine.want("picked", number, &scene, time, Urgency::Panel, |_| {
                nodes.into_iter().map(|node| Want { node, facts: true }).collect()
            });
            self.wanted = wanted;
        }
        let version = (number, self.results_number(), time.frame.to_bits());
        let of = (scene.clone(), self.desk.clone());
        let held = self.parts.get().waits.map(|since| HOLD.saturating_sub(since.elapsed()));
        if let Some(left) = held.filter(|left| !left.is_zero()) {
            ui.again(left.as_secs_f64());
        }
        self.told
            .keep_up(&self.desk, "Told", version, move |_, _| Ok(Told::of(&of.0, &of.1)));
        let (surfaces, parts) = (self.surfaces.get(), self.parts.get());
        // while it plays each frame needs its rough ones first
        let finer = !self.look.plays && !self.hand_works(ui);
        let lays = finer && !surfaces.lack(&parts, false) && surfaces.lacks_tiles(&parts);
        if lays || surfaces.lack(&parts, finer) {
            let urgency = if finer { Urgency::View } else { Urgency::Hand };
            let next = (surfaces.number + 1, 0, 0);
            let bench = engine.clone();
            self.surfaces
                .keep_up_at(urgency, &self.desk, "Surfaces", next, move |old, job| {
                    let bench = bench.bench(job);
                    if lays {
                        old.with_tiles(&parts, &bench)
                    } else {
                        old.more(&parts, &bench)
                    }
                });
        }
        if !ui.held(Button::Left) && surfaces.has_unkept() {
            const REST: Duration = Duration::from_secs(2); // a drag makes a lot that is gone at once
            let left = REST.saturating_sub(self.clock.asked.elapsed());
            if left.is_zero() {
                let (of, surfaces) = (engine.clone(), surfaces.clone());
                let work = move |job: &Arc<Job>| surfaces.keep(&of.bench(job));
                let jobs = self.desk.jobs();
                jobs.start("keep levels", "Keeping results", Urgency::Ahead, work, |_| {});
            } else {
                ui.again(left.as_secs_f64());
            }
        }
        let (mut version, shown) = (
            self.parts_version(version.1, surfaces.number, held == Some(Duration::ZERO)),
            self.shown_version(),
        );
        self.sooner.is_done([shown, number], done);
        let (short, shaped) = (self.short_way(ui, time), self.shaped(done));
        let drags = short.as_ref().is_some_and(|short| !short.rests);
        if let Some(short) = short.as_ref().filter(|short| !short.rests) {
            version = (short.dragged.asked, u64::MAX, version.2);
        } else if let Some(shaped) = shaped.as_ref().filter(|shaped| shaped.asked > done) {
            version = (shaped.asked, u64::MAX, version.2);
        }
        // while it plays, shapes that only move are made ready in there too
        let urgency = if self.look.plays {
            Urgency::Hand
        } else {
            Urgency::Window
        };
        let views = self.leave_out();
        self.parts
            .keep_up_at(urgency, &self.desk, "View", version, move |old, job| {
                let (results, bench) = (engine.results("view"), engine.bench(job));
                let plainly = |parts: Parts| parts.plainly(&scene, &views, &surfaces, &bench);
                // what was there stays to be seen until this one can be
                let seen = |parts: Parts| if old.before.is_some() { parts.after(old) } else { parts };
                let stroke = shaped.and_then(|shaped| shaped.parts(old, shown, &results, &surfaces, &bench));
                let ahead = |short: &sooner::Short| short.parts(old, shown, &results, &surfaces, &bench);
                let ahead = || short.as_ref().and_then(|short| Some((Some(short), ahead(short)?)));
                if let Some((short, parts)) = stroke.map(|parts| (None, parts)).or_else(ahead) {
                    let was = parts.is_by_rays();
                    let parts = plainly(parts)?;
                    let by_engine = parts.plain.has_all(&views);
                    if (by_engine || !parts.by_steps) && (parts.is_by_rays() || !was) {
                        return Ok(seen(parts));
                    }
                    if let Some(short) = short {
                        short.ends();
                    }
                }
                let parts = Parts::of(&scene, shown, time, &results, &surfaces, old, &bench)?;
                let was = parts.is_by_rays();
                let parts = plainly(parts)?;
                if was && !parts.is_by_rays() {
                    // something came that the engine doesn't draw: now the meshes are needed
                    let all = Parts::of(&scene, shown, time, &results, &surfaces, &parts, &bench)?;
                    return Ok(plainly(all)?.after(old));
                }
                Ok(seen(parts))
            });
        if drags {
            self.parts.wait(sooner::WAITS); // or the hand sees each shape a picture later
        }
        self.render();
        if !Arc::ptr_eq(&self.picked, &self.now.picked) {
            self.picked = self.now.picked.clone();
            self.is_picked = self.picked.iter().cloned().collect();
            self.to_show = self.layout.windows().collect();
        }
        if self.to_show.extract_if(.., |w| *w == self.window).next().is_some() {
            self.show_picked(ui);
        }
        if !self.desk.behind()
            && Arc::ptr_eq(&self.desk.now(), &self.now)
            && let Some(tool) = self.next.take()
        {
            match tool {
                // not of another step, when the cut was refused
                repeating::Next::Repeat { cut, at } if self.now.nodes.iter().any(|n| Some(n) == cut.as_ref()) => {
                    self.repeats(ui, at);
                }
                repeating::Next::Repeat { .. } => {}
                repeating::Next::Ask(id, args) => self.desk.ask(orrastra_core::Ask {
                    id: id.into(),
                    args: orrastra_core::Args(args),
                    drag: None,
                }),
                repeating::Next::Tool(tool) => self.begin_tool(ui, tool, None),
            }
        }
        self.repeats_now(ui);

        self.keep_picture(ui);
        if self.window == self.front {
            self.arrange(ui);
        }
        self.settle_picks(ui);
        self.look.still = self.chosen.is("reduce_motion") || self.system.still;
        self.views_go();
        self.drawn.clear();
        self.seen.clear();

        let [w, h] = ui.input.size;
        let whole = rect(0.0, 0.0, w, h);
        ui.fill(whole, t::APP, 0.0);
        let mut rest = whole.inside(5.0);
        if !self.look.preferences {
            self.page_in = None;
        } else if self.window == self.front && self.page_in.is_none_or(|w| w != 0 && self.layout.room(w).is_none()) {
            let fits = w >= 640.0; // like the least the main window can be
            self.page_in = Some(if fits { self.window } else { 0 });
        }
        let low = h < 320.0; // the panels need the room more than the time does
        if self.window == 0 {
            self.top_bar(ui, rest.top(44.0), low);
            self.bottom_bar(ui, rest.cut_bottom(42.0));
            rest.top(3.0);
            self.file_bars(ui, &mut rest);
            rest.cut_bottom(3.0);
            self.ai_asks(ui, &mut rest);
            if !self.on_page() {
                self.trust_bar(ui, &mut rest);
            }
            if !self.on_page() && !low {
                self.time_bar(ui, rest.cut_bottom(40.0));
                rest.cut_bottom(3.0);
            }
            if self.look.tools {
                self.tool_column(ui, rest.left(44.0));
                rest.left(3.0);
            }
            self.layout.tools = self.look.tools;
        }
        if self.window == self.front {
            self.message_clicked(ui);
        }
        if self.window != 0 && self.window == self.front {
            self.ai_asks(ui, &mut rest);
        }
        if self.on_page() {
            self.placed.remove(&self.window);
            self.preferences_page(ui, rest);
        } else {
            self.panels(ui, rest);
        }
        if self.window == self.front {
            self.look_for_new(ui);
            self.messages(ui, rest);
            self.say_trouble(ui, rest);
            self.over_everything(ui, whole);
            self.recover_box(ui, whole);
        }
        if !self.view_is_here() && !self.on_page() && !ui.is_typing() && !ui.something_open() {
            self.run_tool(ui, None);
        }
        self.bridge_comes(ui);
        self.shortcuts(ui);
        if self.window == self.front {
            self.leave(ui, whole);
        }
        self.keep(ui);
        let size = self.chosen.number("interface_size") as f32;
        // not while it is dragged on the page: the number would run away from under the mouse
        let rests = self.page_in.is_none() || self.on_page() && !ui.held(Button::Left);
        if rests && size != self.size {
            self.size = size;
            self.keeper.changes += 1; // for all windows
            ui.again(0.0);
        }
        self.desk.keep(self.now.opened, "look", self.look.write());
        std::mem::take(&mut self.drawn)
    }

    /// Whether this window shows the 3D view the person is in.
    pub(crate) fn view_is_here(&self) -> bool {
        let panel = self.look.view().panel;
        let shown = self.placed.get(&self.window);
        shown.is_some_and(|p| p.0.iter().any(|(p, _)| p.id == panel && p.editor == Editor::View))
    }

    /// Whether this window shows the preferences now.
    fn on_page(&self) -> bool {
        self.look.preferences && self.page_in == Some(self.window)
    }

    /// Does a command as a button, a menu or a key asks for it.
    fn go(&mut self, ui: &mut Ui, id: &str) {
        let Some(command) = command(id) else { return };
        self.front = self.window;
        let Ok(objects) = self.not_hidden(command) else { return };
        self.go_for(ui, command, objects);
    }

    /// What a command works on when it is not asked for in the scene list: hidden things are left alone, and that is said.
    /// None is all that is picked. An error is told already.
    pub(crate) fn not_hidden(&self, command: &Command) -> Result<Option<Value>, ()> {
        let shown = command
            .in_view(&self.now, self.shows(self.look.at))
            .map_err(|why| self.desk.tell(&why.to_string(), true))?;
        Ok(shown.map(|shown| {
            let what = match self.now.picked.len() - shown.len() {
                1 => "1 object that is hidden or can't be picked here is".to_owned(),
                many => format!("{many} objects that are hidden or can't be picked here are"),
            };
            self.desk.note(&format!("{what} left alone"));
            names(&shown)
        }))
    }

    /// The same for these objects, or for all that is picked.
    fn go_for(&mut self, ui: &mut Ui, command: &'static Command, objects: Option<Value>) {
        self.front = self.window;
        if self.on_page() && !stays(command) {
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
        if self.look.adds_by_click && command.inputs.iter().any(|i| *i.id == *"stands_along") {
            self.look.aim = Some(orrastra_core::Aim::New(command.id));
            return ui.again(0.0);
        }
        if self.ring.places.contains(&Some(command.id)) || matches!(command.menu, Some(("Add", 0 | 1))) {
            self.ring.used(command.id);
        }
        match (command.id, command.run) {
            ("pull", _) => self.pulls_picked(ui),
            ("loop_cut", _) => self.begins_loops(ui),
            ("add_section", _) => self.begins_sections(ui),
            ("extrude" | "inset_faces" | "offset_faces" | "tilt_faces" | "bridge_faces", _) => {
                self.extrudes(ui, command.id)
            }
            ("pattern", _) => self.repeats(ui, None),
            ("move_mirror", _) => self.holds_mirror(ui, None),
            // Blender has I for both: with faces in the hand it is about them
            ("insert_key", _) if self.grabs().is_some() && self.now.parts.iter().any(pulling::is_face) => {
                self.extrudes(ui, "inset_faces");
            }
            ("rotate", _) if self.grabs().is_some() && self.now.parts.iter().any(pulling::is_face) => {
                self.extrudes(ui, "tilt_faces");
            }
            // Alt+S makes what is picked thicker in Blender, and with objects it takes back their size
            ("clear_scale", _) if self.grabs().is_some() && self.now.parts.iter().any(pulling::is_face) => {
                self.extrudes(ui, "offset_faces");
            }
            // with points, edges and faces in the hand its key takes those
            ("move", _) if self.grabs().is_some() && !self.now.parts.is_empty() => self.pulls_picked(ui),
            // with a tool of the cutter in the hand its key takes the cut or the screw that is picked
            ("move", _) if self.look.tool.is_some_and(cutting::is_cutter) && self.now.on_faces().next().is_some() => {
                self.moves_picked_on_face(ui);
            }
            ("move_on_face", _) => self.moves_picked_on_face(ui),
            (id, _) if orrastra_tools::tool(id).is_some() => self.begin_tool(ui, id, None),
            ("save_view", _) => self.save_view(),
            ("render_view", _) => self.render_view(),
            ("align_to_view", _) => self.align_to_view(),
            (id, _) if self.list_does(ui, id) || self.steps_do(ui, id) => {}
            (
                "new_scene" | "open_practice" | "open_panel" | "open_forest" | "make_town" | "run_trial" | "load_scene",
                _,
            ) => {
                self.leave_for(ui, Then::Do(command.id));
            }
            _ => self.go_now(ui, command),
        }
    }

    /// The same when nothing can be lost any more.
    fn go_now(&mut self, ui: &mut Ui, command: &'static Command) {
        match (command.id, command.run) {
            (id, _) if self.files_do(ui, id) || self.slots_do(ui, id) => {}
            ("paste" | "paste_place", _) => (self.pastes, self.pastes_place) = (true, command.id == "paste_place"),
            (id, _) if self.go_script(id) => ui.again(0.0),
            (_, Run::Window(run)) if command.inputs.is_empty() => {
                let args = command.fill(&Args::default()).unwrap_or_default();
                let before = self.look.navigation;
                run(&mut self.look, &args);
                self.desk.prefer(self.look.navigation.changes(&before));
                ui.again(0.0);
            }
            ("adjust_last", _) => self.strip_at_mouse(ui),
            // the list has what there is to choose from
            ("repeat_step" | "go_to_step", _) => {
                (self.look.history, self.repeats) = (true, command.id == "repeat_step");
                ui.again(0.0);
            }
            ("bookmark_nodes", _) => {
                self.in_one(ui, Editor::Nodes, |all, ui| {
                    all.keep_place(ui);
                    true
                });
            }
            // by its name, among all types
            ("add_node", _) => {
                ui.shut();
                (self.look.search, self.searching) = (true, false);
                ui.again(0.0);
            }
            ("create_zone", _) => {
                self.zone_form(self.frames_nodes(ui));
                ui.again(0.0);
            }
            // where the panel is that was used last
            ("add_note", _) => {
                self.form = Some(Form::with(command, &self.now, [("group", self.group_shown())]));
                ui.again(0.0);
            }
            ("create_asset", _) => {
                let mut picked = self.now.nodes.iter().rev();
                match picked.find(|n| self.now.scene.group(n).is_some()) {
                    Some(group) => {
                        let group = ("group", Value::Text(group.clone()));
                        self.form = Some(Form::with(command, &self.now, [group]));
                    }
                    None => self
                        .desk
                        .note("Pick a group in the Node Editor first. Node > Group makes one"),
                }
                ui.again(0.0);
            }
            _ if command.name.ends_with("...") => {
                self.form = Some(Form::new(command, &self.now));
                ui.again(0.0);
            }
            _ => self.run_on(command.id),
        }
    }

    /// Asks which zone. Outside the node editor it goes on the object that is picked.
    fn zone_form(&mut self, in_nodes: bool) {
        let command = command("create_zone").expect("it is in the list");
        let step = !in_nodes && adding(&self.now, "sim_begin") == Adding::Step;
        let object = self.now.active.clone().filter(|_| step);
        let known = [
            ("group", self.group_shown()),
            ("object", object.map_or(Value::Null, Value::Text)),
        ];
        let ends = ["source", "output", "target", "input"].map(|end| (end, Value::Null));
        self.form = Some(Form::with(command, &self.now, known.into_iter().chain(ends)));
    }

    /// Runs a command on what [`Inside::go_for`] was told.
    fn run_on(&self, id: &str) {
        let Some(command) = command(id) else { return };
        let mut args = self.in_this_view(command, Args::default());
        // these are about the canvas that is shown
        if ["select_all_nodes", "invert_nodes", "arrange_nodes"].contains(&id) {
            args.0.set("group", self.group_shown());
        }
        if let Some(objects) = self.on.clone() {
            args.0.set("objects", objects);
        }
        self.desk.ask(Ask {
            id: id.into(),
            args,
            drag: None,
        });
    }

    /// Rules that pick look only at what this view shows.
    fn in_this_view(&self, command: &Command, mut args: Args) -> Args {
        if command.inputs.iter().any(|i| *i.id == *"among")
            && let Some(among) = self.among()
        {
            args.0.set("among", names(&among));
        }
        if command.id == "origin_to_pivot"
            && let Some(rotate) = orrastra_tools::tool("rotate")
            && let Some(hold) = self.hold_of(self.now.picked.clone(), &rotate)()
        {
            args.0.set("pivot", hold.middle.into());
        }
        if command.inputs.iter().any(|i| *i.id == *"looks_at") {
            let camera = &self.look.view().camera;
            let axes = orrastra_scene::flipped(&camera.axes());
            args.0.set("view_axes", orrastra_scene::Rotation::of(&axes).into());
            args.0.set("looks_at", camera.target.into());
            args.0.set("looks_wide", camera.half_at(camera.target).into());
        }
        if command.inputs.iter().any(|i| *i.id == *"stands_along") {
            let axes = orrastra_scene::flipped(&self.look.view().camera.axes());
            args.0.set("view_axes", orrastra_scene::Rotation::of(&axes).into());
            // as the last one of its kind, and along the same axes as the last thing
            if let Some(origin) = self.added.get(command.id) {
                args.0.set("origin", origin.clone());
            }
            if let Some(along) = self.added.get("") {
                args.0.set("stands_along", along.clone());
            }
        }
        if command.inputs.iter().any(|i| *i.id == *"seen_from") {
            let camera = &self.look.view().camera;
            let (way, at) = if camera.flat {
                ("seen_along", camera.axes()[2].map(|x| -x))
            } else {
                ("seen_from", camera.eye())
            };
            args.0.set(way, at.into());
        }
        // the lines a person sees, but for what was typed
        let grid = |i: &orrastra_scene::Setting| *i.id == *"grid" && i.unit.is_empty();
        if command.menu.is_some_and(|m| m.0 == "Snap") && command.inputs.iter().any(grid) {
            let grid = view::eye_of(&self.look.view().camera).grid();
            args.0.set("grid", grid.into());
        }
        args
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        // What lies over the window has the keys to itself.
        let walks = self.hand.walk.is_some();
        if walks || self.form.is_some() || self.look.search || ui.something_open() {
            return;
        }
        if self.desk.jobs().oldest(1).len() == 1 && ui.keys.iter().any(|k| k.name() == "Escape") {
            // the scene that is there stays
            if self.desk.jobs().stop("open") {
                ui.key("Escape");
                self.desk.note("Not opened. This is the scene from before");
            }
        }
        // a key that is held down does again only what is done step by step
        const AGAIN: [&str; 4] = ["Left", "Right", "Up", "Down"];
        ui.keys
            .retain(|k| !k.again || k.ctrl && k.key == "Z" || AGAIN.contains(&&*k.key) || k.key.starts_with("Num "));
        let drags = self.drag.is_some();
        if !drags {
            self.loop_keys(ui);
            self.section_keys(ui);
        }
        let at = match self.here(ui) {
            Some((_, Editor::Nodes)) => Where::Nodes,
            Some((_, Editor::View)) => Where::View,
            Some((_, Editor::Render)) => Where::Render,
            _ => Where::Anywhere,
        };
        self.shape_key(ui, at == Where::View && !drags);
        self.mirror_keys(ui, at == Where::View && !drags);
        self.origins_key(ui, at == Where::View && !drags);
        let chosen = self.chosen.clone();
        // what a key means in the render window goes first there
        let (own, others): (Vec<&Command>, Vec<_>) = commands().iter().partition(|c| at == Where::Render && c.at == at);
        for command in own.into_iter().chain(others) {
            if ["tool_shape", "toggle_only_origins"].contains(&command.id) {
                continue; // they can be held
            }
            // The view's keys also work where nothing else wants them.
            let mut here = command.at == Where::Anywhere || command.at == at;
            here |= at == Where::Anywhere && command.at != Where::Render;
            let here = here && (!self.on_page() || stays(command));
            // while a tool is dragged only the view goes on
            let moves = matches!(command.menu, Some(("View" | "Navigate", _))) && matches!(command.run, Run::Window(_));
            if drags && !moves {
                continue;
            }
            let digits = self.look.navigation.digits && at == Where::View;
            let numbers = command.keys.len() >= SLOTS; // a key for each number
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
                None if numbers && command.at == Where::Render => {
                    self.look.render.push(RenderAsk::Show(key));
                    self.render_asks(ui);
                }
                None if numbers => {
                    self.desk.run(command.id, [("number", (key as i64 + 1).into())]);
                }
                None if matches!(self.here(ui), Some((_, Editor::Objects))) => self.go_for(ui, command, None),
                None => self.go(ui, command.id),
            }
        }
        // Nothing else wanted it: all is shown again, or what runs stops, the newest first.
        if self.look.view().only.is_some() && ui.key("Escape") {
            self.look.view_mut().show_only(None);
            ui.again(0.0);
        }
        if ui.key("Escape") {
            let jobs = self.desk.jobs().now();
            let job = jobs.iter().rfind(|j| !j.must && j.since() > Duration::from_millis(300));
            match job {
                _ if self.desk.python().running().is_some() => self.go(ui, "stop_script"),
                Some(job) => job.stop(),
                None => {}
            }
        }
        let missed = ui
            .keys
            .iter()
            .map(|k| k.name())
            .find_map(|k| Some((blender_key(&k)?, k)));
        if let Some((what, key)) = missed.filter(|_| at == Where::View) {
            self.desk.note(&format!("{key}: {what}"));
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
            let running = self.running().into_iter().map(|(whose, one)| match whose {
                messages::Whose::Person => format!("The script {}", one.name),
                messages::Whose::Addon(_) => format!("The add-on {}", one.name),
                messages::Whose::Ai => "The AI's work".into(),
            });
            let stops = match running.collect::<Vec<String>>().as_slice() {
                [] => None,
                [one] => Some(format!("{one} is still running, and stops.")),
                [one, more @ ..] => Some(format!("{one} and {} more are still running, and stop.", more.len())),
            };
            let told = stops.into_iter().chain(self.renders_go_on()).collect();
            self.leave_for(ui, Then::Close(told));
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
            At::Looks if self.desk.now().changed() || matches!(&leaving.then, Then::Close(all) if !all.is_empty()) => {
                leaving.at = At::Asks;
                ui.open(Id::of("leave"), whole);
            }
            At::Looks => self.left(ui),
            At::Asks => {
                let (first, running) = match &leaving.then {
                    Then::Close(running) => ("before closing", running.clone()),
                    _ => ("first", vec![]),
                };
                let answer = self.ask_to_save(ui, whole, first, &running);
                let Some(leaving) = &mut self.leaving else { return };
                match answer {
                    Some(form::Answer::Save) => {
                        leaving.at = At::Saves(Instant::now(), self.now.saved);
                        if let Then::Close(running) = &mut leaving.then {
                            running.clear(); // that they stop was on screen too
                        }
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
            Some(Then::Close(_)) => {
                self.closed = true;
                ui.again(0.0);
            }
            Some(Then::Do(id)) => {
                self.given_up = Some(self.desk.now().version);
                command(id).into_iter().for_each(|c| self.go_now(ui, c));
            }
            Some(Then::Open(path)) => self.with_file("load_scene", &path),
            Some(Then::Recover(folder)) => self.desk.recover(&folder, self.desk.now().version),
            Some(Then::Older(path)) => self.with_file("open_older", &path),
            None => {}
        }
    }

    /// What a menu shows, in its parts.
    fn menu_of(&self, menu: &str) -> Vec<Vec<&'static Command>> {
        let mut parts: std::collections::BTreeMap<u8, Vec<_>> = Default::default();
        for &command in commands() {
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
