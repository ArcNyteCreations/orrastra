// SPDX-License-Identifier: GPL-3.0-or-later
//! The panels on screen: their buttons, borders and corners, and what the hand does with them. Where each is, is in `layout.rs`.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use orrastra_core::{Arrange, Colors, Editor, Preferences, Urgency, command};
use orrastra_scene::{Name, Value, write_whole};
use orrastra_ui::accesskit::{Action, HasPopup, Role};
use orrastra_ui::{Button, Color, Cursor, Face, Id, Item, Quad, Rect, Theme, Ui, rect, theme as t};

use crate::Inside;
use crate::layout::{Border, FULL, GAP, Layout, ONLY, Panel, Side, Spot};
use crate::list::List;
use crate::nodes::Nodes;
use crate::side::SettingsSheet;
use crate::slots::Looked;
use crate::steps::StepList;

/// How much an editor leaves free at the left of its first line, where the panel's button is.
pub const LEAD: f32 = 40.0;
/// A corner this large is taken hold of to split or join.
const CORNER: f32 = 10.0;
/// So long after the last change the layout is written down.
const RESTS: Duration = Duration::from_secs(1);
const SIZES: [f64; 8] = [0.75, 0.85, 1.0, 1.15, 1.3, 1.5, 1.75, 2.0];

/// What an editor remembers in one panel.
#[derive(Default)]
pub struct Kept {
    pub nodes: Nodes,
    list: List,
    sheet: SettingsSheet,
    steps: StepList,
    pin: Option<Pin>,
    pub(crate) looked: Looked,
}

/// What the settings of a panel show, whatever is picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub object: Option<Name>,
    pub node: Option<Name>,
}

/// What the mouse holds of the panels.
pub struct Held {
    window: u32,
    what: Hold,
}

impl Held {
    pub fn window(&self) -> u32 {
        self.window
    }
}

enum Hold {
    /// Which border, where it was, and how far beside its middle the mouse is.
    Border {
        path: u32,
        was: f32,
        beside: f32,
    },
    Corner {
        id: u64,
    },
    Panel {
        id: u64,
        to: Goes,
    },
}

/// Where a panel would go if it were let go of now.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goes {
    Nowhere,
    To(u32, u64, Side),
    /// Into a window of its own, here on the desktop.
    Out([i32; 2]),
}

/// Where the inside of a window is on the desktop, in pixels, and how many of them a point has.
#[derive(Clone, Copy, Debug)]
pub struct Inner {
    pub area: Rect,
    pub scale: f32,
}

/// Remembers the layout from one sitting to the next.
pub struct Keeper {
    file: Option<std::path::PathBuf>,
    /// What is in the file or on its way there, and what was seen last, since when.
    written: Layout,
    seen: Layout,
    since: Instant,
    /// A job holds this until it is over. True: what it was to write is old, so it leaves the file alone.
    writes: Arc<Mutex<bool>>,
    /// How often it changed.
    pub changes: u64,
}

impl Keeper {
    /// Gives the layout of the last sitting, or the usual one and why.
    pub fn open(file: Option<std::path::PathBuf>) -> (Keeper, Layout, Option<String>) {
        let mut trouble = None;
        let layout = file.as_deref().and_then(|file| {
            let text = match std::fs::read_to_string(file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
                text => text.context("it can't be read"),
            };
            match text.and_then(|t| Layout::read(&t)) {
                Ok(layout) => Some(layout),
                Err(e) => {
                    let aside = file.with_extension("old.json");
                    let kept = match std::fs::copy(file, &aside) {
                        Ok(_) => format!(" It is kept as {}", aside.display()),
                        Err(_) => String::new(),
                    };
                    trouble = Some(format!(
                        "The panels are as at first. The saved layout can't be used: {e:#}.{kept}"
                    ));
                    None
                }
            }
        });
        let layout = layout.unwrap_or_default();
        let keeper = Keeper {
            file,
            written: layout.clone(),
            seen: layout.clone(),
            since: Instant::now(),
            writes: Arc::default(),
            changes: 0,
        };
        (keeper, layout, trouble)
    }
}

fn write(file: &std::path::Path, text: &str) -> Result<()> {
    std::fs::create_dir_all(file.parent().context("it has no folder")?)?;
    write_whole(file, &mut text.as_bytes())
}

pub fn title(editor: Editor) -> &'static str {
    match editor {
        Editor::View => "3D View",
        Editor::Objects => "Objects",
        Editor::Settings => "Settings",
        Editor::Steps => "Steps",
        Editor::Layers => "Layers",
        Editor::Nodes => "Node Editor",
        Editor::Python => "Python",
        Editor::Addons => "Add-ons",
        Editor::Ai => "AI",
        Editor::Render => "Render",
    }
}

fn icon(editor: Editor) -> &'static str {
    match editor {
        Editor::View => "view3d",
        Editor::Objects => "outliner",
        Editor::Settings => "properties",
        Editor::Steps => "collapsemenu",
        Editor::Layers => "shading_texture",
        Editor::Nodes => "nodetree",
        Editor::Python => "console",
        Editor::Addons => "add",
        Editor::Ai => "info",
        Editor::Render => "restrict_render_off",
    }
}

