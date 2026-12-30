// SPDX-License-Identifier: GPL-3.0-or-later
//! The right side: every object, and every setting of what is picked.

use std::sync::Arc;

use orrastra_core::{Ask, RowKind, STEPS};
use orrastra_nodes::Facts;
use orrastra_scene::{
    DIMENSIONS, Kind, Map, Name, Node, Object, Range, STILL, Scene, Setting, Units, Value, kind, lengths,
    object_settings, unit_settings,
};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{
    Button, Change, Color, Face, Id, Item, Numeric, Rect, TextField, Typed, Ui, Unit, What, half_width, rect,
    theme as t,
};

use crate::form::numeric;
use crate::nodes::shade;
use crate::same::{Named, Same};
use crate::{Inside, names};

/// Whose setting it is.
#[derive(Clone, Copy)]
enum Of<'a> {
    /// A step, and the object whose shape it is shown for.
    Node(&'a Name, &'a Arc<Node>, Option<&'a Name>),
    Object(&'a Name, &'a Arc<Object>),
    Scene(&'a Scene),
}

impl<'a> Of<'a> {
    fn id(self) -> &'a Name {
        static NONE: std::sync::LazyLock<Name> = std::sync::LazyLock::new(|| "".into());
        match self {
            Of::Node(id, ..) | Of::Object(id, _) => id,
            Of::Scene(_) => &NONE,
        }
    }

    /// The scale stands for the dimensions too.
    fn locked(self, setting: &str) -> bool {
        match self {
            Of::Node(_, node, _) => node.locked(setting),
            Of::Object(_, o) => o.locked(if *setting == *DIMENSIONS.id { "scale" } else { setting }),
            Of::Scene(_) => false,
        }
    }

    fn driven(self, setting: &str) -> bool {
        match self {
            Of::Node(_, node, _) => node.is_driven(setting),
            Of::Object(_, o) => o.is_driven(if *setting == *DIMENSIONS.id { "scale" } else { setting }),
            Of::Scene(_) => false,
        }
    }
}

/// One line of the settings.
enum Line<'a> {
    /// What folds a part of them.
    Head {
        id: Id,
        of: Of<'a>,
        title: &'a str,
        all: Vec<&'a Setting>,
        open: bool,
    },
    /// A setting, or one number of one that has more than three.
    Set(Of<'a>, &'a Setting, Option<usize>),
    Note(String),
    /// One line of why a node has no result.
    Wrong(String, Color),
    Gap,
}

