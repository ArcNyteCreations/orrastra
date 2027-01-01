// SPDX-License-Identifier: GPL-3.0-or-later
//! The step list: what the shape of the active object is made of, first to last, and what can be done with each step. The steps are
//! nodes, so what is picked here is picked in the node editor too, and the settings show it.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use orrastra_core::{Ask, Command, Editor, SHAPE, StepRow, Steps, command};
use orrastra_field::Kinds;
use orrastra_scene::{Kind, Name, Node, Scene, Units, Value};
use orrastra_ui::accesskit::{Action, Role, Toggled};
use orrastra_ui::{Button, Face, Id, Rect, TextField, Touch, Typed, Ui, rect, theme as t};

use crate::list::mouse_at;
use crate::nodes::shade;
use crate::picking::Spot;
use crate::side::{choice_name, exact, shown_unit};
use crate::{Inside, Worked, names, version_of};

const LIST: &str = "step list";
const MENU: &str = "step menu";
const INWARD: f32 = 14.0; // how far a row is moved in for what it goes into

/// Rows that are dragged: they come after `after` when let go of, or can't, and why.
struct Carry {
    steps: Vec<Name>,
    what: String,
    after: Option<(Name, Option<String>)>,
}

/// What one step list remembers.
#[derive(Default)]
pub(crate) struct StepList {
    search: String,
    closed: HashSet<Name>,
    renaming: Option<Name>,
    /// Where the keys are, and where a run of rows begins, for Shift.
    at: Option<Name>,
    from: Option<Name>,
    held: Option<Name>,
    carry: Option<Carry>,
    /// Steps are switched by going over their eyes: to this, and those that were met.
    sweep: Option<(bool, HashSet<Name>)>,
    /// The step last gone to because the view said so.
    went: Option<Name>,
}

/// The steps of the active object, for all lists.
#[derive(Default)]
pub(crate) struct Made {
    worked: Worked<Steps>,
    /// One of them is picked, and not the last: the settings are the object's, with this step first.
    is_step: bool,
    /// The step that made what was clicked on in the view, and one that is being found.
    hit: Option<Name>,
    finds: Option<Receiver<Option<Name>>>,
}

impl Inside {
    /// The end of what the list shows: the shape of the active object, else a node that is picked by itself.
    fn last_step(&self) -> Option<Name> {
        let object = self.now.active.as_ref().and_then(|a| self.now.scene.objects().get(a));
        object.map_or_else(|| self.now.nodes.last().cloned(), |o| o.node().cloned())
    }

    /// Works out the steps anew when something changed, while a list is on screen.
    pub(crate) fn keep_steps(&mut self) {
        if self.panels_of(Editor::Steps).is_empty() {
            self.made.is_step = false;
            return;
        }
        let (scene, last) = (self.now.scene.clone(), self.last_step());
        let version = (self.now.version, version_of(&last), 0);
        let done = self.made.worked.is_done(version);
        let steps = move |_: &Steps, _: &Arc<_>| Ok(last.map_or_else(Steps::default, |last| Steps::of(&scene, &last)));
        self.made.worked.keep_up(&self.desk, "Step list", version, steps);
        // until it is known the settings stay as they are
        if done {
            let steps = self.made.worked.get();
            self.made.is_step = self.now.nodes.last().is_some_and(|n| steps.has(n));
        }
        if let Some(finds) = self.made.finds.take() {
            match finds.try_recv() {
                Ok(hit) => self.made.hit = hit,
                Err(std::sync::mpsc::TryRecvError::Empty) => self.made.finds = Some(finds),
                Err(_) => {}
            }
        }
    }

    /// Whether the node picked last is a step of the active object.
    pub(crate) fn is_at_step(&self) -> bool {
        self.made.is_step
    }

