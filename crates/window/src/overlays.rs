// SPDX-License-Identifier: GPL-3.0-or-later
//! What lies over the picture of the 3D view: words, the origins, the empties and the 3D cursor.

use orrastra_core::{Camera, Kinds, command};
use orrastra_nodes::light::{Light, Shines};
use orrastra_nodes::places;
use orrastra_scene::{Name, V3};
use orrastra_ui::{Button, Color, Face, Id, Quad, Rect, Ui, accesskit::Role, rect, theme as t};
use orrastra_view::{BOUNDS, Empty, Parts, UNLOADED};

use crate::Inside;

pub(crate) const X: Color = Color::hex(0xff3352);
pub(crate) const Y: Color = Color::hex(0x8bdc00);
pub(crate) const Z: Color = Color::hex(0x2890ff);

/// Around what a click would pick, as the picture has it.
pub(crate) const HOVER: Color = Color::hex(0x73bfff);

impl Inside {
    /// The keys and buttons that are down, for who watches. Not while text is typed.
    pub(crate) fn pressed_keys(&mut self, ui: &mut Ui, area: Rect) {
        const STAYS: f64 = 0.8;
        if !self.look.keys {
            return;
        }
        let mut all: Vec<&str> = vec![];
        let held = [
            (ui.input.ctrl, "Ctrl"),
            (ui.input.shift, "Shift"),
            (ui.input.alt, "Alt"),
        ];
        all.extend(held.iter().filter(|h| h.0).map(|h| h.1));
        if ui.focus.is_none() {
            let names = ["Control", "Shift", "Alt", "Super", "Meta"];
            let keys = ui.input.down.iter().filter(|k| !names.iter().any(|n| k.starts_with(n)));
            all.extend(keys.map(|k| k.strip_prefix("Digit").unwrap_or(k)));
        }
        let buttons = [
            (Button::Left, "Left mouse"),
            (Button::Middle, "Middle mouse"),
            (Button::Right, "Right mouse"),
        ];
        all.extend(buttons.iter().filter(|b| ui.held(b.0)).map(|b| b.1));
        let now = ui.input.time;
        if !all.is_empty() {
            self.pressed = (all.join(" + "), now);
        }
        // a tap is over before anyone can read it
        let left = self.pressed.1 + STAYS - now;
        if self.pressed.0.is_empty() || left <= 0.0 {
            return;
        }
        ui.again(left);
        let text = self.pressed.0.clone();
        let w = ui.width(&text, Face::Strong, 20.0) + 28.0;
        let r = rect(area.x + 18.0, area.bottom() - 64.0, w, 44.0);
        ui.framed(r, t::APP.thin(0.85), t::TEXT_FAINT, t::PANEL_RADIUS);
        ui.centered(r, &text, Face::Strong, 20.0, t::VALUE);
    }

