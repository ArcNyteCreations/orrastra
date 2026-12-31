// SPDX-License-Identifier: GPL-3.0-or-later
//! The node editor. Cards and wires lie on a sheet that a job draws once for each scene; moving over it costs nothing, however
//! many there are. Only the words on cards near enough to read are written for each picture.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_core::{CARD_WIDTH, Editor, Job, LINE, NodeCard, Reading, SPREAD, Seen};
use orrastra_nodes::Wrong;
use orrastra_scene::{Name, Socket, Value, is_id, kind};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Color, Cursor, Face, Id, Quad, Rect, Sheet, Ui, rect, theme as t};

use crate::panels::LEAD;
use crate::{Inside, Worked};

const TITLE: f32 = LINE + 4.0;
const WORDS: f32 = 0.5; // smaller than this, words can't be read
const FAR: f32 = 0.2;
const FARTHEST: f32 = 0.03;
const PLUG: f32 = 5.0;

#[derive(Default)]
pub struct Nodes {
    pub area: Rect,
    /// Where the canvas starts in the area, and how big it is.
    at: [f32; 2],
    zoom: f32,
    grab: Option<Grab>,
    /// Something else was picked: the editor goes there.
    pub follow: bool,
    /// It stays where it is, whatever is picked.
    pub pinned: bool,
}

/// All cards, drawn once for every node editor there is.
pub type NodeSheet = Worked<Drawn>;

/// The same cards three times: whole, as plain blocks for when they are too small for more, and as blocks with only a few lines
/// for wires, for when hundreds of wires would lie on each other.
pub struct Drawn {
    near: Arc<Sheet>,
    far: Arc<Sheet>,
    farthest: Arc<Sheet>,
}

impl Default for Drawn {
    fn default() -> Drawn {
        let none = Arc::new(Sheet { quads: vec![] });
        Drawn {
            near: none.clone(),
            far: none.clone(),
            farthest: none,
        }
    }
}

/// What the mouse holds.
enum Grab {
    /// The picked cards, and how far they went.
    Cards {
        number: u64,
        by: [f32; 2],
        went: bool,
        /// Clicked, though more are picked: when it isn't dragged, only this one is meant.
        alone: Option<Name>,
    },
    /// A wire from this output of a card. It was in that input before.
    Wire {
        from: (Name, Name),
        was: Option<(Name, Name)>,
        at: [f32; 2],
    },
    Box,
}

/// The old app's families, each with its color.
fn color(group: &str) -> Color {
    Color::hex(match group {
        "geometry" | "terrain" | "windows" | "plants" | "village" | "scatter" => 0x3fd494,
        "material" | "field" | "paint" | "skin" => 0xc48cff,
        "source" | "particles" | "effects" => 0xff6bb0,
        "gas" | "zone" | "simulation" | "solver" => 0x5c7cff,
        "hair" => 0xbca275,
        "output" => 0xeef2f7,
        _ => 0x9eb5d0,
    })
}

/// Red for what failed itself.
pub fn shade(wrong: &Wrong) -> Color {
    match wrong {
        Wrong::Failed(_) => t::ERROR,
        _ => t::WARNING,
    }
}

fn place(card: &NodeCard) -> Rect {
    rect(card.at[0], card.at[1], CARD_WIDTH, card.height())
}

/// The points of a wire.
fn curve(a: [f32; 2], b: [f32; 2]) -> impl Iterator<Item = [[f32; 2]; 2]> {
    let pull = ((b[0] - a[0]).abs() * 0.5).clamp(20.0, 120.0);
    let point = move |i: u8| {
        let s = f32::from(i) / 12.0;
        let r = 1.0 - s;
        let (x1, x2) = (a[0] + pull, b[0] - pull);
        let x = r * r * r * a[0] + 3.0 * r * r * s * x1 + 3.0 * r * s * s * x2 + s * s * s * b[0];
        let y = (r * r * r + 3.0 * r * r * s) * a[1] + (3.0 * r * s * s + s * s * s) * b[1];
        [x, y]
    };
    (0..12).map(move |i| [point(i), point(i + 1)])
}

