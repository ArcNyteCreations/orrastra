// SPDX-License-Identifier: GPL-3.0-or-later
//! Pulling with the hand: a drag that begins on a point, an edge or a face takes it along, and all that is picked with it.

use std::sync::Arc;

use orrastra_core::{Args, Ask, Camera, Image};
use orrastra_field::{HandleKind, face_axes};
use orrastra_nodes::Anchor;
use orrastra_scene::{Map, Name, Rotation, Turn, V3, Value, flipped, unit, way};
use orrastra_tools::{Drag, Follows, Hold, Speaks, Tool, tool};
use orrastra_ui::{Color, Rect, Ui, theme as t};
use orrastra_view::{Part, Parts};

use crate::Inside;
use crate::grab::{Found, Grip, part_of};
use crate::overlays::line_on_screen;
use crate::view::pointer;

/// Where a shape goes through itself.
const CROSSING: Color = Color::hex(0xff2a2a);

/// Of more parts only the held one is tried before the drag, so that the window doesn't wait.
const TRIED: usize = 20;

/// So much of the way across a plane has to point to the person for the hand to go in it.
const SEEN: f64 = 0.25;

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn cross(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}

/// Square axes, by columns: the third this way, the first as near to `along` as it can be.
pub(crate) fn square(z: V3, along: V3) -> Option<Turn> {
    let off = dot(along, z);
    let x = unit(std::array::from_fn(|i| along[i] - off * z[i]))?;
    Some(flipped(&[x, cross(z, x), z]))
}

/// What a part is held by in the world.
pub(crate) struct Held {
    at: V3,
    axes: Turn,
    /// A pull without a lock stays in this plane.
    plane: Option<Turn>,
}

impl Held {
    /// The hand has it by its own axes.
    pub(crate) fn hold(&self) -> Hold {
        Hold {
            middle: self.at,
            axes: self.axes,
            speaks: Speaks::These(Rotation::of(&self.axes)),
            local: true,
            plane: self.plane,
            ..Hold::default()
        }
    }

    pub(crate) fn of(part: &Part, grip: &Grip, camera: &Camera) -> Option<Held> {
        let anchor = &grip.anchor;
        let at = part.place.point(anchor.at);
        let own = anchor.axes?.map(|axis| part.place.way(axis));
        let upright = flipped(&part.back.turn); // what is slanted keeps its sides square to these
        let outs = grip.outs.iter().map(|out| unit(way(&upright, *out)));
        let outs: Vec<V3> = outs.collect::<Option<_>>()?;
        if anchor.handle.kind == HandleKind::Face {
            // the same that its steps go by, so angles are what they say
            let [along, ..] = face_axes(anchor.axes?, grip.outs[0])?;
            let axes = square(outs[0], part.place.way(along))?;
            return Some(Held { at, axes, plane: None });
        }
        let axes = square(unit(own[2])?, own[0])?;
        let [_, _, back] = camera.axes();
        let much = |way: &V3| dot(*way, back).abs();
        let across = match outs[..] {
            [a, b] => unit(cross(a, b)),
            _ => None,
        };
        // what a cut or a block made in a face goes along that face: what is out of it changes nothing of the cut
        let on = |own| move |(_, is): &(&V3, &bool)| **is == own;
        let sides = || outs.iter().zip(&grip.own);
        let can_go = |z: &V3| sides().filter(on(true)).all(|(own, _)| dot(*own, *z).abs() < 0.9);
        let lies_on = sides().filter(on(false)).map(|(z, _)| *z);
        let lies_on = lies_on.filter(|z| much(z) > SEEN && can_go(z));
        let lies_on = lies_on.max_by(|a, b| much(a).total_cmp(&much(b)));
        // an edge goes where both of its sides go, unless that is seen from beside
        let across = across.filter(|a| much(a) > SEEN);
        let flat = lies_on
            .or(across)
            .or_else(|| outs.iter().copied().max_by(|a, b| much(a).total_cmp(&much(b))));
        let plane = flat.and_then(|z| {
            own.iter().find_map(|along| {
                let lies = unit(*along).is_some_and(|a| dot(a, z).abs() < 0.9);
                square(z, *along).filter(|_| lies)
            })
        });
        Some(Held { at, axes, plane })
    }
}

pub(crate) fn is_face(part: &Anchor) -> bool {
    part.handle.kind == HandleKind::Face
}

