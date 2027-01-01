// SPDX-License-Identifier: GPL-3.0-or-later
//! The node editor: the canvas of the scene, or of the group that is open, and the bar over it. Near enough to read, the cards are
//! drawn from the canvas itself, and only those on screen. From far away it is a sheet that a job drew.

mod cards;
mod find;
mod hands;
mod info;
mod sheet;
mod shown;

use std::collections::BTreeMap;
use std::sync::Arc;

use orrastra_core::{Canvas, CardKind, CardWire, Editor, NodeCard, Seen, State, Urgency, command, in_file, on_canvas};
use orrastra_nodes::Wrong;
use orrastra_scene::{GROUP, Name, Object, Scene, Socket, Value, Wire};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Color, Face, Id, Item, Quad, Rect, Ui, rect, theme as t};

use crate::form::Form;
use crate::panels::LEAD;
use crate::{Inside, Worked, version_of};
use find::{Finder, What};
use hands::{Grab, Hit};
pub use info::in_words;
use info::{Infos, Pictures};
use sheet::{Drawn, place};

/// Smaller than this, words can't be read.
const WORDS: f32 = 0.45;
/// Smaller than this, the fields of a card are left out.
const BARS: f32 = 0.25;
/// Smaller than this, a card is its body and its head.
const FAR: f32 = 0.15;
/// Smaller than this, wires that lie on each other are one.
const FARTHEST: f32 = 0.03;
/// More cards than this at once are always drawn from the sheet.
const MANY: usize = 1500;
const ZOOMS: [f32; 2] = [0.005, 2.5];

/// The place in the middle of a canvas, and the zoom.
type LooksAt = ([f32; 2], f32);

/// What all node editors have in common.
#[derive(Default)]
pub struct Canvases {
    /// Which scene all this is about.
    opened: u64,
    /// The panel of the editor that was used last, and the group that is open there.
    last: u64,
    group: Option<Name>,
    /// How each canvas was looked at last. Saved with the scene.
    kept: BTreeMap<Option<Name>, LooksAt>,
    /// The types of nodes that were added last.
    recent: Vec<Name>,
    /// Where on the canvas something is to be pasted.
    pastes_at: Option<[f32; 2]>,
    /// The view shows this node, for now.
    preview: Option<Name>,
    /// The scene with that node shown, and what it was made for.
    shown: Option<(u64, Name, Scene)>,
    /// Changes are not worked out until the person says so.
    pub still: bool,
    /// But this version is.
    but: Option<u64>,
    /// The cards on screen in each panel, and what was asked about all of them.
    cards: BTreeMap<u64, Arc<[Arc<NodeCard>]>>,
    asked: u64,
}

/// One node editor.
pub struct Nodes {
    pub area: Rect,
    /// Where the canvas starts in the area, and how big it is.
    at: [f32; 2],
    zoom: f32,
    pub canvas: Worked<Canvas>,
    sheet: Worked<Drawn>,
    infos: Worked<Infos>,
    pictures: Worked<Pictures>,
    drew: cards::Drew,
    tags: shown::Tags,
    /// The group that is open.
    pub group: Option<Name>,
    /// How this one was looked at when that was last noted.
    looked: Option<LooksAt>,
    /// The canvases before this one.
    back: Vec<Option<Name>>,
    /// An asset that is being opened: its group is shown as soon as it is there.
    enters: Option<Name>,
    /// The canvas was put in the middle, or the person moved it.
    settled: bool,
    grab: Option<Grab>,
    hit: Option<Hit>,
    /// Where the mouse went down, on the canvas.
    pressed: [f32; 2],
    /// The wire that is picked.
    wire: Option<Arc<Wire>>,
    /// The wire that what is carried would go on.
    lands: Option<Arc<Wire>>,
    /// Whose name or text is being typed.
    renames: Option<Name>,
    finder: Option<Finder>,
    menu_at: [f32; 2],
    menu_on: Option<Hit>,
    /// When the canvas last moved because the mouse was at the edge.
    scrolled: f64,
    /// The overview is on screen.
    map: bool,
    /// Something else was picked: the editor goes there.
    pub follow: bool,
    /// It stays where it is, whatever is picked.
    pub pinned: bool,
    /// Which scene all this is about.
    opened: u64,
}

impl Default for Nodes {
    fn default() -> Nodes {
        Nodes {
            area: Rect::default(),
            at: [0.0; 2],
            zoom: 1.0,
            drew: cards::Drew::default(),
            tags: shown::Tags::default(),
            canvas: Worked::default(),
            sheet: Worked::default(),
            infos: Worked::default(),
            pictures: Worked::default(),
            group: None,
            looked: None,
            back: vec![],
            enters: None,
            settled: false,
            grab: None,
            hit: None,
            pressed: [0.0; 2],
            wire: None,
            lands: None,
            renames: None,
            finder: None,
            menu_at: [0.0; 2],
            menu_on: None,
            scrolled: 0.0,
            map: false,
            follow: false,
            pinned: false,
            opened: 0,
        }
    }
}

/// How each canvas was looked at when the scene was saved.
fn looks(scene: &Scene) -> BTreeMap<Option<Name>, LooksAt> {
    let window = scene.top("window").and_then(Value::map);
    let all = window.and_then(|w| w.get("canvases")?.list()).unwrap_or_default();
    let one = |v: &Value| {
        let one = v.map()?;
        let zoom = one.get("zoom")?.number()? as f32;
        let at = on_canvas(one.get("at")?.numbers()?);
        let sound = zoom.is_finite() && at.iter().all(|x| x.is_finite());
        sound.then(|| (one.text(GROUP).cloned(), (at, zoom.clamp(ZOOMS[0], ZOOMS[1]))))
    };
    all.iter().filter_map(one).collect()
}

