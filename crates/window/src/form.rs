// SPDX-License-Identifier: GPL-3.0-or-later
//! What floats over the window: the inputs of a tool, and the question before a scene goes. The inputs come from the list
//! of tools, so every tool that needs some can be used by hand.

use orrastra_core::{
    Args, Ask, Command, Run, State, Who, count_pattern, kept_planes, names_things, saved as saved_selections,
};
use orrastra_scene::{Kind, Map, Name, Setting, Value, color_settings, render_settings, unit_settings};
use orrastra_tools::counts;
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Change, Face, Id, Item, Numeric, Rect, TextField, Typed, Ui, Unit, What, rect, theme as t};

use crate::Inside;
use crate::messages::wrapped;
use crate::side::shown_unit;
use crate::strip::turned;

pub struct Form {
    command: &'static Command,
    values: Map,
    fresh: bool,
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
        if command.id == "change_copies" {
            for (name, value) in orrastra_core::copies_now(now).iter() {
                values.set(name, value.clone());
            }
        }
        let is_face = |p: &orrastra_nodes::Anchor| p.handle.kind == orrastra_field::HandleKind::Face;
        if command.id == "mirror_part" && now.parts.iter().any(is_face) {
            values.set("across", "face".into());
        }
        let saved = command.inputs.iter().any(|i| *i.id == *"name")
            && matches!(command.id, "select_saved" | "rename_selection" | "delete_selection");
        let names: Vec<Name> = if saved {
            saved_selections(&now.scene).into_iter().map(|s| s.0).collect()
        } else if matches!(command.id, "use_work_plane" | "forget_work_plane") {
            kept_planes(now)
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
        if command.id == "set_render_settings" {
            for (_, s) in render_settings() {
                values.set(&s.id, now.scene.render_setting(&s.id).clone());
            }
        }
        Form {
            names,
            command,
            values,
            fresh: true,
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

    /// The few things an input can be.
    fn choices(&self, input: &Setting) -> Option<Vec<Name>> {
        match &input.kind {
            Kind::Choice(all) => Some(all.to_vec()),
            _ if ["name", "material"].contains(&&*input.id) && !self.names.is_empty() => Some(self.names.clone()),
            _ => None,
        }
    }

    /// What it asks for. Not the id of what is made. What gets a new name is what was active when the form opened.
    fn asked(&self) -> Vec<&'static Setting> {
        let asks = |i: &&'static Setting| match &*i.id {
            // a place on the canvas, where one looks from and a part of a shape are for scripts and the hand
            "new" | "among" | "at" | "seen_from" | "seen_along" | "parts" | "follow" | "around" => false,
            "render" => false, // the list of renders has buttons for that
            id if self.given.contains(&id) => false,
            _ if !counts(self.command.id, i, |id| self.values.get(id).cloned()) => false,
            // it is about what is picked, but for the commands that pick by name
            "objects" | "nodes" => ["select", "select_nodes", "set_switch"].contains(&self.command.id),
            _ => true,
        };
        self.command.inputs.iter().filter(asks).collect()
    }
}

/// A box in the upper middle of the window.
pub fn middle(whole: Rect, w: f32, h: f32) -> Rect {
    let w = w.min(whole.w - 20.0);
    let h = h.min(whole.h - 16.0);
    rect(
        whole.x + (whole.w - w) / 2.0,
        (whole.h * 0.18).min(whole.h - h - 8.0).max(8.0),
        w,
        h,
    )
}

impl Inside {
    pub fn over_everything(&mut self, ui: &mut Ui, whole: Rect) {
        self.search_box(ui, whole);
        self.form_box(ui, whole);
        self.strip_box(ui, whole);
        self.solid_box(ui, whole);
        self.history_box(ui, whole);
        self.collection_box(ui, whole);
        self.kit_box(ui, whole);
        self.files_box(ui, whole);
        self.color_menu(ui);
        self.report_box(ui, whole);
        self.memory_box(ui, whole);
        self.messages_box(ui, whole);
        self.jobs_box(ui, whole);
        self.renders_box(ui, whole);
        self.help_box(ui, whole);
        self.about_box(ui, whole);
        self.broke_box(ui, whole);
        self.page_boxes(ui, whole);
        self.menus_at_mouse(ui);
    }

    /// A form whose command was refused comes back as it was filled in. Not in the way of something newer.
    fn form_back(&mut self, ui: &mut Ui) {
        if self.sent.is_none() || self.desk.behind() {
            return;
        }
        let refused = self.desk.take_refused();
        let form = self
            .sent
            .take_if(|f| refused.is_some_and(|ask| *ask.id == *f.command.id));
        self.sent = None;
        if let Some(form) = form.filter(|_| self.form.is_none() && !ui.something_open()) {
            self.form = Some(Form { fresh: true, ..form });
            ui.again(0.0);
        }
    }

