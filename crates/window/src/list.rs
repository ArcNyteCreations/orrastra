// SPDX-License-Identifier: GPL-3.0-or-later
//! The scene list: collections and objects in rows, with their switches. What is in the rows is worked out by a job
//! ([`Outliner`]); what a row says of itself is read from the scene as it is drawn, so an answer never waits for that job.

use std::collections::HashSet;
use std::sync::Arc;

use orrastra_core::{Ask, Editor, Filter, Outliner, Row, RowKind, Sort, command, hidden_by};
use orrastra_nodes::light::light_of;
use orrastra_scene::{COLORS, Map, Name, Value};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Button, Color, Face, Id, Item, Rect, TextField, Typed, Ui, rect, theme as t};

use crate::cameras::camera_of;
use crate::{Inside, Worked, names};

const LIST: &str = "scene list";
const STEP: f32 = 14.0; // how far a row is moved in for what it is in
const MARK: f32 = 22.0; // how wide a switch is
const WAIT: f64 = 0.6; // seconds until a closed row opens under what is dragged
const LIGHTS: &str =
    "Lights are kept in the scene, but can't be picked or changed yet. They come with the picture engine";

/// The switches of a row: how a command calls it, its icons when on and off, and its name.
const MARKS: [(&str, [&str; 2], &str); 5] = [
    ("include", ["checkbox_hlt", "checkbox_dehlt"], "Include"),
    (
        "selectable",
        ["restrict_select_off", "restrict_select_on"],
        "Selectable",
    ),
    ("view", ["hide_off", "hide_on"], "Show in View"),
    (
        "viewport",
        ["restrict_view_off", "restrict_view_on"],
        "Show in Viewports",
    ),
    (
        "render",
        ["restrict_render_off", "restrict_render_on"],
        "Show in Renders",
    ),
];

/// One row, whatever its number is by now.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    kind: RowKind,
    id: Name,
    inside: Name,
}

impl Spot {
    fn of(row: &Row) -> Spot {
        Spot {
            kind: row.kind,
            id: row.id.clone(),
            inside: row.inside.clone(),
        }
    }

    fn is(&self, row: &Row) -> bool {
        self.kind == row.kind && self.id == row.id && self.inside == row.inside
    }

    fn holds(&self) -> bool {
        matches!(self.kind, RowKind::Scene | RowKind::Collection)
    }

    fn row(&self) -> Id {
        Id::of((
            "row",
            self.holds(),
            self.kind == RowKind::Light,
            &*self.id,
            &*self.inside,
        ))
    }
}

/// Rows that are dragged.
struct Carry {
    objects: Vec<Name>,
    collections: Vec<Name>,
    /// The row under the hand, and the collection it came from.
    held: Spot,
    from: Name,
    what: String,
}

/// The one object whose row is dragged, for the panels beside the list.
pub(crate) struct Carrying {
    object: Name,
    /// When it was let go of outside the list.
    let_go: Option<f64>,
}

/// A dragged row, as a setting that takes an object sees it.
pub(crate) enum Carried {
    /// It could be put on it.
    Near,
    Over,
    /// It is let go of there.
    Here(Name),
}

/// Where what is dragged would go.
#[derive(Clone, Debug, PartialEq)]
enum Drop {
    Into(Name),
    /// In this collection, before this one, or last.
    Before(Name, Name),
    /// It goes along with this object from now on.
    Child(Name),
    /// In the collection it is in already: it lets go of its parent.
    Free,
    No(&'static str),
    /// Back where it was: a click that slipped.
    Stay,
}

/// Switches that are set by going over them with the button held.
struct Sweep {
    switch: &'static str,
    on: bool,
    children: bool,
    objects: Vec<Name>,
    collections: Vec<Name>,
    seen: HashSet<Id>,
    /// Makes all of it one step to undo.
    drag: u64,
}

/// What comes once a row is there.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Show,
    /// Asked for with a key, so there has to be an answer.
    Say,
    Rename,
}

pub struct List {
    worked: Worked<Outliner>,
    shown: Arc<Outliner>,
    filter: Filter,
    /// The version, which way of looking and which picks the rows were asked for, and the number that stands for these.
    asked: (u64, u64, Option<Arc<[Name]>>),
    looks: u64,
    /// Rows were opened or closed, and the file doesn't know yet.
    unkept: bool,
    number: u64,
    /// The scene the open rows belong to.
    opened: Option<u64>,
    pub area: Rect,
    renaming: Option<Spot>,
    /// Where the keys are, when a row was the last thing used.
    at: Option<Spot>,
    /// Where a run of rows begins, for Shift.
    from: Option<Spot>,
    wants: Option<(Name, Then)>,
    /// What is picked elsewhere is shown here.
    follows: bool,
    marks: [bool; MARKS.len()],
    /// The row the mouse went down on.
    held: Option<Spot>,
    carry: Option<Carry>,
    sweep: Option<Sweep>,
    /// Rows are opened, or closed, by going over their triangles.
    folds: Option<bool>,
    /// A box over rows was begun here, from the top of the list.
    boxed: Option<f32>,
    /// A closed row under what is dragged, and since when.
    over: Option<(Spot, f64)>,
    /// What the menu was opened for.
    menu: Option<Spot>,
    menu_at: Rect,
}

/// The collection that is being chosen: to link to it, or to move there.
#[derive(Default)]
pub struct Destination {
    links: bool,
    search: String,
    found: usize,
    at: Rect,
}

impl Default for List {
    fn default() -> List {
        List {
            worked: Worked::default(),
            shown: Arc::default(),
            filter: Filter::default(),
            asked: (0, 0, None),
            looks: 0,
            unkept: false,
            number: 0,
            opened: None,
            area: Rect::default(),
            renaming: None,
            at: None,
            from: None,
            wants: None,
            follows: true,
            marks: [true, false, true, false, true],
            held: None,
            carry: None,
            sweep: None,
            folds: None,
            boxed: None,
            over: None,
            menu: None,
            menu_at: Rect::default(),
        }
    }
}

const SORTS: [(&str, Sort); 3] = [("name", Sort::Name), ("kind", Sort::Kind), ("hand", Sort::ByHand)];

impl List {
    /// A new list that is sorted and has the switches as [`List::look`] said.
    pub fn like(look: &Map) -> List {
        let mut list = List::default();
        let sort = look.get("sort").and_then(Value::text);
        if let Some((_, sort)) = SORTS.into_iter().find(|(name, _)| Some(*name) == sort) {
            list.filter.sort = sort;
        }
        if let Some(on) = look.get("switches").and_then(Value::list) {
            list.marks = MARKS.map(|(switch, ..)| on.iter().any(|v| v.text() == Some(switch)));
        }
        list.follows = look.get("follows") != Some(&Value::Bool(false));
        list
    }

    fn look(&self) -> Map {
        let sort = SORTS.into_iter().find(|(_, sort)| *sort == self.filter.sort);
        let on = MARKS.iter().zip(self.marks).filter(|(_, on)| *on);
        let on: Vec<Value> = on.map(|((switch, ..), _)| (*switch).into()).collect();
        [
            ("sort".into(), sort.map_or("name", |s| s.0).into()),
            ("switches".into(), Value::List(on.into())),
            ("follows".into(), self.follows.into()),
        ]
        .into_iter()
        .collect()
    }
}

impl Inside {
    /// Something was picked elsewhere: node editors go there, and its row is shown in every list it was not picked in.
    pub fn show_picked(&mut self, ui: &mut Ui) {
        let over = self.here(ui).map(|h| h.0);
        self.follow_picked(over);
        self.in_each(ui, Editor::Objects, |all, _, _| all.show_active());
    }

    fn show_active(&mut self) {
        let Some(active) = self.now.active.clone() else { return };
        if self.list.at.as_ref().is_some_and(|at| at.id == active) {
            return;
        }
        self.list.at = None;
        self.list.from = None;
        if self.list.follows {
            self.reveal(active, Then::Show);
        }
    }

    /// Opens all an object is in, and shows its row as soon as it is there.
    fn reveal(&mut self, object: Name, then: Then) {
        let scene = self.now.scene.clone();
        let Some(one) = scene.objects().get(&object) else {
            return;
        };
        let sets: Vec<&str> = one.collections().collect();
        let closed = |c: &str| {
            let mut line = scene.collection_line(c);
            line.any(|(id, _)| self.list.filter.closed.contains(id))
        };
        // one row is enough of one that is in several collections
        if self.list.filter.closed.contains("") || !sets.is_empty() && sets.iter().all(|c| closed(c)) {
            let line = sets.first().into_iter().flat_map(|c| scene.collection_line(c));
            for (id, _) in line {
                self.open(RowKind::Collection, id, true);
            }
            self.open(RowKind::Scene, &"".into(), true);
        }
        for (parent, _) in scene.line(&object).into_iter().skip(1) {
            self.open(RowKind::Object, parent, true);
        }
        self.list.wants = Some((object, then));
    }

    /// Opens or closes a row.
    fn open(&mut self, kind: RowKind, id: &Name, open: bool) {
        let list = &mut self.list;
        let (all, add) = match kind {
            RowKind::Scene | RowKind::Collection => (&mut list.filter.closed, !open),
            _ => (&mut list.filter.opened, open),
        };
        if all.contains(id) != add {
            let all = Arc::make_mut(all);
            if add {
                all.insert(id.clone());
            } else {
                all.remove(id);
            }
            list.looks += 1;
            list.unkept = true;
        }
    }

