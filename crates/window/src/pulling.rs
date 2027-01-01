// SPDX-License-Identifier: GPL-3.0-or-later
//! Pulling with the hand: a drag that begins on a point, an edge or a face takes it along, and all that is picked with it.

use std::sync::Arc;

use orrastra_core::{Args, Ask, Camera};
use orrastra_field::HandleKind;
use orrastra_nodes::Anchor;
use orrastra_scene::{Map, Name, Rotation, Turn, V3, Value, flipped, unit, way};
use orrastra_tools::{Drag, Follows, Hold, Speaks, tool};
use orrastra_ui::Ui;
use orrastra_view::Part;

use crate::Inside;
use crate::grab::{Found, Grip, part_of};
use crate::view::pointer;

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
fn square(z: V3, along: V3) -> Option<Turn> {
    let off = dot(along, z);
    let x = unit(std::array::from_fn(|i| along[i] - off * z[i]))?;
    Some(flipped(&[x, cross(z, x), z]))
}

/// What a part is held by in the world.
struct Held {
    at: V3,
    axes: Turn,
    /// A pull without a lock stays in this plane.
    plane: Option<Turn>,
}

impl Held {
    fn of(part: &Part, grip: &Grip, camera: &Camera) -> Option<Held> {
        let anchor = &grip.anchor;
        let at = part.place.point(anchor.at);
        let own = anchor.axes?.map(|axis| part.place.way(axis));
        let upright = flipped(&part.back.turn); // what is slanted keeps its sides square to these
        let outs = grip.outs.iter().map(|out| unit(way(&upright, *out)));
        let outs: Vec<V3> = outs.collect::<Option<_>>()?;
        if anchor.handle.kind == HandleKind::Face {
            let axes = own.iter().find_map(|along| {
                square(outs[0], *along).filter(|_| unit(*along).is_some_and(|a| dot(a, outs[0]).abs() < 0.9))
            })?;
            return Some(Held { at, axes, plane: None });
        }
        let axes = square(unit(own[2])?, own[0])?;
        let [_, _, back] = camera.axes();
        let much = |way: &V3| dot(*way, back).abs();
        let across = match outs[..] {
            [a, b] => unit(cross(a, b)),
            _ => None,
        };
        // an edge goes where both of its sides go, unless that is seen from beside
        let across = across.filter(|a| much(a) > SEEN);
        let flat = across.or_else(|| outs.iter().copied().max_by(|a, b| much(a).total_cmp(&much(b))));
        let plane = flat.and_then(|z| {
            own.iter().find_map(|along| {
                let lies = unit(*along).is_some_and(|a| dot(a, z).abs() < 0.9);
                square(z, *along).filter(|_| lies)
            })
        });
        Some(Held { at, axes, plane })
    }
}

fn is_face(part: &Anchor) -> bool {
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
        let Some(Held { at, axes, plane }) = Held::of(on, &grip, &camera) else {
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
        // what can't go is said now, not at each move of the hand
        let mut tries = Map::default();
        tries.set("parts", Value::List(all.iter().map(Anchor::write).collect()));
        let given = tries.clone();
        if all.len() > TRIED {
            tries.set("parts", Value::List([grip.anchor.write()].into()));
        }
        const LITTLE: f64 = 1e-6;
        let far: Value = match tool.numbers[0].follows {
            Follows::Out => LITTLE.into(),
            _ => plane
                .map_or([LITTLE; 3], |p| [0, 1, 2].map(|i| LITTLE * (p[i][0] + p[i][1])))
                .into(),
        };
        tries.set(tool.numbers[0].input, far);
        let ask = Ask {
            id: tool.command.id.into(),
            args: Args(tries),
            drag: None,
        };
        if let Err(why) = ask.on(&self.now) {
            self.desk.tell(&format!("{why:#}"), true);
            return true;
        }
        let objects: Vec<Name> = all.iter().filter_map(|p| p.object.clone()).collect();
        let hold = Hold {
            given,
            middle: at,
            axes,
            speaks: Speaks::These(Rotation::of(&axes)),
            local: true,
            plane,
            snapping: self.look.handling.snapping,
            ..Hold::default()
        };
        let here = self.view_is_here();
        let inside = from.or(ui.mouse().filter(|m| here && self.view_area.has(*m)));
        let start = pointer(ui, self.view_area, inside.unwrap_or(self.view_area.middle()));
        let kept = self.chosen.of_tool(tool.command.id);
        let mut run = self.starts(ui, tool, hold, &kept, start);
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

    /// What the bar below says while something is pulled.
    pub(crate) fn pull_says(&self, drag: &Drag, pressed: bool, typed: bool) -> Option<String> {
        (drag.tool().command.id == "pull").then(|| {
            if typed {
                return "Enter: keep   Escape: back   Tab: next axis   -: minus   =: sums   Backspace: delete".into();
            }
            let keep = if pressed { "Let go" } else { "Click, Enter" };
            let axes = match drag.follows() {
                Some(Follows::Place) => "   X Y Z: one axis   Shift+X: all but X",
                _ => "",
            };
            let snap = match self.look.handling.snapping.on {
                true => "Ctrl: don't snap",
                false => "Ctrl: snap, steps",
            };
            format!("{keep}: keep   Escape: back{axes}   Digits: exact   {snap}   Shift: fine   Arrows: nudge")
        })
    }
}
