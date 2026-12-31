// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D view: the picture, what floats over it, and the mouse in it.

use std::collections::HashSet;

use orrastra_core::{Drag, Pointer, Shading, Tool};
use orrastra_scene::{Name, Value};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Color, Cursor, Face, Id, Quad, Rect, Touch, Ui, rect, theme as t};
use orrastra_view::{Empty, Eye, Part, Parts, Shown};

use crate::Inside;
use crate::overlays::{line_on_screen, lines_of, on_screen};
use crate::panels::LEAD;

/// A point of the window as the camera wants it: up from -1 to 1, across by the same measure.
fn seen_at(view: Rect, at: [f32; 2]) -> [f64; 2] {
    let ([mx, my], half) = (view.middle(), f64::from(view.h) / 2.0);
    [f64::from(at[0] - mx) / half, f64::from(my - at[1]) / half]
}

/// The mouse as tools want it.
pub(crate) fn pointer(ui: &Ui, view: Rect, at: [f32; 2]) -> Pointer {
    Pointer {
        at: seen_at(view, at),
        steps: ui.input.ctrl,
        fine: ui.input.shift,
    }
}

impl Inside {
    /// Takes hold of what is picked, as G, R and S do. It follows the mouse until a click.
    pub fn begin_drag(&mut self, ui: &mut Ui, tool: Tool) {
        let on = self.on.as_ref().and_then(Value::list);
        let on = on.map(|on| on.iter().filter_map(Value::text).collect::<HashSet<_>>());
        let origins = self.origins(usize::MAX, |id| on.as_ref().is_none_or(|on| on.contains(&**id)));
        if origins.is_empty() {
            self.desk.tell("Nothing is picked", true);
            return;
        }
        // one object turns and scales about its own origin, several about the middle of theirs
        let many = origins.len() as f64;
        let middle = std::array::from_fn(|i| origins.iter().map(|o| o.0[i]).sum::<f64>() / many);
        // From a button the mouse comes from outside the view: the drag starts where it comes in.
        let from = ui.mouse().filter(|m| self.view_area.has(*m));
        let number = (1 << 62) + ui.drag;
        ui.drag += 1;
        let drag = Drag::new(
            tool,
            middle,
            pointer(ui, self.view_area, from.unwrap_or_default()),
            number,
        );
        self.drag = Some((drag, from.is_some()));
        ui.again(0.0);
    }

    fn follow(&mut self, ui: &mut Ui, view: Rect) {
        let Some((drag, inside)) = &mut self.drag else { return };
        let Some(mouse) = ui.mouse() else { return };
        ui.asks.cursor = Cursor::Grab;
        ui.asks.endless = *inside;
        if !*inside {
            if view.has(mouse) {
                let from = pointer(ui, view, mouse);
                *drag = Drag::new(drag.tool, drag.middle, from, (1 << 62) + ui.drag);
                ui.drag += 1;
                *inside = true;
            }
        } else {
            let mut turned = false;
            for (i, key) in ["X", "Y", "Z"].into_iter().enumerate() {
                if ui.key(key) {
                    drag.hold(i);
                    turned = true;
                }
            }
            let to = pointer(ui, view, mouse);
            let held = (ui.input.ctrl, ui.input.shift);
            if ui.moved() != [0.0; 2] || turned || held != self.held {
                self.held = held;
                let mut ask = drag.ask(&self.look.view().camera, to);
                if let Some(on) = &self.on {
                    ask.args.0.set("objects", on.clone());
                }
                self.desk.ask(ask);
            }
        }
        if ui.key("Escape") || ui.key("Ctrl+Z") || ui.pressed(Button::Right) {
            self.desk.take_back(drag.number);
            self.drag = None;
        } else if ui.pressed(Button::Left) || ui.key("Return") || ui.away {
            self.drag = None;
        }
        ui.again(0.0);
    }

