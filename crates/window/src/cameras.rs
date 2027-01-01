// SPDX-License-Identifier: GPL-3.0-or-later
//! Looking through a camera of the scene: where the view goes for it, and what lies over its picture. The view draws every lens as
//! one that bends nothing; the picture engine has them all.

use orrastra_core::{Ask, Camera, Viewing};
use orrastra_nodes::camera::{self, CAMERA, Shot};
use orrastra_nodes::{Data, Time, Want, places};
use orrastra_scene::{Matrix, Name, Scene, V3, Value};
use orrastra_ui::{Face, Rect, Ui, rect, theme as t};
use orrastra_view::{Iris, Projection, View, through};

use crate::Inside;
use crate::navigate::place_object;

/// What a camera that sees more than a straight lens can show is drawn with, half its picture's height at distance 1.
const WIDEST: f64 = 2.0;
/// Who asks the engine for the paths.
pub(crate) const WHO: &str = "cameras";

/// The camera whose place an object shows.
pub(crate) fn camera_of<'a>(scene: &'a Scene, object: &str) -> Option<&'a Name> {
    let node = scene.objects().get(object)?.node()?;
    let is = *scene.nodes().get(node)?.kind == *CAMERA;
    is.then(|| camera::is_camera(scene, node))?
}

/// The width of a camera's picture over its height, as seen.
fn aspect(scene: &Scene, camera: &Name) -> f64 {
    let node = scene.nodes().get(camera);
    let size = |id| node.and_then(|n| n.setting(id)).cloned().unwrap_or(Value::Int(0));
    camera::aspect(scene, &size("width"), &size("height"))
}

impl Inside {
    /// The object of the camera in use, to look through.
    pub(crate) fn camera_in_use(&self, time: Time) -> Option<Name> {
        let scene = &self.now.scene;
        let camera = camera::in_use(scene, time.frame)?;
        scene.objects_of(&camera).next().cloned()
    }

    /// Has the cameras that views look through worked out.
    pub(crate) fn want_cameras(&mut self) {
        let time = self.time_asked();
        let through = self.look.views.iter().filter_map(|view| view.through.as_ref());
        // and the active one and that in use, which may be put where the view is
        let used = self.camera_in_use(time);
        let objects = through.map(|t| &t.object).chain(&self.now.active).chain(&used);
        let wanted = objects.filter_map(|object| camera_of(&self.now.scene, object).cloned());
        let nodes: Vec<Name> = wanted.collect();
        let wanted = (!nodes.is_empty()).then(|| (self.now.version, time, nodes.clone()));
        if self.cameras_wanted == wanted {
            return;
        }
        let urgency = orrastra_core::Urgency::View;
        let engine = self.desk.engine();
        engine.want(WHO, self.now.version, &self.now.scene, time, urgency, move |_| {
            let want = |node| Want { node, facts: false };
            nodes.into_iter().map(want).collect()
        });
        self.cameras_wanted = wanted;
    }

    /// Where the camera of an object is now, and what it sees. None for what is no camera, and until it is worked out.
    pub(crate) fn shot_of(&self, object: &str, time: Time) -> Option<Shot> {
        let scene = &self.now.scene;
        let node = camera_of(scene, object)?;
        let results = self.desk.engine().results(WHO);
        let want = Want {
            node: node.clone(),
            facts: false,
        };
        match results.all.get(&want)?.data.as_ref()?.first()? {
            Data::CameraPath(path) => Some(path.at(time.frame).carried(&camera::carried(scene, node, time))),
            _ => None,
        }
    }

    /// The camera a view looks through, with the shape of its picture.
    fn seen_through(&self, view: usize) -> Option<(View, f64)> {
        let object = &self.look.views[view].through.as_ref()?.object;
        let shot = self.shot_of(object, self.time())?;
        let aspect = aspect(&self.now.scene, camera_of(&self.now.scene, object)?);
        // its shape is all that counts here
        let size = [(aspect * 4096.0).round().max(1.0) as u32, 4096];
        Some((through(&shot, size, 1.0).ok()?, aspect))
    }

