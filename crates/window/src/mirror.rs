// SPDX-License-Identifier: GPL-3.0-or-later
//! Mirror Across: the planes it can go over are drawn where the tools have their pivot, until a key says which.
//! And the plane of a mirrored part, while that step is picked: its arrow takes it along.

use std::sync::Arc;

use orrastra_core::{Ask, Axes, Camera, MirrorPlane, Pivot, State, command, mirror_plane};
use orrastra_scene::{Map, Rotation, STILL, Time, Turn, V3, Value, flipped, unit, way};
use orrastra_tools::{Drag, Hold, Speaks, tool};
use orrastra_ui::{Button, Cursor, Rect, Touch, Ui, theme as t};
use orrastra_view::Parts;

use crate::Inside;
use crate::cutting::draws_face;
use crate::grab::part_of;
use crate::overlays::{X, Y, Z, line_on_screen};
use crate::view::pointer;

/// What would be mirrored, as the scene was when it was asked.
#[derive(Default)]
pub(crate) struct Mirror(Option<(Arc<State>, Option<Hold>)>);

/// The plane of the mirror that is picked, in one version of the scene.
#[derive(Default)]
pub(crate) struct Plane {
    of: Option<(Arc<State>, Time, Option<MirrorPlane>)>,
    lit: bool,
}

/// Where that plane is drawn.
struct Stands {
    /// Beside the middle of the part, on the plane.
    middle: V3,
    /// By columns; the third is the way it faces.
    axes: Turn,
    half: f64,
    /// As long as an arrow is on screen.
    tip: V3,
}

fn beside(at: V3, way: V3, far: f64) -> V3 {
    std::array::from_fn(|i| at[i] + way[i] * far)
}

impl Inside {
    /// X, Y or Z does it, with Shift to a copy. Any other click or Escape leaves it.
    pub(crate) fn mirror_keys(&mut self, ui: &mut Ui, view: bool) {
        if !self.look.mirrors {
            self.mirror.0 = None;
            return;
        }
        if !view || ui.focus.is_some() {
            return;
        }
        if self.now.picked.is_empty() {
            self.look.mirrors = false;
            return self.desk.tell("Nothing is picked", true);
        }
        if !self.mirror.0.as_ref().is_some_and(|(of, _)| Arc::ptr_eq(of, &self.now)) {
            let hold = tool("rotate").and_then(|tool| self.hold_of(self.now.picked.clone(), &tool)());
            self.mirror.0 = Some((self.now.clone(), hold));
        }
        for axis in ["X", "Y", "Z"] {
            for (key, copy) in [(axis.to_owned(), false), (format!("Shift+{axis}"), true)] {
                if ui.key(&key) {
                    self.look.mirrors = false;
                    self.mirror_over(axis, copy);
                    return ui.again(0.0);
                }
            }
        }
        if ui.key("Escape") || ui.pressed(Button::Left) || ui.pressed(Button::Right) {
            self.look.mirrors = false;
            ui.again(0.0);
        }
    }

    fn mirror_over(&self, axis: &str, copy: bool) {
        let Some((_, Some(hold))) = &self.mirror.0 else { return };
        let Some(Ok(objects)) = command("mirror").map(|c| self.not_hidden(c)) else {
            return;
        };
        let mut args = vec![("axis", Value::from(axis)), ("copy", copy.into())];
        args.extend(objects.map(|objects| ("objects", objects)));
        match hold.speaks {
            _ if !hold.local => {}
            Speaks::These(degrees) => {
                args.extend([("orientation", "AXES".into()), ("axes", degrees.into())]);
            }
            Speaks::Own | Speaks::Gimbal => args.push(("orientation", "LOCAL".into())),
        }
        if self.look.pivot_at.is_some() || self.look.handling.pivot != Pivot::Individual {
            args.push(("about", hold.middle.into()));
        }
        self.desk.ask(Ask {
            id: "mirror".into(),
            args: args.into_iter().map(|(name, value)| (name.into(), value)).collect(),
            drag: None,
        });
    }

    pub(crate) fn mirror_marks(&self, ui: &mut Ui, i: usize, view: Rect, camera: &Camera) {
        const HALF: f64 = 80.0; // points
        let Some((_, Some(hold))) = self
            .mirror
            .0
            .as_ref()
            .filter(|_| self.look.mirrors && i == self.look.at)
        else {
            return;
        };
        let turn = if hold.local { hold.axes } else { STILL };
        let size = HALF * 2.0 / f64::from(view.h.max(1.0)) * camera.half_at(hold.middle);
        let place = |p: V3| -> V3 {
            let to = way(&turn, p.map(|x| x * size));
            std::array::from_fn(|k| hold.middle[k] + to[k])
        };
        for (axis, color) in [X, Y, Z].into_iter().enumerate() {
            let corner = |[a, b]: [f64; 2]| {
                let mut p = [0.0; 3];
                (p[(axis + 1) % 3], p[(axis + 2) % 3]) = (a, b);
                place(p)
            };
            let around = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(corner);
            for k in 0..4 {
                if let Some([a, b]) = line_on_screen(camera, view, [around[k], around[(k + 1) % 4]]) {
                    ui.line(a, b, 2.0, color);
                }
            }
        }
    }

