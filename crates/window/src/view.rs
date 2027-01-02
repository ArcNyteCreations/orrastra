// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D view: the picture, what floats over it, and the mouse in it.

use orrastra_core::{Camera, Pointer, Shading};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Color, Cursor, Face, Id, Quad, Rect, Ui, rect, theme as t};
use orrastra_view::{Eye, Parts, Shown};

use crate::Inside;
use crate::panels::LEAD;
use crate::side::counted;
use crate::solid::{cavity, shine};

/// A point of the window as the camera wants it: up from -1 to 1, across by the same measure.
pub(crate) fn seen_at(view: Rect, at: [f32; 2]) -> [f64; 2] {
    let ([mx, my], half) = (view.middle(), f64::from(view.h.max(1.0)) / 2.0); // a small window can leave it no height
    [f64::from(at[0] - mx) / half, f64::from(my - at[1]) / half]
}

/// The mouse as tools want it.
pub(crate) fn pointer(ui: &Ui, view: Rect, at: [f32; 2]) -> Pointer {
    Pointer {
        at: seen_at(view, at),
        steps: ui.input.ctrl,
        fine: ui.input.shift,
        middle: ui.input.alt,
    }
}

pub(crate) fn eye_of(c: &Camera) -> Eye {
    Eye {
        at: c.eye(),
        axes: c.axes(),
        half: if c.flat { c.half() } else { c.spread },
        flat: c.flat,
        before: c.before(),
        side: c.flat && c.is_from().is_some(),
    }
}

impl Inside {
    /// The 3D views of a panel, one or several. What each has to be drawn with goes to `drawn`.
    pub fn view(&mut self, ui: &mut Ui, panel: u64, whole: Rect) {
        let parts = self.parts.get();
        self.sooner.drawn(&parts);
        let gives_up = self.is_picking() || self.hand.boxes.is_some() && ui.pressed(Button::Right);
        if self.hand.boxes.is_some() && (ui.key("Escape") || ui.pressed(Button::Right)) {
            (self.hand.boxes, self.picking.start) = (None, None);
        }
        let mut views = self.look.views_of(panel);
        let areas = split(whole, views.len());
        // the view the mouse is in, but for a hand that is busy in another
        let drags = self.drag.as_ref().is_some_and(|run| run.inside);
        let busy = drags || self.is_picking() || self.holds_view() || ui.something_open();
        // on its way to the menus it leaves the view it is for
        let menus = rect(whole.x, whole.y, whole.w, if views.len() > 1 { HEADER } else { 0.0 });
        let mouse = ui.mouse().filter(|m| !busy && !menus.has(*m));
        let over = mouse.and_then(|m| areas.iter().position(|a| a.has(m)));
        if let Some(over) = over {
            self.look.at = views[over];
        }
        for (view, area) in views.iter().zip(&areas) {
            self.fit_camera(*view, *area);
        }
        if let Some(n) = views.iter().position(|v| *v == self.look.at) {
            self.view_area = areas[n];
            self.view_does(ui, areas[n], &parts);
            views = self.look.views_of(panel);
        }
        let views: Vec<(usize, Rect)> = views.into_iter().zip(areas).collect();
        let seen = views.iter().map(|(i, area)| (self.look.views[*i].camera, *area));
        self.seen.extend(seen);
        for (n, (_, area)) in views.iter().enumerate() {
            ui.picture(*area, (self.drawn.len() + n) as u32);
        }
        ui.over_picture(|ui| self.over_views(ui, (panel, whole), &views, &parts, !gives_up));
    }

