// SPDX-License-Identifier: GPL-3.0-or-later
//! The brushes of the Sculpt tool, as a window has them.

use std::collections::BTreeMap;

use anyhow::Result;
use orrastra_scene::{Map, Name, Setting, Value};
use orrastra_strokes::{Brush, brush_settings};

use crate::preferences::{Kept, PreferenceChange, Preferences};

/// Which brush is in the hand, and how each was set.
#[derive(Clone, Debug, PartialEq)]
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

/// Under this name they are kept, among the tools.
const KEPT: &str = "sculpt";

const MIRRORS: [&str; 3] = ["mirror_x", "mirror_y", "mirror_z"];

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
    /// As they were left. What doesn't fit any more is as it comes.
    pub fn read(from: &Preferences) -> Sculpts {
        let (all, mut sculpts) = (from.of_tool(KEPT), Sculpts::default());
        let put = |brush: &mut Brush, to: &Map| {
            for (id, value) in to.iter() {
                let _ = brush.set(id, value.clone());
            }
        };
        sculpts.take(all.text("brush").map_or("", |t| t));
        if let Some(size) = all.map("size") {
            put(&mut sculpts.size, size);
        }
        for (name, own) in all.map("brushes").into_iter().flat_map(Map::iter) {
            if let Some(own) = own.map() {
                let mut brush = sculpts.of(name);
                put(&mut brush, own);
                sculpts.own.insert(name.clone(), brush);
            }
        }
        sculpts.mirror = MIRRORS.map(|m| all.get(m) == Some(&Value::Bool(true)));
        sculpts
    }

    /// Keeps them for the next start.
    pub fn keep(&self, into: &Preferences) -> PreferenceChange {
        let mut all = into.of_tool(KEPT);
        let own = self.own.iter().map(|(name, brush)| {
            let all = brush.write();
            let own = all.iter().filter(|(id, _)| !SIZE.contains(&&***id));
            (
                name.clone(),
                Value::Map(own.map(|(id, v)| (id.clone(), v.clone())).collect()),
            )
        });
        all.set("brushes", Value::Map(own.collect()));
        let size = SIZE.map(|id| (id.into(), self.size.get(id)));
        all.set("size", Value::Map(size.into_iter().collect()));
        all.set("brush", Value::Text(self.name.clone()));
        for (name, on) in MIRRORS.iter().zip(self.mirror) {
            all.set(name, on.into());
        }
        PreferenceChange::Set(Kept::Tools, KEPT.into(), Some(Value::Map(all)))
    }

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
