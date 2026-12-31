// SPDX-License-Identifier: GPL-3.0-or-later
//! The bars around the view. Everything in them comes from the list of tools.

use std::time::Duration;

use orrastra_core::{Command, Look, Panel, Run, Shading, Ways, Workspace, command, commands};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Face, Id, Item, Rect, Ui, rect, theme as t};

use crate::Inside;

/// The icon file for a name in the list of tools.
fn icon(name: &str) -> &'static str {
    match name {
        "cube" => "mesh_cube",
        "cylinder" => "mesh_cylinder",
        "sphere" => "mesh_uvsphere",
        "cone" => "mesh_cone",
        "torus" => "mesh_torus",
        "capsule" => "mesh_capsule",
        "move" => "empty_arrows",
        "rotate" => "con_rotlike",
        "scale" => "con_sizelike",
        "cut" => "select_subtract",
        "join" => "select_extend",
        _ => "info",
    }
}

/// Whether what this command turns on is on.
fn is_on(look: &Look, id: &str) -> Option<bool> {
    Some(match id {
        "toggle_sidebar" => look.sidebar,
        "toggle_tools" => look.tools,
        "toggle_nodes" => look.panel == Some(Panel::Nodes),
        "toggle_python" => look.panel == Some(Panel::Python),
        "toggle_addons" => look.panel == Some(Panel::Addons),
        "toggle_script_names" => look.script_names,
        "toggle_meter" => look.meter,
        _ => return is_on_in_view(look, id),
    })
}

fn is_on_in_view(look: &Look, id: &str) -> Option<bool> {
    let (view, hand) = (look.view(), &look.navigation);
    let many = || look.views.iter().filter(|v| v.panel == view.panel).count();
    Some(match id {
        "toggle_grid" => view.grid,
        "toggle_axes" => view.axes,
        "toggle_overlays" => view.overlays,
        "toggle_origins" => view.origins,
        "toggle_names" => view.names,
        "toggle_counts" => view.counts,
        "toggle_xray" => view.xray,
        "show_shapes" => view.shows.shapes,
        "show_empties" => view.shows.empties,
        "pick_shapes" => view.picks.shapes,
        "pick_empties" => view.picks.empties,
        "view_flat" => !view.camera.flat,
        "view_alone" => view.alone.is_some(),
        "view_through" => view.through.is_some(),
        "view_moves_object" => view.through.as_ref().is_some_and(|t| t.moves),
        "view_follow" => view.follows.is_some(),
        "lock_turning" => view.locked,
        "one_view" => many() == 1,
        "two_views" => many() == 2,
        "four_views" => many() == 4,
        "shade_solid" => view.shading == Shading::Solid,
        "shade_color" => view.shading == Shading::Color,
        "ways_blender" => hand.ways == Ways::Blender,
        "ways_maya" => hand.ways == Ways::Maya,
        "ways_max" => hand.ways == Ways::Max,
        "ways_houdini" => hand.ways == Ways::Houdini,
        "turn_about_picked" => hand.about_picked,
        "turn_as_ball" => hand.ball,
        "zoom_to_mouse" => hand.zoom_to_mouse,
        "glide" => hand.glides,
        "digits_are_pad" => hand.digits,
        "two_fingers_turn" => hand.touchpad,
        _ => return None,
    })
}

impl Inside {
    /// The name, its keys, and what it does.
    fn tip_of(&self, c: &Command) -> String {
        let keys = c.keys.first().map_or(String::new(), |k| format!("   {k}"));
        format!("{}{keys}\n{}", c.name.trim_end_matches("..."), self.help_of(c))
    }

    /// What it does, whose it is, and what scripts call it when the person wants to know that.
    fn help_of(&self, c: &Command) -> String {
        let mut help = c.help.to_owned();
        if let Run::Addon(id) = c.run {
            help += &format!("\nFrom the add-on {}", self.desk.addons().name(id));
        }
        if self.look.script_names {
            help += &format!("\napp.{}()", c.id);
        }
        help
    }

    /// What there is to do with the button of a command.
    fn ask_about(&mut self, ui: &mut Ui, c: &'static Command, r: Rect) {
        self.asked = Some(c);
        ui.open(Id::of("about command"), r);
    }

