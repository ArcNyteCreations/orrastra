// SPDX-License-Identifier: GPL-3.0-or-later
//! The box that finds everything by name: tools, node types, preferences, objects and the settings of what is picked.

use std::collections::HashSet;

use orrastra_core::{
    Adding, Found, FoundKind, Kept, Kit, PreferenceChange, Search, adding, plain_name, search, zone_of,
};
use orrastra_scene::{Name, Value, object_settings};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Face, Id, Rect, TextField, Typed, Ui, half_width, rect, theme as t};

use crate::Inside;
use crate::bars::place_of;
use crate::form::middle;
use crate::same::Named;

const ROWS: f32 = 14.0;
const OBJECTS: usize = 20; // more of them help nobody

impl Inside {
    pub fn search_box(&mut self, ui: &mut Ui, whole: Rect) {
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
            self.search_in_nodes = self.frames_nodes(ui);
            self.search.clear();
            self.found = 0;
            ui.open(id, whole);
            ui.begin_typing(field, "", true);
        }
        let found = self.find();
        let area = middle(whole, 640.0, 60.0 + ROWS * t::ROW);
        let rows = found.len();
        for (key, by) in [("Down", 1), ("Up", rows.saturating_sub(1))] {
            if rows > 0 && ui.key(key) {
                self.found = (self.found + by) % rows;
                let at = self.found as f32 * t::ROW;
                ui.scroll_to(id, rect(0.0, 0.0, 0.0, ROWS * t::ROW), at, at + t::ROW);
            }
        }
        let mut chosen = None;
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(8.0);
            let how = TextField {
                label: "Search tools, nodes, objects, settings",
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
            if rows == 0 {
                ui.centered(
                    inner.top(60.0),
                    "Nothing has this name",
                    Face::Plain,
                    t::BODY,
                    t::TEXT_OFF,
                );
            }
            ui.scroll(id, inner, rows as f32 * t::ROW, |ui, top| {
                for (i, f) in found.iter().enumerate() {
                    let r = rect(inner.x, top + i as f32 * t::ROW, inner.w - 8.0, t::ROW);
                    if r.bottom() < inner.y || r.y > inner.bottom() {
                        continue;
                    }
                    if self.found_line(ui, r, f, i == self.found) {
                        chosen = Some(i);
                    }
                }
            });
        });
        if let Some(i) = chosen {
            self.look.search = false;
            self.take_found(ui, &found[i]);
        }
        if !self.look.search && ui.is_open(id) {
            ui.shut();
        }
    }

    /// Everything that fits, the best first.
    fn find(&mut self) -> Vec<Found> {
        let query = half_width(&self.search);
        let mut all = search(&query, &self.chosen);
        if self.search_in_nodes {
            // Sphere is a node there, in the group that is open, and no new object
            all.retain(|(_, f)| !matches!(f.what, FoundKind::Command(c) if c.menu == Some(("Add", 0))));
        }
        let search = Search::new(&query);
        if search.is_empty() {
            return all.into_iter().map(|(_, f)| f).collect();
        }
        // each name once: Location and its delta, or a shape's own Rotation, lead to the same place
        let mut names = HashSet::new();
        for s in self.picked_settings() {
            if let Some(rate) = search.rate(&s.name, &s.help).filter(|_| names.insert(&s.name)) {
                let name = s.name.clone();
                all.push((
                    rate + 10,
                    Found {
                        what: FoundKind::Setting(name.clone()),
                        name,
                    },
                ));
            }
        }
        for one in self.now.scene.assets() {
            if let Some(rate) = search.rate(&one.kind.name, &format!("add node asset {}", one.help)) {
                let found = Found {
                    what: FoundKind::Asset(one.kind.id.clone()),
                    name: format!("Add {}", one.kind.name).into(),
                };
                all.push((rate + 40, found));
            }
        }
        // a huge scene takes longer to go through than a picture may
        let wanted = (self.now.version, query.trim().to_owned());
        if self.objects_for.1 != wanted {
            let (scene, query) = (self.now.scene.clone(), wanted.1.clone());
            self.objects_for = (self.objects_for.0 + 1, wanted);
            self.objects_found = Default::default();
            self.objects_found
                .keep_up(&self.desk, "Search", (self.objects_for.0, 0, 0), move |_, job| {
                    Named::find(&scene, query, job)
                });
        }
        let objects = self.objects_found.get();
        for (object, label) in objects.all.iter().take(OBJECTS) {
            let rate = search.rate(label, "").unwrap_or(500);
            let what = FoundKind::Object(object.clone());
            all.push((
                rate + 30,
                Found {
                    what,
                    name: label.clone(),
                },
            ));
        }
        all.sort_by_key(|(rate, _)| *rate);
        all.into_iter().map(|(_, f)| f).collect()
    }

    /// The settings of the active object and of the node picked last.
    fn picked_settings(&self) -> impl Iterator<Item = &'static orrastra_scene::Setting> {
        let object = self.now.active.iter().flat_map(|_| object_settings());
        let scene = &self.now.scene;
        let node = self.now.nodes.last().and_then(|n| scene.nodes().get(n));
        let node = node.and_then(|n| scene.kind(n));
        object
            .flat_map(|(_, all)| all)
            .chain(node.into_iter().flat_map(|k| &k.settings))
    }

    /// One line. True when it was clicked.
    fn found_line(&self, ui: &mut Ui, r: Rect, f: &Found, lit: bool) -> bool {
        let (me, key, place, help, off) = match &f.what {
            FoundKind::Command(c) => (
                Id::of(("found", c.id)),
                self.chosen.key(c),
                place_of(c).unwrap_or_default(),
                c.help,
                (c.refuses)(&self.now),
            ),
            FoundKind::Node { kind, ready } => (
                Id::of(("found node", &*kind.id)),
                "",
                format!("Node, {}{}", kind.group, if *ready { "" } else { ", not here yet" }),
                "",
                (!ready).then_some(""),
            ),
            FoundKind::Asset(of) => (
                Id::of(("found node", &**of)),
                "",
                "Asset of this scene".into(),
                "",
                None,
            ),
            FoundKind::Later(why) => (
                Id::of(("found later", &*f.name)),
                "",
                "Tool, not here yet".into(),
                "",
                Some(*why),
            ),
            FoundKind::Preference(p) => (
                Id::of(("found preference", &*p.setting.id)),
                "",
                format!("Preferences > {}", p.part),
                &*p.setting.help,
                None,
            ),
            FoundKind::Brush(kit, name) => (
                Id::of(("found brush", &*f.name, &**name)),
                "",
                match kit {
                    Kit::Sculpt => "Brush for sculpting",
                    Kit::Paint => "Brush for painting",
                }
                .into(),
                "",
                None,
            ),
            FoundKind::Object(o) => (Id::of(("found object", &**o)), "", "Object".into(), "Picks it", None),
            FoundKind::Setting(s) => (
                Id::of(("found setting", &**s)),
                "",
                "Setting of what is picked".into(),
                "",
                None,
            ),
        };
        let touch = ui.touch(me, r);
        if lit || touch.hover {
            ui.fill(r, t::ROW_PICKED, t::RADIUS);
        }
        let color = if off.is_some() { t::TEXT_OFF } else { t::TEXT };
        let mut line = r.shrink(8.0, 0.0);
        let w = ui.width(key, Face::Plain, t::SMALL);
        ui.label(line.cut_right(w), key, Face::Plain, t::SMALL, t::TEXT_FAINT);
        line.cut_right(12.0);
        let w = ui.label(line, &f.name, Face::Plain, t::BODY, color);
        line.left(w + 10.0);
        let w = ui.label(line, &place, Face::Plain, t::SMALL, t::TEXT_FAINT);
        line.left(w + 10.0);
        ui.label(line, off.unwrap_or(help), Face::Plain, t::SMALL, t::TEXT_OFF);
        ui.say(me, Role::MenuItem, &f.name, r, |n| n.set_value(place));
        touch.clicked
    }

    /// Adds a node of this type. In the node editor it is just that. Elsewhere a step goes on the object that is picked, and what
    /// makes a shape becomes an object.
    pub fn add_type(&mut self, of: &Name, in_nodes: bool) {
        self.look.preferences = false;
        let how = if in_nodes { Adding::Loose } else { adding(&self.now, of) };
        let kind = ("type", Value::Text(of.clone()));
        // what is loose goes where the person looks, also inside a group
        let group = ("group", self.group_shown());
        let active = || self.now.active.clone().map_or(Value::Null, Value::Text);
        match (how, zone_of(of)) {
            (Adding::Step, Some((zone, _))) => self
                .desk
                .run("create_zone", [("kind", zone.into()), ("object", active())]),
            (_, Some((zone, _))) => self.desk.run("create_zone", [("kind", zone.into()), group]),
            (Adding::Step, None) => self.desk.run("add_step", [kind, ("object", active())]),
            (Adding::Object, None) => self.desk.run("add_object", [kind]),
            (Adding::Loose, None) => self.desk.run("add_node", [kind, group]),
        }
        if how == Adding::Loose && !in_nodes {
            let scene = &self.now.scene;
            let name = scene.kind_of(of).map_or(of, |k| &k.name);
            self.desk.note(&format!(
                "{name} is in the Node Editor, and wired to nothing yet. To put a step on an object, pick the object first"
            ));
        }
    }

    fn take_found(&mut self, ui: &mut Ui, f: &Found) {
        match &f.what {
            FoundKind::Command(c) => {
                let recent = PreferenceChange::Set(Kept::Recent, c.id.into(), Some(true.into()));
                self.desk.prefer([recent]);
                match (c.refuses)(&self.now) {
                    Some(why) => self.desk.tell(&format!("{}: {why}", plain_name(c)), true),
                    None if c.id == "create_zone" => {
                        self.look.preferences = false;
                        self.zone_form(self.search_in_nodes);
                    }
                    None => self.go(ui, c.id),
                }
            }
            FoundKind::Node { ready: false, .. } => {
                let text = format!("{}: this type of node is not here yet", f.name);
                self.desk.tell(&text, true);
            }
            FoundKind::Node { kind, .. } => {
                self.add_type(&kind.id, self.search_in_nodes);
            }
            FoundKind::Asset(of) => self.add_type(of, self.search_in_nodes),
            FoundKind::Later(why) => self.desk.tell(&format!("{} is not here yet. {why}", f.name), true),
            FoundKind::Brush(kit, name) => {
                self.look.preferences = false;
                let takes = match kit {
                    Kit::Sculpt => "sculpt_brush",
                    Kit::Paint => "paint_brush",
                };
                self.does(takes, [("name", Value::Text(name.clone()))]);
            }
            FoundKind::Preference(p) => self.page_for(ui, &p.setting.name),
            FoundKind::Object(object) => {
                self.look.preferences = false;
                self.select(std::slice::from_ref(object), "new");
            }
            FoundKind::Setting(name) => {
                self.look.preferences = false;
                self.find_setting(name);
            }
        }
        ui.again(0.0);
    }
}