    /// The 3D views of a panel, one or several. What each has to be drawn with goes to `drawn`.
    pub fn view(&mut self, ui: &mut Ui, panel: u64, whole: Rect) {
        let parts = self.parts.get();
        let gives_up = self.hand.zooms && (ui.key("Escape") || ui.pressed(Button::Right));
        if gives_up {
            (self.hand.zooms, self.start) = (false, None);
        }
        let mut views = self.look.views_of(panel);
        let areas = split(whole, views.len());
        // the view the mouse is in, but for a hand that is busy in another
        let drags = self.drag.as_ref().is_some_and(|(_, inside)| *inside);
        let busy = drags || self.start.is_some() || self.holds_view() || ui.something_open();
        // on its way to the menus it leaves the view it is for
        let menus = rect(whole.x, whole.y, whole.w, if views.len() > 1 { HEADER } else { 0.0 });
        let mouse = ui.mouse().filter(|m| !busy && !menus.has(*m));
        let over = mouse.and_then(|m| areas.iter().position(|a| a.has(m)));
        if let Some(over) = over {
            self.look.at = views[over];
        }
        if let Some(n) = views.iter().position(|v| *v == self.look.at) {
            self.view_area = areas[n];
            self.view_does(ui, areas[n], &parts);
            views = self.look.views_of(panel);
        }
        let views: Vec<(usize, Rect)> = views.into_iter().zip(areas).collect();
        for (n, (_, area)) in views.iter().enumerate() {
            ui.picture(*area, (self.drawn.len() + n) as u32);
        }
        ui.over_picture(|ui| self.over_views(ui, whole, &views, &parts, !gives_up));
    }

    /// All that lies over the pictures of these views, and the mouse in the one the person is in. The right button opens a `menu`
    /// there.
    fn over_views(&mut self, ui: &mut Ui, whole: Rect, views: &[(usize, Rect)], parts: &Parts, menu: bool) {
        ui.within(whole, |ui| {
            // words stay readable over bright things
            let top = ui.px(rect(whole.x, whole.y, whole.w, 90.0));
            ui.quad(Quad::plain(top, t::APP.thin(0.75)).fade(t::APP.thin(0.0)));
            // these buttons lie over the views, so they come before the mouse in them
            self.header(ui, whole);
        });
        let at = self.look.at;
        for (i, area) in views.iter().filter(|(i, _)| *i == at) {
            let id = Id::of("view");
            let label = format!("3D view, {} objects", parts.all.len());
            let picked = match (&self.now.picked[..], &self.now.active) {
                ([], _) => "Nothing is picked".into(),
                ([one], _) => format!("Picked: {}", self.now.scene.label(one)),
                (all, Some(active)) => format!("{} picked, the last one {}", all.len(), self.now.scene.label(active)),
                (all, None) => format!("{} picked", all.len()),
            };
            ui.say(id, Role::GraphicsObject, &label, *area, |n| n.set_value(picked));
            ui.within(*area, |ui| {
                if self.hand.walk.is_some() {
                    return self.walk_on(ui, *area, parts);
                }
                self.puck(ui, *i, *area, parts);
                let dragged = self.drag.is_some();
                self.view_buttons(ui, *i, *area, top_of(whole, *area));
                let touch = ui.touch(id, *area);
                if self.navigate(ui, *i, *area, &touch, parts) {
                    return;
                }
                self.follow(ui, *area);
                let asks = touch.pressed && ui.pressed(Button::Right);
                let asks = asks || touch.hover && (ui.key("ContextMenu") || ui.key("Shift+F10"));
                if asks && menu && !dragged && self.dropper.is_none() {
                    self.menu_in_view(ui, *area, parts);
                }
                if !dragged {
                    self.pick(ui, *area, &touch, parts);
                }
                self.drops(ui, *area, parts);
            });
        }
        for (i, area) in views.iter().map(|(i, area)| (*i, area)) {
            let camera = self.drawn_from(ui, i);
            let c = &camera;
            let eye = Eye {
                at: c.eye(),
                axes: c.axes(),
                half: if c.flat { c.half() } else { c.spread },
                flat: c.flat,
                before: c.before(),
                side: c.flat && c.is_from().is_some(),
            };
            ui.within(*area, |ui| {
                self.marks(ui, i, *area, top_of(whole, *area), c, parts);
                if i != self.look.at {
                    self.view_buttons(ui, i, *area, top_of(whole, *area));
                }
                self.words(ui, i, *area, top_of(whole, *area) + 4.0, c, eye.grid(), parts.less);
                if views.len() > 1 && i == self.look.at {
                    ui.framed(*area, Color::NONE, t::AMBER.thin(0.6), 0.0);
                }
            });
            let (parts, hidden) = self.drawn_in(i, parts);
            let look = &self.look.views[i];
            let shown = Shown {
                parts,
                hidden,
                picked: self.now.picked.clone(),
                active: self.now.active.clone().filter(|a| self.is_picked.contains(a)),
                eye,
                colors: look.shading == Shading::Color,
                grid: look.grid && look.overlays,
                axes: look.axes && look.overlays,
                xray: look.xray.then_some(look.clear as f32),
            };
            self.drawn
                .push((shown, [area.w, area.h].map(|s| (ui.at(s).round() as u32).max(1))));
        }
    }