    /// The menu [`Inside::ask_about`] opened.
    pub fn about_command(&mut self, ui: &mut Ui) {
        let id = Id::of("about command");
        let Some(c) = self.asked else { return };
        let items = ["Copy as Script", "Copy Name", "What It Does"].map(|text| Item {
            text,
            ..Item::default()
        });
        match ui.menu(id, &items) {
            Some(0) => {
                let mut args = c.fill(&Default::default()).unwrap_or_default().0;
                // the numbers of the last time say more than none
                if let Some(last) = self.now.last.as_ref().filter(|l| l.command.id == c.id) {
                    args = last.args.0.clone();
                }
                ui.asks.copy = Some(orrastra_core::line(c, &args));
            }
            Some(1) => ui.asks.copy = Some(c.id.into()),
            Some(_) => {
                self.look.panel = Some(Panel::Python);
                self.show_help(c.id);
            }
            None => {}
        }
        if !ui.is_open(id) {
            self.asked = None;
        }
    }

    /// A row of menus. Once one is open, going to another opens that.
    pub fn menus(&mut self, ui: &mut Ui, bar: &mut Rect, names: &[&'static str]) {
        let id = |name: &str| Id::of(("menu", name));
        let open = names.iter().any(|n| ui.is_open(id(n)));
        for name in names {
            let me = id(name);
            let r = bar.left(ui.width(name, Face::Plain, t::BODY) + 22.0);
            let touch = ui.press(me, r);
            let over = open && ui.moved() != [0.0; 2] && ui.mouse().is_some_and(|m| r.has(m));
            if touch.pressed || touch.clicked && !open || over && !ui.is_open(me) {
                ui.open(me, r);
            }
            if touch.hover || ui.is_open(me) {
                ui.fill(r.shrink(1.0, 8.0), t::BUTTON, t::RADIUS);
            }
            ui.centered(r, name, Face::Plain, t::BODY, t::TEXT);
            ui.say(me, Role::MenuItem, name, r, |n| {
                n.add_action(orrastra_ui::accesskit::Action::Click);
                n.set_has_popup(orrastra_ui::accesskit::HasPopup::Menu);
            });
            if ui.is_open(me) {
                let all = self.menu_of(name);
                let mut last = None;
                let texts: Vec<String> = all.iter().map(|c| self.said(c)).collect();
                let helps: Vec<String> = all.iter().map(|c| self.help_of(c)).collect();
                let items: Vec<Item> = all
                    .iter()
                    .zip(texts.iter().zip(&helps))
                    .map(|(c, (text, help))| Item {
                        text,
                        help,
                        keys: c.keys.first().copied().unwrap_or_default(),
                        icon: c.icon.map(icon),
                        off: (c.refuses)(&self.now),
                        on: is_on(&self.look, c.id),
                        line: last
                            .replace(c.menu.map(|m| m.1))
                            .is_some_and(|l| l != c.menu.map(|m| m.1)),
                    })
                    .collect();
                match (ui.menu(me, &items), ui.asked_of(me)) {
                    (Some(i), _) => self.go(ui, all[i].id),
                    (_, Some(i)) => self.ask_about(ui, all[i], r),
                    _ => {}
                }
            }
        }
    }

    /// A command as a menu names it: with what it would do now.
    fn said(&self, c: &Command) -> String {
        let what = match c.id {
            "undo" => &self.now.undo,
            "redo" => &self.now.redo,
            "repeat_last" => &self.now.repeat,
            _ => &None,
        };
        what.as_ref()
            .map_or(c.name.into(), |what| format!("{}: {what}", c.name))
    }

    /// The button of a command, with this icon.
    pub fn tool_button(&mut self, ui: &mut Ui, r: Rect, id: &'static str, icon: &str) {
        let Some(c) = command(id) else { return };
        let on = is_on(&self.look, id).unwrap_or(false);
        if ui.tool(
            Id::of(("tool", id, [r.x as i32, r.y as i32])),
            r,
            icon,
            &self.tip_of(c),
            on,
            (c.refuses)(&self.now),
        ) {
            self.go(ui, id);
        }
        if ui.over(r) && ui.pressed(Button::Right) {
            self.ask_about(ui, c, r);
        }
    }

    pub fn top_bar(&mut self, ui: &mut Ui, bar: Rect) {
        ui.fill(bar, t::HEADER, t::PANEL_RADIUS);
        let mut left = bar.shrink(6.0, 0.0);
        self.menus(ui, &mut left, &["File", "Edit", "Script", "Window"]);
        left.left(10.0);
        // the workspaces are in the middle, and stay there however long the name is
        const TAB: f32 = 96.0;
        let mut middle = bar.center(3.0 * TAB, bar.h);
        middle.x = middle.x.max(left.x);
        left.w = (middle.x - left.x).max(0.0);
        if left.w > 110.0 {
            let mark = left.cut_right(90.0);
            let w = ui.label(left, &self.now.name(), Face::Strong, t::BODY, t::TEXT);
            let (color, state) = if self.now.changed() {
                (t::WARNING, "not saved")
            } else {
                (t::GOOD, "saved")
            };
            let mut mark = rect(left.x + w + 8.0, mark.y, 82.0, mark.h);
            ui.fill(mark.left(8.0).center(8.0, 8.0), color, 1.0);
            mark.left(6.0);
            ui.label(mark, state, Face::Plain, t::SMALL, t::TEXT_FAINT);
        }

        let mut right = bar.shrink(6.0, 0.0);
        for (id, icon) in [("search", "viewzoom"), ("redo", "loop_forwards"), ("undo", "loop_back")] {
            let r = right.cut_right(36.0).center(32.0, 32.0);
            self.tool_button(ui, r, id, icon);
        }

        let tabs = [
            ("go_layout", Workspace::Layout),
            ("go_modeling", Workspace::Modeling),
            ("go_shading", Workspace::Shading),
        ];
        for (id, workspace) in tabs {
            let Some(c) = command(id) else { continue };
            let r = middle.left(TAB).center(TAB - 4.0, 32.0);
            let on = self.look.workspace == workspace;
            let me = Id::of(id);
            let touch = ui.press(me, r);
            if on {
                ui.framed(r, t::LATCH, t::AMBER, t::RADIUS);
            } else if touch.hover {
                ui.fill(r, t::BUTTON, t::RADIUS);
            }
            ui.centered(r, c.name, Face::Plain, t::BODY, t::TEXT);
            ui.say(me, Role::Tab, c.name, r, |n| {
                n.add_action(orrastra_ui::accesskit::Action::Click);
                n.set_selected(on);
            });
            if touch.clicked {
                self.go(ui, id);
            }
        }
    }

    pub fn tool_column(&mut self, ui: &mut Ui, column: Rect) {
        let tools: Vec<_> = commands().iter().filter_map(|c| Some((*c, c.icon?))).collect();
        let height = tools.len() as f32 * 38.0 + 5.0;
        let column = rect(column.x, column.y, column.w, (height + 8.0).min(column.h));
        ui.fill(column, t::PANEL, t::PANEL_RADIUS);
        let area = column.shrink(4.0, 4.0);
        // what works on something first, then what makes something new
        let (work, make): (Vec<_>, Vec<_>) = tools
            .into_iter()
            .partition(|(c, _)| c.menu.is_none_or(|m| m.0 != "Add"));
        ui.scroll(Id::of("tools"), area, height, |ui, top| {
            let mut rest = rect(area.x, top, area.w, height);
            for (c, name) in work {
                self.tool_button(ui, rest.top(38.0).center(36.0, 36.0), c.id, icon(name));
            }
            let line = rest.top(5.0);
            ui.fill(rect(line.x + 4.0, line.y + 2.0, line.w - 8.0, 1.0), t::EDGE, 0.0);
            for (c, name) in make {
                self.tool_button(ui, rest.top(38.0).center(36.0, 36.0), c.id, icon(name));
            }
        });
    }

    pub fn bottom_bar(&mut self, ui: &mut Ui, bar: Rect) {
        ui.fill(bar, t::HEADER, t::PANEL_RADIUS);
        let mut left = bar.shrink(6.0, 0.0);
        for (id, icon) in [
            ("toggle_nodes", "nodetree"),
            ("toggle_python", "console"),
            ("toggle_meter", "time"),
        ] {
            let r = left.left(38.0).center(34.0, 34.0);
            self.tool_button(ui, r, id, icon);
        }
        left.left(8.0);
        // what takes longer than a moment, with a way to stop it
        let jobs = self.desk.jobs().oldest(3);
        let shown = jobs.iter().filter(|j| j.since() > Duration::from_millis(300));
        let mut busy = false;
        for (i, job) in shown.enumerate() {
            busy = true;
            let much = job.progress().map(|p| format!("  {:.0} %", (p * 100.0).floor()));
            let much = much.unwrap_or_default();
            let text = format!("{}{much}  {:.0} s", job.name, job.since().as_secs_f32());
            let w = ui.width(&text, Face::Plain, t::SMALL) + 20.0;
            let r = left.left(w);
            ui.fill(rect(r.x, r.middle()[1] - 4.0, 8.0, 8.0), t::WARNING, 4.0);
            ui.label(
                rect(r.x + 13.0, r.y, r.w, r.h),
                &text,
                Face::Plain,
                t::SMALL,
                t::TEXT_SOFT,
            );
            if !job.must
                && ui.tool(
                    Id::of(("stop", i)),
                    left.left(28.0).center(26.0, 26.0),
                    "cancel",
                    "Stop this",
                    false,
                    None,
                )
            {
                job.stop();
            }
            left.left(10.0);
        }
        let script = self.desk.python().running().map(|r| (None, r));
        let addons = self.desk.addons().running().into_iter().map(|(id, r)| (Some(id), r));
        for (addon, run) in script.into_iter().chain(addons) {
            busy = true;
            let much = match run.progress {
                Some([at, of]) if of > 0.0 => format!("  {:.0} %", (at / of * 100.0).clamp(0.0, 100.0).floor()),
                _ => String::new(),
            };
            let text = format!(
                "{}{much}  {:.0} s  {}",
                run.name,
                run.since.elapsed().as_secs_f32(),
                run.text
            );
            let w = (ui.width(text.trim(), Face::Plain, t::SMALL) + 20.0).min(360.0);
            let r = left.left(w);
            ui.fill(rect(r.x, r.middle()[1] - 4.0, 8.0, 8.0), t::CYAN, 4.0);
            let words = rect(r.x + 13.0, r.y, r.w - 13.0, r.h);
            ui.label(words, text.trim(), Face::Plain, t::SMALL, t::TEXT_SOFT);
            let me = Id::of(("stop script", &addon));
            let tip = format!("Stop {}", run.name);
            if ui.tool(me, left.left(28.0).center(26.0, 26.0), "cancel", &tip, false, None) {
                match addon {
                    Some(id) => self.desk.addons().stop(&id),
                    None => self.go(ui, "stop_script"),
                }
            }
            left.left(10.0);
        }
        if busy || !jobs.is_empty() {
            ui.again(0.25);
        }

        let mut right = bar.shrink(12.0, 0.0);
        let count = |n: usize, what: &str| format!("{} {what}{}", grouped(n), if n == 1 { "" } else { "s" });
        let mut said = format!(
            "{}   {}",
            count(self.reading.objects, "object"),
            count(self.now.scene.nodes().len(), "node")
        );
        if !self.now.picked.is_empty() {
            said = format!("{} picked   {said}", grouped(self.now.picked.len()));
        }
        let w = ui.width(&said, Face::Mono, t::SMALL);
        ui.label(right.cut_right(w), &said, Face::Mono, t::SMALL, t::TEXT_FAINT);
        if self.look.meter {
            right.cut_right(24.0);
            let s = self.speeds;
            let (slow, what) = self.desk.slowest();
            let text = format!(
                "stop {:.0} ms   picture gap {:.0} ms   hand to picture {:.0} ms   slowest tool {:.1} ms {what}",
                ms(s.stop),
                ms(s.gap),
                ms(s.lag),
                ms(slow)
            );
            let w = ui.width(&text, Face::Mono, t::SMALL).min(right.w - 100.0);
            ui.label(right.cut_right(w), &text, Face::Mono, t::SMALL, t::CYAN);
            ui.again(0.5);
        }
    }

    /// The newest message, for a while, at the bottom of the view.
    pub fn messages(&mut self, ui: &mut Ui, view: Rect) {
        let Some(notice) = self.desk.notice() else { return };
        let stays = if notice.bad { 8.0 } else { 3.0 };
        let left = stays - notice.at.elapsed().as_secs_f64();
        if left <= 0.0 {
            return;
        }
        ui.again(left);
        let w = (ui.width(&notice.text, Face::Plain, t::BODY) + 44.0).min(view.w - 24.0);
        let r = rect(view.x + (view.w - w) / 2.0, view.bottom() - 50.0, w, 36.0);
        ui.framed(r, t::PANEL, t::EDGE, t::PANEL_RADIUS);
        let mut inner = r.shrink(10.0, 0.0);
        let (icon, color) = if notice.bad {
            ("error", t::WARNING)
        } else {
            ("checkmark", t::GOOD)
        };
        ui.icon(inner.left(24.0), icon, 16.0, color);
        ui.label(inner, &notice.text, Face::Plain, t::BODY, t::TEXT);
        ui.say(Id::of("message"), Role::Alert, &notice.text, r, |_| {});
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// 5,832
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
