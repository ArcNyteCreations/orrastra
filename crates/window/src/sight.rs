// SPDX-License-Identifier: GPL-3.0-or-later
//! Says so when something appears, or is undone, where the person can't see it.

use std::sync::Arc;

use orrastra_core::{Last, command, hidden_by};
use orrastra_scene::Name;
use orrastra_ui::{Button, Rect, Ui};
use orrastra_view::Parts;

use crate::Inside;
use crate::overlays::on_screen;

const WAIT: f64 = 3.0; // seconds until a shape that isn't there yet is no longer waited for
const MOST: usize = 100; // of more than these some are in sight, or the person knows; looking for all would take too long

/// What was made or undone last, and whether the person has it in sight.
#[derive(Default)]
pub struct Sight {
    made: Option<Arc<Last>>,
    undone: Arc<[Name]>,
    /// Still to look for, and since when.
    asks: Option<(Vec<Name>, f64)>,
}

impl Inside {
    /// Looks for what was made or undone last in the views this window has just drawn.
    pub fn look_for_new(&mut self, ui: &mut Ui) {
        let now = &self.now;
        let mut all: Option<&[Name]> = None;
        let same = match (&now.last, &self.sight.made) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, _) => true,
            _ => false,
        };
        if !same {
            self.sight.made = now.last.clone();
            all = now.last.as_ref().map(|last| &*last.made);
        }
        if !Arc::ptr_eq(&now.undone, &self.sight.undone) {
            self.sight.undone = now.undone.clone();
            all = Some(&now.undone);
        }
        if let Some(all) = all {
            let there = all.iter().filter(|id| now.scene.objects().get(id).is_some());
            self.sight.asks = Some((there.cloned().collect(), ui.input.time));
        }
        let Some((all, since)) = &self.sight.asks else { return };
        if all.is_empty() || all.len() > MOST || ui.input.time - since > WAIT {
            self.sight.asks = None;
            return;
        }
        let parts = self.parts.get();
        let shown = (self.shown_version(), self.wanted.time);
        if parts.of != shown || parts.waits.is_some() || self.seen.is_empty() || ui.held(Button::Left) {
            return; // whoever changes one of these draws again
        }
        let why = |id: &Name| hidden_by(&now.scene, self.wanted.time, id).into_iter().next();
        let (mut out, mut hidden) = (0, None);
        for id in all {
            match (why(id), self.is_in_sight(&parts, id)) {
                (Some(why), _) => hidden = Some(why),
                (None, Some(true)) => {
                    self.sight.asks = None;
                    return;
                }
                (None, Some(false)) => out += 1,
                (None, None) => return ui.again(0.2), // its shape may still come
            }
        }
        let what = match &**all {
            [one] => now.scene.label(one).to_string(),
            many => format!("{} objects", many.len()),
        };
        let text = match hidden {
            Some(why) if out == 0 && all.len() == 1 => format!("{what} can't be seen. {why}"),
            Some(_) if out == 0 => format!("{what} can't be seen: they are hidden"),
            _ => {
                let are = if all.len() == 1 { "is" } else { "are" };
                let key = command("frame_picked").map_or("", |c| self.chosen.key(c));
                let goes = !key.is_empty() && all.iter().any(|id| self.is_picked.contains(id));
                let how = if goes {
                    format!(". {key} goes there")
                } else {
                    String::new()
                };
                format!("{what} {are} outside the view{how}")
            }
        };
        self.sight.asks = None;
        self.desk.tell(&text, false);
    }

    /// Whether some of an object is in one of the views just drawn. None when there is nothing to go by.
    fn is_in_sight(&self, parts: &Parts, id: &Name) -> Option<bool> {
        let corners: Vec<[f64; 3]> = match parts.places.get(id) {
            Some(at) => {
                let (low, high) = Parts::bounds(parts.all.get(*at as usize).into_iter())?;
                let corner = |k: usize| std::array::from_fn(|i| if k >> i & 1 == 0 { low[i] } else { high[i] });
                (0..8).map(corner).collect()
            }
            None => {
                let empty = parts.empties.iter().find(|e| e.object == *id)?;
                let end = |k: usize| std::array::from_fn(|i| if k >> i & 1 == 0 { -empty.size } else { empty.size });
                (0..8).map(|k| empty.frame.point(end(k))).collect()
            }
        };
        Some(self.seen.iter().any(|(view, area)| {
            let camera = &self.look.views[*view].camera;
            let ends: Vec<_> = corners.iter().filter_map(|c| on_screen(camera, *area, *c)).collect();
            // partly behind the person: it may well reach into the view
            let part = !ends.is_empty() && ends.len() < corners.len();
            part || around(&ends)
                .is_some_and(|r| r.x < area.right() && r.right() > area.x && r.y < area.bottom() && r.bottom() > area.y)
        }))
    }
}

/// The least rectangle that holds these points.
fn around(points: &[[f32; 2]]) -> Option<Rect> {
    let ends = points.iter().map(|[x, y]| [*x, *y, *x, *y]);
    let [a, b, c, d] = ends.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])?;
    Some(orrastra_ui::rect(a, b, c - a, d - b))
}