/// The panel's button, inside the panel.
fn button(r: Rect) -> Rect {
    rect(r.x + 5.0, r.y + 5.0, 30.0, 28.0)
}

impl Inside {
    /// The panel the keys go to: the one F6 went to, else the one under the mouse.
    pub fn here(&self, ui: &Ui) -> Option<(u64, Editor)> {
        let at = |p: &&(Panel, Rect)| match self.keyed {
            Some(id) => p.0.id == id,
            None => ui.mouse().is_some_and(|m| p.1.has(m)),
        };
        let found = self.placed.get(&self.window)?.0.iter().find(at)?;
        Some((found.0.id, found.0.editor))
    }

    /// Does this in every panel that shows this editor in the window `ui` is of, as if the panel were being drawn.
    pub fn in_each(&mut self, ui: &mut Ui, editor: Editor, mut what: impl FnMut(&mut Inside, &mut Ui, Rect)) {
        let placed = self.placed.get(&self.window).map(|p| p.0.clone()).unwrap_or_default();
        for (panel, r) in placed.into_iter().filter(|p| p.0.editor == editor) {
            self.inside_of(ui, panel.id, |all, ui| what(all, ui, r));
        }
    }

    /// The panels on screen that show this editor, in all windows.
    pub fn panels_of(&self, editor: Editor) -> Vec<u64> {
        let placed = self.placed.values().flat_map(|p| p.0.iter().map(|p| &p.0));
        placed.filter(|p| p.editor == editor).map(|p| p.id).collect()
    }

    /// Does this in one panel that shows this editor: the one being drawn, else the one under the mouse, else the first of the
    /// window. False when there is none, or `what` says so.
    pub fn in_one(&mut self, ui: &mut Ui, editor: Editor, what: impl FnOnce(&mut Inside, &mut Ui) -> bool) -> bool {
        let placed = self.placed.get(&self.window).map(|p| &p.0[..]).unwrap_or_default();
        let mut all = placed.iter().map(|p| &p.0).filter(|p| p.editor == editor);
        let Some(first) = all.next().map(|p| p.id) else {
            return false;
        };
        let is_one = |id: &u64| *id == first || all.clone().any(|p| p.id == *id);
        if self.panel.as_ref().is_some_and(is_one) {
            return what(self, ui);
        }
        let over = self.here(ui).map(|h| h.0).filter(is_one);
        let mut did = false;
        self.inside_of(ui, over.unwrap_or(first), |all, ui| did = what(all, ui));
        did
    }

    /// Something else was picked: every node editor goes there, but the one under the mouse. Those in other windows see to it
    /// themselves.
    pub fn follow_picked(&mut self, over: Option<u64>) {
        let elsewhere: Vec<u64> = self
            .placed
            .iter()
            .filter(|(w, _)| **w != self.window)
            .flat_map(|(_, p)| p.0.iter().map(|p| p.0.id))
            .collect();
        for (id, kept) in self.kept.iter_mut().filter(|(id, _)| !elsewhere.contains(id)) {
            kept.nodes.follow = Some(*id) != over;
        }
    }

    /// Puts what this panel remembers in place while `what` runs.
    fn inside_of(&mut self, ui: &mut Ui, id: u64, what: impl FnOnce(&mut Inside, &mut Ui)) {
        let mut kept = self.kept.remove(&id).unwrap_or_else(|| Kept {
            list: List::like(&self.layout.list),
            ..Kept::default()
        });
        self.exchange(&mut kept);
        let around = self.panel.replace(id);
        ui.ids_of(id, |ui| what(self, ui));
        self.panel = around;
        self.exchange(&mut kept);
        self.kept.insert(id, kept);
    }

    fn exchange(&mut self, kept: &mut Kept) {
        std::mem::swap(&mut self.nodes, &mut kept.nodes);
        std::mem::swap(&mut self.list, &mut kept.list);
        std::mem::swap(&mut self.sheet, &mut kept.sheet);
        std::mem::swap(&mut self.steps, &mut kept.steps);
        std::mem::swap(&mut self.pin, &mut kept.pin);
        std::mem::swap(&mut self.looked, &mut kept.looked);
    }

    /// Draws all panels of this window into `area`.
    pub fn panels(&mut self, ui: &mut Ui, area: Rect) {
        let Some(room) = self.layout.room(self.window) else {
            return;
        };
        let (placed, borders) = room.place(area);
        self.placed.insert(self.window, (placed.clone(), borders.clone()));
        self.views_fit(ui);
        if ui.moved() != [0.0; 2] {
            self.keyed = None;
        }
        if self.holds.is_none()
            && !ui.something_open()
            && let Some((id, _)) = self.here(ui)
        {
            self.last = id;
        }
        self.hold(ui, area, &placed, &borders);
        for (panel, r) in &placed {
            let began = std::time::Instant::now();
            self.inside_of(ui, panel.id, |all, ui| all.panel(ui, panel, *r));
            self.took.push((title(panel.editor), began.elapsed()));
        }
        for border in &borders {
            self.border_menu(ui, border, &placed);
        }
        self.show_held(ui, &placed);
    }

