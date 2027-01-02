// SPDX-License-Identifier: GPL-3.0-or-later
//! The cutter: before a press it shows on which face and which way round the next outline will lie, and a drag from there draws it.
//! From then on it is a tool like the others, in [`crate::dragging`].

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::{Args, Camera, Target, Targets, cutter_says, way_of};
use orrastra_field::Kinds;
use orrastra_nodes::Anchor;
use orrastra_scene::{Map, Name, Rotation, Scene, Turn, Units, V3, Value, flipped, minus, neat, turned, unit};
use orrastra_tools::{Drag, Follows, Hold, Input, Landing, Number, as_in_boxcutter, column, dot, long, tool};
use orrastra_ui::{Button, Cursor, Id, Item, Rect, Touch, Ui};
use orrastra_view::Parts;

use crate::dragging::{Running, decimals};
use crate::picking::{Spot, What};
use crate::side::shown_unit;
use crate::snapping::{Among, Seeks, axes_of, landing_mark, square_at};
use crate::view::pointer;
use crate::{Inside, names};

/// The one that cuts like the last time.
const AGAIN: &str = "cut_again";
/// Puts the kit piece in the hand on a face.
pub(crate) const KIT: &str = "cut_kit";
/// Those that put something in with one click.
const PUTS: [&str; 4] = ["cut_hole", "cut_screw", "cut_rivet", KIT];
/// Those that are drawn as a box.
const PLATES: [&str; 3] = ["cut_vent", "cut_panel", "cut_handle"];
const FACES: Kinds = Kinds {
    points: false,
    edges: false,
    faces: true,
};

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
    /// The face an outline could have begun on last: beside the part it goes on.
    last: Option<Start>,
}

#[derive(Clone)]
struct Asked {
    spot: Spot,
    /// It begins on points and edges near the pointer.
    snaps: bool,
    /// What an outline cuts that begins where nothing is, and the plane it was on last.
    picked: Arc<[Name]>,
    last: Option<(V3, Turn)>,
}

