// SPDX-License-Identifier: GPL-3.0-or-later
//! What floats over the window: search, the inputs of a tool, and the question before a scene goes. The inputs come from the list
//! of tools, so every tool that needs some can be used by hand.

use orrastra_core::{Args, Ask, Command, State, Who, count_pattern, saved as saved_selections, search};
use orrastra_scene::{Kind, Map, Name, Setting, Value, unit_settings};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Change, Face, Id, Numeric, Rect, TextField, Typed, Ui, Unit, What, rect, theme as t};

use crate::Inside;
use crate::side::shown_unit;

pub struct Form {
    command: &'static Command,
    values: Map,
    fresh: bool,
    /// It was done already: every change does it over.
    done: bool,
    /// What there is to choose from, for a name that has to be there already.
    names: Vec<Name>,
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
            && let Some(object) = &now.active
        {
            values.set("label", Value::Text(now.scene.label(object).clone()));
            // a script can pick something else while the name is being typed
            values.set("objects", Value::Text(object.clone()));
        }
        let saved = command.inputs.iter().any(|i| *i.id == *"name")
            && matches!(command.id, "select_saved" | "rename_selection" | "delete_selection");
        let names: Vec<Name> = if saved {
            saved_selections(&now.scene).into_iter().map(|s| s.0).collect()
        } else {
            vec![]
        };
        if let Some(first) = names.first() {
            values.set("name", Value::Text(first.clone()));
        }
        if command.id == "set_units" {
            for s in unit_settings() {
                values.set(&s.id, now.scene.unit_setting(s).clone());
            }
        }
        Form {
            names,
            command,
            values,
            fresh: true,
            done: false,
        }
    }

    /// The inputs of the last thing done, to change them.
    pub fn of_last(now: &State) -> Option<Form> {
        let last = now.last.as_ref()?;
        Some(Form {
            command: last.command,
            values: last.args.0.clone(),
            fresh: true,
            done: true,
            names: vec![],
        })
    }

    /// The few things an input can be.
    fn choices(&self, input: &Setting) -> Option<Vec<Name>> {
        match &input.kind {
            Kind::Choice(all) => Some(all.to_vec()),
            _ if *input.id == *"name" && !self.names.is_empty() => Some(self.names.clone()),
            _ => None,
        }
    }

    /// What it asks for. Not the id of what is made. What gets a new name is what was active when the form opened, and what was
    /// done stays done to the same things.
    fn asked(&self) -> Vec<&'static Setting> {
        let asks = |i: &&'static Setting| match &*i.id {
            "new" | "among" => false,
            "objects" | "nodes" => !self.done && self.command.id != "rename",
            "object" | "to" | "node" | "source" | "target" | "collections" | "collection" | "inside" | "from"
            | "before" | "above" => !self.done,
            // numbers that were left out: there is nothing to go on from
            id => !(self.done && matches!(self.values.get(id), None | Some(Value::Null))),
        };
        self.command.inputs.iter().filter(asks).collect()
    }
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
        self.history_box(ui, whole);
        self.collection_box(ui, whole);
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
                None => {
                    let mut args = self.in_this_view(f.command, f.args.clone());
                    let Ok(objects) = self.not_hidden(f.command) else {
                        return;
                    };
                    if let Some(objects) = objects {
                        args.0.set("objects", objects);
                    }
                    self.desk.ask(Ask {
                        id: f.command.id.into(),
                        args,
                        drag: None,
                    });
                }
            }
        }
        if !self.look.search && ui.is_open(id) {
            ui.shut();
        }
    }

    fn form_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("form");
        let hidden = self.drawn_in(self.look.at, &self.parts.get()).1;
        let Some(form) = &mut self.form else { return };
        let asked = form.asked();
        let before = form.values.clone();
        if form.fresh {
            form.fresh = false;
            ui.open(id, whole);
            let text = asked
                .iter()
                .find(|i| matches!(i.kind, Kind::Text) && !form.done && form.choices(i).is_none());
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
        // so many choices beside each other
        const ACROSS: usize = 4;
        let rows = |form: &Form| -> usize {
            let rows = |i: &&Setting| form.choices(i).map_or(1, |all| all.len().div_ceil(ACROSS).max(1));
            asked.iter().map(rows).sum()
        };
        let mut area = middle(whole, 460.0, 112.0 + rows(form) as f32 * 36.0);
        let mut help = form.command.help.to_owned();
        if form.command.id == "select_pattern"
            && let Some(pattern) = form.values.text("pattern").filter(|p| !p.trim().is_empty())
        {
            use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
            let number = BuildHasherDefault::<DefaultHasher>::default().hash_one(&**pattern);
            let (now, pattern) = (self.now.clone(), pattern.clone());
            let work =
                move |_: &usize, _: &orrastra_core::Job| Ok(count_pattern(&now, &pattern, |o| !hidden.contains(o)));
            self.counted
                .keep_up(&self.desk, "Counting", (self.now.version, number), work);
            help = format!("{} found", self.counted.get());
        }
        if form.done {
            // beside what it changes, not over it
            (area.x, area.y) = (self.view_area.x + 10.0, self.view_area.bottom() - area.h - 10.0);
        }
        let mut over = None;
        let units = self.units.clone();
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(14.0);
            ui.label(inner.top(22.0), name, Face::Strong, t::TITLE, t::TEXT);
            ui.label(inner.top(24.0), &help, Face::Plain, t::SMALL, t::TEXT_FAINT);
            inner.top(4.0);
            for input in asked {
                let mut row = inner.top(30.0);
                inner.top(6.0);
                let me = id.and(&*input.id);
                ui.label(row.left(110.0), &input.name, Face::Plain, t::BODY, t::TEXT_SOFT);
                if let Some(all) = form.choices(input) {
                    let now = form
                        .values
                        .get(&input.id)
                        .and_then(Value::text)
                        .unwrap_or_default()
                        .to_owned();
                    let across = all.len().min(ACROSS) as f32;
                    let w = (row.w - 4.0 * (across - 1.0)) / across;
                    let whole = row;
                    for (i, c) in all.iter().enumerate() {
                        if i > 0 && i % ACROSS == 0 {
                            row = inner.top(30.0);
                            inner.top(6.0);
                            (row.x, row.w) = (whole.x, whole.w);
                        }
                        if ui.button(me.and(&**c), row.left(w), c, now == **c) {
                            form.values.set(&input.id, Value::Text(c.clone()));
                        }
                        row.left(4.0);
                    }
                    continue;
                }
                match &input.kind {
                    Kind::Switch => {
                        let on = form.values.get(&input.id) == Some(&Value::Bool(true));
                        if ui.check(me, row, &input.name, on) {
                            form.values.set(&input.id, (!on).into());
                        }
                        ui.tip(me, row, ui.over(row), &format!("{}\n{}", input.name, input.help));
                    }
                    Kind::Number(r) => {
                        let x = form.values.get(&input.id).and_then(Value::number).unwrap_or_default();
                        let how = numeric(r, shown_unit(&units, &input.unit));
                        let default = input.default.number().unwrap_or_default();
                        if let Some(change) = ui.number(me, row, &input.name, x, &how) {
                            let x = after(x, default, change);
                            form.values
                                .set(&input.id, if r.whole { Value::Int(x as i64) } else { x.into() });
                        }
                    }
                    Kind::Numbers(r) => {
                        let mut all: Vec<f64> = match form.values.get(&input.id).and_then(Value::list) {
                            Some(l) => l.iter().filter_map(Value::number).collect(),
                            None => vec![0.0; 3],
                        };
                        let how = numeric(r, shown_unit(&units, &input.unit));
                        let w = (row.w - 8.0) / all.len().max(1) as f32;
                        for i in 0..all.len() {
                            let axis = ["X", "Y", "Z", "W"][i.min(3)];
                            if let Some(change) = ui.number(me.and(i), row.left(w), axis, all[i], &how) {
                                match change.what {
                                    What::Row(new) if new.len() == all.len() => all = new,
                                    _ => {
                                        let default = input.default.list().and_then(|l| l.get(i)?.number());
                                        all[i] = after(all[i], default.unwrap_or_default(), change);
                                    }
                                }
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
            if form.done {
                over = ui
                    .button(id.and("done"), row.cut_right(110.0), "Done", true)
                    .then_some(false);
                return;
            }
            if ui.button(id.and("do"), row.cut_right(110.0), name, true) {
                over = Some(true);
            }
            row.cut_right(8.0);
            if ui.button(id.and("cancel"), row.cut_right(90.0), "Cancel", false) {
                over = Some(false);
            }
        });
        if form.done && form.values != before {
            let new = form.values.iter().filter(|(n, v)| before.get(n) != Some(v));
            let inputs: Map = new.map(|(n, v)| (n.clone(), v.clone())).collect();
            self.desk.run("adjust_last", [("inputs", Value::Map(inputs))]);
        }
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
                let given = values.iter().filter(|(_, v)| **v != Value::Null);
                let args = given.map(|(n, v)| (n.clone(), v.clone())).collect();
                self.desk.ask(Ask {
                    id: form.command.id.into(),
                    args: self.in_this_view(form.command, args),
                    drag: None,
                });
            }
        }
    }

    /// Every step there is to undo, the oldest first, and what was undone. A click goes there.
    fn history_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("history");
        if !self.look.history {
            self.listing = false;
            return;
        }
        let history = self.desk.history();
        let (done, all) = (history.done.len(), history.done.len() + history.undone.len());
        let area = middle(whole, 420.0, 66.0 + (all + 1).min(16) as f32 * t::ROW);
        if !ui.is_open(id) {
            if std::mem::take(&mut self.listing) {
                self.look.history = false; // Escape, or a click beside it
                return;
            }
            self.listing = true;
            ui.open(id, whole);
            let at = done as f32 * t::ROW;
            ui.scroll_to(id, rect(0.0, 0.0, 0.0, area.h - 66.0), at, at + t::ROW);
        }
        let mut chosen = None;
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(14.0);
            ui.label(inner.top(28.0), "Undo History", Face::Strong, t::TITLE, t::TEXT);
            let first = if history.dropped {
                "Older steps are gone"
            } else {
                "Start"
            };
            ui.scroll(id, inner, (all + 1) as f32 * t::ROW, |ui, top| {
                let seen = ui.clipped();
                let from = ((seen.y - top) / t::ROW).max(0.0) as usize;
                let to = (((seen.bottom() - top) / t::ROW).ceil().max(0.0) as usize).min(all + 1);
                for step in from..to {
                    let r = rect(inner.x, top + step as f32 * t::ROW, inner.w - 8.0, t::ROW);
                    let (name, who) = match step.checked_sub(1) {
                        None => (first, Who::Person),
                        Some(i) if i < done => (&*history.done[i].0, history.done[i].1),
                        Some(i) => (&*history.undone[i - done].0, history.undone[i - done].1),
                    };
                    let me = id.and(step);
                    let touch = ui.press(me, r);
                    let now = step == done;
                    if now || touch.hover {
                        ui.fill(r, if now { t::ROW_PICKED } else { t::ROW_HOVER }, t::RADIUS);
                    }
                    let mut line = r.shrink(8.0, 0.0);
                    if who == Who::Script {
                        let w = ui.width("Script", Face::Plain, t::SMALL);
                        ui.label(line.cut_right(w), "Script", Face::Plain, t::SMALL, t::CYAN);
                    }
                    let color = if step > done { t::TEXT_OFF } else { t::TEXT };
                    ui.label(line, name, Face::Plain, t::BODY, color);
                    ui.say(me, Role::MenuItem, name, r, |n| n.set_selected(now));
                    if touch.clicked && !now {
                        chosen = Some(step);
                    }
                }
            });
        });
        if let Some(step) = chosen {
            self.desk.run("go_to_step", [("step", Value::Int(step as i64))]);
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

/// What a number of a form is after the person did something to it. A form has nothing to take back but the number itself.
fn after(x: f64, default: f64, change: Change) -> f64 {
    match change.what {
        What::To(to) | What::Slide { to, .. } => to,
        What::Add(by) => x + by,
        What::Times(by) => x * by,
        What::Default => default,
        What::Row(all) => all.first().copied().unwrap_or(x),
        What::Back => x,
    }
}

/// A range as the toolkit wants it.
pub fn numeric<'a>(r: &orrastra_scene::Range, unit: Unit<'a>) -> Numeric<'a> {
    Numeric {
        low: r.min,
        high: r.max,
        usual: r.usual,
        // an angle turns on past its usual range
        stops: unit.kept != "°",
        step: r.step,
        decimals: r.decimals,
        whole: r.whole,
        unit,
        mixed: false,
        off: None,
        name: None,
        along: &[],
        group: None,
    }
}