    fn panel(&mut self, ui: &mut Ui, panel: &Panel, r: Rect) {
        let (me, at) = (Id::of("panel"), button(r));
        // before what lies under it, so it gets the mouse
        let touch = ui.touch(me, at);
        ui.stop(me, at);
        let keys = touch.focus && (ui.key("Return") || ui.key("Space"));
        let went = |ui: &Ui| {
            ui.mouse()
                .map_or(0.0, |m| (m[0] - ui.start[0]).hypot(m[1] - ui.start[1]))
        };
        if touch.down && ui.held(Button::Left) && went(ui) > 6.0 && self.holds.is_none() {
            let (window, id) = (self.window, panel.id);
            let what = Hold::Panel { id, to: Goes::Nowhere };
            self.holds = Some(Held { window, what });
        }
        let name = title(panel.editor);
        ui.group(Id::of("inside"), Role::Region, name, r, |ui| {
            ui.within(r, |ui| match panel.editor {
                Editor::View => self.view(ui, panel.id, r),
                Editor::Objects => self.scene_list(ui, r),
                Editor::Settings => self.settings(ui, r),
                Editor::Steps => self.step_list(ui, r, false),
                Editor::Layers => self.step_list(ui, r, true),
                Editor::Nodes => self.node_editor(ui, r),
                Editor::Python => self.python(ui, r),
                Editor::Addons => self.addons(ui, r),
                Editor::Ai => self.ai_panel(ui, r),
                Editor::Render => self.render_panel(ui, r),
            });
            let full = self.layout.room(self.window).is_some_and(|r| r.full.is_some());
            let lit = touch.hover || touch.down || ui.is_open(me);
            let face = |ui: &mut Ui| {
                if lit || full {
                    let edge = if full { t::AMBER } else { t::BUTTON_EDGE };
                    ui.framed(at, if lit { t::BUTTON_HOVER } else { t::BUTTON }, edge, t::RADIUS);
                }
                let mut inner = at;
                ui.icon(inner.left(20.0), icon(panel.editor), 16.0, t::TEXT);
                ui.icon(inner, "tria_down", 10.0, t::TEXT_FAINT);
            };
            match panel.editor {
                Editor::View => ui.over_picture(face),
                _ => face(ui),
            }
            ui.ring(me, at);
            let help = if full {
                match command("maximize_panel").map_or("", |c| self.chosen.key(c)) {
                    "" => "It fills the window. Its menu brings the others back".to_owned(),
                    key => format!("It fills the window. {key} brings the others back"),
                }
            } else {
                "What this panel shows, and where it is\nDrag it to another panel, or out of the window".to_owned()
            };
            ui.tip(me, at, touch.hover, &format!("{name}\n{help}"));
            ui.say(me, Role::Button, &format!("Panel: {name}"), at, |n| {
                n.add_action(Action::Click);
                n.set_has_popup(HasPopup::Menu);
            });
        });
        if (touch.clicked || keys) && self.holds.is_none() {
            self.last = panel.id;
            ui.open(me, at);
        }
        self.command_menu(ui, me, &["Panel"]);
        let around = Quad::plain(ui.px(r.inside(0.5)), Color::NONE).round(ui.at(t::PANEL_RADIUS));
        if self.keyed == Some(panel.id) {
            ui.quad(around.border(t::AMBER, ui.at(2.0)));
        } else if ui.theme == Theme::Contrast {
            ui.quad(around.border(t::EDGE, ui.at(1.0))); // all grounds are black there
        }
    }

    /// What the mouse does to borders and corners. It comes before the panels, whose insides reach to their edges.
    fn hold(&mut self, ui: &mut Ui, area: Rect, placed: &[(Panel, Rect)], borders: &[Border]) {
        if let Some(held) = self.holds.take_if(|h| h.window == self.window) {
            self.go_on(ui, held, area, placed, borders);
            return;
        }
        for (panel, r) in placed.iter().filter(|_| borders.len() + 1 == placed.len()) {
            // the upper left one belongs to the panel's button
            let (x, y) = (r.right() - CORNER, r.bottom() - CORNER);
            for (i, (x, y)) in [(x, r.y), (r.x, y), (x, y)].into_iter().enumerate() {
                let corner = rect(x, y, CORNER, CORNER);
                let touch = ui.touch(Id::of(("corner", panel.id, i)), corner);
                if touch.hover || touch.down {
                    ui.asks.cursor = Cursor::Cross;
                    ui.tip(
                        Id::of(("corner tip", panel.id, i)),
                        corner,
                        touch.hover,
                        "Drag into the panel to split it\nDrag into the next one to take its room",
                    );
                }
                if touch.pressed && ui.held(Button::Left) {
                    let what = Hold::Corner { id: panel.id };
                    self.holds = Some(Held {
                        window: self.window,
                        what,
                    });
                }
            }
        }
        for border in borders {
            let me = Id::of(("border", border.path));
            let touch = ui.touch(me, border.gap);
            if touch.hover {
                ui.asks.cursor = if border.wide { Cursor::Wide } else { Cursor::Tall };
                show_border(ui, border.gap, border.wide);
            }
            if touch.right {
                let [x, y] = ui.mouse().unwrap_or_default();
                self.menu_at = [x, y];
                ui.open(me, rect(x, y, 0.0, 0.0));
            } else if touch.pressed && ui.held(Button::Left) {
                let i = usize::from(!border.wide);
                let was = self.share(border.path).unwrap_or(0.5);
                let middle = border.gap.middle()[i];
                self.holds = Some(Held {
                    window: self.window,
                    what: Hold::Border {
                        path: border.path,
                        was,
                        beside: ui.start[i] - middle,
                    },
                });
            }
        }
    }