impl Asked {
    fn same(&self, o: &Asked) -> bool {
        self.snaps == o.snaps && self.picked == o.picked && self.spot.same(&o.spot)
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

/// Where an outline begins, with X along its plane and Z out of it.
#[derive(Clone)]
struct Start {
    at: V3,
    axes: Turn,
    /// None: beside the part, where nothing is.
    face: Option<Anchor>,
    object: Name,
    /// From one corner of the box around what it cuts to the other, and how far that goes on below the plane.
    wide: f64,
    deep: f64,
    round: Option<(V3, f64)>,
    /// It lies across the view, as nothing says where else: then the cut goes through.
    through: bool,
    /// What it snapped to.
    on: Option<Landing>,
}

impl Start {
    /// The step that made the face it is on.
    fn step(&self) -> Option<&Name> {
        let face = self.face.as_ref()?;
        Some(&face.handle.of.get(face.on)?.by)
    }
}

impl Cutter {
    /// The face of this step that the pointer was on last.
    pub fn points_at(&self, step: Option<&Name>) -> Option<Anchor> {
        let last = self
            .last
            .as_ref()
            .filter(|last| step.is_some() && last.step() == step)?;
        last.face.clone()
    }
}

impl Asked {
    /// Not on the window's thread: it asks the shapes.
    fn start(&self, scene: &Scene) -> Found {
        let spot = &self.spot;
        self.on_face(scene).or_else(|| self.beside(scene)).ok_or_else(|| {
            let [from, way] = spot.camera.ray(spot.at);
            let hits = spot.parts.hits(from, way, [0.0; 2], |p| spot.counts(p));
            let plain = hits.first().filter(|(_, p)| p.shape.shape().is_none());
            plain.map_or(Nothing::Air, |(_, p)| Nothing::Geometry(p.object.clone()))
        })
    }

    fn on_face(&self, scene: &Scene) -> Option<Start> {
        let spot = &self.spot;
        let found = spot.handles(FACES).into_iter().next()?;
        let grip = found.grip.as_ref()?;
        let face = grip.anchor.clone();
        let part = spot.parts.all.get(*spot.parts.places.get(&found.object)? as usize)?;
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
        let shape = part.shape.shape()?;
        let now = orrastra_field::stand(shape, &face.handle.of[0], face.rest, face.at).ok()?;
        let round = orrastra_field::goes_round(shape, &now);
        let round = round.and_then(|(way, radius)| {
            let end = part.place.point([0, 1, 2].map(|i| face.at[i] + way[i] * radius.abs()));
            let to = minus(end, part.place.point(face.at));
            Some((unit(to)?, long(to) * radius.signum()))
        });
        let object = found.object;
        Some(Start {
            round,
            ..self.begins(at, axes, Some(face), object, on)
        })
    }

    /// Where nothing is: on the work plane, else on the plane of the face it was over last, else across the view in front of what is
    /// picked.
    fn beside(&self, scene: &Scene) -> Option<Start> {
        let spot = &self.spot;
        let [from, way] = spot.camera.ray(spot.at);
        if !spot.parts.hits(from, way, [0.0; 2], |p| spot.counts(p)).is_empty() {
            return None; // geometry
        }
        let object = self.picked.last()?.clone();
        let (low, high) = self.around(&object)?;
        let across = || {
            let axes = spot.camera.axes();
            let middle: V3 = std::array::from_fn(|i| 0.5 * (low[i] + high[i]));
            let near: f64 = (0..3).map(|i| (axes[2][i] * 0.5 * (high[i] - low[i])).abs()).sum();
            (std::array::from_fn(|i| middle[i] + axes[2][i] * near), flipped(&axes))
        };
        let work = scene.plane().map(|(at, degrees)| (at, turned(degrees)));
        let known = work.or(self.last);
        let (on, axes) = known.unwrap_or_else(across);
        let out = column(&axes, 2);
        let falls = dot(way, out);
        let far = dot(minus(on, from), out) / falls;
        if falls.abs() < 0.05 || !far.is_finite() || !spot.camera.flat && far <= 0.0 {
            return None; // the plane is seen from its edge
        }
        let at = std::array::from_fn(|i| from[i] + way[i] * far);
        let through = known.is_none();
        Some(Start {
            through,
            ..self.begins(at, axes, None, object, None)
        })
    }

    /// The box around what is cut: all that is picked, or this one.
    fn around(&self, object: &Name) -> Option<(V3, V3)> {
        let parts = &self.spot.parts;
        let among = self.picked.contains(object);
        let one = std::slice::from_ref(object);
        let all = if among { &self.picked[..] } else { one };
        let all = all.iter().filter(|o| !self.spot.is_hidden(o));
        Parts::bounds(all.filter_map(|o| parts.all.get(*parts.places.get(o)? as usize)))
    }

    fn begins(&self, at: V3, axes: Turn, face: Option<Anchor>, object: Name, on: Option<Landing>) -> Start {
        let (low, high) = self.around(&object).unwrap_or((at, at));
        let (out, size) = (column(&axes, 2), minus(high, low));
        // the corner that lies the deepest
        let deepest: V3 = std::array::from_fn(|i| if out[i] > 0.0 { low[i] } else { high[i] });
        Start {
            at,
            axes,
            face,
            object,
            wide: long(size),
            deep: dot(minus(at, deepest), out).max(0.0),
            round: None,
            through: false,
            on,
        }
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
        let clicks = PUTS.contains(&id) || ["cut_line", "cut_path", "cut_slot", AGAIN].contains(&id);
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
                    .note("Begin on a face of a shape, or pick one first and begin beside it");
                return true;
            }
        };
        // a screw on a screw helps nobody: the one that is there is picked, to change or to move it
        let there = self.stands_there(id, &start);
        if let Some(step) = there {
            if !self.is_picked.contains(&start.object) {
                self.desk
                    .run("select", [("objects", names(std::slice::from_ref(&start.object)))]);
            }
            self.desk
                .run("select_nodes", [("nodes", names(std::slice::from_ref(&step)))]);
            ui.again(0.0);
            return true;
        }
        if id == KIT && self.look.kit.is_none() {
            self.look.boxed = Some("kit");
            ui.again(0.0);
            return true;
        }
        self.start_cut(ui, id, view, start, parts, press.end);
        true
    }

