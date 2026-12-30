// SPDX-License-Identifier: GPL-3.0-or-later
//! What floats over the window: search, the inputs of a tool, and the question before a scene goes. The inputs come from the list
//! of tools, so every tool that needs some can be used by hand.

use orrastra_core::{Args, Ask, Command, State, search};
use orrastra_scene::{Kind, Map, Setting, Value};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Face, Id, Numeric, Rect, TextField, Typed, Ui, rect, theme as t};

use crate::Inside;

pub struct Form {
    command: &'static Command,
    values: Map,
    fresh: bool,
}

pub enum Answer {
    Save,
    DontSave,
    Cancel,
}

impl Form {
    pub fn new(command: &'static Command, now: &State) -> Form {
        let mut values: Map = command
            .inputs
            .iter()
            .map(|i| (i.id.clone(), i.default.clone()))
            .collect();
        if command.id == "rename"
            && let Some(object) = now.picked.last().and_then(|n| now.scene.object_of(n))
        {
            let label = now
                .scene
                .objects()
                .get(object)
                .and_then(|o| o.text("label"))
                .unwrap_or(object);
            values.set("label", Value::Text(label.clone()));
            // a script can pick something else while the name is being typed
            values.set("nodes", now.picked.last().cloned().map_or(Value::Null, Value::Text));
        }
        Form {
            command,
            values,
            fresh: true,
        }
    }
}