    /// Finds the step that made what was clicked on, if a list is there to show it.
    pub(crate) fn find_step(&mut self, spot: &Spot, object: &Name) {
        if self.panels_of(Editor::Steps).is_empty() {
            return;
        }
        let spot = spot.only_on(
            object,
            Kinds {
                points: false,
                edges: false,
                faces: true,
            },
        );
        let made = self.work_out(move |_| {
            let found = spot.handles(spot.kinds.expect("they were just given"));
            let anchor = found.first().and_then(|f| f.grip.as_ref()).map(|g| &g.anchor);
            Ok(anchor.map(|a| Name::from(&*a.handle.of[a.on].by)))
        });
        self.made.finds = Some(made);
    }

    /// The step that made what the hand is at in the view.
    fn step_in_view(&self) -> Option<Name> {
        let part = self.now.parts.last().filter(|_| self.look.tool == Some(SHAPE));
        part.map_or_else(|| self.made.hit.clone(), |a| Some((&*a.handle.of[a.on].by).into()))
    }

    pub fn step_list(&mut self, ui: &mut Ui, list: Rect) {
        ui.fill(list, t::PANEL, t::PANEL_RADIUS);
        let mut rest = list;
        let head = rest.top(40.0).shrink(6.0, 6.0);
        rest.cut_bottom(4.0);
        let made = self.made.worked.get();
        let scene = self.now.scene.clone();
        self.steps_head(ui, head, &made);
        let search = self.steps.search.to_lowercase();
        let fits = |r: &&StepRow| {
            let kind = || scene.nodes().get(&r.id).and_then(|n| scene.kind(n));
            let named = || kind().is_some_and(|k| k.name.to_lowercase().contains(&search));
            scene.nodes().get(&r.id).is_some()
                && (search.is_empty() || scene.title(&r.id).to_lowercase().contains(&search) || named())
        };
        // what goes into a closed row is not shown; a search finds it all the same
        let mut under: Option<usize> = None;
        let is_open = |r: &&StepRow| {
            if under.is_some_and(|depth| r.depth > depth) && search.is_empty() {
                return false;
            }
            under = self.steps.closed.contains(&r.id).then_some(r.depth);
            true
        };
        let rows: Vec<StepRow> = made.rows.iter().filter(fits).filter(is_open).cloned().collect();
        self.step_keys(ui, &rows);
        let to = self.step_in_view().filter(|id| made.has(id));
        if to != self.steps.went {
            let row = rows.iter().position(|r| Some(&r.id) == to.as_ref());
            if let Some(i) = row {
                scroll_to_step(ui, rest, i);
            }
            self.steps.went = to;
        }
        let label = format!("Steps, {}", made.rows.len());
        ui.group(Id::of("steps group"), Role::Tree, &label, rest, |ui| {
            if rows.is_empty() {
                let text = match () {
                    () if !self.steps.search.is_empty() => "No step fits",
                    () if self.last_step().is_none() => "Pick something to see its steps",
                    () => "",
                };
                ui.centered(rest, text, Face::Plain, t::BODY, t::TEXT_OFF);
            }
            ui.scroll(Id::of(LIST), rest, rows.len() as f32 * t::ROW, |ui, top| {
                let seen = ui.clipped();
                let first = ((seen.y - top) / t::ROW).max(0.0) as usize;
                let last = ((seen.bottom() - top) / t::ROW).max(0.0) as usize + 1;
                for (i, row) in rows.iter().enumerate().take(last).skip(first) {
                    let r = rect(rest.x + 4.0, top + i as f32 * t::ROW, rest.w - 14.0, t::ROW);
                    self.step_row(ui, r, row, &rows);
                }
                self.carry_steps(ui, rest, top, &rows, &made);
            });
        });
        if !ui.held(Button::Left) {
            (self.steps.held, self.steps.sweep) = (None, None);
        }
        let menu: [&[&str]; 4] = [
            &["rename_nodes", "mute_nodes"],
            &["duplicate_steps", "copy_steps"],
            &["comment_nodes"],
            &["delete_steps"],
        ];
        let all: Vec<Vec<&'static Command>> = menu.map(|ids| ids.iter().filter_map(|id| command(id)).collect()).into();
        self.menu_with(ui, Id::of(MENU), &all, true, false);
    }

