// SPDX-License-Identifier: GPL-3.0-or-later
//! The mask of the object that is sculpted, for the view: what brushes may not touch is darker.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::{Kit, SCULPT, is_masked, sculpted_by};
use orrastra_field::Shape;
use orrastra_render::Masked;
use orrastra_scene::{Name, Value};
use orrastra_sculpt::{Coated, Middles, Onto, Strokes, carries, masks};
use orrastra_view::Parts;

use crate::Inside;
use crate::grab::part_of;
use crate::sculpting::below;

#[derive(Default)]
pub(crate) struct Masking {
    /// What was worked out last, and of what. None where nothing is masked.
    found: Option<(Asked, Option<Found>)>,
    finds: Option<(Asked, Receiver<Option<Found>>)>,
}

#[derive(Clone)]
struct Found {
    coated: Coated,
    /// None when all is masked.
    middles: Option<Middles>,
}

#[derive(Clone, PartialEq)]
struct Asked {
    /// The Sculpt step.
    node: Name,
    strokes: Value,
    shape: Held,
}

/// Held so that no other shape can lie in its place.
#[derive(Clone)]
struct Held(Arc<Shape>);

impl PartialEq for Held {
    fn eq(&self, o: &Held) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}

impl Inside {
    /// Looks after the mask, once for each picture of the window.
    pub(crate) fn masks(&mut self, parts: &Parts) {
        if let Some((_, answer)) = &self.masking.finds {
            match answer.try_recv() {
                Ok(found) => self.masking.found = self.masking.finds.take().map(|(asked, _)| (asked, found)),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.masking.finds = None,
            }
        }
        let Some((asked, tiles, on, onto)) = self.asks_mask(parts) else {
            self.masking = Masking::default();
            return;
        };
        let found = self.masking.found.take_if(|(of, _)| of.node != asked.node);
        drop(found); // it is of another object
        let known = self.masking.found.as_ref();
        // a stroke that changes the shape leaves the mask as it is
        let waits = self.masking.finds.is_some() || self.sculpts_now() && known.is_some();
        if waits || known.is_some_and(|(of, _)| *of == asked) {
            return;
        }
        let (of, before) = (asked.clone(), known.and_then(|(_, found)| Some(found.clone()?.coated)));
        let answer = self.work_out(move |job| {
            let strokes = Strokes::read(&of.strokes)?;
            let (below, clay) = orrastra_sculpt::clay(job, &of.node, &on, &onto, &strokes, &tiles)?;
            let mask = clay.mask();
            if mask.is_empty() {
                return Ok(None);
            }
            Ok(Some(Found {
                coated: mask.coat(job, &of.shape.0, before.as_ref())?,
                middles: Middles::of(job, &below, &clay)?,
            }))
        });
        self.masking.finds = Some((asked, answer));
    }

    /// The mask of which object is wanted, and the tiles and the shape of its Sculpt step.
    fn asks_mask(&self, parts: &Parts) -> Option<(Asked, Value, Arc<Shape>, Onto)> {
        if self.look.tool != Some(SCULPT) {
            return None;
        }
        let object = self.now.active.as_ref().filter(|a| self.is_picked.contains(*a))?;
        let (part, scene) = (part_of(parts, object)?, &self.now.scene);
        let node = sculpted_by(scene, object, &part.place.turn)?;
        let on = below(part, &node, true)?;
        let setting = |id| scene.nodes().get(&node)?.setting(id).cloned();
        let (strokes, tiles) = (setting("strokes")?, setting("tiles").unwrap_or(Value::Null));
        let onto = self.onto_before(parts, part, &node, &strokes).ok()?;
        let shape = Held(part.shape.shape()?.clone());
        Some((Asked { node, strokes, shape }, tiles, on, onto))
    }

    /// For the view.
    pub(crate) fn masked(&self) -> Option<(Name, Masked)> {
        let (_, found) = self.masking.found.as_ref()?;
        let found = &found.as_ref()?.coated;
        let masked = Masked {
            coat: found.coat.clone(),
            channel: Coated::channel(),
            inverted: found.is_inverted(),
        };
        Some((self.now.active.clone()?, masked))
    }

    /// The object whose part is to go when things are moved, turned and sized now: the one that is sculpted, if some of it is
    /// masked.
    pub(crate) fn masked_object(&self) -> Option<Name> {
        if self.look.tool != Some(SCULPT) {
            return None;
        }
        let object = self.now.active.as_ref().filter(|a| self.is_picked.contains(*a))?;
        let parts = self.parts.get();
        let place = part_of(&parts, object)?.place.turn;
        is_masked(&self.now.scene, object, &place).then(|| object.clone())
    }

    /// The middles of what the mask leaves free, or why they aren't there.
    pub(crate) fn part_middles(&self) -> Result<Middles, &'static str> {
        let found = self.masking.found.as_ref().and_then(|(_, found)| found.as_ref());
        match found.map(|found| found.middles) {
            Some(Some(middles)) => Ok(middles),
            Some(None) => Err("All of this object is masked, so nothing of it can go"),
            None => Err("What the mask leaves free is still being worked out. Try again in a moment"),
        }
    }

    /// Whether the arrows and rings of a part are in the hand, and no brush.
    pub(crate) fn carries_part(&self) -> bool {
        let brushes = self.look.brushes();
        self.look.tool == Some(SCULPT) && brushes.kit() == Kit::Sculpt && carries(&brushes.brush(false))
    }

    /// Whether the brush in the hand changes the mask.
    pub(crate) fn has_mask_brush(&self) -> bool {
        let brushes = self.look.brushes();
        self.look.tool == Some(SCULPT) && brushes.kit() == Kit::Sculpt && masks(&brushes.brush(false))
    }

    /// As in other programs, while the Mask brush is in the hand. Else this key is for what is picked.
    pub(crate) fn mask_keys(&mut self, ui: &mut orrastra_ui::Ui) {
        if self.has_mask_brush() && ui.key("Ctrl+I") {
            self.desk.run("sculpt_mask_invert", []);
        }
    }
}