    fn header(&mut self, ui: &mut Ui, view: Rect) {
        let mut bar = rect(view.x, view.y, view.w, 40.0).shrink(8.0, 0.0);
        bar.left(LEAD - 8.0);
        for (id, icon) in [
            ("shade_color", "shading_texture"),
            ("shade_solid", "shading_solid"),
            ("toggle_grid", "grid"),
        ] {
            let r = bar.cut_right(36.0).center(32.0, 32.0);
            self.tool_button(ui, r, id, icon);
        }
        // in what is left; they fold up when that is little
        let menus = ["View", "Navigate", "Overlays", "Select", "Add", "Object"];
        self.menus(ui, &mut bar, &menus);
    }

    /// Which shapes and which empties a click or a box finds in the view the mouse is in.
    fn found(&self) -> (impl Fn(&Part) -> bool, impl Fn(&Empty) -> bool) {
        let (at, view) = (self.look.at, self.look.view());
        let (shapes, empties) = (self.shows(at), self.shows(at));
        (
            move |p: &Part| p.selectable && view.picks.shapes && view.shows.shapes && shapes(&p.object),
            move |e: &Empty| e.selectable && view.picks.empties && view.shows.empties && empties(&e.object),
        )
    }

    /// The object under this point of the window.
    fn under(&self, view: Rect, parts: &Parts, at: [f32; 2]) -> Option<Name> {
        let camera = &self.look.view().camera;
        let (shape, empty) = self.found();
        // the lines of an empty lie over everything, so they are picked first
        let near = |e: &&Empty| {
            empty(e)
                && lines_of(e)
                    .any(|ends| line_on_screen(camera, view, ends).is_some_and(|[a, b]| beside(at, a, b) < 6.0))
        };
        let nearest = parts.empties.iter().rfind(near).map(|e| e.object.clone());
        let [from, way] = camera.ray(seen_at(view, at));
        // a line or a point is met so many pixels beside it
        let slack = camera.wide(6.0 * 2.0 / f64::from(view.h));
        nearest.or_else(|| parts.hit_of(from, way, slack, shape).map(|(_, p)| p.object.clone()))
    }

    /// While a field waits for a click on an object: which one it would get.
    fn drops(&mut self, ui: &mut Ui, view: Rect, parts: &Parts) {
        let Some(dropper) = &self.dropper else { return };
        if ui.key("Escape") || ui.pressed(Button::Right) {
            self.dropper = None;
            return;
        }
        let Some(mouse) = ui.mouse().filter(|m| view.has(*m)) else {
            return;
        };
        ui.asks.cursor = Cursor::Hand;
        let what = &dropper.name;
        let text = match self.under(view, parts, mouse) {
            Some(object) => format!("{what}: {}", self.now.scene.label(&object)),
            None => format!("{what}: click an object. Escape leaves it as it is"),
        };
        let w = ui.width(&text, Face::Plain, t::BODY) + 16.0;
        let r = rect(mouse[0] + 14.0, mouse[1] + 16.0, w, 24.0);
        ui.framed(r, t::APP, t::AMBER, t::RADIUS);
        ui.label(r.shrink(8.0, 0.0), &text, Face::Plain, t::BODY, t::TEXT);
    }