    fn steps_head(&mut self, ui: &mut Ui, mut head: Rect, made: &Steps) {
        head.left(crate::panels::LEAD - 6.0);
        let r = head.cut_right(30.0).center(28.0, 28.0);
        let none = (made.rows.is_empty()).then_some("Pick something that has a shape");
        if ui.tool(
            Id::of("step add"),
            r,
            "add",
            "Add a Step\nSay what it is to do. It comes after the last one",
            false,
            none,
        ) {
            self.go(ui, "search");
        }
        head.cut_right(2.0);
        let how = TextField {
            label: "Search Steps",
            face: Face::Plain,
            lines: false,
            framed: true,
        };
        match ui.text_field(Id::of("search steps"), head, &self.steps.search, how) {
            Some(Typed::Now(text) | Typed::Done(text) | Typed::Enter(text)) => self.steps.search = text,
            Some(Typed::Back(_)) => self.steps.search.clear(),
            None => {}
        }
    }

    /// Those of these rows that are picked, in their order.
    fn steps_picked(&self, rows: &[StepRow]) -> Vec<Name> {
        let picked = rows.iter().filter(|r| self.nodes_picked.contains(&r.id));
        picked.map(|r| r.id.clone()).collect()
    }

    /// Runs a command on steps of the active object.
    fn do_steps(&self, id: &str, steps: &[Name], more: Option<(&str, Value)>) {
        let object = self.now.active.as_ref().filter(|_| id.ends_with("_steps"));
        let object = object.map(|o| ("object", Value::Text(o.clone())));
        let all = [("nodes", names(steps))].into_iter().chain(object).chain(more);
        self.desk.ask(Ask {
            id: id.into(),
            args: all.map(|(name, value)| (name.into(), value)).collect(),
            drag: None,
        });
    }

    /// Keys mean the list while the mouse is over it or F6 went to it, and nobody types.
    fn step_keys(&mut self, ui: &mut Ui, rows: &[StepRow]) {
        let here = self.here(ui).map(|h| h.0) == self.panel;
        if ui.focus.is_some() || ui.something_open() || self.drag.is_some() || !here || self.look.search {
            return;
        }
        if self.steps.carry.is_some() {
            if ui.key("Escape") {
                (self.steps.carry, self.steps.held) = (None, None);
            }
            return;
        }
        if ui.key("Ctrl+F") {
            ui.focus = Some(Id::of("search steps"));
            ui.again(0.0);
        }
        if !self.steps.search.is_empty() && ui.key("Escape") {
            self.steps.search.clear();
        }
        let picked = self.steps_picked(rows);
        // over this list they mean its steps, never the object
        for (keys, id) in [
            (&["X", "Delete"][..], "delete_steps"),
            (&["Shift+D"], "duplicate_steps"),
            (&["H", "M"], "mute_nodes"),
        ] {
            if keys.iter().any(|k| ui.key(k)) {
                match picked.is_empty() {
                    true => self.desk.tell("No step is picked in this list", true),
                    false => self.do_steps(id, &picked, None),
                }
            }
        }
        if ui.key("F2")
            && let Some(one) = picked.last()
        {
            self.name_step(ui, one);
        }
        for (key, by) in [("Up", -1), ("Down", 1), ("Shift+Up", -1), ("Shift+Down", 1)] {
            if !ui.key(key) {
                continue;
            }
            let at = self.steps.at.as_ref().or(self.now.nodes.last());
            let at = at.and_then(|at| rows.iter().position(|r| r.id == *at));
            let to = at.map_or(Some(0), |at| at.checked_add_signed(by));
            let Some((to, row)) = to.and_then(|to| Some((to, rows.get(to)?))) else {
                continue;
            };
            scroll_to_step(ui, self.steps_area(), to);
            let more = key.starts_with("Shift");
            self.steps.at = Some(row.id.clone());
            if !more {
                self.steps.from = self.steps.at.clone();
            }
            self.select_nodes(std::slice::from_ref(&row.id), if more { "more" } else { "new" });
        }
    }