fn look_in_file((group, (at, zoom)): (&Option<Name>, &LooksAt)) -> Value {
    let at = ("at".into(), Value::from(in_file(*at)));
    let zoom = ("zoom".into(), f64::from(*zoom).into());
    let group = group.iter().map(|g| (GROUP.into(), Value::Text(g.clone())));
    Value::Map([at, zoom].into_iter().chain(group).collect())
}

/// Red for what failed itself.
pub fn shade(wrong: &Wrong) -> Color {
    match wrong {
        Wrong::Failed(_) => t::ERROR,
        _ => t::WARNING,
    }
}

/// The card of a wire on this canvas.
fn wire_of<'a>(canvas: &'a Canvas, wire: &Wire) -> Option<&'a CardWire> {
    let card = canvas.card(&wire.from)?;
    let [x, y] = [card.at[0] + card.width, card.at[1]];
    let near = canvas.wires_in([x - 10.0, y, 20.0, card.height]);
    near.into_iter().find(|w| *w.wire == *wire)
}

impl Nodes {
    /// Another editor that looks at the same place.
    pub fn alike(&self) -> Nodes {
        Nodes {
            area: self.area,
            at: self.at,
            zoom: self.zoom,
            group: self.group.clone(),
            settled: self.settled,
            map: self.map,
            pinned: self.pinned,
            opened: self.opened,
            ..Nodes::default()
        }
    }

    fn origin(&self) -> [f32; 2] {
        [self.area.x + self.at[0], self.area.y + self.at[1]]
    }

    fn on_canvas(&self, p: [f32; 2]) -> [f32; 2] {
        let from = self.origin();
        [0, 1].map(|i| (p[i] - from[i]) / self.zoom)
    }

    fn in_window(&self, p: [f32; 2]) -> [f32; 2] {
        let from = self.origin();
        [0, 1].map(|i| from[i] + p[i] * self.zoom)
    }

    fn on_screen(&self, r: Rect) -> Rect {
        let [x, y] = self.in_window([r.x, r.y]);
        rect(x, y, r.w * self.zoom, r.h * self.zoom)
    }

    /// Bigger or smaller, and what is under this point of the window stays there.
    fn zoom_at(&mut self, at: [f32; 2], by: f32) {
        let before = self.on_canvas(at);
        self.zoom = (self.zoom * by).clamp(ZOOMS[0], ZOOMS[1]);
        self.at = [
            at[0] - self.area.x - before[0] * self.zoom,
            at[1] - self.area.y - before[1] * self.zoom,
        ];
        self.settled = true;
    }

    fn look_at(&mut self, [x, y]: [f32; 2]) {
        self.at = [self.area.w / 2.0 - x * self.zoom, self.area.h / 2.0 - y * self.zoom];
        self.settled = true;
    }

    /// Puts these places in the middle, all of them on screen.
    fn frame(&mut self, all: impl Iterator<Item = Rect>) {
        let around = all
            .map(|r| [r.x, r.y, r.right(), r.bottom()])
            .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
        let Some([a, b, c, d]) = around else { return };
        let (w, h) = (self.area.w, self.area.h);
        self.zoom = (w / (c - a + 60.0)).min(h / (d - b + 60.0)).clamp(ZOOMS[0], 1.0);
        self.look_at([(a + c) / 2.0, (b + d) / 2.0]);
    }

    fn frame_all(&mut self, canvas: &Canvas) {
        let area = |[x, y, w, h]: [f32; 4]| rect(x, y, w, h);
        let frames = canvas.frames.iter().map(|f| area(f.area));
        let notes = canvas.notes.iter().map(|n| area(n.area));
        self.frame(canvas.cards.iter().map(|c| place(c)).chain(frames).chain(notes));
    }

    fn go_to(&mut self, group: Option<Name>) {
        if group == self.group {
            return;
        }
        self.settled = false; // it goes where it was once that canvas is there
        self.group = group;
        (self.wire, self.hit, self.lands, self.grab, self.renames) = (None, None, None, None, None);
    }

    /// Leaves what is gone from the scene.
    fn keep_up(&mut self, now: &State) {
        if self.opened != now.opened {
            *self = Nodes {
                area: self.area,
                map: self.map,
                opened: now.opened,
                ..Nodes::default()
            };
        }
        let scene = &now.scene;
        while self.group.as_ref().is_some_and(|g| scene.group(g).is_none()) {
            let before = self.back.pop().flatten();
            self.go_to(before);
        }
        if let Some(asset) = &self.enters {
            let of = |g: &orrastra_scene::Map| g.map("asset").and_then(|a| a.text("id")) == Some(asset);
            if let Some((group, _)) = scene.groups().find(|(_, g)| of(g)) {
                self.back.push(self.group.clone());
                self.enters = None;
                self.go_to(Some(group.clone()));
            }
        }
    }
}

impl Canvases {
    /// Leaves what is gone from the scene.
    fn keep_up(&mut self, now: &State) {
        if self.opened != now.opened {
            *self = Canvases {
                last: self.last,
                recent: std::mem::take(&mut self.recent),
                still: self.still,
                opened: now.opened,
                kept: looks(&now.scene),
                ..Canvases::default()
            };
        }
        if self
            .preview
            .as_ref()
            .is_some_and(|p| now.scene.nodes().get(p).is_none())
        {
            self.preview = None;
        }
    }

