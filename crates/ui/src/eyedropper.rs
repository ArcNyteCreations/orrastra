// SPDX-License-Identifier: GPL-3.0-or-later
//! Colors taken from anywhere on the screen. The program around the window looks at the screen, as long as [`Asks::eyedropper`] says
//! so, and gives what it sees as [`Input::under`].
//!
//! [`Asks::eyedropper`]: crate::Asks
//! [`Input::under`]: crate::Input

use crate::color::Rgb;
use crate::ui::{Cursor, Id, Ui};

/// The screen where the mouse is, also outside of the window. The buttons are for the eyedropper alone: nothing else gets them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Under {
    /// Linear.
    pub color: Rgb,
    pub held: bool,
    pub let_go: bool,
    /// The other button, to have none.
    pub given_up: bool,
}

pub(crate) struct Eyedropper {
    /// The field it was started from.
    id: Id,
    taken: Vec<Rgb>,
    /// The field was there in this picture. One that is gone gets nothing.
    seen: bool,
}

pub(crate) enum Dropped {
    /// The mouse is over this one, or was drawn over some that make this one.
    Over(Rgb),
    /// All the mouse was drawn over with the button held.
    Taken(Vec<Rgb>),
}

pub(crate) const EYEDROPPER: &str = "Take a color from the screen (E).\nClick anywhere, also in other windows. Drag to take the middle of many. Esc stops";

/// The middle of many, as light.
pub(crate) fn middle(all: &[Rgb]) -> Rgb {
    let sum = |k: usize| all.iter().map(|c| c[k]).sum::<f64>();
    [0, 1, 2].map(|k| (sum(k) / all.len().max(1) as f64 * 1e6).round() / 1e6)
}

impl Ui {
    pub(crate) fn starts_eyedropper(&mut self, id: Id) {
        self.eyedropper = Some(Eyedropper {
            id,
            taken: vec![],
            seen: true,
        });
        self.asks.eyedropper = true;
        self.again(0.0);
    }

    /// When a new picture begins.
    pub(crate) fn begins_eyedropper(&mut self) {
        let away = self.away;
        self.eyedropper = self.eyedropper.take().filter(|e| e.seen && !away);
        if let Some(e) = &mut self.eyedropper {
            e.seen = false;
        }
    }

    pub(crate) fn has_eyedropper(&self, id: Id) -> bool {
        self.eyedropper.as_ref().is_some_and(|e| e.id == id)
    }

    /// What the eyedropper of this field sees or took.
    pub(crate) fn dropped(&mut self, id: Id) -> Option<Dropped> {
        let mut it = self.eyedropper.take_if(|e| e.id == id)?;
        let under = self.input.under;
        if self.key("Escape") || under.is_some_and(|u| u.given_up) {
            return None;
        }
        it.seen = true;
        if let Some(under) = under.filter(|u| u.held || u.let_go) {
            it.taken.push(under.color);
            if under.let_go {
                return Some(Dropped::Taken(it.taken));
            }
        }
        self.asks.eyedropper = true;
        self.asks.cursor = Cursor::Cross;
        self.again(0.03);
        let over = match (&it.taken[..], under) {
            ([], None) => None,
            ([], Some(under)) => Some(Dropped::Over(under.color)),
            (all, _) => Some(Dropped::Over(middle(all))),
        };
        self.eyedropper = Some(it);
        over
    }
}