    fn steps_area(&self) -> Rect {
        let placed = self.placed.get(&self.window).map_or(&[][..], |p| &p.0);
        let mine = placed.iter().find(|(p, _)| Some(p.id) == self.panel);
        mine.map_or(Rect::default(), |(_, r)| {
            rect(r.x, r.y + 40.0, r.w, (r.h - 44.0).max(0.0))
        })
    }

    fn name_step(&mut self, ui: &mut Ui, id: &Name) {
        ui.begin_typing(Id::of(("step", &**id)).and("name"), &self.now.scene.title(id), true);
        self.steps.renaming = Some(id.clone());
        ui.again(0.0);
    }

    fn step_row(&mut self, ui: &mut Ui, r: Rect, row: &StepRow, rows: &[StepRow]) {
        let scene = self.now.scene.clone();
        let Some(node) = scene.nodes().get(&row.id) else { return };
        let me = Id::of(("step", &*row.id));
        let told = self.told.get();
        let wrong = told.wrong.get(&row.id);
        let on = self.nodes_picked.contains(&row.id);
        let is_muted = node.muted();
        let label: Name = scene.title(&row.id).into();

        let mut inner = r;
        let eye = inner.cut_right(26.0);
        inner.left((row.depth.min(12) as f32 * INWARD).min(inner.w * 0.5));
        let fold = inner.left(16.0);
        if row.holds {
            self.fold_step(ui, fold, me.and("fold"), &row.id, &label);
        }
        let area = rect(r.x, r.y, r.w - 26.0, r.h);
        let touch = ui.touch(me, area);
        if on {
            ui.fill(r, t::ROW_PICKED, t::RADIUS);
            let active = self.now.nodes.last() == Some(&row.id);
            ui.fill(rect(r.x, r.y, 3.0, r.h), if active { t::VALUE } else { t::AMBER }, 1.0);
        } else if touch.hover {
            ui.fill(area, t::ROW_HOVER, t::RADIUS);
        }
        // it made what was clicked on in the view
        if self.steps.went.as_ref() == Some(&row.id) {
            ui.framed(r.inside(0.5), t::AMBER.thin(0.08), t::AMBER.thin(0.6), t::RADIUS);
        }
        if !row.first || is_muted {
            self.step_eye(ui, eye, me.and("eye"), row, is_muted, &label);
        }
        let color = match wrong {
            _ if is_muted => t::TEXT_OFF,
            Some((wrong, _)) => shade(wrong),
            None => t::TEXT,
        };
        ui.icon(
            inner.left(20.0),
            icon(node),
            16.0,
            if on && wrong.is_none() { t::AMBER } else { color },
        );
        inner.left(4.0);
        if self.steps.renaming.as_ref() == Some(&row.id) {
            self.rename_step(ui, me.and("name"), inner.shrink(0.0, 1.0), &row.id, &label);
            return;
        }
        if wrong.is_some() {
            ui.icon(inner.cut_right(18.0), "error", 14.0, color);
        }
        let w = ui.label(inner, &label, Face::Plain, t::BODY, color).min(inner.w);
        inner.left(w + 8.0);
        if inner.w > 40.0 {
            let about = about_step(&scene, node, &self.units);
            ui.label(inner, &about, Face::Plain, t::SMALL, t::TEXT_FAINT);
        }
        ui.say(me, Role::TreeItem, &label, r, |n| {
            n.set_selected(on);
            n.set_level(row.depth + 1);
            if self.steps.went.as_ref() == Some(&row.id) {
                n.set_description("It made what was clicked on in the view");
            }
            if row.holds {
                n.set_expanded(!self.steps.closed.contains(&row.id));
            }
            n.add_action(Action::Click);
        });
        if touch.hover {
            let why = wrong.map(|(_, why)| why.clone());
            let why = why.or_else(|| is_muted.then(|| "It is off: what comes before it goes on as it is".into()));
            let kind = scene.kind(node).map(|k| k.name.to_string());
            let note = node.all().text("note").map(|n| n.to_string()).filter(|n| !n.is_empty());
            let kind = kind.filter(|k| **k != *label);
            let text: Vec<String> = [Some(label.to_string()), kind, why, note]
                .into_iter()
                .flatten()
                .collect();
            ui.tip(me, area, text.len() > 1, &text.join("\n"));
        }
        self.step_touched(ui, touch, row, rows);
    }