    /// What Blender writes in the corner of a view, `top` points down.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn words(
        &mut self,
        ui: &mut Ui,
        i: usize,
        area: Rect,
        top: f32,
        camera: &Camera,
        grid: f64,
        less: [usize; 2],
    ) {
        let look = &self.look.views[i];
        let side = camera.is_from().unwrap_or(if camera.flat { "" } else { "User" });
        let kind = if camera.flat { "Orthographic" } else { "Perspective" };
        let mut counts = false;
        let mut lines = vec![format!("{side} {kind}").trim().to_owned()];
        if i == self.look.at {
            lines.push(self.now.name());
            if let Some(object) = &self.now.active {
                lines[1] += &format!(" | {}", self.now.scene.label(object));
            }
        }
        if look.grid && look.overlays {
            lines.push(format!("Grid {}", length(grid)));
        }
        if look.counts && look.overlays {
            let scene = &self.now.scene;
            lines.push(format!("Objects {} / {}", self.now.picked.len(), scene.objects().len()));
            lines.push(format!("Nodes {} / {}", self.now.nodes.len(), scene.nodes().len()));
            lines.push(format!("Frame {}", self.time().frame));
            counts = i == self.look.at;
        }
        let sizes = i == self.look.at && look.sizes && look.overlays;
        if counts {
            let numbers = self.numbers_say(ui);
            if !numbers.is_empty() {
                let at = rect(
                    area.x + 18.0,
                    area.y + top + lines.len() as f32 * 17.0,
                    200.0,
                    numbers.len() as f32 * 17.0,
                );
                ui.say(Id::of("statistics"), Role::Label, &numbers.join(", "), at, |_| {});
            }
            lines.extend(numbers);
        }
        if let Some(node) = self.canvases.previewed() {
            lines.push(format!("Preview: {}", self.now.scene.title(node)));
        }
        if sizes {
            lines.extend(self.sizes_say());
        }
        if i == self.look.at && self.grabs().is_some() {
            let hidden = self.grab.away.1.len();
            let key = command("show_all").map_or("", |c| self.chosen.key(c));
            lines.extend(self.left_out_marks());
            if hidden > 0 {
                lines.push(format!("Hidden points, edges, faces: {hidden}   {key}: show"));
            }
        }
        // the bar at the bottom says it too, but in the main window only
        if i == self.look.at && self.window != 0 && self.chosen.is("mouse_hints") {
            let keys = self.tool_says().map(|[_, keys]| keys);
            lines.extend(keys.or(self.picking_says().map(str::to_owned)));
        }
        let lines = lines.into_iter().map(|line| (line, t::TEXT));
        let told = self.told.get();
        let [old, none] = told.objects;
        let [partly, unread] = less;
        let partly = partly.saturating_sub(told.lacks.objects);
        let why = match told.waits_for_frames {
            true => "not simulated yet",
            false => "a node failed",
        };
        if i == self.look.at
            && let Some(lacks) = told.lacks.said()
        {
            let at = rect(area.x + 18.0, area.y + top, 200.0, 17.0);
            ui.say(Id::of("lacks"), Role::Label, &lacks, at, |_| {});
        }
        let failed = [
            told.lacks.said(),
            (old > 0).then(|| format!("{old} shown as before: {why}")),
            (none > 0).then(|| format!("{none} not shown: {why}")),
            (unread > 0).then(|| format!("{unread} not shown: what a node made can't be drawn")),
            (partly > 0).then(|| {
                format!("{partly} shown in part: too much for the view, or a node in an asset is not here yet")
            }),
        ];
        let late = self.rendered_late(ui, i);
        if !late.is_empty() {
            ui.say(Id::of(("rendered late", i)), Role::Status, "Rendered", area, |n| {
                n.set_value(late.join(". "))
            });
        }
        let failed = failed.into_iter().flatten().chain(late).map(|line| (line, t::WARNING));
        for (i, (line, color)) in lines.chain(failed).chain(self.view_signs(i)).enumerate() {
            let y = area.y + top + i as f32 * 17.0;
            ui.write(area.x + 19.0, y + 1.0, &line, Face::Plain, t::SMALL, t::APP.thin(0.8));
            ui.write(area.x + 18.0, y, &line, Face::Plain, t::SMALL, color);
        }
    }

    /// The names of objects, where there is room for them.
    fn names(
        &self,
        ui: &mut Ui,
        i: usize,
        area: Rect,
        free: impl Fn([f32; 2]) -> bool,
        camera: &Camera,
        parts: &Parts,
    ) {
        const LOOKS: usize = 20_000;
        const MOST: usize = 300;
        let (look, shows) = (&self.look.views[i], self.shows(i));
        let shapes = parts.all.iter().filter(|_| look.shows.shapes);
        let shapes = shapes.map(|p| (&p.object, p.place.at));
        let empties = parts.empties.iter().filter(|e| shows_empty(look.shows, e));
        let all = shapes.chain(empties.map(|e| (&e.object, e.frame.at)));
        let mut taken = std::collections::HashSet::new();
        for (object, at) in all.take(LOOKS).filter(|(o, _)| shows(o)) {
            let Some([x, y]) = on_screen(camera, area, at).filter(|p| free(*p)) else {
                continue;
            };
            let (row, from) = ((y / 16.0) as i32, (x / 40.0) as i32);
            let name = self.now.scene.label(object);
            let long = (name.chars().count() as i32 * 7 + 20) / 40;
            if (from..=from + long).any(|c| taken.contains(&(row, c))) {
                continue;
            }
            taken.extend((from..=from + long).map(|c| (row, c)));
            ui.write(x + 9.0, y - 5.0, name, Face::Plain, t::SMALL, t::APP.thin(0.8));
            ui.write(x + 8.0, y - 6.0, name, Face::Plain, t::SMALL, t::TEXT);
            if taken.len() > MOST * 4 {
                break;
            }
        }
    }

    /// What has no shape: the empties, the names of what is lost, the origins of what is picked, names and the 3D cursor.
    pub(crate) fn marks(&self, ui: &mut Ui, i: usize, area: Rect, top: f32, camera: &Camera, parts: &Parts) {
        let (look, shows) = (&self.look.views[i], self.shows(i));
        let line = |ui: &mut Ui, ends: [V3; 2], wide: f32, color: Color| {
            if let Some([a, b]) = line_on_screen(camera, area, ends) {
                ui.line(a, b, wide, color);
            }
        };
        let empties = parts.empties.iter().filter(|e| shows_empty(look.shows, e));
        let through = look.through.as_ref().map(|t| &t.object); // that one is where the eye is
        for empty in empties.filter(|e| shows(&e.object) && through != Some(&e.object)) {
            let color = match () {
                () if self.now.active.as_ref() == Some(&empty.object) && self.is_picked.contains(&empty.object) => {
                    t::VALUE
                }
                () if self.is_picked.contains(&empty.object) => t::AMBER,
                () if self.picking.lit() == Some(&empty.object) => HOVER,
                () => t::TEXT_FAINT,
            };
            for ends in lines_of(empty) {
                line(ui, ends, 1.5, color);
            }
            if look.overlays && self.now.active.as_ref() == Some(&empty.object) && *empty.display == *"CAMERA" {
                for ends in self.focus_plane(&empty.object).into_iter().flatten() {
                    line(ui, ends, 1.0, t::VALUE);
                }
            }
        }
        if let Some([x, y]) = self
            .turns_about()
            .filter(|_| i == self.look.at)
            .and_then(|p| on_screen(camera, area, p))
        {
            let ring = Quad::plain(ui.px(rect(x - 5.0, y - 5.0, 10.0, 10.0)), t::APP.thin(0.4)).round(ui.at(5.0));
            ui.quad(ring.border(t::VALUE, ui.at(1.5)));
        }
        if !look.overlays {
            return;
        }
        const MOST: usize = 2000; // so many dots say nothing more
        const LABELS: usize = 200;
        let scene = &self.now.scene;
        // where words and buttons are, dots and names would only be in the way
        let free = |[x, y]: [f32; 2]| {
            let (x, y, side) = (x - area.x, y - area.y - top, area.right() - x);
            area.has([x + area.x, y + area.y + top])
                && y > 0.0
                && (y > 100.0 || x > 240.0)
                && (y > 340.0 || side > 170.0)
        };
        // Where the view shows them. Only what it doesn't show, as it is hidden or has no shape, is worked out here.
        let mut places = places(scene, self.time());
        let mut origin = |id: &Name| parts.origin(id).or_else(|| Some(places.frame(id)?.at));
        if look.origins {
            let at_time = orrastra_nodes::places(scene, self.time());
            for (id, object) in scene.objects().iter().filter(|(id, _)| shows(id)).take(MOST) {
                let Some(at) = origin(id) else {
                    continue;
                };
                let parent = at_time.parent(object).and_then(|p| origin(&p));
                if let Some(parent) = parent {
                    line(ui, [at, parent], 1.0, t::TEXT_FAINT.thin(0.6));
                }
                if let Some([x, y]) = on_screen(camera, area, at).filter(|p| free(*p)) {
                    ui.fill(rect(x - 2.5, y - 2.5, 5.0, 5.0), t::TEXT_SOFT, 2.5);
                }
            }
        }
        for part in parts.all.iter().filter(|p| look.shows.shapes && shows(&p.object)) {
            for (name, at) in &part.shape.lost {
                if let Some([x, y]) = on_screen(camera, area, part.place.point(*at)).filter(|p| free(*p)) {
                    let text = format!("{name} is lost");
                    ui.write(x + 9.0, y - 7.0, &text, Face::Plain, t::SMALL, t::APP.thin(0.8));
                    ui.write(x + 8.0, y - 8.0, &text, Face::Plain, t::SMALL, t::WARNING);
                }
            }
        }
        // a box alone doesn't say what it stands for
        let boxes = parts.empties.iter().filter(|e| *e.display == *UNLOADED && !look.names);
        for empty in boxes
            .filter(|e| shows_empty(look.shows, e) && shows(&e.object))
            .take(LABELS)
        {
            if let Some([x, y]) = on_screen(camera, area, empty.frame.at).filter(|p| free(*p)) {
                let name = format!("{} (not loaded)", scene.label(&empty.object));
                ui.write(x + 9.0, y - 7.0, &name, Face::Plain, t::SMALL, t::APP.thin(0.8));
                ui.write(x + 8.0, y - 8.0, &name, Face::Plain, t::SMALL, t::TEXT_FAINT);
            }
        }
        if look.names {
            self.names(ui, i, area, free, camera, parts);
        }
        if self.look.only_origins {
            const LONG: f64 = 34.0; // points
            let mut at_time = orrastra_nodes::places(scene, self.time());
            for id in self.now.picked.iter().take(LABELS) {
                let turn = at_time.frame(id).and_then(|frame| frame.apart()).map(|apart| apart.0);
                let (Some(at), Some(turn)) = (origin(id), turn) else {
                    continue;
                };
                let long = LONG * 2.0 / f64::from(area.h.max(1.0)) * camera.half_at(at);
                for (axis, color) in [X, Y, Z].into_iter().enumerate() {
                    line(
                        ui,
                        [at, std::array::from_fn(|i| at[i] + turn[i][axis] * long)],
                        2.0,
                        color,
                    );
                }
            }
        }
        for id in self.now.picked.iter().take(MOST) {
            let Some(at) = origin(id) else { continue };
            let active = self.now.active.as_ref() == Some(id);
            let Some([x, y]) = on_screen(camera, area, at) else {
                continue;
            };
            let color = if active { t::VALUE } else { t::AMBER };
            ui.fill(rect(x - 4.0, y - 4.0, 8.0, 8.0), t::APP, 4.0);
            ui.fill(rect(x - 3.0, y - 3.0, 6.0, 6.0), color, 3.0);
        }
        let cursor = scene.cursor().and_then(|c| on_screen(camera, area, c.0));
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

/// "10 cm": round numbers in the unit people say them in.
pub(crate) fn length(meters: f64) -> String {
    let [size, unit] = match meters {
        m if m > 999.0 => ["1000", "km"],
        m if m > 0.99 => ["1", "m"],
        m if m > 0.0099 => ["0.01", "cm"],
        _ => ["0.001", "mm"],
    };
    let size: f64 = size.parse().unwrap_or(1.0);
    format!("{} {unit}", (meters / size * 1e6).round() / 1e6)
}

/// A line of the scene in the window: the part of it that is before the eye.
pub(crate) fn line_on_screen(camera: &Camera, view: Rect, [a, b]: [V3; 2]) -> Option<[[f32; 2]; 2]> {
    const LEAST: f64 = 2e-3;
    let [near, far] = [a, b].map(|p| camera.place(p)[2]);
    let cut = |from: V3, to: V3, at: f64, other: f64| -> V3 {
        let part = (LEAST - at) / (other - at);
        std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part)
    };
    let (a, b) = match (camera.flat || near >= LEAST, camera.flat || far >= LEAST) {
        (true, true) => (a, b),
        (false, true) => (cut(a, b, near, far), b),
        (true, false) => (a, cut(b, a, far, near)),
        _ => return None,
    };
    let ends = [on_screen(camera, view, a)?, on_screen(camera, view, b)?];
    // far outside, numbers of this size draw nonsense
    ends.iter().flatten().all(|x| x.abs() < 1e6).then_some(ends)
}

