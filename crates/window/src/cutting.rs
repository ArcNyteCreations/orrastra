// SPDX-License-Identifier: GPL-3.0-or-later
//! The cutter: before a press it shows on which face and which way round the next outline will lie, and a drag from there draws it.
//! From then on it is a tool like the others, in [`crate::dragging`].

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::{Args, Camera, Target, Targets};
use orrastra_field::Kinds;
use orrastra_nodes::Anchor;
use orrastra_scene::{Map, Name, Rotation, Scene, Turn, V3, Value, minus, neat, unit};
use orrastra_tools::{Follows, Hold, Input, Landing, tool};
use orrastra_ui::{Button, Cursor, Rect, Touch, Ui};
use orrastra_view::Parts;

use crate::Inside;
use crate::dragging::Running;
use crate::picking::{Spot, What};
use crate::snapping::{Among, Seeks, axes_of, landing_mark, square_at};
use crate::view::pointer;

/// Whether this tool draws outlines to cut with.
pub(crate) fn is_cutter(tool: &str) -> bool {
    tool.starts_with("cut_")
}

/// What the cutter knows while nothing is drawn.
#[derive(Default)]
pub(crate) struct Cutter {
    /// Where an outline would begin, as it was found last, and what is being found.
    under: Option<(Asked, Found)>,
    finds: Option<(Asked, Receiver<Found>)>,
    press: Option<Press>,
}

#[derive(Clone)]
struct Asked {
    spot: Spot,
    /// It begins on points and edges near the pointer.
    snaps: bool,
}

impl Asked {
    fn same(&self, o: &Asked) -> bool {
        self.snaps == o.snaps && self.spot.same(&o.spot)
    }
}

struct Press {
    asked: Asked,
    from: [f32; 2],
    went: bool,
    /// Where it was let go of, when that was before anyone knew what is there.
    end: Option<[f32; 2]>,
}

type Found = Result<Start, Nothing>;

/// Why no outline can begin there.
#[derive(Clone)]
enum Nothing {
    /// Nothing is there.
    Air,
    /// This object is there, and it is no shape.
    Geometry(Name),
}

/// Where an outline begins: on a face, with X along it and Z out of it.
#[derive(Clone)]
struct Start {
    at: V3,
    axes: Turn,
    face: Anchor,
    object: Name,
    /// From one corner of the box around it to the other.
    wide: f64,
    /// What it snapped to.
    on: Option<Landing>,
}

impl Asked {
    /// Not on the window's thread: it asks the shapes.
    fn start(&self, scene: &Scene) -> Found {
        let spot = &self.spot;
        self.on_face(scene).ok_or_else(|| {
            let [from, way] = spot.camera.ray(spot.at);
            let hits = spot.parts.hits(from, way, [0.0; 2], |p| spot.counts(p));
            let plain = hits.first().filter(|(_, p)| p.shape.shape().is_none());
            plain.map_or(Nothing::Air, |(_, p)| Nothing::Geometry(p.object.clone()))
        })
    }