    /// Gives a view that looks through a camera its lens, so that the camera's picture takes the part of this area that it should.
    pub(crate) fn fit_camera(&mut self, view: usize, area: Rect) {
        let Some((seen, aspect)) = self.seen_through(view) else {
            return;
        };
        let part = f64::from(area.h) / f64::from(self.framed(area, aspect, [0.0; 2]).h).max(1.0);
        let camera = &mut self.look.views[view].camera;
        match seen.kind {
            Projection::Eye { half } => camera.spread = half * part,
            Projection::Flat { half, .. } => {
                camera.perspective(false);
                camera.spread = half * part / camera.distance;
            }
            _ => camera.spread = WIDEST * part,
        }
    }

    /// Where a picture of this shape lies in a view. The view looks along the camera's axis, so a lens that is shifted moves the
    /// picture and not the view.
    fn framed(&self, area: Rect, aspect: f64, shift: [f64; 2]) -> Rect {
        let fill = Viewing::of(&self.now.scene).number("fill");
        let h = (f64::from(area.w) / aspect).min(f64::from(area.h)) * fill;
        let w = h * aspect;
        let [x, y] = area.middle().map(f64::from);
        let (x, y) = (x + shift[0] * w - w / 2.0, y - shift[1] * w - h / 2.0);
        rect(x as f32, y as f32, w as f32, h as f32)
    }

    /// Renders make only what is in this box from now on, or all of the picture when it lies outside.
    pub(crate) fn render_region(&mut self, area: Rect, of: Rect) {
        let Some((seen, aspect)) = self.seen_through(self.look.at) else {
            return;
        };
        let frame = self.framed(area, aspect, seen.shift);
        let share = |at: f32, from: f32, long: f32| f64::from(((at - from) / long).clamp(0.0, 1.0));
        let [x0, x1] = [of.x, of.right()].map(|x| share(x, frame.x, frame.w));
        let [y0, y1] = [of.y, of.bottom()].map(|y| share(y, frame.y, frame.h));
        if x0 == x1 || y0 == y1 {
            return self.desk.run("clear_render_region", []);
        }
        let to = [
            ("region", true.into()),
            ("region_x0", x0.into()),
            ("region_y0", y0.into()),
            ("region_x1", x1.into()),
            ("region_y1", y1.into()),
        ];
        self.desk.run("set_render_settings", to);
    }

    /// The frame of the camera's picture, what is outside it darker, and the lines to compose by.
    pub(crate) fn camera_frame(&self, ui: &mut Ui, view: usize, area: Rect) {
        let Some((seen, aspect)) = self.seen_through(view) else {
            return;
        };
        let viewing = Viewing::of(&self.now.scene);
        let frame = self.framed(area, aspect, seen.shift);
        ui.say(
            orrastra_ui::Id::of(("camera frame", view)),
            orrastra_ui::accesskit::Role::Figure,
            "The camera's picture",
            frame,
            |_| {},
        );
        let around = |ui: &mut Ui, r: Rect, dark: f64| {
            if dark <= 0.0 {
                return;
            }
            let color = t::APP.thin(dark as f32);
            let (top, bottom) = (
                r.y.clamp(area.y, area.bottom()),
                r.bottom().clamp(area.y, area.bottom()),
            );
            ui.fill(rect(area.x, area.y, area.w, top - area.y), color, 0.0);
            ui.fill(rect(area.x, bottom, area.w, area.bottom() - bottom), color, 0.0);
            ui.fill(rect(area.x, top, (r.x - area.x).max(0.0), bottom - top), color, 0.0);
            let right = r.right().min(area.right());
            ui.fill(rect(right, top, area.right() - right, bottom - top), color, 0.0);
        };
        around(ui, frame, viewing.number("surround"));
        let at = |x: f64, y: f64| [frame.x + frame.w * x as f32, frame.y + frame.h * y as f32];
        let part = |[a, b, c, d]: [f64; 4]| {
            let ([x, y], [right, bottom]) = (at(a, b), at(c, d));
            rect(x, y, right - x, bottom - y)
        };
        let edge = |ui: &mut Ui, r: Rect, color| {
            let (right, bottom) = (r.right(), r.bottom());
            for (a, b) in [
                ([r.x, r.y], [right, r.y]),
                ([right, r.y], [right, bottom]),
                ([right, bottom], [r.x, bottom]),
                ([r.x, bottom], [r.x, r.y]),
            ] {
                ui.line(a, b, 1.0, color);
            }
        };
        let lines = t::TEXT.thin(viewing.number("guide_strength") as f32);
        for [a, b, c, d] in viewing.guides(aspect) {
            ui.line(at(a, b), at(c, d), 1.0, lines);
        }
        for one in viewing.safe() {
            edge(ui, part(one), lines);
        }
        if let Some(crop) = viewing.crop(aspect) {
            edge(ui, part(crop), t::AMBER);
        }
        let render = |id| self.now.scene.render_setting(id);
        if *render("region") == true.into() {
            let ends = ["region_x0", "region_y0", "region_x1", "region_y1"];
            edge(ui, part(ends.map(|id| render(id).number().unwrap_or(0.0))), t::WARNING);
        }
        if viewing.is("border") {
            edge(ui, frame, t::TEXT.thin(0.8));
        }
        if viewing.is("say")
            && let Some(through) = &self.look.views[view].through
        {
            let name = self.now.scene.label(&through.object);
            ui.write(
                frame.x + 2.0,
                frame.bottom() + 4.0,
                name,
                Face::Plain,
                t::SMALL,
                t::TEXT,
            );
        }
    }