    /// Tells the file which rows are open.
    fn keep_open(&self) {
        let all = |set: &HashSet<Name>| {
            let mut all: Vec<Name> = set.iter().cloned().collect();
            all.sort_unstable();
            names(&all)
        };
        let filter = &self.list.filter;
        let rows: Map = [
            ("open".into(), all(&filter.opened)),
            ("closed".into(), all(&filter.closed)),
        ]
        .into_iter()
        .collect();
        self.desk.keep(self.now.opened, "outliner", Value::Map(rows));
    }

    /// The rows that were open when the scene was saved.
    fn open_as_saved(&mut self) {
        let rows = match self.desk.kept(&self.now, "outliner") {
            Some(Value::Map(rows)) => rows,
            _ => Map::default(),
        };
        let scene = &self.now.scene;
        let set = |name: &str, known: &dyn Fn(&str) -> bool| -> Arc<HashSet<Name>> {
            let all = rows.get(name).and_then(Value::list).unwrap_or_default();
            let all = all.iter().filter_map(Value::text).filter(|id| known(id));
            Arc::new(all.map(Name::from).collect())
        };
        let opened = set("open", &|id| scene.objects().get(id).is_some());
        let closed = set("closed", &|id| id.is_empty() || scene.collections().get(id).is_some());
        self.list.filter.clear();
        (self.list.filter.opened, self.list.filter.closed) = (opened, closed);
        self.list.looks += 1;
        self.list.at = None;
        self.list.from = None;
    }

    /// Commands that are done in the list itself, or ask there for what they need. False for the others.
    pub fn list_does(&mut self, ui: &mut Ui, id: &str) -> bool {
        let active = self.now.collections.last().cloned();
        match (id, active) {
            // the form asks when the list is not there
            ("rename", _) if !self.now.picked.is_empty() => {
                let Some(active) = self.now.active.clone() else {
                    return false;
                };
                ui.again(0.0);
                return self.in_one(ui, Editor::Objects, |all, _| {
                    all.reveal(active, Then::Rename);
                    true
                });
            }
            ("rename_collection", Some(active)) => {
                return self.in_one(ui, Editor::Objects, |all, ui| {
                    let mut rows = all.list.shown.rows.iter();
                    let row = rows.find(|r| r.kind == RowKind::Collection && r.id == active);
                    let Some(spot) = row.map(Spot::of) else { return false };
                    all.begin_renaming(ui, spot);
                    true
                });
            }
            ("color_collections", Some(_)) => {
                let at = mouse_at(ui);
                ui.ids_of(0, |ui| ui.open(Id::of("collection color"), at));
            }
            ("isolate_collection", Some(active)) => self.isolate(&active, "view"),
            ("move_to_collection" | "link_to_collection", _) => {
                self.to = Destination {
                    links: id == "link_to_collection",
                    at: mouse_at(ui),
                    ..Destination::default()
                };
                // it lies over the window, whichever panel asked for it
                ui.ids_of(0, |ui| {
                    ui.open(Id::of("to collection"), self.to.at);
                    ui.begin_typing(Id::of("to collection field"), "", true);
                });
            }
            _ => return false,
        }
        true
    }

    fn isolate(&self, collection: &Name, switch: &str) {
        let args = [
            ("collection", Value::Text(collection.clone())),
            ("switch", switch.into()),
        ];
        self.desk.run("isolate_collection", args);
    }

    fn begin_renaming(&mut self, ui: &mut Ui, spot: Spot) {
        let label = self.label_of(&spot);
        ui.begin_typing(spot.row().and("name"), &label, true);
        self.list.renaming = Some(spot);
        ui.again(0.0);
    }

    fn label_of(&self, spot: &Spot) -> Name {
        let scene = &self.now.scene;
        match spot.kind {
            RowKind::Scene => "Scene".into(),
            RowKind::Collection => {
                let one = scene.collections().get(&spot.id);
                one.and_then(|c| c.label()).unwrap_or(&spot.id).clone()
            }
            RowKind::Light => spot.id.clone(),
            _ => scene.label(&spot.id).clone(),
        }
    }

    pub fn scene_list(&mut self, ui: &mut Ui, list: Rect) {
        if self.list.opened != Some(self.now.opened) {
            self.list.opened = Some(self.now.opened);
            self.open_as_saved();
        }
        ui.fill(list, t::PANEL, t::PANEL_RADIUS);
        let mut rest = list;
        self.list_head(ui, rest.top(40.0).shrink(6.0, 6.0));
        if self.list.filter.is_on() {
            let line = rest.top(20.0).shrink(14.0, 0.0);
            let text = format!("{} of {} fit", self.list.shown.fits, self.list.shown.of);
            ui.label(line, &text, Face::Plain, t::SMALL, t::AMBER);
        }
        rest.cut_bottom(4.0);
        self.list.area = rest;
        self.list_keys(ui);
        self.keep_list_up(ui);
        let label = format!("Objects, {}", self.now.scene.objects().len());
        ui.group(Id::of("list group"), Role::Tree, &label, rest, |ui| self.rows(ui, rest));
        self.list_menus(ui);
    }

    /// The search, what else is let through, and what can be done with collections.
    fn list_head(&mut self, ui: &mut Ui, mut head: Rect) {
        head.left(crate::panels::LEAD - 6.0);
        for (id, icon, tip) in [
            (
                "collection menu",
                "outliner_collection",
                "Collections\nMake them, sort things into them, show and hide them",
            ),
            (
                "filter menu",
                "filter",
                "Filter\nHow the list is sorted, what it shows, and which switches",
            ),
        ] {
            let r = head.cut_right(30.0).center(28.0, 28.0);
            let id = Id::of(id);
            let on = icon == "filter" && self.list.filter.is_on();
            if ui.tool(id, r, icon, tip, on, None) {
                self.list.menu_at = r;
                ui.open(id, r);
            }
        }
        head.cut_right(2.0);
        let how = TextField {
            label: "Search Objects",
            face: Face::Plain,
            lines: false,
            framed: true,
        };
        let typed = ui.text_field(Id::of("filter"), head, &self.list.filter.query, how);
        let query = match typed {
            Some(Typed::Now(text) | Typed::Done(text) | Typed::Enter(text)) => text,
            Some(Typed::Back(_)) => String::new(),
            None => return,
        };
        if query != self.list.filter.query {
            self.list.filter.query = query;
            self.list.looks += 1;
        }
    }

    /// Asks for the rows when something is new, and takes them when they are there.
    fn keep_list_up(&mut self, ui: &mut Ui) {
        let filter = &self.list.filter;
        let picked = filter.picked.then(|| self.now.picked.clone());
        let (version, looks, before) = &self.list.asked;
        let same = match (&picked, before) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if *version != self.now.version || *looks != self.list.looks || !same {
            if std::mem::take(&mut self.list.unkept) {
                self.keep_open();
            }
            self.list.asked = (self.now.version, self.list.looks, picked);
            self.list.number += 1;
        }
        let (state, filter) = (self.now.clone(), self.list.filter.clone());
        self.list
            .worked
            .keep_up(&self.desk, "Scene list", (self.list.number, 0, 0), move |old, job| {
                Outliner::of(&state, old, &filter, job)
            });
        let done = self.list.worked.is_done((self.list.number, 0, 0)); // before it is taken
        let shown = self.list.worked.get();
        if !Arc::ptr_eq(&shown, &self.list.shown) {
            self.desk.used(std::mem::replace(&mut self.list.shown, shown));
        }
        let Some((wanted, then)) = self.list.wants.clone() else {
            return;
        };
        let mut rows = self.list.shown.rows.iter();
        let row = rows.position(|r| r.kind.is_object() && r.id == wanted);
        if let Some(i) = row {
            self.scroll_to_row(ui, i);
            if then == Then::Rename {
                let spot = Spot::of(&self.list.shown.rows[i]);
                self.begin_renaming(ui, spot);
                self.list.wants = None;
                return;
            }
        }
        if !done {
            return; // it may stand elsewhere in a moment
        }
        self.list.wants = None;
        match (row, then) {
            (None, Then::Rename) => self.form = command("rename").map(|c| crate::Form::new(c, &self.now)),
            (None, Then::Say) => {
                let name = self.now.scene.label(&wanted);
                let text = format!("{name} is not in the list, because of the filter. Escape over the list clears it");
                self.desk.tell(&text, true);
            }
            _ => {}
        }
    }

    fn scroll_to_row(&self, ui: &mut Ui, i: usize) {
        let y = i as f32 * t::ROW;
        ui.scroll_to(Id::of(LIST), self.list.area, y, y + t::ROW);
    }