    /// The scene as the view shows it: with a node on show in place of what hangs on it, when there is one.
    pub fn shown(&mut self, now: &State) -> Scene {
        self.keep_up(now);
        let Some(node) = &self.preview else {
            self.shown = None;
            return now.scene.clone();
        };
        if let Some((version, of, scene)) = &self.shown
            && *version == now.version
            && of == node
        {
            return scene.clone();
        }
        let mut scene = now.scene.clone();
        let (mut next, mut seen) = (vec![node], std::collections::HashSet::new());
        while let Some(at) = next.pop() {
            if seen.insert(at) {
                next.extend(now.scene.wires_out(at).map(|w| &w.to));
            }
        }
        let mut any = false;
        for id in seen.iter().flat_map(|n| now.scene.objects_of(n)) {
            if let Some(object) = now.scene.objects().get(id) {
                let mut object = Object::clone(object);
                object.set("node", Value::Text(node.clone()));
                scene.set_object(id, object);
                any = true;
            }
        }
        if !any {
            let mut object = Object::new("Preview", Some(node));
            object.set("selectable", false.into());
            scene.set_object("~preview", object);
        }
        self.shown = Some((now.version, node.clone(), scene.clone()));
        scene
    }

    /// Whether a version of the scene is to be worked out now.
    pub fn works_out(&self, version: u64) -> bool {
        !self.still || self.but == Some(version)
    }

    /// The node on show, for the words over the view.
    pub fn previewed(&self) -> Option<&Name> {
        self.preview.as_ref()
    }
}

impl Inside {
    /// Whether "frame" means the node editor: the mouse is over it.
    pub fn frames_nodes(&self, ui: &Ui) -> bool {
        matches!(self.here(ui), Some((_, Editor::Nodes)))
    }

    /// The group that is open in the node editor used last, as commands take it; empty for the top.
    pub fn group_shown(&self) -> Value {
        self.canvases
            .group
            .as_ref()
            .map_or("".into(), |g| Value::Text(g.clone()))
    }

    fn enter(&mut self, ui: &mut Ui, group: Option<Name>) {
        self.nodes.back.push(self.nodes.group.clone());
        self.nodes.go_to(group);
        self.canvases.group = self.nodes.group.clone();
        ui.again(0.0);
    }

    /// To the canvas around this one, with the group picked.
    fn leave_group(&mut self, ui: &mut Ui) {
        let Some(group) = self.nodes.group.clone() else { return };
        let up = self.now.scene.group_of(&group).cloned();
        self.enter(ui, up);
        self.select_nodes(&[group], "new");
    }

    fn go_back(&mut self, ui: &mut Ui) {
        if let Some(before) = self.nodes.back.pop() {
            self.nodes.go_to(before);
            ui.again(0.0);
        }
    }

    /// Goes into a group or an asset. False for all else.
    fn open_inside(&mut self, ui: &mut Ui, id: &Name) -> bool {
        let scene = &self.now.scene;
        if scene.group(id).is_some() {
            self.enter(ui, Some(id.clone()));
        } else if scene.nodes().get(id).is_some_and(|n| scene.asset(n).is_some()) {
            self.nodes.enters = Some(id.clone());
            self.desk.run("edit_asset", [("node", Value::Text(id.clone()))]);
        } else {
            return false;
        }
        true
    }

    /// Shows in the view what a node makes, until it is asked for again.
    fn preview(&mut self, id: &Name) {
        let canvas = self.nodes.canvas.get();
        let scene = &self.now.scene;
        // of a group, what comes out of it first
        let inside = canvas.card(id).filter(|c| c.kind != CardKind::Node);
        let node = match inside {
            Some(card) => card.outputs.first().map(|p| p.node.clone()),
            None => Some(id.clone()),
        };
        let kind = |n: &Name| scene.nodes().get(n).and_then(|n| scene.kind(n));
        let shape = |n: &Name| {
            let shows = |c: &str| matches!(c, "geometry" | "field");
            kind(n).is_some_and(|k| k.outputs.iter().any(|o| shows(&o.carries)))
        };
        match node.filter(shape) {
            Some(node) if self.canvases.preview.as_ref() == Some(&node) => self.canvases.preview = None,
            Some(node) => self.canvases.preview = Some(node),
            None => {
                let text = format!(
                    "{} makes no shape to show. Its card says what it gives",
                    scene.title(id)
                );
                self.desk.tell(&text, true);
            }
        }
        self.desk.wake();
    }

    pub fn keep_place(&mut self, ui: &mut Ui) {
        let Some(command) = command("bookmark_nodes") else {
            return;
        };
        let area = self.nodes.area;
        let at = in_file(self.nodes.on_canvas(area.middle())).map(f64::round);
        let given = [
            ("at", at.into()),
            ("zoom", f64::from(self.nodes.zoom).into()),
            ("group", self.group_shown()),
        ];
        self.form = Some(Form::with(command, &self.now, given));
        ui.again(0.0);
    }

