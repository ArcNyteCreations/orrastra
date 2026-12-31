// SPDX-License-Identifier: GPL-3.0-or-later
//! What floats over the window: the inputs of a tool, and the question before a scene goes. The inputs come from the list
//! of tools, so every tool that needs some can be used by hand.

use orrastra_core::{Args, Ask, Command, Run, State, Who, count_pattern, saved as saved_selections};
use orrastra_scene::{Kind, Map, Name, Setting, Value, color_settings, unit_settings};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Change, Face, Id, Item, Numeric, Rect, TextField, Typed, Ui, Unit, What, rect, theme as t};

use crate::Inside;
use crate::messages::wrapped;
use crate::side::shown_unit;

pub struct Form {
    command: &'static Command,
    values: Map,
    fresh: bool,
    /// It was done already: every change does it over.
    done: bool,
    /// What whoever opened it knows already, so it doesn't ask.
    given: Vec<&'static str>,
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
        } else if command.inputs.iter().any(|i| *i.id == *"material") {
            let mut all: Vec<Name> = now
                .scene
                .materials()
                .iter()
                .filter_map(|(_, m)| m.label().cloned())
                .collect();
            all.sort();
            all
        } else {
            vec![]
        };
        if let Some(first) = names.first() {
            values.set("name", Value::Text(first.clone()));
        }
        let own = match command.id {
            "set_units" => unit_settings(),
            "set_colors" => color_settings(),
            _ => &[],
        };
        for s in own {
            values.set(&s.id, now.scene.own_setting(s));
        }
        Form {
            names,
            command,
            values,
            fresh: true,
            done: false,
            given: vec![],
        }
    }

    /// The same, but these inputs are known.
    pub fn with(
        command: &'static Command,
        now: &State,
        given: impl IntoIterator<Item = (&'static str, Value)>,
    ) -> Form {
        let mut form = Form::new(command, now);
        for (name, value) in given {
            form.values.set(name, value);
            form.given.push(name);
        }
        form
    }

    /// The inputs of the last thing done, to change them.
    pub fn of_last(now: &State) -> Option<Form> {
        let last = now.last.as_ref()?;
        Some(Form {
            command: last.command,
            values: last.args.0.clone(),
            fresh: true,
            done: true,
            given: vec![],
            names: vec![],
        })
    }

    /// The few things an input can be.
    fn choices(&self, input: &Setting) -> Option<Vec<Name>> {
        match &input.kind {
            Kind::Choice(all) => Some(all.to_vec()),
            _ if ["name", "material"].contains(&&*input.id) && !self.names.is_empty() => Some(self.names.clone()),
            _ => None,
        }
    }

    /// What it asks for. Not the id of what is made. What gets a new name is what was active when the form opened, and what was
    /// done stays done to the same things.
    fn asked(&self) -> Vec<&'static Setting> {
        let asks = |i: &&'static Setting| match &*i.id {
            // a place on the canvas is for scripts and the hand
            "new" | "among" | "at" => false,
            id if self.given.contains(&id) => false,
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
pub fn middle(whole: Rect, w: f32, h: f32) -> Rect {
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
        self.files_box(ui, whole);
        self.color_menu(ui);
        self.report_box(ui, whole);
        self.memory_box(ui, whole);
        self.messages_box(ui, whole);
        self.jobs_box(ui, whole);
        self.help_box(ui, whole);
        self.about_box(ui, whole);
        self.broke_box(ui, whole);
        self.page_boxes(ui, whole);
        self.menus_at_mouse(ui);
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
        let mut help = form.command.help.to_owned();
        if form.command.id == "select_pattern"
            && let Some(pattern) = form.values.text("pattern").filter(|p| !p.trim().is_empty())
        {
            use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
            let number = BuildHasherDefault::<DefaultHasher>::default().hash_one(&**pattern);
            let (now, pattern) = (self.now.clone(), pattern.clone());
            let work = move |_: &usize, _: &_| Ok(count_pattern(&now, &pattern, |o| !hidden.contains(o)));
            self.counted
                .keep_up(&self.desk, "Counting", (self.now.version, number, 0), work);
            help = format!("{} found", self.counted.get());
        }
        const WIDE: f32 = 460.0;
        const LINE: f32 = 18.0;
        let help = wrapped(ui, &help, WIDE - 28.0);
        let high = 94.0 + help.len() as f32 * LINE + asked.len() as f32 * 36.0;
        let mut area = middle(whole, WIDE, high);
        let does = (ui.width(name, Face::Plain, t::BODY) + 28.0).clamp(110.0, WIDE - 126.0);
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
            for line in &help {
                ui.label(inner.top(LINE), line, Face::Plain, t::SMALL, t::TEXT_FAINT);
            }
            inner.top(10.0);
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
                    if all.len() > 5 {
                        let items: Vec<Item> = all
                            .iter()
                            .map(|c| Item {
                                text: crate::material::shown_choice(&input.id, c),
                                ..Item::default()
                            })
                            .collect();
                        let at = all.iter().position(|c| **c == *now).unwrap_or(all.len());
                        if let Some(i) = ui.choice(me, row, &input.name, &items, at) {
                            form.values.set(&input.id, Value::Text(all[i].clone()));
                        }
                        continue;
                    }
                    let w = (row.w - 4.0 * (all.len() as f32 - 1.0)) / all.len() as f32;
                    for c in &all {
                        if ui.state_button(me.and(&**c), row.left(w), c, now == **c) {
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
            if ui.button(id.and("do"), row.cut_right(does), name, true) {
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
                let args: Args = values
                    .iter()
                    .filter(|(_, v)| **v != Value::Null)
                    .map(|(n, v)| (n.clone(), v.clone()))
                    .collect();
                if let Run::Window(run) = form.command.run {
                    run(&mut self.look, &args);
                    ui.again(0.0);
                    return;
                }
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
        // under the steps, the names the scene is held under
        let rows = all + 1 + history.marks.len();
        let area = middle(whole, 420.0, 66.0 + rows.min(16) as f32 * t::ROW);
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
            ui.scroll(id, inner, rows as f32 * t::ROW, |ui, top| {
                let seen = ui.clipped();
                let from = ((seen.y - top) / t::ROW).max(0.0) as usize;
                let to = (((seen.bottom() - top) / t::ROW).ceil().max(0.0) as usize).min(rows);
                for step in from..to {
                    let r = rect(inner.x, top + step as f32 * t::ROW, inner.w - 8.0, t::ROW);
                    let mark = step.checked_sub(all + 1).map(|i| &*history.marks[i]);
                    let (name, who) = match step.checked_sub(1) {
                        _ if mark.is_some() => (mark.unwrap_or_default(), Who::Person),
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
                    let by = match who {
                        Who::Person => "",
                        Who::Script => "Script",
                        Who::Addon => "Add-on",
                        Who::Ai(_) => "AI",
                    };
                    let w = ui.width(by, Face::Plain, t::SMALL);
                    ui.label(line.cut_right(w), by, Face::Plain, t::SMALL, t::CYAN);
                    if mark.is_some() {
                        let w = ui.width("Held", Face::Plain, t::SMALL);
                        ui.label(line.cut_right(w), "Held", Face::Plain, t::SMALL, t::AMBER);
                    }
                    let color = if step > done && mark.is_none() {
                        t::TEXT_OFF
                    } else {
                        t::TEXT
                    };
                    ui.label(line, name, Face::Plain, t::BODY, color);
                    ui.say(me, Role::MenuItem, name, r, |n| n.set_selected(now));
                    if touch.clicked && !now {
                        chosen = Some(step);
                    }
                }
            });
        });
        match chosen.map(|step| step.checked_sub(all + 1).ok_or(step)) {
            Some(Ok(mark)) => {
                let name = Value::Text(history.marks[mark].clone());
                self.desk.run("fetch", [("mark", name)]);
            }
            Some(Err(step)) => self.desk.run("go_to_step", [("step", Value::Int(step as i64))]),
            None => {}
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

    /// Asks before something is lost: what is not saved, and with `running` what would stop.
    pub fn ask_to_save(&mut self, ui: &mut Ui, whole: Rect, first: &str, running: &[String]) -> Option<Answer> {
        let id = Id::of("leave");
        if !ui.is_open(id) {
            return Some(Answer::Cancel);
        }
        let changed = self.now.changed();
        if !changed && running.is_empty() {
            ui.shut();
            return Some(Answer::DontSave); // it was saved meanwhile
        }
        let stops = match running {
            [] => None,
            [one] => Some(format!("{one} is still running, and stops.")),
            [one, more @ ..] => Some(format!("{one} and {} more are still running, and stop.", more.len())),
        };
        let area = middle(whole, 440.0, if changed && stops.is_some() { 146.0 } else { 122.0 });
        let mut answer = None;
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(14.0);
            let ask = match changed {
                true => format!("Save {} {first}?", self.now.name()),
                false => "Close Orrastra?".into(),
            };
            ui.label(inner.top(24.0), &ask, Face::Strong, t::TITLE, t::TEXT);
            let lost = changed.then(|| "What changed since the last save is lost otherwise.".to_owned());
            for more in lost.into_iter().chain(stops) {
                ui.label(inner.top(24.0), &more, Face::Plain, t::BODY, t::TEXT_FAINT);
            }
            let mut row = inner.cut_bottom(30.0);
            if changed {
                if ui.button(id.and("save"), row.cut_right(100.0), "Save", true) || ui.key("Return") {
                    answer = Some(Answer::Save);
                }
                row.cut_right(8.0);
            }
            let no = if changed { "Don't Save" } else { "Close" };
            if ui.button(id.and("no"), row.cut_right(110.0), no, !changed) || !changed && ui.key("Return") {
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

/// What a number of a form is after the person did something to it.
pub fn after(x: f64, default: f64, change: Change) -> f64 {
    match change.what {
        What::To(to) | What::Slide { to, .. } => to,
        What::Add(by) => x + by,
        What::Times(by) => x * by,
        What::Default => default,
        What::Row(all) | What::Back(all) => all.first().copied().unwrap_or(x),
        What::Says(_) => x,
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
        says: None,
        name: None,
        along: &[],
        group: None,
    }
}
