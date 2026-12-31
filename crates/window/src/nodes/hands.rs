// SPDX-License-Identifier: GPL-3.0-or-later
//! What the mouse and the keys do in the node editor. A drag is one step to undo, whatever it ends in: each thing asked of the
//! scene while it goes on takes the place of the one before.

use std::collections::HashSet;
use std::sync::Arc;

use orrastra_core::{Ask, CARD_WIDTHS, Canvas, NodeCard, Plug, ROW, SPREAD, TITLE, command, in_file};
use orrastra_scene::{Name, Scene, Value, Wire};
use orrastra_ui::{Button, Color, Cursor, Id, Rect, Ui, rect, theme as t};

use super::cards::PLUG;
use super::find::{Finder, What};
use super::sheet::{curve, place};
use super::{WORDS, wire_of};
use crate::{Inside, names};

/// What is under the mouse.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    /// An input or an output, and whether it is one.
    Plug(Plug, bool),
    /// The side of a card, the left one or the right one.
    Side(Name, bool),
    /// The corner of a frame or a note.
    Corner(Name),
    Head(Name),
    Card(Name),
    Frame(Name),
    Note(Name),
    Wire(Arc<Wire>),
    Dot(Arc<Wire>, usize),
}

/// What the mouse holds.
pub enum Grab {
    Pan,
    Carry(Carry),
    Wire(Pull),
    Box,
    Line {
        points: Vec<[f32; 2]>,
        what: Line,
    },
    Wide {
        nodes: Vec<Name>,
        left: bool,
        width: f32,
        number: u64,
    },
    Corner {
        id: Name,
        note: bool,
        area: [f32; 4],
        number: u64,
    },
    Dot {
        wire: Arc<Wire>,
        dot: usize,
        number: u64,
    },
}

/// What a line drawn over wires does to them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Cut,
    Mute,
    Dot,
}

impl Line {
    pub fn color(self) -> Color {
        match self {
            Line::Cut => t::ERROR,
            Line::Mute => t::WARNING,
            Line::Dot => t::AMBER,
        }
    }
}