    pub fn node_editor(&mut self, ui: &mut Ui, mut area: Rect) {
        ui.fill(area, t::PANEL, t::PANEL_RADIUS);
        self.nodes.keep_up(&self.now);
        let whole = area;
        let me = self.panel.unwrap_or_default();
        let others: Vec<u64> = self.panels_of(Editor::Nodes);
        if self.last == me || !others.contains(&self.canvases.last) {
            self.canvases.last = me;
        }
        if self.canvases.last == me {
            self.canvases.group = self.nodes.group.clone();
        }
        self.canvases.cards.retain(|id, _| others.contains(id));
        let mut bar = area.top(38.0).shrink(10.0, 0.0);
        bar.left(LEAD - 10.0);
        let mut area = area.shrink(5.0, 0.0);
        area.cut_bottom(5.0);
        self.nodes.area = area;

        let version = (self.now.version, version_of(&self.nodes.group), 0);
        let (scene, group) = (self.now.scene.clone(), self.nodes.group.clone());
        self.nodes
            .canvas
            .keep_up(&self.desk, "Nodes", version, move |old, job| {
                Canvas::of(&scene, version.0, group.as_ref(), old, job)
            });
        let canvas = self.nodes.canvas.get();
        let canvas = if canvas.group == self.nodes.group {
            canvas
        } else {
            Arc::default() // it comes in a moment
        };
        self.node_bar(ui, bar, &canvas);
        ui.fill(area, t::CANVAS, 0.0);
        self.goes_where_asked(ui, area, &canvas);

        let id = Id::of("nodes");
        let label = format!("Node Editor, {} nodes", self.now.scene.nodes().len());
        ui.group(id, Role::Group, &label, area, |ui| {
            ui.within(area, |ui| {
                self.keys_on_nodes(ui, whole, &canvas);
                self.carried(ui, id, area, &canvas);
                let map = self.overview(ui, id, area);
                self.on_canvas(ui, id, area, &canvas);
                if let Some((r, from, zoom)) = map {
                    ui.framed(r, t::PANEL, t::EDGE, t::PANEL_RADIUS);
                    ui.sheet(&self.nodes.sheet.get().farthest, r, from, zoom);
                    let [[x, y], [right, bottom]] = [[area.x, area.y], [area.right(), area.bottom()]].map(|p| {
                        let p = self.nodes.on_canvas(p);
                        [0, 1].map(|i| from[i] + p[i] * zoom)
                    });
                    let seen = r.both(&rect(x, y, right - x, bottom - y));
                    ui.quad(Quad::plain(ui.px(seen), Color::NONE).border(t::AMBER, ui.at(1.5)));
                }
                self.mouse_on_nodes(ui, id, area, &canvas);
                self.over_canvas(ui, id, area, &canvas);
            });
        });
        self.menu_on_nodes(ui, id.and("menu"), &canvas);
        self.finder(ui, &canvas);
    }

    /// Asks for what is on the clipboard, to put it at this place of the canvas.
    fn paste_here(&mut self, at: [f32; 2]) {
        self.pastes = true;
        self.canvases.pastes_at = Some(at);
    }

    /// Where what is pasted goes, when that was asked for on the canvas.
    pub fn pasted_where(&mut self) -> Vec<(&'static str, Value)> {
        let Some(at) = self.canvases.pastes_at.take() else {
            return vec![];
        };
        let at = in_file(at).map(f64::round);
        vec![("at", at.into()), ("group", self.group_shown())]
    }

    /// What there is to say about the node under the mouse: its name first.
    pub fn node_help(&self, ui: &Ui) -> Option<String> {
        let mouse = ui.mouse().filter(|m| self.nodes.area.has(*m))?;
        let [x, y] = self.nodes.on_canvas(mouse);
        let canvas = self.nodes.canvas.get();
        let card = canvas.cards_in([x, y, 0.0, 0.0]).into_iter().next_back()?;
        let node = self.now.scene.nodes().get(&card.id)?;
        let Some(kind) = self.now.scene.kind(node) else {
            return Some(format!(
                "{}\nOrrastra doesn't have this type yet. It is kept as it is",
                card.title
            ));
        };
        let about = match self.now.scene.asset(node) {
            Some(asset) => format!("An asset. {}", asset.help),
            None => format!("A node of the group {}", kind.group),
        };
        let mut lines = vec![kind.name.to_string(), about];
        let sockets = |all: &[Socket]| {
            all.iter()
                .map(|s| format!("{} ({})", s.id, s.carries))
                .collect::<Vec<_>>()
        };
        for (way, all) in [("Takes", sockets(&kind.inputs)), ("Gives", sockets(&kind.outputs))] {
            if !all.is_empty() {
                lines.push(format!("{way}: {}", all.join(", ")));
            }
        }
        lines.extend(kind.settings.iter().map(|s| match s.help.lines().next() {
            Some(help) if !help.is_empty() => format!("{}: {help}", s.name),
            _ => s.name.to_string(),
        }));
        lines.push(format!("In scripts: app.add_node(type=\"{}\")", kind.id));
        Some(lines.join("\n"))
    }

    /// Moves the canvas to what was asked for, or picked elsewhere.
    fn goes_where_asked(&mut self, ui: &mut Ui, area: Rect, canvas: &Canvas) {
        if self.frames_nodes(ui) && self.look.frame.is_some() {
            self.look.nodes_seen = self.look.frame.take();
        }
        let ready = canvas.version == self.now.version && canvas.group == self.nodes.group;
        if self.nodes.grab.is_some() || self.nodes.finder.is_some() {
            self.nodes.settled = true;
        }
        let last = self.now.nodes.last().cloned();
        if ready
            && std::mem::take(&mut self.nodes.follow)
            && !self.nodes.pinned
            && let Some(last) = &last
        {
            let known = self.now.scene.nodes().get(last).is_some() || self.now.scene.group(last).is_some();
            if canvas.card(last).is_none() && known {
                let of = self.now.scene.group_of(last).cloned();
                self.enter(ui, of);
                self.nodes.follow = true; // to the card, once that canvas is there
                self.nodes.settled = false;
                return;
            }
            let hidden = |r: Rect| area.both(&r) != r || self.nodes.zoom < WORDS;
            if canvas
                .card(last)
                .is_some_and(|c| hidden(self.nodes.on_screen(place(c))))
            {
                self.look.nodes_seen = Some(Seen::Picked);
            }
        }
        if !ready {
            return;
        }
        let seen = self.look.nodes_seen.take();
        if !(self.nodes.settled || canvas.cards.is_empty()) || seen == Some(Seen::All) {
            match self.canvases.kept.get(&self.nodes.group).copied() {
                Some((middle, zoom)) if seen != Some(Seen::All) => {
                    self.nodes.zoom = zoom;
                    self.nodes.look_at(middle);
                }
                _ => self.nodes.frame_all(canvas),
            }
        }
        if seen == Some(Seen::Picked) {
            let picked = &self.now.nodes;
            let cards = picked.iter().filter_map(|n| canvas.card(n)).map(|c| place(c));
            let of = |id: &Name| picked.contains(id);
            let frames = canvas.frames.iter().filter(|f| of(&f.id)).map(|f| f.area);
            let notes = canvas.notes.iter().filter(|n| of(&n.id)).map(|n| n.area);
            let areas = frames.chain(notes).map(|[x, y, w, h]| rect(x, y, w, h));
            let all: Vec<Rect> = cards.chain(areas).collect();
            self.nodes.frame(all.into_iter());
        }
        if self.nodes.settled && self.nodes.grab.is_none() {
            let look = (self.nodes.on_canvas(area.middle()), self.nodes.zoom);
            if self.nodes.looked.replace(look) != Some(look)
                && self.canvases.kept.insert(self.nodes.group.clone(), look) != Some(look)
            {
                let all = Value::List(self.canvases.kept.iter().map(look_in_file).collect());
                self.desk.keep(self.now.opened, "canvases", all);
            }
        }
    }