impl Inside {
    /// Begins to pull a part, with all that is picked when it is one of those. Without `from` the hand has no button down. False
    /// when there is none to pull.
    pub(crate) fn pulls(&mut self, ui: &mut Ui, held: &Found, from: Option<[f32; 2]>) -> bool {
        let Some(grip) = held.grip.clone() else { return false };
        let parts = self.parts.get();
        let camera = self.look.view().camera;
        let Some(on) = part_of(&parts, &held.object) else {
            return false;
        };
        if let Some(step) = self.hardware_of(&grip.anchor) {
            // all that is picked of them goes along, the held one last
            let is_picked = self.now.parts.iter().any(|p| p.name() == grip.anchor.name());
            let others = self
                .now
                .parts
                .iter()
                .filter(|p| is_picked && p.name() != grip.anchor.name());
            let (mut steps, mut held) = (vec![], vec![grip.anchor.clone()]);
            for (other, part) in others.filter_map(|p| Some((self.hardware_of(p)?, p))) {
                if other != step && !steps.contains(&other) {
                    steps.push(other);
                    held.push(part.clone());
                }
            }
            steps.push(step);
            self.moves_on_face(ui, &steps, &held, from);
            return true;
        }
        let Some(held) = Held::of(on, &grip, &camera) else {
            return false;
        };
        let picked = self.now.parts.iter().any(|p| p.name() == grip.anchor.name());
        let all: Vec<Anchor> = match picked {
            true => self
                .now
                .parts
                .iter()
                .map(|p| {
                    let now = self.stands_of(p).and_then(|f| Some(f.grip.as_ref()?.anchor.clone()));
                    now.unwrap_or_else(|| p.clone())
                })
                .collect(),
            false => vec![grip.anchor.clone()],
        };
        // faces go out of the shape, each its own way; with points and edges among them all go one way
        let id = if all.iter().all(is_face) {
            "pull_face"
        } else {
            "pull_part"
        };
        let Some(tool) = tool(id) else { return false };
        let mut given = Map::default();
        given.set("parts", Value::List(all.iter().map(Anchor::write).collect()));
        // the points of a free shape always do
        let is_free = |p: &Anchor| {
            let step = self.now.scene.nodes().get(&p.handle.of[p.on].by);
            step.is_some_and(|n| *n.kind == *"cage")
        };
        if all.iter().any(is_free) {
            given.set("alone", true.into());
        }
        let hold = Hold {
            given,
            snapping: self.look.handling.snapping,
            ..held.hold()
        };
        let objects = all.iter().filter_map(|p| p.object.clone()).collect();
        self.takes(ui, tool, hold, objects, from);
        true
    }

    /// The hole, screw, vent, panel or kit piece that a part is of. Its size is in its settings, so the hand takes it along as a whole.
    fn hardware_of(&self, part: &Anchor) -> Option<Name> {
        self.put_there(&part.handle.of.get(part.on)?.by)
    }

    /// What was put on a face as a whole, by what made one of its faces. None for a cut: that is pulled by its faces.
    pub(crate) fn put_there(&self, by: &str) -> Option<Name> {
        let step = self.now.puts(by)?;
        let node = self.now.scene.nodes().get(&step)?;
        (*node.kind != *"cut").then_some(step)
    }

    /// The same for the steps that are picked, by a key.
    pub(crate) fn moves_picked_on_face(&mut self, ui: &mut Ui) {
        let steps: Vec<Name> = self.now.on_faces().cloned().collect();
        // by the image that was clicked or pointed at, when that is of the last one
        let held = self.cutter.points_at(steps.last());
        self.moves_on_face(ui, &steps, held.as_slice(), None);
    }

    /// Begins to move these steps along the faces they stand on. The last one is held, by the first of `held_by`: that can be in an image
    /// of it.
    fn moves_on_face(&mut self, ui: &mut Ui, steps: &[Name], held_by: &[Anchor], from: Option<[f32; 2]>) {
        let held = steps.last().and_then(|step| {
            let object = self.now.object_of_step(step)?;
            let parts = self.parts.get();
            let place = part_of(&parts, &object)?.place;
            let (stands, _) = orrastra_nodes::stands_now(&self.now.scene, step, self.time())?;
            let (at, mut turn) = (stands.at, flipped(&stands.turn));
            let image = held_by
                .first()
                .map(|part| Image::of_part(&self.now.scene, self.time(), &object, part));
            let at = image.as_ref().map_or(at, |image| image.point(at));
            if let Some(image) = &image {
                turn = turn.map(|way| image.way(way));
            }
            let way = |i: usize| unit(place.way(turn[i]));
            let axes = square(way(2)?, way(0)?)?;
            Some(Held {
                at: place.point(at),
                axes,
                plane: Some(axes),
            })
        });
        let (Some(held), Some(tool)) = (held, tool("move_on_face")) else {
            return self
                .desk
                .tell("It is not in the view, so there is nothing to hold it by", true);
        };
        let mut given = Map::default();
        given.set("nodes", Value::List(steps.iter().cloned().map(Value::Text).collect()));
        if !held_by.is_empty() {
            given.set("parts", Value::List(held_by.iter().map(Anchor::write).collect()));
        }
        let hold = Hold {
            given,
            snapping: self.look.handling.snapping,
            ..held.hold()
        };
        let objects = steps.iter().filter_map(|s| self.now.object_of_step(s)).collect();
        self.takes(ui, tool, hold, objects, from);
    }

