// SPDX-License-Identifier: GPL-3.0-or-later
//! The cards of the node editor, with every setting of their nodes and what they made, and the wires, frames and notes around
//! them. All here is drawn in the canvas's own points ([`Ui::zoomed`]).

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_core::{Canvas, CanvasNote, CardKind, LINE, NodeCard, NodeFrame, Plug, ROW, TITLE};
use orrastra_scene::{Kind, Name, Node, Units, Value, Wire};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Button, Color, Cursor, Face, Id, Kept, Quad, Rect, TextField, Typed, Ui, rect, theme as t};

use super::hands::{Grab, Hit};
use super::info::{Info, time};
use super::sheet::{body, carries, color_of, curve, named, place};
use super::{BARS, WORDS, wire_of};
use crate::nodes::shade;
use crate::side::{Of, fitted};
use crate::{Inside, names};

/// The cards as they were drawn last, so that only those that changed are drawn anew.
#[derive(Default)]
pub struct Drew {
    /// In the order of the cards on screen: when that changes, nearly all are drawn anew in any case.
    all: Vec<Option<(Shows, Kept)>>,
    /// How lengths and angles were written.
    units: Option<Units>,
    /// Where the cards were, and for each those that lie on it.
    places: Arc<HashMap<Name, u32>>,
    covers: HashMap<Name, Vec<Rect>>,
    wires: Option<(Lit, Kept)>,
}

/// The wires that look otherwise than most.
#[derive(PartialEq)]
struct Lit {
    under_mouse: Option<Hit>,
    picked: Option<Arc<Wire>>,
    lands: Option<Arc<Wire>>,
    nodes: Vec<Name>,
}

/// All that a card shows.
#[derive(PartialEq)]
struct Shows {
    card: ByAddress<NodeCard>,
    /// The nodes its settings are of, and what is wired into them.
    nodes: Vec<(ByAddress<Node>, Vec<ByAddress<Wire>>)>,
    info: Option<Arc<Info>>,
    slow: bool,
    wrong: Option<(Color, String)>,
    /// Whether it is picked, and picked last.
    picked: [bool; 2],
    on_show: bool,
    words: bool,
}

/// The same thing, not one that is alike.
struct ByAddress<T>(Arc<T>);

impl<T> PartialEq for ByAddress<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Half as wide as a plug is.
pub const PLUG: f32 = 5.0;

impl Inside {
    pub(super) fn near(&mut self, ui: &mut Ui, id: Id, canvas: &Arc<Canvas>, cards: &[Arc<NodeCard>]) {
        let (zoom, seen) = (self.nodes.zoom, ui.clipped());
        let words = zoom >= WORDS;
        let area = [seen.x, seen.y, seen.w, seen.h];
        let on_screen = |[x, y, w, h]: [f32; 4]| {
            let both = seen.both(&rect(x, y, w, h));
            both.w > 0.0 && both.h > 0.0
        };
        for frame in canvas.frames.iter().filter(|f| on_screen(f.area)) {
            self.frame(ui, id, frame, words);
        }
        for note in canvas.notes.iter().filter(|n| on_screen(n.area)) {
            self.note(ui, id, note, words);
        }

        let hit = self.nodes.hit.clone();
        if !Arc::ptr_eq(&canvas.places, &self.nodes.drew.places) {
            self.nodes.drew = Drew {
                places: canvas.places.clone(),
                ..Drew::default()
            };
        }
        let lit = Lit {
            under_mouse: hit.clone().filter(|h| matches!(h, Hit::Wire(_) | Hit::Dot(..))),
            picked: self.nodes.wire.clone(),
            lands: self.nodes.lands.clone(),
            nodes: self.now.nodes.to_vec(),
        };
        let wires = self.nodes.drew.wires.take().filter(|(was, _)| *was == lit);
        // nothing on a wire takes the mouse by itself, so it is over none of this
        let nowhere = Rect::default();
        self.nodes.drew.wires = match wires.filter(|(_, kept)| ui.draw_kept(kept, nowhere)) {
            Some(wires) => Some(wires),
            None => {
                let kept = ui.kept(nowhere, &[], |ui| self.wires(ui, canvas, area, &hit));
                kept.map(|kept| (lit, kept))
            }
        };
        // of cards on top of each other only the first one can be used
        let top = ui.mouse().and_then(|m| cards.iter().rposition(|c| place(c).has(m)));
        let free = !ui.held(Button::Left) || ui.pressed(Button::Left);
        let same = self.nodes.drew.units.as_ref() == Some(&self.units);
        let mut old = std::mem::take(&mut self.nodes.drew.all);
        if !same {
            old.clear();
            self.nodes.drew.units = Some(self.units.clone());
        }
        for (i, card) in cards.iter().enumerate() {
            let r = place(card);
            let mut draw = |ui: &mut Ui| {
                let wrong = self.wrong_on(canvas, card);
                let shows = self.on_card(card, wrong.as_ref(), words);
                let kept = old
                    .get_mut(i)
                    .and_then(Option::take)
                    .filter(|(s, _)| shows.as_ref() == Some(s));
                if let Some(kept) = kept.filter(|(_, kept)| ui.draw_kept(kept, r)) {
                    self.nodes.drew.all.push(Some(kept));
                    return;
                }
                let covers = self.covers(canvas, card);
                let kept = ui.kept(r, &covers, |ui| self.card(ui, id, card, wrong.as_ref(), words));
                self.nodes.drew.all.push(shows.zip(kept));
            };
            if free && top != Some(i) {
                ui.without_mouse(draw);
            } else {
                draw(ui);
            }
        }
        self.tags(ui, id, cards, words);
    }

