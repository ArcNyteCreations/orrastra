// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D view: the picture, what floats over it, and the mouse in it.

use std::collections::HashSet;

use orrastra_core::{Camera, Drag, Pointer, Shading, Tool};
use orrastra_scene::{Name, Value};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Cursor, Face, Id, Quad, Rect, Ui, rect, theme as t};
use orrastra_view::{Empty, Eye, Parts, Shown};

use crate::Inside;
use crate::overlays::{lines_of, on_screen};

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
                let mut ask = drag.ask(&self.look.camera, to);
                if let Some(on) = &self.on {
                    ask.args.0.set("objects", on.clone());
                }
                self.desk.ask(ask);
            }
        }
        if ui.key("Escape") || ui.key("Ctrl+Z") || ui.pressed(Button::Right) {
            self.desk.take_back(drag.number);
            self.drag = None;
        } else if ui.pressed(Button::Left) || ui.key("Return") {
            self.drag = None;
        }
        ui.again(0.0);
    }

    pub fn view(&mut self, ui: &mut Ui, view: Rect) -> Option<(Shown, [u32; 2])> {
        self.view_area = view;
        let parts = self.parts.get();
        self.frame_view(ui, &parts);
        let id = Id::of("view");
        ui.picture(view, 0);
        let label = format!("3D view, {} objects", parts.all.len());
        ui.say(id, Role::GraphicsObject, &label, view, |_| {});

        let was_dragging = self.drag.is_some();
        self.follow(ui, view);
        ui.within(view, |ui| {
            self.marks(ui, view, &parts);
            // words stay readable over bright things
            let top = ui.px(rect(view.x, view.y, view.w, 90.0));
            ui.quad(Quad::plain(top, t::APP.thin(0.75)).fade(t::APP.thin(0.0)));
            self.header(ui, view);
            self.ball(ui, rect(view.right() - 104.0, view.y + 46.0, 88.0, 88.0));
            let mut column = rect(view.right() - 78.0, view.y + 142.0, 36.0, 120.0);
            let all = [
                ("frame_picked", "view_zoom"),
                ("frame_all", "zoom_all"),
                (
                    "view_flat",
                    if self.look.camera.flat {
                        "view_ortho"
                    } else {
                        "view_perspective"
                    },
                ),
            ];
            for (command, icon) in all {
                let r = column.top(40.0).center(34.0, 34.0);
                ui.fill(r, t::APP.thin(0.7), 17.0);
                self.tool_button(ui, r, command, icon);
            }
            self.words(ui, view);
            if !was_dragging {
                self.mouse_in_view(ui, id, view, &parts);
            }
            self.drops(ui, view, &parts);
        });

        let c = &self.look.camera;
        let size = [ui.at(view.w).round() as u32, ui.at(view.h).round() as u32];
        let shown = Shown {
            parts: Parts::clone(&parts),
            picked: self.now.picked.clone(),
            active: self.now.active.clone().filter(|a| self.is_picked.contains(a)),
            eye: Eye {
                at: c.eye(),
                axes: c.axes(),
                half: if c.flat { c.half() } else { Camera::spread() },
                flat: c.flat,
            },
            colors: self.look.shading == Shading::Color,
            grid: self.look.grid,
        };
        size.iter().all(|s| *s > 0).then_some((shown, size))
    }

    fn header(&mut self, ui: &mut Ui, view: Rect) {
        let mut bar = rect(view.x, view.y, view.w, 40.0).shrink(8.0, 0.0);
        self.menus(ui, &mut bar, &["View", "Select", "Add", "Object"]);
        for (id, icon) in [
            ("shade_color", "shading_texture"),
            ("shade_solid", "shading_solid"),
            ("toggle_grid", "grid"),
        ] {
            let r = bar.cut_right(36.0).center(32.0, 32.0);
            self.tool_button(ui, r, id, icon);
        }
    }

    /// The object under this point of the window.
    fn under(&self, view: Rect, parts: &Parts, at: [f32; 2]) -> Option<Name> {
        let camera = &self.look.camera;
        // the lines of an empty lie over everything, so they are picked first
        let near = |e: &&Empty| {
            e.selectable
                && lines_of(e).any(|[a, b]| {
                    let line = on_screen(camera, view, a).zip(on_screen(camera, view, b));
                    line.is_some_and(|(a, b)| beside(at, a, b) < 6.0)
                })
        };
        let empty = parts.empties.iter().rfind(near).map(|e| e.object.clone());
        let [from, way] = camera.ray(seen_at(view, at));
        empty.or_else(|| parts.hit(from, way).map(|(_, p)| p.object.clone()))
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
        ui.open_at_mouse(Id::of("object menu"));
    }

    fn mouse_in_view(&mut self, ui: &mut Ui, id: Id, view: Rect, parts: &Parts) {
        let camera = self.look.camera;
        let touch = ui.touch(id, view);
        self.navigate(ui, view, &touch);
        let asks = touch.pressed && ui.pressed(Button::Right) && !ui.input.alt && self.dropper.is_none();
        if asks || touch.hover && (ui.key("ContextMenu") || ui.key("Shift+F10")) {
            self.menu_in_view(ui, view, parts);
        }
        let Some(mouse) = ui.mouse() else { return };
        if touch.pressed && ui.held(Button::Left) && !ui.input.alt {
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
        let how = match (ui.input.shift, ui.input.ctrl, boxed) {
            (true, _, false) | (_, true, _) => "toggle",
            (true, _, true) => "more",
            _ => "new",
        };
        let found: Vec<Name> = if boxed {
            let seen = |at| on_screen(&camera, view, at).is_some_and(|p| area.has(p));
            let middle = |p| {
                let (low, high) = Parts::bounds(std::iter::once(p))?;
                Some(std::array::from_fn(|i| (low[i] + high[i]) / 2.0))
            };
            let shapes = parts.all.iter().filter(|p| p.selectable && middle(p).is_some_and(seen));
            let empties = parts.empties.iter().filter(|e| e.selectable && seen(e.frame.at));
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

/// How far a point is from a line between two others.
fn beside(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (way, to) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let long = (way[0] * way[0] + way[1] * way[1]).max(1e-6);
    let on = ((way[0] * to[0] + way[1] * to[1]) / long).clamp(0.0, 1.0);
    (to[0] - way[0] * on).hypot(to[1] - way[1] * on)
}
