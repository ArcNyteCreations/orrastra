// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D view: the picture, what floats over it, and the mouse in it.

use orrastra_core::{Camera, Drag, Pointer, Seen, Shading, Tool};
use orrastra_scene::{Name, Places, V3};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Color, Cursor, Face, Id, Quad, Rect, Ui, rect, theme as t};
use orrastra_view::{Empty, Eye, Parts, Shown};

use crate::Inside;

const X: Color = Color::hex(0xff3352);
const Y: Color = Color::hex(0x8bdc00);
const Z: Color = Color::hex(0x2890ff);

/// A point of the window as the camera wants it: up from -1 to 1, across by the same measure.
fn seen_at(view: Rect, at: [f32; 2]) -> [f64; 2] {
    let ([mx, my], half) = (view.middle(), f64::from(view.h) / 2.0);
    [f64::from(at[0] - mx) / half, f64::from(my - at[1]) / half]
}

/// The mouse as tools want it.
fn pointer(ui: &Ui, view: Rect, at: [f32; 2]) -> Pointer {
    Pointer {
        at: seen_at(view, at),
        steps: ui.input.ctrl,
        fine: ui.input.shift,
    }
}

impl Inside {
    fn picked_parts<'a>(&self, parts: &'a Parts) -> Vec<&'a std::sync::Arc<orrastra_view::Part>> {
        let place = |n: &Name| parts.places.get(n).map(|p| &parts.all[*p as usize]);
        self.now.picked.iter().filter_map(place).collect()
    }

    /// Where the origins of what is picked stand, and whether it is the active object's. No more than `most`.
    fn origins(&self, most: usize) -> Vec<(V3, bool)> {
        let (scene, active) = (&self.now.scene, self.now.active.as_ref());
        let mut places = Places::new(scene);
        let picked = self.now.picked.iter().take(most);
        let one = |id: &Name| Some((places.frame(id, scene.objects().get(id)?).at, active == Some(id)));
        picked.filter_map(one).collect()
    }

    /// Takes hold of what is picked, as G, R and S do. It follows the mouse until a click.
    pub fn begin_drag(&mut self, ui: &mut Ui, tool: Tool) {
        let origins = self.origins(usize::MAX);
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
                self.desk.ask(drag.ask(&self.look.camera, to));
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
        if self.look.frame.is_some() && !self.frames_nodes(ui) {
            let all = match self.look.frame.take() {
                Some(Seen::Picked) => with_empties(
                    Parts::bounds(self.picked_parts(&parts).into_iter()),
                    parts.empties.iter().filter(|e| self.is_picked.contains(&e.object)),
                ),
                _ => with_empties(Parts::bounds(parts.all.iter()), parts.empties.iter()),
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

    /// What Blender writes in the corner.
    fn words(&mut self, ui: &mut Ui, view: Rect) {
        let c = &self.look.camera;
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let side = [(-90.0, 0.0, "Front"), (0.0, 0.0, "Right"), (-90.0, 90.0, "Top")]
            .into_iter()
            .find(|s| near(c.turn.to_degrees(), s.0) && near(c.tilt.to_degrees(), s.1))
            .map_or("", |s| s.2);
        let kind = if c.flat { "Orthographic" } else { "Perspective" };
        let mut lines = vec![format!("{side} {kind}").trim().to_owned(), self.now.name()];
        if let Some(object) = &self.now.active {
            lines[1] += &format!(" | {}", self.now.scene.label(object));
        }
        if let Some((drag, _)) = &self.drag {
            let by = ui
                .mouse()
                .map(|m| drag.by(&self.look.camera, pointer(ui, view, m)))
                .unwrap_or_default();
            let unit = match drag.tool {
                Tool::Move => "m",
                Tool::Rotate => "°",
                Tool::Scale => "times",
            };
            let axis = drag.axis.map_or("", |a| [" along X", " along Y", " along Z"][a]);
            lines.push(format!("{:.3}  {:.3}  {:.3} {unit}{axis}", by[0], by[1], by[2]));
            lines.push("Click to keep, Escape to undo. X, Y, Z: one axis. Ctrl: steps, Shift: fine".into());
        }
        for (i, line) in lines.iter().enumerate() {
            let y = view.y + 50.0 + i as f32 * 17.0;
            ui.write(view.x + 19.0, y + 1.0, line, Face::Plain, t::SMALL, t::APP.thin(0.8));
            ui.write(view.x + 18.0, y, line, Face::Plain, t::SMALL, t::TEXT);
        }
    }

    /// What has no shape: the empties, the origins of what is picked, and the 3D cursor.
    fn marks(&self, ui: &mut Ui, view: Rect, parts: &Parts) {
        let camera = &self.look.camera;
        for empty in parts.empties.iter() {
            let color = match () {
                () if self.now.active.as_ref() == Some(&empty.object) && self.is_picked.contains(&empty.object) => {
                    t::VALUE
                }
                () if self.is_picked.contains(&empty.object) => t::AMBER,
                () => t::TEXT_FAINT,
            };
            for [a, b] in lines_of(empty) {
                if let Some((a, b)) = on_screen(camera, view, a).zip(on_screen(camera, view, b)) {
                    ui.line(a, b, 1.5, color);
                }
            }
        }
        const MOST: usize = 2000; // so many dots say nothing more
        for (at, active) in self.origins(MOST) {
            let Some([x, y]) = on_screen(camera, view, at) else {
                continue;
            };
            let color = if active { t::VALUE } else { t::AMBER };
            ui.fill(rect(x - 4.0, y - 4.0, 8.0, 8.0), t::APP, 4.0);
            ui.fill(rect(x - 3.0, y - 3.0, 6.0, 6.0), color, 3.0);
        }
        let cursor = self.now.scene.cursor().and_then(|c| on_screen(camera, view, c.0));
        if let Some([x, y]) = cursor {
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                ui.line(
                    [x + dx * 5.0, y + dy * 5.0],
                    [x + dx * 13.0, y + dy * 13.0],
                    1.0,
                    t::VALUE,
                );
            }
            let ring = Quad::plain(ui.px(rect(x - 8.0, y - 8.0, 16.0, 16.0)), Color::NONE).round(ui.at(8.0));
            ui.quad(ring.border(X, ui.at(1.5)));
        }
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

/// Where a point of the scene is in the window. None when it is behind the person.
fn on_screen(camera: &Camera, view: Rect, at: V3) -> Option<[f32; 2]> {
    let ([x, y, far], half) = (camera.place(at), f64::from(view.h) / 2.0);
    let [mx, my] = view.middle().map(f64::from);
    (camera.flat || far > 1e-3).then_some([(mx + x * half) as f32, (my - y * half) as f32])
}

/// How far a point is from a line between two others.
fn beside(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (way, to) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let long = (way[0] * way[0] + way[1] * way[1]).max(1e-6);
    let on = ((way[0] * to[0] + way[1] * to[1]) / long).clamp(0.0, 1.0);
    (to[0] - way[0] * on).hypot(to[1] - way[1] * on)
}

/// The lines that stand for an empty, in meters.
fn lines_of(empty: &Empty) -> impl Iterator<Item = [V3; 2]> {
    const ROUND: usize = 24;
    let ring = |a: usize, b: usize| {
        (0..ROUND).map(move |i| {
            [i, i + 1].map(|i| {
                let (sin, cos) = (i as f64 * std::f64::consts::TAU / ROUND as f64).sin_cos();
                let mut p = [0.0; 3];
                (p[a], p[b]) = (cos, sin);
                p
            })
        })
    };
    let axis = |i: usize, from: f64| {
        let end = |x: f64| std::array::from_fn(|k| if k == i { x } else { 0.0 });
        [end(from), end(1.0)]
    };
    let lines: Vec<[V3; 2]> = match &*empty.display {
        "ARROWS" => (0..3).map(|i| axis(i, 0.0)).collect(),
        "CUBE" => {
            let corner = |k: usize| std::array::from_fn(|i| if k >> i & 1 == 0 { -1.0 } else { 1.0 });
            let edges = (0..8).flat_map(|k| (0..3).filter(move |i| k >> i & 1 == 0).map(move |i| [k, k | 1 << i]));
            edges.map(|e| e.map(corner)).collect()
        }
        "SPHERE" => ring(0, 1).chain(ring(1, 2)).chain(ring(0, 2)).collect(),
        "CIRCLE" => ring(0, 2).collect(),
        _ => (0..3).map(|i| axis(i, -1.0)).collect(),
    };
    let (frame, size) = (empty.frame, empty.size);
    lines
        .into_iter()
        .map(move |l| l.map(|p: V3| frame.point(p.map(|x| x * size))))
}

/// A box that also holds these empties.
fn with_empties<'a>(all: Option<(V3, V3)>, empties: impl Iterator<Item = &'a Empty>) -> Option<(V3, V3)> {
    empties.flat_map(lines_of).flatten().fold(all, |all, p| {
        let (low, high) = all.unwrap_or((p, p));
        Some((
            std::array::from_fn(|i| low[i].min(p[i])),
            std::array::from_fn(|i| high[i].max(p[i])),
        ))
    })
}