    fn share(&mut self, path: u32) -> Option<f32> {
        Some(self.layout.room_mut(self.window)?.area.at(path)?.share)
    }

    fn set_share(&mut self, path: u32, share: f32) {
        let area = self.layout.room_mut(self.window).and_then(|r| r.area.at(path));
        if let Some(two) = area {
            two.share = share;
        }
    }

    fn go_on(&mut self, ui: &mut Ui, mut held: Held, area: Rect, placed: &[(Panel, Rect)], borders: &[Border]) {
        let up = !ui.held(Button::Left);
        let stops = ui.key("Escape") || ui.pressed(Button::Right);
        let mouse = ui.mouse();
        ui.again(0.0);
        match &mut held.what {
            Hold::Border { path, was, beside } => {
                let Some(border) = borders.iter().find(|b| b.path == *path) else {
                    return;
                };
                ui.asks.cursor = if border.wide { Cursor::Wide } else { Cursor::Tall };
                show_border(ui, border.gap, border.wide);
                if stops {
                    self.set_share(*path, *was);
                    return;
                }
                if let Some(m) = mouse {
                    let i = usize::from(!border.wide);
                    let (from, long) = (
                        [border.whole.x, border.whole.y][i],
                        [border.whole.w, border.whole.h][i] - GAP,
                    );
                    let mut at = (m[i] - *beside - from - GAP / 2.0).clamp(border.range[0], border.range[1]);
                    if (at - long / 2.0).abs() < 7.0 && border.range[0] <= long / 2.0 && border.range[1] >= long / 2.0 {
                        at = long / 2.0;
                    }
                    if ui.moved() != [0.0; 2] {
                        self.set_share(*path, at / long.max(1.0));
                    }
                }
                if up {
                    return;
                }
            }
            Hold::Corner { id } => {
                ui.asks.cursor = Cursor::Cross;
                if stops {
                    return;
                }
                if up {
                    match mouse.and_then(|m| corner_does(*id, m, ui.start, placed)) {
                        Some(Corner::Splits(side, share)) => {
                            self.split(*id, side, share);
                        }
                        Some(Corner::Joins(other)) if self.layout.joins(*id, other) => drop(self.layout.close(other)),
                        Some(Corner::Joins(_)) => self.desk.tell(APART, true),
                        None => {}
                    }
                    return;
                }
            }
            Hold::Panel { id, to } => {
                ui.asks.cursor = Cursor::Grab;
                if stops {
                    return;
                }
                *to = mouse.map_or(Goes::Nowhere, |m| self.goes(*id, m, area));
                if up {
                    match *to {
                        Goes::To(_, onto, side) => {
                            if let Err(e) = self.layout.dock(*id, onto, side) {
                                self.desk.tell(&e.to_string(), true);
                            }
                        }
                        Goes::Out(at) => self.take_out(*id, false, Some(at)),
                        Goes::Nowhere => {}
                    }
                    return;
                }
            }
        }
        self.holds = Some(held);
    }

    /// Where a panel goes when the mouse, which is here in this window, lets go of it.
    fn goes(&self, id: u64, mouse: [f32; 2], area: Rect) -> Goes {
        let in_window = |window: u32, at: [f32; 2]| {
            let placed = &self.placed.get(&window)?.0;
            let (panel, r) = placed.iter().find(|(_, r)| r.has(at))?;
            Some(if panel.id == id {
                Goes::Nowhere
            } else {
                Goes::To(window, panel.id, Side::of(*r, at))
            })
        };
        let whole = rect(0.0, 0.0, area.right() + 5.0, area.bottom() + 5.0);
        let Some(mine) = self.inners.get(&self.window) else {
            // The system doesn't say where windows are.
            return in_window(self.window, mouse).unwrap_or(Goes::Nowhere);
        };
        let at = [mine.area.x + mouse[0] * mine.scale, mine.area.y + mouse[1] * mine.scale];
        // the window that was used last lies over the others
        for window in self.order.iter().rev() {
            let Some(inner) = self.inners.get(window).filter(|i| i.area.has(at)) else {
                continue;
            };
            let there = [
                (at[0] - inner.area.x) / inner.scale,
                (at[1] - inner.area.y) / inner.scale,
            ];
            return in_window(*window, there).unwrap_or(Goes::Nowhere);
        }
        if whole.has(mouse) {
            return in_window(self.window, mouse).unwrap_or(Goes::Nowhere);
        }
        // its button stays under the hand
        Goes::Out([(at[0] - 24.0 * mine.scale) as i32, (at[1] - 44.0 * mine.scale) as i32])
    }

