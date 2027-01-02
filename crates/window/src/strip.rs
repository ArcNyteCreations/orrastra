// SPDX-License-Identifier: GPL-3.0-or-later
//! The strip over the view: the settings of the tool that runs, of the last thing done, or of the step whose part is picked. All
//! are the same, so a number that was dragged can be made exact right after, without looking for it.

use orrastra_core::{SHAPE, beveled_by};
use orrastra_nodes::light::Measure;
use orrastra_scene::{Kind, Name, Range, Setting, Units, Value};
use orrastra_tools::{Control, Of, Strip, Turned};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Change, Face, Id, Item, Numeric, Rect, TextField, Typed, Ui, Unit, What, rect, theme as t};

use crate::Inside;
use crate::cutting::is_cutter;
use crate::form::{after, numeric};
use crate::painting::VALUE;
use crate::side::{axis, choice_name, light_unit, shown_unit};

const ROW: f32 = 28.0;
const NOTE: f32 = 22.0;
const FIELD: f32 = 74.0;
const GAP: f32 = 14.0;
/// More settings are in the panel at the right.
const MOST: usize = 14;

/// A setting that was turned.
pub(crate) struct Turn {
    pub value: Value,
    /// Holds together all that one drag on it does.
    pub drag: Option<u64>,
    /// The drag was given up.
    pub back: bool,
}

/// A number, several of them, a switch or a choice, where the person can turn it.
pub(crate) fn turned(ui: &mut Ui, id: Id, mut r: Rect, s: &Setting, now: Option<&Value>, unit: Unit) -> Option<Turn> {
    let turn = |value: Value, change: &Change| Turn {
        value,
        drag: change.drag,
        back: matches!(change.what, What::Back(_)),
    };
    let kept = |x: f64, r: &Range| if r.whole { Value::Int(x as i64) } else { x.into() };
    let at_once = |value: Value| Turn {
        value,
        drag: None,
        back: false,
    };
    match &s.kind {
        Kind::Switch => {
            let on = now == Some(&Value::Bool(true));
            let pressed = ui.check(id, r, &s.name, on);
            ui.tip(id, r, ui.over(r), &format!("{}\n{}", s.name, s.help));
            pressed.then(|| at_once((!on).into()))
        }
        Kind::Number(range) => {
            let x = now.and_then(Value::number).unwrap_or_default();
            let how = Numeric {
                zero: s.at_zero(),
                ..numeric(range, unit)
            };
            let change = ui.number(id, r, &s.name, x, &how)?;
            let default = s.default.number().unwrap_or_default();
            Some(turn(kept(after(x, default, change.clone()), range), &change))
        }
        Kind::Numbers(range) => {
            let all: Vec<f64> = match now.and_then(Value::list) {
                Some(l) => l.iter().filter_map(Value::number).collect(),
                None => vec![0.0; 3],
            };
            let how = numeric(range, unit);
            let w = (r.w - 4.0 * (all.len().max(1) - 1) as f32) / all.len().max(1) as f32;
            let mut new = None;
            for i in 0..all.len() {
                let axis = match &*s.id {
                    "span" => axis(s, i),
                    _ => ["X", "Y", "Z", "W"][i.min(3)].into(),
                };
                if let Some(change) = ui.number(id.and(i), r.left(w), &axis, all[i], &how) {
                    let mut to = all.clone();
                    match &change.what {
                        What::Row(row) if row.len() == all.len() => to.clone_from(row),
                        _ => {
                            let default = s.default.list().and_then(|l| l.get(i)?.number());
                            to[i] = after(all[i], default.unwrap_or_default(), change.clone());
                        }
                    }
                    let to = to.into_iter().map(|x| kept(x, range)).collect();
                    new = Some(turn(Value::List(to), &change));
                }
                r.left(4.0);
            }
            new
        }
        Kind::Color(range) => {
            let rgb = now.and_then(Value::numbers).unwrap_or_default();
            let change = ui.color(id, r, &s.name, rgb, &numeric(range, unit))?;
            let value = match &change.what {
                What::Row(all) => Value::List(all.iter().map(|x| (*x).into()).collect()),
                What::Default => s.default.clone(),
                What::Back(_) => Value::Null,
                _ => return None,
            };
            Some(turn(value, &change))
        }
        Kind::Choice(all) => {
            let now = now.and_then(Value::text).unwrap_or_default();
            let items = all.iter().map(|choice| Item {
                text: choice_name(all, choice),
                ..Item::default()
            });
            let items: Vec<Item> = items.collect();
            let at = all.iter().position(|c| **c == *now).unwrap_or(all.len());
            let chosen = ui.choice(id, r, &s.name, &items, at)?;
            Some(at_once(Value::Text(all[chosen].clone())))
        }
        _ => None,
    }
}