    /// The cards, wires, frames and notes on screen.
    fn on_canvas(&mut self, ui: &mut Ui, id: Id, area: Rect, canvas: &Arc<Canvas>) {
        let (zoom, origin) = (self.nodes.zoom, self.nodes.origin());
        let [x, y] = self.nodes.on_canvas([area.x, area.y]);
        let on_screen = [x, y, area.w / zoom, area.h / zoom];
        let cards: Vec<Arc<NodeCard>> = if zoom < FAR {
            vec![]
        } else {
            canvas.cards_in(on_screen).into_iter().cloned().collect()
        };
        let far = zoom < FAR || cards.len() > MANY;
        if far || self.nodes.map {
            let (version, of) = ((canvas.same_since, version_of(&canvas.group), 0), canvas.clone());
            let work = move |_: &Drawn, job: &Arc<orrastra_core::Job>| sheet::draw(&of, job);
            self.nodes.sheet.keep_up(&self.desk, "Nodes", version, work);
        }
        if far {
            let drawn = self.nodes.sheet.get();
            let sheet = if zoom < FARTHEST { &drawn.farthest } else { &drawn.far };
            ui.sheet(sheet, area, origin, zoom);
            self.marks_far(ui, area, canvas);
        } else {
            self.told_on(&cards);
        }
        ui.zoomed(origin, zoom, |ui| {
            if !far {
                self.near(ui, id, canvas, &cards);
            }
            self.draw_held(ui, canvas);
        });
        // a name says what a part of the canvas is about, so it can be read from anywhere
        if zoom < WORDS {
            for frame in &canvas.frames {
                let [x, y, w, h] = frame.area;
                let r = self.nodes.on_screen(rect(x, y, w, h));
                if r.w > 70.0 && area.both(&r).w > 0.0 && area.both(&r).h > 0.0 && !frame.title.is_empty() {
                    let line = rect(r.x + 5.0, r.y + 3.0, r.w - 10.0, 18.0);
                    let color = sheet::named(&frame.color).unwrap_or(t::TEXT);
                    ui.label(line, &frame.title, Face::Strong, t::BODY, color);
                }
            }
        }
    }

    /// What is picked and what is wrong, on cards that are drawn from the sheet.
    fn marks_far(&self, ui: &mut Ui, area: Rect, canvas: &Canvas) {
        let mark = |ui: &mut Ui, id: &Name, color: Color| {
            let Some(r) = canvas.card(id).map(|c| self.nodes.on_screen(place(c))) else {
                return;
            };
            if area.both(&r).w > 0.0 && area.both(&r).h > 0.0 {
                let around = Quad::plain(ui.px(r.inside(-1.0)), Color::NONE);
                ui.quad(around.round(ui.at(2.0)).border(color, ui.at(1.5)));
            }
        };
        let infos = self.nodes.infos.get();
        for (id, (wrong, _)) in infos.wrong.iter().chain(&self.told.get().wrong) {
            mark(ui, id, shade(wrong));
        }
        for id in self.now.nodes.iter() {
            let last = self.now.nodes.last() == Some(id);
            mark(ui, id, if last { t::VALUE } else { t::AMBER });
        }
    }

    /// Has it worked out what the cards on screen tell.
    fn told_on(&mut self, cards: &[Arc<NodeCard>]) {
        let cards: Arc<[Arc<NodeCard>]> = cards.iter().take(info::MOST).cloned().collect();
        let which = |cards: &[Arc<NodeCard>]| {
            let all: Vec<_> = cards
                .iter()
                .map(|c| (&c.id, c.picture, c.folded, c.width as u32))
                .collect();
            version_of(all)
        };
        let mine = which(&cards);
        self.canvases
            .cards
            .insert(self.panel.unwrap_or_default(), cards.clone());
        let (engine, time) = (self.desk.engine().clone(), self.time());
        // the engine has one list of what is wanted for cards, so all panels ask together
        let all: Vec<Arc<NodeCard>> = self.canvases.cards.values().flat_map(|c| c.iter().cloned()).collect();
        let version = version_of((self.now.version, time.frame.to_bits(), which(&all)));
        if self.canvases.asked != version && self.canvases.works_out(self.now.version) {
            self.canvases.asked = version;
            let wants = move |scene: &Scene| info::wants(scene, &all);
            engine.want("cards", self.now.version, &self.now.scene, time, Urgency::Panel, wants);
        }
        let version = (
            self.now.version,
            version_of((engine.number(), mine)),
            time.frame.to_bits(),
        );
        let (of, shown, units) = (engine.clone(), cards.clone(), self.units.clone());
        self.nodes.infos.keep_up(&self.desk, "Cards", version, move |old, job| {
            let results = of.results("cards");
            Infos::of(&results.scene, &results, &shown, &units, old, job)
        });
        if cards.iter().any(|c| c.picture) {
            let beside = self.surfaces.get();
            self.nodes
                .pictures
                .keep_up(&self.desk, "Pictures", version, move |old, job| {
                    Pictures::of(&engine.results("cards"), &cards, &beside, old, &engine.bench(job))
                });
        }
    }