    /// Shows what comes of what the mouse holds.
    fn show_held(&mut self, ui: &mut Ui, placed: &[(Panel, Rect)]) {
        let Some(held) = &self.holds else { return };
        let place = |id: u64| placed.iter().find(|p| p.0.id == id).map(|p| p.1);
        let mine = held.window == self.window;
        let mut says = None;
        match &held.what {
            Hold::Border { .. } => {}
            Hold::Corner { id } if mine => {
                let Some(m) = ui.mouse() else { return };
                match corner_does(*id, m, ui.start, placed) {
                    Some(Corner::Splits(side, share)) => {
                        let Some(r) = place(*id) else { return };
                        let wide = matches!(side, Side::Left | Side::Right);
                        let line = if wide {
                            rect(r.x + r.w * (1.0 - share) - 1.0, r.y, 2.0, r.h)
                        } else {
                            rect(r.x, r.y + r.h * (1.0 - share) - 1.0, r.w, 2.0)
                        };
                        ui.fill(line, t::AMBER, 0.0);
                        says = Some("Split");
                    }
                    Some(Corner::Joins(other)) => {
                        let Some(r) = place(other) else { return };
                        let can = self.layout.joins(*id, other);
                        let color = if can { t::AMBER } else { t::ERROR };
                        ui.framed(r, color.thin(0.2), color, t::PANEL_RADIUS);
                        says = Some(if can {
                            "Take its room"
                        } else {
                            "They don't share a whole side"
                        });
                    }
                    None => {}
                }
            }
            Hold::Corner { .. } => {}
            Hold::Panel { id, to } => {
                if let Goes::To(window, onto, side) = to
                    && *window == self.window
                    && let Some(r) = place(*onto)
                {
                    ui.framed(side.part(r), t::AMBER.thin(0.25), t::AMBER, t::PANEL_RADIUS);
                }
                if mine {
                    let only = self.layout.window_of(*id) == Some(0) && self.layout.panels(0).len() < 2;
                    says = Some(match to {
                        Goes::Nowhere => "Drop it on another panel, or outside the window",
                        Goes::To(_, _, Side::Middle) => "Swap",
                        _ if only => ONLY,
                        Goes::To(..) => "Move here",
                        Goes::Out(_) => "New window",
                    });
                }
            }
        }
        if let (Some(says), Some([x, y])) = (says, ui.mouse()) {
            let w = ui.width(says, Face::Plain, t::BODY) + 20.0;
            let [ww, wh] = ui.input.size;
            let r = rect(
                (x + 16.0).min(ww - w).max(0.0),
                (y + 18.0).min(wh - 28.0).max(0.0),
                w,
                28.0,
            );
            ui.framed(r, t::PANEL, t::EDGE, t::RADIUS);
            ui.centered(r, says, Face::Plain, t::BODY, t::TEXT);
        }
    }

    fn border_menu(&mut self, ui: &mut Ui, border: &Border, placed: &[(Panel, Rect)]) {
        let me = Id::of(("border", border.path));
        if !ui.is_open(me) {
            return;
        }
        // the panels at both sides of where it was clicked
        let [x, y] = self.menu_at;
        let near = |by: f32| {
            let at = if border.wide {
                [border.gap.middle()[0] + by, y]
            } else {
                [x, border.gap.middle()[1] + by]
            };
            placed.iter().find(|p| p.1.has(at)).map(|p| p.0.id)
        };
        let (Some(a), Some(b)) = (near(-GAP), near(GAP)) else {
            ui.shut();
            return;
        };
        let (first, second) = if border.wide {
            ("Left", "Right")
        } else {
            ("Upper", "Lower")
        };
        let names = [
            format!("Split the {first} Panel"),
            format!("Split the {second} Panel"),
            "Swap Them".into(),
            format!("Close the {first} Panel"),
            format!("Close the {second} Panel"),
        ];
        let off = (!self.layout.joins(a, b)).then_some(APART);
        let items: Vec<Item> = names
            .iter()
            .enumerate()
            .map(|(i, text)| Item {
                text,
                off: off.filter(|_| i > 2),
                line: i == 2 || i == 3,
                ..Item::default()
            })
            .collect();
        // along the border, so what was one side by side becomes two above each other beside it
        let side = if border.wide { Side::Bottom } else { Side::Right };
        match ui.menu(me, &items) {
            Some(i @ (0 | 1)) => {
                let id = [a, b][i];
                self.split(id, side, 0.5);
            }
            Some(2) => self.layout.swap(a, b),
            Some(i @ (3 | 4)) => drop(self.layout.close([a, b][i - 3])),
            _ => {}
        }
    }

    fn split(&mut self, id: u64, side: Side, share: f32) {
        match self.layout.split(id, side, share) {
            None => self.desk.tell(FULL, true),
            new => self.alike(id, new),
        }
    }

    /// A new panel begins as the one it was split from.
    fn alike(&mut self, old: u64, new: Option<u64>) {
        let Some((kept, new)) = self.kept.get(&old).zip(new) else {
            return;
        };
        let mut views = self.look.views.clone();
        views.retain(|v| v.panel == old);
        views.iter_mut().for_each(|v| v.panel = new);
        self.look.views.extend(views);
        let kept = Kept {
            nodes: kept.nodes.alike(),
            list: List::like(&self.layout.list),
            sheet: SettingsSheet::default(),
            steps: StepList::default(),
            pin: kept.pin.clone(),
            looked: kept.looked.clone(),
        };
        self.kept.insert(new, kept);
    }

