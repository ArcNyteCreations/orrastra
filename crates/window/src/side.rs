// SPDX-License-Identifier: GPL-3.0-or-later
//! The right side: every object, and every setting of what is picked.

use std::sync::Arc;

use orrastra_core::RowKind;
use orrastra_nodes::Facts;
use orrastra_scene::{Kind, Name, Node, Setting, Value, kind};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Color, Face, Id, Item, Rect, TextField, Typed, Ui, rect, theme as t};

use crate::Inside;
use crate::form::numeric;
use crate::nodes::shade;

/// Steps of an object shown under each other.
const STEPS: usize = 24;

/// One line of the settings.
enum Line<'a> {
    Head(&'a Name, &'a Arc<Node>, bool),
    /// A setting, or one number of one that has several.
    Set(&'a Name, &'a Arc<Node>, &'a Setting, Option<usize>),
    Note(String),
    /// One line of why a node has no result.
    Wrong(String, Color),
    Gap,
}

impl Line<'_> {
    fn height(&self) -> f32 {
        match self {
            Line::Head(..) => 34.0,
            Line::Set(..) => 28.0,
            Line::Note(_) => 24.0,
            Line::Wrong(..) => 18.0,
            Line::Gap => 8.0,
        }
    }
}

/// A text in lines no wider than this.
fn fitted(ui: &mut Ui, text: &str, wide: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let last = lines.last_mut().expect("there is one");
        let longer = if last.is_empty() {
            word.into()
        } else {
            format!("{last} {word}")
        };
        if last.is_empty() || ui.width(&longer, Face::Plain, t::SMALL) <= wide {
            *last = longer;
        } else {
            lines.push(word.into());
        }
    }
    lines
}

fn size(facts: &Facts) -> String {
    let many = |x: u64, one, more| match x {
        1 => format!("1 {one}"),
        _ => format!("{} {more}", grouped(x)),
    };
    let mut text = many(facts.points, "point", "points");
    if facts.faces > 0 {
        text += &format!(", {}", many(facts.faces, "face", "faces"));
    }
    if let Some([low, high]) = facts.bounds {
        let [x, y, z] = std::array::from_fn(|i| (f64::from(high[i] - low[i]) * 1000.0).round() / 1000.0);
        text += &format!(", {x} × {y} × {z} m");
    }
    text
}