    fn form_box(&mut self, ui: &mut Ui, whole: Rect) {
        self.form_back(ui);
        let id = Id::of("form");
        let hidden = self.drawn_in(self.look.at, &self.parts.get()).1;
        let Some(form) = &mut self.form else { return };
        let asked = form.asked();
        if form.fresh {
            form.fresh = false;
            ui.open(id, whole);
            let text = asked
                .iter()
                .find(|i| matches!(i.kind, Kind::Text) && form.choices(i).is_none());
            if let Some(first) = text {
                let value = form
                    .values
                    .get(&first.id)
                    .and_then(Value::text)
                    .unwrap_or_default()
                    .to_owned();
                ui.begin_typing(id.and(&*first.id), &value, true);
            } else if let Some(first) = asked.first().filter(|i| matches!(i.kind, Kind::Number(_))) {
                ui.open_field(id.and(&*first.id));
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
        let area = middle(whole, WIDE, high);
        let does = (ui.width(name, Face::Plain, t::BODY) + 28.0).clamp(110.0, WIDE - 126.0);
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
                    let w = (row.w - 4.0 * (all.len() as f32 - 1.0)) / all.len() as f32;
                    let longest = all.iter().map(|c| c.len()).max().unwrap_or(0);
                    if all.len() > 5 || longest as f32 * 8.0 + 8.0 > w {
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
                    for c in &all {
                        if ui.state_button(me.and(&**c), row.left(w), c, now == **c) {
                            form.values.set(&input.id, Value::Text(c.clone()));
                        }
                        row.left(4.0);
                    }
                    continue;
                }
                match &input.kind {
                    Kind::Switch | Kind::Number(_) | Kind::Numbers(_) => {
                        if let Some(turn) = turned(
                            ui,
                            me,
                            row,
                            input,
                            form.values.get(&input.id),
                            shown_unit(&units, &input.unit),
                        ) {
                            form.values.set(&input.id, turn.value);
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
            if ui.button(id.and("do"), row.cut_right(does), name, true) {
                over = Some(true);
            }
            row.cut_right(8.0);
            if ui.button(id.and("cancel"), row.cut_right(90.0), "Cancel", false) {
                over = Some(false);
            }
            // the button that stands out
            if over.is_none() && !ui.is_typing() && !ui.menu_open() && ui.key("Return") {
                over = Some(true);
            }
        });
        if let Some(yes) = over
            && let Some(form) = self.form.take()
        {
            ui.shut();
            if yes {
                // Text for a setting that takes something else: a number, on or off, a list.
                let mut values = form.values.clone();
                for input in form.command.inputs.iter().filter(|i| names_things(i)) {
                    if values.text(&input.id).is_some_and(|t| t.trim().is_empty()) {
                        values.set(&input.id, Value::Null); // no names are left out, and not a list of none
                    }
                }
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
                drop(self.desk.take_refused());
                let mut args = self.in_this_view(form.command, args);
                if form.command.id == "create_camera"
                    && let Some((low, high)) = self.filmed(args.0.text("object"))
                {
                    args.0.set(
                        "around",
                        Value::List([low, high].concat().into_iter().map(Value::from).collect()),
                    );
                }
                self.desk.ask(Ask {
                    id: form.command.id.into(),
                    args,
                    drag: None,
                });
                self.sent = Some(form);
            }
        }
    }

    /// Every step there is to undo, the oldest first, and what was undone. A click goes there. Opened by Repeat Step it has only the steps
    /// that are done, and a click does one again.
    fn history_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("history");
        if !self.look.history {
            (self.listing, self.repeats) = (false, false);
            return;
        }
        let repeats = self.repeats;
        let history = self.desk.history();
        let (done, all) = (history.done.len(), history.done.len() + history.undone.len());
        let begins = usize::from(repeats);
        // under the steps, the names the scene is held under
        let rows = if repeats { done } else { all + 1 + history.marks.len() };
        let area = middle(whole, 420.0, 66.0 + rows.min(16) as f32 * t::ROW);
        if !ui.is_open(id) {
            if std::mem::take(&mut self.listing) {
                self.look.history = false; // Escape, or a click beside it
                return;
            }
            self.listing = true;
            ui.open(id, whole);
            let at = (done - begins.min(done)) as f32 * t::ROW;
            ui.scroll_to(id, rect(0.0, 0.0, 0.0, area.h - 66.0), at, at + t::ROW);
            ui.give_keys(id.and(done));
        }
        let lit = (begins..begins + rows).find(|step| ui.focus == Some(id.and(*step)));
        for (key, down) in [("Up", false), ("Down", true)] {
            if let Some(lit) = lit
                && ui.key(key)
            {
                let to = if down { lit + 1 } else { lit.saturating_sub(1) };
                let to = to.clamp(begins, begins + rows - 1);
                let at = (to - begins) as f32 * t::ROW;
                ui.scroll_to(id, rect(0.0, 0.0, 0.0, area.h - 66.0), at, at + t::ROW);
                ui.give_keys(id.and(to));
            }
        }
        let (mut chosen, mut again) = (None, None);
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(14.0);
            let mut head = inner.top(28.0);
            let title = if repeats { "Repeat Step" } else { "Undo History" };
            let w = ui.label(head, title, Face::Strong, t::TITLE, t::TEXT);
            if repeats {
                head.left(w + 12.0);
                ui.label(
                    head,
                    "Does it with what is picked now",
                    Face::Plain,
                    t::SMALL,
                    t::TEXT_FAINT,
                );
            }
            let first = if history.dropped {
                "Older steps are gone"
            } else {
                "Start"
            };
            ui.scroll(id, inner, rows as f32 * t::ROW, |ui, top| {
                let seen = ui.clipped();
                let from = ((seen.y - top) / t::ROW).max(0.0) as usize;
                let to = (((seen.bottom() - top) / t::ROW).ceil().max(0.0) as usize).min(rows);
                for step in from + begins..to + begins {
                    let r = rect(inner.x, top + (step - begins) as f32 * t::ROW, inner.w - 8.0, t::ROW);
                    let mark = step.checked_sub(all + 1).map(|i| &*history.marks[i]);
                    let (name, who) = match step.checked_sub(1) {
                        _ if mark.is_some() => (mark.unwrap_or_default(), Who::Person),
                        None => (first, Who::Person),
                        Some(i) if i < done => (&*history.done[i].0, history.done[i].1),
                        Some(i) => (&*history.undone[i - done].0, history.undone[i - done].1),
                    };
                    let me = id.and(step);
                    let now = step == done && !repeats;
                    if now || ui.over(r) {
                        ui.fill(r, if now { t::ROW_PICKED } else { t::ROW_HOVER }, t::RADIUS);
                    }
                    let mut line = r.shrink(8.0, 0.0);
                    let did = step.checked_sub(1).and_then(|i| history.did.get(i)?.as_ref());
                    // the arrow lies in the row, so it comes first: the first to ask gets the press
                    if did.is_some() && ui.over(r) && !repeats {
                        let tip = "Do this again, with what is picked now";
                        if ui.tool(me.and("again"), line.cut_right(24.0), "loop_forwards", tip, false, None) {
                            again = Some(step);
                        }
                    }
                    let touch = ui.press(me, r);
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
                    let off = repeats && did.is_none();
                    let color = if off || step > done && mark.is_none() {
                        t::TEXT_OFF
                    } else {
                        t::TEXT
                    };
                    if off {
                        ui.tip(
                            me,
                            r,
                            touch.hover,
                            "This was more than one command, so it can't be repeated",
                        );
                    }
                    ui.label(line, name, Face::Plain, t::BODY, color);
                    ui.say(me, Role::MenuItem, name, r, |n| n.set_selected(now));
                    match touch.clicked && !now {
                        true if repeats => again = again.or(did.map(|_| step)),
                        true => chosen = Some(step),
                        false => {}
                    }
                }
            });
        });
        if let Some(step) = again {
            self.desk.run("repeat_step", [("step", Value::Int(step as i64))]);
            if repeats {
                ui.shut();
                self.look.history = false;
            }
        }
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

    /// Asks before something is lost: what is not saved, and tells what stops or goes on.
    pub fn ask_to_save(&mut self, ui: &mut Ui, whole: Rect, first: &str, told: &[String]) -> Option<Answer> {
        let id = Id::of("leave");
        if !ui.is_open(id) {
            return Some(Answer::Cancel);
        }
        let changed = self.now.changed();
        if !changed && told.is_empty() {
            ui.shut();
            return Some(Answer::DontSave); // it was saved meanwhile
        }
        let lines = usize::from(changed) + told.len();
        let area = middle(whole, 480.0, 98.0 + 24.0 * lines as f32);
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
            for more in lost.iter().chain(told) {
                let line = inner.top(24.0);
                ui.label(line, more, Face::Plain, t::BODY, t::TEXT_FAINT);
                ui.say(id.and(&**more), Role::Label, more, line, |_| {});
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
        zero: "",
        mixed: false,
        off: None,
        edge: None,
        says: None,
        name: None,
        along: &[],
        group: None,
        rungs: &[],
    }
}