    fn wires(&self, ui: &mut Ui, canvas: &Canvas, area: [f32; 4], hit: &Option<Hit>) {
        let fine = (self.nodes.zoom * 20.0).clamp(6.0, 40.0) as usize;
        for wire in canvas.wires_in(area) {
            let points = curve(&canvas.way(wire), fine);
            let is = |w: &Option<_>| w.as_ref() == Some(&wire.wire);
            let over = matches!(hit, Some(Hit::Wire(w) | Hit::Dot(w, _)) if *w == wire.wire);
            let ends = [&wire.wire.from, &wire.wire.to];
            let mine = ends.iter().any(|n| self.nodes_picked.contains(*n));
            let color = color_of(canvas, wire);
            let (color, wide) = match () {
                () if is(&self.nodes.wire) || is(&self.nodes.lands) => (t::AMBER, 3.0),
                () if over => (t::VALUE, 2.5),
                () if wire.wire.muted() => (t::ERROR.thin(0.45), 1.5),
                () if mine => (color, 2.5),
                () => (color.thin(0.75), 1.8),
            };
            let dashed = wire.wire.muted();
            for (i, two) in points.windows(2).enumerate() {
                if !dashed || i % 2 == 0 {
                    ui.line(two[0], two[1], wide, color);
                }
            }
            for [x, y] in &wire.dots {
                ui.fill(rect(x - 5.0, y - 5.0, 10.0, 10.0), color, 5.0);
            }
        }
    }

    /// The parts of the canvas where nothing of a card is seen, because others lie on it. In scenes of the old app hundreds of cards
    /// can lie in one heap. Of many the four that hide the most will do.
    fn covers(&mut self, canvas: &Canvas, card: &Arc<NodeCard>) -> Vec<Rect> {
        let r = place(card);
        let find = || {
            let near = canvas.cards_in([r.x, r.y, r.w, r.h]);
            let on_it = near.into_iter().skip_while(|c| !Arc::ptr_eq(c, card)).skip(1);
            // without its round corners
            let mut all: Vec<Rect> = on_it.map(|c| place(c).inside(t::PANEL_RADIUS * 0.3)).collect();
            let hides = |c: &Rect| {
                let both = c.both(&r);
                both.w * both.h
            };
            all.sort_by(|a, b| hides(b).total_cmp(&hides(a)));
            all.truncate(4);
            all
        };
        self.nodes
            .drew
            .covers
            .entry(card.id.clone())
            .or_insert_with(find)
            .clone()
    }