    /// The menu of what is under the mouse. What is not picked yet is picked first; with nothing there, nothing stays picked.
    fn menu_in_view(&mut self, ui: &mut Ui, view: Rect, parts: &Parts) {
        let Some(mouse) = ui.mouse() else { return };
        match self.under(view, parts, mouse) {
            Some(object) if self.is_picked.contains(&object) => {}
            Some(object) => self.select(&[object], "new"),
            None => self.select(&[], "new"),
        }
        ui.ids_of(0, |ui| ui.open_at_mouse(Id::of("object menu")));
    }

    /// Picks what is clicked, or all in a box.
    fn pick(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts) {
        let camera = self.look.view().camera;
        let Some(mouse) = ui.mouse() else { return };
        if touch.pressed && ui.held(Button::Left) {
            self.start = Some(mouse);
        }
        let Some(start) = self.start else { return };
        let low = [start[0].min(mouse[0]), start[1].min(mouse[1])];
        let area = rect(low[0], low[1], (start[0] - mouse[0]).abs(), (start[1] - mouse[1]).abs());
        let boxed = area.w.max(area.h) > 4.0;
        if boxed {
            ui.framed(area, t::TEXT.thin(0.08), t::TEXT.thin(0.7), 0.0);
        }
        if ui.held(Button::Left) {
            return;
        }
        self.start = None;
        if std::mem::take(&mut self.hand.zooms) {
            if boxed {
                self.zoom_to(ui, view, area, parts);
            }
            return;
        }
        let how = match (ui.input.shift, ui.input.ctrl, boxed) {
            (true, _, false) | (_, true, _) => "toggle",
            (true, _, true) => "more",
            _ => "new",
        };
        let found: Vec<Name> = if boxed {
            let (shape, empty) = self.found();
            let seen = |at| on_screen(&camera, view, at).is_some_and(|p| area.has(p));
            let middle = |p| {
                let (low, high) = Parts::bounds(std::iter::once(p))?;
                Some(std::array::from_fn(|i| (low[i] + high[i]) / 2.0))
            };
            let shapes = parts.all.iter().filter(|p| shape(p) && middle(p).is_some_and(seen));
            let empties = parts.empties.iter().filter(|e| empty(e) && seen(e.frame.at));
            let shapes = shapes.map(|p| &p.object);
            shapes.chain(empties.map(|e| &e.object)).cloned().collect()
        } else {
            self.under(view, parts, mouse).into_iter().collect()
        };
        if !(found.is_empty() && (how != "new" || self.now.picked.is_empty())) {
            self.select(&found, how);
        }
    }
}

/// How tall the menus over the views are.
const HEADER: f32 = 46.0;

/// The areas of so many views: beside each other, or two and two.
fn split(whole: Rect, many: usize) -> Vec<Rect> {
    let half = |a: f32| ((a - 3.0) / 2.0).max(0.0);
    let (w, h) = (half(whole.w), half(whole.h));
    let (x, y) = (whole.right() - w, whole.bottom() - h);
    match many {
        1 => vec![whole],
        2 => vec![rect(whole.x, whole.y, w, whole.h), rect(x, whole.y, w, whole.h)],
        _ => vec![
            rect(whole.x, whole.y, w, h),
            rect(x, whole.y, w, h),
            rect(whole.x, y, w, h),
            rect(x, y, w, h),
        ],
    }
}

/// Where the words of a view begin: under the menus, if they are over it.
fn top_of(whole: Rect, area: Rect) -> f32 {
    if area.y > whole.y { 8.0 } else { HEADER }
}

/// How far a point is from a line between two others.
fn beside(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (way, to) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let long = (way[0] * way[0] + way[1] * way[1]).max(1e-6);
    let on = ((way[0] * to[0] + way[1] * to[1]) / long).clamp(0.0, 1.0);
    (to[0] - way[0] * on).hypot(to[1] - way[1] * on)
}