/// What a strip needs to be on screen.
#[derive(Default)]
pub(crate) struct Strips {
    /// It was closed when the scene had this version.
    shut: Option<u64>,
    /// F9: at the mouse, until something else is done.
    at_mouse: Option<[f32; 2]>,
    /// It opens with the next picture: what asked for it closes first.
    opens: bool,
    /// The step that was last changed here. It stays open for the next number.
    mine: Option<Name>,
}

/// A setting that has room in a strip. One without a name is for scripts and the hand.
fn fits(control: &Control) -> bool {
    match &control.setting.kind {
        _ if control.setting.name.is_empty() => false,
        Kind::Number(_) | Kind::Color(_) | Kind::Switch | Kind::Choice(_) => true,
        Kind::Numbers(_) => control.value.list().is_some_and(|l| l.len() < 5),
        Kind::Text => control.value.text().is_some_and(|t| t.len() < 60),
        _ => false,
    }
}

impl Inside {
    fn strip_now(&self) -> Option<Strip> {
        if let Some(run) = &self.drag {
            return Some(run.drag.strip());
        }
        if let Some(strip) = self.brush_strip() {
            return Some(strip);
        }
        if self.strips.shut == Some(self.now.version) {
            return None;
        }
        // with a point, an edge or a face in hand: the step that made it
        // but first the rule that picked it
        let ruled = self.now.last.as_ref().is_some_and(|l| l.began.is_some());
        let part = self
            .now
            .parts
            .last()
            .filter(|_| self.look.tool == Some(SHAPE) && !ruled);
        if let Some(anchor) = part {
            let made: Name = (&*anchor.handle.of[anchor.on].by).into();
            let bevel = beveled_by(&self.now.scene, anchor);
            return Strip::of_step(&self.now, &bevel.unwrap_or(made));
        }
        // the cut that was picked, or drawn last
        if self.look.tool.is_some_and(is_cutter)
            && let [node] = &self.now.nodes[..]
            && self.now.scene.nodes().get(node).is_some_and(|n| *n.kind == *"cut")
        {
            return Strip::of_step(&self.now, node);
        }
        let last = self.now.last.as_ref()?;
        if let Some(strip) = self.strip_of_mine() {
            return Some(strip);
        }
        last.command.menu?;
        if last.command.inputs.iter().any(|s| ["nodes", "node"].contains(&&*s.id)) {
            return None; // its hand is elsewhere
        }
        self.strip_of_last()
    }

    /// Of the step that was changed here, while that is the last thing done and what it makes is still picked.
    fn strip_of_mine(&self) -> Option<Strip> {
        let (now, mine) = (&self.now, self.strips.mine.as_ref()?);
        let changed = now.last.as_ref()?.args.0.text("node") == Some(mine);
        let object = now.scene.objects().get(now.active.as_ref()?)?;
        (changed && object.node() == Some(mine)).then(|| Strip::of_step(now, mine))?
    }

    /// Of the last thing done. What was added has its size in its step.
    fn strip_of_last(&self) -> Option<Strip> {
        if let Some(strip) = self.strip_of_mine() {
            return Some(strip);
        }
        let last = self.now.last.as_ref()?;
        if matches!(last.command.menu, Some(("Add", 0..=2)))
            && let Some(object) = self.now.active.as_ref().and_then(|a| self.now.scene.objects().get(a))
            && let Some(node) = object.node()
        {
            return Strip::of_step(&self.now, node);
        }
        Strip::of_last(&self.now)
    }

    /// F9: the last thing done, at the mouse.
    pub(crate) fn strip_at_mouse(&mut self, ui: &mut Ui) {
        self.strips = Strips {
            at_mouse: Some(ui.mouse().unwrap_or(self.view_area.middle())),
            opens: true,
            ..Strips::default()
        };
        ui.again(0.0);
    }