    /// Keys mean the list while the mouse is over it or F6 went to it, and nobody types or drags.
    fn list_keys(&mut self, ui: &mut Ui) {
        let here = self.here(ui).map(|h| h.0) == self.panel;
        if ui.focus.is_some() || ui.something_open() || self.drag.is_some() || !here || self.look.search {
            return;
        }
        if self.list.carry.is_some() && ui.key("Escape") {
            (self.list.carry, self.list.held) = (None, None);
            self.carrying = None;
            return;
        }
        if ui.key("Ctrl+F") {
            ui.focus = Some(Id::of("filter"));
            ui.again(0.0);
        }
        if self.list.filter.is_on() && ui.key("Escape") {
            self.list.filter.clear();
            self.list.looks += 1;
        }
        if ui.key("Num .") {
            match self.now.active.clone() {
                Some(active) => self.reveal(active, Then::Say),
                None => self.desk.tell("Nothing is picked", true),
            }
        }
        if ui.key("Shift+A") {
            self.open_all();
        }
        let shown = self.list.shown.clone();
        if self.list.filter.is_on() && ui.key("A") {
            let fits = shown.rows.iter().filter(|r| r.fits && r.kind.is_object());
            let mut seen = HashSet::new();
            let all: Vec<Name> = fits
                .map(|r| r.id.clone())
                .filter(|id| seen.insert(id.clone()))
                .collect();
            self.select(&all, "new");
        }
        if let Some(at) = self.list.at.clone().filter(|a| a.kind == RowKind::Collection) {
            for (keys, command) in [
                (["X", "Delete"], "delete_collection"),
                (["F2", "F2"], "rename_collection"),
            ] {
                if keys.into_iter().any(|k| ui.key(k)) {
                    if !self.now.collections.contains(&at.id) {
                        let one = names(std::slice::from_ref(&at.id));
                        self.desk.run("pick_collections", [("collections", one)]);
                    }
                    if command == "rename_collection" {
                        self.begin_renaming(ui, at.clone());
                    } else {
                        self.desk.run(command, []);
                    }
                }
            }
        }
        self.walk(ui, &shown.rows);
    }

    /// Up, Down, Left and Right.
    fn walk(&mut self, ui: &mut Ui, rows: &[Row]) {
        let mut went = None;
        for (key, way) in [("Up", 0), ("Down", 1), ("Left", 2), ("Right", 3)] {
            if ui.key(key) {
                went = Some((way, false));
            } else if way < 2 && ui.key(&format!("Shift+{key}")) {
                went = Some((way, true));
            }
        }
        let Some((way, more)) = went else { return };
        let now = match (&self.list.at, &self.now.active) {
            (Some(at), _) => rows.iter().position(|r| at.is(r)),
            (None, Some(active)) => rows.iter().position(|r| r.kind.is_object() && r.id == *active),
            _ => None,
        };
        let Some(now) = now else {
            if let Some(first) = rows.first() {
                self.use_row(first, false);
            }
            return;
        };
        let row = &rows[now];
        let to = match (way, row.open) {
            (0, _) => now.checked_sub(1),
            (2, Some(true)) => {
                self.open(row.kind, &row.id, false);
                None
            }
            (2, _) => rows[..now].iter().rposition(|r| r.depth < row.depth),
            (3, Some(false)) => {
                self.open(row.kind, &row.id, true);
                None
            }
            (3, None) => None,
            _ => Some(now + 1),
        };
        let Some(to) = to.filter(|to| *to < rows.len()) else {
            return;
        };
        self.use_row(&rows[to], more);
        self.scroll_to_row(ui, to);
    }

    /// Picks what a row stands for, as a click on it does.
    fn use_row(&mut self, row: &Row, more: bool) {
        self.list.at = Some(Spot::of(row));
        if !more {
            self.list.from = self.list.at.clone();
        }
        let one = std::slice::from_ref(&row.id);
        match row.kind {
            RowKind::Scene => self.desk.run("pick_collections", [("collections", names(&[]))]),
            RowKind::Collection => self.desk.run("pick_collections", [("collections", names(one))]),
            RowKind::Light => {}
            _ => self.select(one, if more { "more" } else { "new" }),
        }
    }

    /// Opens all rows, or closes them when all are open.
    fn open_all(&mut self) {
        let shown = self.list.shown.clone();
        let filter = &self.list.filter;
        let is_open = |(kind, id): (RowKind, &Name)| match kind {
            RowKind::Scene | RowKind::Collection => !filter.closed.contains(id),
            _ => filter.opened.contains(id),
        };
        let open = !shown.holders().all(is_open);
        // the scene itself stays open
        for (kind, id) in shown.holders().filter(|(kind, _)| open || *kind != RowKind::Scene) {
            self.open(kind, id, open);
        }
    }

    fn rows(&mut self, ui: &mut Ui, area: Rect) {
        let shown = self.list.shown.clone();
        let rows = &shown.rows;
        if rows.is_empty() && self.list.filter.is_on() || rows.len() == 1 && self.list.filter.is_on() {
            ui.centered(area, "Nothing fits the filter", Face::Plain, t::BODY, t::TEXT_OFF);
        }
        let high = rows.len() as f32 * t::ROW;
        let picked: HashSet<Name> = self.now.collections.iter().cloned().collect();
        let reach = self.reach();
        ui.scroll(Id::of(LIST), area, high, |ui, top| {
            let seen = ui.clipped();
            let row_at = |y: f32| ((y - top) / t::ROW).floor();
            let y_of = |i: usize| (i as f64 * f64::from(t::ROW) + f64::from(top)) as f32;
            let first = row_at(seen.y).max(0.0) as usize;
            let last = (row_at(seen.bottom()).max(0.0) as usize + 1).min(rows.len());
            for i in first..last {
                let r = rect(area.x + 4.0, y_of(i), area.w - 14.0, t::ROW);
                self.row(ui, r, i, rows, &picked, reach);
            }
            // the empty part under them
            let end = y_of(rows.len()).max(area.y);
            let empty = rect(area.x, end, area.w, (area.bottom() - end).max(0.0));
            let touch = ui.touch(Id::of("list ground"), empty);
            if touch.pressed && ui.held(Button::Left) {
                self.list.boxed = Some(ui.start[1] - top);
            }
            if touch.right {
                self.list.menu = None;
                self.list.menu_at = mouse_at(ui);
                ui.open(Id::of("list menu"), self.list.menu_at);
            }
            self.box_rows(ui, area, top, rows);
            self.carry_rows(ui, area, top, rows);
        });
        if !ui.held(Button::Left) {
            (self.list.held, self.list.sweep, self.list.folds) = (None, None, None);
        }
    }

    /// Where the switches begin, from the right.
    fn reach(&self) -> f32 {
        self.list.marks.iter().filter(|m| **m).count() as f32 * MARK + 4.0
    }

