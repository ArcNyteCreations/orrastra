// SPDX-License-Identifier: GPL-3.0-or-later
//! What extruding, insetting, moving, tilting and bridging faces need of the window: which faces the hand takes hold of, and how far they can go.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::{command, folded_room};
use orrastra_nodes::{Anchor, can_bridge, can_move, face_room};
use orrastra_scene::{Map, Value};
use orrastra_tools::{Drag, Hold, tool};
use orrastra_ui::Ui;
use orrastra_view::Parts;

use crate::Inside;
use crate::grab::{Found, Grip, part_of};
use crate::pulling::{Held, is_face};
use crate::side::shown_unit;

/// How deep an inset goes that was never used before: some is needed, or there would be nothing to see of it.
const DEPTH: f64 = -0.01;

/// The tools that take a face along with the walls beside it.
const MOVES: [&str; 2] = ["offset_faces", "tilt_faces"];

/// The depth of the last inset is used again only up to this part of the smallest side of what is held.
const MOST_KEPT: f64 = 0.25;

/// How wide a rim can get around what is held, and how deep it can go where that is the whole end of a part. In the world.
type Most = (f64, Option<f64>);

#[derive(Default)]
pub(crate) enum FaceRoom {
    #[default]
    Unasked,
    /// Of this drag.
    Coming(u64, Receiver<Result<Most, &'static str>>),
    Known(u64, Most),
}

/// Two faces that are looked at, and whether a bridge can join them.
pub(crate) struct Bridging {
    faces: Vec<Anchor>,
    coming: Receiver<Result<(), String>>,
}

impl Inside {
    /// Begins one of these with the faces that are picked.
    pub(crate) fn extrudes(&mut self, ui: &mut Ui, id: &str) {
        self.extrudes_if(ui, id, false);
    }

    /// Begins the bridge once it is known that it can join the two faces, or says why not and leaves the object as it is.
    pub(crate) fn bridge_comes(&mut self, ui: &mut Ui) {
        let Some(asked) = self.bridging.take() else { return };
        match asked.coming.try_recv() {
            Err(TryRecvError::Empty) => self.bridging = Some(asked),
            Err(TryRecvError::Disconnected) => {}
            // the person may have gone on to something else
            Ok(_) if self.drag.is_some() || self.now.parts[..] != asked.faces[..] => {}
            Ok(Ok(())) => self.extrudes_if(ui, "bridge_faces", true),
            Ok(Err(why)) => self.desk.tell(&why, true),
        }
    }

    fn extrudes_if(&mut self, ui: &mut Ui, id: &str, fits: bool) {
        let Some(tool) = tool(id) else { return };
        let picked: Vec<Anchor> = self.now.parts.iter().filter(|p| is_face(p)).cloned().collect();
        let found: Vec<(Found, Arc<Grip>)> = picked
            .iter()
            .filter_map(|p| self.stands_of(p).and_then(|f| Some((f.clone(), f.grip?))))
            .collect();
        let Some((last, grip)) = found.last() else {
            self.desk.tell(
                match picked.is_empty() {
                    true => "Pick a flat face first: with the Shape tool, 3 lights up only faces",
                    false => "The faces that are picked are not in the view",
                },
                true,
            );
            return;
        };
        if found.iter().any(|(_, grip)| !grip.flat) {
            self.desk.tell(
                match id {
                    "bridge_faces" => "A bridge goes from one flat face to another, and one of these is round",
                    _ => "A round face can't go as a whole. Pull it instead: that changes its radius",
                },
                true,
            );
            return;
        }
        let parts = self.parts.get();
        let camera = self.look.view().camera;
        let Some(on) = part_of(&parts, &last.object) else {
            return;
        };
        let Some(held) = Held::of(on, grip, &camera) else {
            return;
        };
        let all: Vec<Anchor> = found.iter().map(|(_, grip)| grip.anchor.clone()).collect();
        if id == "bridge_faces"
            && !fits
            && let [(a, _), (b, _)] = &found[..]
            && a.object == b.object
            && let Some(shape) = on.shape.shape().cloned()
            && let [one, other] = <[Anchor; 2]>::try_from(all.clone()).expect("they are two")
        {
            let can = move |_: &Arc<_>| Ok(can_bridge(&shape, [&one, &other]).map_err(|why| format!("{why:#}")));
            self.bridging = Some(Bridging {
                faces: self.now.parts.to_vec(),
                coming: self.work_out(can),
            });
            return;
        }
        let mut given = Map::default();
        given.set("parts", Value::List(all.iter().map(Anchor::write).collect()));
        // the same id for all that one drag does, so the view can go ahead of the scene
        let new = command(id).and_then(|c| c.ready(&Default::default()).0.get("new").cloned());
        given.set("new", new.unwrap_or(Value::Null));
        if id == "inset_faces" {
            let kept = self.chosen.of_tool(id).get("depth").cloned();
            // one that went far into another part, or through it, would do harm to this one before the hand moves
            let least = Parts::bounds(std::iter::once(on)).map_or(0.0, |(low, high)| {
                (0..3).map(|i| high[i] - low[i]).fold(f64::MAX, f64::min)
            });
            let fits = |v: &Value| v.number().is_some_and(|d| d.abs() <= least * MOST_KEPT);
            given.set("depth", kept.filter(fits).unwrap_or_else(|| DEPTH.into()));
        }
        let hold = Hold {
            given,
            snapping: self.look.handling.snapping,
            ..held.hold()
        };
        let objects = all.iter().filter_map(|p| p.object.clone()).collect();
        if !self.takes(ui, tool, hold, objects, None) {
            return;
        }
        if id == "tilt_faces"
            && let Some(mut run) = self.drag.take()
        {
            // the one of its two axes that points more to the person, or the hand would hardly see it turn
            let axes = held.hold().axes;
            let [_, _, back] = camera.axes();
            let much = |i: usize| (0..3).map(|k| axes[k][i] * back[k]).sum::<f64>().abs();
            if let Some(other) = run.drag.key("Y").filter(|_| much(1) > much(0)) {
                self.told(&mut run, other, &camera);
            }
            self.drag = Some(run);
        }
        if id == "bridge_faces" {
            return; // it says itself what it can't do
        }
        let Some(run) = &self.drag else { return };
        let own = all.into_iter().filter(|p| p.object.as_ref() == Some(&last.object));
        let (own, place) = (own.collect::<Vec<_>>(), on.place);
        if !MOVES.contains(&id)
            && let Some(wide) = folded_room(&self.now, &own, true)
        {
            self.face_room = FaceRoom::Known(run.drag.number(), (wide, None));
            return;
        }
        if let Some(shape) = on.shape.shape().cloned() {
            let number = run.drag.number();
            let size = place.turn.iter().map(|row| row[0] * row[0]).sum::<f64>().sqrt();
            let goes_whole = MOVES.contains(&id);
            let coming = self.work_out(move |_| {
                let with: Vec<_> = own.iter().map(|face| face.handle.of[0].clone()).collect();
                let moves = own.iter().filter(|_| goes_whole).try_for_each(|face| can_move(&shape, face, &with));
                let room = || face_room(&shape, &own).ok_or("The outline of this face can't be read, so nothing can be made out of it. Cut with an outline of your own instead");
                Ok(moves.and_then(|()| room()).map(|(x, d)| (x * size, d.map(|d| d * size))))
            });
            self.face_room = FaceRoom::Coming(number, coming);
        }
    }

