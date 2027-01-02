// SPDX-License-Identifier: GPL-3.0-or-later
//! A step of a shape made again by the hand: where the next copy goes, or where the middle of a ring is.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::{Repeats, command, repeats};
use orrastra_field::stand;
use orrastra_scene::{Map, Name, Rotation, V3, Value, minus};
use orrastra_tools::{Drag, Hold, Speaks, tool};
use orrastra_ui::Ui;

use orrastra_view::Parts;

use crate::Inside;
use crate::grab::part_of;
use crate::view::pointer;

/// What begins once the tool before it is over, and its command done.
pub(crate) enum Next {
    Tool(&'static str),
    /// The cut that was just kept is made again, and it was drawn here.
    Repeat {
        cut: Option<Name>,
        at: Option<V3>,
    },
    /// Instead of by the hand: along the edges, or over the whole face.
    Ask(&'static str, Map),
}

/// What is to be repeated, and where it stands by now, which a job finds.
pub(crate) struct Begins {
    of: Repeats,
    nodes: Arc<[Name]>,
    at: Receiver<V3>,
}

impl Inside {
    /// Begins with the step that is picked. Until the hand moves there is nothing to see of it. `near` says which of the sides of a
    /// mirrored part the hand is on; else it is where a part of it is picked.
    pub(crate) fn repeats(&mut self, ui: &mut Ui, near: Option<V3>) {
        let near = near.or_else(|| {
            let part = self.now.parts.first()?;
            let parts = self.parts.get();
            Some(part_of(&parts, part.object.as_ref()?)?.place.point(part.at))
        });
        let of = match repeats(&self.now, near) {
            Ok(of) => of,
            Err(why) => return self.desk.tell(&format!("{why:#}"), true),
        };
        let parts = self.parts.get();
        let (at, on, seen) = (of.at, of.on.clone(), of.seen());
        let part = part_of(&parts, &of.object).map(|part| (part.shape.shape().cloned(), part.place));
        // it goes along with its face, and what is written is where it was when it was made
        let at = self.work_out(move |_| {
            let went = on.and_then(|on| {
                let (shape, place) = part?;
                let now = stand(&shape?, &on.handle.of[0], on.rest, on.at).ok()?;
                Some(place.way(seen(minus(now.at, on.at))))
            });
            Ok(went.map_or(at, |by| std::array::from_fn(|i| at[i] + by[i])))
        });
        let nodes = self.now.nodes.to_vec().into();
        self.repeating = Some(Begins { of, nodes, at });
        ui.again(0.0);
    }

    /// The hand has it, once it is known where it stands.
    pub(crate) fn repeats_now(&mut self, ui: &mut Ui) {
        let Some(begins) = self.repeating.take() else { return };
        let at = match begins.at.try_recv() {
            Ok(at) => at,
            Err(TryRecvError::Disconnected) => begins.of.at,
            Err(TryRecvError::Empty) => {
                self.repeating = Some(begins);
                return ui.again(0.01);
            }
        };
        let Some(tool) = tool("pattern").filter(|_| self.drag.is_none()) else {
            return;
        };
        let of = begins.of;
        let mut given = Map::default();
        // the same id for all that one drag does, so the view can go ahead of the scene
        let new = command(tool.command.id).and_then(|c| c.ready(&Default::default()).0.get("new").cloned());
        given.set("new", new.unwrap_or(Value::Null));
        given.set(
            "nodes",
            Value::List(begins.nodes.iter().cloned().map(Value::Text).collect()),
        );
        given.set("object", Value::Text(of.object.clone()));
        given.set("seen_at", at.into());
        let hold = Hold {
            given,
            middle: at,
            axes: of.axes,
            speaks: Speaks::These(Rotation::of(&of.axes)),
            local: true,
            plane: Some(of.axes),
            snapping: self.look.handling.snapping,
            ..Hold::default()
        };
        let here = self.view_is_here();
        let inside = ui.mouse().filter(|m| here && self.view_area.has(*m));
        let mut start = pointer(ui, self.view_area, inside.unwrap_or(self.view_area.middle()));
        if inside.is_some() {
            // the next copy lies under the pointer
            let [x, y, _] = self.look.view().camera.place(at);
            start.at = [x, y];
        }
        let mut run = self.starts(ui, tool, hold, start);
        (run.inside, run.pressed) = (inside.is_some(), false);
        run.stands = Some(Parts::clone(&self.parts.get())); // it lands on the part as it was, not on its own copies
        self.drag = Some(run);
        if !here {
            self.desk.wake(); // for the window with the view
        }
    }

    /// The command for which the hand gives a pattern up, when its key is pressed, with what the hand has said so far.
    pub(crate) fn repeats_otherwise(&self, ui: &mut Ui, drag: &Drag) -> Option<Next> {
        if drag.tool().command.id != "pattern" {
            return None;
        }
        let keys = [("E", "pattern_along"), ("F", "pattern_over")];
        let (_, id) = keys.into_iter().find(|(key, _)| ui.key(key))?;
        let asked = drag.asked()?;
        let mut args = Map::default();
        for name in ["nodes", "object"] {
            args.set(name, asked.get(name)?.clone());
        }
        let by = asked.get("by").and_then(Value::numbers::<3>).unwrap_or_default();
        let by = by.iter().map(|x| x * x).sum::<f64>().sqrt();
        if by > 1e-6 && asked.text("layout").is_none_or(|l| **l == *"row") {
            args.set("spacing", by.into());
            if id == "pattern_over" {
                args.set("row_spacing", by.into());
            }
        }
        Some(Next::Ask(id, args))
    }

    /// What the bar below says while it runs.
    pub(crate) fn repeat_says(&self, drag: &Drag, typing: bool) -> Option<String> {
        if drag.tool().command.id != "pattern" {
            return None;
        }
        if typing {
            return Some("Enter: keep   Escape: back   Tab: next axis   -: minus   =: sums   Backspace: delete".into());
        }
        let is = |id: &str, what: &str| drag.asked().and_then(|a| a.text(id)).is_some_and(|t| **t == *what);
        let more = match (is("layout", "ring"), is("fit", "fill")) {
            (true, _) => "Wheel: how many   V: in a row   R: copies turn along",
            (_, true) => "V: in a ring   T: how it fits   C: both ways",
            _ => "Wheel: how many   V: in a ring   T: how it fits   C: both ways",
        };
        let snap = match self.look.handling.snapping.on {
            true => "Ctrl: don't snap",
            false => "Ctrl: snap, steps",
        };
        Some(format!(
            "Click, Enter: keep   Escape: no copies   {more}   E: along the edges   F: over the face   X Y: one axis   Digits: exact   {snap}"
        ))
    }
}