    fn step_touched(&mut self, ui: &mut Ui, touch: Touch, row: &StepRow, rows: &[StepRow]) {
        let one = std::slice::from_ref(&row.id);
        if touch.pressed && ui.held(Button::Left) {
            self.steps.held = Some(row.id.clone());
        }
        if touch.right {
            if !self.nodes_picked.contains(&row.id) {
                self.steps.at = Some(row.id.clone());
                self.select_nodes(one, "new");
            }
            ui.open(Id::of(MENU), mouse_at(ui));
            return;
        }
        if self.steps.carry.is_some() {
            return;
        }
        let (shift, ctrl) = (ui.input.shift, ui.input.ctrl);
        if touch.double && !shift && !ctrl {
            return self.name_step(ui, &row.id);
        }
        if !touch.clicked {
            return;
        }
        let place = |id: &Option<Name>| id.as_ref().and_then(|id| rows.iter().position(|r| r.id == *id));
        self.steps.at = Some(row.id.clone());
        if shift && let Some((from, to)) = place(&self.steps.from).zip(place(&self.steps.at)) {
            let mut run: Vec<Name> = rows[from.min(to)..=from.max(to)].iter().map(|r| r.id.clone()).collect();
            if to < from {
                run.reverse(); // the last is the active one
            }
            return self.select_nodes(&run, if ctrl { "more" } else { "new" });
        }
        self.steps.from = Some(row.id.clone());
        self.select_nodes(one, if ctrl { "toggle" } else { "new" });
    }

    fn rename_step(&mut self, ui: &mut Ui, me: Id, r: Rect, id: &Name, label: &str) {
        let how = TextField {
            label: "Name",
            face: Face::Plain,
            lines: false,
            framed: true,
        };
        match ui.text_field(me, r, label, how) {
            Some(Typed::Done(text) | Typed::Enter(text)) => {
                self.steps.renaming = None;
                if *text != *label {
                    self.do_steps(
                        "rename_nodes",
                        std::slice::from_ref(id),
                        Some(("label", text.as_str().into())),
                    );
                }
            }
            Some(Typed::Back(_)) => self.steps.renaming = None,
            _ => {}
        }
    }

    fn fold_step(&mut self, ui: &mut Ui, r: Rect, me: Id, id: &Name, label: &str) {
        let touch = ui.touch(me, r);
        let open = !self.steps.closed.contains(id);
        let icon = if open { "tria_down" } else { "tria_right" };
        ui.icon(r, icon, 12.0, if touch.hover { t::VALUE } else { t::TEXT_FAINT });
        ui.tip(me, r, touch.hover, "What goes into this step");
        ui.say(me, Role::Button, &format!("Open or close, {label}"), r, |n| {
            n.add_action(Action::Click)
        });
        if touch.clicked {
            match open {
                true => drop(self.steps.closed.insert(id.clone())),
                false => drop(self.steps.closed.remove(id)),
            }
        }
    }

    /// Switches a step off, or on again. Going on over others with the button held does the same to them.
    fn step_eye(&mut self, ui: &mut Ui, r: Rect, me: Id, row: &StepRow, is_muted: bool, label: &str) {
        let touch = ui.touch(me, r);
        let color = match () {
            () if touch.hover => t::VALUE,
            () if is_muted => t::TEXT_OFF,
            () => t::TEXT_FAINT,
        };
        ui.icon(r, if is_muted { "hide_on" } else { "hide_off" }, 16.0, color);
        let help = "On or off\nOff: the shape goes on as if it were not there. Its settings stay";
        ui.tip(me, r, touch.hover, help);
        ui.say(me, Role::Button, &format!("On, {label}"), r, |n| {
            n.add_action(Action::Click);
            n.set_toggled(if is_muted { Toggled::False } else { Toggled::True });
        });
        let began = touch.pressed && ui.held(Button::Left);
        let aloud = touch.clicked && self.steps.sweep.is_none() && !ui.held(Button::Left);
        if began || aloud {
            self.steps.sweep = Some((!is_muted, HashSet::new()));
        }
        let over =
            began || aloud || ui.held(Button::Left) && ui.mouse().is_some_and(|m| (r.y..r.bottom()).contains(&m[1]));
        let Some((off, met)) = self.steps.sweep.as_mut().filter(|_| over) else {
            return;
        };
        if !met.insert(row.id.clone()) || *off == is_muted {
            return;
        }
        self.do_steps("mute_nodes", std::slice::from_ref(&row.id), None);
    }