    fn row(&mut self, ui: &mut Ui, r: Rect, i: usize, rows: &[Row], picked: &HashSet<Name>, reach: f32) {
        let (row, spot) = (&rows[i], Spot::of(&rows[i]));
        let id = spot.row();
        let now = self.now.clone();
        let object = now.scene.objects().get(&row.id).filter(|_| row.kind.is_object());
        let collection = now
            .scene
            .collections()
            .get(&row.id)
            .filter(|_| row.kind == RowKind::Collection);
        let gone = object.is_none() && row.kind.is_object() || collection.is_none() && row.kind == RowKind::Collection;
        if gone {
            return; // the rows come a moment after the scene
        }
        let on = match row.kind {
            RowKind::Collection => picked.contains(&row.id),
            RowKind::Scene => picked.is_empty(),
            _ => object.is_some() && self.is_picked.contains(&row.id),
        };
        let active = match row.kind {
            RowKind::Scene => picked.is_empty(),
            RowKind::Collection => now.collections.last() == Some(&row.id),
            RowKind::Light => false,
            _ => now.active.as_ref() == Some(&row.id),
        };
        let mut inner = r;
        let marks = inner.cut_right(reach);
        inner.left((row.depth.min(12) as f32 * STEP).min(inner.w * 0.6));
        let fold = inner.left(16.0);
        if let Some(open) = row.open {
            self.fold(ui, fold, row, id, open);
        }
        let touch = ui.touch(id, r.both(&rect(r.x, r.y, r.w - reach, r.h)));
        if on && row.kind != RowKind::Scene {
            ui.fill(r, t::ROW_PICKED, t::RADIUS);
        } else if touch.hover {
            ui.fill(rect(r.x, r.y, r.w - reach, r.h), t::ROW_HOVER, t::RADIUS);
        }
        if on && object.is_some() {
            ui.fill(rect(r.x, r.y, 3.0, r.h), if active { t::VALUE } else { t::AMBER }, 1.0);
        }
        let shows = match (object, collection) {
            (Some(o), _) => now.scene.shows(&self.object_now(&row.id, o), "view"),
            (_, Some(_)) => now.scene.collection_line(&row.id).all(|(_, c)| c.lets("view")),
            _ => true,
        };
        self.switches(ui, marks, i, rows, id);
        let is_away = object.is_some_and(|o| o.unloaded().is_some());

        let icon = match row.kind {
            RowKind::Scene => "scene_data",
            RowKind::Collection => "outliner_collection",
            RowKind::Light => "outliner_ob_light",
            RowKind::Empty => "outliner_ob_empty",
            RowKind::Object if camera_of(&now.scene, &row.id).is_some() => "view_camera",
            RowKind::Object if object.is_some_and(|o| light_of(&now.scene, o).is_some()) => "outliner_ob_light",
            RowKind::Object => "outliner_ob_mesh",
        };
        let color = match () {
            () if !shows || !row.fits || is_away => t::TEXT_OFF,
            () if active => t::VALUE,
            () => t::TEXT,
        };
        let tag = collection.and_then(|c| tag(c.color()?));
        let tint = match () {
            () if tag.is_some() => tag.unwrap_or(color),
            () if on && object.is_some() => t::AMBER,
            () => color,
        };
        ui.icon(inner.left(20.0), icon, 16.0, tint);
        inner.left(4.0);
        if self.list.renaming.as_ref() == Some(&spot) {
            self.rename_row(ui, id.and("name"), inner.shrink(0.0, 1.0), &spot);
            return;
        }
        let label = self.label_of(&spot);
        let label = match is_away {
            true => format!("{label} (not loaded)").into(),
            false => label,
        };
        // the collection that new things go into
        let face = if active && object.is_none() {
            Face::Strong
        } else {
            Face::Plain
        };
        let note = match (object, collection) {
            (Some(o), _) => o.all().get("note"),
            (_, Some(c)) => c.all().get("note"),
            _ => now.scene.top("note").filter(|_| row.kind == RowKind::Scene),
        };
        let note = note.and_then(Value::text).filter(|n| !n.is_empty());
        // the switch that says so is among those that are not shown at first
        let locked = match (object, collection) {
            (Some(o), _) => now.scene.is_locked(o),
            (_, Some(_)) => !now.scene.collection_line(&row.id).all(|(_, c)| c.is("selectable")),
            _ => false,
        };
        let in_sight = MARKS.iter().zip(self.list.marks);
        let locked = locked
            && !in_sight
                .into_iter()
                .any(|((switch, ..), on)| *switch == "selectable" && on);
        // locks on its own numbers, that hold it against tools
        let held = object.map_or(vec![], |o| {
            let on = |id: &str| {
                let lock = o.setting(id).and_then(Value::list);
                lock.is_some_and(|all| all.contains(&Value::Bool(true)))
            };
            let all = [
                ("lock_location", "location"),
                ("lock_rotation", "rotation"),
                ("lock_scale", "scale"),
            ];
            all.into_iter().filter(|(id, _)| on(id)).map(|(_, name)| name).collect()
        });
        // a long name is cut before the marks behind it, not under them
        let marks = 18.0 * (f32::from(note.is_some()) + f32::from(locked) + f32::from(!held.is_empty()));
        let gap = if marks > 0.0 { 4.0 } else { 0.0 };
        let room = rect(inner.x, inner.y, (inner.w - marks - gap).max(0.0), inner.h);
        let w = ui.label(room, &label, face, t::BODY, color);
        let mut after = inner.x + w.min(room.w) + 4.0;
        if let Some(note) = note {
            let mark = rect(after, inner.y, 18.0, inner.h);
            ui.icon(mark, "info", 14.0, t::TEXT_FAINT);
            ui.tip(id.and("note"), mark, ui.over(mark), note);
            after += 18.0;
        }
        if locked {
            let mark = rect(after, inner.y, 18.0, inner.h);
            ui.icon(mark, "locked", 14.0, t::TEXT_FAINT);
            let own = match (object, collection) {
                (Some(o), _) => !o.is("selectable"),
                (_, Some(c)) => !c.is("selectable"),
                _ => false,
            };
            let how = if own {
                "Right-click: Unlock"
            } else {
                "A collection around it is locked"
            };
            let about = format!("Locked: clicks in the view go through it, and Delete leaves it\n{how}");
            ui.tip(id.and("locked"), mark, ui.over(mark), &about);
            ui.say(
                id.and("is locked"),
                Role::Label,
                &format!("Locked, {label}"),
                mark,
                |_| (),
            );
            after += 18.0;
        }
        if !held.is_empty() {
            let mark = rect(after, inner.y, 18.0, inner.h);
            ui.icon(mark, "pinned", 14.0, t::AMBER);
            let what = held.join(", ");
            let about = format!("Held in place\nIts {what} is locked, all or in part. Locks are in the settings");
            ui.tip(id.and("held"), mark, ui.over(mark), &about);
            ui.say(
                id.and("held"),
                Role::Label,
                &format!("Locked {what}, {label}"),
                mark,
                |_| (),
            );
        }
        ui.say(id, Role::TreeItem, &label, r, |n| {
            n.set_selected(on);
            n.set_level(row.depth as usize + 1);
            if let Some(open) = row.open {
                n.set_expanded(open);
            }
            n.add_action(Action::Click);
        });
        let here = row.kind != RowKind::Object || self.shows(self.look.at)(&row.id);
        let left_out = (!here).then_some("The view shows only some objects, and not this one: / shows all again");
        if touch.hover && !shows {
            let mut why: Vec<String> = hidden_by(&now.scene, self.time(), &row.id)
                .iter()
                .map(|h| h.to_string())
                .collect();
            if collection.is_some() {
                let mut line = now.scene.collection_line(&row.id).filter(|(_, c)| !c.lets("view"));
                let by = line.next().map(|(by, c)| c.label().unwrap_or(by));
                why = vec![format!("Not seen: {} is off", by.map_or("it", |by| by))];
            }
            why.extend(left_out.map(str::to_owned));
            ui.tip(id, r, true, &format!("{label}\n{}", why.join("\n")));
        } else if touch.hover && row.kind == RowKind::Object {
            let told = self.told.get();
            let wrong = object.and_then(|o| told.wrong.get(o.node()?));
            let why = hidden_by(&now.scene, self.time(), &row.id);
            let why = why.first().map(|h| h.to_string()).or(left_out.map(str::to_owned));
            let why = why.or_else(|| wrong.map(|(_, why)| why.clone()));
            if let Some(why) = why {
                ui.tip(id, r, true, &format!("{label}\n{why}"));
            }
        }
        if touch.hover && row.kind == RowKind::Light {
            ui.tip(id, r, true, &format!("{label}\n{LIGHTS}"));
        }
        self.touched(ui, touch, spot, i, rows);
    }

    /// What the mouse did to a row.
    fn touched(&mut self, ui: &mut Ui, touch: orrastra_ui::Touch, spot: Spot, i: usize, rows: &[Row]) {
        let row = &rows[i];
        if touch.pressed && ui.held(Button::Left) {
            self.list.held = Some(spot.clone());
        }
        if row.kind == RowKind::Light {
            if touch.clicked || touch.right {
                self.desk.note(LIGHTS);
            }
            return;
        }
        let one = std::slice::from_ref(&row.id);
        let (shift, ctrl) = (ui.input.shift, ui.input.ctrl);
        if touch.right {
            if row.kind.is_object() && !self.is_picked.contains(&row.id) {
                self.list.at = Some(spot.clone());
                self.select(one, "new");
            } else if spot.holds() && !self.now.collections.contains(&row.id) {
                self.use_row(row, false);
            }
            self.list.menu = Some(spot);
            self.list.menu_at = mouse_at(ui);
            ui.open(Id::of("list menu"), self.list.menu_at);
            return;
        }
        if self.list.carry.is_some() || self.list.renaming.is_some() {
            return;
        }
        if touch.double && !shift && !ctrl && row.kind != RowKind::Scene {
            self.begin_renaming(ui, spot);
            return;
        }
        if !touch.clicked {
            return;
        }
        if spot.holds() {
            if ctrl && row.kind == RowKind::Collection {
                let mut all: Vec<Name> = self.now.collections.to_vec();
                all.retain(|c| *c != row.id);
                if all.len() == self.now.collections.len() {
                    all.push(row.id.clone());
                }
                self.list.at = Some(spot);
                self.desk.run("pick_collections", [("collections", names(&all))]);
            } else if shift && let Some(from) = self.run_start(rows) {
                let (a, b) = (from.min(i), from.max(i));
                let run = rows[a..=b].iter().filter(|r| r.kind == RowKind::Collection);
                let run: Vec<Name> = run.map(|r| r.id.clone()).filter(|id| *id != row.id).collect();
                let all: Vec<Name> = run.into_iter().chain([row.id.clone()]).collect();
                self.desk.run("pick_collections", [("collections", names(&all))]);
            } else {
                self.use_row(row, false);
            }
            return;
        }
        if shift {
            let from = self.run_start(rows).unwrap_or(i);
            self.list.at = Some(spot);
            let (a, b) = (from.min(i), from.max(i));
            let mut seen = HashSet::new();
            let run = rows[a..=b].iter().filter(|r| r.kind.is_object() && r.fits);
            let mut run: Vec<Name> = run.map(|r| r.id.clone()).filter(|id| seen.insert(id.clone())).collect();
            if i < from {
                run.reverse(); // the last is the active one
            }
            self.select(&run, if ctrl { "more" } else { "new" });
            return;
        }
        self.list.at = Some(spot.clone());
        self.list.from = Some(spot);
        self.select(one, if ctrl { "toggle" } else { "new" });
    }

    /// The row a run with Shift begins at.
    fn run_start(&self, rows: &[Row]) -> Option<usize> {
        let from = self.list.from.as_ref().and_then(|f| rows.iter().position(|r| f.is(r)));
        let active = self.now.active.as_ref();
        from.or_else(|| rows.iter().position(|r| r.kind.is_object() && Some(&r.id) == active))
    }