    fn on_face(&self, scene: &Scene) -> Option<Start> {
        let spot = &self.spot;
        let faces = Kinds {
            points: false,
            edges: false,
            faces: true,
        };
        let found = spot.handles(faces).into_iter().next()?;
        let grip = found.grip.as_ref()?;
        let face = grip.anchor.clone();
        let part = spot.parts.all.get(*spot.parts.places.get(&found.object)? as usize)?;
        let (low, high) = Parts::bounds(std::iter::once(part))?;
        let (faces, axes) = (*grip.outs.first()?, face.axes?);
        // along the first own axis of the solid that lies in the face
        let lies = |way: &V3| (0..3).map(|i| way[i] * faces[i]).sum::<f64>().abs() < 0.7;
        let x = axes.into_iter().filter_map(unit).find(lies)?;
        let mut at = part.place.point(face.at);
        let goes = |way: V3| {
            let end = part.place.point([0, 1, 2].map(|i| face.at[i] + way[i]));
            unit(minus(end, at))
        };
        let out = goes(faces)?;
        let axes = axes_of(&Landing {
            out: Some(out),
            along: goes(x),
            ..Landing::new(Target::Face, at)
        })?;
        let seeks = Seeks {
            to: Targets::of(&[
                Target::Point,
                Target::Middle,
                Target::Center,
                Target::FaceMiddle,
                Target::Edge,
            ]),
            from: None,
            held: Arc::default(),
            among: Among::Others,
        };
        let on = self.snaps.then(|| spot.lands(scene, &seeks, vec![]).landing).flatten();
        if let Some(on) = &on {
            // on the plane of the face, whatever it is that lies near
            let to = minus(on.at, at);
            let off: f64 = (0..3).map(|i| to[i] * out[i]).sum();
            at = std::array::from_fn(|i| on.at[i] - out[i] * off);
        } else {
            let step = spot.camera.least_step(at);
            let to: V3 = std::array::from_fn(|i| orrastra_core::round_to(at[i], step) - at[i]);
            let off: f64 = (0..3).map(|i| to[i] * out[i]).sum();
            at = std::array::from_fn(|i| at[i] + to[i] - out[i] * off);
        }
        Some(Start {
            at,
            axes,
            face,
            object: found.object,
            wide: minus(high, low).iter().map(|x| x * x).sum::<f64>().sqrt(),
            on,
        })
    }
}

impl Inside {
    /// The mouse in the view with the cutter in the hand. True when it is the cutter's.
    pub(crate) fn cuts(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts) -> bool {
        let Some(id) = self.look.tool.filter(|t| is_cutter(t)) else {
            self.cutter = Cutter::default();
            return false;
        };
        let free = !ui.something_open()
            && self.form.is_none()
            && self.dropper.is_none()
            && !self.is_picking()
            && self.look.outline.is_none()
            && self.hand.boxes.is_none();
        if !free {
            self.cutter = Cutter::default();
            return false;
        }
        if self.cutter.press.is_some() && (ui.key("Escape") || ui.pressed(Button::Right) || ui.away) {
            self.cutter.press = None;
            ui.again(0.0);
            return true;
        }
        if ui.focus.is_none() && ui.key("Escape") {
            self.look.tool = None;
            ui.again(0.0);
            return true;
        }
        if ui.pressed(Button::Right) {
            return false; // the menu
        }
        self.picking.hover = None;
        let mouse = ui.mouse();
        if touch.pressed
            && ui.pressed(Button::Left)
            && let Some(from) = mouse
        {
            let asked = self.asked(ui, view, from, parts);
            self.cutter.press = Some(Press {
                asked,
                from,
                went: false,
                end: None,
            });
        }
        let Some(mut press) = self.cutter.press.take() else {
            if let Some(mouse) = mouse.filter(|_| touch.hover) {
                let asked = self.asked(ui, view, mouse, parts);
                self.find_start(asked);
                ui.asks.cursor = Cursor::Cross;
            } else {
                self.cutter.under = None;
            }
            return true;
        };
        ui.asks.cursor = Cursor::Cross;
        let now = mouse.unwrap_or(press.from);
        if press.end.is_none() {
            let far = (now[0] - press.from[0]).abs().max((now[1] - press.from[1]).abs());
            press.went |= far > self.look.navigation.drags;
            if !ui.held(Button::Left) {
                press.end = Some(now);
            }
        }
        // points are clicked, all else is dragged
        let clicks = id == "cut_line";
        if press.end.is_some() && !press.went && !clicks {
            self.click_with_cutter(ui, press.asked.spot);
            return true;
        }
        let known = self.find_start(press.asked.clone());
        if !known || !press.went && !clicks {
            if !known {
                ui.again(0.02);
            }
            self.cutter.press = Some(press);
            return true;
        }
        let start = match self.cutter.under.take().map(|u| u.1) {
            Some(Ok(start)) => start,
            Some(Err(Nothing::Geometry(object))) => {
                let name = self.now.scene.label(&object);
                let why = format!("{name} is geometry, not a shape, and that can't be cut by hand yet");
                self.desk.tell(&why, true);
                return true;
            }
            _ => {
                self.desk
                    .note("Begin on a face of a shape: the cut goes into it from there");
                return true;
            }
        };
        self.start_cut(ui, id, view, start, parts, press.end);
        true
    }