    /// What a card shows. None for one that can look otherwise though none of this changed.
    fn on_card(&self, card: &Arc<NodeCard>, wrong: Option<&(Color, String)>, words: bool) -> Option<Shows> {
        let nodes = &self.nodes;
        let own = |p: &Plug| card.inputs.contains(p) || card.outputs.contains(p);
        let held = nodes.grab.is_some() || matches!(&nodes.hit, Some(Hit::Plug(p, _)) if own(p));
        if held || card.picture || nodes.renames.as_ref() == Some(&card.id) {
            return None;
        }
        let scene = &self.now.scene;
        let mut of: Vec<(ByAddress<Node>, Vec<ByAddress<Wire>>)> = vec![];
        let mut last = None;
        for row in &card.rows {
            // the names of objects, keys and expressions come from elsewhere in the scene
            if matches!(row.setting.kind, Kind::Object | Kind::Collection) {
                return None;
            }
            if last.replace(&row.node) == Some(&row.node) {
                continue;
            }
            let node = scene.nodes().get(&row.node)?;
            if node.action().is_some() || node.all().get("expr").is_some() {
                return None;
            }
            // a node that is wired otherwise gets another card, but not the group it is in
            let inside = card.kind != CardKind::Node;
            let wires = inside.then(|| scene.wires_in(&row.node)).into_iter().flatten();
            of.push((ByAddress(node.clone()), wires.map(|w| ByAddress(w.clone())).collect()));
        }
        let infos = nodes.infos.get();
        let info = infos.all.get(&card.id).cloned();
        Some(Shows {
            card: ByAddress(card.clone()),
            nodes: of,
            slow: info.as_ref().is_some_and(|i| i.took.is_some_and(|t| t >= infos.slow)),
            info,
            wrong: wrong.cloned(),
            picked: [
                self.nodes_picked.contains(&card.id),
                self.now.nodes.last() == Some(&card.id),
            ],
            on_show: self.canvases.preview.as_ref() == Some(&card.id),
            words,
        })
    }

    /// The color of what is wrong on a card, and why it is.
    fn wrong_on(&self, canvas: &Canvas, card: &Arc<NodeCard>) -> Option<(Color, String)> {
        let (told, infos) = (self.told.get(), self.nodes.infos.get());
        let wrong = match card.kind {
            CardKind::Node => {
                let own = told.wrong.get(&card.id).or_else(|| infos.wrong.get(&card.id));
                // what waits for one output of an asset names the node in it
                let is_in = |id: &str| id.strip_prefix(&*card.id).is_some_and(|rest| rest.starts_with('/'));
                own.or_else(|| {
                    let mut all = told.wrong.iter().chain(&infos.wrong);
                    all.find(|(id, _)| is_in(id)).map(|(_, wrong)| wrong)
                })
            }
            // a problem inside shows outside too
            CardKind::Group | CardKind::Frame => {
                let inside = told.wrong.iter().find(|(n, (w, _))| {
                    let failed = matches!(w, orrastra_nodes::Wrong::Failed(_));
                    failed && canvas.card(n).is_some_and(|c| Arc::ptr_eq(c, card))
                });
                inside.map(|(_, wrong)| wrong)
            }
            _ => None,
        };
        wrong.map(|(wrong, why)| (shade(wrong), why.clone()))
    }

    fn frame(&mut self, ui: &mut Ui, id: Id, frame: &NodeFrame, words: bool) {
        let [x, y, w, h] = frame.area;
        let r = rect(x, y, w, h);
        let color = named(&frame.color).unwrap_or(t::TEXT_FAINT);
        let picked = self.nodes_picked.contains(&frame.id);
        let into = matches!(&self.nodes.grab, Some(Grab::Carry(c)) if c.frame.as_ref() == Some(&frame.id));
        let edge = if picked || into { t::AMBER } else { color.thin(0.5) };
        ui.framed(r, color.thin(0.12), edge, t::PANEL_RADIUS);
        let head = rect(x, y, w, TITLE);
        ui.fill(head, color.thin(0.25), t::PANEL_RADIUS);
        let title = if frame.title.is_empty() { "Frame" } else { &frame.title };
        self.name(ui, id, &frame.id, head.shrink(10.0, 0.0), title, words);
        if words {
            ui.line([x + w - 12.0, y + h - 3.0], [x + w - 3.0, y + h - 12.0], 1.5, color);
            ui.say(id.and(&*frame.id), Role::Group, &format!("Frame {title}"), head, |n| {
                n.set_selected(picked);
            });
        }
    }