    /// The one at the mouse, over everything.
    pub(crate) fn strip_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("strip at mouse");
        let Some([x, y]) = self.strips.at_mouse else { return };
        if std::mem::take(&mut self.strips.opens) {
            ui.open_at_mouse(id);
        }
        let open = ui.is_open(id);
        let strip = self.strip_of_last().filter(|_| open);
        let Some(strip) = strip.and_then(|s| Laid::new(ui, s, whole.w - 40.0)) else {
            self.strips.at_mouse = None;
            if open {
                self.desk.note("The last step has nothing to adjust here");
            }
            return;
        };
        let [w, h] = strip.size();
        let r = rect(
            (x - 20.0).min(whole.right() - w - 8.0).max(whole.x + 8.0),
            (y - 12.0).min(whole.bottom() - h - 8.0).max(whole.y + 8.0),
            w,
            h,
        );
        ui.above(r, |ui| self.draw_strip(ui, r, &strip));
    }

    /// The one that stays over the view, at the lower left.
    pub(crate) fn strip(&mut self, ui: &mut Ui, view: Rect) {
        if self.strips.at_mouse.is_some() || self.form.is_some() {
            return;
        }
        let Some(strip) = self.strip_now() else { return };
        let notes = self.strip_notes(&strip);
        let Some(mut strip) = Laid::new(ui, strip, view.w - 28.0) else {
            return;
        };
        strip.notes = notes;
        // in a small view what one works on is not to lie under it; the panel at the right has the rest
        while strip.rows.len() > 1 && strip.size()[1] > view.h / 5.0 {
            strip.rows.pop();
        }
        let [w, h] = strip.size();
        let r = rect(view.x + 14.0, view.bottom() - 72.0 - h, w, h);
        if view.h < h + 190.0 {
            return; // the view is what counts
        }
        self.draw_strip(ui, r, &strip);
    }

    /// What there is to know about what it did.
    fn strip_notes(&mut self, strip: &Strip) -> Vec<String> {
        let now = self.now.clone();
        let Some(part) = now.parts.last() else { return vec![] };
        let runs = |id: &str| match &strip.of {
            Of::Drag => self.drag.as_ref().is_some_and(|run| run.drag.tool().command.id == id),
            Of::Last(_) => now.last.as_ref().is_some_and(|last| last.command.id == id),
            Of::Step(_) | Of::Brush => false,
        };
        let step = match &strip.of {
            Of::Step(step) => Some(step.clone()),
            _ if runs("bevel") => beveled_by(&now.scene, part),
            _ => None,
        };
        match (step, &part.object) {
            (Some(step), Some(object)) => self.bevel_says(&now.scene, object, &step),
            _ => vec![],
        }
    }

    fn draw_strip(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        Laid {
            strip,
            title,
            rows,
            notes,
        }: &Laid,
    ) {
        let id = Id::of("strip");
        ui.framed(area, t::PANEL.thin(0.94), t::EDGE, t::PANEL_RADIUS);
        ui.say(id, Role::Group, &format!("Settings of {}", strip.title), area, |_| {});
        let mut inner = area.shrink(10.0, 7.0);
        let units = self.units.clone();
        let mut turns = vec![];
        for (n, row) in rows.iter().enumerate() {
            let mut line = inner.top(ROW);
            inner.top(6.0);
            if n == 0 {
                let words = strip.title.trim_end_matches("...");
                ui.label(line.left(*title), words, Face::Strong, t::BODY, t::TEXT);
                line.left(GAP);
            }
            for Cell { at, label, field } in row {
                let c = &strip.controls[*at];
                let is_switch = matches!(c.setting.kind, Kind::Switch);
                let color = if c.moves { t::AMBER } else { t::TEXT_SOFT };
                let (words, r) = if is_switch {
                    let r = line.left(*field);
                    let words = line.left(*label);
                    (words, r)
                } else {
                    let words = line.left(*label);
                    (words, line.left(*field))
                };
                ui.label(words, &label_of(c), Face::Plain, t::BODY, color);
                line.left(GAP);
                let me = id.and(&*c.setting.id);
                if strip.of == Of::Drag {
                    // the mouse has the tool in its hand, so these are no fields: a click puts down what it holds
                    let color = if c.typed || c.moves { t::AMBER } else { t::VALUE };
                    ui.label(r, &said(&c.setting, &c.value, &units), Face::Mono, t::SMALL, color);
                } else if matches!(c.setting.kind, Kind::Text) {
                    let how = TextField {
                        label: &c.setting.name,
                        face: Face::Plain,
                        lines: false,
                        framed: true,
                    };
                    let now = c.value.text().unwrap_or_default().to_owned();
                    if let Some(Typed::Done(text) | Typed::Enter(text)) = ui.text_field(me, r, &now, how)
                        && text != now
                    {
                        let value = text.as_str().into();
                        turns.push((
                            c,
                            Turn {
                                value,
                                drag: None,
                                back: false,
                            },
                        ));
                    }
                } else {
                    let measure = match &strip.of {
                        Of::Step(node) => {
                            let object = self.now.active.as_ref();
                            Measure::of(&self.now.scene, node, object, &c.setting.id, self.time())
                        }
                        _ => None,
                    };
                    let unit = match &measure {
                        Some(measure) => light_unit(measure, &c.setting.unit),
                        None => shown_unit(&units, &c.setting.unit),
                    };
                    let turn = turned(ui, me, r, &c.setting, Some(&c.value), unit);
                    turns.extend(turn.map(|turn| (c, turn)));
                }
            }
        }
        for (i, note) in notes.iter().enumerate() {
            let r = inner.top(NOTE);
            ui.label(r, note, Face::Plain, t::BODY, t::AMBER);
            ui.say(id.and(("note", i)), Role::Label, note, r, |_| {});
        }
        if strip.of != Of::Drag {
            let r = rect(area.right() - 30.0, area.y + 9.0, 24.0, 24.0);
            if ui.tool(
                id.and("shut"),
                r,
                "cancel",
                "Close until something else is done",
                false,
                None,
            ) {
                (self.strips.shut, self.strips.at_mouse) = (Some(self.now.version), None);
                self.strips.mine = None;
                ui.shut();
            }
        }
        let _ = ui.touch(id, area); // a click beside a field is not for what lies under it
        for (control, turn) in turns {
            if let Some(drag) = turn.drag.filter(|_| turn.back && matches!(strip.of, Of::Step(_))) {
                self.desk.take_back(drag);
                continue;
            }
            match strip.set(&control.setting.id, turn.value, turn.drag) {
                Ok(Turned::Ask(ask)) => {
                    if let Of::Step(node) = &strip.of {
                        self.strips.mine = Some(node.clone());
                    }
                    self.desk.ask(ask);
                }
                Ok(Turned::Brush(id, value)) => self.set_brush(&id, value),
                Ok(Turned::Tool(_)) => {}
                Err(why) => self.desk.tell(&why, true),
            }
        }
    }
}