/// Wires so far away that what lies within `CLOSE` of each other looks like one. In a sheet that is all one long column each spot
/// had a thousand wires on it, and a good card needed 20 ms for them.
fn merged(wires: impl Iterator<Item = [[f32; 2]; 2]>) -> Vec<Quad> {
    const CLOSE: f32 = 32.0; // a pixel at `FARTHEST`
    const MOST: i64 = 1000; // tracks for one wire; a card can lie anywhere
    let line = |a, b| Quad::line(a, b, 1.5, t::TEXT_FAINT.thin(0.8));
    let mut quads = vec![];
    // The steep ones by column, the others by row: from where to where each is covered.
    let mut tracks: HashMap<(usize, i32), Vec<[f32; 2]>> = HashMap::new();
    for [a, b] in wires {
        let across = usize::from((b[0] - a[0]).abs() > (b[1] - a[1]).abs());
        let along = 1 - across;
        let (a, b) = if a[across] <= b[across] { (a, b) } else { (b, a) };
        let [first, last] = [a, b].map(|p| (p[across] / CLOSE).floor() as i32);
        if i64::from(last) - i64::from(first) > MOST {
            quads.push(line(a, b));
            continue;
        }
        let slope = (b[along] - a[along]) / (b[across] - a[across]).max(1e-3);
        for track in first..=last {
            let end = |x: f32| a[along] + (x.clamp(a[across], b[across]) - a[across]) * slope;
            let (from, to) = (end(track as f32 * CLOSE), end((track + 1) as f32 * CLOSE));
            let (from, to) = if first == last {
                (a[along], b[along])
            } else {
                (from, to)
            };
            tracks
                .entry((across, track))
                .or_default()
                .push([from.min(to), from.max(to)]);
        }
    }
    for ((across, track), mut spans) in tracks {
        spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let middle = (track as f32 + 0.5) * CLOSE;
        let mut whole: Vec<[f32; 2]> = vec![];
        for span in spans {
            match whole.last_mut() {
                Some(last) if span[0] <= last[1] + CLOSE => last[1] = last[1].max(span[1]),
                _ => whole.push(span),
            }
        }
        quads.extend(whole.into_iter().map(|span| {
            let [a, b] = span.map(|x| if across == 0 { [middle, x] } else { [x, middle] });
            line(a, b)
        }));
    }
    quads
}

fn draw(reading: &Reading, job: &Job) -> Result<Drawn> {
    let mut quads = Vec::with_capacity(reading.wires.len() * 12 + reading.cards.len() * 6);
    let plug = |card: &NodeCard, output, i| {
        let at = card.plug(output, i);
        [card.at[0] + at[0], card.at[1] + at[1]]
    };
    let ends = |[from, out, to, into]: &[u32; 4]| {
        let (a, b) = (&reading.cards[*from as usize], &reading.cards[*to as usize]);
        [plug(a, true, *out), plug(b, false, *into)]
    };
    for (i, wire) in reading.wires.iter().enumerate() {
        if i % 1024 == 0 {
            job.check()?;
        }
        let [a, b] = ends(wire);
        quads.extend(curve(a, b).map(|[a, b]| Quad::line(a, b, 1.5, t::TEXT_FAINT.thin(0.8))));
    }
    let mut blocks = quads.clone();
    let mut few = merged(reading.wires.iter().map(ends));
    for (i, card) in reading.cards.iter().enumerate() {
        if i % 1024 == 0 {
            job.check()?;
        }
        let r = place(card);
        let color = color(&card.group);
        blocks.push(Quad::plain(r, color.thin(0.75)));
        few.push(Quad::plain(r, color.thin(0.75)));
        quads.push(Quad::shadow(r, t::SHADOW, t::PANEL_RADIUS, 6.0));
        quads.push(Quad::plain(r, t::CARD).round(t::PANEL_RADIUS).border(t::EDGE, 1.0));
        let head = rect(r.x + 1.0, r.y + 1.0, r.w - 2.0, TITLE - 1.0);
        quads.push(
            Quad::plain(head, color.thin(0.42))
                .round(t::PANEL_RADIUS - 1.0)
                .fade(color.thin(0.2)),
        );
        quads.push(Quad::plain(rect(r.x, r.y + 5.0, 3.0, r.h - 10.0), color).round(1.5));
        for (output, many) in [(false, card.inputs.len()), (true, card.outputs.len())] {
            for i in 0..many as u32 {
                let [x, y] = plug(card, output, i);
                let dot = rect(x - PLUG, y - PLUG, PLUG * 2.0, PLUG * 2.0);
                quads.push(Quad::plain(dot, color).round(PLUG).border(t::APP, 1.5));
            }
        }
    }
    Ok(Drawn {
        near: Arc::new(Sheet { quads }),
        far: Arc::new(Sheet { quads: blocks }),
        farthest: Arc::new(Sheet { quads: few }),
    })
}