    fn take_out(&mut self, id: u64, copy: bool, at: Option<[i32; 2]>) {
        let window = self.layout.window_of(id).unwrap_or(0);
        let placed = self.placed.get(&window).and_then(|p| p.0.iter().find(|p| p.0.id == id));
        let r = placed.map_or(rect(0.0, 0.0, 800.0, 600.0), |p| p.1);
        // beside where the panel is now, when it is not let go of somewhere
        let beside = self
            .inners
            .get(&window)
            .map(|i| [i.area.x + (r.x + 40.0) * i.scale, i.area.y + (r.y + 40.0) * i.scale].map(|x| x as i32));
        let spot = Spot {
            at: at.or(beside),
            size: [r.w.max(420.0), r.h.max(320.0)],
            maximized: false,
        };
        match self.layout.out(id, copy, spot) {
            Some(number) if copy => {
                let new = self.layout.panels(number).first().map(|p| p.id);
                self.alike(id, new);
            }
            Some(_) => {}
            None => self.desk.tell(ONLY, true),
        }
    }

    /// The panels that show a 3D view now, in all windows.
    fn view_panels(&self) -> Vec<u64> {
        let all = self.layout.windows().flat_map(|w| self.layout.panels(w));
        all.filter(|p| p.editor == Editor::View).map(|p| p.id).collect()
    }

    /// The views a scene was saved with come back where they were. Those of panels that are not here, because it was saved on
    /// another PC, go to panels that got none.
    pub fn views_find_panels(&mut self) {
        let has = |look: &orrastra_core::Look, id| look.views.iter().any(|v| v.panel == id);
        let mut free = self.view_panels();
        free.retain(|id| !has(&self.look, *id));
        let mut lost: Vec<u64> = self.look.views.iter().map(|v| v.panel).collect();
        lost.insert(0, self.look.view().panel); // where the person was goes first
        for id in free {
            let Some(from) = lost.iter().copied().find(|id| !self.layout.has(*id)) else {
                return;
            };
            lost.retain(|l| *l != from);
            let views = self.look.views.iter_mut().filter(|v| v.panel == from);
            views.for_each(|v| v.panel = id);
        }
    }

    /// Every panel with a 3D view has one, those of closed panels go, and the person is in one that is seen.
    fn views_fit(&mut self, ui: &Ui) {
        let shown = self.panels_of(Editor::View);
        for id in &shown {
            self.look.views_of(*id);
        }
        self.look.keep_views(|id| self.layout.has(id));
        if shown.contains(&self.look.view().panel) {
            return;
        }
        self.let_go_of_view();
        if let Some(at) = self.look.views.iter().position(|v| shown.contains(&v.panel)) {
            self.look.at = at;
        } else if !self.frames_nodes(ui) {
            (self.look.task, self.look.frame) = (None, None); // not much later, when a view is opened
        }
    }

    /// Does what was asked of the panels since the last picture.
    pub fn arrange(&mut self, ui: &mut Ui) {
        for what in std::mem::take(&mut self.look.arrange) {
            if let Err(e) = self.arrange_one(ui, what) {
                self.desk.tell(&format!("{e:#}"), true);
            }
            ui.again(0.0);
        }
    }

    fn arrange_one(&mut self, ui: &mut Ui, what: Arrange) -> Result<()> {
        // the panel meant may be gone meanwhile
        if self.layout.window_of(self.last).is_none() {
            let shown = self.layout.panels(self.window);
            self.last = shown.first().map_or(0, |p| p.id);
        }
        let (id, window) = (self.last, self.layout.window_of(self.last).unwrap_or(0));
        let all = &mut self.layout;
        match what {
            Arrange::Toggle(Editor::Render) => self.toggle_render()?,
            Arrange::Toggle(editor) => {
                let on = !all.shows(editor);
                anyhow::ensure!(all.show(&[editor], on), ONLY);
            }
            Arrange::Sidebar => {
                let both = [Editor::Objects, Editor::Settings];
                let on = !both.iter().any(|e| all.shows(*e));
                anyhow::ensure!(all.show(&both, on), ONLY);
            }
            Arrange::Become(editor) => all.turn_into(id, editor),
            Arrange::Pin => self.pin(id)?,
            Arrange::Maximize => {
                if let Some(room) = all.room_mut(window) {
                    room.full = if room.full.is_some() { None } else { Some(id) };
                }
            }
            Arrange::Split { wide } => {
                self.split(id, if wide { Side::Right } else { Side::Bottom }, 0.5);
            }
            Arrange::Swap => {
                let shown = all.panels(window);
                let at = shown.iter().position(|p| p.id == id).unwrap_or(0);
                let next = shown[(at + 1) % shown.len()].id;
                anyhow::ensure!(next != id, "There is only this panel");
                all.swap(id, next);
            }
            Arrange::Close => anyhow::ensure!(all.close(id), ONLY),
            Arrange::Out { copy } => self.take_out(id, copy, None),
            Arrange::Next(on) => {
                let placed = self.placed.get(&self.window).map(|p| &p.0[..]).unwrap_or_default();
                if let Some(n) = std::num::NonZero::new(placed.len()) {
                    let at = placed.iter().position(|p| Some(p.0.id) == self.keyed.or(Some(id)));
                    let next = match (self.keyed, at) {
                        (Some(_), Some(at)) => (at + if on { 1 } else { n.get() - 1 }) % n,
                        (_, at) => at.unwrap_or(0),
                    };
                    let id = placed[next].0.id;
                    (self.keyed, self.last) = (Some(id), id);
                    ui.ids_of(id, |ui| ui.give_keys(Id::of("panel")));
                }
            }
            Arrange::Gather => self.gather = true,
            Arrange::Reset => all.reset(),
            Arrange::ResetAll => all.reset_all(),
            Arrange::Go(name) => all.go(name),
            Arrange::Along(on) => all.along(on),
            Arrange::Add(name) => all.add(&name)?,
            Arrange::Rename(name) => all.rename(&name)?,
            Arrange::Shift(right) => all.shift(right),
            Arrange::Delete => all.delete()?,
            Arrange::Size(0) => self.choose("interface_size", 1.0),
            Arrange::Size(by) => {
                let now = self.desk.preferences().number("interface_size");
                let next = if by > 0 {
                    SIZES.iter().find(|s| **s > now + 0.01)
                } else {
                    SIZES.iter().rfind(|s| **s < now - 0.01)
                };
                if let Some(next) = next {
                    self.choose("interface_size", *next);
                }
            }
            Arrange::Colors(colors) => self.choose("colors", colors.name()),
            Arrange::Still => self.choose("reduce_motion", !self.desk.preferences().is("reduce_motion")),
        }
        Ok(())
    }