/// 1,234,567
fn grouped(x: u64) -> String {
    let digits = x.to_string();
    let start = digits.len() % 3;
    let mut text = digits[..start].to_string();
    for (i, digit) in digits[start..].chars().enumerate() {
        if i % 3 == 0 && !text.is_empty() {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

impl Inside {
    /// Something was picked elsewhere: its line in the list is scrolled to.
    pub fn show_picked(&mut self, ui: &mut Ui) {
        self.nodes.follow = !self.frames_nodes(ui);
        let Some(last) = self.now.picked.last() else { return };
        if let Some(i) = self
            .reading
            .rows
            .iter()
            .position(|r| r.node == *last && r.kind == RowKind::Object)
        {
            let y = i as f32 * t::ROW;
            ui.scroll_to(Id::of("objects"), self.list_area, y, y + t::ROW);
        }
    }

    pub fn sidebar(&mut self, ui: &mut Ui, mut side: Rect) {
        let mut list = side.top((side.h * self.list).clamp(100.0, (side.h - 120.0).max(100.0)));
        let gap = side.top(5.0);
        self.list += ui.split(Id::of("list"), gap, false) / (list.h + side.h).max(1.0);
        ui.fill(list, t::PANEL, t::PANEL_RADIUS);
        let mut top = list.top(40.0).shrink(6.0, 6.0);
        top.left(2.0);
        let how = TextField {
            label: "Search Objects",
            face: Face::Plain,
            lines: false,
            framed: true,
        };
        match ui.text_field(Id::of("filter"), top, &self.filter, how) {
            Some(Typed::Now(text)) => {
                self.desk.filter(&text);
                self.filter = text;
            }
            Some(Typed::Back(_)) => {
                self.filter.clear();
                self.desk.filter("");
            }
            _ => {}
        }
        list.cut_bottom(4.0);
        self.list_area = list;
        let label = format!("Objects, {}", self.reading.objects);
        ui.group(Id::of("list group"), Role::ListBox, &label, list, |ui| {
            self.objects(ui, list)
        });
        self.settings(ui, side);
    }

    fn objects(&mut self, ui: &mut Ui, area: Rect) {
        let rows = self.reading.rows.clone();
        if rows.is_empty() {
            let text = if self.reading.objects == 0 {
                "Nothing here yet. Add makes something"
            } else {
                "Nothing has this in its name"
            };
            ui.centered(area, text, Face::Plain, t::BODY, t::TEXT_OFF);
            return;
        }
        ui.scroll(Id::of("objects"), area, rows.len() as f32 * t::ROW, |ui, top| {
            let seen = ui.clipped();
            let first = ((seen.y - top) / t::ROW).max(0.0) as usize;
            let last = (((seen.bottom() - top) / t::ROW).ceil() as usize).min(rows.len());
            for (i, row) in rows.iter().enumerate().take(last).skip(first) {
                let r = rect(area.x + 4.0, top + i as f32 * t::ROW, area.w - 14.0, t::ROW);
                let id = Id::of(("row", &*row.name, row.kind == RowKind::Light));
                let on = row.kind == RowKind::Object && self.is_picked.contains(&row.node);
                let mut inner = r;
                let mut eyes = inner.cut_right(60.0);
                let touch = ui.touch(id, inner);
                if on {
                    ui.fill(r, t::ROW_PICKED, t::RADIUS);
                    ui.fill(rect(r.x, r.y, 3.0, r.h), t::AMBER, 1.0);
                } else if touch.hover {
                    ui.fill(inner, t::ROW_HOVER, t::RADIUS);
                }
                if row.kind == RowKind::Object {
                    for (what, on, icons, tip) in [
                        (
                            "toggle_view",
                            row.view,
                            ["hide_off", "hide_on"],
                            "Show in View\nShow or hide in the view",
                        ),
                        (
                            "toggle_render",
                            row.render,
                            ["restrict_render_off", "restrict_render_on"],
                            "Show in Renders\nShow or hide in final renders",
                        ),
                    ] {
                        let at = eyes.left(28.0).center(24.0, 24.0);
                        let me = id.and(what);
                        let touch = ui.touch(me, at);
                        let color = if touch.hover {
                            t::VALUE
                        } else if on {
                            t::TEXT_FAINT
                        } else {
                            t::TEXT_OFF
                        };
                        ui.icon(at, icons[usize::from(!on)], 16.0, color);
                        ui.tip(me, at, touch.hover, tip);
                        if touch.clicked {
                            let names = Value::List(vec![Value::Text(row.name.clone())].into());
                            self.desk.run(what, [("nodes", names)]);
                        }
                    }
                }
                inner.left(8.0);
                let icon = if row.kind == RowKind::Light {
                    "outliner_ob_light"
                } else {
                    "outliner_ob_mesh"
                };
                let color = if row.view { t::TEXT } else { t::TEXT_OFF };
                ui.icon(inner.left(20.0), icon, 16.0, if on { t::AMBER } else { color });
                inner.left(4.0);
                if self.renaming.as_ref() == Some(&row.name) {
                    let how = TextField {
                        label: "Name",
                        face: Face::Plain,
                        lines: false,
                        framed: true,
                    };
                    match ui.text_field(id.and("name"), inner.shrink(0.0, 1.0), &row.label, how) {
                        Some(Typed::Done(text) | Typed::Enter(text)) => {
                            self.renaming = None;
                            if *text != *row.label {
                                let node = Value::Text(row.node.clone());
                                self.desk
                                    .run("rename", [("nodes", node), ("label", text.as_str().into())]);
                            }
                        }
                        Some(Typed::Back(_)) => self.renaming = None,
                        _ => {}
                    }
                    continue;
                }
                ui.label(inner, &row.label, Face::Plain, t::BODY, color);
                ui.say(id, Role::ListBoxOption, &row.label, r, |n| {
                    n.set_selected(on);
                    n.add_action(Action::Click);
                });
                if row.kind == RowKind::Light {
                    continue;
                }
                if touch.double && self.now.picked.len() == 1 && on {
                    self.renaming = Some(row.name.clone());
                    ui.begin_typing(id.and("name"), &row.label, true);
                    ui.again(0.0);
                } else if touch.clicked && self.renaming.is_none() {
                    let anchor = self.anchor.filter(|a| *a < rows.len()).unwrap_or(i);
                    if ui.input.shift {
                        let (a, b) = (anchor.min(i), anchor.max(i));
                        let nodes = rows[a..=b].iter().filter(|r| r.kind == RowKind::Object);
                        let mut nodes: Vec<Name> = nodes.map(|r| r.node.clone()).collect();
                        if i < anchor {
                            nodes.reverse(); // the last is the one whose settings show
                        }
                        self.select(&nodes, "new");
                    } else {
                        self.anchor = Some(i);
                        self.select(
                            std::slice::from_ref(&row.node),
                            if ui.input.ctrl { "toggle" } else { "new" },
                        );
                    }
                }
            }
        });
    }

    /// The node and what it is made from, nearest first.
    fn steps(&self, node: &Name) -> Vec<Name> {
        let mut all = vec![node.clone()];
        let mut at = 0;
        while at < all.len() && all.len() < STEPS {
            let node = all[at].clone();
            for wire in self.now.scene.wires_in(&node) {
                if all.len() < STEPS && !all.contains(&wire.from) {
                    all.push(wire.from.clone());
                }
            }
            at += 1;
        }
        all
    }

    fn settings(&mut self, ui: &mut Ui, mut side: Rect) {
        ui.fill(side, t::PANEL, t::PANEL_RADIUS);
        let Some(last) = self.now.picked.last().cloned() else {
            ui.centered(
                side,
                "Pick something to see its settings",
                Face::Plain,
                t::BODY,
                t::TEXT_OFF,
            );
            return;
        };
        let scene = self.now.scene.clone();
        let mut head = side.top(36.0).shrink(10.0, 0.0);
        let object = scene.object_of(&last);
        let name = object.map_or(last.clone(), |o| self.label_of(o));
        ui.icon(head.left(20.0), "outliner_ob_mesh", 16.0, t::AMBER);
        head.left(4.0);
        if self.now.picked.len() > 1 {
            let more = format!("and {} more", self.now.picked.len() - 1);
            let w = ui.width(&more, Face::Plain, t::SMALL);
            ui.label(head.cut_right(w), &more, Face::Plain, t::SMALL, t::TEXT_FAINT);
        }
        ui.label(head, &name, Face::Strong, t::BODY, t::TEXT);
        let how = TextField {
            label: "Filter settings",
            face: Face::Plain,
            lines: false,
            framed: true,
        };
        let field = side.top(32.0).shrink(8.0, 2.0);
        match ui.text_field(Id::of("filter settings"), field, &self.settings_filter, how) {
            Some(Typed::Now(text)) => self.settings_filter = text,
            Some(Typed::Back(_)) => self.settings_filter.clear(),
            _ => {}
        }
        side.top(4.0);
        side.cut_bottom(4.0);

        let wanted = self.settings_filter.to_lowercase();
        let (steps, told) = (self.steps(&last), self.told.get());
        let mut lines = vec![];
        for (i, name) in steps.iter().enumerate() {
            let Some((name, node)) = scene.nodes().name(name).zip(scene.nodes().get(name)) else {
                continue;
            };
            let known = kind(&node.kind);
            let title = known.map_or(&node.kind, |k| &k.name);
            let fits = |s: &&Setting| {
                wanted.is_empty() || s.name.to_lowercase().contains(&wanted) || title.to_lowercase().contains(&wanted)
            };
            let all: Vec<&Setting> = known.iter().flat_map(|k| &k.settings).filter(fits).collect();
            if !wanted.is_empty() && all.is_empty() {
                continue;
            }
            let open = !wanted.is_empty() || *self.folded.get(&Id::of(("open", &**name))).unwrap_or(&(i < 2));
            lines.push(Line::Head(name, node, open));
            if let Some(wrong) = told.wrong.get(name) {
                let why = fitted(ui, &wrong.to_string(), side.w - 36.0);
                lines.extend(why.into_iter().map(|line| Line::Wrong(line, shade(wrong))));
            } else if let Some((_, facts)) = told.facts.as_ref().filter(|(of, _)| of == name) {
                lines.push(Line::Note(size(facts)));
            }
            if open {
                for s in &all {
                    match &s.kind {
                        Kind::Numbers(_) => {
                            let many = s.default.list().map_or(3, <[_]>::len);
                            lines.extend((0..many).map(|n| Line::Set(name, node, s, Some(n))));
                        }
                        _ => lines.push(Line::Set(name, node, s, None)),
                    }
                }
                if known.is_none() {
                    lines.push(Line::Note(
                        "Orrastra doesn't have this type yet. It is kept as it is".into(),
                    ));
                } else if all.is_empty() {
                    lines.push(Line::Note("It has no settings".into()));
                }
            }
            lines.push(Line::Gap);
        }
        if steps.len() == STEPS {
            lines.push(Line::Note("The steps before these are in the Node Editor".into()));
        }
        if lines.is_empty() {
            lines.push(Line::Note("No setting has this in its name".into()));
        }
        let height = lines.iter().map(Line::height).sum();
        ui.scroll(Id::of(("settings", &*last)), side, height, |ui, mut y| {
            let seen = ui.clipped();
            for line in &lines {
                let r = rect(side.x + 8.0, y, side.w - 20.0, line.height());
                y += line.height();
                // Tab has to reach the next one out of sight
                if r.bottom() < seen.y - 60.0 || r.y > seen.bottom() + 60.0 {
                    continue;
                }
                match line {
                    Line::Head(name, node, open) => {
                        let id = Id::of(("open", &***name));
                        let touch = ui.press(id, r);
                        ui.fill(
                            r.shrink(0.0, 2.0),
                            if touch.hover { t::ROW_PICKED } else { t::CARD },
                            t::RADIUS,
                        );
                        let mut inner = r.shrink(8.0, 0.0);
                        ui.icon(
                            inner.left(14.0),
                            if *open { "tria_down" } else { "tria_right" },
                            14.0,
                            t::TEXT,
                        );
                        inner.left(5.0);
                        let title = kind(&node.kind).map_or(&node.kind, |k| &k.name);
                        let w = ui.label(inner, title, Face::Strong, t::BODY, t::TEXT);
                        inner.left(w + 8.0);
                        ui.label(inner, name, Face::Plain, t::SMALL, t::TEXT_OFF);
                        ui.say(id, Role::Button, title, r, |n| {
                            n.set_expanded(*open);
                            n.add_action(Action::Click);
                        });
                        if touch.clicked {
                            self.folded.insert(id, !open);
                            ui.again(0.0);
                        }
                    }
                    Line::Set(name, node, s, n) => self.setting(ui, r, name, node, s, *n),
                    Line::Note(text) => {
                        ui.label(r.shrink(8.0, 0.0), text, Face::Plain, t::SMALL, t::TEXT_FAINT);
                    }
                    Line::Wrong(text, color) => {
                        ui.label(r.shrink(8.0, 0.0), text, Face::Plain, t::SMALL, *color);
                    }
                    Line::Gap => {}
                }
            }
        });
    }

    fn setting(&mut self, ui: &mut Ui, r: Rect, name: &Name, node: &Node, s: &Setting, n: Option<usize>) {
        let id = Id::of(("set", &**name, &*s.id, n));
        let now = node.setting(&s.id).unwrap_or(&s.default);
        let mut row = r.shrink(6.0, 1.0);
        let title = row.left(row.w * 0.42);
        row.left(6.0);
        let axis = |i: usize| ["X", "Y", "Z", "W"].get(i).map_or(i.to_string(), |a| (*a).to_owned());
        let text = match n {
            None => s.name.to_string(),
            Some(0) => format!("{} X", s.name),
            Some(i) => axis(i),
        };
        if *now != s.default {
            ui.fill(rect(r.x, r.y + 5.0, 2.0, r.h - 10.0), t::TEXT, 1.0);
        }
        ui.label(title, &text, Face::Plain, t::BODY, t::TEXT_SOFT);
        let over = ui.over(title);
        ui.tip(id.and("tip"), title, over, &format!("{}\n{}", s.name, s.help));
        let label = match n {
            Some(i) => format!("{} {}", s.name, axis(i)),
            None => s.name.to_string(),
        };
        match (&s.kind, n) {
            (Kind::Number(range), _) => {
                self.number_area = row;
                let x = now.number().unwrap_or_default();
                if let Some((x, drag)) = ui.number(id, row, &label, x, &numeric(range, &s.unit)) {
                    let x = if range.whole { Value::Int(x as i64) } else { x.into() };
                    self.set(name, &s.id, x, drag);
                }
            }
            (Kind::Numbers(range), Some(n)) => {
                self.number_area = row;
                let mut all: Vec<Value> = now.list().or(s.default.list()).unwrap_or_default().to_vec();
                let x = all.get(n).and_then(Value::number).unwrap_or_default();
                if let Some((x, drag)) = ui.number(id, row, &label, x, &numeric(range, &s.unit))
                    && n < all.len()
                {
                    all[n] = if range.whole { Value::Int(x as i64) } else { x.into() };
                    self.set(name, &s.id, Value::List(all.into()), drag);
                }
            }
            (Kind::Switch, _) => {
                let on = *now == Value::Bool(true);
                if ui.check(id, row, &label, on) {
                    self.set(name, &s.id, (!on).into(), None);
                }
            }
            (Kind::Choice(all), _) => {
                let items: Vec<Item> = all
                    .iter()
                    .map(|c| Item {
                        text: c,
                        ..Item::default()
                    })
                    .collect();
                let at = all.iter().position(|c| Some(&**c) == now.text()).unwrap_or(all.len());
                if let Some(i) = ui.choice(id, row, &label, &items, at) {
                    self.set(name, &s.id, Value::Text(all[i].clone()), None);
                }
            }
            _ => {
                // Text, and what has no field of its own yet: as it is written in the file.
                let written = match now {
                    Value::Text(text) => text.to_string(),
                    Value::Null => String::new(),
                    v => v.write_short(),
                };
                let how = TextField {
                    label: &label,
                    face: Face::Plain,
                    lines: false,
                    framed: true,
                };
                if let Some(Typed::Done(text) | Typed::Enter(text)) = ui.text_field(id, row, &written, how)
                    && text != written
                {
                    let plain = matches!(now, Value::Text(_));
                    let value = Value::read(&text).ok().filter(|_| !plain);
                    self.set(name, &s.id, value.unwrap_or_else(|| text.as_str().into()), None);
                }
            }
        }
    }
}