impl Nodes {
    /// Another editor that looks at the same place.
    pub fn alike(&self) -> Nodes {
        Nodes {
            at: self.at,
            zoom: self.zoom,
            pinned: self.pinned,
            ..Nodes::default()
        }
    }

    fn on_screen(&self, r: Rect) -> Rect {
        let z = self.zoom;
        let x = self.area.x + self.at[0] + r.x * z;
        rect(x, self.area.y + self.at[1] + r.y * z, r.w * z, r.h * z)
    }

    fn on_canvas(&self, p: [f32; 2]) -> [f32; 2] {
        let from = [self.area.x + self.at[0], self.area.y + self.at[1]];
        [(p[0] - from[0]) / self.zoom, (p[1] - from[1]) / self.zoom]
    }

    /// Puts these cards in the middle.
    fn frame<'a>(&mut self, cards: impl Iterator<Item = &'a Arc<NodeCard>>) {
        let mut all: Option<[f32; 4]> = None;
        for card in cards {
            let r = place(card);
            let [a, b, c, d] = all.unwrap_or([r.x, r.y, r.right(), r.bottom()]);
            all = Some([a.min(r.x), b.min(r.y), c.max(r.right()), d.max(r.bottom())]);
        }
        let Some([a, b, c, d]) = all else { return };
        let (w, h) = (self.area.w, self.area.h);
        self.zoom = (w / (c - a + 60.0)).min(h / (d - b + 60.0)).clamp(0.005, 1.0);
        self.at = [w / 2.0 - (a + c) / 2.0 * self.zoom, h / 2.0 - (b + d) / 2.0 * self.zoom];
    }
}

impl Inside {
    /// Whether "frame" means the node editor: the mouse is over it.
    pub fn frames_nodes(&self, ui: &Ui) -> bool {
        matches!(self.here(ui), Some((_, Editor::Nodes)))
    }