    pub(crate) fn mirror_says(&self) -> Option<[String; 2]> {
        let axes = match self.look.handling.axes {
            Axes::Global => "",
            _ => ", as the tools have it",
        };
        self.look.mirrors.then(|| {
            let keys = format!("X Y Z: across that axis{axes}   Shift+X: a copy   Escape: leave it");
            ["Mirror".to_owned(), keys]
        })
    }

    fn keep_plane(&mut self) {
        let time = self.time();
        let same = |(now, at, _): &(Arc<State>, Time, _)| Arc::ptr_eq(now, &self.now) && *at == time;
        if !self.plane.of.as_ref().is_some_and(same) {
            self.plane.of = Some((self.now.clone(), time, mirror_plane(&self.now, time)));
        }
    }

    fn plane_stands(&self, view: Rect, camera: &Camera, parts: &Parts) -> Option<Stands> {
        const ARROW: f64 = 70.0; // points
        let plane = self.plane.of.as_ref()?.2.as_ref()?;
        let (low, high) = Parts::bounds([part_of(parts, &plane.object)?].into_iter())?;
        let middle: V3 = std::array::from_fn(|i| 0.5 * (low[i] + high[i]));
        let far: f64 = (0..3).map(|i| (middle[i] - plane.at[i]) * plane.out[i]).sum();
        let middle = beside(middle, plane.out, -far);
        let half = 0.6 * (0..3).map(|i| high[i] - low[i]).fold(0.0, f64::max);
        // one side of it lies as the thing it mirrors does
        let along = self.edit_way(plane);
        let y = unit(std::array::from_fn(|i| {
            plane.out[(i + 1) % 3] * along[(i + 2) % 3] - plane.out[(i + 2) % 3] * along[(i + 1) % 3]
        }))?;
        let x =
            std::array::from_fn(|i| y[(i + 1) % 3] * plane.out[(i + 2) % 3] - y[(i + 2) % 3] * plane.out[(i + 1) % 3]);
        let long = ARROW * 2.0 / f64::from(view.h.max(1.0)) * camera.half_at(middle);
        Some(Stands {
            middle,
            axes: flipped(&[x, y, plane.out]),
            half,
            tip: beside(middle, plane.out, long),
        })
    }

    /// That axis of the object which lies best in the plane.
    fn edit_way(&self, plane: &MirrorPlane) -> V3 {
        let parts = self.parts.get();
        let place = part_of(&parts, &plane.object).map(|p| p.place);
        let off = |way: &V3| (0..3).map(|i| way[i] * plane.out[i]).sum::<f64>().abs();
        let all = flipped(&STILL).map(|own| place.and_then(|p| unit(p.way(own))).unwrap_or(own));
        all.into_iter()
            .min_by(|a, b| off(a).total_cmp(&off(b)))
            .expect("there are three")
    }

    /// Takes the mouse when it is on the arrow. True when it is.
    pub(crate) fn mirror_grip(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts) -> bool {
        const NEAR: f32 = 9.0; // points
        self.keep_plane();
        self.plane.lit = false;
        let free = touch.hover && !ui.something_open() && self.form.is_none() && self.picking.start.is_none();
        let free = free && self.drag.is_none() && self.look.aim.is_none() && !self.look.plays;
        let Some(mouse) = ui.mouse().filter(|_| free) else {
            return false;
        };
        let camera = self.look.view().camera;
        let Some(stands) = self.plane_stands(view, &camera, parts) else {
            return false;
        };
        let Some([a, b]) = line_on_screen(&camera, view, [stands.middle, stands.tip]) else {
            return false;
        };
        let (to, from) = ([b[0] - a[0], b[1] - a[1]], [mouse[0] - a[0], mouse[1] - a[1]]);
        let long = (to[0] * to[0] + to[1] * to[1]).max(1.0);
        let part = ((to[0] * from[0] + to[1] * from[1]) / long).clamp(0.0, 1.0);
        if (from[0] - part * to[0]).hypot(from[1] - part * to[1]) > NEAR {
            return false;
        }
        self.plane.lit = true;
        self.picking.hover = None;
        ui.asks.cursor = Cursor::Grab;
        if touch.pressed && ui.pressed(Button::Left) {
            self.holds_mirror(ui, Some(mouse));
        }
        true
    }