    /// Begins a tool on parts or steps of these objects, of which the last is held. False when they can't go: that is said now, not at each move of the hand.
    pub(crate) fn takes(
        &mut self,
        ui: &mut Ui,
        tool: Arc<Tool>,
        hold: Hold,
        objects: Vec<Name>,
        from: Option<[f32; 2]>,
    ) -> bool {
        let mut tries = hold.given.clone();
        for name in ["parts", "nodes"] {
            let all = tries.get(name).and_then(Value::list);
            if let Some([.., last]) = all.filter(|all| all.len() > TRIED) {
                tries.set(name, Value::List([last.clone()].into()));
            }
        }
        const LITTLE: f64 = 1e-6;
        let first = tool.numbers[0];
        let far: Value = match first.follows {
            Follows::Place => hold
                .plane
                .map_or([LITTLE; 3], |p| [0, 1, 2].map(|i| LITTLE * (p[i][0] + p[i][1])))
                .into(),
            Follows::Times => [1.0 + LITTLE; 3].into(),
            _ => LITTLE.into(),
        };
        tries.set(first.input, far);
        let ask = Ask {
            id: tool.command.id.into(),
            args: Args(tries),
            drag: None,
        };
        if let Err(why) = ask.on(&self.now) {
            self.desk.tell(&format!("{why:#}"), true);
            return false;
        }
        let here = self.view_is_here();
        let inside = from.or(ui.mouse().filter(|m| here && self.view_area.has(*m)));
        let start = pointer(ui, self.view_area, inside.unwrap_or(self.view_area.middle()));
        let mut run = self.starts(ui, tool, hold, start);
        run.inside = inside.is_some();
        run.pressed = from.is_some();
        run.held = Arc::new(objects.into_iter().collect());
        self.drag = Some(run);
        if !here {
            self.desk.wake(); // for the window with the view
        }
        true
    }

    /// The same for what is picked, by a key.
    pub(crate) fn pulls_picked(&mut self, ui: &mut Ui) {
        if self.now.parts.is_empty() {
            self.desk.tell("No points, edges or faces are picked", true);
            return;
        }
        let Some(found) = self.now.parts.last().and_then(|p| self.stands_of(p)) else {
            self.desk
                .tell("The points, edges or faces that are picked are not in the view", true);
            return;
        };
        if !self.pulls(ui, &found, None) {
            self.desk.tell("There is nothing here to pull", true);
        }
    }

    /// Where a free shape goes through itself, and where its faces in one plane meet: on what is picked, and on what the hand has.
    pub(crate) fn crossing_marks(&self, ui: &mut Ui, view: Rect, camera: &Camera, parts: &Parts) {
        let held = self.drag.as_ref().map(|run| &run.held);
        for part in parts.all.iter() {
            if !self.is_picked.contains(&part.object) && !held.is_some_and(|held| held.contains(&part.object)) {
                continue;
            }
            let back = flipped(&part.back.turn);
            for (ends, out) in part.shape.partings() {
                let ends = ends.map(|p| part.place.point(p));
                let to: V3 = match camera.flat {
                    true => camera.axes()[2],
                    false => std::array::from_fn(|i| camera.eye()[i] - ends[0][i]),
                };
                if dot(way(&back, out), to) > 0.0
                    && let Some([a, b]) = line_on_screen(camera, view, ends)
                {
                    ui.line(a, b, 1.0, t::APP.thin(0.8));
                }
            }
            for ends in part.shape.crossings() {
                if let Some([a, b]) = line_on_screen(camera, view, ends.map(|p| part.place.point(p))) {
                    ui.line(a, b, 4.0, t::APP.thin(0.5)); // so that it shows on anything
                    ui.line(a, b, 2.0, CROSSING);
                }
            }
        }
    }

    /// What the bar below says while something is pulled.
    pub(crate) fn pull_says(&self, drag: &Drag, pressed: bool, typed: bool) -> Option<String> {
        let id = drag.tool().command.id;
        ["pull", "move_on_face"].contains(&id).then(|| {
            if typed {
                return "Enter: keep   Escape: back   Tab: next axis   -: minus   =: sums   Backspace: delete".into();
            }
            let keep = if pressed { "Let go" } else { "Click, Enter" };
            let axes = match drag.follows() {
                Some(Follows::Place) => "   X Y Z: one axis   Shift+X: all but X",
                _ => "",
            };
            let alone = drag.setting_now("alone") == Some(true.into());
            let folds = match (alone, drag.follows()) {
                _ if id == "move_on_face" => "",
                (true, _) => "   F: turn the fold",
                (false, Some(Follows::Place)) => "   G: this alone",
                _ => "",
            };
            let snap = match self.look.handling.snapping.on {
                true => "Ctrl: don't snap",
                false => "Ctrl: snap, steps",
            };
            format!("{keep}: keep   Escape: back{folds}{axes}   Digits: exact   {snap}   Shift: fine   Arrows: nudge")
        })
    }
}