    /// Drags the picked steps, or the one under the hand, to another place in their order.
    fn carry_steps(&mut self, ui: &mut Ui, area: Rect, top: f32, rows: &[StepRow], made: &Steps) {
        let Some(mouse) = ui.mouse() else { return };
        let far = (mouse[1] - ui.start[1]).abs() > 5.0;
        if self.steps.carry.is_none()
            && ui.held(Button::Left)
            && far
            && self.steps.renaming.is_none()
            && let Some(held) = self.steps.held.clone()
        {
            let picked = self.steps_picked(rows);
            let steps = if picked.contains(&held) { picked } else { vec![held] };
            let what = match &steps[..] {
                [one] => self.now.scene.title(one),
                all => format!("{} steps", all.len()),
            };
            self.steps.carry = Some(Carry {
                steps,
                what,
                after: None,
            });
        }
        let Some(carry) = &mut self.steps.carry else { return };
        // it comes after the row whose lower edge is nearest, among those it stands with
        let into = |id: &Name| rows.iter().find(|r| r.id == *id).and_then(|r| r.into.clone());
        let mine = carry.steps.first().and_then(into);
        let line = ((mouse[1] - top) / t::ROW).round().max(0.0) as usize;
        let above = rows.iter().take(line).rev().find(|r| r.into == mine);
        let to = above
            .or_else(|| rows.iter().find(|r| r.into == mine))
            .map(|r| r.id.clone());
        if to != carry.after.as_ref().map(|a| a.0.clone()) {
            let why = |after: &Name| made.goes_after(&self.now.scene, &carry.steps, after).err();
            carry.after = to.map(|after| (after.clone(), why(&after).map(|e| e.to_string())));
        }
        if !ui.held(Button::Left) {
            let Some(carry) = self.steps.carry.take() else { return };
            match carry.after {
                Some((_, Some(why))) => self.desk.tell(&why, true),
                Some((after, None)) => self.do_steps("move_steps", &carry.steps, Some(("after", Value::Text(after)))),
                None => {}
            }
            return;
        }
        let Some((after, why)) = &carry.after else { return };
        // under all that goes into the step above
        let at = rows.iter().position(|r| r.id == *after).unwrap_or(0);
        let depth = rows.get(at).map_or(0, |r| r.depth);
        let under = rows[at..].iter().skip(1).take_while(|r| r.depth > depth).count();
        let y = top + (at + under + 1) as f32 * t::ROW - 1.0;
        let x = area.x + 4.0 + depth.min(12) as f32 * INWARD;
        let color = if why.is_some() { t::ERROR } else { t::AMBER };
        ui.fill(rect(x, y, area.right() - 10.0 - x, 2.0), color, 1.0);
        let text = match why {
            Some(why) => why.clone(),
            None => format!("{}: after {}", carry.what, self.now.scene.title(after)),
        };
        let lines = crate::side::fitted(ui, &text, (area.w - 24.0).min(320.0));
        let wide = lines
            .iter()
            .map(|l| ui.width(l, Face::Plain, t::SMALL))
            .fold(0.0, f32::max)
            + 16.0;
        let high = lines.len() as f32 * 16.0 + 8.0;
        let x = (mouse[0] + 14.0).min(area.right() - wide - 4.0).max(area.x + 4.0);
        let y = (mouse[1] + 16.0).min(area.bottom() - high - 2.0);
        let mut said = rect(x, y, wide, high);
        ui.framed(said, t::APP, if why.is_some() { t::ERROR } else { t::EDGE }, t::RADIUS);
        ui.say(Id::of("step goes"), Role::Label, &text, said, |_| {});
        said.top(4.0);
        for line in lines {
            ui.label(said.top(16.0).shrink(8.0, 0.0), &line, Face::Plain, t::SMALL, t::TEXT);
        }
        // on at the edge of the list
        let step = match mouse[1] {
            y if y < area.y + 18.0 => -10.0,
            y if y > area.bottom() - 18.0 => 10.0 + area.h,
            _ => return,
        };
        let to = area.y - top + step;
        ui.scroll_to(Id::of(LIST), area, to, to);
        ui.again(0.016);
    }

