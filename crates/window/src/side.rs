// SPDX-License-Identifier: GPL-3.0-or-later
//! The right side: every object, and every setting of what is picked.

use std::sync::Arc;

use orrastra_core::RowKind;
use orrastra_nodes::{Facts, Time, places};
use orrastra_scene::{
    Constraint, Kind, Name, Node, Object, STILL, Scene, Setting, Value, kind, lengths, object_settings,
};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Color, Face, Id, Item, Rect, TextField, Typed, Ui, rect, theme as t};

use crate::form::numeric;
use crate::nodes::shade;
use crate::rules::rule_id;
use crate::{Inside, names};

/// Steps of an object shown under each other.
const STEPS: usize = 24;

/// Whose setting it is.
#[derive(Clone, Copy)]
pub enum Of<'a> {
    Node(&'a Name, &'a Arc<Node>),
    Object(&'a Name, &'a Arc<Object>),
    /// A constraint of this object.
    Rule(&'a Name, &'a Arc<Object>, &'a Constraint),
}

/// One line of the settings.
enum Line<'a> {
    /// What folds it, its title, what is written smaller beside it, and whether it is open.
    Head(Id, &'a str, &'a str, bool),
    /// A setting, or one number of one that has more than three.
    Set(Of<'a>, &'a Setting, Option<usize>),
    /// The head of a constraint, and whether it is open.
    Rule(&'a Name, &'a Constraint, bool),
    /// Buttons under a Child Of, or the one for another constraint.
    More(&'a Name, Option<&'a Constraint>),
    Note(String),
    /// One line of why a node has no result.
    Wrong(String, Color),
    Gap,
}

