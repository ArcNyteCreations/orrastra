// SPDX-License-Identifier: GPL-3.0-or-later
//! The brushes of the Sculpt tool, as a window has them.

use std::collections::BTreeMap;

use anyhow::Result;
use orrastra_scene::{Name, Setting, Value};
use orrastra_strokes::{Brush, brush_settings};

/// Which brush is in the hand, and how each was set.
#[derive(Clone, Debug)]
pub struct Sculpts {
    name: Name,
    /// Those that were changed.
    own: BTreeMap<Name, Brush>,
    /// How large they all are: a brush that is chosen is as large as the one before.
    size: Brush,
    pub mirror: [bool; 3],
}

/// The brush that Shift brings.
const SMOOTH: &str = "Smooth";

/// These are the same for all brushes.
const SIZE: [&str; 3] = ["unit", "radius", "pixels"];

impl Default for Sculpts {
    fn default() -> Sculpts {
        let mut size = Brush::default();
        for (id, value) in [("unit", "view".into()), ("pixels", 50.0.into())] {
            size.set(id, value).expect("both fit");
        }
        Sculpts {
            name: "Draw".into(),
            own: BTreeMap::new(),
            size,
            mirror: [false; 3],
        }
    }
}

impl Sculpts {
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// Has this brush in the hand, if there is one of that name.
    pub fn take(&mut self, name: &str) {
        let mut all = orrastra_sculpt::brushes().iter();
        if all.any(|b| b.get("name").text() == Some(name)) {
            self.name = name.into();
        }
    }

    fn of(&self, name: &str) -> Brush {
        let usual = || {
            let mut all = orrastra_sculpt::brushes().iter();
            all.find(|b| b.get("name").text() == Some(name)).cloned()
        };
        let mut brush = self.own.get(name).cloned().or_else(usual).unwrap_or_default();
        for id in SIZE {
            brush.set(id, self.size.get(id)).expect("it fitted there");
        }
        brush
    }

    /// The one in the hand, or the one that smooths.
    pub fn brush(&self, smooths: bool) -> Brush {
        self.of(if smooths { SMOOTH } else { &self.name })
    }

    /// Changes a setting of the brush in the hand.
    pub fn set(&mut self, id: &str, value: Value) -> Result<()> {
        if SIZE.contains(&id) {
            return self.size.set(id, value);
        }
        let mut brush = self.of(&self.name);
        brush.set(id, value)?;
        self.own.insert(self.name.clone(), brush);
        Ok(())
    }

    /// How large it is, in the unit it has: the setting, and its number.
    pub fn size(&self) -> (&'static Setting, f64) {
        let id = if self.size.has("unit", "scene") {
            "radius"
        } else {
            "pixels"
        };
        let setting = brush_settings()
            .iter()
            .find(|s| *s.id == *id)
            .expect("every brush has one");
        (setting, self.size.number(id))
    }
}
