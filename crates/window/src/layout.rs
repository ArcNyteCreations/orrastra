// SPDX-License-Identifier: GPL-3.0-or-later
//! Where every panel is: the workspaces of the main window, and the windows beside it. Only data and geometry; `panels.rs`
//! draws it. It belongs to the person at this PC, not to the scene, and is kept in a file of theirs.

use anyhow::{Context, Result, bail, ensure};
use orrastra_core::Editor;
use orrastra_scene::{Map, Value};
use orrastra_ui::{Rect, rect};

/// Between two panels, where they are dragged.
pub const GAP: f32 = 5.0;
/// The number of this file's format.
const FORMAT: i64 = 1;
pub const ONLY: &str = "This is the only panel here";
pub const FULL: &str = "There is no room for more panels here";
/// So many borders in each other at most. Far more than anyone can use, and a file with more is damaged.
const DEEPEST: usize = 24;

/// One place that shows an editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    /// Never given twice. What a panel remembers goes by it.
    pub id: u64,
    pub editor: Editor,
    /// Keeps its place without being there.
    pub hidden: bool,
    /// Keeps the place of this one, which is in a window of its own.
    pub waits_for: Option<u64>,
}

/// A part of a window: one panel, or two parts with a border between them.
#[derive(Clone, Debug, PartialEq)]
pub enum Area {
    One(Panel),
    Two(Box<Two>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Two {
    /// Beside each other, not above each other.
    pub wide: bool,
    /// How much of the room the first one has, from 0 to 1.
    pub share: f32,
    pub parts: [Area; 2],
}

/// The panels of a window.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub area: Area,
    /// This one fills the window for now.
    pub full: Option<u64>,
}

/// Where a window is on the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    /// The corner of its frame, in pixels over all screens. None: wherever the system puts it.
    pub at: Option<[i32; 2]>,
    /// Its inside, in points of its screen.
    pub size: [f32; 2],
    pub maximized: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub name: String,
    pub room: Room,
}

/// A window beside the main one, which is number 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Beside {
    pub number: u32,
    pub spot: Spot,
    pub room: Room,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub spaces: Vec<Workspace>,
    pub now: usize,
    pub beside: Vec<Beside>,
    pub main: Spot,
    pub tools: bool,
    /// How scene lists begin: as the one that was changed last. Only [`crate::list`] reads it.
    pub list: Map,
    next: u64,
    /// The highest number a window ever had. None is given twice, as what a closed one still waits for comes late.
    windows: u32,
}

/// The line between two parts of a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    /// Which it is: from the top, a bit for each step to the first or second part, after a 1.
    pub path: u32,
    pub wide: bool,
    pub gap: Rect,
    /// Both parts together.
    pub whole: Rect,
    /// How far from the start it can go.
    pub range: [f32; 2],
}

/// Where the panels and borders of a window are.
pub type Placed = (Vec<(Panel, Rect)>, Vec<Border>);

/// Where a panel that is carried goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
    /// They change places.
    Middle,
}

impl Side {
    /// By where in the other panel it is let go.
    pub fn of(r: Rect, at: [f32; 2]) -> Side {
        let (x, y) = ((at[0] - r.x) / r.w.max(1.0), (at[1] - r.y) / r.h.max(1.0));
        let near = [
            (x, Side::Left),
            (1.0 - x, Side::Right),
            (y, Side::Top),
            (1.0 - y, Side::Bottom),
        ];
        let (far, side) = near.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).expect("four");
        if far > 0.3 { Side::Middle } else { side }
    }

    /// The part of the other panel it will have.
    pub fn part(self, r: Rect) -> Rect {
        let mut r = r;
        match self {
            Side::Left => r.left(r.w / 2.0),
            Side::Right => r.cut_right(r.w / 2.0),
            Side::Top => r.top(r.h / 2.0),
            Side::Bottom => r.cut_bottom(r.h / 2.0),
            Side::Middle => r,
        }
    }
}

/// A panel can't be made smaller by hand: its button and a few lines are always there to reach, and numbers can be read.
fn least(editor: Editor) -> [f32; 2] {
    match editor {
        Editor::Objects | Editor::Settings | Editor::Steps | Editor::Layers => [260.0, 100.0],
        Editor::Render => [320.0, 160.0],
        _ => [180.0, 100.0],
    }
}