    pub fn node_editor(&mut self, ui: &mut Ui, mut area: Rect) {
        ui.fill(area, t::PANEL, t::PANEL_RADIUS);
        let mut bar = area.top(38.0).shrink(10.0, 0.0);
        bar.left(LEAD - 10.0);
        let w = ui.label(bar, "Node Editor", Face::Strong, t::BODY, t::TEXT);
        bar.left(w + 12.0);
        self.menus(ui, &mut bar, &["Node"]);
        // where there is no room for them, the search and Home do the same
        let room = bar.w > 184.0;
        if room
            && ui.button(
                Id::of("add node"),
                bar.cut_right(90.0).center(86.0, 28.0),
                "Add Node",
                false,
            )
        {
            self.go(ui, "search");
        }
        if room
            && ui.button(
                Id::of("frame nodes"),
                bar.cut_right(90.0).center(86.0, 28.0),
                "Frame All",
                false,
            )
        {
            self.nodes.frame(self.reading.cards.iter());
            ui.again(0.0);
        }
        let mut area = area.shrink(5.0, 0.0);
        area.cut_bottom(5.0);
        ui.fill(area, t::CANVAS, 0.0);

        let reading = self.reading.clone();
        let drawn = reading.clone();
        self.node_sheet
            .keep_up(&self.desk, "Nodes", (reading.version, 0, 0), move |_, job| {
                draw(&drawn, job)
            });
        let fresh = self.nodes.zoom == 0.0;
        self.nodes.area = area;
        let card = |n: &Name| reading.places.get(n).map(|i| &reading.cards[*i as usize]);
        if self.frames_nodes(ui) && self.look.frame.is_some() {
            self.look.nodes_seen = self.look.frame.take();
        }
        let seen = self.look.nodes_seen.take();
        if fresh || seen == Some(Seen::All) {
            self.nodes.zoom = 1.0;
            self.nodes.frame(reading.cards.iter());
        }
        let framed = seen == Some(Seen::Picked);
        let follow = std::mem::take(&mut self.nodes.follow) && !self.nodes.pinned;
        // Picked in the list or the view: the editor goes there, unless the card is seen already.
        let hidden = || {
            let last = self.now.nodes.last().and_then(card)?;
            let r = self.nodes.on_screen(place(last));
            (area.both(&r) != r || self.nodes.zoom < WORDS).then_some(())
        };
        if framed || (follow || fresh) && self.nodes.grab.is_none() && hidden().is_some() {
            self.nodes.frame(self.now.nodes.iter().filter_map(card));
        }

        let id = Id::of("nodes");
        let label = format!("Node Editor, {} nodes", reading.cards.len());
        ui.group(id, Role::Group, &label, area, |ui| {
            ui.within(area, |ui| {
                self.mouse_on_nodes(ui, id, area, &reading);
                let nodes = &self.nodes;
                let at = [area.x + nodes.at[0], area.y + nodes.at[1]];
                let drawn = self.node_sheet.get();
                let sheet = match nodes.zoom {
                    ..FARTHEST => &drawn.farthest,
                    ..FAR => &drawn.far,
                    _ => &drawn.near,
                };
                ui.sheet(sheet, area, at, nodes.zoom);
                self.cards(ui, id, &reading);
            });
        });
    }