/// What a form asks for. What gets a new name is what was picked when the form opened.
fn asked(command: &'static Command) -> impl Iterator<Item = &'static Setting> {
    let known = command.id == "rename";
    command.inputs.iter().filter(move |i| !known || &*i.id != "nodes")
}

/// A box in the upper middle of the window.
fn middle(whole: Rect, w: f32, h: f32) -> Rect {
    let w = w.min(whole.w - 20.0);
    rect(
        whole.x + (whole.w - w) / 2.0,
        (whole.h * 0.18).max(8.0),
        w,
        h.min(whole.h - 16.0),
    )
}

impl Inside {
    pub fn over_everything(&mut self, ui: &mut Ui, whole: Rect) {
        self.search_box(ui, whole);
        self.form_box(ui, whole);
        self.report_box(ui, whole);
    }

    fn search_box(&mut self, ui: &mut Ui, whole: Rect) {
        let (id, field) = (Id::of("search"), Id::of("search field"));
        if !self.look.search {
            self.searching = false;
            if ui.is_open(id) {
                ui.shut();
            }
            return;
        }
        if !ui.is_open(id) {
            if std::mem::take(&mut self.searching) {
                self.look.search = false; // a click beside it
                return;
            }
            self.searching = true;
            self.search.clear();
            self.found = 0;
            ui.open(id, whole);
            ui.begin_typing(field, "", true);
        }
        let found = search(&self.search);
        let area = middle(whole, 560.0, 60.0 + 12.0 * t::ROW);
        let rows = found.len();
        for (key, by) in [("Down", 1), ("Up", rows.saturating_sub(1))] {
            if rows > 0 && ui.key(key) {
                self.found = (self.found + by) % rows;
                let at = self.found as f32 * t::ROW;
                ui.scroll_to(id, rect(0.0, 0.0, 0.0, 12.0 * t::ROW), at, at + t::ROW);
            }
        }
        let mut chosen = None;
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(8.0);
            let how = TextField {
                label: "Search every tool",
                face: Face::Plain,
                lines: false,
                framed: true,
            };
            let typed = ui.text_field(field, inner.top(34.0), &self.search, how);
            inner.top(6.0);
            match typed {
                Some(Typed::Now(text)) => {
                    self.search = text;
                    self.found = 0;
                    ui.scroll_to(id, inner, 0.0, 0.0);
                    ui.again(0.0);
                }
                Some(Typed::Enter(_)) => {
                    chosen = found.get(self.found).map(|_| self.found);
                    self.look.search = false;
                }
                Some(Typed::Back(_)) => self.look.search = false,
                // a click on a line, or beside it all
                Some(Typed::Done(_)) | None => {}
            }
            ui.scroll(id, inner, rows as f32 * t::ROW, |ui, top| {
                for (i, f) in found.iter().enumerate() {
                    let r = rect(inner.x, top + i as f32 * t::ROW, inner.w - 8.0, t::ROW);
                    if r.bottom() < inner.y || r.y > inner.bottom() {
                        continue;
                    }
                    let me = id.and((f.command.id, &f.name));
                    let touch = ui.touch(me, r);
                    if i == self.found || touch.hover {
                        ui.fill(r, t::ROW_PICKED, t::RADIUS);
                    }
                    let off = (f.command.refuses)(&self.now);
                    let color = if off.is_some() { t::TEXT_OFF } else { t::TEXT };
                    let mut line = r.shrink(8.0, 0.0);
                    let menu = f.command.menu.map_or("", |m| m.0);
                    let keys = f.command.keys.first().copied().unwrap_or_default();
                    let w = ui.width(keys, Face::Plain, t::SMALL);
                    ui.label(line.cut_right(w), keys, Face::Plain, t::SMALL, t::TEXT_FAINT);
                    line.cut_right(12.0);
                    let w = ui.label(line, &f.name, Face::Plain, t::BODY, color);
                    line.left(w + 10.0);
                    let more = off.map_or(format!("{menu}  {}", f.command.help), str::to_owned);
                    ui.label(line, &more, Face::Plain, t::SMALL, t::TEXT_OFF);
                    ui.say(me, Role::MenuItem, &f.name, r, |_| {});
                    if touch.clicked {
                        chosen = Some(i);
                    }
                }
            });
        });
        if let Some(i) = chosen {
            let f = &found[i];
            self.look.search = false;
            match (f.command.refuses)(&self.now) {
                Some(why) => self.desk.tell(why, true),
                None if f.args == Args::default() => self.go(ui, f.command.id),
                None => self.desk.ask(Ask {
                    id: f.command.id.into(),
                    args: f.args.clone(),
                    drag: None,
                }),
            }
        }
        if !self.look.search && ui.is_open(id) {
            ui.shut();
        }
    }

    fn form_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("form");
        let Some(form) = &mut self.form else { return };
        if form.fresh {
            form.fresh = false;
            ui.open(id, whole);
            let text = asked(form.command).find(|i| matches!(i.kind, Kind::Text));
            if let Some(first) = text {
                let value = form
                    .values
                    .get(&first.id)
                    .and_then(Value::text)
                    .unwrap_or_default()
                    .to_owned();
                ui.begin_typing(id.and(&*first.id), &value, true);
            }
        } else if !ui.is_open(id) {
            self.form = None;
            return;
        }
        let name = form.command.name.trim_end_matches("...");
        let area = middle(whole, 460.0, 112.0 + asked(form.command).count() as f32 * 36.0);
        let mut over = None;
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(14.0);
            ui.label(inner.top(22.0), name, Face::Strong, t::TITLE, t::TEXT);
            ui.label(inner.top(24.0), form.command.help, Face::Plain, t::SMALL, t::TEXT_FAINT);
            inner.top(4.0);
            for input in asked(form.command) {
                let mut row = inner.top(30.0);
                inner.top(6.0);
                let me = id.and(&*input.id);
                ui.label(row.left(110.0), &input.name, Face::Plain, t::BODY, t::TEXT_SOFT);
                match &input.kind {
                    Kind::Choice(all) => {
                        let now = form
                            .values
                            .get(&input.id)
                            .and_then(Value::text)
                            .unwrap_or_default()
                            .to_owned();
                        let w = (row.w - 4.0 * (all.len() as f32 - 1.0)) / all.len() as f32;
                        for c in all.iter() {
                            if ui.button(me.and(&**c), row.left(w), c, now == **c) {
                                form.values.set(&input.id, Value::Text(c.clone()));
                            }
                            row.left(4.0);
                        }
                    }
                    Kind::Numbers(r) => {
                        let mut all: Vec<f64> = match form.values.get(&input.id).and_then(Value::list) {
                            Some(l) => l.iter().filter_map(Value::number).collect(),
                            None => vec![0.0; 3],
                        };
                        let how = numeric(r, &input.unit);
                        let w = (row.w - 8.0) / all.len().max(1) as f32;
                        for i in 0..all.len() {
                            let axis = ["X", "Y", "Z", "W"][i.min(3)];
                            if let Some((x, _)) = ui.number(me.and(i), row.left(w), axis, all[i], &how) {
                                all[i] = x;
                                form.values
                                    .set(&input.id, Value::List(all.iter().map(|x| (*x).into()).collect()));
                            }
                            row.left(4.0);
                        }
                    }
                    _ => {
                        let how = TextField {
                            label: &input.help,
                            face: Face::Plain,
                            lines: false,
                            framed: true,
                        };
                        let value = form
                            .values
                            .get(&input.id)
                            .and_then(Value::text)
                            .unwrap_or_default()
                            .to_owned();
                        match ui.text_field(me, row, &value, how) {
                            Some(Typed::Now(text)) => form.values.set(&input.id, text.as_str().into()),
                            Some(Typed::Done(text)) => form.values.set(&input.id, text.as_str().into()),
                            Some(Typed::Enter(text)) => {
                                form.values.set(&input.id, text.as_str().into());
                                over = Some(true);
                            }
                            Some(Typed::Back(_)) => over = Some(false),
                            None => {}
                        }
                    }
                }
            }
            let mut row = inner.cut_bottom(30.0);
            if ui.button(id.and("do"), row.cut_right(110.0), name, true) {
                over = Some(true);
            }
            row.cut_right(8.0);
            if ui.button(id.and("cancel"), row.cut_right(90.0), "Cancel", false) {
                over = Some(false);
            }
        });
        if let Some(yes) = over
            && let Some(form) = self.form.take()
        {
            ui.shut();
            if yes {
                // Text for a setting that takes something else: a number, on or off, a list.
                let mut values = form.values;
                if let Some(Value::Text(text)) = values.get("value").cloned()
                    && let Ok(value) = Value::read(&text)
                {
                    values.set("value", value);
                }
                self.desk.ask(Ask {
                    id: form.command.id.into(),
                    args: values
                        .iter()
                        .filter(|(_, v)| **v != Value::Null)
                        .map(|(n, v)| (n.clone(), v.clone()))
                        .collect(),
                    drag: None,
                });
            }
        }
    }

    fn report_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("report");
        let Some(text) = self.report.as_ref().filter(|_| ui.is_open(id)) else {
            return;
        };
        let lines: Vec<&str> = text.lines().collect();
        let area = middle(whole, 860.0, 90.0 + lines.len() as f32 * 20.0);
        let mut done = false;
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(14.0);
            ui.label(inner.top(26.0), "Speed Trial", Face::Strong, t::TITLE, t::TEXT);
            for line in &lines {
                ui.label(inner.top(20.0), line, Face::Mono, t::SMALL, t::TEXT_SOFT);
            }
            let mut row = inner.cut_bottom(30.0);
            done = ui.button(id.and("close"), row.cut_right(90.0), "Close", true) || ui.key("Return");
            row.cut_right(8.0);
            if ui.button(id.and("copy"), row.cut_right(90.0), "Copy", false) {
                ui.asks.copy = Some(text.clone());
            }
        });
        if done {
            ui.shut();
        }
    }

    pub fn ask_to_save(&mut self, ui: &mut Ui, whole: Rect, first: &str) -> Option<Answer> {
        let id = Id::of("leave");
        if !ui.is_open(id) {
            return Some(Answer::Cancel);
        }
        let area = middle(whole, 440.0, 122.0);
        let mut answer = None;
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(14.0);
            let ask = format!("Save {} {first}?", self.now.name());
            ui.label(inner.top(24.0), &ask, Face::Strong, t::TITLE, t::TEXT);
            let more = "What changed since the last save is lost otherwise.";
            ui.label(inner.top(24.0), more, Face::Plain, t::BODY, t::TEXT_FAINT);
            let mut row = inner.cut_bottom(30.0);
            if ui.button(id.and("save"), row.cut_right(100.0), "Save", true) || ui.key("Return") {
                answer = Some(Answer::Save);
            }
            row.cut_right(8.0);
            if ui.button(id.and("no"), row.cut_right(110.0), "Don't Save", false) {
                answer = Some(Answer::DontSave);
            }
            row.cut_right(8.0);
            if ui.button(id.and("cancel"), row.cut_right(90.0), "Cancel", false) {
                answer = Some(Answer::Cancel);
            }
        });
        if answer.is_some() {
            ui.shut();
        }
        answer
    }
}

/// A range as the toolkit wants it.
pub fn numeric<'a>(r: &orrastra_scene::Range, unit: &'a str) -> Numeric<'a> {
    Numeric {
        low: r.min,
        high: r.max,
        usual: r.usual,
        step: r.step,
        decimals: r.decimals,
        whole: r.whole,
        unit,
    }
}