    fn asked(&self, ui: &Ui, view: Rect, mouse: [f32; 2], parts: &Parts) -> Asked {
        Asked {
            spot: self.spot(ui, view, mouse, parts),
            snaps: self.look.handling.snapping.on != ui.input.ctrl,
        }
    }

    /// Asks where an outline would begin. True when that is known for this very place.
    fn find_start(&mut self, asked: Asked) -> bool {
        if let Some((of, answer)) = self.cutter.finds.take() {
            match answer.try_recv() {
                Ok(start) => self.cutter.under = Some((of, start)),
                Err(TryRecvError::Empty) => self.cutter.finds = Some((of, answer)),
                Err(TryRecvError::Disconnected) => self.cutter.under = Some((of, Err(Nothing::Air))),
            }
        }
        let known = self.cutter.under.as_ref().is_some_and(|(of, _)| of.same(&asked));
        if !known && self.cutter.finds.is_none() {
            let (of, scene) = (asked.clone(), self.now.scene.clone());
            let answer = self.work_out(move |_| Ok(of.start(&scene)));
            self.cutter.finds = Some((asked, answer));
        }
        known
    }

    /// Without a drag: the cut that was clicked, to change it in the strip, or another object.
    fn click_with_cutter(&mut self, ui: &mut Ui, spot: Spot) {
        let under = self.cutter.under.as_ref().and_then(|u| u.1.as_ref().ok());
        let on = under.filter(|s| self.is_picked.contains(&s.object) && !ui.input.shift);
        if let Some(start) = on {
            let by = &start.face.handle.of[start.face.on].by;
            let is_cut = self.now.scene.nodes().get(by).is_some_and(|n| *n.kind == *"cut");
            let nodes = is_cut.then(|| Value::from(&**by)).into_iter().collect();
            self.desk.run("select_nodes", [("nodes", Value::List(nodes))]);
        } else {
            self.ask_pick(What::Click, spot, if ui.input.shift { "click" } else { "new" });
        }
        ui.again(0.0);
    }

    fn start_cut(&mut self, ui: &mut Ui, id: &str, view: Rect, start: Start, parts: &Parts, end: Option<[f32; 2]>) {
        let Some(tool) = tool(id) else { return };
        let hidden = self.drawn_in(self.look.at, parts).1;
        let objects: Vec<Name> = match self.is_picked.contains(&start.object) {
            true => {
                let shown = self.now.picked.iter().filter(|o| !hidden.contains(*o));
                shown.cloned().collect()
            }
            false => vec![start.object.clone()],
        };
        let new = tool
            .command
            .ready(&Args::default())
            .0
            .get("new")
            .cloned()
            .unwrap_or(Value::Null);
        let given = [
            ("objects", Value::List(objects.into_iter().map(Value::Text).collect())),
            ("location", start.at.map(neat).into()),
            ("rotation", Rotation::of(&start.axes).map(neat).into()),
            ("on", Value::List([start.face.write()].into())),
            // the same step all the while it is drawn
            ("new", new),
        ];
        let mut given: Map = given.into_iter().map(|(name, value)| (name.into(), value)).collect();
        if self.chosen.of_tool(tool.command.id).get("depth").is_none() {
            // the first one ever: it suits the part, a ring as well as a hull
            let deep = 0.05 * start.wide;
            let step = 10f64.powf(deep.log10().floor());
            given.set("depth", orrastra_core::round_to(deep, step).into());
        }
        let hold = Hold {
            given,
            middle: start.at,
            axes: start.axes,
            snapping: self.look.handling.snapping,
            ..Hold::default()
        };
        let camera = self.look.view().camera;
        let [x, y, _] = camera.place(start.at);
        let mouse = end.or(ui.mouse()).unwrap_or_default();
        let here = pointer(ui, view, mouse);
        let kept = self.chosen.of_tool(tool.command.id);
        let mut run = self.starts(ui, tool, hold, &kept, orrastra_core::Pointer { at: [x, y], ..here });
        run.stands = Some(parts.clone());
        if end.is_some() {
            // it was let go of already
            self.told(&mut run, Input::Pointer(here), &camera);
            if self.told(&mut run, Input::Next, &camera) {
                return;
            }
            run.pressed = false;
        }
        self.drag = Some(run);
    }