const NAMES: [(Editor, &str); 10] = [
    (Editor::View, "view"),
    (Editor::Objects, "objects"),
    (Editor::Settings, "settings"),
    (Editor::Steps, "steps"),
    (Editor::Layers, "layers"),
    (Editor::Nodes, "nodes"),
    (Editor::Python, "python"),
    (Editor::Addons, "addons"),
    (Editor::Ai, "ai"),
    (Editor::Render, "render"),
];

fn name_of<T: PartialEq>(all: &[(T, &'static str)], what: &T) -> &'static str {
    all.iter().find(|(t, _)| t == what).map_or("", |(_, n)| n)
}

fn named<T: Copy>(all: &[(T, &str)], name: &str) -> Result<T> {
    let found = all.iter().find(|(_, n)| *n == name);
    found
        .map(|(t, _)| *t)
        .with_context(|| format!("it doesn't know {name}"))
}

/// The workspaces that came with Orrastra.
pub const FIRST: [&str; 3] = ["Layout", "Modeling", "Shading"];

impl Area {
    pub fn panels(&self) -> Vec<&Panel> {
        match self {
            Area::One(p) => vec![p],
            Area::Two(two) => two.parts.iter().flat_map(Area::panels).collect(),
        }
    }

    pub fn find(&mut self, is: &dyn Fn(&Panel) -> bool) -> Option<&mut Panel> {
        match self {
            Area::One(p) => is(p).then_some(p),
            Area::Two(two) => two.parts.iter_mut().find_map(|a| a.find(is)),
        }
    }

    fn each(&mut self, what: &mut dyn FnMut(&mut Panel)) {
        match self {
            Area::One(p) => what(p),
            Area::Two(two) => two.parts.iter_mut().for_each(|a| a.each(what)),
        }
    }

    fn shown(&self) -> usize {
        self.panels().iter().filter(|p| !p.hidden).count()
    }

    fn least(&self) -> [f32; 2] {
        let two = match self {
            Area::One(p) => return least(p.editor),
            Area::Two(two) => two,
        };
        let [a, b] = &two.parts;
        match (a.shown(), b.shown()) {
            (0, _) => b.least(),
            (_, 0) => a.least(),
            _ => {
                let ([aw, ah], [bw, bh]) = (a.least(), b.least());
                if two.wide {
                    [aw + bw + GAP, ah.max(bh)]
                } else {
                    [aw.max(bw), ah + bh + GAP]
                }
            }
        }
    }

    /// Gives every panel its part of `r`, and the borders between them.
    pub fn place(&self, r: Rect) -> Placed {
        let (mut panels, mut borders) = (vec![], vec![]);
        self.place_into(r, 1, &mut panels, &mut borders);
        (panels, borders)
    }

    fn place_into(&self, r: Rect, path: u32, panels: &mut Vec<(Panel, Rect)>, borders: &mut Vec<Border>) {
        let two = match self {
            Area::One(p) if p.hidden => return,
            Area::One(p) => return panels.push((p.clone(), r)),
            Area::Two(two) => two,
        };
        let [a, b] = &two.parts;
        let (first, second) = (path << 1, path << 1 | 1);
        match (a.shown(), b.shown()) {
            (_, 0) => return a.place_into(r, first, panels, borders),
            (0, _) => return b.place_into(r, second, panels, borders),
            _ => {}
        }
        let across = usize::from(!two.wide);
        let long = ([r.w, r.h][across] - GAP).max(0.0);
        let [la, lb] = [a.least()[across], b.least()[across]];
        // In a window too small for both, each gets its share of what is there.
        let range = if la + lb <= long {
            [la, long - lb]
        } else {
            [long * la / (la + lb); 2]
        };
        let at = (long * two.share).clamp(range[0], range[1]).round();
        let mut rest = r;
        let mut cut = |by| if two.wide { rest.left(by) } else { rest.top(by) };
        let (one, gap) = (cut(at), cut(GAP));
        a.place_into(one, first, panels, borders);
        borders.push(Border {
            path,
            wide: two.wide,
            gap,
            whole: r,
            range,
        });
        b.place_into(rest, second, panels, borders);
    }

    /// The pair whose border this is.
    pub fn at(&mut self, path: u32) -> Option<&mut Two> {
        let mut area = self;
        for bit in (0..path.checked_ilog2()?).rev() {
            let Area::Two(two) = area else { return None };
            area = &mut two.parts[(path >> bit & 1) as usize];
        }
        match area {
            Area::Two(two) => Some(two),
            Area::One(_) => None,
        }
    }

    /// Puts a new panel at one side of another.
    /// Whether this panel is here and can be split once more.
    fn splits(&self, id: u64, deep: usize) -> bool {
        match self {
            Area::One(p) => p.id == id && deep + 1 < DEEPEST,
            Area::Two(two) => two.parts.iter().any(|a| a.splits(id, deep + 1)),
        }
    }

    fn put(&mut self, beside: u64, side: Side, share: f32, new: Panel) {
        match self {
            Area::One(p) if p.id == beside => {
                let (old, new) = (Area::One(p.clone()), Area::One(new));
                let first = matches!(side, Side::Left | Side::Top);
                *self = Area::Two(Box::new(Two {
                    wide: matches!(side, Side::Left | Side::Right),
                    share: if first { share } else { 1.0 - share },
                    parts: if first { [new, old] } else { [old, new] },
                }));
            }
            Area::One(_) => {}
            Area::Two(two) => two
                .parts
                .iter_mut()
                .for_each(|a| a.put(beside, side, share, new.clone())),
        }
    }

    /// Takes a panel out; its neighbor gets the room. Not the only one there is.
    fn take(&mut self, id: u64) -> Option<Panel> {
        let Area::Two(two) = self else { return None };
        for i in 0..2 {
            if let Area::One(p) = &two.parts[i]
                && p.id == id
            {
                let (gone, stays) = (p.clone(), two.parts[1 - i].clone());
                *self = stays;
                return Some(gone);
            }
        }
        two.parts.iter_mut().find_map(|a| a.take(id))
    }

    fn write(&self) -> Value {
        let mut all = Map::default();
        match self {
            Area::One(p) => {
                all.set("id", Value::Int(p.id as i64));
                all.set("editor", name_of(&NAMES, &p.editor).into());
                if p.hidden {
                    all.set("hidden", true.into());
                }
                if let Some(id) = p.waits_for {
                    all.set("waits_for", Value::Int(id as i64));
                }
            }
            Area::Two(two) => {
                all.set("wide", two.wide.into());
                all.set("share", f64::from(two.share).into());
                all.set("parts", Value::List(two.parts.iter().map(Area::write).collect()));
            }
        }
        Value::Map(all)
    }

    fn read(from: Option<&Value>, deep: usize) -> Result<Area> {
        ensure!(deep < DEEPEST, "its panels are split too often");
        let Some(Value::Map(all)) = from else {
            bail!("a panel is missing")
        };
        if let Some(parts) = all.get("parts") {
            let [a, b] = parts.list().unwrap_or_default() else {
                bail!("a border needs two sides")
            };
            let share = all.get("share").and_then(Value::number).unwrap_or(0.5) as f32;
            ensure!(share.is_finite(), "a border is nowhere");
            return Ok(Area::Two(Box::new(Two {
                wide: is(all, "wide"),
                share: share.clamp(0.0, 1.0),
                parts: [Area::read(Some(a), deep + 1)?, Area::read(Some(b), deep + 1)?],
            })));
        }
        Ok(Area::One(Panel {
            id: whole(all, "id").context("a panel has no id")?,
            editor: named(&NAMES, all.text("editor").map_or("", |t| t))?,
            hidden: is(all, "hidden"),
            waits_for: whole(all, "waits_for"),
        }))
    }
}

fn is(all: &Map, name: &str) -> bool {
    all.get(name) == Some(&Value::Bool(true))
}

fn whole(all: &Map, name: &str) -> Option<u64> {
    let x = all.get(name)?.number()?;
    (x >= 0.0 && x < (1u64 << 53) as f64).then_some(x as u64)
}

impl Room {
    fn write(&self) -> Map {
        let mut all = Map::default();
        all.set("panels", self.area.write());
        if let Some(id) = self.full {
            all.set("full", Value::Int(id as i64));
        }
        all
    }

    fn read(all: &Map) -> Result<Room> {
        let area = Area::read(all.get("panels"), 0)?;
        ensure!(area.shown() > 0, "a window has no panel");
        let full = whole(all, "full").filter(|f| area.panels().iter().any(|p| p.id == *f && !p.hidden));
        Ok(Room { area, full })
    }

    /// What is on screen, and where.
    pub fn place(&self, r: Rect) -> Placed {
        let panel = self.area.panels().into_iter().find(|p| Some(p.id) == self.full);
        panel.map_or_else(|| self.area.place(r), |p| (vec![(p.clone(), r)], vec![]))
    }
}

impl Spot {
    fn write(&self) -> Value {
        let mut all = Map::default();
        if let Some([x, y]) = self.at {
            all.set(
                "at",
                Value::List(vec![Value::Int(x.into()), Value::Int(y.into())].into()),
            );
        }
        let size = self.size.map(|s| Value::from(f64::from(s))).to_vec();
        all.set("size", Value::List(size.into()));
        all.set("maximized", self.maximized.into());
        Value::Map(all)
    }

    fn read(all: Option<&Map>) -> Spot {
        let Some(all) = all else { return Spot::default() };
        let two = |name| {
            let [x, y] = all.get(name)?.numbers::<2>()?;
            Some([x, y].map(|x| x.clamp(-1e6, 1e6)))
        };
        Spot {
            at: two("at").map(|a| a.map(|x| x as i32)),
            size: two("size").unwrap_or_default().map(|x| x as f32),
            maximized: is(all, "maximized"),
        }
    }

    /// The same, but on one of these screens: enough of its title bar to take hold of, and no larger than the screen. The
    /// first screen is where a window goes whose own is gone. `scale` is how many pixels a point has there.
    pub fn on(mut self, screens: &[(Rect, f32)]) -> Spot {
        let (Some([x, y]), Some(first)) = (self.at, screens.first()) else {
            return self;
        };
        let (x, y) = (x as f32, y as f32);
        let size = self.size;
        // room for the frame and the task bar
        let fits = |screen: &Rect, scale: f32| {
            let most = [screen.w / scale - 16.0, screen.h / scale - 80.0].map(|m| m.max(320.0));
            [size[0].min(most[0]), size[1].min(most[1])]
        };
        let reached = |(screen, scale): &&(Rect, f32)| {
            let bar = rect(x, y, fits(screen, *scale)[0] * scale, 32.0 * scale);
            let seen = screen.both(&bar);
            seen.w >= (100.0 * scale).min(bar.w * 0.5) && seen.h >= bar.h * 0.5
        };
        let found = screens.iter().find(reached);
        let (screen, scale) = found.unwrap_or(first);
        self.size = fits(screen, *scale);
        if found.is_none() {
            let spare = |from: f32, all: f32, size: f32| from + ((all - size * scale) / 2.0).max(0.0);
            self.at = Some([
                spare(screen.x, screen.w, self.size[0]) as i32,
                spare(screen.y, screen.h, self.size[1]) as i32,
            ]);
        }
        self
    }
}

impl Default for Layout {
    fn default() -> Layout {
        let mut all = Layout {
            spaces: vec![],
            now: 0,
            beside: vec![],
            main: Spot {
                size: [1440.0, 860.0],
                ..Spot::default()
            },
            tools: true,
            list: Map::default(),
            next: 1,
            windows: 0,
        };
        for name in FIRST {
            let room = all.first(name);
            all.spaces.push(Workspace {
                name: name.into(),
                room,
            });
        }
        all
    }
}

impl Layout {
    pub fn new_id(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    fn panel(&mut self, editor: Editor, hidden: bool) -> Panel {
        Panel {
            id: self.new_id(),
            editor,
            hidden,
            waits_for: None,
        }
    }

    /// How a workspace is at first.
    fn first(&mut self, name: &str) -> Room {
        let mut one = |editor, hidden| Area::One(self.panel(editor, hidden));
        let two = |wide, share, a, b| {
            Area::Two(Box::new(Two {
                wide,
                share,
                parts: [a, b],
            }))
        };
        let view = one(Editor::View, false);
        let below = two(
            true,
            0.6,
            one(Editor::Nodes, name != "Shading"),
            one(Editor::Python, true),
        );
        let settings = two(
            false,
            0.4,
            one(Editor::Steps, name != "Modeling"),
            one(Editor::Settings, false),
        );
        let side = two(false, 0.42, one(Editor::Objects, false), settings);
        Room {
            area: two(true, 0.77, two(false, 0.5, view, below), side),
            full: None,
        }
    }

    /// The panels of a window; 0 is the main one.
    pub fn room(&self, window: u32) -> Option<&Room> {
        match window {
            0 => Some(&self.spaces[self.now].room),
            _ => self.beside.iter().find(|b| b.number == window).map(|b| &b.room),
        }
    }

    pub fn room_mut(&mut self, window: u32) -> Option<&mut Room> {
        match window {
            0 => Some(&mut self.spaces[self.now].room),
            _ => self.beside.iter_mut().find(|b| b.number == window).map(|b| &mut b.room),
        }
    }

    pub fn windows(&self) -> impl Iterator<Item = u32> {
        std::iter::once(0).chain(self.beside.iter().map(|b| b.number))
    }

    /// The window a panel is in. Hidden ones and those of other workspaces are in none.
    pub fn window_of(&self, id: u64) -> Option<u32> {
        let has = |w: &u32| self.panels(*w).iter().any(|p| p.id == id);
        self.windows().find(has)
    }

    /// What a window shows, or would if none filled it.
    pub fn panels(&self, window: u32) -> Vec<&Panel> {
        let all = self.room(window).map(|r| r.area.panels()).unwrap_or_default();
        all.into_iter().filter(|p| !p.hidden).collect()
    }

    fn rooms(&mut self) -> impl Iterator<Item = &mut Room> {
        let spaces = self.spaces.iter_mut().map(|s| &mut s.room);
        spaces.chain(self.beside.iter_mut().map(|b| &mut b.room))
    }

    /// Every id that is still in use, also in other workspaces.
    pub fn has(&self, id: u64) -> bool {
        let spaces = self.spaces.iter().map(|s| &s.room);
        let mut rooms = spaces.chain(self.beside.iter().map(|b| &b.room));
        rooms.any(|r| r.area.panels().iter().any(|p| p.id == id))
    }

    /// Whether the main window shows this editor.
    pub fn shows(&self, editor: Editor) -> bool {
        self.panels(0).iter().any(|p| p.editor == editor)
    }

    /// Shows an editor in the main window, where it was last, or hides it. False when nothing else would be left.
    pub fn show(&mut self, editors: &[Editor], on: bool) -> bool {
        let is = |p: &Panel| editors.contains(&p.editor);
        let others = self.panels(0).iter().filter(|p| !is(p)).count();
        if !on && others == 0 {
            return false;
        }
        for editor in editors {
            if on == self.shows(*editor) {
                continue;
            }
            let id = self.new_id();
            let room = self.room_mut(0).expect("the main one");
            room.full = None;
            if !on {
                room.area.each(&mut |p| p.hidden |= p.editor == *editor);
            } else if let Some(p) = room.area.find(&|p| p.hidden && p.editor == *editor) {
                p.hidden = false;
                if p.waits_for.take().is_some() {
                    p.id = id; // the one it waits for stays in its window
                }
            } else {
                let new = Panel {
                    id,
                    editor: *editor,
                    hidden: false,
                    waits_for: None,
                };
                let (placed, _) = room.area.place(rect(0.0, 0.0, 1600.0, 900.0));
                let placed = placed.iter().filter(|(p, _)| room.area.splits(p.id, 0));
                let placed_settings = placed
                    .clone()
                    .find(|(p, _)| p.editor == Editor::Settings)
                    .map(|(p, _)| p);
                let largest = placed.max_by(|a, b| (a.1.w * a.1.h).total_cmp(&(b.1.w * b.1.h)));
                let Some((beside, _)) = largest else { return false };
                // steps and layers go with the settings of the one that is picked
                let is_list = matches!(editor, Editor::Steps | Editor::Layers);
                let beside = placed_settings.filter(|_| is_list).unwrap_or(beside);
                let (side, share) = match editor {
                    Editor::Steps | Editor::Layers => (Side::Top, 0.4),
                    Editor::Objects | Editor::Settings => (Side::Right, 0.25),
                    Editor::Render => (Side::Right, 0.5),
                    _ => (Side::Bottom, 0.5),
                };
                room.area.put(beside.id, side, share, new);
            }
        }
        true
    }

    pub fn turn_into(&mut self, id: u64, editor: Editor) {
        for room in self.rooms() {
            if let Some(p) = room.area.find(&|p| p.id == id) {
                p.editor = editor;
            }
        }
    }

    /// Two panels of this one: the new one shows the same, at this side. Gives its id. None when it was split too often.
    pub fn split(&mut self, id: u64, side: Side, share: f32) -> Option<u64> {
        let new = self.new_id();
        let window = self.window_of(id)?;
        let room = self.room_mut(window)?;
        if !room.area.splits(id, 0) {
            return None;
        }
        room.full = None;
        let old = room.area.find(&|p| p.id == id)?.clone();
        room.area.put(id, side, share, Panel { id: new, ..old });
        Some(new)
    }

    /// Takes a panel away. The last one of its kind keeps its place, so it comes back there. False when it is the only one in
    /// the main window; another window goes with its last panel.
    pub fn close(&mut self, id: u64) -> bool {
        let Some(window) = self.window_of(id) else { return false };
        let Some(room) = self.room_mut(window) else {
            return false;
        };
        if room.area.shown() < 2 {
            self.close_window(window);
            return window != 0;
        }
        room.full = None;
        let all = room.area.panels();
        let editor = all.iter().find(|p| p.id == id).map(|p| p.editor);
        let last = !all.iter().any(|p| p.id != id && Some(p.editor) == editor);
        match room.area.find(&|p| p.id == id) {
            Some(p) if last && window == 0 => p.hidden = true,
            _ => drop(room.area.take(id)),
        }
        true
    }

    /// Whether `id` can have the room of the other: only a border is between them, along all of both.
    pub fn joins(&self, id: u64, other: u64) -> bool {
        let Some(room) = self.window_of(id).and_then(|w| self.room(w)) else {
            return false;
        };
        let (_, borders) = room.area.place(rect(0.0, 0.0, 1e4, 1e4));
        let mut area = room.area.clone();
        borders.iter().any(|b| {
            let Some(two) = area.at(b.path) else { return false };
            let [a, b] = &two.parts;
            let only = |a: &Area, id| matches!(&a.panels().iter().filter(|p| !p.hidden).collect::<Vec<_>>()[..], [p] if p.id == id);
            only(a, id) && only(b, other) || only(a, other) && only(b, id)
        })
    }

    /// They change places, also from window to window.
    pub fn swap(&mut self, a: u64, b: u64) {
        let all: Vec<Panel> = self.rooms().flat_map(|r| r.area.panels()).cloned().collect();
        let find = |id| all.iter().find(|p| p.id == id);
        let (Some(one), Some(two)) = (find(a), find(b)) else {
            return;
        };
        for room in self.rooms() {
            room.area.each(&mut |p| {
                if p.id == a {
                    *p = two.clone();
                } else if p.id == b {
                    *p = one.clone();
                }
            });
            if [Some(a), Some(b)].contains(&room.full) {
                room.full = None;
            }
        }
        for id in [a, b] {
            if self.window_of(id) == Some(0) {
                self.forget_place(id);
            }
        }
    }

    /// Puts a panel at a side of another one, or in its place. False when that is not possible.
    pub fn dock(&mut self, id: u64, onto: u64, side: Side) -> Result<()> {
        if id == onto {
            return Ok(());
        }
        if side == Side::Middle {
            self.swap(id, onto);
            return Ok(());
        }
        ensure!(self.rooms().any(|r| r.area.splits(onto, 0)), FULL);
        let panel = self.pull(id).context(ONLY)?;
        for room in self.rooms() {
            if room.area.panels().iter().any(|p| p.id == onto) {
                room.full = None;
                room.area.put(onto, side, 0.5, panel.clone());
            }
        }
        if self.window_of(id) == Some(0) {
            self.forget_place(id);
        }
        Ok(())
    }

    /// Takes a panel out of its window to put it somewhere else. The main window keeps its last one.
    fn pull(&mut self, id: u64) -> Option<Panel> {
        let window = self.window_of(id)?;
        let room = self.room_mut(window)?;
        room.full = None;
        if room.area.shown() < 2 {
            if window == 0 {
                return None;
            }
            let panel = room.area.find(&|p| p.id == id)?.clone();
            self.beside.retain(|b| b.number != window);
            return Some(panel);
        }
        room.area.take(id)
    }

    /// Nobody waits for this panel any more.
    fn forget_place(&mut self, id: u64) {
        for room in self.rooms() {
            while let Some(waits) = room.area.find(&|p| p.waits_for == Some(id)).map(|p| p.id) {
                if room.area.take(waits).is_none() {
                    break;
                }
            }
        }
    }

    /// Gives a panel a window of its own, or a window with one like it. None when it is the only one in the main window.
    pub fn out(&mut self, id: u64, copy: bool, spot: Spot) -> Option<u32> {
        let from = self.window_of(id)?;
        let kept = self.new_id();
        let mut panel = self.room_mut(from)?.area.find(&|p| p.id == id)?.clone();
        if copy {
            panel.id = kept;
        } else {
            let room = self.room_mut(from)?;
            if room.area.shown() < 2 {
                return None; // it has a window of its own, or is all there is
            }
            room.full = None;
            if from == 0 {
                let place = room.area.find(&|p| p.id == id)?;
                *place = Panel {
                    id: kept,
                    editor: panel.editor,
                    hidden: true,
                    waits_for: Some(id),
                };
            } else {
                room.area.take(id);
            }
        }
        Some(self.new_window(panel, spot))
    }

    fn new_window(&mut self, panel: Panel, spot: Spot) -> u32 {
        self.windows += 1;
        self.beside.push(Beside {
            number: self.windows,
            spot,
            room: Room {
                area: Area::One(panel),
                full: None,
            },
        });
        self.windows
    }

    /// Shows an editor in a new window of its own.
    pub fn open(&mut self, editor: Editor, spot: Spot) -> u32 {
        let panel = self.panel(editor, false);
        self.new_window(panel, spot)
    }

    /// A window beside the main one goes: its panels go back to where they came from.
    pub fn close_window(&mut self, number: u32) {
        let Some(i) = self.beside.iter().position(|b| b.number == number) else {
            return;
        };
        for panel in self.beside.remove(i).room.area.panels() {
            for room in self.rooms() {
                if let Some(place) = room.area.find(&|p| p.waits_for == Some(panel.id)) {
                    *place = panel.clone();
                }
            }
        }
    }

    pub fn go(&mut self, name: &str) {
        if let Some(i) = self.spaces.iter().position(|s| s.name == name) {
            self.now = i;
        }
    }

    pub fn along(&mut self, on: bool) {
        let n = self.spaces.len();
        self.now = (self.now + if on { 1 } else { n - 1 }) % n;
    }

    /// A workspace like this one, and goes there. Says why not.
    pub fn add(&mut self, name: &str) -> Result<()> {
        let name = self.free_name(name, None)?;
        let mut room = self.spaces[self.now].room.clone();
        let mut new = vec![];
        for p in room.area.panels() {
            new.push((p.id, self.new_id()));
        }
        for (old, id) in new {
            if let Some(p) = room.area.find(&|p| p.id == old) {
                (p.id, p.waits_for) = (id, None);
            }
            if room.full == Some(old) {
                room.full = Some(id);
            }
        }
        self.now += 1;
        self.spaces.insert(self.now, Workspace { name, room });
        Ok(())
    }

    pub fn rename(&mut self, name: &str) -> Result<()> {
        ensure!(!self.is_first(), "Only a workspace you made can be renamed");
        self.spaces[self.now].name = self.free_name(name, Some(self.now))?;
        Ok(())
    }

    fn free_name(&self, name: &str, mine: Option<usize>) -> Result<String> {
        let name: String = name.trim().chars().take(40).collect();
        let name = name.trim_end();
        ensure!(!name.is_empty(), "A workspace needs a name");
        let taken = self
            .spaces
            .iter()
            .enumerate()
            .any(|(i, s)| Some(i) != mine && s.name == name);
        ensure!(!taken, "There is a workspace {name} already");
        Ok(name.into())
    }

    /// It came with Orrastra.
    pub fn is_first(&self) -> bool {
        FIRST.contains(&&*self.spaces[self.now].name)
    }

    pub fn shift(&mut self, right: bool) {
        let to = if right { self.now + 1 } else { self.now.wrapping_sub(1) };
        if to < self.spaces.len() {
            self.spaces.swap(self.now, to);
            self.now = to;
        }
    }

    pub fn delete(&mut self) -> Result<()> {
        ensure!(
            !self.is_first(),
            "This workspace came with Orrastra and stays. Reset Layout puts it back as it was"
        );
        self.spaces.remove(self.now);
        self.now = self.now.saturating_sub(1);
        Ok(())
    }

    pub fn reset(&mut self) {
        let name = self.spaces[self.now].name.clone();
        self.spaces[self.now].room = self.first(&name);
    }

    pub fn reset_all(&mut self) {
        self.beside.clear();
        let now = self.now;
        for i in 0..self.spaces.len() {
            self.now = i;
            if self.is_first() {
                self.reset();
            }
        }
        self.now = now;
    }

    /// As it is written in the file.
    pub fn write(&self) -> String {
        let mut all = Map::default();
        all.set("format", Value::Int(FORMAT));
        all.set("workspace", self.spaces[self.now].name.as_str().into());
        let spaces = self.spaces.iter().map(|s| {
            let mut one = s.room.write();
            one.set("name", s.name.as_str().into());
            Value::Map(one)
        });
        all.set("workspaces", Value::List(spaces.collect()));
        all.set("window", self.main.write());
        let beside = self.beside.iter().map(|b| {
            let mut one = b.room.write();
            one.set("window", b.spot.write());
            Value::Map(one)
        });
        all.set("windows", Value::List(beside.collect()));
        all.set("toolbar", self.tools.into());
        all.set("scene_list", Value::Map(self.list.clone()));
        Value::Map(all).write()
    }

    pub fn read(text: &str) -> Result<Layout> {
        let Value::Map(all) = Value::read(text)? else {
            bail!("it is not a layout")
        };
        match all.get("format").and_then(Value::number) {
            Some(x) if x == FORMAT as f64 => {}
            Some(x) if x > FORMAT as f64 => bail!("a newer Orrastra wrote it"),
            _ => bail!("it is not a layout"),
        }
        let list = |name| all.get(name).and_then(Value::list).unwrap_or_default().iter();
        let maps = |name| {
            list(name).map(|v| match v {
                Value::Map(m) => Ok(m),
                _ => bail!("a window is damaged"),
            })
        };
        let mut new = Layout {
            spaces: vec![],
            main: Spot::read(all.map("window")),
            tools: all.get("toolbar") != Some(&Value::Bool(false)),
            list: all.map("scene_list").cloned().unwrap_or_default(),
            ..Layout::default()
        };
        for one in maps("workspaces") {
            let one = one?;
            let name = one.text("name").context("a workspace has no name")?.to_string();
            let room = Room::read(one)?;
            new.spaces.push(Workspace { name, room });
        }
        for (i, one) in maps("windows").enumerate() {
            let one = one?;
            new.beside.push(Beside {
                number: i as u32 + 1,
                spot: Spot::read(one.map("window")),
                room: Room::read(one)?,
            });
        }
        let names: Vec<&str> = new.spaces.iter().map(|s| &*s.name).collect();
        ensure!(FIRST.iter().all(|f| names.contains(f)), "a workspace is missing");
        let mut ids: Vec<u64> = vec![];
        for room in new.rooms() {
            ids.extend(
                room.area
                    .panels()
                    .iter()
                    .flat_map(|p| [Some(p.id), p.waits_for])
                    .flatten(),
            );
        }
        new.windows = new.beside.len() as u32;
        new.next = ids.iter().max().map_or(1, |m| m + 1);
        let mut own: Vec<u64> = vec![];
        for room in new.rooms() {
            own.extend(room.area.panels().iter().map(|p| p.id));
        }
        own.sort_unstable();
        ensure!(own.windows(2).all(|w| w[0] != w[1]), "two panels have one id");
        new.go(all.text("workspace").map_or("", |t| t));
        Ok(new)
    }
}