    fn rename_row(&mut self, ui: &mut Ui, id: Id, r: Rect, spot: &Spot) {
        let how = TextField {
            label: "Name",
            face: Face::Plain,
            lines: false,
            framed: true,
        };
        let label = self.label_of(spot);
        match ui.text_field(id, r, &label, how) {
            Some(Typed::Done(text) | Typed::Enter(text)) => {
                self.list.renaming = None;
                if *text == *label {
                    return;
                }
                let (command, input) = match spot.holds() {
                    true => ("rename_collection", "collections"),
                    false => ("rename", "objects"),
                };
                let one = names(std::slice::from_ref(&spot.id));
                self.desk.run(command, [(input, one), ("label", text.as_str().into())]);
            }
            Some(Typed::Back(_)) => self.list.renaming = None,
            _ => {}
        }
    }

    fn fold(&mut self, ui: &mut Ui, r: Rect, row: &Row, id: Id, open: bool) {
        let me = id.and("fold");
        let touch = ui.touch(me, r);
        let icon = if open { "tria_down" } else { "tria_right" };
        ui.icon(r, icon, 12.0, if touch.hover { t::VALUE } else { t::TEXT_FAINT });
        ui.tip(me, r, touch.hover, "Open or close\nShift: with all in it");
        if self.list.filter.is_on() {
            return; // what fits is always in sight
        }
        let began = touch.pressed && ui.held(Button::Left);
        if began {
            self.list.folds = Some(!open);
            if ui.input.shift {
                let shown = self.list.shown.clone();
                for (kind, id) in shown.holders_in(row.kind, &row.id) {
                    self.open(kind, id, !open);
                }
            }
        }
        let went = ui.moved()[1] != 0.0 && ui.mouse().is_some_and(|m| (r.y..r.bottom()).contains(&m[1]));
        if let Some(to) = self.list.folds.filter(|_| began || went) {
            self.open(row.kind, &row.id, to);
        }
    }

    /// The switches at the right of a row.
    fn switches(&mut self, ui: &mut Ui, mut r: Rect, i: usize, rows: &[Row], id: Id) {
        let row = &rows[i];
        let now = self.now.clone();
        let object = now.scene.objects().get(&row.id).filter(|_| row.kind.is_object());
        let collection = now.scene.collections().get(&row.id);
        let collection = collection.filter(|_| row.kind == RowKind::Collection);
        if object.is_none() && collection.is_none() {
            return;
        }
        r.cut_right(4.0);
        let shown = self.list.marks;
        for ((switch, icons, name), _) in MARKS.into_iter().zip(shown).filter(|(_, on)| *on) {
            let at = r.left(MARK);
            if switch == "include" && object.is_some() {
                continue;
            }
            let object = object.map(|o| self.object_now(&row.id, o));
            let object = object.as_ref();
            let on = match (object, collection) {
                (Some(o), _) => o.is(switch),
                (_, Some(c)) => c.is(switch),
                _ => true,
            };
            // it is on, and something around it is not
            let counts = match (object, collection) {
                (Some(o), _) => now.scene.shows(o, if switch == "viewport" { "view" } else { switch }),
                _ => {
                    let mut line = now.scene.collection_line(&row.id);
                    line.all(|(_, c)| c.is("include") && c.is(switch))
                }
            };
            let me = id.and(switch);
            let touch = ui.touch(me, at);
            let color = match () {
                () if touch.hover => t::VALUE,
                () if !on => t::TEXT_OFF,
                () if !counts => t::TEXT_OFF.thin(0.5),
                () => t::TEXT_FAINT,
            };
            ui.icon(at, icons[usize::from(!on)], 16.0, color);
            let solo = collection.is_some() && !matches!(switch, "include" | "selectable");
            if touch.hover {
                ui.tip(me, at, true, &self.about(switch, name, solo));
            }
            let label = format!("{name}, {}", self.label_of(&Spot::of(row)));
            ui.say(me, Role::Button, &label, at, |n| {
                n.add_action(Action::Click);
                n.set_toggled(if on {
                    orrastra_ui::accesskit::Toggled::True
                } else {
                    orrastra_ui::accesskit::Toggled::False
                });
            });
            let began = touch.pressed && ui.held(Button::Left);
            let aloud = touch.clicked && self.list.sweep.is_none() && !ui.held(Button::Left) && !touch.down;
            if (began || aloud) && ui.input.ctrl && solo {
                self.isolate(&row.id, switch);
            } else if began || aloud {
                ui.drag += 1;
                self.list.sweep = Some(Sweep {
                    switch,
                    on: !on,
                    children: ui.input.shift,
                    objects: vec![],
                    collections: vec![],
                    seen: HashSet::new(),
                    drag: (1 << 61) + ui.drag,
                });
                self.sweep(row, id);
            }
        }
        let over = ui.mouse().is_some_and(|m| (r.y..r.bottom()).contains(&m[1]));
        if over && ui.held(Button::Left) {
            self.sweep(row, id);
        }
    }

    /// What a switch does, the key that does the same, and what Shift and Ctrl add.
    fn about(&self, switch: &str, name: &str, solo: bool) -> String {
        let what = match switch {
            "include" => "Off: nothing in it is worked out, seen or rendered",
            "selectable" => "Off: it is locked. Clicks in the view go through it, and Delete leaves it",
            "view" => "Hide for a while: H. Alt+H shows all again",
            "viewport" => "Off: never seen in the view. Alt+H leaves it so",
            _ => "Off: not in final renders",
        };
        let solo = if solo { ". Ctrl: only this collection" } else { "" };
        format!("{name}\n{what}\nAll that is picked goes along. Shift: with all in it{solo}")
    }

    /// Sets the switch that is being gone over on one more row, and on all that is picked with it.
    fn sweep(&mut self, row: &Row, id: Id) {
        let (is_picked, collections) = (&self.is_picked, &self.now.collections);
        let Some(sweep) = &mut self.list.sweep else { return };
        if !sweep.seen.insert(id) || sweep.switch == "include" && row.kind != RowKind::Collection {
            return;
        }
        let (all, picked): (_, &[Name]) = match row.kind {
            RowKind::Collection if collections.contains(&row.id) => (&mut sweep.collections, collections),
            RowKind::Collection => (&mut sweep.collections, &[]),
            RowKind::Object | RowKind::Empty if is_picked.contains(&row.id) => (&mut sweep.objects, &self.now.picked),
            RowKind::Object | RowKind::Empty => (&mut sweep.objects, &[]),
            _ => return,
        };
        all.push(row.id.clone());
        all.extend(picked.iter().cloned());
        let args = [
            ("objects", names(&sweep.objects)),
            ("collections", names(&sweep.collections)),
            ("switch", sweep.switch.into()),
            ("on", sweep.on.into()),
            ("children", sweep.children.into()),
        ];
        self.desk.ask(Ask {
            id: "set_switch".into(),
            args: args.into_iter().map(|(n, v)| (n.into(), v)).collect(),
            drag: Some(sweep.drag),
        });
    }

    /// Goes on when the mouse is at the edge of the list with something in hand.
    fn scroll_along(&self, ui: &mut Ui, area: Rect, top: f32) {
        let Some([_, y]) = ui.mouse() else { return };
        let now = area.y - top;
        let step = match () {
            () if y < area.y + 18.0 => -10.0,
            () if y > area.bottom() - 18.0 => 10.0,
            () => return,
        };
        let to = if step < 0.0 { now + step } else { now + step + area.h };
        ui.scroll_to(Id::of(LIST), area, to, to);
        ui.again(0.016);
    }

    /// A box drawn from the empty part picks the rows it touches; a click there picks nothing.
    fn box_rows(&mut self, ui: &mut Ui, area: Rect, top: f32, rows: &[Row]) {
        let Some(start) = self.list.boxed else { return };
        let Some(mouse) = ui.mouse() else { return };
        let (a, b) = (start.min(mouse[1] - top), start.max(mouse[1] - top));
        let [x, _] = ui.start;
        let went = b - a > self.look.navigation.drags;
        if went {
            let r = rect(x.min(mouse[0]), a + top, (x - mouse[0]).abs().max(1.0), b - a);
            ui.framed(r, t::TEXT.thin(0.08), t::TEXT.thin(0.7), 0.0);
        }
        if ui.held(Button::Left) {
            if went {
                self.scroll_along(ui, area, top);
            }
            return;
        }
        self.list.boxed = None;
        let how = match (ui.input.shift, ui.input.ctrl) {
            (true, _) => "more",
            (_, true) => "toggle",
            _ => "new",
        };
        if !went && how != "new" {
            return;
        }
        let (first, last) = ((a / t::ROW).max(0.0) as usize, (b / t::ROW).max(0.0) as usize + 1);
        let run = if went {
            first.min(rows.len())..last.min(rows.len())
        } else {
            0..0
        };
        let mut seen = HashSet::new();
        let all = rows[run].iter().filter(|r| r.kind.is_object() && r.fits);
        let all: Vec<Name> = all.map(|r| r.id.clone()).filter(|id| seen.insert(id.clone())).collect();
        self.select(&all, how);
    }