    fn note(&mut self, ui: &mut Ui, id: Id, note: &CanvasNote, words: bool) {
        let [x, y, w, h] = note.area;
        let r = rect(x, y, w, h);
        let color = named(&note.color).unwrap_or(Color::hex(0xe8dfc4));
        let picked = self.nodes_picked.contains(&note.id);
        ui.framed(r, color.thin(0.2), if picked { t::AMBER } else { color.thin(0.5) }, 3.0);
        if !words {
            return;
        }
        let inner = r.inside(8.0);
        let me = id.and(("note", &*note.id));
        if self.nodes.renames.as_ref() == Some(&note.id) {
            let how = TextField {
                label: "Note",
                face: Face::Plain,
                lines: true,
                framed: false,
            };
            if !ui.typing(me) {
                ui.begin_typing(me, &note.text, false);
            }
            match ui.text_field(me, inner, &note.text, how) {
                Some(Typed::Done(text) | Typed::Enter(text)) => {
                    self.nodes.renames = None;
                    if *text != *note.text {
                        self.desk.run(
                            "set_sticky_note",
                            [("note", Value::Text(note.id.clone())), ("text", text.as_str().into())],
                        );
                    }
                }
                Some(Typed::Back(_)) => self.nodes.renames = None,
                _ => {}
            }
            return;
        }
        ui.within(r, |ui| {
            let lines: Vec<String> = note.text.lines().flat_map(|l| fitted(ui, l, inner.w)).collect();
            for (i, line) in lines.iter().enumerate() {
                let line_at = rect(inner.x, inner.y + i as f32 * 17.0, inner.w, 17.0);
                ui.label(line_at, line, Face::Plain, t::SMALL, t::TEXT);
            }
        });
        ui.line([x + w - 12.0, y + h - 3.0], [x + w - 3.0, y + h - 12.0], 1.5, color);
        ui.say(me, Role::Note, &note.text, r, |n| n.set_selected(picked));
    }

    /// The name of something on the canvas, or the field to give it another.
    fn name(&mut self, ui: &mut Ui, id: Id, of: &Name, r: Rect, now: &str, words: bool) -> f32 {
        if self.nodes.renames.as_ref() != Some(of) {
            if words {
                return ui.label(r, now, Face::Strong, t::BODY, t::VALUE);
            }
            bar(ui, r, now.len() as f32 * 7.0, t::VALUE);
            return 0.0;
        }
        let me = id.and("name");
        if !ui.typing(me) {
            ui.begin_typing(me, now, true);
        }
        let how = TextField {
            label: "Name",
            face: Face::Strong,
            lines: false,
            framed: true,
        };
        match ui.text_field(me, r.inside(1.0), now, how) {
            Some(Typed::Done(text) | Typed::Enter(text)) => {
                self.nodes.renames = None;
                if text != now {
                    let args = [
                        ("nodes", names(std::slice::from_ref(of))),
                        ("label", text.as_str().into()),
                    ];
                    self.desk.run("rename_nodes", args);
                }
            }
            Some(Typed::Back(_)) => self.nodes.renames = None,
            _ => {}
        }
        r.w
    }