impl Line<'_> {
    fn height(&self) -> f32 {
        match self {
            Line::Head { .. } => 34.0,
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

fn size(facts: &Facts, unit: &Unit) -> String {
    let many = |x: u64, one, more| match x {
        1 => format!("1 {one}"),
        _ => format!("{} {more}", grouped(x)),
    };
    let mut text = many(facts.points, "point", "points");
    if facts.faces > 0 {
        text += &format!(", {}", many(facts.faces, "face", "faces"));
    }
    if let Some([low, high]) = facts.bounds {
        // six digits: the corners of shapes know no more
        let one = |i: usize| format!("{:.5e}", high[i] - low[i]).parse().unwrap_or_default();
        let [x, y, z] = std::array::from_fn(|i| exact(&Value::Real(one(i)), *unit));
        text += &format!(", {x} × {y} × {z}");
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

    /// Whose settings show: of the active object with the steps of its shape, or of a node that was picked by itself.
    fn shown(&self) -> Option<(Option<Name>, Option<Name>)> {
        let node = self.now.nodes.last().cloned();
        let scene = &self.now.scene;
        let object = self.now.active.as_ref().and_then(|a| scene.objects().full(a));
        let object = object.filter(|(_, o)| node.is_none() || o.node() == node.as_ref());
        let object = object.map(|(id, _)| id.clone());
        (object.is_some() || node.is_some()).then_some((object, node))
    }

    /// Whether the settings show for all that is picked, and change for all of it. With Alt only the active one does.
    fn many(&self) -> bool {
        self.now.picked.len() > 1 && self.now.active.as_ref().is_some_and(|a| self.is_picked.contains(a))
    }

    fn settings(&mut self, ui: &mut Ui, mut side: Rect) {
        ui.fill(side, t::PANEL, t::PANEL_RADIUS);
        let scene = self.now.scene.clone();
        self.keep_same();
        let (object, node) = self.shown().unwrap_or_default();
        self.gone(&scene);
        let object = object.as_ref();
        let object = object.and_then(|o| scene.objects().name(o).zip(scene.objects().get(o)));
        let (whose, name, icon) = match (object, &node) {
            (Some((id, o)), _) if o.node().is_none() => (id.clone(), scene.label(id).clone(), "outliner_ob_empty"),
            (Some((id, _)), _) => (id.clone(), scene.label(id).clone(), "outliner_ob_mesh"),
            (None, Some(node)) => {
                let title = scene.nodes().get(node).map(|n| title(n));
                (node.clone(), title.unwrap_or_default().into(), "nodetree")
            }
            (None, None) => (Name::from(""), Name::from("Scene"), "grid"),
        };
        if self.fields_of != whose {
            self.fields.clear();
            self.fields_of = whose.clone();
        }
        let mut head = side.top(36.0).shrink(10.0, 0.0);
        ui.icon(head.left(20.0), icon, 16.0, t::AMBER);
        head.left(4.0);
        let many = object.is_some() && self.many();
        let more = match object {
            Some(_) if many => format!("{} objects change together", self.now.picked.len()),
            None if self.now.nodes.len() > 1 => format!("and {} more", self.now.nodes.len() - 1),
            _ => String::new(),
        };
        let area = head;
        let w = ui.width(&more, Face::Plain, t::SMALL);
        ui.label(head.cut_right(w), &more, Face::Plain, t::SMALL, t::AMBER);
        ui.label(head, &name, Face::Strong, t::BODY, t::TEXT);
        if many {
            let about = "The settings are those of the active object\nHold Alt to change only that one";
            ui.tip(Id::of("many"), area, ui.over(area), about);
        }
        let mut field = side.top(32.0).shrink(8.0, 2.0);
        let changed = field.cut_right(74.0);
        field.cut_right(4.0);
        if ui.toggle(
            Id::of("changed only"),
            changed,
            "Changed",
            "Only what is not as usual",
            self.changed_only,
        ) {
            self.changed_only = !self.changed_only;
        }
        let how = TextField {
            label: "Filter settings",
            face: Face::Plain,
            lines: false,
            framed: true,
        };
        match ui.text_field(Id::of("filter settings"), field, &self.settings_filter, how) {
            Some(Typed::Now(text)) => self.settings_filter = text,
            Some(Typed::Back(_)) => self.settings_filter.clear(),
            _ => {}
        }
        side.top(4.0);
        side.cut_bottom(4.0);

        let told = self.told.get();
        let mut lines = Lines {
            wanted: half_width(&self.settings_filter).to_lowercase(),
            changed: self.changed_only,
            hidden: 0,
            all: vec![],
        };
        if object.is_none() && node.is_none() {
            lines.all.push(Line::Note("Pick something to see its settings".into()));
            self.part(
                &mut lines,
                Of::Scene(&scene),
                "Units",
                unit_settings().iter().collect(),
                true,
            );
        }
        // Where it is comes first, then its shape, then what is changed less often.
        let parts = |first: bool| {
            let first_ones = ["Transform", "Origin", "Empty"];
            object_settings().filter(move |(part, _)| first_ones.contains(part) == first)
        };
        if let Some((id, o)) = object {
            for (part, all) in parts(true) {
                self.object_part(&mut lines, id, o, part, all);
            }
        }
        let steps = node.map_or(vec![], |n| scene.steps(&n, STEPS));
        for (i, step) in steps.iter().enumerate() {
            let Some((id, node)) = scene.nodes().name(step).zip(scene.nodes().get(step)) else {
                continue;
            };
            let known = kind(&node.kind);
            let all = known.iter().flat_map(|k| &k.settings).collect();
            let before = lines.all.len();
            let of = Of::Node(id, node, object.map(|o| o.0));
            let open = self.part(&mut lines, of, title(node), all, i < 2);
            if lines.all.len() > before {
                let mut about = vec![];
                if let Some((wrong, why)) = told.wrong.get(id) {
                    let why = fitted(ui, why, side.w - 36.0);
                    about.extend(why.into_iter().map(|line| Line::Wrong(line, shade(wrong))));
                } else if let Some((_, facts)) = told.facts.as_ref().filter(|(of, _)| of == id) {
                    about.push(Line::Note(size(facts, &self.unit("m"))));
                }
                lines.all.splice(before + 1..before + 1, about); // under its head
            }
            if open && lines.all() {
                if known.is_none() {
                    lines.all.push(Line::Note(
                        "Orrastra doesn't have this type yet. It is kept as it is".into(),
                    ));
                } else if known.is_some_and(|k| k.settings.is_empty()) {
                    lines.all.push(Line::Note("It has no settings".into()));
                }
            }
            if i == 0 && lines.all() {
                let shapes = object.map(|(object, _)| shared(&scene, object, id, &self.unit("m")));
                lines.all.extend(shapes.into_iter().flatten().map(Line::Note));
            }
            if lines.all.len() > before {
                lines.all.push(Line::Gap);
            }
        }
        if steps.len() == STEPS {
            lines
                .all
                .push(Line::Note("The steps before these are in the Node Editor".into()));
        }
        if let Some((id, o)) = object {
            for (part, all) in parts(false) {
                self.object_part(&mut lines, id, o, part, all);
            }
        }
        if !lines.all() {
            let mut row = side.top(26.0).shrink(10.0, 2.0);
            let clear = row.cut_right(54.0);
            let text = match lines.hidden {
                0 => "Filtered: nothing is hidden".into(),
                many => format!("Filtered: {many} hidden"),
            };
            ui.label(row, &text, Face::Plain, t::SMALL, t::AMBER);
            if ui.button(Id::of("clear filter"), clear, "Clear", false) {
                self.settings_filter.clear();
                self.changed_only = false;
                ui.focus = None;
                ui.again(0.0);
            }
        }
        let lines = lines.all;
        let height = lines.iter().map(Line::height).sum();
        // Tab has to reach what is out of sight
        let tabs = ui.keys.iter().any(|k| k.key == "Tab");
        ui.scroll(Id::of(("settings", &*whose)), side, height, |ui, mut y| {
            let seen = ui.clipped();
            for line in &lines {
                let r = rect(side.x + 8.0, y, side.w - 20.0, line.height());
                y += line.height();
                if !tabs && (r.bottom() < seen.y - 60.0 || r.y > seen.bottom() + 60.0) {
                    continue;
                }
                match line {
                    Line::Head {
                        id,
                        of,
                        title,
                        all,
                        open,
                    } => {
                        if self.head(ui, r, *id, *of, title, all, *open) {
                            if ui.input.ctrl {
                                // only this one
                                for line in &lines {
                                    if let Line::Head { id, .. } = line {
                                        self.folded.insert(*id, false);
                                    }
                                }
                                self.folded.insert(*id, true);
                            } else {
                                self.folded.insert(*id, !open);
                            }
                            ui.again(0.0);
                        }
                    }
                    Line::Set(of, s, n) => self.setting(ui, r, Id::of("settings"), *of, s, *n),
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
        let typing = ui.is_typing() && ui.focus.is_some_and(|f| self.fields.contains_key(&f));
        self.typed_for = typing.then_some((whose, name));
    }

    /// Has jobs work out what differs among all that is picked.
    fn keep_same(&mut self) {
        if !self.many() {
            return;
        }
        let key = (
            self.now.version,
            self.now.active.clone(),
            Arc::as_ptr(&self.now.picked).cast::<()>() as usize,
        );
        if self.same_for.1.as_ref() != Some(&key) {
            self.same_for = (self.same_for.0 + 1, Some(key));
        }
        let state = self.now.clone();
        self.same
            .keep_up(&self.desk, "Settings", (self.same_for.0, 0), move |_, job| {
                Same::of(&state, job)
            });
    }

    /// Says so when what was being typed has nothing left to go to.
    fn gone(&mut self, scene: &Scene) {
        if let Some((id, name)) = self.typed_for.take()
            && !id.is_empty()
            && scene.objects().get(&id).is_none()
            && scene.nodes().get(&id).is_none()
        {
            let text = format!("{name} is gone, and what you were typing with it");
            self.desk.tell(&text, true);
        }
    }

    /// The line that folds a part. True when it was clicked.
    #[allow(clippy::too_many_arguments)] // it is what the line shows
    fn head(&mut self, ui: &mut Ui, r: Rect, id: Id, of: Of, title: &str, all: &[&Setting], open: bool) -> bool {
        let touch = ui.press(id, r);
        ui.fill(
            r.shrink(0.0, 2.0),
            if touch.hover { t::ROW_PICKED } else { t::CARD },
            t::RADIUS,
        );
        let mut inner = r.shrink(8.0, 0.0);
        let icon = if open { "tria_down" } else { "tria_right" };
        ui.icon(inner.left(14.0), icon, 14.0, t::TEXT);
        inner.left(5.0);
        let w = ui.label(inner, title, Face::Strong, t::BODY, t::TEXT);
        inner.left(w + 8.0);
        if let Some((step, have)) = self.shared_by(of) {
            let all = self.now.picked.len();
            let text = if have < all {
                format!("{have} of {all} have this step")
            } else {
                String::new()
            };
            ui.label(inner, &text, Face::Plain, t::SMALL, t::AMBER);
            ui.tip(id, r, touch.hover, &format!("{title}\n{step}"));
        } else if let Of::Node(name, ..) = of
            && !is_id(name)
        {
            ui.label(inner, name, Face::Plain, t::SMALL, t::TEXT_OFF);
        }
        ui.say(id, Role::Button, title, r, |n| {
            n.set_expanded(open);
            n.add_action(Action::Click);
        });
        self.head_menu(ui, r, id, of, title, all);
        touch.clicked
    }

    /// How many of all that is picked have this step, and what to say about it.
    fn shared_by(&self, of: Of) -> Option<(&'static str, usize)> {
        let Of::Node(step, _, Some(_)) = of else { return None };
        let same = self.same.get();
        (self.many() && same.fits(&self.now)).then(|| {
            let about = "A change goes to the same step of every picked object that has it";
            (about, same.have(step))
        })
    }

    /// What can be done with a whole part of the settings.
    fn head_menu(&mut self, ui: &mut Ui, r: Rect, id: Id, of: Of, title: &str, all: &[&Setting]) {
        let menu = id.and("menu");
        // the dimensions are the scale once more
        let all: Vec<&Setting> = all.iter().copied().filter(|s| s.id != DIMENSIONS.id).collect();
        ui.asks_menu(menu, r);
        if let Some(text) = ui.pasted_text(id) {
            let mirrored = std::mem::take(&mut self.mirrors);
            self.paste_part(of, title, &all, &text, mirrored);
        }
        if !ui.is_open(menu) || all.is_empty() {
            return;
        }
        let one = (!self.many()).then_some("Only one object is picked");
        let place = title == "Transform";
        let line = |text, help, off, line| Item {
            text,
            help,
            off,
            line,
            ..Item::default()
        };
        let mirror = "Of the other side: X, and the rotation with it, the other way round";
        let items = [
            line("Copy All of These", "Every setting of this part, as text", None, false),
            line("Paste", "Those that this part has too", None, false),
            line(
                "Paste Mirrored",
                mirror,
                (!place).then_some("Only a Transform has a side"),
                false,
            ),
            line(
                "Copy to Selected",
                "All of these, to every object that is picked",
                one,
                true,
            ),
            line("Reset All of These", "Back to the defaults", None, true),
        ];
        let written = all.iter().filter_map(|s| Some((s.id.clone(), self.value(of, s)?)));
        match ui.menu(menu, &items) {
            Some(0) => ui.asks.copy = Some(Value::Map(written.collect()).write_short()),
            Some(i @ (1 | 2)) => {
                self.mirrors = i == 2;
                ui.paste_into(id);
            }
            Some(3) => {
                let (ids, values): (Vec<Name>, Vec<Value>) = written.unzip();
                self.set(of, &ids, Value::List(values.into()), "set", None, true);
            }
            Some(4) => {
                let ids: Vec<Name> = all.iter().map(|s| s.id.clone()).collect();
                self.set(of, &ids, Value::Null, "default", None, !ui.input.alt);
            }
            _ => {}
        }
    }

    fn paste_part(&self, of: Of, title: &str, all: &[&Setting], text: &str, mirrored: bool) {
        let Ok(Value::Map(mut new)) = Value::read(text.trim()) else {
            self.desk
                .tell("What was copied is not a part of the settings. Copy one first", true);
            return;
        };
        if mirrored {
            mirror(&mut new);
        }
        // also what doesn't show here now: a rotation comes with the mode it is written in
        let part = object_settings().find(|(part, _)| matches!(of, Of::Object(..)) && *part == title);
        let takes = |id: &Name| match part {
            Some((_, whole)) => whole.iter().any(|s| s.id == *id),
            None => all.iter().any(|s| s.id == *id),
        };
        let new: Vec<_> = new
            .iter()
            .filter(|(id, _)| takes(id))
            .map(|(id, value)| (id.clone(), value.clone()))
            .collect();
        let locked = new.iter().filter(|(id, _)| of.locked(id)).count();
        let (ids, values): (Vec<Name>, Vec<Value>) = new.into_iter().filter(|(id, _)| !of.locked(id)).unzip();
        match () {
            () if ids.is_empty() && locked > 0 => self.desk.tell("All of these are locked here", true),
            () if ids.is_empty() => {
                let text = format!("What was copied has nothing that {title} takes");
                self.desk.tell(&text, true);
            }
            () => {
                self.set(of, &ids, Value::List(values.into()), "set", None, true);
                if locked > 0 {
                    self.desk.tell(&format!("{locked} of these are locked and stay"), false);
                }
            }
        }
    }

    fn is_open(&self, head: Id, usual: bool, lines: &Lines) -> bool {
        !lines.all() || *self.folded.get(&head).unwrap_or(&usual)
    }

    /// The lines of one part. Whether it is open.
    fn part<'a>(&self, lines: &mut Lines<'a>, of: Of<'a>, title: &'a str, all: Vec<&'a Setting>, open: bool) -> bool {
        // folded by type, so that every Box is as the last one was left
        let id = match of {
            Of::Node(id, node, _) => Id::of(("open", &*node.kind)).and(lines.again(of, id)),
            _ => Id::of(("part", title)),
        };
        let some = !all.is_empty();
        let shown: Vec<&Setting> = all.iter().copied().filter(|s| self.fits(lines, of, title, s)).collect();
        lines.hidden += all.len() - shown.len();
        if !lines.all() && shown.is_empty() || !some && !matches!(of, Of::Node(..)) {
            return false;
        }
        let open = self.is_open(id, open, lines);
        lines.all.push(Line::Head {
            id,
            of,
            title,
            all,
            open,
        });
        if open {
            for s in shown {
                match s.kind {
                    // three stand beside each other
                    Kind::Numbers(_) if s.wide() != 3 => {
                        lines.all.extend((0..s.wide()).map(|n| Line::Set(of, s, Some(n))));
                    }
                    _ => lines.all.push(Line::Set(of, s, None)),
                }
            }
        }
        open
    }

    fn fits(&self, lines: &Lines, of: Of, title: &str, s: &Setting) -> bool {
        let wanted = &lines.wanted;
        let named = |t: &str| t.to_lowercase().contains(wanted);
        (wanted.is_empty() || named(&s.name) || named(title) || named(&s.help))
            && (!lines.changed || s.id != DIMENSIONS.id && self.value(of, s).is_some_and(|v| v != s.default))
    }

    /// The lines of one part of an object's settings.
    fn object_part<'a>(
        &self,
        lines: &mut Lines<'a>,
        id: &'a Name,
        object: &'a Arc<Object>,
        part: &'static str,
        all: &'static [Setting],
    ) {
        // an empty has no shape its origin could be a point of
        let empty = object.node().is_none();
        if part == "Empty" && !empty || part == "Origin" && empty {
            return;
        }
        let mut all: Vec<&Setting> = all.iter().filter(|s| of_use(object, s)).collect();
        if part == "Transform" && !empty {
            all.push(&DIMENSIONS);
        }
        let before = lines.all.len();
        let open = matches!(part, "Transform" | "Origin" | "Empty");
        if self.part(lines, Of::Object(id, object), part, all, open) && lines.all() {
            let notes = about(&self.now.scene, object, part);
            lines.all.extend(notes.into_iter().map(Line::Note));
        }
        if lines.all.len() > before {
            lines.all.push(Line::Gap);
        }
    }

    /// The value of a setting now. None for a size that isn't known.
    fn value(&self, of: Of, s: &Setting) -> Option<Value> {
        let now = match of {
            Of::Node(_, node, _) => node.setting(&s.id),
            Of::Object(_, object) if s.id == DIMENSIONS.id => {
                return self.now.scene.dimensions(object).map(Value::from);
            }
            Of::Object(_, object) => object.setting(&s.id),
            Of::Scene(scene) => return Some(scene.unit_setting(s).clone()),
        };
        Some(now.unwrap_or(&s.default).clone())
    }

    /// How a setting with this unit is shown and typed.
    pub fn unit<'a>(&'a self, unit: &'a str) -> Unit<'a> {
        shown_unit(&self.units, unit)
    }

    /// Changes settings, or numbers of them, from any field that shows them: of all that is picked, or only of this one.
    /// `value` is for all of them, or has one for each.
    fn set(&self, of: Of, params: &[Name], value: Value, how: &str, drag: Option<u64>, all: bool) {
        let one = |n: &Name| Value::Text(n.clone());
        let param = match params {
            [one_param] => one(one_param),
            many => Value::List(many.iter().map(one).collect()),
        };
        // one value for one setting, also where a list of one came
        let value = match (&value, params) {
            (Value::List(l), [_]) if how == "set" && l.len() == 1 => l[0].clone(),
            _ => value,
        };
        let many = all && self.many();
        let (id, whose) = match of {
            Of::Scene(_) => {
                for (i, param) in params.iter().enumerate() {
                    let s = unit_settings().iter().find(|s| s.id == *param);
                    let value = match (how, &value) {
                        ("default", _) => s.map_or(Value::Null, |s| s.default.clone()),
                        (_, Value::List(l)) => l.get(i).cloned().unwrap_or(Value::Null),
                        _ => value.clone(),
                    };
                    self.desk.ask(Ask {
                        id: "set_units".into(),
                        args: [(param.clone(), value)].into_iter().collect(),
                        drag,
                    });
                }
                return;
            }
            Of::Object(..) if many => ("set_object_param", vec![("object", names(&self.now.picked))]),
            Of::Object(id, _) => ("set_object_param", vec![("object", one(id))]),
            Of::Node(id, _, Some(_)) if many => (
                "set_node_param",
                vec![("node", one(id)), ("objects", names(&self.now.picked))],
            ),
            Of::Node(id, ..) => ("set_node_param", vec![("node", one(id))]),
        };
        let args = whose
            .into_iter()
            .chain([("param", param), ("value", value), ("how", how.into())]);
        self.desk.ask(Ask {
            id: id.into(),
            args: args.map(|(n, v)| (n.into(), v)).collect(),
            drag,
        });
    }

    /// Does what the person did to one number of a setting.
    fn change(&mut self, ui: &mut Ui, id: Id, of: Of, s: &Setting, i: usize, change: Change) {
        let mut params = vec![s.channel(i)];
        for id in &change.also {
            params.extend(self.fields.get(id).filter(|p| !params.contains(p)).cloned());
        }
        let all = !ui.input.alt;
        let several = params.len() > 1 || all && self.many() && !matches!(of, Of::Scene(_));
        let drag = change.drag;
        let set = |params: &[Name], value: Value, how: &str| self.set(of, params, value, how, drag, all);
        match change.what {
            What::To(x) => set(&params, x.into(), "set"),
            What::Slide { to, .. } if !several => set(&params, to.into(), "set"),
            What::Slide { to, by } => {
                // sizes keep their proportions, places their distances
                let (range, from) = (range(s), to - by);
                let size = range.is_some_and(|r| r.min >= 0.0) && &*s.unit == "m" && from > 0.0;
                if size {
                    set(&params, (to / from).into(), "times");
                } else {
                    set(&params, by.into(), "add");
                }
            }
            What::Add(by) => set(&params, by.into(), "add"),
            What::Times(by) => set(&params, by.into(), "times"),
            What::Default => set(&params, Value::Null, "default"),
            What::Row(all) => {
                let wide = s.wide();
                let from = if all.len() == wide { 0 } else { i };
                if from + all.len() > wide {
                    ui.remark(
                        id,
                        &format!("These are {} numbers, and {} takes {wide}", all.len(), s.name),
                    );
                    return;
                }
                let params: Vec<Name> = (from..from + all.len()).map(|i| s.channel(i)).collect();
                set(&params, Value::List(all.into_iter().map(Value::from).collect()), "set");
            }
            What::Back => drag.into_iter().for_each(|d| self.desk.take_back(d)),
        }
    }

    /// One row: a setting with its name, its field and its menu, in any rectangle. `at` is what the rectangle is part of,
    /// so that the same setting can show in two places.
    fn setting(&mut self, ui: &mut Ui, r: Rect, at: Id, of: Of, s: &Setting, n: Option<usize>) {
        let known = self.value(of, s);
        let now = known.clone().unwrap_or(s.default.clone());
        let id = at.and(("set", matches!(of, Of::Node(..)), of.id(), &*s.id, n));
        let mut row = r.shrink(6.0, 1.0);
        let three = s.wide() == 3 && matches!(s.kind, Kind::Numbers(_));
        let title = row.left(if three { row.w * 0.3 } else { row.w * 0.42 });
        row.left(6.0);
        let text = match n {
            None => s.name.to_string(),
            Some(0) => format!("{} {}", s.name, axis(s, 0)),
            Some(i) => axis(s, i),
        };
        if now != s.default && s.id != DIMENSIONS.id {
            ui.fill(rect(r.x, r.y + 5.0, 2.0, r.h - 10.0), t::TEXT, 1.0);
        }
        ui.label(title, &text, Face::Plain, t::BODY, t::TEXT_SOFT);
        let label = match n {
            Some(i) => format!("{} {}", s.name, axis(s, i)),
            None => s.name.to_string(),
        };
        let locked = of.locked(&s.id);
        let off = match () {
            () if locked => Some("It is locked. Right-click it to unlock it"),
            () if of.driven(&s.id) => Some("It has keys or an expression, which would change it back"),
            () if known.is_none() => Some("How big this is isn't known yet"),
            () => None,
        };
        let same = self.same.get();
        let compares = matches!(of, Of::Object(..) | Of::Node(_, _, Some(_))) && self.many() && same.fits(&self.now);
        let step = match of {
            Of::Node(step, ..) => Some(step),
            _ => None,
        };
        let differs = |i: usize| compares && same.differs(step, &s.channel(i));
        let any = (0..s.wide()).any(differs);
        let units = self.units.clone();
        let unit = shown_unit(&units, &s.unit);
        if ui.over(r) && !ui.is_typing() {
            let part = n.unwrap_or(((ui.mouse().map_or(0.0, |m| m[0] - row.x) / row.w * 3.0).max(0.0) as usize).min(2));
            ui.tip(id.and("tip"), r, true, &tip(s, part, &now, unit, any, off));
        }
        let on_title = ui.over(title);
        self.setting_menu(ui, r, id, of, s, n, &now, off, unit);

        let numeric = |range: &'_ Range, i: usize| Numeric {
            mixed: differs(i) || any && matches!(s.kind, Kind::Color(_)),
            off,
            group: Some(Id::of((of.id(), &*s.unit))),
            ..numeric(range, unit)
        };
        match (&s.kind, n) {
            (Kind::Number(range) | Kind::Numbers(range), _) if !three => {
                self.number_area = row.both(&ui.clipped());
                let i = n.unwrap_or(0);
                let x = match &now {
                    Value::List(l) => l.get(i).and_then(Value::number),
                    v => v.number(),
                };
                let how = Numeric {
                    name: Some(title),
                    ..numeric(range, i)
                };
                self.fields.insert(id, s.channel(i));
                if let Some(change) = ui.number(id, row, &label, x.unwrap_or_default(), &how) {
                    self.change(ui, id, of, s, i, change);
                }
            }
            (Kind::Numbers(range), _) => {
                self.number_area = row.both(&ui.clipped());
                let all: [f64; 3] = now.numbers().unwrap_or_default();
                if ui.over(r) && !ui.is_typing() {
                    if ui.key("Ctrl+Alt+C") || on_title && ui.key("Ctrl+C") {
                        ui.asks.copy = Some(exact(&now, unit));
                    }
                    if on_title && ui.key("Backspace") && off.is_none() {
                        self.set(
                            of,
                            std::slice::from_ref(&s.id),
                            Value::Null,
                            "default",
                            None,
                            !ui.input.alt,
                        );
                    }
                    if on_title && ui.key("Ctrl+V") && off.is_none() {
                        ui.paste_into(id.and(0));
                    }
                }
                let w = (row.w - 8.0) / 3.0;
                let along = [id.and(1), id.and(2)];
                for (i, x) in all.into_iter().enumerate() {
                    let field = row.left(w);
                    let me = id.and(i);
                    let how = Numeric {
                        name: (i == 0).then_some(title),
                        along: if i == 0 { &along } else { &[] },
                        ..numeric(range, i)
                    };
                    self.fields.insert(me, s.channel(i));
                    if let Some(change) = ui.number(me, field, &format!("{label} {}", axis(s, i)), x, &how) {
                        self.change(ui, me, of, s, i, change);
                    }
                    row.left(4.0);
                }
            }
            (Kind::Color(range), _) => {
                let rgb = now.numbers().unwrap_or_default();
                if let Some(change) = ui.color(id, row, &label, rgb, &numeric(range, 0)) {
                    match change.what {
                        // one color for all of them, not one number for each
                        What::Row(all) => {
                            let value = Value::List([Value::List(all.into_iter().map(Value::from).collect())].into());
                            let ids = std::slice::from_ref(&s.id);
                            self.set(of, ids, value, "set", change.drag, !ui.input.alt);
                        }
                        What::Default => {
                            let ids = std::slice::from_ref(&s.id);
                            self.set(of, ids, Value::Null, "default", None, !ui.input.alt);
                        }
                        What::Back => change.drag.into_iter().for_each(|d| self.desk.take_back(d)),
                        _ => {}
                    }
                }
            }
            _ if off.is_some() => {
                ui.framed(row, t::PANEL, t::EDGE, t::RADIUS);
                let text = self.words_for(s, &now);
                ui.label(row.shrink(8.0, 0.0), &text, Face::Plain, t::BODY, t::TEXT_OFF);
                ui.say(id, Role::TextInput, &label, row, |n| {
                    n.set_value(text);
                    n.set_disabled();
                });
            }
            _ => self.other(ui, id, row, of, s, &now, &label, &differs),
        }
        if locked {
            let at = rect(title.right() - 10.0, title.y, 12.0, title.h);
            ui.icon(at, "locked", 12.0, t::AMBER);
        }
    }

    /// The fields that hold no number.
    #[allow(clippy::too_many_arguments)] // it is one half of `setting`
    fn other(
        &mut self,
        ui: &mut Ui,
        id: Id,
        mut row: Rect,
        of: Of,
        s: &Setting,
        now: &Value,
        label: &str,
        differs: &dyn Fn(usize) -> bool,
    ) {
        let all = !ui.input.alt;
        let mine = std::slice::from_ref(&s.id);
        if ui.over(row) && !ui.is_typing() && !ui.something_open() {
            if ui.key("Backspace") {
                self.set(of, mine, Value::Null, "default", None, all);
            }
            if ui.key("Ctrl+C") {
                ui.asks.copy = Some(self.words_for(s, now));
            }
            if ui.key("Ctrl+V") {
                ui.paste_into(id);
            }
        }
        if let Some(text) = ui.pasted_text(id) {
            self.paste(ui, id, of, s, &text);
        }
        match &s.kind {
            Kind::Switch => {
                let on = *now == Value::Bool(true);
                if ui.check(id, row, label, on) {
                    self.switch(ui, of, s.id.clone(), !on);
                }
                if differs(0) {
                    row.left(26.0);
                    ui.label(row, "differs", Face::Plain, t::SMALL, t::TEXT_OFF);
                }
            }
            Kind::Switches => {
                let short = if *s.id == *"parent_takes" {
                    ["Loc", "Rot", "Scale"]
                } else {
                    ["X", "Y", "Z"]
                };
                let on = now.list().unwrap_or_default();
                let w = (row.w - 8.0) / 3.0;
                for (i, (short, on)) in short.into_iter().zip(on).enumerate() {
                    let on = *on == Value::Bool(true);
                    let shown = if differs(i) {
                        format!("{short} ≠")
                    } else {
                        short.to_owned()
                    };
                    if ui.toggle(id.and(i), row.left(w), &shown, &format!("{label} {short}"), on) {
                        self.switch(ui, of, s.channel(i), !on);
                    }
                    row.left(4.0);
                }
            }
            Kind::Choice(names) => {
                let items: Vec<Item> = names
                    .iter()
                    .map(|c| Item {
                        text: c,
                        ..Item::default()
                    })
                    .collect();
                let at = names.iter().position(|c| Some(&**c) == now.text());
                let at = at.filter(|_| !differs(0)).unwrap_or(names.len());
                if let Some(i) = ui.choice(id, row, label, &items, at) {
                    self.set(of, mine, Value::Text(names[i].clone()), "set", None, all);
                }
                if differs(0) {
                    ui.label(row.shrink(8.0, 0.0), "differs", Face::Plain, t::BODY, t::TEXT_OFF);
                }
            }
            Kind::Object => self.object_field(ui, id, row, of, s, now, label, differs(0)),
            _ => {
                // Text, and what has no field of its own yet: as it is written in the file.
                let written = if differs(0) {
                    "differs".into()
                } else {
                    self.words_for(s, now)
                };
                let how = TextField {
                    label,
                    face: Face::Plain,
                    lines: false,
                    framed: true,
                };
                self.fields.insert(id, s.id.clone());
                if let Some(Typed::Done(text) | Typed::Enter(text)) = ui.text_field(id, row, &written, how)
                    && text != written
                {
                    let plain = matches!(s.kind, Kind::Text) || matches!(now, Value::Text(_));
                    let value = Value::read(&text).ok().filter(|_| !plain);
                    let value = value.unwrap_or_else(|| text.as_str().into());
                    self.set(of, mine, value, "set", None, all);
                }
            }
        }
    }

    /// Turns a switch. Those the mouse is swept over in one go are one step.
    fn switch(&mut self, ui: &mut Ui, of: Of, channel: Name, on: bool) {
        let key = (ui.drag, of.id().clone());
        if self.swept.0 != key || !ui.held(Button::Left) {
            self.swept = (key, vec![]);
        }
        self.swept.1.push(channel);
        let drag = ui.held(Button::Left).then_some((1 << 60) + ui.drag);
        self.set(of, &self.swept.1, on.into(), "set", drag, !ui.input.alt);
    }

    /// A value as text, to read and to copy.
    fn words_for(&self, s: &Setting, now: &Value) -> String {
        match now {
            Value::Text(object) if matches!(s.kind, Kind::Object) => self.now.scene.label(object).to_string(),
            Value::Text(text) => text.to_string(),
            Value::Bool(on) => if *on { "On" } else { "Off" }.into(),
            Value::Null => String::new(),
            v => v.write_short(),
        }
    }

    /// Takes text for a setting that holds no number.
    fn paste(&self, ui: &mut Ui, id: Id, of: Of, s: &Setting, text: &str) {
        let text = text.trim();
        let value = match (&s.kind, text.to_lowercase().as_str()) {
            (Kind::Switch, "on" | "true" | "1") => true.into(),
            (Kind::Switch, "off" | "false" | "0") => false.into(),
            (Kind::Object | Kind::Text, _) => text.into(),
            _ => Value::read(text).unwrap_or_else(|_| text.into()),
        };
        // the name of an object is looked up where the scene is changed
        match s.refuses(&value) {
            Some(why) => ui.remark(id, &format!("{why}. What was copied is: {text}")),
            None => self.set(of, std::slice::from_ref(&s.id), value, "set", None, !ui.input.alt),
        }
    }

    /// A field that names an object: a list to choose from, a dropper to click one, and an x to have none.
    #[allow(clippy::too_many_arguments)] // it is one of the fields of `other`
    fn object_field(
        &mut self,
        ui: &mut Ui,
        id: Id,
        mut row: Rect,
        of: Of,
        s: &Setting,
        now: &Value,
        label: &str,
        differs: bool,
    ) {
        let all = !ui.input.alt;
        let mine = std::slice::from_ref(&s.id);
        let object = now.text().filter(|t| !t.is_empty());
        let dropper = row.cut_right(26.0);
        let takes = self.dropper.as_ref().is_some_and(|d| d.field == id);
        let help = "Pick by Clicking\nClick an object in the view or in the list. Escape leaves it as it is";
        if ui.tool(id.and("dropper"), dropper, "eyedropper", help, takes, None) {
            self.dropper = (!takes).then(|| Dropper {
                field: id,
                object: of.id().clone(),
                setting: s.id.clone(),
                name: s.name.clone(),
            });
        }
        if object.is_some() {
            let none = row.cut_right(24.0);
            if ui.tool(id.and("none"), none, "cancel", "Clear\nNo object", false, None) {
                self.set(of, mine, "".into(), "set", None, all);
            }
        }
        let touch = ui.press(id, row);
        if touch.clicked {
            ui.open(id, row);
        }
        let edge = if touch.hover { t::BUTTON_EDGE } else { t::EDGE };
        ui.framed(row, t::INPUT, edge, t::RADIUS);
        let missing = object.is_some_and(|o| self.now.scene.objects().get(o).is_none());
        let (text, color) = match object {
            _ if differs => ("differs".into(), t::TEXT_OFF),
            None => ("None".into(), t::TEXT_OFF),
            Some(o) if missing => (format!("{o} is missing"), t::ERROR),
            Some(_) => (self.words_for(s, now), t::VALUE),
        };
        ui.label(row.shrink(8.0, 0.0), &text, Face::Plain, t::BODY, color);
        ui.say(id, Role::ComboBox, label, row, |n| {
            n.set_value(text);
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
        });
        if !ui.is_open(id) {
            return;
        }
        // a job looks through the names: there can be very many
        let query = half_width(ui.query());
        if self.named_for.1 != (self.now.version, query.clone()) {
            self.named_for = (self.named_for.0 + 1, (self.now.version, query.clone()));
        }
        let (scene, wanted) = (self.now.scene.clone(), query.clone());
        self.named
            .keep_up(&self.desk, "Names", (self.named_for.0, 0), move |_, job| {
                Named::find(&scene, wanted, job)
            });
        let named = self.named.get();
        if named.query != query && ui.key("Return") {
            // faster than the list: the name itself says which
            self.set(of, mine, query.as_str().into(), "set", None, all);
            ui.shut();
            return;
        }
        let items: Vec<Item> = named
            .all
            .iter()
            .filter(|(object, _)| object != of.id())
            .map(|(object, label)| Item {
                text: label,
                on: (Some(&**object) == now.text()).then_some(true),
                ..Item::default()
            })
            .collect();
        if let Some(i) = ui.found(id, &items) {
            let mut others = named.all.iter().filter(|(object, _)| object != of.id());
            if let Some((object, _)) = others.nth(i) {
                self.set(of, mine, Value::Text(object.clone()), "set", None, all);
            }
        }
    }

    /// Gives what was clicked to the field with the dropper. False when there is none.
    pub fn drop_on(&mut self, found: Option<&Name>) -> bool {
        let Some(dropper) = self.dropper.take() else {
            return false;
        };
        let Some(object) = found else {
            self.dropper = Some(dropper); // beside everything: go on
            return true;
        };
        let scene = self.now.scene.clone();
        let objects = scene.objects();
        if let Some((id, record)) = objects.name(&dropper.object).zip(objects.get(&dropper.object)) {
            let ids = std::slice::from_ref(&dropper.setting);
            self.set(
                Of::Object(id, record),
                ids,
                Value::Text(object.clone()),
                "set",
                None,
                true,
            );
        }
        true
    }

    /// What a right click on a setting offers.
    #[allow(clippy::too_many_arguments)] // it is one half of `setting`
    fn setting_menu(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        id: Id,
        of: Of,
        s: &Setting,
        n: Option<usize>,
        now: &Value,
        off: Option<&str>,
        unit: Unit,
    ) {
        let menu = id.and("menu");
        if ui.asks_menu(menu, r) {
            // over one of three numbers, it is about that one
            let fields = r.shrink(6.0, 1.0);
            let x = (ui.start[0] - fields.x) / fields.w;
            let on_one = matches!(s.kind, Kind::Numbers(_)) && s.wide() == 3 && x > 0.3;
            self.menu_part = n.or(on_one.then_some((((x - 0.3) / 0.7 * 3.0) as usize).min(2)));
        }
        if !ui.is_open(menu) {
            return;
        }
        let part = self.menu_part.filter(|_| s.wide() > 1);
        let whole = part.is_none();
        let locked = of.locked(&s.id);
        let one_part = part.map(|i| axis(s, i)).unwrap_or_default();
        let [reset, copy] = ["Reset", "Copy"].map(|w| format!("{w} {one_part}").trim_end().to_owned());
        let several = s.wide() > 1 && !matches!(s.kind, Kind::Color(_));
        let single = (!self.many()).then_some("Only one object is picked");
        let same = (*now == s.default && s.id != DIMENSIONS.id).then_some("It is as usual");
        let can_lock = !matches!(of, Of::Scene(_)) && s.id != DIMENSIONS.id;
        let target = now.text().filter(|t| self.now.scene.objects().get(t).is_some());
        let mut items = vec![];
        let mut add = |what: Do, text, help, keys, off, line| {
            items.push((
                what,
                Item {
                    text,
                    help,
                    keys,
                    off,
                    line,
                    ..Item::default()
                },
            ));
        };
        if s.id != DIMENSIONS.id {
            add(
                Do::Reset(part),
                &reset,
                "Back to the default",
                "Backspace",
                off.or(same),
                false,
            );
            if several && !whole {
                add(
                    Do::Reset(None),
                    "Reset All",
                    "Back to the default",
                    "",
                    off.or(same),
                    false,
                );
            }
        }
        add(Do::Copy(part), &copy, "As text, with every digit", "Ctrl+C", None, true);
        if several && !whole {
            add(
                Do::Copy(None),
                "Copy All",
                "As text, with every digit",
                "Ctrl+Alt+C",
                None,
                false,
            );
        }
        add(Do::Paste, "Paste", "One value, or all of them", "Ctrl+V", off, false);
        if !matches!(of, Of::Scene(_)) {
            let help = "Gives every picked object this value";
            add(Do::Share, "Copy to Selected", help, "", single, false);
        }
        if can_lock {
            let help = "Nothing changes a locked setting. The lock is saved with the scene";
            let text = if locked { "Unlock" } else { "Lock" };
            add(Do::Lock(!locked), text, help, "", None, true);
        }
        if matches!(s.kind, Kind::Object) {
            let none = target.is_none().then_some("It names no object that is there");
            add(Do::Jump, "Jump to Target", "Picks the object it names", "", none, true);
        }
        add(Do::Script, "Copy Script Name", "What a script calls it", "", None, true);
        let shown: Vec<Item> = items.iter().map(|(_, i)| i.clone()).collect();
        let Some(chosen) = ui.menu(menu, &shown) else { return };
        let all = !ui.input.alt;
        let mine = std::slice::from_ref(&s.id);
        match items[chosen].0 {
            Do::Reset(part) => {
                let param = part.map_or(s.id.clone(), |i| s.channel(i));
                self.set(of, &[param], Value::Null, "default", None, all);
            }
            Do::Copy(part) => {
                let one = part.and_then(|i| now.list()?.get(i)).unwrap_or(now);
                let number = range(s).is_some();
                ui.asks.copy = Some(if number {
                    exact(one, unit)
                } else {
                    self.words_for(s, now)
                });
            }
            Do::Paste => ui.paste_into(match part {
                Some(i) if n.is_none() => id.and(i),
                None if n.is_none() && s.wide() == 3 && matches!(s.kind, Kind::Numbers(_)) => id.and(0),
                _ => id,
            }),
            Do::Share => {
                let value = Value::List([now.clone()].into());
                self.set(of, mine, value, "set", None, true);
            }
            Do::Lock(on) => self.lock(of, &s.id, on, all),
            Do::Jump => {
                if let Some(target) = target {
                    self.select(&[target.into()], "new");
                }
            }
            Do::Script => ui.asks.copy = Some(part.map_or(s.id.clone(), |i| s.channel(i)).to_string()),
        }
    }

    fn lock(&self, of: Of, setting: &Name, on: bool, all: bool) {
        let one = |n: &Name| Value::Text(n.clone());
        let what = [("param", one(setting)), ("on", on.into())];
        let many = all && self.many();
        let (id, whose) = match of {
            Of::Scene(_) => return,
            Of::Object(..) if many => ("lock_object_param", vec![("object", names(&self.now.picked))]),
            Of::Object(id, _) => ("lock_object_param", vec![("object", one(id))]),
            Of::Node(id, _, Some(_)) if many => (
                "lock_node_param",
                vec![("node", one(id)), ("objects", names(&self.now.picked))],
            ),
            Of::Node(id, ..) => ("lock_node_param", vec![("node", one(id))]),
        };
        self.desk.ask(Ask {
            id: id.into(),
            args: whose.into_iter().chain(what).map(|(n, v)| (n.into(), v)).collect(),
            drag: None,
        });
    }
}

/// A line of the menu of a setting. The number is which of several it is about.
#[derive(Clone, Copy)]
enum Do {
    Reset(Option<usize>),
    Copy(Option<usize>),
    Paste,
    Share,
    Lock(bool),
    Jump,
    Script,
}

/// A field that waits for a click on an object.
pub struct Dropper {
    field: Id,
    object: Name,
    setting: Name,
    /// What it is asked for: "Parent".
    pub name: Name,
}

/// What the settings panel shows, from top to bottom.
struct Lines<'a> {
    wanted: String,
    changed: bool,
    /// How many settings the filter leaves out.
    hidden: usize,
    all: Vec<Line<'a>>,
}

impl Lines<'_> {
    /// Nothing is filtered.
    fn all(&self) -> bool {
        self.wanted.is_empty() && !self.changed
    }

    /// The how manieth of its type a step is.
    fn again(&self, of: Of, id: &Name) -> usize {
        let Of::Node(_, node, _) = of else { return 0 };
        let same = |l: &&Line| matches!(l, Line::Head { of: Of::Node(other, n, _), .. } if n.kind == node.kind && *other != id);
        self.all.iter().filter(same).count()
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

/// What a person calls one number of several.
fn axis(s: &Setting, i: usize) -> String {
    let channel = s.channel(i);
    channel.rsplit('.').next().unwrap_or_default().to_uppercase()
}

fn range(s: &Setting) -> Option<&Range> {
    match &s.kind {
        Kind::Number(r) | Kind::Numbers(r) | Kind::Color(r) => Some(r),
        _ => None,
    }
}

/// How a unit of a setting is shown in a scene with these units.
pub fn shown_unit<'a>(units: &'a Units, unit: &'a str) -> Unit<'a> {
    match unit {
        "m" => Unit {
            kept: "m",
            shown: &units.length,
            scale: units.scale,
            split: units.separate,
        },
        "°" => Unit {
            shown: &units.angle,
            ..Unit::plain("°")
        },
        _ => Unit::plain(unit),
    }
}

/// A number, or several, with every digit and the unit.
fn exact(value: &Value, unit: Unit) -> String {
    let whole = Range {
        min: f64::NEG_INFINITY,
        max: f64::INFINITY,
        usual: None,
        step: 0.01,
        decimals: 4,
        whole: false,
    };
    let one = |v: &Value| Some(numeric(&whole, unit).exact(v.number()?));
    match value {
        Value::List(l) => l.iter().filter_map(one).collect::<Vec<_>>().join(", "),
        v => one(v).unwrap_or_default(),
    }
}

/// All there is to say about a setting.
fn tip(s: &Setting, part: usize, now: &Value, unit: Unit, differs: bool, off: Option<&str>) -> String {
    let mut lines = vec![s.name.to_string()];
    lines.extend(s.help.lines().map(str::to_owned));
    if differs {
        lines.push("It differs among the picked objects. This is the active one's:".into());
    }
    if let Some(range) = range(s) {
        lines.push(exact(now, unit));
        let show = |x: f64| exact(&Value::Real(x), unit);
        let (low, high) = (range.min, range.max);
        // limits that are only there to keep numbers sane say nothing
        let far = |x: f64| x.abs() >= 1e6;
        match (far(low), far(high)) {
            (false, false) => lines.push(format!("From {} to {}", show(low), show(high))),
            (false, true) => lines.push(format!("At least {}", show(low))),
            (true, false) => lines.push(format!("At most {}", show(high))),
            (true, true) => {}
        }
        if s.id != DIMENSIONS.id {
            lines.push(format!("Default {}", exact(&s.default, unit)));
        }
    }
    let part = if matches!(s.kind, Kind::Numbers(_)) {
        s.channel(part)
    } else {
        s.id.clone()
    };
    lines.push(format!("In scripts: {part}"));
    lines.extend(off.map(str::to_owned));
    lines.join("\n")
}

/// The other side's place: mirrored across the plane between left and right.
fn mirror(all: &mut Map) {
    let mut turn = |name: &str, which: &[usize]| {
        let Some(old) = all.get(name).and_then(Value::list) else {
            return;
        };
        let turned = old.iter().enumerate().map(|(i, v)| match v.number() {
            Some(x) if which.contains(&i) && x != 0.0 => (-x).into(),
            _ => v.clone(),
        });
        let new = Value::List(turned.collect());
        all.set(name, new);
    };
    turn("location", &[0]);
    turn("rotation", &[1, 2]);
    turn("rotation_quaternion", &[2, 3]);
    turn("rotation_axis_angle", &[2, 3]);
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
fn about(scene: &Scene, object: &Object, part: &str) -> Vec<String> {
    let mut all = vec![];
    if part == "Transform" {
        if let Some(parent) = object.parent().filter(|p| scene.objects().get(p).is_some()) {
            all.push(format!("As seen from its parent, {}", scene.label(parent)));
        }
        if object.transform().slant != STILL {
            all.push("Slanted too, by a parent it had. Clear Scale takes that away".into());
        }
    }
    all
}

/// What someone who changes the shape of an object has to know.
fn shared(scene: &Scene, id: &Name, node: &Name, unit: &Unit) -> Vec<String> {
    let mut all = vec![];
    let many = scene.objects_of(node).count();
    if many > 1 {
        all.push(format!("{many} objects share this shape and change together"));
    }
    if let Some(place) = scene.world(id) {
        let size = lengths(&place.turn).map(|x| (x * 1e4).round() / 1e4);
        if size != [1.0; 3] {
            let [x, y, z] = size;
            let one = unit.shown;
            all.push(if x == y && y == z {
                format!("Scaled: 1 {one} here is {x} {one} in the scene")
            } else {
                format!("Scaled: 1 {one} here is {x}, {y}, {z} {one} along X, Y, Z")
            });
        }
    }
    all
}