    /// What the menu can do that is not a command alone: a name is typed in the row. False for all others.
    pub(crate) fn steps_do(&mut self, ui: &mut Ui, id: &str) -> bool {
        let here = self.panels_of(Editor::Steps).contains(&self.last);
        if id != "rename_nodes" || !here {
            return false;
        }
        let Some(node) = self.now.nodes.last().cloned() else {
            return false;
        };
        self.in_one(ui, Editor::Steps, |all, ui| {
            all.name_step(ui, &node);
            true
        })
    }
}

fn scroll_to_step(ui: &mut Ui, area: Rect, i: usize) {
    let y = i as f32 * t::ROW;
    ui.scroll_to(Id::of(LIST), area, y, y + t::ROW);
}

fn icon(node: &Node) -> &'static str {
    match &*node.kind {
        "field_box" | "mesh_cube" => "mesh_cube",
        "field_sphere" => "mesh_uvsphere",
        "field_cylinder" => "mesh_cylinder",
        "field_cone" => "mesh_cone",
        "field_torus" => "mesh_torus",
        "field_capsule" => "mesh_capsule",
        "field_transform" | "transform_geometry" => "transform",
        "field_boolean" => match node.setting("mode").and_then(Value::text) {
            Some("subtract") => "select_subtract",
            _ => "select_extend",
        },
        "cut" => "select_subtract",
        "field_edge_bevel" => "edgesel",
        _ => "properties",
    }
}

/// The few words that tell a step from others of its kind: how it works and how large it is.
fn about_step(scene: &Scene, node: &Node, units: &Units) -> String {
    let Some(kind) = scene.kind(node) else {
        return "not known here".into();
    };
    let value = |s: &orrastra_scene::Setting| node.setting(&s.id).unwrap_or(&s.default).clone();
    let how = kind.settings.iter().find_map(|s| match &s.kind {
        Kind::Choice(all) if *s.id == *"mode" => Some(choice_name(all, value(s).text()?).replace('_', " ")),
        _ => None,
    });
    const SIZES: [&str; 6] = ["size", "radius", "thickness", "width", "distance", "count"];
    let size = SIZES.iter().find_map(|id| kind.setting(id)).and_then(|s| {
        let unit = shown_unit(units, &s.unit);
        let one = |x: f64| exact(&Value::Real(x), unit);
        let value = value(s);
        if value.number() == Some(0.0) {
            return None;
        }
        match value.numbers::<3>() {
            Some(all) => Some(all.map(one).join(" × ")),
            None => value.number().map(one),
        }
    });
    let named = kind.settings.iter().filter(|s| *s.id != *"from").filter_map(|s| {
        let value = value(s);
        let id = &Name::from(value.text().filter(|t| !t.is_empty())?);
        match s.kind {
            Kind::Object => Some(scene.label(id).to_string()),
            Kind::Collection => Some(scene.collections().get(id)?.label().unwrap_or(id).to_string()),
            _ => None,
        }
    });
    let named: Vec<String> = named.collect();
    let named = (!named.is_empty()).then(|| named.join(", "));
    [named, how, size].into_iter().flatten().collect::<Vec<_>>().join(", ")
}