    /// What is on top of the sheet: words, what is picked, and what the mouse holds.
    fn cards(&self, ui: &mut Ui, id: Id, reading: &Reading) {
        let (nodes, area, z) = (&self.nodes, self.nodes.area, self.nodes.zoom);
        let card = |n: &Name| reading.places.get(n).map(|i| &reading.cards[*i as usize]);
        for name in self.now.nodes.iter() {
            let Some(r) = card(name).map(|c| nodes.on_screen(place(c))) else {
                continue;
            };
            if area.both(&r).w > 0.0 {
                let last = self.now.nodes.last() == Some(name);
                let edge = if last { t::VALUE } else { t::AMBER };
                let around = Quad::plain(ui.px(r.inside(-1.5)), Color::NONE).round(ui.at(t::PANEL_RADIUS * z + 1.5));
                ui.quad(around.border(edge, ui.at(2.0)));
            }
        }
        let told = self.told.get();
        for (name, (wrong, _)) in &told.wrong {
            let Some(r) = card(name).map(|c| nodes.on_screen(place(c))) else {
                continue;
            };
            let color = shade(wrong);
            if area.both(&r).w <= 0.0 || self.is_picked.contains(name) {
                continue;
            }
            let around = Quad::plain(ui.px(r), Color::NONE).round(ui.at(t::PANEL_RADIUS * z));
            ui.quad(around.border(color, ui.at(1.5)));
        }
        if z >= WORDS {
            let size = |s: f32| s * z;
            for c in reading.cards.iter() {
                let r = nodes.on_screen(place(c));
                if area.both(&r).w <= 0.0 || area.both(&r).h <= 0.0 {
                    continue;
                }
                let line = |i: f32| rect(r.x + 10.0 * z, r.y + (LINE * i + 4.0) * z, r.w - 20.0 * z, LINE * z);
                let title = rect(r.x + 10.0 * z, r.y, r.w - 18.0 * z, TITLE * z);
                let w = ui.label(title, &c.title, Face::Strong, size(t::SMALL), t::VALUE);
                let mut rest = title;
                rest.left(w + 8.0 * z);
                // an id says nothing to a person
                if rest.w > 30.0 * z && !is_id(&c.name) {
                    ui.label(rest, &c.name, Face::Plain, size(11.0), t::TEXT_FAINT);
                }
                for (i, input) in c.inputs.iter().enumerate() {
                    ui.label(line(i as f32 + 1.0), input, Face::Plain, size(11.0), t::TEXT_SOFT);
                }
                for (i, output) in c.outputs.iter().enumerate() {
                    let mut l = line(i as f32 + 1.0);
                    let w = ui.width(output, Face::Plain, size(11.0));
                    ui.label(l.cut_right(w), output, Face::Plain, size(11.0), t::TEXT_SOFT);
                }
                let first = 1 + c.inputs.len().max(c.outputs.len());
                for (i, (name, value)) in c.settings.iter().enumerate() {
                    let mut l = line((first + i) as f32);
                    let mut value_at = l.cut_right(88.0 * z);
                    ui.fill(value_at.shrink(0.0, 2.0 * z), t::INPUT, 3.0 * z);
                    value_at = value_at.shrink(4.0 * z, 0.0);
                    ui.label(l, name, Face::Plain, size(11.0), t::TEXT_FAINT);
                    let w = ui.width(value, Face::Mono, size(11.0)).min(value_at.w);
                    ui.label(value_at.cut_right(w), value, Face::Mono, size(11.0), t::VALUE);
                }
                let why = told.wrong.get(&c.name);
                if let Some((wrong, why)) = why {
                    let under = rect(r.x + 4.0 * z, r.bottom() + 2.0 * z, r.w - 4.0 * z, LINE * z);
                    ui.label(under, why, Face::Plain, size(11.0), shade(wrong));
                    ui.tip(id.and((&*c.name, "why")), r, ui.over(r) && nodes.grab.is_none(), why);
                }
                let label = format!("{} {}", c.title, c.name);
                ui.say(id.and(&*c.name), Role::ListItem, &label, r, |n| {
                    n.set_selected(self.nodes_picked.contains(&c.name));
                    if let Some((_, why)) = why {
                        n.set_description(why.as_str());
                    }
                });
            }
        }
        match (&nodes.grab, ui.mouse()) {
            (Some(Grab::Wire { at, .. }), Some(mouse)) => {
                let a = nodes.on_screen(rect(at[0], at[1], 0.0, 0.0));
                for [a, b] in curve([a.x, a.y], mouse) {
                    ui.line(a, b, 2.0, t::AMBER);
                }
            }
            (Some(Grab::Box), Some(mouse)) => {
                let from = ui.start;
                let low = [from[0].min(mouse[0]), from[1].min(mouse[1])];
                let r = rect(low[0], low[1], (from[0] - mouse[0]).abs(), (from[1] - mouse[1]).abs());
                ui.framed(r, t::TEXT.thin(0.08), t::TEXT.thin(0.7), 0.0);
            }
            _ => {}
        }
    }