    /// Whatever else this comes to read goes into [`Shows`] too.
    fn card(&mut self, ui: &mut Ui, id: Id, card: &NodeCard, wrong: Option<&(Color, String)>, words: bool) {
        let (r, me) = (place(card), id.and(&*card.id));
        let infos = self.nodes.infos.get();
        let info = infos.all.get(&card.id).map(|i| &**i);
        let dim = |c: Color| if card.muted { c.thin(0.45) } else { c };
        ui.quad(Quad::shadow(ui.px(r), t::SHADOW, ui.at(t::PANEL_RADIUS), ui.at(6.0)));
        let [(whole, ground), (head, shade_of)] = body(card);
        ui.framed(whole, ground, t::EDGE, t::PANEL_RADIUS);
        ui.fill(head, shade_of, t::PANEL_RADIUS - 1.0);
        let picked = self.nodes_picked.contains(&card.id);
        let edge = match () {
            () if picked && self.now.nodes.last() == Some(&card.id) => Some((t::VALUE, 2.0)),
            () if picked => Some((t::AMBER, 2.0)),
            () => wrong.map(|(color, _)| (*color, 1.5)),
        };
        // seen from far away too
        let least = |w: f32| ui.at(w).max(1.5);
        if let Some((edge, wide)) = edge {
            let around = Quad::plain(ui.px(r.inside(-1.0)), Color::NONE).round(ui.at(t::PANEL_RADIUS + 1.0));
            ui.quad(around.border(edge, least(wide)));
        }
        if self.canvases.preview.as_ref() == Some(&card.id) {
            let eye = rect(r.right() - 22.0, r.y - 20.0, 18.0, 18.0);
            ui.icon(eye, "hide_off", 16.0, t::CYAN);
        }

        // the head
        let mut head = rect(r.x + 4.0, r.y, r.w - 12.0, TITLE);
        let fold = head.left(16.0);
        let folds = matches!(card.kind, CardKind::Node | CardKind::Group | CardKind::Frame);
        if words && folds {
            ui.icon(
                fold,
                if card.folded { "tria_right" } else { "tria_down" },
                12.0,
                dim(t::TEXT),
            );
            if ui.touch(me.and("fold"), fold).clicked {
                self.desk
                    .run("fold_nodes", [("nodes", names(std::slice::from_ref(&card.id)))]);
            }
        }
        head.left(2.0);
        if let Some(number) = card.number.filter(|_| words) {
            let badge = head.cut_right(16.0).center(16.0, 16.0);
            ui.fill(badge, t::APP, 3.0);
            ui.centered(badge, &number.to_string(), Face::Strong, 11.0, t::CYAN);
            head.cut_right(4.0);
        }
        let w = self.name(ui, id, &card.id, head, &card.title, words);
        let of = if card.muted { "Muted" } else { &card.of };
        let mut rest = head;
        rest.left(w + 8.0);
        if words && rest.w > 24.0 {
            ui.label(rest, of, Face::Plain, 11.0, dim(t::TEXT_SOFT));
        }
        if words && !card.comment.is_empty() {
            let lines = fitted(ui, &card.comment, r.w.max(200.0));
            let top = r.y - 24.0 - lines.len() as f32 * 15.0; // over the tag of the object that shows it
            for (i, line) in lines.iter().enumerate() {
                let at = rect(r.x + 2.0, top + i as f32 * 15.0, r.w.max(200.0), 15.0);
                ui.label(at, line, Face::Plain, 11.0, t::TEXT_FAINT);
            }
        }

        // while the mouse is on what floats or holds something, it does nothing to the fields
        if !card.folded {
            self.card_rows(ui, me, card, words, info.zip(Some(infos.slow)));
        }
        for (output, all) in [(false, &card.inputs), (true, &card.outputs)] {
            for (i, plug) in all.iter().enumerate() {
                let [x, y] = card.plug(output, i as u32);
                self.plug(ui, card, plug, output, [x, y]);
                let on_row = !output && card.rows.iter().any(|row| card.plug_on(row) == Some(plug));
                if card.folded || on_row {
                    continue;
                }
                let line = rect(r.x + 12.0, y - LINE / 2.0, r.w / 2.0 - 16.0, LINE);
                let mut label = plug.label.to_string();
                if let Some(place) = plug.place {
                    label += &format!(" {}", place + 1);
                }
                if let Some(name) = &plug.lost {
                    label += &format!(": {name} is gone");
                }
                let label = &*label;
                let (line, color) = match plug.lost {
                    Some(_) => (rect(line.x, line.y, r.w - 24.0, LINE), t::WARNING),
                    None => (line, t::TEXT_SOFT),
                };
                match (words, output) {
                    (true, false) => drop(ui.label(line, label, Face::Plain, t::SMALL, dim(color))),
                    (true, true) => {
                        let w = ui.width(label, Face::Plain, t::SMALL).min(line.w);
                        let at = rect(r.right() - 12.0 - w, line.y, w, LINE);
                        ui.label(at, label, Face::Plain, t::SMALL, dim(t::TEXT_SOFT));
                    }
                    (false, false) => bar(ui, line, 40.0, t::TEXT_FAINT),
                    (false, true) => bar(ui, rect(r.right() - 52.0, line.y, 40.0, LINE), 40.0, t::TEXT_FAINT),
                }
            }
        }

        if let Some((color, why)) = wrong
            && words
        {
            let lines = fitted(ui, why, r.w);
            for (i, line) in lines.iter().take(4).enumerate() {
                let at = rect(r.x + 4.0, r.bottom() + 3.0 + i as f32 * 15.0, r.w, 15.0);
                ui.label(at, line, Face::Plain, t::SMALL, *color);
            }
        }
        if words {
            let label = match *card.of == *card.title {
                true => card.title.to_string(),
                false => format!("{}, {}", card.title, card.of),
            };
            ui.say(me, Role::ListItem, &label, r, |n| {
                n.set_author_id(&*card.id);
                n.set_selected(picked);
                if let Some((_, why)) = wrong {
                    n.set_description(why.as_str());
                } else if let Some(info) = info {
                    n.set_description(info.lines.join(", "));
                }
            });
        }
    }