    /// Where the next outline begins, before there is one.
    pub(crate) fn cut_marks(&self, ui: &mut Ui, i: usize, view: Rect, camera: &Camera) {
        let Some((_, Ok(start))) = self
            .cutter
            .under
            .as_ref()
            .filter(|_| i == self.look.at && self.drag.is_none())
        else {
            return;
        };
        let size = 28.0 * 2.0 / f64::from(view.h.max(1.0)) * camera.half_at(start.at);
        square_at(ui, view, camera, start.at, &start.axes, size);
        if let Some(on) = &start.on {
            landing_mark(ui, view, camera, on);
        }
    }

    /// What the bar below says with the cutter in the hand.
    pub(crate) fn cut_says(&self) -> Option<[String; 2]> {
        let id = self.look.tool.filter(|t| is_cutter(t))?;
        const PICKS: &str = "Click: pick a cut, or another object";
        let how = match id {
            "cut_line" => "Click the corners on a face".to_owned(),
            "cut_lasso" => format!("Draw on a face with the button held down   {PICKS}"),
            _ => format!("Drag on a face   {PICKS}"),
        };
        let key = orrastra_core::command("cut_pie").map_or("", |c| self.chosen.key(c));
        let keys = format!("{how}   Ctrl: snap   {key}: outlines   Escape: done");
        Some([name(id).into(), keys])
    }

    /// The same while one is drawn.
    pub(crate) fn cutter_says(&self, run: &Running, numbers: String) -> [String; 2] {
        let (drag, id) = (&run.drag, run.drag.tool().id);
        let keys = match drag.follows() {
            _ if !run.typing.is_empty() => {
                "Enter: keep   Escape: leave it   Tab: next number   =: sums   Backspace: delete".into()
            }
            Some(Follows::Drawn { free: false }) => {
                "Click: next point   First point, Enter: close it   Shift: straight   Ctrl: snap   Backspace: point back   \
                 Escape: leave it"
                    .into()
            }
            Some(Follows::Drawn { free: true }) => "Let go: close it   Escape: leave it".into(),
            Some(Follows::Across) if id == "cut_box" => {
                "Let go: how deep   Shift: square   Alt: from the middle   X Y: one side   Digits: exact   Ctrl: snap   \
                 Escape: leave it"
                    .into()
            }
            Some(Follows::Across) => {
                "Let go: how deep   Digits: exact   Ctrl: snap   Escape: leave it".to_owned() + wheel(id)
            }
            _ => {
                let corner = if id == "cut_circle" { "" } else { "   Q: corners" };
                format!(
                    "Click: keep   C: cut, add, keep inside   T: through   B: bevel   F: floor{corner}   R: turn   \
                     Digits: exact   Ctrl: snap   Escape: leave it{}",
                    wheel(id)
                )
            }
        };
        [format!("{}   {numbers}", name(id)).trim_end().to_owned(), keys]
    }
}

fn wheel(id: &str) -> &'static str {
    if id == "cut_sides" { "   Wheel: sides" } else { "" }
}

fn name(id: &str) -> &'static str {
    orrastra_core::command(&format!("tool_{id}")).map_or("Cut", |c| c.name)
}