    /// The screw, hole, vent or kit piece that a click with this tool would be on.
    fn stands_there(&self, id: &str, start: &Start) -> Option<Name> {
        self.put_there(start.step().filter(|_| PUTS.contains(&id))?)
    }

    fn asked(&self, ui: &Ui, view: Rect, mouse: [f32; 2], parts: &Parts) -> Asked {
        Asked {
            spot: self.spot(ui, view, mouse, parts),
            snaps: self.look.handling.snapping.on != ui.input.ctrl,
            picked: self.now.picked.clone(),
            last: self.cutter.last.as_ref().map(|s| (s.at, s.axes)),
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
            if let Some((_, Ok(start))) = &self.cutter.under
                && start.face.is_some()
            {
                self.cutter.last = Some(start.clone());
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
            let step = start.step().and_then(|step| self.now.puts(step));
            let nodes = step.map(Value::Text).into_iter().collect();
            self.desk.run("select_nodes", [("nodes", Value::List(nodes))]);
        } else {
            self.ask_pick(What::Click, spot, if ui.input.shift { "click" } else { "new" });
        }
        ui.again(0.0);
    }

    fn start_cut(&mut self, ui: &mut Ui, id: &str, view: Rect, start: Start, parts: &Parts, end: Option<[f32; 2]>) {
        let Some(mut tool) = tool(id) else { return };
        if self.cuts_as_in_boxcutter() {
            tool = Arc::new(as_in_boxcutter(&tool));
        }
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
        let mut given = self.stands_at(id, &start);
        given.set("objects", Value::List(objects.into_iter().map(Value::Text).collect()));
        given.set("new", new); // the same step all the while it is drawn
        let has_its_own = tool.first.iter().any(|(name, _)| *name == "depth");
        if tool.command.id == "draw_cut" && !has_its_own && self.chosen.of_tool(tool.kept_as()).get("depth").is_none() {
            // the first one ever: it suits the part, a ring as well as a hull
            let deep = 0.05 * start.wide;
            let step = 10f64.powf(deep.log10().floor());
            given.set("depth", orrastra_core::round_to(deep, step).into());
        }
        let hold = Hold {
            given,
            snapping: self.look.handling.snapping,
            ..hold(&start)
        };
        let camera = self.look.view().camera;
        let [x, y, _] = camera.place(start.at);
        let mouse = end.or(ui.mouse()).unwrap_or_default();
        let here = pointer(ui, view, mouse);
        let here_first = orrastra_core::Pointer { at: [x, y], ..here };
        let mut run = match self.cutter_again(id) {
            Some(cutter) => self.starts_with(ui, tool, hold, here_first, &cutter),
            None => self.starts(ui, tool, hold, here_first),
        };
        if let Some(ask) = run.drag.first() {
            self.desk.ask(ask);
        }
        run.stands = Some(parts.clone());
        if end.is_some() {
            // it was let go of already
            self.told(&mut run, Input::Pointer(here), &camera);
            if self.told(&mut run, Input::Next, &camera) {
                return;
            }
            if self.cuts_at_once(&run) {
                return self.end(ui, run, Input::Keep);
            }
            run.pressed = false;
        }
        self.drag = Some(run);
    }

    /// Whether a cut is done now that its outline is: as the person chose, and where only a face is drawn, which has no depth.
    pub(crate) fn cuts_at_once(&self, run: &Running) -> bool {
        is_cutter(run.drag.tool().id) && !run.drag.draws() && (self.chosen.is("cut_at_once") || draws_face(run))
    }

    /// Whether the person has the keys of BoxCutter while cutting.
    pub(crate) fn cuts_as_in_boxcutter(&self) -> bool {
        *self.chosen.text("cut_keys") == *"BoxCutter"
    }

    /// The settings that say where a cut is, and for one like the last what of it has a key.
    fn stands_at(&self, id: &str, start: &Start) -> Map {
        let mut given = Map::default();
        given.set("location", start.at.map(neat).into());
        given.set("rotation", Rotation::of(&start.axes).map(neat).into());
        if let Some(face) = &start.face {
            given.set("on", Value::List([face.write()].into()));
        }
        if let Some((name, piece)) = self.look.kit.as_ref().filter(|_| id == KIT) {
            given.set("called", Value::Text(name.clone()));
            given.set("piece", Value::Text(piece.clone()));
        }
        let cutter = self.cutter_again(id).unwrap_or_default();
        let numbers = tool(id).into_iter().flat_map(|t| t.numbers.clone());
        for name in numbers.filter(|n| n.key.is_some()).map(|n| n.input) {
            if let Some(value) = cutter.get(name) {
                given.set(name, value.clone());
            }
        }
        given
    }

    /// What is cut with again: the one that was chosen, or the last.
    fn cutter_again(&self, id: &str) -> Option<Map> {
        let last = || self.chosen.last_cutters().into_iter().next();
        (id == AGAIN).then(|| self.look.cutter.clone().or_else(last).unwrap_or_default())
    }

    /// The menu with the shapes to cut with: those that were kept, and the last ones.
    pub(crate) fn cut_shapes(&mut self, ui: &mut Ui) {
        let id = Id::of("cut shapes");
        if !ui.is_open(id) {
            return;
        }
        let kept: Vec<(String, Map)> = self
            .chosen
            .cutters()
            .map(|(name, c)| (name.to_string(), c.clone()))
            .collect();
        let last = self.chosen.last_cutters().into_iter();
        let last = last.map(|c| (cutter_says(&c, |x| length(&self.units, x)), c));
        let many = kept.len();
        let all: Vec<(String, Map)> = kept.into_iter().chain(last).collect();
        let keep = orrastra_core::command("keep_cut_shape").expect("it is in the list");
        let shape = |i: usize| Item {
            text: &all[i].0,
            help: if i < many {
                "One you kept"
            } else {
                "What was cut with not long ago"
            },
            line: i == many && many > 0,
            ..Item::default()
        };
        let mut items: Vec<Item> = (0..all.len()).map(shape).collect();
        items.push(Item {
            text: keep.name,
            help: keep.help,
            off: all
                .is_empty()
                .then_some("Nothing was cut yet")
                .or_else(|| (keep.refuses)(&self.now)),
            line: !all.is_empty(),
            ..Item::default()
        });
        match ui.menu(id, &items) {
            Some(i) if i < all.len() => {
                self.look.cutter = Some(all[i].1.clone());
                (self.look.tool, self.look.cuts) = (Some(AGAIN), AGAIN);
                ui.again(0.0);
            }
            Some(_) => self.go(ui, keep.id),
            None => {}
        }
    }

    /// A key: the cut goes up to the face under the mouse.
    pub(crate) fn goes_up_to(&self, ui: &mut Ui, run: &mut Running, mouse: Option<(Rect, [f32; 2])>) {
        if run.drag.tool().command.id != "draw_cut" || run.drag.draws() {
            return;
        }
        if let Some((view, mouse)) = mouse
            && self.is_free(run, "U")
            && ui.key("U")
            && let Some(parts) = run.stands.clone()
        {
            let spot = self.spot(ui, view, mouse, &parts);
            run.up_to = Some(self.work_out(move |_| {
                let found = spot.handles(FACES).into_iter().next();
                let part = |f: crate::grab::Found| Some((f.object, Value::List([f.grip?.anchor.write()].into())));
                Ok(found.and_then(part))
            }));
        }
        let Some(answer) = run.up_to.as_ref().map(Receiver::try_recv) else {
            return;
        };
        if answer != Err(TryRecvError::Empty) {
            run.up_to = None;
        }
        let asked = run.drag.asked().and_then(|a| a.get("objects")).cloned();
        let cuts = |object: &Name| {
            let all = asked.as_ref().and_then(Value::list).unwrap_or_default();
            all.iter().any(|o| o.text() == Some(object))
        };
        match &answer {
            Ok(Some((object, _))) if !cuts(object) => self
                .desk
                .note("That face is of another part. Point at one of the part that is cut"),
            Ok(Some((_, face))) => {
                let camera = self.look.view().camera;
                self.told(run, Input::Set("up_to".into(), face.clone()), &camera);
                self.told(run, Input::Set("until".into(), "face".into()), &camera);
                run.typing = Default::default();
            }
            Ok(None) => self.desk.note("Point at the face the cut is to go up to, then press U"),
            Err(_) => {}
        }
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
        if self.look.tool.is_some_and(|id| self.stands_there(id, start).is_some()) {
            return; // nothing begins there
        }
        let size = 28.0 * 2.0 / f64::from(view.h.max(1.0)) * camera.half_at(start.at);
        square_at(ui, view, camera, start.at, &start.axes, size);
        if let Some((id, cutter)) = self.look.tool.and_then(|id| Some((id, self.cutter_again(id)?)))
            && let Some(tool) = tool(id)
        {
            // as it will be, in its own size
            let hold = Hold {
                given: self.stands_at(id, start),
                ..hold(start)
            };
            let drag = Drag::new(tool, hold, &cutter, 0, camera, Default::default());
            self.guides(ui, view, camera, drag.guides());
        }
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
            "cut_path" => "Click where the line goes".to_owned(),
            "cut_slot" => "Click where the slot begins".to_owned(),
            "cut_side" => format!("Drag a line across a part: what lies on its left goes   {PICKS}"),
            AGAIN => "Click on a face: a cut like this one".to_owned(),
            "cut_hole" => "Click on a face: a hole   Hold and wheel: size".to_owned(),
            "cut_screw" => "Click on a face: a screw with its hole   Hold and wheel: size".to_owned(),
            "cut_rivet" => "Click on a face: a rivet with its hole   Hold and wheel: size".to_owned(),
            KIT => match &self.look.kit {
                Some((name, _)) => format!("Click on a face: {name}   Hold and wheel: size"),
                None => "Click: choose a kit piece".to_owned(),
            },
            "cut_lasso" => format!("Draw on a face with the button held down   {PICKS}"),
            _ => format!("Drag on a face   {PICKS}"),
        };
        let under = self.cutter.under.as_ref().and_then(|u| u.1.as_ref().ok());
        let there = under.and_then(|start| self.stands_there(id, start));
        let how = match there {
            Some(step) => format!("Click: pick {}", self.now.scene.title(&step)),
            None => how,
        };
        let keyed = |id: &str| orrastra_core::command(id).map_or("", |c| self.chosen.key(c));
        let moves = match self.now.on_faces().last() {
            Some(step) => format!("   {}: move {}", keyed("move"), self.now.scene.title(step)),
            None => String::new(),
        };
        let key = keyed("cut_pie");
        let keys = format!("{how}{moves}   Ctrl: snap   {key}: outlines   Escape: done");
        Some([name(id).into(), keys])
    }