    /// The hand has the plane of the mirror that is picked. Without `from` no button is down.
    pub(crate) fn holds_mirror(&mut self, ui: &mut Ui, from: Option<[f32; 2]>) {
        self.keep_plane();
        let camera = self.look.view().camera;
        let stands = self.plane_stands(self.view_area, &camera, &self.parts.get());
        let plane = self.plane.of.as_ref().and_then(|of| of.2.as_ref());
        let (Some(stands), Some(plane), Some(tool)) = (stands, plane, tool("move_mirror")) else {
            return self.desk.tell("Pick a mirror in the list of steps first", true);
        };
        let mut given = Map::default();
        given.set("node", Value::Text(plane.step.clone()));
        let hold = Hold {
            given,
            middle: stands.middle,
            axes: stands.axes,
            speaks: Speaks::These(Rotation::of(&stands.axes)),
            local: true,
            snapping: self.look.handling.snapping,
            ..Hold::default()
        };
        let here = self.view_is_here();
        let inside = from.or(ui.mouse().filter(|m| here && self.view_area.has(*m)));
        let start = pointer(ui, self.view_area, inside.unwrap_or(self.view_area.middle()));
        let object = plane.object.clone();
        let mut run = self.starts(ui, tool, hold, start);
        run.inside = inside.is_some();
        run.pressed = from.is_some();
        run.held = Arc::new([object].into_iter().collect());
        self.drag = Some(run);
        if !here {
            self.desk.wake(); // for the window with the view
        }
    }

    /// The planes that a cut is mirrored across while it is made.
    fn cut_planes(&self, parts: &Parts) -> Option<Vec<Stands>> {
        let run = self.drag.as_ref().filter(|run| !draws_face(run))?;
        let asked = run.drag.asked()?;
        let across = asked.text("mirror").filter(|m| ***m != *"none")?;
        let on = asked.get("on").and_then(Value::list).and_then(<[_]>::first);
        let on = on.and_then(|on| on.map()?.text("object").cloned());
        let object = on.or_else(|| self.now.active.clone())?;
        let part = part_of(parts, &object)?;
        let (low, high) = Parts::bounds([part].into_iter())?;
        let half = 0.6 * (0..3).map(|i| high[i] - low[i]).fold(0.0, f64::max);
        let origin = self.now.scene.objects().get(&object)?.transform().origin;
        let middle = part.place.point(origin);
        let own = flipped(&STILL).map(|own| unit(part.place.way(own)));
        let all = ["x", "y", "z"].into_iter().enumerate();
        let all = all.filter(|(_, axis)| across.contains(axis)).map(|(k, _)| {
            let [x, y, out] = [(k + 1) % 3, (k + 2) % 3, k].map(|k| own[k]);
            let (axes, tip) = (flipped(&[x?, y?, out?]), middle);
            Some(Stands {
                middle,
                axes,
                half,
                tip,
            })
        });
        all.collect()
    }

    fn outline_plane(ui: &mut Ui, view: Rect, camera: &Camera, stands: &Stands) {
        let [x, y, _] = flipped(&stands.axes);
        let corner = |a: f64, b: f64| beside(beside(stands.middle, x, a * stands.half), y, b * stands.half);
        let all = [
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ];
        for k in 0..4 {
            if let Some([a, b]) = line_on_screen(camera, view, [all[k], all[(k + 1) % 4]]) {
                ui.line(a, b, 3.5, t::APP.thin(0.45));
                ui.line(a, b, 1.5, t::TEXT);
            }
        }
    }

    pub(crate) fn mirror_plane_marks(&mut self, ui: &mut Ui, view: Rect, camera: &Camera, parts: &Parts) {
        for stands in self.cut_planes(parts).unwrap_or_default() {
            Self::outline_plane(ui, view, camera, &stands);
        }
        self.keep_plane();
        let Some(stands) = self.plane_stands(view, camera, parts) else {
            return;
        };
        let held = self.drag.as_ref().is_some_and(|run| is_mirror(&run.drag));
        let [x, y, out] = flipped(&stands.axes);
        Self::outline_plane(ui, view, camera, &stands);
        let color = if held || self.plane.lit { t::VALUE } else { X };
        let long: f64 = (0..3).map(|i| (stands.tip[i] - stands.middle[i]) * out[i]).sum();
        let back = beside(stands.middle, out, 0.75 * long);
        for line in [
            [stands.middle, stands.tip],
            [beside(back, x, 0.12 * long), stands.tip],
            [beside(back, x, -0.12 * long), stands.tip],
            [beside(back, y, 0.12 * long), stands.tip],
            [beside(back, y, -0.12 * long), stands.tip],
        ] {
            if let Some([a, b]) = line_on_screen(camera, view, line) {
                ui.line(a, b, 5.0, t::APP.thin(0.45));
                ui.line(a, b, 2.5, color);
            }
        }
    }

    /// What the bar below says while it is moved.
    pub(crate) fn mirror_moves_says(&self, drag: &Drag, pressed: bool) -> Option<String> {
        let keep = if pressed { "Let go" } else { "Click, Enter" };
        let snap = match self.look.handling.snapping.on {
            true => "Ctrl: don't snap",
            false => "Ctrl: snap, steps",
        };
        is_mirror(drag).then(|| format!("{keep}: keep   Escape: back   Digits: exact   {snap}   Shift: fine"))
    }
}

fn is_mirror(drag: &Drag) -> bool {
    drag.tool().command.id == "move_mirror"
}