impl Line<'_> {
    fn height(&self) -> f32 {
        match self {
            Line::Head(..) => 34.0,
            Line::Rule(..) => 34.0,
            Line::Set(..) | Line::More(..) => 28.0,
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
        self.show_active(ui);
    }

    /// Scrolls to the active object in the list. False when it is not in it.
    fn show_active(&mut self, ui: &mut Ui) -> bool {
        let Some(active) = &self.now.active else { return false };
        let mut rows = self.reading.rows.iter();
        let Some(i) = rows.position(|r| r.name == *active && r.kind != RowKind::Light) else {
            return false;
        };
        let y = i as f32 * t::ROW;
        ui.scroll_to(Id::of("objects"), self.list_area, y, y + t::ROW);
        true
    }

    /// Has the active object's name typed where it stands in the list. False when the list doesn't show it.
    pub fn rename_in_list(&mut self, ui: &mut Ui) -> bool {
        let Some(active) = self.now.active.clone().filter(|_| self.look.sidebar) else {
            return false;
        };
        if !self.show_active(ui) {
            return false;
        }
        self.begin_renaming(ui, &active);
        true
    }

    fn begin_renaming(&mut self, ui: &mut Ui, object: &Name) {
        self.renaming = Some(object.clone());
        let label = self.now.scene.label(object).clone();
        ui.begin_typing(row_id(object, false).and("name"), &label, true);
        ui.again(0.0);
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
                let light = row.kind == RowKind::Light;
                let id = row_id(&row.name, light);
                let on = !light && self.is_picked.contains(&row.name);
                let active = !light && self.now.active.as_ref() == Some(&row.name);
                let mut inner = r;
                let mut eyes = inner.cut_right(60.0);
                let touch = ui.touch(id, inner);
                if on {
                    ui.fill(r, t::ROW_PICKED, t::RADIUS);
                    let color = if active { t::VALUE } else { t::AMBER };
                    ui.fill(rect(r.x, r.y, 3.0, r.h), color, 1.0);
                } else if touch.hover {
                    ui.fill(inner, t::ROW_HOVER, t::RADIUS);
                }
                if !light {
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
                            self.desk
                                .run(what, [("objects", names(std::slice::from_ref(&row.name)))]);
                        }
                    }
                }
                inner.left(8.0);
                let icon = match row.kind {
                    RowKind::Light => "outliner_ob_light",
                    RowKind::Empty => "outliner_ob_empty",
                    RowKind::Object => "outliner_ob_mesh",
                };
                let color = match () {
                    () if !row.view => t::TEXT_OFF,
                    () if active => t::VALUE,
                    () => t::TEXT,
                };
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
                                let object = names(std::slice::from_ref(&row.name));
                                self.desk
                                    .run("rename", [("objects", object), ("label", text.as_str().into())]);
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
                if light {
                    continue;
                }
                if touch.double && self.now.picked.len() == 1 && on {
                    self.begin_renaming(ui, &row.name);
                } else if touch.clicked && self.renaming.is_none() {
                    let anchor = self.anchor.filter(|a| *a < rows.len()).unwrap_or(i);
                    if ui.input.shift {
                        let (a, b) = (anchor.min(i), anchor.max(i));
                        let objects = rows[a..=b].iter().filter(|r| r.kind != RowKind::Light);
                        let mut objects: Vec<Name> = objects.map(|r| r.name.clone()).collect();
                        if i < anchor {
                            objects.reverse(); // the last is the active one
                        }
                        self.select(&objects, "new");
                    } else {
                        self.anchor = Some(i);
                        self.select(
                            std::slice::from_ref(&row.name),
                            if ui.input.ctrl { "toggle" } else { "new" },
                        );
                    }
                }
            }
        });
    }

    /// The node and what it is made from, nearest first.
    pub(crate) fn steps(&self, node: &Name) -> Vec<Name> {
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
        let scene = self.now.scene.clone();
        let object = self.now.active.as_ref();
        let object = object.and_then(|a| scene.objects().name(a).zip(scene.objects().get(a)));
        let node = self.now.nodes.last().cloned();
        // A node that was picked by itself shows alone.
        let object = object.filter(|(_, o)| node.is_none() || o.node() == node.as_ref());
        let (whose, name, icon) = match (object, &node) {
            (Some((id, o)), _) if o.node().is_none() => (id.clone(), scene.label(id).clone(), "outliner_ob_empty"),
            (Some((id, _)), _) => (id.clone(), scene.label(id).clone(), "outliner_ob_mesh"),
            (None, Some(node)) => {
                let title = scene.nodes().get(node).map(|n| title(n));
                (node.clone(), title.unwrap_or_default().into(), "nodetree")
            }
            (None, None) => {
                let text = "Pick something to see its settings";
                ui.centered(side, text, Face::Plain, t::BODY, t::TEXT_OFF);
                return;
            }
        };
        let mut head = side.top(36.0).shrink(10.0, 0.0);
        ui.icon(head.left(20.0), icon, 16.0, t::AMBER);
        head.left(4.0);
        let more = match object {
            Some((id, _)) => self.now.picked.len() - usize::from(self.is_picked.contains(id)),
            None => self.now.nodes.len() - 1,
        };
        if more > 0 {
            let more = format!("and {more} more");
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
        let told = self.told.get();
        // all of it as it is at this frame
        let whole = object.map(|(id, o)| (id, self.object_now(id, o)));
        let object = whole.as_ref().map(|(id, o)| (*id, o));
        let rules: Vec<Constraint> = object.map_or(vec![], |(_, o)| o.constraints().collect());
        let mut lines = vec![];
        // Where it is comes first, then its shape, then what is changed less often.
        let (first, rest): (Vec<_>, Vec<_>) = object_settings()
            .filter(|_| object.is_some())
            .partition(|(part, _)| matches!(*part, "Transform" | "Origin" | "Empty"));
        for (part, all) in first {
            self.part(&mut lines, object, part, all, &wanted);
        }
        let steps = node.map_or(vec![], |n| self.steps(&n));
        let whole = steps
            .iter()
            .filter_map(|n| scene.nodes().name(n).zip(scene.nodes().get(n)));
        let steps: Vec<(&Name, Arc<Node>)> = whole.map(|(name, node)| (name, self.node_now(name, node))).collect();
        for (i, (name, node)) in steps.iter().enumerate() {
            let (known, title) = (kind(&node.kind), title(node));
            let all: Vec<&Setting> = known
                .iter()
                .flat_map(|k| &k.settings)
                .filter(|s| fits(&wanted, &s.name, title))
                .collect();
            if !wanted.is_empty() && all.is_empty() {
                continue;
            }
            let head = Id::of(("open", &**name));
            let open = self.is_open(head, i < 2, &wanted);
            lines.push(Line::Head(head, title, if is_id(name) { "" } else { name }, open));
            if let Some((wrong, why)) = told.wrong.get(*name) {
                let why = fitted(ui, why, side.w - 36.0);
                lines.extend(why.into_iter().map(|line| Line::Wrong(line, shade(wrong))));
            } else if let Some((_, facts)) = told.facts.as_ref().filter(|(of, _)| of == *name) {
                lines.push(Line::Note(size(facts)));
            }
            if open {
                all.iter().for_each(|s| fields(&mut lines, Of::Node(name, node), s));
                if known.is_none() {
                    lines.push(Line::Note(
                        "Orrastra doesn't have this type yet. It is kept as it is".into(),
                    ));
                } else if all.is_empty() {
                    lines.push(Line::Note("It has no settings".into()));
                }
            }
            if i == 0 && wanted.is_empty() {
                let shapes = object.map(|(id, _)| shared(&scene, self.time(), id, name));
                lines.extend(shapes.into_iter().flatten().map(Line::Note));
            }
            lines.push(Line::Gap);
        }
        if steps.len() == STEPS {
            lines.push(Line::Note("The steps before these are in the Node Editor".into()));
        }
        if let Some((id, record)) = object {
            self.rules(&mut lines, id, record, &rules, &wanted);
        }
        for (part, all) in rest {
            self.part(&mut lines, object, part, all, &wanted);
        }
        if lines.is_empty() {
            lines.push(Line::Note("No setting has this in its name".into()));
        }
        let height = lines.iter().map(Line::height).sum();
        let me = Id::of(("settings", &*whose));
        if self.adding.as_ref().is_some_and(|(_, had)| rules.len() > *had) {
            self.adding = None;
            let last = lines.iter().rposition(|l| matches!(l, Line::Rule(..))).unwrap_or(0);
            let from = lines[..last].iter().map(Line::height).sum::<f32>();
            ui.scroll_to(me, side, from, from + side.h);
            ui.again(0.0);
        } else if self
            .adding
            .as_ref()
            .is_some_and(|(id, _)| object.is_none_or(|o| o.0 != id))
        {
            self.adding = None;
        }
        ui.scroll(me, side, height, |ui, mut y| {
            let seen = ui.clipped();
            for line in &lines {
                let r = rect(side.x + 8.0, y, side.w - 20.0, line.height());
                y += line.height();
                // Tab has to reach the next one out of sight
                if r.bottom() < seen.y - 60.0 || r.y > seen.bottom() + 60.0 {
                    continue;
                }
                match line {
                    Line::Head(id, title, name, open) => {
                        let id = *id;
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
                    Line::Rule(object, c, open) => {
                        if self.rule_head(ui, r, object, c, *open) {
                            self.folded.insert(rule_id(object, c), !open);
                            ui.again(0.0);
                        }
                    }
                    Line::More(object, c) => self.rule_add(ui, r, *c, object),
                    Line::Set(of, s, n) => self.setting(ui, r, *of, s, *n),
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

    fn is_open(&self, head: Id, usual: bool, wanted: &str) -> bool {
        !wanted.is_empty() || *self.folded.get(&head).unwrap_or(&usual)
    }

    /// The lines of an object's constraints.
    fn rules<'a>(
        &self,
        lines: &mut Vec<Line<'a>>,
        id: &'a Name,
        object: &'a Arc<Object>,
        all: &'a [Constraint],
        wanted: &str,
    ) {
        for c in all {
            let title = c.kind().map_or("", |k| k.name);
            let settings = c
                .kind()
                .into_iter()
                .flat_map(|k| k.settings.iter().filter(|s| k.reads(&s.id, c)));
            let shown: Vec<&Setting> = settings.filter(|s| fits(wanted, &s.name, title)).collect();
            if !wanted.is_empty() && shown.is_empty() {
                continue;
            }
            let open = self.is_open(rule_id(id, c), true, wanted);
            lines.push(Line::Rule(id, c, open));
            if open {
                shown
                    .into_iter()
                    .for_each(|s| fields(lines, Of::Rule(id, object, c), s));
                if c.kind().is_some_and(|k| k.id == "child_of") && wanted.is_empty() {
                    lines.push(Line::More(id, Some(c)));
                }
            }
            lines.push(Line::Gap);
        }
        if fits(wanted, "Add Constraint", "Constraints") {
            lines.push(Line::More(id, None));
            lines.push(Line::Gap);
        }
    }

    /// The lines of one part of an object's settings.
    fn part<'a>(
        &self,
        lines: &mut Vec<Line<'a>>,
        object: Option<(&'a Name, &'a Arc<Object>)>,
        part: &'static str,
        all: &'static [Setting],
        wanted: &str,
    ) {
        let Some((id, record)) = object else { return };
        // an empty has no shape its origin could be a point of
        let empty = record.node().is_none();
        if part == "Empty" && !empty || part == "Origin" && empty {
            return;
        }
        let shown = all.iter().filter(|s| of_use(record, s) && fits(wanted, &s.name, part));
        let all: Vec<&Setting> = shown.collect();
        if all.is_empty() {
            return;
        }
        let head = Id::of(("part", part));
        let open = self.is_open(head, matches!(part, "Transform" | "Origin" | "Empty"), wanted);
        lines.push(Line::Head(head, part, "", open));
        if open {
            all.into_iter().for_each(|s| fields(lines, Of::Object(id, record), s));
            if wanted.is_empty() {
                let notes = about(&self.now.scene, id, record, part);
                lines.extend(notes.into_iter().map(Line::Note));
            }
        }
        lines.push(Line::Gap);
    }

    fn setting(&mut self, ui: &mut Ui, r: Rect, of: Of, s: &Setting, n: Option<usize>) {
        let (name, now) = match of {
            Of::Node(name, node) => (name, node.setting(&s.id)),
            Of::Object(name, object) => (name, object.setting(&s.id)),
            Of::Rule(name, _, c) => (name, c.setting(&s.id)),
        };
        let rule = if let Of::Rule(.., c) = of { c.id() } else { "" };
        let id = Id::of(("set", matches!(of, Of::Node(..)), &**name, rule, &*s.id, n));
        let now = now.unwrap_or(&s.default);
        let mut row = r.shrink(6.0, 1.0);
        let mark = row.cut_right(16.0).center(14.0, 14.0);
        self.key_mark(ui, r, mark, of, s, n);
        let three = matches!(s.kind, Kind::Numbers(_)) && n.is_none();
        let title = row.left(if three { row.w * 0.3 } else { row.w * 0.42 });
        row.left(6.0);
        let turn = matches!(&*s.id, "rotation_quaternion" | "rotation_axis_angle");
        let axes = if turn {
            ["W", "X", "Y", "Z"]
        } else {
            ["X", "Y", "Z", "W"]
        };
        let axis = |i: usize| axes.get(i).map_or(i.to_string(), |a| (*a).to_owned());
        let text = match n {
            None => s.name.to_string(),
            Some(0) => format!("{} {}", s.name, axis(0)),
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
                self.number_area = row.both(&ui.clipped());
                let x = now.number().unwrap_or_default();
                if let Some((x, drag)) = ui.number(id, row, &label, x, &numeric(range, &s.unit)) {
                    let x = if range.whole { Value::Int(x as i64) } else { x.into() };
                    self.set(of, &s.id, x, drag);
                }
            }
            (Kind::Numbers(range), None) => {
                self.number_area = row.both(&ui.clipped());
                let all: Vec<Value> = now.list().or(s.default.list()).unwrap_or_default().to_vec();
                let w = (row.w - 8.0) / 3.0;
                for (i, value) in all.iter().enumerate().take(3) {
                    let (field, x) = (row.left(w), value.number().unwrap_or_default());
                    let label = format!("{label} {}", axis(i));
                    let new = ui.number(id.and(i), field, &label, x, &numeric(range, &s.unit));
                    if let Some((x, drag)) = new {
                        let mut all = all.clone();
                        all[i] = if range.whole { Value::Int(x as i64) } else { x.into() };
                        self.set(of, &s.id, Value::List(all.into()), drag);
                    }
                    row.left(4.0);
                }
            }
            (Kind::Numbers(range), Some(n)) => {
                self.number_area = row.both(&ui.clipped());
                let mut all: Vec<Value> = now.list().or(s.default.list()).unwrap_or_default().to_vec();
                let x = all.get(n).and_then(Value::number).unwrap_or_default();
                if let Some((x, drag)) = ui.number(id, row, &label, x, &numeric(range, &s.unit))
                    && n < all.len()
                {
                    all[n] = if range.whole { Value::Int(x as i64) } else { x.into() };
                    self.set(of, &s.id, Value::List(all.into()), drag);
                }
            }
            (Kind::Switch, _) => {
                let on = *now == Value::Bool(true);
                if ui.check(id, row, &label, on) {
                    self.set(of, &s.id, (!on).into(), None);
                }
            }
            (Kind::Switches, _) => {
                let mut all: Vec<Value> = now.list().or(s.default.list()).unwrap_or_default().to_vec();
                let short = if *s.id == *"parent_takes" {
                    ["Loc", "Rot", "Scale"]
                } else {
                    ["X", "Y", "Z"]
                };
                let w = (row.w - 8.0) / 3.0;
                for (i, short) in short.into_iter().enumerate().take(all.len()) {
                    let on = all[i] == Value::Bool(true);
                    if ui.toggle(id.and(i), row.left(w), short, &format!("{label} {short}"), on) {
                        all[i] = (!on).into();
                        self.set(of, &s.id, Value::List(all.clone().into()), None);
                    }
                    row.left(4.0);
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
                    self.set(of, &s.id, Value::Text(all[i].clone()), None);
                }
            }
            _ => {
                // Text, and what has no field of its own yet: as it is written in the file.
                let written = match now {
                    Value::Text(parent) if matches!(&*s.id, "parent" | "target") => {
                        self.now.scene.label(parent).to_string()
                    }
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
                    let plain = matches!(s.kind, Kind::Text) || matches!(now, Value::Text(_));
                    let value = Value::read(&text).ok().filter(|_| !plain);
                    self.set(of, &s.id, value.unwrap_or_else(|| text.as_str().into()), None);
                }
            }
        }
    }
}

fn row_id(name: &str, light: bool) -> Id {
    Id::of(("row", name, light))
}

/// Whether it was drawn by chance, and so says nothing to a person.
pub fn is_id(name: &str) -> bool {
    name.starts_with('~')
}

/// What people call a type of node.
pub fn title(node: &Node) -> &str {
    kind(&node.kind).map_or(&node.kind, |k| &k.name)
}

fn fields<'a>(lines: &mut Vec<Line<'a>>, of: Of<'a>, s: &'a Setting) {
    match &s.kind {
        // three stand beside each other
        Kind::Numbers(_) if s.default.list().is_none_or(|l| l.len() != 3) => {
            let many = s.default.list().map_or(0, <[_]>::len);
            lines.extend((0..many).map(|n| Line::Set(of, s, Some(n))));
        }
        _ => lines.push(Line::Set(of, s, None)),
    }
}

fn fits(wanted: &str, name: &str, title: &str) -> bool {
    wanted.is_empty() || name.to_lowercase().contains(wanted) || title.to_lowercase().contains(wanted)
}

/// Whether a setting says something about this object: of the three ways to write a rotation only one is in use.
fn of_use(object: &Object, s: &Setting) -> bool {
    let mode = object
        .setting("rotation_mode")
        .and_then(Value::text)
        .unwrap_or_default();
    match &*s.id {
        "rotation_quaternion" => mode == "QUATERNION",
        "rotation_axis_angle" => mode == "AXIS_ANGLE",
        "rotation" => !matches!(mode, "QUATERNION" | "AXIS_ANGLE"),
        "parent_takes" => object.parent().is_some(),
        _ => true,
    }
}

/// What the numbers of a part don't say.
fn about(scene: &Scene, id: &Name, object: &Object, part: &str) -> Vec<String> {
    let mut all = vec![];
    if part == "Transform" {
        if let Some(parent) = object.parent().filter(|p| scene.objects().get(p).is_some()) {
            all.push(format!("As seen from its parent, {}", scene.label(parent)));
        }
        if object.transform().slant != STILL {
            all.push("Slanted too, by a parent it had. Clear Scale takes that away".into());
        }
    }
    if part == "Transform" && object.constraints().any(|c| !c.muted()) {
        all.push("Its constraints move it on from here".into());
    }
    if part == "Relations" && object.parent().is_none() {
        all.push(format!("Type a name to have {} go along with it", scene.label(id)));
    }
    all
}

/// What someone who changes the shape of an object has to know.
fn shared(scene: &Scene, time: Time, id: &Name, node: &Name) -> Vec<String> {
    let mut all = vec![];
    let many = scene.objects_of(node).count();
    if many > 1 {
        all.push(format!("{many} objects share this shape and change together"));
    }
    if let Some(place) = places(scene, time).world(id) {
        let size = lengths(&place.turn).map(|x| (x * 1e4).round() / 1e4);
        if size != [1.0; 3] {
            let [x, y, z] = size;
            all.push(if x == y && y == z {
                format!("Scaled: 1 m here is {x} m in the scene")
            } else {
                format!("Scaled: 1 m here is {x}, {y}, {z} m along X, Y, Z")
            });
        }
    }
    all
}