    /// The same while one is drawn. Only what can be done now.
    pub(crate) fn cutter_says(&self, run: &Running, numbers: String) -> [String; 2] {
        let (drag, id) = (&run.drag, run.drag.tool().id);
        let face = drag
            .tool()
            .keys
            .iter()
            .find(|(.., through)| through.first() == Some(&"face"));
        let face = face.map_or(String::new(), |(key, ..)| {
            format!("   {key}: {}", if draws_face(run) { "cut" } else { "only draw a face" })
        });
        let then = if draws_face(run) {
            "Let go: keep"
        } else {
            "Let go: how deep"
        }
        .to_owned()
            + &face;
        let keys = match drag.follows() {
            _ if !run.typing.is_empty() => {
                "Enter: keep   Escape: leave it   Tab: next number   =: sums   Backspace: delete".into()
            }
            Some(Follows::Drawn { free: false }) if id == "cut_slot" => {
                "Click: where it ends   A: arc   Shift: straight   Ctrl: snap   Escape: leave it".into()
            }
            Some(Follows::Drawn { free: false }) if drag.is_line() => {
                "Click: next point   Last point, Enter: end it   First point: close it   I: width   D: depth   A: arc   Shift: straight   Ctrl: snap   \
                 Backspace: point back   Escape: leave it"
                    .into()
            }
            Some(Follows::Drawn { free: false }) => {
                "Click: next point   First point, Enter: close it   A: arc".to_owned()
                    + &face
                    + "   Shift: straight   Ctrl: snap   Backspace: point back   Escape: leave it"
            }
            Some(Follows::Side) => "E: the other side   Shift: straight   Ctrl: snap   \
                                    Escape: leave it"
                .into(),
            Some(Follows::Drawn { free: true }) => "Let go: close it   Escape: leave it".into(),
            Some(Follows::Across) if id == "cut_box" => {
                then + "   Shift: square   Alt: from the middle   X Y: one side   Digits: exact   Ctrl: snap   Escape: leave it"
            }
            Some(Follows::Across) if PLATES.contains(&id) => {
                let keys = match id {
                    "cut_vent" => "   Wheel: slots   S: slant   W: slot width   V: height   T: through   Q: corners",
                    "cut_panel" => "   Wheel: screws   H: head   B: held by   V: height   Q: corners",
                    _ => "   V: height   B: bar",
                };
                "Let go: keep   Shift: square   Alt: from the middle   Digits: exact".to_owned() + keys + "   Escape: leave it"
            }
            Some(Follows::Across) => {
                then + "   Alt: from edge to edge   Digits: exact   Ctrl: snap   Escape: leave it" + wheel(id)
            }
            _ if PUTS.contains(&id) => {
                const SAYS: [(&str, &str); 19] = [
                    ("scale", "size"),
                    ("size", "size"),
                    ("head", "head"),
                    ("mouth", "room for a head"),
                    ("sunk", "sunk in"),
                    ("nut", "nut"),
                    ("thread", "thread"),
                    ("until", "through"),
                    ("depth", "depth"),
                    ("length", "length"),
                    ("diameter", "diameter"),
                    ("fit", "fit"),
                    ("turn", "turn"),
                    ("lift", "lift"),
                    ("mode", "join or cut"),
                    ("mirror", "mirror"),
                    ("wrap", "bend it around a wall"),
                    ("bevel", "bevel"),
                    ("by_chance", "turned by chance"),
                ];
                let tool = drag.tool();
                let key = |n: &Number| n.key.or((n.follows == Follows::Larger).then_some("Wheel"));
                let numbers = tool.numbers.iter().filter_map(|n| Some((key(n)?, n.input)));
                let keys: Vec<(&str, &str)> = numbers.chain(tool.keys.iter().map(|(key, input, _)| (*key, *input))).collect();
                let says = SAYS.iter().filter_map(|(input, does)| {
                    let (key, _) = keys.iter().find(|(key, of)| of == input && (*key == "Wheel" || drag.key(key).is_some()))?;
                    Some(format!("   {key}: {does}"))
                });
                "Let go: keep".to_owned() + &says.collect::<String>() + "   Escape: leave it"
            }
            _ => {
                const SAYS: [(&str, &str); 15] = [
                    ("until", "through"),
                    ("gap", "gap"),
                    ("depth", "depth"),
                    ("bevel", "bevel"),
                    ("corner", "corners"),
                    ("floor", "floor"),
                    ("band", "band"),
                    ("lift", "lift"),
                    ("turn", "turn"),
                    ("taper", "taper"),
                    ("wedge", "wedge"),
                    ("profile", "profile"),
                    ("ends", "ends"),
                    ("follow", "follow the surface"),
                    ("around", "round the whole part"),
                ];
                let mut all = vec!["Click: keep".to_owned()];
                let tool = drag.tool();
                let can = |key: &str| drag.key(key).is_some();
                if can("E") && drag.keys().contains(&"E") && !tool.numbers.iter().any(|n| n.key == Some("E")) {
                    all.push("E: the other side".into());
                }
                // the few ways a key goes through are named
                for (key, _, through) in tool.keys.iter().filter(|(_, input, _)| *input == "mode") {
                    let few: Vec<&str> = through.iter().copied().filter(|way| *way != "cut").collect();
                    let does = if few.len() < 4 { few.join(", ") } else { "how it cuts".into() };
                    all.push(format!("{key}: {does}"));
                }
                let numbers = tool.numbers.iter().filter_map(|n| Some((n.key?, n.input)));
                let others = tool.keys.iter().map(|(key, input, _)| (*key, *input));
                let keys: Vec<(&str, &str)> = numbers.chain(others).collect();
                for (input, does) in SAYS {
                    let key = keys.iter().find(|(key, of)| *of == input && can(key));
                    all.extend(key.map(|(key, _)| format!("{key}: {does}")));
                }
                all.push("U: up to the face here".into());
                all.push("V: in a row".into());
                all.extend(["Digits: exact".into(), "Ctrl: snap".into(), "Escape: leave it".into()]);
                all.join("   ") + wheel(id)
            }
        };
        let word = |input: &str| {
            let value = drag.asked().and_then(|a| a.text(input)).map_or("", |t| t);
            let setting = drag.tool().command.inputs.iter().find(|s| *s.id == *input);
            // the usual one says nothing
            let usual = setting.and_then(|s| s.default.text()).unwrap_or_default();
            if value.is_empty() || value == usual {
                String::new()
            } else {
                capital(value) + "   "
            }
        };
        let number = |input: &str| {
            let number = drag.asked().and_then(|a| a.get(input)?.number());
            number.unwrap_or_default()
        };
        let text = |input: &str| drag.asked().and_then(|a| a.text(input)).map_or("", |t| t);
        // pulled out of the face a cut puts something on
        let how = match way_of(text("mode"), text("until"), number("depth")) {
            way if way == text("mode") => word("mode"),
            way => capital(way) + "   ",
        } + &word("until");
        [format!("{}   {how}{numbers}", name(id)).trim_end().to_owned(), keys]
    }
}

/// Whether a cutter only parts a face, and takes nothing out.
pub(crate) fn draws_face(run: &Running) -> bool {
    let asked = run.drag.asked();
    asked.and_then(|a| a.text("mode")).is_some_and(|mode| **mode == *"face")
}

fn hold(start: &Start) -> Hold {
    Hold {
        middle: start.at,
        axes: start.axes,
        wide: start.wide,
        deep: start.deep,
        round: start.round,
        through: start.through,
        ..Hold::default()
    }
}

fn length(units: &Units, x: f64) -> String {
    let unit = shown_unit(units, "m");
    unit.write(x, decimals(&unit))
}

fn wheel(id: &str) -> &'static str {
    if id == "cut_sides" { "   Wheel: sides" } else { "" }
}

fn name(id: &str) -> &'static str {
    orrastra_core::command(&format!("tool_{id}")).map_or("Cut", |c| c.name)
}

fn capital(word: &str) -> String {
    let (first, rest) = word.split_at(word.len().min(1));
    first.to_uppercase() + rest
}