    /// The one object whose row is dragged, for a setting at `r` that takes an object. Panels are drawn in any order: the list may have
    /// seen in this very picture that it was let go of, or come later.
    pub(crate) fn carried_onto(&mut self, ui: &Ui, r: Rect) -> Option<Carried> {
        let Carrying { object, let_go } = self.carrying.as_ref()?;
        let (here, held) = (ui.over(r), ui.held(Button::Left));
        if held {
            return Some(if here { Carried::Over } else { Carried::Near });
        }
        let now = let_go.is_none_or(|time| time == ui.input.time);
        let object = object.clone();
        if here || !now {
            self.carrying = None;
        }
        (here && now).then_some(Carried::Here(object))
    }

    /// Takes rows along with the mouse, and puts them where it lets go.
    fn carry_rows(&mut self, ui: &mut Ui, area: Rect, top: f32, rows: &[Row]) {
        let Some(mouse) = ui.mouse() else { return };
        if self.list.carry.is_none()
            && let Some(held) = self.list.held.clone().filter(|_| ui.held(Button::Left))
            && self.list.renaming.is_none()
            && (mouse[0] - ui.start[0]).hypot(mouse[1] - ui.start[1]) > self.look.navigation.drags
        {
            self.list.carry = self.take(&held);
        }
        let Some(carry) = &self.list.carry else { return };
        ui.asks.cursor = orrastra_ui::Cursor::Grab;
        self.carrying = match (&carry.objects[..], carry.collections.is_empty()) {
            ([one], true) if !ui.over(area) => Some(Carrying {
                object: one.clone(),
                let_go: (!ui.held(Button::Left)).then_some(ui.input.time),
            }),
            _ => None,
        };
        let links = ui.input.ctrl && !carry.objects.is_empty();
        let i = ((mouse[1] - top) / t::ROW).floor().max(0.0) as usize;
        let part = (mouse[1] - top) / t::ROW - i as f32;
        let to = if ui.over(area) {
            Some(self.drop_at(carry, rows, i, part, links))
        } else {
            None
        };
        if ui.held(Button::Left) {
            let named = |id: &Name| match id.is_empty() {
                true => "the scene".to_owned(),
                false => {
                    let one = self.now.scene.collections().get(id);
                    one.and_then(|c| c.label()).unwrap_or(id).to_string()
                }
            };
            let text = match &to {
                None => format!("{}: drop it on a collection, or a setting for an object", carry.what),
                Some(Drop::No(why)) => (*why).to_owned(),
                Some(Drop::Stay) => carry.what.clone(),
                Some(Drop::Child(to)) => {
                    let to = self.now.scene.label(to);
                    match ui.input.alt {
                        true => format!("{}: goes along with {to}, its numbers from there", carry.what),
                        false => format!("{}: goes along with {to}", carry.what),
                    }
                }
                Some(Drop::Free) => format!("{}: no longer goes along with anything", carry.what),
                Some(Drop::Into(to)) if links => format!("{}: also into {}", carry.what, named(to)),
                Some(Drop::Into(to)) => format!("{}: into {}", carry.what, named(to)),
                Some(Drop::Before(to, _)) => format!("{}: here, in {}", carry.what, named(to)),
            };
            let line = |i: usize| rect(area.x + 4.0, top + i as f32 * t::ROW, area.w - 14.0, t::ROW);
            match &to {
                Some(Drop::Into(id)) => {
                    let row = rows
                        .iter()
                        .position(|r| r.id == *id && !r.kind.is_object() && r.kind != RowKind::Light);
                    if let Some(i) = row {
                        ui.framed(line(i), t::AMBER.thin(0.15), t::AMBER, t::RADIUS);
                    }
                }
                Some(Drop::Child(_)) => ui.framed(line(i), t::AMBER.thin(0.15), t::AMBER, t::RADIUS),
                Some(Drop::Before(..)) => {
                    let at = line(i + usize::from(part > 0.5));
                    ui.fill(rect(at.x, at.y - 1.0, at.w, 2.0), t::AMBER, 1.0);
                }
                _ => {}
            }
            let w = (ui.width(&text, Face::Plain, t::SMALL) + 16.0).min(area.w - 8.0);
            let x = (mouse[0] + 14.0).min(area.right() - w - 4.0).max(area.x + 4.0);
            let y = (mouse[1] + 16.0).min(area.bottom() - 26.0);
            ui.framed(rect(x, y, w, 24.0), t::APP, t::EDGE, t::RADIUS);
            ui.label(rect(x + 8.0, y, w - 16.0, 24.0), &text, Face::Plain, t::SMALL, t::TEXT);
            self.scroll_along(ui, area, top);
            // a closed row opens when it is waited over
            let closed = rows
                .get(i)
                .filter(|r| r.open == Some(false) && to.is_some())
                .map(Spot::of);
            let since = self.list.over.take().filter(|(o, _)| Some(o) == closed.as_ref());
            if let Some(closed) = closed {
                let since = since.map_or(ui.input.time, |s| s.1);
                if ui.input.time - since > WAIT {
                    self.open(closed.kind, &closed.id, true);
                } else {
                    self.list.over = Some((closed, since));
                    ui.again(0.1);
                }
            }
            return;
        }
        self.list.over = None;
        let Some(carry) = self.list.carry.take() else { return };
        self.put_down(&carry, to, links, ui.input.alt);
    }

    /// What goes along when this row is dragged: all that is picked, if it is.
    fn take(&self, held: &Spot) -> Option<Carry> {
        let label = self.label_of(held);
        let (mut objects, mut collections) = (vec![], vec![]);
        match held.kind {
            RowKind::Collection if self.now.collections.contains(&held.id) => {
                collections = self.now.collections.to_vec();
            }
            RowKind::Collection => collections.push(held.id.clone()),
            RowKind::Object | RowKind::Empty if self.is_picked.contains(&held.id) => objects = self.now.picked.to_vec(),
            RowKind::Object | RowKind::Empty => objects.push(held.id.clone()),
            _ => return None,
        }
        // what hangs on another of them comes along with it
        let all = std::mem::take(&mut objects);
        objects = all.iter().filter(|id| !self.is_below(id, &all)).cloned().collect();
        let more = objects.len() + collections.len() - 1;
        let what = if more > 0 {
            format!("{label} and {more} more")
        } else {
            label.to_string()
        };
        Some(Carry {
            objects,
            collections,
            held: held.clone(),
            from: held.inside.clone(),
            what,
        })
    }

    fn drop_at(&self, carry: &Carry, rows: &[Row], i: usize, part: f32, links: bool) -> Drop {
        let Some(row) = rows.get(i) else {
            // under all rows is the scene itself
            return match carry.from.is_empty() && !links && carry.objects.iter().any(|id| self.has_parent(id)) {
                true => Drop::Free,
                false => Drop::Into("".into()),
            };
        };
        let carried = |r: &Row| r.kind.is_object() && carry.objects.contains(&r.id);
        let by_hand = self.list.filter.sort == Sort::ByHand && !links;
        if carry.held.is(row) || carried(row) && !by_hand {
            return Drop::Stay;
        }
        // the next one in the same place, to stand after this one
        let next = |same: &dyn Fn(&Row) -> bool| {
            let mut after = rows[i + 1..].iter().take_while(|r| r.depth >= row.depth);
            after.find(|r| r.depth == row.depth && same(r)).map(|r| r.id.clone())
        };
        if !carry.collections.is_empty() {
            let into = match row.kind {
                RowKind::Collection => &row.id,
                _ => &row.inside,
            };
            let beside = row.kind == RowKind::Collection && !(0.25..=0.75).contains(&part);
            let around = if beside { &row.inside } else { into };
            let mut line = self.now.scene.collection_line(around);
            if line.any(|(id, _)| carry.collections.contains(id)) {
                return Drop::No("A collection can't go into itself");
            }
            return match () {
                () if !beside => Drop::Into(into.clone()),
                () if part < 0.5 => Drop::Before(row.inside.clone(), row.id.clone()),
                () => {
                    let next = next(&|r| r.kind == RowKind::Collection);
                    Drop::Before(row.inside.clone(), next.unwrap_or_default())
                }
            };
        }
        let into = match row.kind {
            RowKind::Scene | RowKind::Light => "".into(),
            RowKind::Collection => row.id.clone(),
            // between two rows is a place in line, on a row is that object
            _ if !links && !carried(row) && (!by_hand || (0.25..=0.75).contains(&part)) => {
                return match self.is_below(&row.id, &carry.objects) {
                    true => Drop::No("An object can't go along with its own child"),
                    false => Drop::Child(row.id.clone()),
                };
            }
            _ if by_hand => {
                let before = match part < 0.5 && !carried(row) {
                    true => Some(row.id.clone()),
                    false => next(&|r| r.kind.is_object() && r.inside == row.inside && !carried(r)),
                };
                return Drop::Before(row.inside.clone(), before.unwrap_or_default());
            }
            _ => row.inside.clone(),
        };
        if links && into.is_empty() {
            return Drop::No("Everything is in the scene already");
        }
        if !links && into == carry.from && carry.objects.iter().any(|id| self.has_parent(id)) {
            return Drop::Free;
        }
        Drop::Into(into)
    }

    fn has_parent(&self, id: &Name) -> bool {
        let object = self.now.scene.objects().get(id);
        object.is_some_and(|o| o.parent().is_some())
    }