/// Where a point of the scene is in the window. None when it is behind the person.
pub(crate) fn on_screen(camera: &Camera, view: Rect, at: V3) -> Option<[f32; 2]> {
    let ([x, y, far], half) = (camera.place(at), f64::from(view.h) / 2.0);
    let [mx, my] = view.middle().map(f64::from);
    (camera.flat || far > 1e-5).then_some([(mx + x * half) as f32, (my - y * half) as f32])
}

/// Whether an empty is of the kinds that are shown, or picked. The box of a shape that is not loaded counts as a shape.
pub(crate) fn shows_empty(kinds: Kinds, empty: &Empty) -> bool {
    match [UNLOADED, BOUNDS].contains(&&*empty.display) {
        true => kinds.shapes,
        false => kinds.empties,
    }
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
        "LIGHT" => empty
            .light
            .iter()
            .flat_map(|light| lines_of_light(&light.shape).into_iter().chain(lines_in_front(light)))
            .collect(),
        "ARROWS" => (0..3).map(|i| axis(i, 0.0)).collect(),
        "CUBE" | "SMOKE" | UNLOADED | BOUNDS => {
            let corner = |k: usize| std::array::from_fn(|i| if k >> i & 1 == 0 { -1.0 } else { 1.0 });
            let edges = (0..8).flat_map(|k| (0..3).filter(move |i| k >> i & 1 == 0).map(move |i| [k, k | 1 << i]));
            edges.map(|e| e.map(corner)).collect()
        }
        "SPHERE" => ring(0, 1).chain(ring(1, 2)).chain(ring(0, 2)).collect(),
        "CIRCLE" => ring(0, 2).collect(),
        "FOG" => {
            // layers, and fewer of them going up
            let layers = [(0.0, 1.0), (0.25, 0.8), (0.6, 0.5)];
            let layer =
                |(z, wide): (f64, f64)| ring(0, 1).map(move |line| line.map(|[x, y, _]| [x * wide, y * wide, z]));
            layers.into_iter().flat_map(layer).collect()
        }
        "SKY" => {
            // the half above the level, and where north is
            let above = |line: &[V3; 2]| line.iter().all(|p| p[2] > -1e-9);
            let dome = ring(1, 2).chain(ring(0, 2)).filter(above);
            let north = [[0.0, 1.0, 0.0], [0.0, 1.4, 0.0]];
            let sides = [-0.08, 0.08].map(|x| [north[1], [x, 1.25, 0.0]]);
            ring(0, 1).chain(dome).chain([north]).chain(sides).collect()
        }
        "CAMERA" => {
            // from the eye to a picture before it, and a mark at its upper side
            let corner = |i: usize| {
                [
                    [-0.6, -0.4, -1.0],
                    [0.6, -0.4, -1.0],
                    [0.6, 0.4, -1.0],
                    [-0.6, 0.4, -1.0],
                ][i % 4]
            };
            let picture = (0..4).flat_map(|i| [[[0.0; 3], corner(i)], [corner(i), corner(i + 1)]]);
            let top = [0.0, 0.8, -1.0];
            let mark = [[-0.3, 0.45, -1.0], [0.3, 0.45, -1.0]];
            picture.chain([mark, [mark[0], top], [mark[1], top]]).collect()
        }
        _ => (0..3).map(|i| axis(i, -1.0)).collect(),
    };
    let (frame, size) = (empty.frame, empty.size);
    lines
        .into_iter()
        .map(move |l| l.map(|p: V3| frame.point(p.map(|x| x * size))))
}