    /// Everything on a card under its head and its plugs: settings, then what it made.
    fn card_rows(
        &mut self,
        ui: &mut Ui,
        me: Id,
        card: &NodeCard,
        words: bool,
        info: Option<(&Info, std::time::Duration)>,
    ) {
        let r = place(card);
        let scene = self.now.scene.clone();
        let mut rest = rect(r.x + 7.0, r.y + card.rows_at(), r.w - 14.0, r.h - card.rows_at());
        let seen = ui.clipped();
        for row in &card.rows {
            let line = rest.top(ROW);
            if !words {
                let mut bars = line.shrink(4.0, 5.0);
                bar(ui, bars.left(line.w * 0.4), line.w * 0.28, t::TEXT_FAINT);
                if zoomed_enough(self.nodes.zoom) {
                    ui.fill(bars, t::INPUT, 3.0);
                }
                continue;
            }
            if line.bottom() < seen.y || line.y > seen.bottom() {
                continue;
            }
            let Some((id, node)) = scene.nodes().name(&row.node).zip(scene.nodes().get(&row.node)) else {
                continue;
            };
            let named;
            let setting = match &row.label {
                Some(label) if !label.is_empty() => {
                    named = orrastra_scene::Setting {
                        name: label.clone(),
                        ..row.setting.clone()
                    };
                    &named
                }
                _ => row.setting,
            };
            self.setting(ui, line, Id::of("cards"), Of::Node(id, node, None), setting, row.part);
        }
        if card.more > 0 {
            let line = rest.top(LINE);
            if words {
                let touch = ui.touch(me.and("more"), line);
                let text = match (card.open, card.more) {
                    (true, _) => "Fewer settings".to_owned(),
                    (false, 1) => "1 more setting".to_owned(),
                    (false, many) => format!("{many} more settings"),
                };
                let mut line = line.shrink(4.0, 0.0);
                ui.icon(
                    line.left(14.0),
                    if card.open { "tria_down" } else { "tria_right" },
                    11.0,
                    t::TEXT_FAINT,
                );
                let color = if touch.hover { t::TEXT } else { t::TEXT_FAINT };
                ui.label(line, &text, Face::Plain, t::SMALL, color);
                ui.say(
                    me.and("more"),
                    Role::Button,
                    &format!("{text} of {}", card.title),
                    line,
                    |n| {
                        n.add_action(Action::Click);
                    },
                );
                if touch.clicked {
                    let args = [("nodes", names(std::slice::from_ref(&card.id)))];
                    self.desk.run("show_all_settings", args);
                }
            }
        }
        if card.picture {
            let all = rest.top(card.picture_height() + 8.0);
            let frame = rect(r.x + 8.0, all.y + 4.0, r.w - 16.0, card.picture_height());
            ui.fill(frame, t::CANVAS, 3.0);
            let pictures = self.nodes.pictures.get();
            match pictures.get(&card.id) {
                Some(Some(sheet)) => {
                    ui.sheet(sheet, frame, [frame.x, frame.y], 1.0);
                    if info.is_some_and(|(i, _)| i.old) {
                        // it shows how it was
                        ui.fill(frame, t::CANVAS.thin(0.6), 3.0);
                    }
                }
                Some(None) if words => {
                    ui.centered(frame, "Too much for a small picture", Face::Plain, 11.0, t::TEXT_OFF)
                }
                _ => {}
            }
        }
        let Some((info, slow)) = info else { return };
        let whole = rest;
        for i in 0..card.facts {
            let line = rest.top(LINE);
            if !words {
                bar(ui, line.shrink(4.0, 0.0), line.w * 0.5, t::CYAN.thin(0.5));
                continue;
            }
            let mut line = line.shrink(4.0, 0.0);
            if let Some(took) = info.took.filter(|_| i == 0) {
                let text = time(took);
                let w = ui.width(&text, Face::Plain, 11.0);
                let color = if took >= slow { t::WARNING } else { t::TEXT_FAINT };
                ui.label(line.cut_right(w), &text, Face::Plain, 11.0, color);
                line.cut_right(8.0);
            }
            let color = if info.old { t::TEXT_OFF } else { t::CYAN.thin(0.85) };
            let text = info.lines.get(i).map_or("", |l| l);
            ui.label(line, text, Face::Plain, 11.0, color);
        }
        if words && card.facts > 0 {
            ui.tip(me.and("made"), whole, ui.over(whole), &info.all);
        }
    }

