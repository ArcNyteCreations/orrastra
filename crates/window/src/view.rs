// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D view: the picture, what floats over it, and the mouse in it.

use orrastra_core::{Camera, Drag, Pointer, Seen, Shading, Tool};
use orrastra_scene::Name;
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Color, Cursor, Face, Id, Quad, Rect, Ui, rect, theme as t};
use orrastra_view::{Eye, Parts, Shown};

use crate::Inside;

const X: Color = Color::hex(0xff3352);
const Y: Color = Color::hex(0x8bdc00);
const Z: Color = Color::hex(0x2890ff);

/// The mouse as tools want it: up from -1 to 1, across by the same measure.
fn pointer(ui: &Ui, view: Rect, at: [f32; 2]) -> Pointer {
    let ([mx, my], half) = (view.middle(), f64::from(view.h) / 2.0);
    Pointer {
        at: [f64::from(at[0] - mx) / half, f64::from(my - at[1]) / half],
        steps: ui.input.ctrl,
        fine: ui.input.shift,
    }
}

impl Inside {
    fn picked_parts<'a>(&self, parts: &'a Parts) -> Vec<&'a std::sync::Arc<orrastra_view::Part>> {
        let place = |n: &Name| parts.places.get(n).map(|p| &parts.all[*p as usize]);
        self.now.picked.iter().filter_map(place).collect()
    }

    /// Takes hold of what is picked, as G and R do. It follows the mouse until a click.
    pub fn begin_drag(&mut self, ui: &mut Ui, tool: Tool) {
        let parts = self.parts.get();
        let Some((low, high)) = Parts::bounds(self.picked_parts(&parts).into_iter()) else {
            self.desk.tell("What is picked can't be seen in the view", true);
            return;
        };
        let middle = std::array::from_fn(|i| (low[i] + high[i]) / 2.0);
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
                self.desk.ask(drag.ask(&self.look.camera, to));
            }
        }
        if ui.key("Escape") || ui.pressed(Button::Right) {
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
        if self.look.frame.is_some() && !self.frames_nodes(ui) {
            let all = match self.look.frame.take() {
                Some(Seen::Picked) => Parts::bounds(self.picked_parts(&parts).into_iter()),
                _ => Parts::bounds(parts.all.iter()),
            };
            if let Some((low, high)) = all {
                self.look.camera.frame(low, high);
            }
        }
        let id = Id::of("view");
        ui.picture(view, 0);
        let label = format!("3D view, {} objects", parts.all.len());
        ui.say(id, Role::GraphicsObject, &label, view, |_| {});

        let was_dragging = self.drag.is_some();
        self.follow(ui, view);
        ui.within(view, |ui| {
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
        });

        let c = &self.look.camera;
        let size = [ui.at(view.w).round() as u32, ui.at(view.h).round() as u32];
        let shown = Shown {
            parts: Parts::clone(&parts),
            picked: self.now.picked.clone(),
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

    /// What Blender writes in the corner.
    fn words(&mut self, ui: &mut Ui, view: Rect) {
        let c = &self.look.camera;
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let side = [(-90.0, 0.0, "Front"), (0.0, 0.0, "Right"), (-90.0, 90.0, "Top")]
            .into_iter()
            .find(|s| near(c.turn.to_degrees(), s.0) && near(c.tilt.to_degrees(), s.1))
            .map_or("", |s| s.2);
        let kind = if c.flat { "Orthographic" } else { "Perspective" };
        let last = self.now.picked.last();
        let object = last.and_then(|n| Some(self.label_of(self.now.scene.object_of(n)?)));
        let mut lines = vec![format!("{side} {kind}").trim().to_owned(), self.now.name()];
        if let Some(object) = object.or(last.cloned()) {
            lines[1] += &format!(" | {object}");
        }
        if let Some((drag, _)) = &self.drag {
            let by = ui
                .mouse()
                .map(|m| drag.by(&self.look.camera, pointer(ui, view, m)))
                .unwrap_or_default();
            let unit = if drag.tool == Tool::Move { "m" } else { "°" };
            let axis = drag.axis.map_or("", |a| [" along X", " along Y", " along Z"][a]);
            lines.push(format!("{:.3}  {:.3}  {:.3} {unit}{axis}", by[0], by[1], by[2]));
            lines.push("Click to keep, Escape to undo. X, Y, Z: one axis. Ctrl: steps, Shift: fine".into());
        }
        let plain = lines.len();
        let [old, none] = self.told.get().objects;
        if old > 0 {
            lines.push(format!("{old} shown as before: a node failed"));
        }
        if none > 0 {
            lines.push(format!("{none} not shown: a node failed or is not here yet"));
        }
        for (i, line) in lines.iter().enumerate() {
            let y = view.y + 50.0 + i as f32 * 17.0;
            let color = if i < plain { t::TEXT } else { t::WARNING };
            ui.write(view.x + 19.0, y + 1.0, line, Face::Plain, t::SMALL, t::APP.thin(0.8));
            ui.write(view.x + 18.0, y, line, Face::Plain, t::SMALL, color);
        }
    }

    pub fn label_of(&self, object: &Name) -> Name {
        let record = self.now.scene.objects().get(object);
        record.and_then(|o| o.text("label")).unwrap_or(object).clone()
    }

    /// The ball with the axes: drag it to turn the view, click an end to look from there.
    fn ball(&mut self, ui: &mut Ui, r: Rect) {
        let id = Id::of("ball");
        let touch = ui.touch(id, r);
        let ([right, up, back], middle) = (self.look.camera.axes(), r.middle());
        if touch.hover || touch.down {
            ui.fill(r, t::TEXT.thin(0.12), 44.0);
        }
        let mut ends: Vec<_> = (0..6)
            .map(|i| {
                let (axis, sign) = (i % 3, if i < 3 { 1.0 } else { -1.0 });
                let at = [
                    middle[0] + (right[axis] * sign) as f32 * 33.0,
                    middle[1] - (up[axis] * sign) as f32 * 33.0,
                ];
                (back[axis] * sign, axis, sign, at)
            })
            .collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mouse = ui.mouse().unwrap_or([-1e3; 2]);
        let over = ends
            .iter()
            .rposition(|e| (e.3[0] - mouse[0]).hypot(e.3[1] - mouse[1]) < 10.0);
        for (i, (_, axis, sign, at)) in ends.iter().enumerate() {
            let color = [X, Y, Z][*axis];
            let dot = rect(at[0] - 9.0, at[1] - 9.0, 18.0, 18.0);
            let lit = touch.hover && over == Some(i);
            if *sign > 0.0 {
                ui.line(middle, *at, 2.0, color);
                ui.fill(dot, color, 9.0);
                ui.centered(
                    dot,
                    ["X", "Y", "Z"][*axis],
                    Face::Strong,
                    11.0,
                    if lit { t::VALUE } else { t::APP },
                );
            } else {
                let q = Quad::plain(ui.px(dot.inside(1.0)), color.thin(0.35)).round(ui.at(8.0));
                ui.quad(q.border(if lit { t::VALUE } else { color }, ui.at(1.0)));
            }
        }
        let went = ui
            .mouse()
            .is_some_and(|m| (m[0] - ui.start[0]).hypot(m[1] - ui.start[1]) > 3.0);
        if touch.clicked
            && !went
            && let Some(i) = over
        {
            let (_, axis, sign, _) = ends[i];
            let (turn, tilt) = match (axis, sign > 0.0) {
                (0, true) => (0.0, 0.0),
                (0, false) => (180.0, 0.0),
                (1, true) => (90.0, 0.0),
                (1, false) => (-90.0, 0.0),
                (_, true) => (-90.0, 90.0),
                (_, false) => (-90.0, -90.0),
            };
            self.look.camera.from(turn, tilt);
        } else if touch.down && went {
            let by = ui.moved().map(|m| f64::from(m) / 180.0);
            self.look.camera.orbit(by);
        }
    }

    fn mouse_in_view(&mut self, ui: &mut Ui, id: Id, view: Rect, parts: &Parts) {
        let camera = self.look.camera;
        let touch = ui.touch(id, view);
        let by = ui.moved().map(|m| f64::from(m / view.h));
        let turns = ui.held(Button::Middle) || ui.held(Button::Left) && ui.input.alt;
        if touch.down && turns && !touch.pressed {
            match (ui.input.shift, ui.input.ctrl) {
                (true, _) => self.look.camera.pan(by),
                (_, true) => self.look.camera.zoom(-by[1] * 20.0),
                _ => self.look.camera.orbit(by),
            }
            self.start = None;
        }
        let wheel = ui.wheel_over(view);
        if wheel[1] != 0.0 {
            // toward what the mouse is on
            let at = ui.mouse().map_or([0.0; 2], |m| pointer(ui, view, m).at);
            let before = camera.half();
            self.look.camera.zoom(f64::from(wheel[1]));
            let more = (before - self.look.camera.half()) / 2.0 / self.look.camera.half();
            self.look.camera.pan([-at[0] * more, -at[1] * more]);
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
            let seen = |p: &&std::sync::Arc<orrastra_view::Part>| {
                let ([x, y, far], half) = (camera.place(p.at), view.h / 2.0);
                let at = [view.middle()[0] + x as f32 * half, view.middle()[1] - y as f32 * half];
                (camera.flat || far > 0.0) && area.has(at)
            };
            parts.all.iter().filter(seen).map(|p| p.node.clone()).collect()
        } else {
            let [from, way] = camera.ray(pointer(ui, view, mouse).at);
            parts.hit(from, way).map(|(_, p)| p.node.clone()).into_iter().collect()
        };
        if !(found.is_empty() && (how != "new" || self.now.picked.is_empty())) {
            self.select(&found, how);
        }
    }
}