    /// What is said beside the mouse and in the corners.
    fn over_canvas(&mut self, ui: &mut Ui, id: Id, area: Rect, canvas: &Canvas) {
        if let Some((says, good)) = self.says(ui, canvas)
            && let Some([x, y]) = ui.mouse()
        {
            let w = ui.width(&says, Face::Plain, t::SMALL) + 16.0;
            let r = rect((x + 14.0).min(area.right() - w), y + 16.0, w, 24.0);
            ui.framed(r, t::PANEL, if good { t::EDGE } else { t::ERROR }, t::RADIUS);
            ui.label(
                r.shrink(8.0, 0.0),
                &says,
                Face::Plain,
                t::SMALL,
                if good { t::TEXT } else { t::ERROR },
            );
        }
        if let Some(Hit::Wire(wire) | Hit::Dot(wire, _)) = &self.nodes.hit
            && self.nodes.grab.is_none()
            && let Some([x, y]) = ui.mouse()
        {
            let scene = &self.now.scene;
            let out = scene.nodes().get(&wire.from).and_then(|n| scene.kind(n));
            let out = out.and_then(|k| k.outputs.iter().position(|o| o.id == wire.out));
            let infos = self.nodes.infos.get();
            let gives = infos.all.get(&wire.from).and_then(|i| i.outputs.get(out?));
            let mut text = format!("{} of {}", wire.out, scene.title(&wire.from));
            text += &format!("\ninto {} of {}", wire.into, scene.title(&wire.to));
            if let Some(gives) = gives.filter(|g| !g.is_empty()) {
                text += &format!("\n{gives}");
            }
            if wire.muted() {
                text += "\nMuted: nothing goes through";
            }
            let at = rect(x, y, 1.0, 1.0);
            ui.tip(
                id.and((&*wire.from, &*wire.out, &*wire.to, &*wire.into)),
                at,
                ui.over(area),
                &text,
            );
        }
        if self.canvases.still {
            let r = rect(area.x + 8.0, area.y + 8.0, 330.0_f32.min(area.w - 16.0), 26.0);
            ui.framed(r, t::PANEL, t::WARNING, t::RADIUS);
            let text = "Updates are off: results are how they were";
            ui.label(r.shrink(8.0, 0.0), text, Face::Plain, t::SMALL, t::WARNING);
        }
        if canvas.version > 0 && canvas.cards.is_empty() && self.nodes.finder.is_none() {
            let text = "Nothing here yet. Shift+A adds a node";
            ui.centered(area, text, Face::Plain, t::BODY, t::TEXT_OFF);
        }
    }

    /// All of the canvas, small, in the corner.
    /// Follows the mouse on it, and gives where it is, where the canvas starts in it, and how big that is.
    fn overview(&mut self, ui: &mut Ui, id: Id, area: Rect) -> Option<(Rect, [f32; 2], f32)> {
        if !self.nodes.map || area.w < 400.0 || area.h < 220.0 {
            return None;
        }
        let r = rect(area.right() - 208.0, area.bottom() - 138.0, 200.0, 130.0);
        let whole = self.nodes.sheet.get().whole;
        if whole.w <= 0.0 {
            return None;
        }
        let zoom = ((r.w - 12.0) / whole.w).min((r.h - 12.0) / whole.h);
        let [mx, my] = whole.middle();
        let [cx, cy] = r.middle();
        let from = [cx - mx * zoom, cy - my * zoom];
        let me = id.and("map");
        let touch = ui.touch(me, r);
        if touch.down
            && let Some([x, y]) = ui.mouse()
        {
            self.nodes.look_at([(x - from[0]) / zoom, (y - from[1]) / zoom]);
        }
        ui.say(me, Role::Group, "Overview", r, |_| {});
        Some((r, from, zoom))
    }