    /// Takes what the job found.
    pub(crate) fn face_room_comes(&mut self) {
        if let FaceRoom::Coming(of, coming) = &self.face_room
            && let Ok(found) = coming.try_recv()
        {
            self.face_room = match found {
                Ok(most) => FaceRoom::Known(*of, most),
                Err(why) => {
                    self.desk.tell(why, true);
                    FaceRoom::Unasked
                }
            };
        }
    }

    /// What to show of a number while it changes: a rim grows no further than to its stop, however far the hand goes.
    pub(crate) fn up_to_its_stop(&self, drag: &Drag, input: &str, went: f64) -> f64 {
        let rim = [("extrude", "inset"), ("inset_faces", "width")].contains(&(drag.tool().command.id, input));
        let outset = drag.asked().and_then(|a| a.get("outset")) == Some(&true.into());
        match self.face_room {
            FaceRoom::Known(of, (most, _)) if rim && !outset && of == drag.number() => went.min(most),
            _ => went,
        }
    }

    /// What the bar below says while one of these runs.
    pub(crate) fn extrude_says(&self, drag: &Drag, pressed: bool, typing: bool) -> Option<String> {
        let id = drag.tool().command.id;
        let more = match id {
            "extrude" => "I: rim",
            "inset_faces" => "D: depth   O: outset",
            "offset_faces" => "",
            "tilt_faces" => "Y: the other way   H: what stays",
            "bridge_faces" => "Wheel: roundness",
            _ => return None,
        };
        let keep = if pressed { "Let go" } else { "Click, Enter" };
        let asked = |id: &str| drag.asked().and_then(|a| a.get(id)).cloned();
        let wide = asked(if id == "extrude" { "inset" } else { "width" }).and_then(|v| v.number());
        let outset = asked("outset") == Some(true.into());
        let unit = shown_unit(&self.units, "m");
        let size = |x: f64| {
            let long = format!("{:.3}", unit.out(x));
            let shown = long.trim_end_matches('0').trim_end_matches('.').to_owned();
            format!("{shown} {}", if unit.shown.is_empty() { unit.kept } else { unit.shown })
        };
        let far = asked(if id == "inset_faces" { "depth" } else { "distance" }).and_then(|v| v.number());
        let stops = match self.face_room {
            FaceRoom::Known(of, (most, _)) if of == drag.number() && !outset && wide.is_some_and(|w| w >= most) => {
                format!("The rim stops at {}   ", size(most))
            }
            FaceRoom::Known(of, (_, Some(deep)))
                if of == drag.number() && wide.is_none_or(|w| w <= 0.0) && far.is_some_and(|d| -d >= deep) =>
            {
                format!("It stops at {}, or nothing would be left   ", size(deep))
            }
            _ => String::new(),
        };
        if typing {
            return (!stops.is_empty()).then(|| format!("{stops}Enter: keep   Escape: back   Backspace: delete"));
        }
        let several = if self.now.parts.len() > 1 && !MOVES.contains(&id) && id != "bridge_faces" {
            "   T: each on its own"
        } else {
            ""
        };
        Some(format!(
            "{stops}{keep}: keep   Escape: back{}{more}{several}   Digits: exact   Ctrl: steps   Shift: fine",
            if more.is_empty() { "" } else { "   " }
        ))
    }
}