    /// What there is to say about the node under the mouse: its name first.
    pub fn node_help(&self, ui: &Ui) -> Option<String> {
        let mouse = ui.mouse().filter(|m| self.nodes.area.has(*m))?;
        let at = self.nodes.on_canvas(mouse);
        let card = self.reading.cards.iter().rev().find(|c| place(c).has(at))?;
        let node = self.now.scene.nodes().get(&card.name)?;
        let Some(kind) = kind(&node.kind) else {
            return Some(format!(
                "{}\nOrrastra doesn't have this type yet. It is kept as it is",
                card.title
            ));
        };
        let mut lines = vec![kind.name.to_string(), format!("A node of the group {}", kind.group)];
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

    fn mouse_on_nodes(&mut self, ui: &mut Ui, id: Id, area: Rect, reading: &Reading) {
        let touch = ui.touch(id, area);
        let Some(mouse) = ui.mouse() else { return };
        let wheel = ui.wheel_over(area);
        if wheel[1] != 0.0 {
            let before = self.nodes.on_canvas(mouse);
            self.nodes.zoom = (self.nodes.zoom * 1.15f32.powf(wheel[1])).clamp(0.005, 2.0);
            let z = self.nodes.zoom;
            self.nodes.at = [mouse[0] - area.x - before[0] * z, mouse[1] - area.y - before[1] * z];
        }
        let moved = ui.moved();
        if touch.down && !touch.pressed && (ui.held(Button::Middle) || ui.held(Button::Left) && ui.input.alt) {
            self.nodes.at = [self.nodes.at[0] + moved[0], self.nodes.at[1] + moved[1]];
            ui.asks.cursor = Cursor::Grab;
            return;
        }
        let at = self.nodes.on_canvas(mouse);
        let asks = touch.pressed && ui.pressed(Button::Right) && !ui.input.alt;
        if asks || touch.hover && (ui.key("ContextMenu") || ui.key("Shift+F10")) {
            // what is not picked yet is picked first
            match reading.cards.iter().rev().find(|c| place(c).has(at)) {
                Some(c) if self.nodes_picked.contains(&c.name) => {}
                Some(c) => self.select_nodes(std::slice::from_ref(&c.name), "new"),
                None => self.select_nodes(&[], "new"),
            }
            self.front = self.window; // it is shown there
            ui.ids_of(0, |ui| ui.open_at_mouse(Id::of("node menu")));
        }
        let near = |c: &NodeCard| {
            let r = place(c);
            r.inside(-PLUG).has(at)
        };
        let plug = |only: Option<bool>| {
            let mut found = None;
            for c in reading.cards.iter().filter(|c| near(c)) {
                for (output, all) in [(false, &c.inputs), (true, &c.outputs)] {
                    for (i, name) in all.iter().enumerate().filter(|_| only.is_none_or(|o| o == output)) {
                        let p = c.plug(output, i as u32);
                        let p = [c.at[0] + p[0], c.at[1] + p[1]];
                        // a dropped wire takes the whole line of an input
                        let hit = (p[0] - at[0]).hypot(p[1] - at[1]) < 9.0
                            || only.is_some() && (p[1] - at[1]).abs() < LINE / 2.0;
                        if hit {
                            found = Some((c, output, name, p));
                        }
                    }
                }
            }
            found
        };
        if touch.pressed && ui.held(Button::Left) && !ui.input.alt {
            let card = reading.cards.iter().rev().find(|c| place(c).has(at));
            self.nodes.grab = Some(match (plug(None).filter(|_| self.nodes.zoom > 0.3), card) {
                (Some((c, true, name, p)), _) => Grab::Wire {
                    from: (c.name.clone(), name.clone()),
                    was: None,
                    at: p,
                },
                (Some((c, false, name, _)), _) => {
                    // takes the wire out of the input it is in
                    let wire = self.now.scene.wires_in(&c.name).find(|w| w.into == *name);
                    let start = wire.and_then(|w| {
                        let from = &reading.cards[*reading.places.get(&w.from)? as usize];
                        let p = from.plug(true, from.outputs.iter().position(|o| *o == w.out)? as u32);
                        Some(((w.from.clone(), w.out.clone()), [from.at[0] + p[0], from.at[1] + p[1]]))
                    });
                    match start {
                        Some((from, at)) => Grab::Wire {
                            from,
                            was: Some((c.name.clone(), name.clone())),
                            at,
                        },
                        None => Grab::Box,
                    }
                }
                (None, Some(c)) => {
                    let more = ui.input.shift || ui.input.ctrl;
                    if more || !self.nodes_picked.contains(&c.name) {
                        self.select_nodes(std::slice::from_ref(&c.name), if more { "toggle" } else { "new" });
                    }
                    let many = !more && self.nodes_picked.contains(&c.name) && self.nodes_picked.len() > 1;
                    Grab::Cards {
                        alone: many.then(|| c.name.clone()),
                        number: (1 << 62) + ui.drag,
                        by: [0.0; 2],
                        went: false,
                    }
                }
                (None, None) => Grab::Box,
            });
            ui.drag += 1;
        }
        let zoom = self.nodes.zoom;
        if let Some(Grab::Cards { number, by, went, .. }) = &mut self.nodes.grab
            && !touch.pressed
            && moved != [0.0; 2]
        {
            *by = [by[0] + moved[0] / zoom, by[1] + moved[1] / zoom];
            *went |= (by[0] * zoom).hypot(by[1] * zoom) > self.look.navigation.drags;
            if *went {
                let to = [0, 1].map(|i| f64::from((by[i] / SPREAD[i]).round()));
                self.desk.ask(orrastra_core::Ask {
                    id: "move_nodes".into(),
                    args: [("by".into(), Value::from([to[0], to[1], 0.0]))].into_iter().collect(),
                    drag: Some(*number),
                });
            }
        }
        if ui.held(Button::Left) {
            return;
        }
        match self.nodes.grab.take() {
            Some(Grab::Wire { from, was, .. }) => {
                let to = plug(Some(false)).map(|(c, _, name, _)| (c.name.clone(), name.clone()));
                if was == to {
                    return;
                }
                if let Some((node, input)) = was {
                    self.desk.run(
                        "disconnect",
                        [("target", Value::Text(node)), ("input", Value::Text(input))],
                    );
                }
                if let Some((node, input)) = to {
                    let args = [
                        ("source", Value::Text(from.0)),
                        ("output", Value::Text(from.1)),
                        ("target", Value::Text(node)),
                        ("input", Value::Text(input)),
                    ];
                    self.desk.run("connect", args);
                }
            }
            Some(Grab::Cards {
                went: false,
                alone: Some(name),
                ..
            }) => self.select_nodes(&[name], "new"),
            Some(Grab::Box) => {
                let start = self.nodes.on_canvas(ui.start);
                let r = rect(
                    start[0].min(at[0]),
                    start[1].min(at[1]),
                    (start[0] - at[0]).abs(),
                    (start[1] - at[1]).abs(),
                );
                let inside = |c: &&Arc<NodeCard>| {
                    let p = place(c);
                    let b = r.both(&p);
                    b.w > 0.0 && b.h > 0.0
                };
                let found: Vec<Name> = if r.w.max(r.h) * zoom > self.look.navigation.drags {
                    reading.cards.iter().filter(inside).map(|c| c.name.clone()).collect()
                } else {
                    vec![]
                };
                let how = if ui.input.shift { "more" } else { "new" };
                if !(found.is_empty() && (how == "more" || self.now.nodes.is_empty())) {
                    self.select_nodes(&found, how);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    /// This once took all the memory.
    #[test]
    fn a_card_can_lie_very_far_away() {
        let wires = [
            [[0.0, 0.0], [3e9, 4e9]],
            [[0.0, 0.0], [10.0, 90.0]],
            [[0.0, 0.0], [10.0, 90.0]],
        ];
        assert_eq!(super::merged(wires.into_iter()).len(), 2);
    }
}