    fn node_bar(&mut self, ui: &mut Ui, mut bar: Rect, canvas: &Canvas) {
        let w = ui.label(bar, "Node Editor", Face::Strong, t::BODY, t::TEXT);
        bar.left(w + 12.0);
        self.menus(ui, &mut bar, &["Node"]);
        let button = |ui: &mut Ui, bar: &mut Rect, w: f32, label: &str| {
            let r = bar.cut_right(w + 4.0).center(w, 28.0);
            ui.button(Id::of(("node bar", label)), r, label, false)
        };
        if button(ui, &mut bar, 86.0, "Add Node") {
            let at = self.nodes.on_canvas(self.nodes.area.middle());
            self.nodes.finder = Some(Finder::new(What::Add(None), at));
            ui.again(0.0);
        }
        if button(ui, &mut bar, 86.0, "Frame All") {
            self.nodes.frame_all(canvas);
            ui.again(0.0);
        }
        if bar.w > 420.0 {
            let r = bar.cut_right(54.0).center(50.0, 28.0);
            let help = "Overview of the whole canvas";
            if ui.toggle(Id::of("node map"), r, "Map", help, self.nodes.map) {
                self.nodes.map = !self.nodes.map;
            }
            let r = bar.cut_right(64.0).center(60.0, 28.0);
            if ui.toggle(
                Id::of("node updates"),
                r,
                "Auto",
                "Work out every change at once",
                !self.canvases.still,
            ) {
                self.canvases.still = !self.canvases.still;
                ui.again(0.0);
            }
            if self.canvases.still && button(ui, &mut bar, 70.0, "Update") {
                self.canvases.but = Some(self.now.version);
                ui.again(0.0);
            }
            self.places_menu(ui, &mut bar);
            self.problems_menu(ui, &mut bar);
        }

        // where this is: the scene, and the groups it is in
        let mut path = vec![(None, "Scene".to_owned())];
        path.extend(canvas.path.iter().map(|(id, title)| (Some(id.clone()), title.clone())));
        if path.len() < 2 {
            return;
        }
        let last = path.len() - 1;
        for (i, (group, title)) in path.into_iter().enumerate() {
            let w = ui.width(&title, Face::Plain, t::BODY) + 16.0;
            if bar.w < w + 12.0 {
                break;
            }
            let r = bar.left(w).center(w, 26.0);
            let me = Id::of(("node path", i));
            let touch = ui.touch(me, r);
            if touch.hover && i != last {
                ui.fill(r, t::BUTTON, t::RADIUS);
            }
            let color = if i == last { t::TEXT } else { t::TEXT_SOFT };
            ui.centered(r, &title, Face::Plain, t::BODY, color);
            ui.say(me, Role::Link, &format!("Go to {title}"), r, |n| {
                n.add_action(orrastra_ui::accesskit::Action::Click);
            });
            if touch.clicked && i != last {
                self.enter(ui, group);
            }
            if i != last {
                let arrow = bar.left(12.0);
                ui.icon(arrow, "tria_right", 11.0, t::TEXT_FAINT);
            }
        }
        let asset = self.nodes.group.as_ref().and_then(|g| self.now.scene.group(g));
        if asset.is_some_and(|g| g.get("asset").is_some()) && bar.w > 210.0 {
            for (label, back) in [("Save Asset", false), ("Put Back", true)] {
                let r = bar.left(94.0).center(90.0, 28.0);
                if ui.button(Id::of(("asset", label)), r, label, false) {
                    self.desk.run(
                        "finish_asset_edit",
                        [("group", self.group_shown()), ("back", back.into())],
                    );
                }
            }
        }
    }

    /// The nodes that could not be worked out, to go to each.
    fn problems_menu(&mut self, ui: &mut Ui, bar: &mut Rect) {
        let (told, infos) = (self.told.get(), self.nodes.infos.get());
        let mut all: Vec<(&Name, &str)> = vec![];
        for (id, (wrong, why)) in told.wrong.iter().chain(&infos.wrong) {
            let known = self.now.scene.nodes().get(id).is_some() && !all.iter().take(100).any(|(k, _)| *k == id);
            if matches!(wrong, Wrong::Failed(_)) && known {
                all.push((id, why));
            }
        }
        if all.is_empty() {
            return;
        }
        all.sort();
        all.dedup_by_key(|(id, _)| *id);
        let text = match all.len() {
            1 => "1 problem".to_owned(),
            many => format!("{many} problems"),
        };
        let w = ui.width(&text, Face::Plain, t::BODY) + 20.0;
        let (id, r) = (Id::of("problems"), bar.cut_right(w + 4.0).center(w, 28.0));
        if ui.button(id, r, &text, false) {
            ui.open(id, r);
        }
        let texts: Vec<String> = all
            .iter()
            .take(50)
            .map(|(id, why)| {
                let line: String = why.chars().take(70).collect();
                format!("{}: {line}", self.now.scene.title(id))
            })
            .collect();
        let line = |text| Item {
            text,
            ..Item::default()
        };
        let items: Vec<Item> = texts.iter().map(|t| line(t)).collect();
        if let Some(i) = ui.menu(id, &items) {
            self.select_nodes(std::slice::from_ref(all[i].0), "new");
            self.nodes.follow = true;
        }
    }

    /// The places on the canvas that were given a name.
    fn places_menu(&mut self, ui: &mut Ui, bar: &mut Rect) {
        let (id, r) = (Id::of("bookmarks"), bar.cut_right(94.0).center(90.0, 28.0));
        if ui.button(id, r, "Bookmarks", false) {
            ui.open(id, r);
        }
        if !ui.is_open(id) {
            return;
        }
        let all = self
            .now
            .scene
            .graph("bookmarks")
            .and_then(Value::list)
            .unwrap_or_default();
        let read = |one: &Value| {
            let Value::Map(one) = one else { return None };
            let at: [f64; 2] = one.get("at")?.numbers()?;
            let zoom = one.get("zoom").and_then(Value::number).unwrap_or(1.0);
            Some((one.text("id")?.clone(), at, zoom as f32, one.text(GROUP).cloned()))
        };
        let all: Vec<_> = all.iter().filter_map(read).collect();
        let forget: Vec<String> = all.iter().map(|(name, ..)| format!("Forget {name}")).collect();
        let item = |text, line| Item {
            text,
            line,
            ..Item::default()
        };
        let mut items = vec![item("Bookmark This Place...", false)];
        items.extend(all.iter().enumerate().map(|(i, (name, ..))| item(name, i == 0)));
        items.extend(forget.iter().enumerate().map(|(i, text)| item(text, i == 0)));
        match ui.menu(id, &items) {
            Some(0) => self.keep_place(ui),
            Some(i) if i <= all.len() => {
                let (_, at, zoom, group) = all[i - 1].clone();
                if group != self.nodes.group {
                    self.enter(ui, group.filter(|g| self.now.scene.group(g).is_some()));
                }
                self.nodes.zoom = zoom.clamp(ZOOMS[0], ZOOMS[1]);
                self.nodes.look_at(on_canvas(at));
            }
            Some(i) => {
                let name = Value::Text(all[i - 1 - all.len()].0.clone());
                self.desk.run("bookmark_nodes", [("name", name)]);
            }
            None => {}
        }
    }