    fn choose(&self, id: &str, value: impl Into<Value>) {
        self.desk.prefer([Preferences::set(id, value.into())]);
    }

    /// Shows only this setting, in settings that go along with what is picked.
    pub fn find_setting(&mut self, name: &str) {
        self.layout.show(&[Editor::Settings], true);
        let mine = self.layout.panels(self.window);
        let others = self.layout.windows().flat_map(|w| self.layout.panels(w));
        let mut all = mine.into_iter().chain(others).filter(|p| p.editor == Editor::Settings);
        let pinned = |id| self.kept.get(&id).is_some_and(|k| k.pin.is_some());
        if let Some(id) = all.find(|p| !pinned(p.id)).map(|p| p.id) {
            self.kept.entry(id).or_default().sheet.find(name);
        }
    }

    /// The settings of this panel stay with what they show now, and its nodes stay where they are.
    fn pin(&mut self, id: u64) -> Result<()> {
        let editor = self.layout.window_of(id).and_then(|w| {
            let all = self.layout.panels(w);
            all.iter().find(|p| p.id == id).map(|p| p.editor)
        });
        let shown = Pin {
            object: self.now.active.clone(),
            node: self.now.nodes.last().cloned(),
        };
        let kept = self.kept.entry(id).or_default();
        match editor {
            Some(Editor::Nodes) => kept.nodes.pinned = !kept.nodes.pinned,
            Some(Editor::Settings) if kept.pin.is_some() => kept.pin = None,
            Some(Editor::Settings) => {
                anyhow::ensure!(
                    shown.object.is_some() || shown.node.is_some(),
                    "Pick something to pin first"
                );
                kept.pin = Some(shown);
            }
            _ => anyhow::bail!("Only settings and nodes can be pinned"),
        }
        Ok(())
    }

    /// The nodes that settings show: the last picked one, and those pinned.
    pub fn nodes_shown(&self) -> Vec<Name> {
        let pins = self.kept.values().filter_map(|k| k.pin.as_ref()?.node.as_ref());
        self.now.nodes.last().into_iter().chain(pins).cloned().collect()
    }

    /// Settings that are pinned to something that is gone follow what is picked again.
    pub fn look_after_pins(&mut self) {
        let scene = &self.now.scene;
        let mut gone = false;
        for kept in self.kept.values_mut() {
            let there = |p: &Pin| {
                let object = p.object.as_ref().is_none_or(|o| scene.objects().get(o).is_some());
                object && p.node.as_ref().is_none_or(|n| scene.nodes().get(n).is_some())
            };
            gone |= kept.pin.take_if(|p| !there(p)).is_some();
        }
        if gone {
            self.desk.tell(
                "What the settings were pinned to is gone. They follow what is picked again",
                false,
            );
        }
    }