    /// All that lies over the pictures of these views, and the mouse in the one the person is in. The right button opens a `menu`
    /// there.
    fn over_views(
        &mut self,
        ui: &mut Ui,
        (panel, whole): (u64, Rect),
        views: &[(usize, Rect)],
        parts: &Parts,
        menu: bool,
    ) {
        let asked: Vec<usize> = views.iter().map(|(i, _)| *i).collect();
        let floats = ui.within(whole, |ui| {
            // words stay readable over bright things
            let top = ui.px(rect(whole.x, whole.y, whole.w, 90.0));
            ui.quad(Quad::plain(top, t::APP.thin(0.75)).fade(t::APP.thin(0.0)));
            let floats = ui.here();
            // these buttons lie over the views, so they come before the mouse in them
            self.header(ui, whole);
            floats
        });
        let at = self.look.at;
        for (i, area) in views.iter().filter(|(i, _)| *i == at) {
            let id = Id::of("view");
            let label = format!("3D view, {}", counted(parts.all.len(), "object"));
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
                self.brush_row(ui, *area, top_of(whole, *area));
                self.strip(ui, *area);
                self.ruler_field(ui, *area);
                self.fault_list(ui, *area, parts);
                let touch = ui.touch(id, *area);
                if self.navigate(ui, *i, *area, &touch, parts) {
                    return;
                }
                self.run_tool(ui, Some((*area, parts)));
                if !dragged && (self.looks_for_loops(ui, *area, parts) || self.looks_for_sections(ui, *area, parts)) {
                    return;
                }
                if !dragged && (self.measures(ui, *area, &touch, parts) || self.places(ui, *area, &touch, parts)) {
                    return;
                }
                if !dragged && (self.mirror_grip(ui, *area, &touch, parts) || self.gizmo(ui, *area, &touch, parts)) {
                    return;
                }
                let asks = touch.pressed && ui.pressed(Button::Right);
                let asks = asks || touch.hover && (ui.key("ContextMenu") || ui.key("Shift+F10"));
                if asks && menu && !dragged && self.dropper.is_none() {
                    self.menu_under(ui, *area, parts);
                }
                if !dragged && self.brush(ui, *area, &touch, parts) {
                    return;
                }
                if !dragged && self.cuts(ui, *area, &touch, parts) {
                    return;
                }
                if !dragged {
                    self.pick(ui, *area, &touch, parts);
                }
                self.drops(ui, *area);
            });
        }
        self.read_rulers(ui, parts);
        self.masks(parts);
        for (i, area) in views.iter().map(|(i, area)| (*i, area)) {
            // a menu or a button of this picture can have split the panel anew: the numbers are other views then, or none.
            // Each place still gets its picture, of the view the person is in, and the next picture has them all right.
            let i = if self.look.views_of(panel) == asked {
                i
            } else {
                ui.again(0.0);
                self.look.at
            };
            let camera = self.drawn_from(ui, i);
            let c = &camera;
            let eye = eye_of(c);
            if i != self.look.at {
                ui.within(*area, |ui| self.view_buttons(ui, i, *area, top_of(whole, *area)));
            }
            let lies_in_it = |ui: &mut Ui| {
                self.camera_frame(ui, i, *area);
                self.cut_marks(ui, i, *area, c);
                self.snap_marks(ui, i, *area, c, eye.grid());
                self.mirror_marks(ui, i, *area, c);
                self.crossing_marks(ui, *area, c, parts);
                self.mirror_plane_marks(ui, *area, c, parts);
                self.loop_marks(ui, *area, c, parts);
                self.section_marks(ui, *area, c, parts);
                self.marks(ui, i, *area, top_of(whole, *area), c, parts);
                let row = if i == self.look.at { self.brushing.row } else { 0.0 };
                self.words(
                    ui,
                    i,
                    *area,
                    top_of(whole, *area) + 4.0 + row,
                    c,
                    eye.grid(),
                    parts.less,
                );
                self.handles(ui, i, *area, c, parts);
                self.ruler_marks(ui, i, *area, c);
                self.fault_marks(ui, i, *area, c);
                if i == self.look.at {
                    self.gizmo_marks(ui, *area, c, parts);
                    self.tool_marks(ui, *area, c);
                    self.pressed_keys(ui, *area);
                }
                if views.len() > 1 && i == self.look.at {
                    ui.framed(*area, Color::NONE, t::AMBER.thin(0.6), 0.0);
                }
            };
            ui.within(*area, |ui| ui.beneath(floats, lies_in_it));
            let (parts, hidden) = self.drawn_in(i, parts);
            let mut rendering = self.rendering(i, &hidden, &parts);
            let look = &self.look.views[i];
            let lens = self.lens_of(i);
            let blurs = lens.filter(|_| look.lens_blur);
            if let Some(rendering) = &mut rendering {
                // it goes by what a pixel shows sharp, and would draw that into the blur
                rendering.denoise &= blurs.is_none();
            }
            let shown = Shown {
                parts,
                hidden,
                picked: self.now.picked.clone(),
                active: self.now.active.clone().filter(|a| self.is_picked.contains(a)),
                hover: self
                    .picking
                    .lit()
                    .cloned()
                    .filter(|h| i == self.look.at && !self.is_picked.contains(h)),
                eye,
                colors: look.shading == Shading::Color,
                by_material: look.shading == Shading::Color && look.solid.has("color_by", "material"),
                cavity: cavity(&look.solid),
                shine: shine(&look.solid),
                wires: (look.solid.is("wires") && look.overlays).then(|| look.solid.number("wires_opacity") as f32),
                // the grid of the work plane is in its place
                grid: look.grid && look.overlays && self.now.scene.plane().is_none(),
                axes: look.axes && look.overlays,
                stripes: look.stripes && look.overlays,
                sides: look.sides && look.overlays,
                lens: blurs,
                peaking: lens.filter(|_| look.peaking && look.overlays),
                masked: self.masked().filter(|_| look.overlays),
                // light goes its own way there
                xray: (look.xray && look.shading != Shading::Rendered).then_some(look.clear as f32),
                rendering,
            };
            let on_screen = ui.px(*area); // a pixel more or less, and all of it would be blurred
            self.drawn
                .push((shown, [on_screen.w, on_screen.h].map(|s| (s as u32).max(1))));
        }
    }

    fn header(&mut self, ui: &mut Ui, view: Rect) {
        let mut bar = rect(view.x, view.y, view.w, 40.0).shrink(8.0, 0.0);
        bar.left(LEAD - 8.0);
        for (id, icon) in [
            ("solid_options", "tria_down"),
            ("shade_rendered", "shading_rendered"),
            ("shade_color", "shading_texture"),
            ("shade_solid", "shading_solid"),
            ("toggle_grid", "grid"),
            ("toggle_snap", "magnet"),
        ] {
            let r = bar.cut_right(36.0).center(32.0, 32.0);
            self.tool_button(ui, r, id, icon);
        }
        if self.grabs().is_some() {
            let r = bar.cut_right(36.0).center(32.0, 32.0);
            self.tool_button(ui, r, "see_through", "restrict_select_off");
        }
        // in what is left; they fold up when that is little
        let menus = [
            "View", "Navigate", "Overlays", "Select", "Tools", "Snap", "Add", "Object", "Camera",
        ];
        self.menus(ui, &mut bar, &menus);
    }

    /// While a field waits for a click on an object: which one it would get.
    fn drops(&mut self, ui: &mut Ui, view: Rect) {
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
        let text = match self.picking.lit() {
            Some(object) => format!("{what}: {}", self.now.scene.label(object)),
            None => format!("{what}: click an object. Escape leaves it as it is"),
        };
        let w = ui.width(&text, Face::Plain, t::BODY) + 16.0;
        let r = rect(mouse[0] + 14.0, mouse[1] + 16.0, w, 24.0);
        ui.framed(r, t::APP, t::AMBER, t::RADIUS);
        ui.label(r.shrink(8.0, 0.0), &text, Face::Plain, t::BODY, t::TEXT);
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