    /// Where a wire goes in or out. While a wire is held, those that take it are lit.
    fn plug(&self, ui: &mut Ui, card: &NodeCard, plug: &Plug, output: bool, [x, y]: [f32; 2]) {
        let mut color = carries(&plug.carries);
        let mut half = PLUG;
        if let Some(Grab::Wire(pull)) = &self.nodes.grab {
            let fits = pull.output != output && pull.carries == plug.carries && pull.node != plug.node;
            if fits {
                half = PLUG + 1.5;
            } else {
                color = color.thin(0.3);
            }
        }
        if card.muted {
            color = color.thin(0.5);
        }
        let over = matches!(&self.nodes.hit, Some(Hit::Plug(p, o)) if *o == output && p == plug);
        if over {
            half += 1.5;
        }
        let dot = rect(x - half, y - half, half * 2.0, half * 2.0);
        // each kind has a shape of its own too, for those who don't tell the colors apart
        let round = match &*plug.carries {
            "geometry" | "objects" => half,
            "field" => 1.0,
            _ => half * 0.5,
        };
        let quad = Quad::plain(ui.px(dot), color).round(ui.at(round));
        ui.quad(quad.border(if over { t::VALUE } else { t::APP }, ui.at(1.5)));
        if plug.place.is_some() {
            // takes many
            ui.fill(rect(x - 1.5, y - 1.5, 3.0, 3.0), t::APP, 1.5);
        }
    }

    /// What the mouse holds, on top of it all.
    pub(super) fn draw_held(&mut self, ui: &mut Ui, canvas: &Canvas) {
        let Some(mouse) = ui.mouse() else { return };
        match &self.nodes.grab {
            Some(Grab::Wire(pull)) => {
                let color = carries(&pull.carries);
                for start in &pull.starts {
                    let way = if pull.output { [*start, mouse] } else { [mouse, *start] };
                    for two in curve(&way, 14).windows(2) {
                        ui.line(two[0], two[1], 2.5, color);
                    }
                }
                ui.asks.cursor = Cursor::Grab;
            }
            Some(Grab::Box) => {
                let from = self.nodes.pressed; // the canvas can have moved under the mouse
                let low = [from[0].min(mouse[0]), from[1].min(mouse[1])];
                let r = rect(low[0], low[1], (from[0] - mouse[0]).abs(), (from[1] - mouse[1]).abs());
                ui.fill(r, t::TEXT.thin(0.08), 0.0);
                let around = Quad::plain(ui.px(r), Color::NONE).border(t::TEXT.thin(0.7), 1.0);
                ui.quad(around);
            }
            Some(Grab::Line { points, what }) => {
                let color = what.color();
                for two in points.windows(2) {
                    ui.line(two[0], two[1], 2.0 / self.nodes.zoom, color);
                }
            }
            _ => {}
        }
        if let Some(wire) = &self.nodes.wire
            && wire_of(canvas, wire).is_none()
        {
            self.nodes.wire = None;
        }
    }
}

/// A line where words are too small to read.
fn bar(ui: &mut Ui, r: Rect, wide: f32, color: Color) {
    ui.fill(
        rect(r.x, r.middle()[1] - 3.0, wide.min(r.w), 6.0),
        color.thin(0.55),
        3.0,
    );
}

fn zoomed_enough(zoom: f32) -> bool {
    zoom >= BARS
}