    /// Whether this object goes along with one of these, however many steps up.
    pub(crate) fn is_below(&self, id: &Name, tops: &[Name]) -> bool {
        let objects = self.now.scene.objects();
        let up = |id: &Name| objects.get(id).and_then(|o| o.parent().cloned());
        std::iter::successors(up(id), up)
            .take(10_000)
            .any(|id| tops.contains(&id))
    }

    fn put_down(&mut self, carry: &Carry, to: Option<Drop>, links: bool, jumps: bool) {
        let (into, before) = match to {
            None | Some(Drop::Stay) => return,
            Some(Drop::No(why)) => {
                self.desk.tell(why, true);
                return;
            }
            Some(Drop::Child(parent)) => {
                let how = if jumps { "parent_without_inverse" } else { "parent" };
                let args = [("objects", names(&carry.objects)), ("to", Value::Text(parent.clone()))];
                self.desk.run(how, args);
                self.open(RowKind::Object, &parent, true);
                return;
            }
            Some(Drop::Free) => {
                self.desk.run("clear_parent", [("objects", names(&carry.objects))]);
                return;
            }
            Some(Drop::Into(into)) => (into, None),
            Some(Drop::Before(into, before)) => (into, Some(before)),
        };
        self.open(RowKind::Collection, &into, true);
        if !carry.collections.is_empty() {
            // dropped on the one it is in: it stays where it is
            let parent = |id: &Name| {
                let one = self.now.scene.collections().get(id);
                one.and_then(|c| c.parent().cloned()).unwrap_or_default()
            };
            if before.is_none() && carry.collections.iter().all(|c| parent(c) == into) {
                return;
            }
            let args = [
                ("collections", names(&carry.collections)),
                ("inside", Value::Text(into)),
                ("above", Value::Text(before.unwrap_or_default())),
            ];
            self.desk.run("move_collections", args);
            return;
        }
        let (objects, into) = (names(&carry.objects), Value::Text(into));
        if links {
            self.desk
                .run("link_to_collection", [("objects", objects), ("collection", into)]);
            return;
        }
        let same = into.text() == Some(&*carry.from);
        match before {
            Some(before) if same => {
                let args = [("objects", objects), ("before", Value::Text(before))];
                self.desk.run("order_objects", args);
            }
            Some(before) => {
                let args = [
                    ("objects", objects),
                    ("collection", into),
                    ("from", Value::Text(carry.from.clone())),
                    ("before", Value::Text(before)),
                ];
                self.desk.run("move_to_collection", args);
            }
            None if same && carry.objects.len() == 1 => {}
            None => {
                let args = [
                    ("objects", objects),
                    ("collection", into),
                    ("from", Value::Text(carry.from.clone())),
                ];
                self.desk.run("move_to_collection", args);
            }
        }
    }

    fn list_menus(&mut self, ui: &mut Ui) {
        self.row_menu(ui);
        self.filter_menu(ui);
        let id = Id::of("collection menu");
        if ui.is_open(id) {
            let all = self
                .menu_of("Collection")
                .into_iter()
                .flatten()
                .map(|c| (c.id, c.name))
                .collect();
            self.menu_from(ui, id, all, None);
        }
    }

    /// A menu of these commands, with the names they have here. An empty one draws a line.
    fn menu_from(&mut self, ui: &mut Ui, id: Id, all: Vec<(&'static str, &str)>, inside: Option<Name>) {
        let mut line = false;
        let mut items = vec![];
        let mut last = None;
        for (id, name) in all {
            let help = match id {
                "set_switch" => "Locked: clicks in the view go through it, and Delete leaves it",
                "set_note" if inside.is_some() => "Something to know about it. It shows when the mouse is on its mark",
                _ => command(id).map_or("", |c| c.help),
            };
            let Some(c) = command(id) else {
                line = true;
                continue;
            };
            let part = c.menu.filter(|m| m.0 == "Collection" && inside.is_none()).map(|m| m.1);
            let new = last.replace(part).is_some_and(|l| l != part);
            items.push((
                c,
                Item {
                    text: name,
                    help,
                    keys: self.chosen.key(c),
                    off: (c.refuses)(&self.now),
                    line: std::mem::take(&mut line) || new && part.is_some(),
                    ..Item::default()
                },
            ));
        }
        let shown: Vec<Item> = items.iter().map(|(_, i)| i.clone()).collect();
        let Some(i) = ui.menu(id, &shown) else { return };
        match (items[i].0.id, inside) {
            // the collection the row stands in, whichever is active
            ("remove_from_collection", Some(inside)) => {
                let one = names(std::slice::from_ref(&inside));
                self.desk.run("remove_from_collection", [("collections", one)]);
            }
            ("set_switch", Some(_)) => {
                let on = !self.row_lets();
                let (objects, sets) = match self.list.menu.as_ref().map(|s| s.kind) {
                    Some(RowKind::Collection) => (names(&[]), names(&self.now.collections)),
                    _ => (names(&self.now.picked), names(&[])),
                };
                let args = [
                    ("objects", objects),
                    ("collections", sets),
                    ("switch", "selectable".into()),
                    ("on", on.into()),
                ];
                self.desk.run("set_switch", args);
            }
            ("set_note", Some(_)) => match self.list.menu.clone() {
                Some(spot) if spot.kind != RowKind::Scene => self.write_note(ui, spot.kind, &spot.id),
                _ => self.go(ui, "set_note"),
            },
            // in the list hidden things are in sight
            _ => self.go_for(ui, items[i].0, None),
        }
    }

    /// Whether what the menu is about can be picked in the view.
    fn row_lets(&self) -> bool {
        let Some(spot) = &self.list.menu else { return true };
        let scene = &self.now.scene;
        match spot.kind {
            RowKind::Collection => scene.collections().get(&spot.id).is_none_or(|c| c.is("selectable")),
            _ => scene.objects().get(&spot.id).is_none_or(|o| o.is("selectable")),
        }
    }

    fn row_menu(&mut self, ui: &mut Ui) {
        let id = Id::of("list menu");
        if !ui.is_open(id) {
            return;
        }
        let spot = self.list.menu.clone();
        let lock = if self.row_lets() { "Lock" } else { "Unlock" };
        const LINE: (&str, &str) = ("", "");
        let all: Vec<(&'static str, &str)> = match spot.as_ref().map(|s| s.kind) {
            None => vec![("new_collection", "New Collection"), ("paste", "Paste")],
            Some(RowKind::Scene | RowKind::Light) => vec![
                ("new_collection", "New Collection"),
                ("paste", "Paste"),
                LINE,
                ("set_note", "Note..."),
            ],
            Some(RowKind::Collection) => vec![
                ("new_collection", "New Collection Inside"),
                LINE,
                ("rename_collection", "Rename"),
                ("color_collections", "Set Color..."),
                ("set_note", "Note..."),
                LINE,
                ("paste", "Paste into It"),
                LINE,
                ("select_collection", "Select Objects"),
                ("deselect_collection", "Deselect Objects"),
                ("isolate_collection", "Isolate, or Back Again"),
                ("set_switch", lock),
                LINE,
                ("load", "Load"),
                ("unload", "Unload"),
                ("load_only", "Load Only This"),
                LINE,
                ("delete_collection", "Delete"),
                ("delete_collection_hierarchy", "Delete Hierarchy"),
            ],
            Some(_) => {
                let inside = spot.as_ref().is_some_and(|s| !s.inside.is_empty());
                let mut all = vec![
                    ("rename", "Rename"),
                    ("set_note", "Note..."),
                    LINE,
                    ("copy", "Copy"),
                    ("paste", "Paste"),
                    ("duplicate", "Duplicate"),
                    LINE,
                    ("frame_picked", "Show Where It Is"),
                    ("select_all_children", "Select Children"),
                    LINE,
                    ("group", "New Collection from Selected"),
                    ("move_to_collection", "Move to Collection..."),
                    ("link_to_collection", "Link to Collection..."),
                    LINE,
                    ("hide", "Hide"),
                    ("hide_others", "Hide Unselected"),
                    ("show_all", "Show All"),
                    ("set_switch", lock),
                    LINE,
                    ("load", "Load"),
                    ("unload", "Unload"),
                    ("load_only", "Load Only Selected"),
                    LINE,
                    ("delete", "Delete"),
                    ("delete_hierarchy", "Delete Hierarchy"),
                ];
                if inside {
                    let after = all.iter().position(|(id, _)| *id == "link_to_collection");
                    let line = ("remove_from_collection", "Remove from This Collection");
                    all.insert(after.map_or(0, |i| i + 1), line);
                }
                all
            }
        };
        let inside = spot
            .filter(|s| s.kind.is_object() && !s.inside.is_empty())
            .map(|s| s.inside);
        self.menu_from(ui, id, all, inside.or(Some("".into())));
    }

    pub fn color_menu(&mut self, ui: &mut Ui) {
        let id = Id::of("collection color");
        if !ui.is_open(id) {
            return;
        }
        let one = self
            .now
            .collections
            .last()
            .and_then(|c| self.now.scene.collections().get(c));
        let now = one.and_then(|c| c.color()).cloned().unwrap_or("None".into());
        let all: Vec<&str> = std::iter::once("None").chain(COLORS).collect();
        let item = |c: &&'static str| Item {
            text: c,
            on: Some(**c == *now),
            ..Item::default()
        };
        let items: Vec<Item> = all.iter().map(item).collect();
        if let Some(i) = ui.menu(id, &items) {
            self.desk.run("color_collections", [("color", all[i].into())]);
        }
    }