fn label_of(control: &Control) -> String {
    if control.setting.id.starts_with(VALUE) {
        return String::new(); // the switch beside it has the name
    }
    match control.key {
        Some(key) => format!("{} ({key})", control.setting.name),
        None => control.setting.name.to_string(),
    }
}

/// What a setting is, in short.
pub(crate) fn said(s: &Setting, value: &Value, units: &Units) -> String {
    let unit = shown_unit(units, &s.unit);
    let one = |x: f64| {
        let long = format!("{:.3}", unit.out(x) + 0.0);
        let short = long.trim_end_matches('0').trim_end_matches('.');
        if short == "-0" {
            "0".to_owned()
        } else {
            short.to_owned()
        }
    };
    let name = if unit.shown.is_empty() { unit.kept } else { unit.shown };
    match (value, value.number(), value.list()) {
        (Value::Bool(on), ..) => if *on { "on" } else { "off" }.into(),
        (_, Some(x), _) => format!("{} {name}", one(x)),
        (_, _, Some(all)) => {
            let all: Vec<String> = all.iter().filter_map(Value::number).map(one).collect();
            format!("{} {name}", all.join("  "))
        }
        _ => {
            let text = value.text().unwrap_or_default();
            match &s.kind {
                Kind::Choice(all) => choice_name(all, text).to_owned(),
                _ => text.to_owned(),
            }
        }
    }
}

/// A strip in rows as wide as there is room.
struct Laid {
    strip: Strip,
    /// How wide its title is.
    title: f32,
    rows: Vec<Vec<Cell>>,
    /// Lines below them.
    notes: Vec<String>,
}

struct Cell {
    /// Which control.
    at: usize,
    label: f32,
    field: f32,
}

impl Laid {
    /// None when nothing is left to show.
    fn new(ui: &mut Ui, mut strip: Strip, room: f32) -> Option<Laid> {
        strip.controls.retain(fits);
        if strip.of != Of::Brush {
            strip.controls.truncate(MOST); // a brush has no panel
        }
        if strip.controls.is_empty() {
            return None;
        }
        let title = ui.width(strip.title.trim_end_matches("..."), Face::Strong, t::BODY);
        let (mut rows, mut x) = (vec![vec![]], title + GAP);
        for (at, control) in strip.controls.iter().enumerate() {
            let label = ui.width(&label_of(control), Face::Plain, t::BODY) + 8.0;
            let field = match &control.setting.kind {
                Kind::Switch => 26.0,
                Kind::Numbers(_) => FIELD * control.value.list().map_or(3, <[Value]>::len) as f32,
                Kind::Choice(_) | Kind::Text => 120.0,
                _ => FIELD + 10.0,
            };
            let wide = label + field + GAP;
            if x + wide > room - 50.0 && x > 0.0 {
                rows.push(vec![]);
                x = 0.0;
            }
            x += wide;
            rows.last_mut().expect("there is one").push(Cell { at, label, field });
        }
        Some(Laid {
            strip,
            title,
            rows,
            notes: vec![],
        })
    }

    fn size(&self) -> [f32; 2] {
        let wide = self
            .rows
            .iter()
            .map(|r| r.iter().map(|c| c.label + c.field + GAP).sum::<f32>());
        let first = [self.title + GAP].into_iter().chain(std::iter::repeat(0.0));
        let wide = wide.zip(first).map(|(row, more)| row + more).fold(0.0, f32::max);
        [
            wide + 46.0,
            self.rows.len() as f32 * (ROW + 6.0) + self.notes.len() as f32 * NOTE + 8.0,
        ]
    }
}