    /// The opening of the lens that a view looks through, if anything is blurred by it.
    pub(crate) fn lens_of(&self, view: usize) -> Option<Iris> {
        let (seen, _) = self.seen_through(view)?;
        let straight = matches!(seen.kind, Projection::Eye { .. } | Projection::Flat { .. });
        seen.iris.filter(|_| straight)
    }

    /// The edges of the plane on which the camera of this object is sharp, as far as its picture goes.
    pub(crate) fn focus_plane(&self, object: &Name) -> Option<Vec<[V3; 2]>> {
        let scene = &self.now.scene;
        let shot = self.shot_of(object, self.time())?;
        let high = 1.0 / aspect(scene, camera_of(scene, object)?);
        let size = [4096, (high * 4096.0).round().max(1.0) as u32];
        let seen = through(&shot, size, 1.0).ok()?;
        let Iris { focus, lean, .. } = seen.iris?;
        let [right, up, back] = seen.axes;
        let corner = |x: f64, y: f64| {
            let ray = seen.ray(size, [x, y].map(|k| k * 4096.0))?;
            let along = |way: [f64; 3], of: [f64; 3]| (0..3).map(|k| way[k] * of[k]).sum::<f64>();
            let from = std::array::from_fn(|k| ray.from[k] - seen.at[k]);
            // where its height over the plane ends
            let over = |p: V3| focus + lean[0] * along(right, p) + lean[1] * along(up, p) + along(back, p);
            let falls = over([0.0; 3]) - over(ray.way);
            let far = (falls > 1e-6).then(|| over(from) / falls)?;
            Some(std::array::from_fn(|k| ray.from[k] + ray.way[k] * far))
        };
        let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, high], [0.0, high]].map(|[x, y]| corner(x, y));
        let [Some(a), Some(b), Some(c), Some(d)] = corners else {
            return None;
        };
        Some(vec![[a, b], [b, c], [c, d], [d, a]])
    }

    /// What this quick view leaves out of the lens.
    pub(crate) fn lens_left_out(&self, view: usize) -> Option<&'static str> {
        let (seen, _) = self.seen_through(view)?;
        let straight = matches!(seen.kind, Projection::Eye { .. } | Projection::Flat { .. });
        let bends = seen.bend != Default::default();
        (!straight || bends).then_some("Its lens is drawn straight here")
    }

    /// Puts an object where the view is. A camera goes there with all that its nodes add to the place of its object.
    pub(crate) fn place_seen(&self, object: &Name, to: &Camera, drag: Option<u64>) -> Ask {
        let time = self.time();
        let to = {
            let [right, up, back] = to.axes();
            Matrix {
                turn: std::array::from_fn(|k| [right[k], up[k], back[k]]),
                at: to.eye(),
            }
        };
        let shows = || {
            let back = self.shot_of(object, time)?.frame().back()?;
            let frame = places(&self.now.scene, time).frame(object)?;
            Some(to.of(&back.of(&frame)))
        };
        place_object(object, &shows().unwrap_or(to), drag)
    }
}
