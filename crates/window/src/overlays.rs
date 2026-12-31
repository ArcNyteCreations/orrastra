// SPDX-License-Identifier: GPL-3.0-or-later
//! What lies over the picture of the 3D view: words, the origins, the empties and the 3D cursor.

use orrastra_core::{Camera, Tool};
use orrastra_scene::{Name, Places, V3};
use orrastra_ui::{Color, Face, Quad, Rect, Ui, rect, theme as t};
use orrastra_view::{Empty, Parts};

use crate::Inside;
use crate::view::pointer;

pub(crate) const X: Color = Color::hex(0xff3352);
pub(crate) const Y: Color = Color::hex(0x8bdc00);
pub(crate) const Z: Color = Color::hex(0x2890ff);

impl Inside {
    /// Where the origins of what is picked stand, and whether it is the active object's. No more than `most`.
    pub(crate) fn origins(&self, most: usize, which: impl Fn(&Name) -> bool) -> Vec<(V3, bool)> {
        let (scene, active) = (&self.now.scene, self.now.active.as_ref());
        let mut places = Places::new(scene);
        let picked = self.now.picked.iter().filter(|id| which(id)).take(most);
        let one = |id: &Name| Some((places.frame(id, scene.objects().get(id)?).at, active == Some(id)));
        picked.filter_map(one).collect()
    }

    /// What Blender writes in the corner.
    pub(crate) fn words(&mut self, ui: &mut Ui, view: Rect) {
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

    /// What has no shape: the empties, the names of what is lost, the origins of what is picked, and the 3D cursor.
    pub(crate) fn marks(&self, ui: &mut Ui, view: Rect, parts: &Parts) {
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
        for part in parts.all.iter() {
            for (name, at) in &part.shape.lost {
                if let Some([x, y]) = on_screen(camera, view, part.place.point(*at)) {
                    let text = format!("{name} is lost");
                    ui.write(x + 9.0, y - 7.0, &text, Face::Plain, t::SMALL, t::APP.thin(0.8));
                    ui.write(x + 8.0, y - 8.0, &text, Face::Plain, t::SMALL, t::WARNING);
                }
            }
        }
        const MOST: usize = 2000; // so many dots say nothing more
        for (at, active) in self.origins(MOST, |_| true) {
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
}

/// Where a point of the scene is in the window. None when it is behind the person.
pub(crate) fn on_screen(camera: &Camera, view: Rect, at: V3) -> Option<[f32; 2]> {
    let ([x, y, far], half) = (camera.place(at), f64::from(view.h) / 2.0);
    let [mx, my] = view.middle().map(f64::from);
    (camera.flat || far > 1e-3).then_some([(mx + x * half) as f32, (my - y * half) as f32])
}

/// The lines that stand for an empty, in meters.
pub(crate) fn lines_of(empty: &Empty) -> impl Iterator<Item = [V3; 2]> {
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