    /// Whether what this command turns on is on. None for one that turns nothing on.
    pub fn is_on(&self, id: &str) -> Option<bool> {
        let of = |editor| Some(self.layout.shows(editor));
        let window = self.layout.window_of(self.last);
        let shown = window.map(|w| self.layout.panels(w)).unwrap_or_default();
        let last = shown.iter().find(|p| p.id == self.last).map(|p| p.editor);
        let here = |editor| Some(last == Some(editor));
        let colors = |colors: Colors| Some(*self.chosen.text("colors") == *colors.name());
        match id {
            "toggle_sidebar" => Some(self.layout.shows(Editor::Objects) || self.layout.shows(Editor::Settings)),
            "toggle_steps" => of(Editor::Steps),
            "toggle_layers" => of(Editor::Layers),
            "toggle_nodes" => of(Editor::Nodes),
            "toggle_python" => of(Editor::Python),
            "toggle_addons" => of(Editor::Addons),
            "toggle_ai" => of(Editor::Ai),
            "toggle_render_window" => Some(!self.panels_of(Editor::Render).is_empty()),
            "panel_view" => here(Editor::View),
            "panel_objects" => here(Editor::Objects),
            "panel_settings" => here(Editor::Settings),
            "panel_steps" => here(Editor::Steps),
            "panel_layers" => here(Editor::Layers),
            "panel_nodes" => here(Editor::Nodes),
            "panel_python" => here(Editor::Python),
            "panel_addons" => here(Editor::Addons),
            "panel_ai" => here(Editor::Ai),
            "panel_render" => here(Editor::Render),
            // Called while the panel is drawn, when what it remembers is in place.
            "panel_pin" => Some(match last {
                Some(Editor::Nodes) => self.nodes.pinned,
                _ => self.pin.is_some(),
            }),
            "maximize_panel" => Some(
                window
                    .and_then(|w| self.layout.room(w))
                    .is_some_and(|r| r.full.is_some()),
            ),
            "theme_dark" => colors(Colors::Dark),
            "theme_light" => colors(Colors::Light),
            "theme_contrast" => colors(Colors::Contrast),
            "theme_system" => colors(Colors::System),
            "toggle_still" => Some(self.look.still),
            "go_layout" | "go_modeling" | "go_shading" => {
                let name = orrastra_core::command(id).map_or("", |c| c.name);
                Some(self.layout.spaces[self.layout.now].name == name)
            }
            _ => None,
        }
    }

    pub fn theme(&self) -> Theme {
        let chosen = self.desk.preferences().text("colors");
        let colors = Colors::ALL.iter().find(|c| *c.1 == *chosen);
        match colors.map_or(Colors::default(), |c| c.0) {
            Colors::Dark => Theme::Dark,
            Colors::Light => Theme::Light,
            Colors::Contrast => Theme::Contrast,
            Colors::System => self.system.theme,
        }
    }

    /// Writes the layout down once it has rested for a moment, by a job.
    pub fn keep(&mut self, ui: &mut Ui) {
        let keeper = &mut self.keeper;
        if keeper.seen != self.layout {
            (keeper.seen, keeper.since) = (self.layout.clone(), Instant::now());
            keeper.changes += 1;
            // what is gone from every workspace is forgotten
            self.kept.retain(|id, _| self.layout.has(*id));
        }
        let Some(file) = keeper.file.clone().filter(|_| keeper.seen != keeper.written) else {
            return;
        };
        let left = RESTS.saturating_sub(keeper.since.elapsed());
        if !left.is_zero() || self.holds.is_some() || Arc::strong_count(&keeper.writes) > 1 {
            ui.again(left.as_secs_f64().max(0.1));
            return;
        }
        keeper.written = keeper.seen.clone();
        let (text, writes, desk) = (keeper.seen.write(), keeper.writes.clone(), self.desk.clone());
        self.desk.jobs().start(
            "layout",
            "Layout",
            Urgency::Panel,
            move |_| {
                let old = writes.lock().unwrap_or_else(PoisonError::into_inner);
                if *old { Ok(()) } else { write(&file, &text) }
            },
            move |did| {
                if let Err(e) = did {
                    desk.tell(&format!("The layout could not be saved: {e:#}"), true);
                }
            },
        );
    }

    /// The same at once, for when the window is gone. What goes wrong then can't be told, and only the layout is lost.
    pub fn keep_now(&mut self) {
        let keeper = &mut self.keeper;
        let writes = std::mem::take(&mut keeper.writes);
        let under_way = Arc::strong_count(&writes) > 1;
        let Some(file) = &keeper.file else { return };
        if self.layout != keeper.written || under_way {
            let mut old = writes.lock().unwrap_or_else(PoisonError::into_inner);
            *old = true;
            let _ = write(file, &self.layout.write());
        }
    }
}

const APART: &str = "They don't share a whole side";

enum Corner {
    /// The new panel is at this side, with this much of the room.
    Splits(Side, f32),
    Joins(u64),
}

/// What dragging a corner of this panel to here does.
fn corner_does(id: u64, m: [f32; 2], from: [f32; 2], placed: &[(Panel, Rect)]) -> Option<Corner> {
    let (panel, r) = placed.iter().find(|p| p.1.has(m))?;
    if panel.id != id {
        return Some(Corner::Joins(panel.id));
    }
    let [dx, dy] = [(m[0] - from[0]).abs(), (m[1] - from[1]).abs()];
    if dx.max(dy) < 14.0 {
        return None;
    }
    let part = |at: f32, from: f32, long: f32| (1.0 - (at - from) / long.max(1.0)).clamp(0.05, 0.95);
    Some(if dx > dy {
        Corner::Splits(Side::Right, part(m[0], r.x, r.w))
    } else {
        Corner::Splits(Side::Bottom, part(m[1], r.y, r.h))
    })
}

fn show_border(ui: &mut Ui, gap: Rect, wide: bool) {
    let thin = if wide {
        gap.center(2.0, gap.h)
    } else {
        gap.center(gap.w, 2.0)
    };
    ui.fill(thin, t::AMBER, 1.0);
}