    fn filter_menu(&mut self, ui: &mut Ui) {
        let id = Id::of("filter menu");
        if !ui.is_open(id) {
            return;
        }
        let scene = &self.now.scene;
        let used: HashSet<&Name> = scene.collections().iter().filter_map(|(_, c)| c.color()).collect();
        let used: Vec<&str> = COLORS.into_iter().filter(|c| used.contains(&Name::from(*c))).collect();
        let list = &mut self.list;
        type Set<'a> = Box<dyn Fn(&mut List) + 'a>;
        let mut all: Vec<(String, bool, bool, Set)> = vec![];
        let mut line = false;
        let mut add = |text: String, on: bool, line: &mut bool, set: Set<'static>| {
            all.push((text, on, std::mem::take(line), set));
        };
        let f = &list.filter;
        for (name, sort) in [
            ("Sort by Name", Sort::Name),
            ("Sort by Kind", Sort::Kind),
            ("Sort by Hand", Sort::ByHand),
        ] {
            add(
                name.into(),
                f.sort == sort,
                &mut line,
                Box::new(move |l| l.filter.sort = sort),
            );
        }
        line = true;
        add(
            "Match Case".into(),
            f.case,
            &mut line,
            Box::new(|l| l.filter.case ^= true),
        );
        add(
            "Whole Name".into(),
            f.exact,
            &mut line,
            Box::new(|l| l.filter.exact ^= true),
        );
        line = true;
        for (name, kind) in [
            ("Only Shapes", RowKind::Object),
            ("Only Empties", RowKind::Empty),
            ("Only Lights", RowKind::Light),
            ("Only Collections", RowKind::Collection),
        ] {
            let set = move |l: &mut List| match l.filter.kinds.iter().position(|k| *k == kind) {
                Some(i) => drop(l.filter.kinds.remove(i)),
                None => l.filter.kinds.push(kind),
            };
            add(name.into(), f.kinds.contains(&kind), &mut line, Box::new(set));
        }
        line = true;
        add(
            "Only Selected".into(),
            f.picked,
            &mut line,
            Box::new(|l| l.filter.picked ^= true),
        );
        add(
            "Only Visible".into(),
            f.visible,
            &mut line,
            Box::new(|l| l.filter.visible ^= true),
        );
        let set = |l: &mut List| l.filter.selectable ^= true;
        add("Only Selectable".into(), f.selectable, &mut line, Box::new(set));
        add(
            "Only Animated".into(),
            f.animated,
            &mut line,
            Box::new(|l| l.filter.animated ^= true),
        );
        for color in used {
            let color: Name = color.into();
            let on = f.color.as_ref() == Some(&color);
            let text = format!("Only {color} Collections");
            let set = move |l: &mut List| l.filter.color = (!on).then(|| color.clone());
            add(text, on, &mut line, Box::new(set));
        }
        add(
            "All but These".into(),
            f.not,
            &mut line,
            Box::new(|l| l.filter.not ^= true),
        );
        line = true;
        for (i, (_, _, name)) in MARKS.iter().enumerate() {
            let set = move |l: &mut List| l.marks[i] ^= true;
            add(format!("Switch: {name}"), list.marks[i], &mut line, Box::new(set));
        }
        line = true;
        let set = |l: &mut List| l.follows ^= true;
        add("Follow What Is Picked".into(), list.follows, &mut line, Box::new(set));
        add("Clear Filter".into(), false, &mut line, Box::new(|l| l.filter.clear()));
        let items: Vec<Item> = all
            .iter()
            .map(|(text, on, line, _)| Item {
                text,
                on: Some(*on),
                line: *line,
                ..Item::default()
            })
            .collect();
        if let Some(i) = ui.menu(id, &items) {
            (all[i].3)(list);
            self.layout.list = list.look();
            list.looks += 1;
            ui.open(id, list.menu_at); // there may be more to choose
        }
    }

    /// Where to move or link what is picked: found by name, or made.
    pub fn collection_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("to collection");
        if !ui.is_open(id) {
            return;
        }
        let scene = self.now.scene.clone();
        let query = self.to.search.to_lowercase();
        // each with the names of all it is in, to tell two of one name apart
        let path = |id: &Name| {
            let line = scene
                .collection_line(id)
                .map(|(id, c)| c.label().unwrap_or(id).to_string());
            let mut line: Vec<String> = line.collect();
            line.reverse();
            line.join(" / ")
        };
        let known = scene.collections().in_order().into_iter();
        let known = known.map(|(id, _)| (Some(id.clone()), path(id)));
        let itself = (!self.to.links).then(|| (Some("".into()), "Scene, in no collection".to_owned()));
        let all = itself.into_iter().chain(known);
        let mut all: Vec<(Option<Name>, String)> = all.filter(|(_, p)| p.to_lowercase().contains(&query)).collect();
        let new = match self.to.search.trim() {
            "" => "New Collection".to_owned(),
            name => format!("New Collection: {name}"),
        };
        // what was typed is most likely one of those that are there
        let place = if query.trim().is_empty() { 0 } else { all.len() };
        all.insert(place, (None, new));

        let high = 58.0 + all.len().min(12) as f32 * t::ROW;
        let [x, y] = [self.to.at.x, self.to.at.y];
        let area = rect(
            x.min(whole.right() - 328.0).max(8.0),
            y.min(whole.bottom() - high - 8.0).max(8.0),
            320.0_f32.min(whole.w - 16.0),
            high.min(whole.h - 16.0),
        );
        for (key, by) in [("Down", 1), ("Up", all.len() - 1)] {
            if ui.key(key) {
                self.to.found = (self.to.found + by) % all.len();
                let at = self.to.found as f32 * t::ROW;
                ui.scroll_to(id, rect(0.0, 0.0, 0.0, 12.0 * t::ROW), at, at + t::ROW);
            }
        }
        self.to.found = self.to.found.min(all.len() - 1);
        let mut chosen = None;
        let mut over = false;
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(8.0);
            let how = TextField {
                label: if self.to.links {
                    "Link to Collection"
                } else {
                    "Move to Collection"
                },
                face: Face::Plain,
                lines: false,
                framed: true,
            };
            let typed = ui.text_field(Id::of("to collection field"), inner.top(34.0), &self.to.search, how);
            inner.top(6.0);
            match typed {
                Some(Typed::Now(text)) => {
                    self.to.search = text;
                    self.to.found = 0;
                    ui.again(0.0);
                }
                Some(Typed::Enter(_)) => chosen = Some(self.to.found),
                Some(Typed::Back(_)) => over = true,
                Some(Typed::Done(_)) | None => {}
            }
            ui.scroll(id, inner, all.len() as f32 * t::ROW, |ui, top| {
                for (i, (to, name)) in all.iter().enumerate() {
                    let r = rect(inner.x, top + i as f32 * t::ROW, inner.w - 8.0, t::ROW);
                    if r.bottom() < inner.y || r.y > inner.bottom() {
                        continue;
                    }
                    let me = id.and(to);
                    let touch = ui.touch(me, r);
                    if i == self.to.found || touch.hover {
                        ui.fill(r, t::ROW_PICKED, t::RADIUS);
                    }
                    let mut line = r.shrink(6.0, 0.0);
                    let icon = match to {
                        Some(id) if id.is_empty() => "scene_data",
                        _ => "outliner_collection",
                    };
                    let one = to.as_ref().and_then(|id| scene.collections().get(id));
                    let color = one.and_then(|c| tag(c.color()?)).unwrap_or(t::TEXT_SOFT);
                    ui.icon(line.left(20.0), icon, 16.0, color);
                    line.left(4.0);
                    ui.label(line, name, Face::Plain, t::BODY, t::TEXT);
                    ui.say(me, Role::MenuItem, name, r, |n| n.add_action(Action::Click));
                    if touch.clicked {
                        chosen = Some(i);
                    }
                }
            });
        });
        let Some(i) = chosen else {
            if over {
                ui.shut();
            }
            return;
        };
        ui.shut();
        let command = if self.to.links {
            "link_to_collection"
        } else {
            "move_to_collection"
        };
        match &all[i].0 {
            Some(to) => self.put_all(command, ("collection", Value::Text(to.clone()))),
            None => {
                let name = match self.to.search.trim() {
                    "" => "Collection",
                    name => name,
                };
                self.put_all(command, ("label", name.into()));
            }
        }
    }

    fn put_all(&self, command: &str, to: (&str, Value)) {
        match self.on.clone() {
            Some(objects) => self.desk.run(command, [("objects", objects), to]),
            None => self.desk.run(command, [to]),
        }
    }
}

/// The color a collection is marked with.
fn tag(color: &Name) -> Option<Color> {
    COLORS.iter().position(|c| **c == **color).map(|i| t::TAGS[i])
}

pub(crate) fn mouse_at(ui: &Ui) -> Rect {
    let [x, y] = ui.mouse().unwrap_or([200.0, 200.0]);
    rect(x, y, 0.0, 0.0)
}