    /// What the right button opens: what can be done with what is under the mouse.
    fn menu_on_nodes(&mut self, ui: &mut Ui, id: Id, canvas: &Arc<Canvas>) {
        if !ui.is_open(id) {
            return;
        }
        const LINE: &str = "";
        let scene = self.now.scene.clone();
        let on = self.nodes.menu_on.clone();
        let mut all: Vec<&'static str> = match &on {
            Some(Hit::Wire(_) | Hit::Dot(..)) => vec!["~dot", "~straight", LINE, "~mute wire", "~cut wire"],
            Some(Hit::Note(_)) => vec![
                "~rename",
                "color_nodes",
                LINE,
                "copy_nodes",
                "~duplicate",
                LINE,
                "delete_nodes",
            ],
            Some(Hit::Frame(_)) => vec!["~rename", "color_nodes", "fold_nodes", LINE, "delete_nodes"],
            Some(Hit::Corner(_)) | None => vec![
                "~add",
                "~paste",
                LINE,
                "select_all_nodes",
                "invert_nodes",
                "arrange_nodes",
                LINE,
                "~bookmark",
                "~all",
            ],
            Some(Hit::Plug(p, _)) => {
                self.nodes.menu_on = Some(Hit::Card(p.node.clone()));
                vec!["hide_sockets"]
            }
            Some(_) => vec![
                "~preview",
                "show_node",
                "object_from_nodes",
                LINE,
                "~rename",
                "~swap",
                "comment_nodes",
                "color_nodes",
                LINE,
                "mute_nodes",
                "fold_nodes",
                "show_all_settings",
                "hide_sockets",
                "show_pictures",
                LINE,
                "copy_nodes",
                "~duplicate",
                "detach_nodes",
                "group_nodes",
                "frame_nodes",
                LINE,
                "dissolve_nodes",
                "delete_nodes",
            ],
        };
        if let Some(Hit::Head(of) | Hit::Card(of) | Hit::Side(of, _)) = &on {
            let group = scene.group(of);
            let asset = scene.nodes().get(of).is_some_and(|n| scene.asset(n).is_some());
            if group.is_some() || asset {
                all.insert(0, "~open");
            }
            if group.is_some() {
                all.splice(1..1, ["ungroup_nodes", "create_asset", LINE]);
            }
        }
        if on.is_none() && self.nodes.group.is_some() {
            all.extend([LINE, "~leave"]);
        }
        let mut items: Vec<Item> = vec![];
        let mut lines: Vec<&'static str> = vec![];
        let mut line = false;
        for what in all {
            let (text, keys, off) = match what {
                LINE => {
                    line = true;
                    continue;
                }
                "~open" => ("Open", "Tab", None),
                "~leave" => ("Leave the Group", "Ctrl+Tab", None),
                "~preview" => ("Preview in the View", "Ctrl+Shift+Click", None),
                "~rename" if matches!(on, Some(Hit::Note(_))) => ("Edit the Text", "F2", None),
                "~rename" => ("Rename", "F2", None),
                "~swap" => ("Change into...", "Shift+S", None),
                "~duplicate" => ("Duplicate", "Shift+D", None),
                "~add" => ("Add Node...", "Shift+A", None),
                "~paste" => ("Paste", "Ctrl+V", None),
                "~bookmark" => ("Bookmark This Place...", "B", None),
                "~all" => ("Frame All", "Home", None),
                "~dot" => ("Add a Dot", "Shift+Right drag", None),
                "~straight" => ("Take Its Dots Away", "", None),
                "~mute wire" => ("Mute", "M", None),
                "~cut wire" => ("Cut", "X", None),
                id => match command(id) {
                    Some(c) => (c.name, self.chosen.key(c), (c.refuses)(&self.now)),
                    None => continue,
                },
            };
            items.push(Item {
                text,
                keys,
                off,
                line: std::mem::take(&mut line),
                ..Item::default()
            });
            lines.push(what);
        }
        let Some(i) = ui.menu(id, &items) else { return };
        let at = self.nodes.menu_at;
        let of = match &on {
            Some(Hit::Head(of) | Hit::Card(of) | Hit::Side(of, _) | Hit::Frame(of) | Hit::Note(of)) => Some(of.clone()),
            _ => None,
        };
        match (lines[i], on, of) {
            ("~open", _, Some(of)) => drop(self.open_inside(ui, &of)),
            ("~leave", ..) => self.leave_group(ui),
            ("~preview", _, Some(of)) => self.preview(&of),
            ("~rename", _, Some(of)) => self.nodes.renames = Some(of),
            ("~swap", ..) => self.nodes.finder = Some(Finder::new(What::Swap, at)),
            ("~add", ..) => self.nodes.finder = Some(Finder::new(What::Add(None), at)),
            ("~duplicate", ..) => self.carry_copies(ui, false),
            ("~paste", ..) => self.paste_here(at),
            ("~bookmark", ..) => self.keep_place(ui),
            ("~all", ..) => self.nodes.frame_all(canvas),
            (what, Some(Hit::Wire(wire) | Hit::Dot(wire, _)), _) => self.wire_does(canvas, what, wire, at),
            (id, ..) => self.go(ui, id),
        }
        ui.again(0.0);
    }
}