/// The edges of the pattern and the barn doors in front of a light.
fn lines_in_front(light: &Light) -> Vec<[V3; 2]> {
    let round = |all: [V3; 4]| (0..4).map(move |i| [all[i], all[(i + 1) % 4]]);
    let mut lines = vec![];
    if let Some(slide) = light.slide() {
        let ([wide, high], [x, y]) = slide.lies();
        let (sin, cos) = slide.turn.to_radians().sin_cos();
        lines.extend(round([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(
            |[a, b]| {
                let [a, b] = [a * wide / 2.0, b * high / 2.0];
                [x + a * cos - b * sin, y + a * sin + b * cos, -slide.before]
            },
        )));
    }
    let half = match light.shape {
        Shines::Point { radius } | Shines::Spot { radius, .. } => [radius; 2],
        Shines::Area { size, .. } => size.map(|s| s / 2.0),
        Shines::Sun { .. } => return lines,
    };
    for (i, open) in light.doors.iter().flat_map(|d| d.open.into_iter().enumerate()) {
        let (k, side) = (i / 2, if i % 2 == 0 { -1.0 } else { 1.0 });
        let long = light.doors.map_or(0.0, |d| d.long);
        let (sin, cos) = open.clamp(-90.0, 90.0).to_radians().sin_cos();
        let corner = |along: f64, out: f64| {
            let mut p = [0.0, 0.0, -out * cos];
            (p[k], p[1 - k]) = (side * (half[k] + out * sin), along * half[1 - k]);
            p
        };
        lines.extend(round([
            corner(-1.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, long),
            corner(-1.0, long),
        ]));
    }
    lines
}

/// The lines that stand for a light, in meters. It shines along -Z. A sheet has its real size, a cone its real width, and a ball its
/// real radius within one that can always be seen.
fn lines_of_light(shape: &Shines) -> Vec<[V3; 2]> {
    const ROUND: usize = 32;
    /// How far lines go that only show a direction.
    const LONG: f64 = 1.0;
    const BULB: f64 = 0.12;
    let on = |i: usize, many: usize| (i as f64 / many as f64 * std::f64::consts::TAU).sin_cos();
    let ring = |[x, y]: [f64; 2], z: f64| {
        (0..ROUND).map(move |i| {
            [i, i + 1].map(|i| {
                let (sin, cos) = on(i, ROUND);
                [cos * x, sin * y, z]
            })
        })
    };
    // a ring, seen from each side
    let ball = |r: f64| {
        let flat: Vec<[V3; 2]> = ring([r; 2], 0.0).collect();
        let turned = |k: usize| move |[x, y, z]: V3| [[x, y, z], [y, z, x], [z, x, y]][k];
        (0..3).flat_map(move |k| flat.clone().into_iter().map(move |l| l.map(turned(k))))
    };
    let arrow = |from: f64, to: f64| {
        let head = (from - to) * 0.15;
        let side = |x: f64| [[0.0, 0.0, to], [x * head * 0.6, 0.0, to + head]];
        [[[0.0, 0.0, from], [0.0, 0.0, to]], side(1.0), side(-1.0)]
    };
    let rays = |from: f64, to: f64| {
        (0..8).map(move |i| {
            let (sin, cos) = on(i, 8);
            [[cos * from, sin * from, 0.0], [cos * to, sin * to, 0.0]]
        })
    };
    match *shape {
        Shines::Sun { .. } => {
            let sun = ring([BULB; 2], 0.0).chain(rays(BULB * 1.4, BULB * 2.1));
            sun.chain(arrow(-BULB, -LONG)).collect()
        }
        Shines::Point { radius } => {
            let least = radius.max(BULB);
            let rays = ring([least; 2], 0.0).chain(rays(least * 1.4, least * 2.1));
            ball(radius).chain(rays).collect()
        }
        Shines::Spot { radius, angle, blend } => {
            let rim = |angle: f64| {
                let (sin, cos) = (angle.to_radians() / 2.0).sin_cos();
                ([sin * LONG; 2], -cos * LONG)
            };
            let (wide, z) = rim(angle);
            let sides = (0..4).map(|i| {
                let (sin, cos) = on(i, 4);
                [[0.0; 3], [cos * wide[0], sin * wide[0], z]]
            });
            // from here inward it has all its light
            let less = 1.0 - (angle.to_radians() / 2.0).cos();
            let (inner, at) = rim(2.0 * (1.0 - less * (1.0 - blend)).acos().to_degrees());
            let cone = ring(wide, z).chain(sides).chain(ring(inner, at));
            cone.chain(ball(radius)).chain(arrow(0.0, -LONG)).collect()
        }
        Shines::Area {
            size: [x, y], round, ..
        } => {
            let (x, y) = (x / 2.0, y / 2.0);
            let sheet: Vec<[V3; 2]> = match round {
                true => ring([x, y], 0.0).collect(),
                false => {
                    let corner = |i: usize| [[-x, -y, 0.0], [x, -y, 0.0], [x, y, 0.0], [-x, y, 0.0]][i % 4];
                    (0..4).map(|i| [corner(i), corner(i + 1)]).collect()
                }
            };
            let long = (x.max(y) * 1.2).clamp(0.2, LONG);
            sheet.into_iter().chain(arrow(0.0, -long)).collect()
        }
    }
}