/// Cards that go with the mouse: those that are picked, copies of them, or a new one.
pub struct Carry {
    command: &'static str,
    args: Vec<(&'static str, Value)>,
    number: u64,
    /// Where the mouse took hold, on the canvas, and how far it came.
    start: [f32; 2],
    by: [f32; 2],
    went: bool,
    /// No button is held: a click puts them down.
    free: bool,
    /// The mouse was on the canvas. One that begins with a button beside it waits for that where it is.
    came: bool,
    /// Clicked, though more are picked: when it isn't dragged, only this one is meant.
    alone: Option<Name>,
    /// The only node that is carried, which can go on a wire: its card as it was.
    one: Option<Arc<NodeCard>>,
    /// Where a new one goes.
    new_at: Option<[f32; 2]>,
    /// The frame it would go into.
    pub frame: Option<Name>,
}

/// A wire that is held at one end: the other end, or the ends of several.
pub struct Pull {
    pub node: Name,
    pub socket: Name,
    pub output: bool,
    pub carries: Name,
    pub starts: Vec<[f32; 2]>,
    /// The wires that were there before.
    was: Vec<Arc<Wire>>,
}

/// This near to the edge of the canvas, what is held pushes it on.
const EDGE: f32 = 26.0;

fn far(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How far a point is from a line between two others.
fn beside(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (way, to) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let long = (way[0] * way[0] + way[1] * way[1]).max(1e-6);
    let on = ((way[0] * to[0] + way[1] * to[1]) / long).clamp(0.0, 1.0);
    (to[0] - way[0] * on).hypot(to[1] - way[1] * on)
}

fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let side = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

/// A wire as commands name it.
fn ends(wire: &Wire) -> Value {
    Value::List(
        [&wire.from, &wire.out, &wire.to, &wire.into]
            .map(|n| Value::Text(n.clone()))
            .into(),
    )
}

fn wires(all: &[Arc<Wire>]) -> Value {
    Value::List(all.iter().map(|w| ends(w)).collect())
}

fn dots_of(all: &[[f32; 2]]) -> Value {
    Value::List(all.iter().map(|d| Value::from(in_file(*d).map(f64::round))).collect())
}

/// Whether one node hangs on another. Looks at some thousands at most: the scene says it for certain when the wire is there.
fn hangs_on(scene: &Scene, node: &Name, on: &Name) -> bool {
    let (mut left, mut seen) = (vec![node], HashSet::new());
    while let Some(at) = left.pop() {
        if at == on {
            return true;
        }
        if seen.len() < 5000 && seen.insert(at) {
            left.extend(scene.wires_in(at).map(|w| &w.from));
        }
    }
    false
}

impl Pull {
    /// Why this wire can't go here, if so.
    fn refused(&self, scene: &Scene, plug: &Plug, output: bool) -> Option<String> {
        if output == self.output {
            return Some(format!(
                "{} is an {} too",
                plug.label,
                if output { "output" } else { "input" }
            ));
        }
        if plug.carries != self.carries {
            let (gives, takes) = if output {
                (&plug.carries, &self.carries)
            } else {
                (&self.carries, &plug.carries)
            };
            return Some(format!("{gives} doesn't go into {takes}"));
        }
        let ends = if output {
            (&plug.node, &self.node)
        } else {
            (&self.node, &plug.node)
        };
        hangs_on(scene, ends.0, ends.1).then(|| "This wire would make a loop".into())
    }
}

impl Inside {
    /// What is under a place of the canvas.
    fn hit(&self, canvas: &Canvas, at: [f32; 2]) -> Option<Hit> {
        let near = 7.0 / self.nodes.zoom;
        let [x, y] = at;
        let mut cards = canvas.cards_in([x - 10.0, y - 10.0, 20.0, 20.0]);
        cards.reverse(); // the last one lies on top
        if self.nodes.zoom >= 0.25 {
            for card in &cards {
                for (output, all) in [(true, &card.outputs), (false, &card.inputs)] {
                    let plug =
                        (0..all.len()).find(|i| far(card.plug(output, *i as u32), at) < near.clamp(PLUG + 2.0, 14.0));
                    if let Some(i) = plug {
                        return Some(Hit::Plug(all[i].clone(), output));
                    }
                }
            }
        }
        for card in &cards {
            let r = place(card);
            if r.has(at) {
                let side = 4.0 / self.nodes.zoom.max(0.5);
                let id = card.id.clone();
                return Some(match () {
                    () if self.nodes.zoom >= WORDS && !card.folded && x - r.x < side => Hit::Side(id, true),
                    () if self.nodes.zoom >= WORDS && !card.folded && r.right() - x < side => Hit::Side(id, false),
                    () if y < r.y + TITLE => Hit::Head(id),
                    () => Hit::Card(id),
                });
            }
        }
        let corner = |[a, b, w, h]: [f32; 4]| x > a + w - 14.0 && y > b + h - 14.0;
        if let Some(note) = canvas.notes.iter().rfind(|n| within(n.area, at)) {
            return Some(match corner(note.area) {
                true => Hit::Corner(note.id.clone()),
                false => Hit::Note(note.id.clone()),
            });
        }
        let mut best = (near, None);
        for wire in canvas.wires_in([x - near, y - near, near * 2.0, near * 2.0]) {
            if let Some(dot) = wire.dots.iter().position(|d| far(*d, at) < near) {
                return Some(Hit::Dot(wire.wire.clone(), dot));
            }
            let away = curve(&canvas.way(wire), 12)
                .windows(2)
                .map(|two| beside(at, two[0], two[1]))
                .fold(f32::MAX, f32::min);
            if away < best.0 {
                best = (away, Some(&wire.wire));
            }
        }
        if let Some(wire) = best.1 {
            return Some(Hit::Wire(wire.clone()));
        }
        let frame = canvas.frames.iter().rfind(|f| within(f.area, at))?;
        match () {
            () if corner(frame.area) => Some(Hit::Corner(frame.id.clone())),
            () if y < frame.area[1] + TITLE => Some(Hit::Frame(frame.id.clone())),
            () => None,
        }
    }

    /// The input or output a held wire would go to: the one under the mouse, the one of the setting there, else the first of the
    /// card that fits.
    fn target(&self, canvas: &Canvas, pull: &Pull, at: [f32; 2]) -> Option<(Plug, bool)> {
        if let Some(Hit::Plug(plug, output)) = self.hit(canvas, at) {
            return Some((plug, output));
        }
        let cards = canvas.cards_in([at[0], at[1], 0.1, 0.1]);
        let card = cards.last()?;
        let output = !pull.output;
        let all = if output { &card.outputs } else { &card.inputs };
        if !card.folded {
            let row = (at[1] - card.at[1] - card.rows_at()) / ROW;
            let row = (row >= 0.0).then(|| card.rows.get(row as usize)).flatten();
            let line = |p: &&Plug| (p.down - (at[1] - card.at[1])).abs() < 10.0;
            let own = row.filter(|_| !output).and_then(|row| card.plug_on(row));
            let own = own.or_else(|| all.iter().find(line).filter(|_| row.is_none()));
            if let Some(plug) = own {
                return Some((plug.clone(), output));
            }
        }
        let free = |p: &&Plug| {
            let taken = !output && p.place.is_none() && self.now.scene.wires_in(&p.node).any(|w| w.into == p.socket);
            p.carries == pull.carries && !taken
        };
        let fits = all
            .iter()
            .rfind(|p| free(p) && p.place.is_some())
            .or_else(|| all.iter().find(free));
        fits.or_else(|| all.iter().find(|p| p.carries == pull.carries))
            .or(all.first())
            .map(|p| (p.clone(), output))
    }

    pub(super) fn ask(&self, id: &str, args: impl IntoIterator<Item = (&'static str, Value)>, drag: Option<u64>) {
        let args = args.into_iter().map(|(n, v)| (n.into(), v)).collect();
        self.desk.ask(Ask {
            id: id.into(),
            args,
            drag,
        });
    }

    pub(crate) fn does(&self, id: &str, args: impl IntoIterator<Item = (&'static str, Value)>) {
        self.ask(id, args, None);
    }

    /// What is picked goes with the mouse until a click.
    fn carry(
        &mut self,
        ui: &mut Ui,
        command: &'static str,
        args: Vec<(&'static str, Value)>,
        new_at: Option<[f32; 2]>,
    ) {
        let start = ui.mouse().map_or([0.0; 2], |m| self.nodes.on_canvas(m));
        self.nodes.grab = Some(Grab::Carry(Carry {
            command,
            args,
            number: (1 << 62) + ui.drag,
            start,
            by: [0.0; 2],
            went: new_at.is_some(),
            free: true,
            came: false,
            alone: None,
            one: None,
            new_at,
            frame: None,
        }));
        ui.drag += 1;
        ui.again(0.0);
    }

    /// Makes copies of what is picked that go with the mouse, on the same wires if `keep`.
    pub(super) fn carry_copies(&mut self, ui: &mut Ui, keep: bool) {
        let args = vec![("nodes", names(&self.now.nodes)), ("keep", keep.into())];
        self.carry(ui, "duplicate_nodes", args, None);
    }

    /// Does to a wire what its menu says.
    pub(super) fn wire_does(&mut self, canvas: &Canvas, what: &str, wire: Arc<Wire>, at: [f32; 2]) {
        let one = ("wires", wires(std::slice::from_ref(&wire)));
        match what {
            "~dot" => self.add_dots(canvas, &[(wire, at)]),
            "~straight" => self.does("set_wire_dots", [one]),
            "~mute wire" => self.does("mute_wires", [one]),
            _ => self.does("cut_wires", [one]),
        }
    }

    /// Makes a new card that goes with the mouse.
    pub(super) fn carry_new(
        &mut self,
        ui: &mut Ui,
        command: &'static str,
        args: Vec<(&'static str, Value)>,
        at: [f32; 2],
    ) {
        self.carry(ui, command, args, Some(at));
        if let Some(Grab::Carry(carry)) = &mut self.nodes.grab {
            carry.start = at;
        }
        self.move_on();
    }

    /// Asks for what is carried to be where the mouse is.
    fn move_on(&self) {
        let Some(Grab::Carry(carry)) = &self.nodes.grab else {
            return;
        };
        let mut args = carry.args.clone();
        match carry.new_at {
            Some([x, y]) => {
                let at = in_file([x + carry.by[0], y + carry.by[1]]).map(f64::round);
                args.push(("at", at.into()));
            }
            None => args.push(("by", by(carry.by))),
        }
        self.ask(carry.command, args, Some(carry.number));
    }

    /// The wire that a carried card lies on and could go on.
    fn lands_on(&self, canvas: &Canvas, carry: &Carry) -> Option<Arc<Wire>> {
        let scene = &self.now.scene;
        let (r, inputs, outputs) = match (&carry.one, carry.new_at) {
            (Some(card), None) => {
                if scene
                    .wires_in(&card.id)
                    .chain(scene.wires_out(&card.id))
                    .next()
                    .is_some()
                {
                    return None;
                }
                let r = place(card);
                let r = rect(r.x + carry.by[0], r.y + carry.by[1], r.w, r.h);
                (r, card.inputs.clone(), card.outputs.clone())
            }
            _ => {
                let loose = !carry.args.iter().any(|(n, _)| ["source", "target"].contains(n));
                let id = self.now.nodes.last().filter(|_| carry.command == "add_node" && loose)?;
                let card = canvas.card(id)?;
                (place(card), card.inputs.clone(), card.outputs.clone())
            }
        };
        let own = |w: &Wire| {
            let own = carry.one.as_ref().map(|c| &c.id).or(self.now.nodes.last());
            own.is_some_and(|id| *id == w.from || *id == w.to)
        };
        let fits = |w: &&orrastra_core::CardWire| {
            let from = canvas.cards[w.from[0] as usize].outputs.get(w.from[1] as usize);
            let both = from.is_some_and(|f| {
                inputs.iter().any(|i| i.carries == f.carries) && outputs.iter().any(|o| o.carries == f.carries)
            });
            both && !own(&w.wire)
        };
        let middle = r.middle();
        let through = canvas.wires_in([r.x, r.y, r.w, r.h]).into_iter().filter(fits);
        let near = through.filter_map(|w| {
            let points = curve(&canvas.way(w), 12);
            let inside = points.iter().any(|p| r.has(*p));
            let away = points.windows(2).map(|two| beside(middle, two[0], two[1]));
            inside.then(|| (away.fold(f32::MAX, f32::min), &w.wire))
        });
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, w)| w.clone())
    }

    /// Puts down what is carried.
    fn lay_down(&mut self, ui: &mut Ui) {
        let Some(Grab::Carry(carry)) = self.nodes.grab.take() else {
            return;
        };
        let lands = self.nodes.lands.take();
        if !carry.went {
            if let Some(name) = carry.alone {
                self.select_nodes(&[name], "new");
            }
            return;
        }
        let number = Some(carry.number);
        if let Some(wire) = lands {
            let mut args = vec![
                ("source", Value::Text(wire.from.clone())),
                ("output", Value::Text(wire.out.clone())),
                ("target", Value::Text(wire.to.clone())),
                ("input", Value::Text(wire.into.clone())),
            ];
            if let Some([x, y]) = carry.new_at {
                args.extend(carry.args);
                args.push(("at", in_file([x + carry.by[0], y + carry.by[1]]).map(f64::round).into()));
                self.ask("add_node", args, number);
            } else if let Some(card) = carry.one {
                let at = in_file([card.at[0] + carry.by[0], card.at[1] + carry.by[1]]).map(f64::round);
                args.extend([("node", Value::Text(card.id.clone())), ("at", at.into())]);
                self.ask("insert_node", args, number);
            }
        } else if let Some(frame) = carry.frame.filter(|_| carry.command == "move_nodes") {
            let mut args = carry.args;
            args.extend([("frame", Value::Text(frame)), ("by", by(carry.by))]);
            self.ask("put_in_frame", args, number);
        }
        ui.again(0.0);
    }

    /// Takes back what the mouse holds.
    fn hold_nothing(&mut self, ui: &mut Ui) {
        self.nodes.lands = None;
        let number = match self.nodes.grab.take() {
            Some(Grab::Carry(Carry { number, .. }))
            | Some(Grab::Wide { number, .. } | Grab::Corner { number, .. } | Grab::Dot { number, .. }) => number,
            _ => return,
        };
        self.desk.take_back(number);
        ui.again(0.0);
    }

    /// The mouse and the keys while something is held that no button holds. To be asked before the cards see the mouse.
    pub(super) fn carried(&mut self, ui: &mut Ui, id: Id, area: Rect, canvas: &Canvas) {
        if self.nodes.grab.is_none() {
            return;
        }
        let gone = ui.pressed(Button::Right) && !matches!(self.nodes.grab, Some(Grab::Line { .. }));
        if ui.key("Escape") || ui.key("Ctrl+Z") || gone {
            self.hold_nothing(ui);
            return;
        }
        if !matches!(&self.nodes.grab, Some(Grab::Carry(c)) if c.free) {
            return;
        }
        ui.asks.cursor = Cursor::Grab;
        let touch = ui.touch(id, area);
        self.hold_on(ui, canvas);
        if touch.pressed || ui.key("Return") {
            self.lay_down(ui);
        }
    }

    /// What is held follows the mouse.
    fn hold_on(&mut self, ui: &mut Ui, canvas: &Canvas) {
        let Some(mouse) = ui.mouse() else { return };
        if let Some(Grab::Carry(carry)) = &mut self.nodes.grab
            && !carry.came
        {
            if !self.nodes.area.has(mouse) {
                return;
            }
            // from beside the canvas it comes in over the edge, which shall not push it
            carry.came = self.nodes.area.shrink(EDGE, EDGE).has(mouse);
        }
        self.scroll_at_edge(ui, mouse);
        let at = self.nodes.on_canvas(mouse);
        let steps = ui.input.ctrl;
        match &mut self.nodes.grab {
            Some(Grab::Carry(carry)) => {
                let mut by = [at[0] - carry.start[0], at[1] - carry.start[1]];
                if steps {
                    by = by.map(|x| (x / 20.0).round() * 20.0);
                }
                carry.went |= far(by, [0.0; 2]) * self.nodes.zoom > 3.0 || carry.free;
                let moved = by != carry.by;
                carry.by = by;
                if !carry.went {
                    return;
                }
                if moved {
                    self.move_on();
                }
                let Some(Grab::Carry(carry)) = &self.nodes.grab else {
                    return;
                };
                let lands = if ui.input.shift {
                    None
                } else {
                    self.lands_on(canvas, carry)
                };
                let into = canvas.frames.iter().rfind(|f| {
                    let mine = self.now.nodes.iter().any(|n| f.nodes.contains(n) || *n == f.id);
                    within(f.area, at) && !mine && carry.command == "move_nodes"
                });
                let into = into
                    .map(|f| f.id.clone())
                    .filter(|_| lands.is_none() && !ui.input.shift);
                if let Some(Grab::Carry(carry)) = &mut self.nodes.grab {
                    carry.frame = into;
                }
                self.nodes.lands = lands;
            }
            Some(Grab::Wide {
                nodes,
                left,
                width,
                number,
            }) => {
                let from = self.nodes.pressed;
                let by = if *left { from[0] - at[0] } else { at[0] - from[0] };
                let wide = (*width + by).clamp(CARD_WIDTHS[0], CARD_WIDTHS[1]).round();
                let args = [
                    ("nodes", names(nodes)),
                    ("width", f64::from(wide).into()),
                    ("left", (*left).into()),
                ];
                let number = *number;
                ui.asks.cursor = Cursor::Wide;
                if ui.moved() != [0.0; 2] {
                    self.ask("widen_nodes", args, Some(number));
                }
            }
            Some(Grab::Corner { id, note, area, number }) => {
                let from = self.nodes.pressed;
                let [x, y, w, h] = *area;
                let (w, h) = ((w + at[0] - from[0]).max(60.0), (h + at[1] - from[1]).max(40.0));
                let ([x, y], [w, h]) = (in_file([x, y]), in_file([w, h]));
                let place = ("rect", Value::from([x, y, w, h].map(f64::round)));
                let (what, name, id, number) = if *note {
                    ("set_sticky_note", "note", id.clone(), *number)
                } else {
                    ("size_frame", "frame", id.clone(), *number)
                };
                if ui.moved() != [0.0; 2] {
                    self.ask(what, [(name, Value::Text(id)), place], Some(number));
                }
            }
            Some(Grab::Dot { wire, dot, number }) => {
                if ui.moved() != [0.0; 2]
                    && let Some(card) = wire_of(canvas, wire)
                {
                    let mut dots = card.dots.clone();
                    if let Some(place) = dots.get_mut(*dot) {
                        *place = at;
                    }
                    let args = [
                        ("wires", wires(std::slice::from_ref(wire))),
                        ("dots", Value::List([dots_of(&dots)].into())),
                    ];
                    let number = *number;
                    self.ask("set_wire_dots", args, Some(number));
                }
            }
            Some(Grab::Line { points, .. }) => {
                if points.last().is_none_or(|p| far(*p, at) * self.nodes.zoom > 4.0) {
                    points.push(at);
                }
            }
            Some(Grab::Pan) => {
                let moved = ui.moved();
                self.nodes.at = [0, 1].map(|i| self.nodes.at[i] + moved[i]);
                ui.asks.cursor = Cursor::Grab;
                if moved != [0.0; 2] {
                    ui.again(0.0);
                }
            }
            _ => {}
        }
    }

    /// Something held at the edge of the editor moves the canvas.
    fn scroll_at_edge(&mut self, ui: &mut Ui, mouse: [f32; 2]) {
        match &self.nodes.grab {
            None | Some(Grab::Pan) => return,
            Some(Grab::Carry(carry)) if !carry.came => return,
            _ => {}
        }
        let area = self.nodes.area;
        let over = |x: f32, low: f32, high: f32| (low + EDGE - x).max(0.0) - (x - high + EDGE).max(0.0);
        let push = [
            over(mouse[0], area.x, area.right()),
            over(mouse[1], area.y, area.bottom()),
        ];
        if push != [0.0; 2] {
            // points for each picture: with more pictures a second, less for each
            let since = (ui.input.time - self.nodes.scrolled).clamp(0.0, 0.05) as f32;
            self.nodes.at = [0, 1].map(|i| self.nodes.at[i] + push[i].clamp(-60.0, 60.0) * 14.0 * since);
            ui.again(0.0);
        }
        self.nodes.scrolled = ui.input.time;
    }

    pub(super) fn mouse_on_nodes(&mut self, ui: &mut Ui, id: Id, area: Rect, canvas: &Arc<Canvas>) {
        let touch = ui.touch(id, area);
        let Some(mouse) = ui.mouse() else { return };
        let wheel = ui.wheel_over(area);
        if wheel[1] != 0.0 {
            self.nodes.zoom_at(mouse, 1.15f32.powf(wheel[1]));
            ui.again(0.0); // the cards of this picture are drawn already
        }
        let at = self.nodes.on_canvas(mouse);
        if self.nodes.grab.is_none() {
            self.nodes.hit = if ui.over(area) { self.hit(canvas, at) } else { None };
            self.cursor(ui);
        }
        if touch.pressed && self.nodes.grab.is_none() {
            self.nodes.pressed = at;
            if ui.held(Button::Middle) {
                self.nodes.grab = Some(Grab::Pan);
            } else if ui.held(Button::Right) {
                self.right_press(ui, id, at);
            } else if ui.held(Button::Left) {
                self.left_press(ui, canvas, at, touch.double);
            }
            return;
        }
        self.hold_on(ui, canvas);
        if [Button::Left, Button::Middle, Button::Right]
            .into_iter()
            .any(|b| ui.held(b))
        {
            return;
        }
        match &self.nodes.grab {
            Some(Grab::Carry(carry)) if !carry.free => self.lay_down(ui),
            Some(Grab::Wire(_)) => self.let_go(ui, canvas, at),
            Some(Grab::Box) => self.boxed(ui, canvas, at),
            Some(Grab::Line { .. }) => self.crossed(canvas),
            Some(Grab::Carry(_)) | None => {}
            Some(_) => self.nodes.grab = None,
        }
    }

    fn cursor(&self, ui: &mut Ui) {
        match &self.nodes.hit {
            Some(Hit::Side(..)) => ui.asks.cursor = Cursor::Wide,
            Some(Hit::Corner(_)) => ui.asks.cursor = Cursor::Tall,
            Some(Hit::Plug(..) | Hit::Dot(..)) => ui.asks.cursor = Cursor::Hand,
            _ => {}
        }
    }

    fn left_press(&mut self, ui: &mut Ui, canvas: &Arc<Canvas>, at: [f32; 2], double: bool) {
        let number = (1 << 62) + ui.drag;
        ui.drag += 1;
        self.nodes.wire = None;
        let held = &ui.input;
        let (shift, ctrl, alt) = (held.shift, held.ctrl, held.alt);
        match self.nodes.hit.clone() {
            Some(Hit::Plug(plug, output)) => self.pull(canvas, plug, output, ctrl),
            Some(Hit::Head(id) | Hit::Card(id)) if ctrl && shift => self.preview(&id),
            Some(Hit::Head(id) | Hit::Card(id)) if alt && shift => {
                self.does("show_node", [("node", Value::Text(id))]);
            }
            Some(Hit::Head(id)) if double => self.open_or_rename(ui, id),
            Some(Hit::Frame(id) | Hit::Note(id)) if double => self.nodes.renames = Some(id),
            Some(Hit::Head(id) | Hit::Card(id) | Hit::Frame(id) | Hit::Note(id)) => {
                let more = shift || ctrl;
                let was = self.nodes_picked.contains(&id);
                if more || !was {
                    self.select_nodes(std::slice::from_ref(&id), if more { "toggle" } else { "new" });
                }
                let many = !more && was && self.nodes_picked.len() > 1;
                let one = canvas.card(&id).filter(|c| c.id == id && !many && !more).cloned();
                self.nodes.grab = Some(Grab::Carry(Carry {
                    command: if alt && one.is_some() {
                        "detach_nodes"
                    } else {
                        "move_nodes"
                    },
                    args: vec![],
                    number,
                    start: at,
                    by: [0.0; 2],
                    went: false,
                    free: false,
                    came: true,
                    alone: many.then_some(id),
                    one,
                    new_at: None,
                    frame: None,
                }));
            }
            Some(Hit::Side(id, left)) => {
                let Some(card) = canvas.card(&id) else { return };
                let nodes = if self.nodes_picked.contains(&id) {
                    self.now.nodes.to_vec()
                } else {
                    vec![id]
                };
                self.nodes.grab = Some(Grab::Wide {
                    nodes,
                    left,
                    width: card.width,
                    number,
                });
            }
            Some(Hit::Corner(id)) => {
                let frame = canvas.frames.iter().find(|f| f.id == id).map(|f| (false, f.area));
                let note = canvas.notes.iter().find(|n| n.id == id).map(|n| (true, n.area));
                if let Some((note, area)) = frame.or(note) {
                    self.nodes.grab = Some(Grab::Corner { id, note, area, number });
                }
            }
            Some(Hit::Wire(wire)) if double => self.add_dots(canvas, &[(wire, at)]),
            Some(Hit::Wire(wire)) => {
                if !self.now.nodes.is_empty() {
                    self.select_nodes(&[], "new");
                }
                self.nodes.wire = Some(wire);
            }
            Some(Hit::Dot(wire, dot)) if double => {
                if let Some(card) = wire_of(canvas, &wire) {
                    let mut dots = card.dots.clone();
                    dots.remove(dot);
                    let args = [
                        ("wires", wires(std::slice::from_ref(&wire))),
                        ("dots", Value::List([dots_of(&dots)].into())),
                    ];
                    self.does("set_wire_dots", args);
                }
            }
            Some(Hit::Dot(wire, dot)) => {
                self.nodes.wire = Some(wire.clone());
                self.nodes.grab = Some(Grab::Dot { wire, dot, number });
            }
            None if alt => self.nodes.grab = Some(Grab::Pan),
            None => self.nodes.grab = Some(Grab::Box),
        }
    }

    /// Goes into a group, opens an asset, or lets the name be typed.
    pub(super) fn open_or_rename(&mut self, ui: &mut Ui, id: Name) {
        if !self.open_inside(ui, &id) {
            self.nodes.renames = Some(id);
        }
        ui.again(0.0);
    }

    /// Takes hold of a wire at a plug: a new one, or the end of the one that is there. With Ctrl all wires of an output.
    fn pull(&mut self, canvas: &Canvas, plug: Plug, output: bool, all: bool) {
        let scene = &self.now.scene;
        let spot = |plug: &Plug, output: bool| {
            let card = canvas.card(&plug.node)?;
            let plugs = if output { &card.outputs } else { &card.inputs };
            let at = plugs.iter().position(|p| p == plug)?;
            Some(card.plug(output, at as u32))
        };
        let from_here = spot(&plug, output).or(Some(self.nodes.pressed));
        let mut pull = Pull {
            node: plug.node.clone(),
            socket: plug.socket.clone(),
            output,
            carries: plug.carries.clone(),
            starts: from_here.into_iter().collect(),
            was: vec![],
        };
        if !output {
            let mut same = scene.wires_in(&plug.node).filter(|w| w.into == plug.socket);
            if let Some(wire) = same.nth(plug.place.unwrap_or(0) as usize) {
                let start = wire_of(canvas, wire).map(|w| canvas.way(w)[0]);
                pull = Pull {
                    node: wire.from.clone(),
                    socket: wire.out.clone(),
                    output: true,
                    starts: start.into_iter().collect(),
                    was: vec![wire.clone()],
                    ..pull
                };
            }
        } else if all {
            let mine = scene.wires_out(&plug.node).filter(|w| w.out == plug.socket);
            let mine: Vec<Arc<Wire>> = mine.cloned().collect();
            if let Some(first) = mine.first() {
                let ends = mine
                    .iter()
                    .filter_map(|w| canvas.way(wire_of(canvas, w)?).last().copied());
                pull = Pull {
                    node: first.to.clone(),
                    socket: first.into.clone(),
                    output: false,
                    starts: ends.collect(),
                    was: mine,
                    ..pull
                };
            }
        }
        self.nodes.grab = Some(Grab::Wire(pull));
    }

    /// What the wire that is held would do here, in words, and whether it can.
    pub(super) fn says(&self, ui: &Ui, canvas: &Canvas) -> Option<(String, bool)> {
        let at = self.nodes.on_canvas(ui.mouse()?);
        match &self.nodes.grab {
            Some(Grab::Wire(pull)) => match self.target(canvas, pull, at) {
                Some((plug, output)) => Some(match pull.refused(&self.now.scene, &plug, output) {
                    Some(why) => (why, false),
                    None => (format!("{} of {}", plug.label, self.now.scene.title(&plug.node)), true),
                }),
                None if pull.was.is_empty() => Some(("Let go for a list of nodes that fit".into(), true)),
                None if pull.was.len() == 1 => Some(("Let go to take the wire out".into(), true)),
                None => Some(("Let go to take these wires out".into(), true)),
            },
            Some(Grab::Carry(carry)) => match () {
                () if self.nodes.lands.is_some() => Some(("Goes on this wire. Shift: not".into(), true)),
                () if carry.frame.is_some() => Some(("Goes into the frame. Shift: not".into(), true)),
                () if carry.free => Some(("Click to put it down, Escape to take it back".into(), true)),
                () => None,
            },
            _ => None,
        }
    }

    fn let_go(&mut self, ui: &mut Ui, canvas: &Canvas, at: [f32; 2]) {
        let Some(Grab::Wire(pull)) = self.nodes.grab.take() else {
            return;
        };
        let text = |n: &Name| Value::Text(n.clone());
        let Some((plug, output)) = self.target(canvas, &pull, at) else {
            if pull.was.is_empty() {
                self.nodes.finder = Some(Finder::new(What::Add(Some(pull)), at));
                ui.again(0.0);
            } else {
                self.does("cut_wires", [("wires", wires(&pull.was))]);
            }
            return;
        };
        let same_end = |w: &Arc<Wire>| {
            if output {
                w.from == plug.node && w.out == plug.socket
            } else {
                w.to == plug.node && w.into == plug.socket
            }
        };
        let back = pull.was.iter().all(same_end) && !pull.was.is_empty();
        if back {
            // the same input: only its place among the others can be new
            let first = &pull.was[0];
            let same = self.now.scene.wires_in(&first.to).filter(|w| w.into == first.into);
            let same: Vec<_> = same.collect();
            let had = same.iter().position(|w| *w == first);
            let to = plug.place.map(|p| (p as usize).min(same.len().saturating_sub(1)));
            if !output && to.is_some() && to != had {
                let args = [
                    ("source", text(&first.from)),
                    ("output", text(&first.out)),
                    ("target", text(&first.to)),
                    ("input", text(&first.into)),
                    ("place", (to.unwrap_or(0) as f64 + 1.0).into()),
                ];
                self.does("order_wire", args);
            }
            return;
        }
        if plug.node == pull.node && output == pull.output {
            return; // back where it came from
        }
        if let Some(why) = pull
            .refused(&self.now.scene, &plug, output)
            .filter(|_| output == pull.output)
        {
            self.desk.tell(&why, true);
            return;
        }
        let place = plug.place.map(|p| ("place", (f64::from(p) + 1.0).into()));
        if pull.was.is_empty() {
            let (from, to) = if pull.output {
                ((&pull.node, &pull.socket), (&plug.node, &plug.socket))
            } else {
                ((&plug.node, &plug.socket), (&pull.node, &pull.socket))
            };
            let ends = [
                ("source", text(from.0)),
                ("output", text(from.1)),
                ("target", text(to.0)),
                ("input", text(to.1)),
            ];
            self.does("connect", ends.into_iter().chain(place));
        } else {
            let [node, socket] = if output {
                ["source", "output"]
            } else {
                ["target", "input"]
            };
            let args = [
                ("wires", wires(&pull.was)),
                (node, text(&plug.node)),
                (socket, text(&plug.socket)),
            ];
            self.does("move_wires", args.into_iter().chain(place));
        }
    }

    /// Picks what the box touched.
    fn boxed(&mut self, ui: &mut Ui, canvas: &Canvas, at: [f32; 2]) {
        self.nodes.grab = None;
        let start = self.nodes.pressed;
        let (w, h) = ((start[0] - at[0]).abs(), (start[1] - at[1]).abs());
        let area = [start[0].min(at[0]), start[1].min(at[1]), w, h];
        let zoom = self.nodes.zoom;
        let found: Vec<Name> = if w.max(h) * zoom > 3.0 {
            let cards = canvas.cards_in(area).into_iter().map(|c| c.id.clone());
            let r = rect(area[0], area[1], w, h);
            let whole = |a: [f32; 4]| r.has([a[0], a[1]]) && r.has([a[0] + a[2], a[1] + a[3]]);
            let frames = canvas.frames.iter().filter(|f| whole(f.area)).map(|f| f.id.clone());
            let notes = canvas.notes.iter().filter(|n| whole(n.area)).map(|n| n.id.clone());
            cards.chain(frames).chain(notes).collect()
        } else {
            vec![]
        };
        let how = match (ui.input.shift, ui.input.ctrl) {
            (true, _) => "more",
            (_, true) => "less",
            _ => "new",
        };
        if !(found.is_empty() && (how != "new" || self.now.nodes.is_empty())) {
            self.select_nodes(&found, how);
        }
    }

    /// Cuts or mutes every wire under the line that was drawn, or puts a dot there.
    fn crossed(&mut self, canvas: &Canvas) {
        let Some(Grab::Line { points, what }) = self.nodes.grab.take() else {
            return;
        };
        let ends = |i: usize| {
            let all = points.iter().map(|p| p[i]);
            (all.clone().fold(f32::MAX, f32::min), all.fold(f32::MIN, f32::max))
        };
        if points.len() < 2 {
            return;
        }
        let ((left, right), (top, bottom)) = (ends(0), ends(1));
        let mut hit = vec![];
        for wire in canvas.wires_in([left, top, right - left, bottom - top]) {
            let line = curve(&canvas.way(wire), 16);
            let at = line.windows(2).find_map(|w| {
                let crosses = points.windows(2).any(|p| cross(w[0], w[1], p[0], p[1]));
                crosses.then(|| [0, 1].map(|i| (w[0][i] + w[1][i]) / 2.0))
            });
            hit.extend(at.map(|at| (wire.wire.clone(), at)));
        }
        if hit.is_empty() {
            return;
        }
        let all: Vec<Arc<Wire>> = hit.iter().map(|(w, _)| w.clone()).collect();
        match what {
            Line::Cut => self.does("cut_wires", [("wires", wires(&all))]),
            Line::Mute => self.does("mute_wires", [("wires", wires(&all))]),
            Line::Dot => self.add_dots(canvas, &hit),
        }
    }

    fn add_dots(&self, canvas: &Canvas, at: &[(Arc<Wire>, [f32; 2])]) {
        let all = at.iter().filter_map(|(wire, at)| {
            let card = wire_of(canvas, wire)?;
            let way = canvas.way(card);
            let parts = way.windows(2).map(|two| {
                let near = curve(two, 12);
                near.windows(2)
                    .map(|p| beside(*at, p[0], p[1]))
                    .fold(f32::MAX, f32::min)
            });
            let part = parts.enumerate().min_by(|a, b| a.1.total_cmp(&b.1))?.0;
            let mut dots = card.dots.clone();
            dots.insert(part, *at);
            Some((ends(wire), dots_of(&dots)))
        });
        let (all, dots): (Vec<Value>, Vec<Value>) = all.unzip();
        let args = [("wires", Value::List(all.into())), ("dots", Value::List(dots.into()))];
        self.does("set_wire_dots", args);
    }

    fn right_press(&mut self, ui: &mut Ui, id: Id, at: [f32; 2]) {
        let what = match (ui.input.ctrl, ui.input.alt, ui.input.shift) {
            (true, false, _) => Some(Line::Cut),
            (true, true, _) => Some(Line::Mute),
            (false, _, true) => Some(Line::Dot),
            _ => None,
        };
        if let Some(what) = what {
            self.nodes.grab = Some(Grab::Line { points: vec![at], what });
            return;
        }
        if let Some(Hit::Head(on) | Hit::Card(on) | Hit::Frame(on) | Hit::Note(on)) = &self.nodes.hit
            && !self.nodes_picked.contains(on)
        {
            self.select_nodes(std::slice::from_ref(on), "new");
        }
        self.nodes.menu_at = at;
        self.nodes.menu_on = self.nodes.hit.clone();
        let [x, y] = ui.start;
        ui.open(id.and("menu"), rect(x, y, 0.0, 0.0));
    }

    /// The keys that mean something else here than in the list of tools, or need to know where the mouse is.
    /// The bar over the canvas counts as well.
    pub(super) fn keys_on_nodes(&mut self, ui: &mut Ui, whole: Rect, canvas: &Arc<Canvas>) {
        let over = ui.mouse().is_some_and(|m| whole.has(m));
        let busy =
            ui.is_typing() || ui.something_open() || self.form.is_some() || self.look.search || self.drag.is_some();
        if !over || busy || self.nodes.grab.is_some() || ui.keys.is_empty() {
            return;
        }
        let area = self.nodes.area;
        let at = ui.mouse().map_or([0.0; 2], |[x, y]| {
            let on = [x.clamp(area.x, area.right()), y.clamp(area.y, area.bottom())];
            self.nodes.on_canvas(on)
        });
        let last = self.now.nodes.last().cloned();
        // on the bar it goes from button to button, unless there is something to go into
        let on_canvas = ui.mouse().is_some_and(|m| area.has(m));
        let goes_in = |id: &Name| {
            let scene = &self.now.scene;
            scene.group(id).is_some() || scene.nodes().get(id).is_some_and(|n| scene.asset(n).is_some())
        };
        if (on_canvas || last.as_ref().is_some_and(goes_in)) && ui.key("Tab") {
            match &last {
                Some(id) if self.open_inside(ui, id) => {}
                None if self.nodes.group.is_some() => self.leave_group(ui),
                _ => self.nodes.finder = Some(Finder::new(What::Add(None), at)),
            }
            ui.again(0.0);
        }
        if ui.key("Shift+A") || ui.key("Space") {
            self.nodes.finder = Some(Finder::new(What::Add(None), at));
            ui.again(0.0);
        }
        if ui.key("Ctrl+Tab") {
            self.leave_group(ui);
        }
        if ui.key("Ctrl+F") {
            self.nodes.finder = Some(Finder::new(What::Node, at));
            ui.again(0.0);
        }
        if ui.key("Shift+S") {
            if last.is_some() {
                self.nodes.finder = Some(Finder::new(What::Swap, at));
                ui.again(0.0);
            } else {
                self.desk.tell("Pick the node that gets another type first", true);
            }
        }
        if ui.key("F2") {
            match &last {
                Some(id) => self.nodes.renames = Some(id.clone()),
                None => self.desk.tell("Pick a node first", true),
            }
            ui.again(0.0);
        }
        if ui.key("G") && last.is_some() {
            let nodes = vec![("nodes", names(&self.now.nodes))];
            self.carry(ui, "move_nodes", nodes, None);
            let one = last.as_ref().filter(|_| self.now.nodes.len() == 1);
            let one = one.and_then(|id| canvas.card(id)).cloned();
            if let Some(Grab::Carry(carry)) = &mut self.nodes.grab {
                carry.one = one;
            }
        }
        for (key, keep) in [("Shift+D", false), ("Ctrl+Shift+D", true)] {
            if ui.key(key) && last.is_some() {
                self.carry_copies(ui, keep);
            }
        }
        if ui.key("Ctrl+V") {
            self.paste_here(at);
        }
        for key in ["X", "Delete"] {
            // a wire that is picked goes before any node
            if let Some(wire) = &self.nodes.wire
                && ui.key(key)
            {
                self.does("cut_wires", [("wires", wires(std::slice::from_ref(wire)))]);
                self.nodes.wire = None;
            }
        }
        if let Some(wire) = &self.nodes.wire
            && ui.key("M")
        {
            self.does("mute_wires", [("wires", wires(std::slice::from_ref(wire)))]);
        }
        for n in 1..=9 {
            if ui.key(&format!("Ctrl+{n}")) {
                self.go_with(ui, "number_node", [("number", f64::from(n).into())]);
            }
            if ui.key(&n.to_string()) {
                match canvas_number(&self.now.scene, n) {
                    Some(id) => self.preview(&id),
                    None => {
                        let text = format!("No node has the number {n}. Ctrl+{n} gives it to the picked one");
                        self.desk.note(&text);
                    }
                }
            }
        }
        if ui.key("B") {
            self.keep_place(ui);
        }
        if ui.key("Alt+Left") {
            self.go_back(ui);
        }
        if ui.key("O") {
            self.nodes.map = !self.nodes.map;
        }
        if ui.key("Escape") {
            if self.canvases.preview.take().is_some() {
                ui.again(0.0);
            }
            self.nodes.wire = None;
        }
    }

    /// Runs a command that needs something picked, or says what is missing.
    pub(super) fn go_with(&self, ui: &mut Ui, id: &'static str, args: impl IntoIterator<Item = (&'static str, Value)>) {
        match command(id).and_then(|c| (c.refuses)(&self.now)) {
            Some(why) => self.desk.tell(why, true),
            None => self.does(id, args),
        }
        ui.again(0.0);
    }
}

fn canvas_number(scene: &Scene, n: u8) -> Option<Name> {
    let Some(Value::Map(all)) = scene.graph("numbers") else {
        return None;
    };
    let node = all.text(&n.to_string())?;
    scene.nodes().name(node).cloned()
}

fn by([x, y]: [f32; 2]) -> Value {
    let by = [x / SPREAD[0], y / SPREAD[1]].map(|x| f64::from(x.round()));
    Value::from([by[0], by[1], 0.0])
}

fn within([x, y, w, h]: [f32; 4], at: [f32; 2]) -> bool {
    rect(x, y, w, h).has(at)
}
