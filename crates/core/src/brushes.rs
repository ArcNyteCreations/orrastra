// SPDX-License-Identifier: GPL-3.0-or-later
//! The brushes of a tool, as a window has them.

use std::collections::BTreeMap;

use anyhow::Result;
use orrastra_scene::{Map, Name, Setting, Value};
use orrastra_strokes::{Brush, brush_settings};

use crate::preferences::{Kept, PreferenceChange, Preferences};

/// What the brushes are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kit {
    Sculpt,
    Paint,
}

impl Kit {
    /// Those in sight first.
    pub fn all(self) -> &'static [Brush] {
        match self {
            Kit::Sculpt => orrastra_sculpt::brushes(),
            Kit::Paint => orrastra_paint::brushes(),
        }
    }

    /// What they are called.
    pub fn names(self) -> Vec<Name> {
        let names = self
            .all()
            .iter()
            .filter_map(|brush| Some(brush.get("name").text()?.into()));
        names.collect()
    }

    /// The brush that Shift brings.
    fn other(self) -> &'static str {
        match self {
            Kit::Sculpt => "Smooth",
            Kit::Paint => "Erase",
        }
    }

    /// Under this name they are kept, among the tools.
    fn kept(self) -> &'static str {
        match self {
            Kit::Sculpt => "sculpt",
            Kit::Paint => "paint",
        }
    }
}

/// Which brush is in the hand, and how each was set.
#[derive(Clone, Debug, PartialEq)]
pub struct Brushes {
    kit: Kit,
    name: Name,
    /// Those that were changed.
    own: BTreeMap<Name, Brush>,
    /// What is the same for all: a brush that is chosen is as large as the one before, and has its color.
    same: Brush,
    pub mirror: [bool; 3],
}

/// These are the same for all brushes.
const SAME: [&str; 4] = ["unit", "radius", "pixels", "paint"];

const MIRRORS: [&str; 3] = ["mirror_x", "mirror_y", "mirror_z"];

impl Brushes {
    /// As they come.
    pub fn new(kit: Kit) -> Brushes {
        let mut same = Brush::default();
        for (id, value) in [("unit", "view".into()), ("pixels", 50.0.into())] {
            same.set(id, value).expect("both fit");
        }
        if kit == Kit::Paint {
            let red = [(Name::from("albedo"), Value::from([0.5, 0.03, 0.02]))];
            let red = Value::Map(red.into_iter().collect());
            same.set("paint", red).expect("any brush can paint");
        }
        let first = kit.all()[0].get("name");
        Brushes {
            kit,
            name: first.text().expect("each has one").into(),
            own: BTreeMap::new(),
            same,
            mirror: [false; 3],
        }
    }

    /// As they were left. What doesn't fit any more is as it comes.
    pub fn read(kit: Kit, from: &Preferences) -> Brushes {
        let (all, mut brushes) = (from.of_tool(kit.kept()), Brushes::new(kit));
        let put = |brush: &mut Brush, to: &Map| {
            for (id, value) in to.iter() {
                let _ = brush.set(id, value.clone());
            }
        };
        brushes.take(all.text("brush").map_or("", |t| t));
        if let Some(size) = all.map("size") {
            put(&mut brushes.same, size);
        }
        for (name, own) in all.map("brushes").into_iter().flat_map(Map::iter) {
            if let Some(own) = own.map() {
                let mut brush = brushes.of(name);
                put(&mut brush, own);
                brushes.own.insert(name.clone(), brush);
            }
        }
        brushes.mirror = MIRRORS.map(|m| all.get(m) == Some(&Value::Bool(true)));
        brushes
    }

    /// Keeps them for the next start.
    pub fn keep(&self, into: &Preferences) -> PreferenceChange {
        let mut all = into.of_tool(self.kit.kept());
        let own = self.own.iter().map(|(name, brush)| {
            let all = brush.write();
            let own = all.iter().filter(|(id, _)| !SAME.contains(&&***id));
            (
                name.clone(),
                Value::Map(own.map(|(id, v)| (id.clone(), v.clone())).collect()),
            )
        });
        all.set("brushes", Value::Map(own.collect()));
        let same = SAME.map(|id| (id.into(), self.same.get(id))).into_iter();
        let same = same.filter(|(_, value)| *value != Value::Null);
        all.set("size", Value::Map(same.collect()));
        all.set("brush", Value::Text(self.name.clone()));
        for (name, on) in MIRRORS.iter().zip(self.mirror) {
            all.set(name, on.into());
        }
        PreferenceChange::Set(Kept::Tools, self.kit.kept().into(), Some(Value::Map(all)))
    }

    pub fn kit(&self) -> Kit {
        self.kit
    }

    pub fn name(&self) -> &Name {
        &self.name
    }

    /// Has this brush in the hand, if there is one of that name.
    pub fn take(&mut self, name: &str) {
        let mut all = self.kit.all().iter();
        if all.any(|b| b.get("name").text() == Some(name)) {
            self.name = name.into();
        }
    }

    fn of(&self, name: &str) -> Brush {
        let usual = || {
            let mut all = self.kit.all().iter();
            all.find(|b| b.get("name").text() == Some(name)).cloned()
        };
        let mut brush = self.own.get(name).cloned().or_else(usual).unwrap_or_default();
        for id in SAME {
            let value = self.same.get(id);
            if value != Value::Null {
                brush.set(id, value).expect("it fitted there");
            }
        }
        brush
    }

    /// The one in the hand, or the other, which Shift brings.
    pub fn brush(&self, other: bool) -> Brush {
        self.of(if other { self.kit.other() } else { &self.name })
    }

    /// Changes a setting of the brush in the hand.
    pub fn set(&mut self, id: &str, value: Value) -> Result<()> {
        if SAME.contains(&id) {
            return self.same.set(id, value);
        }
        let mut brush = self.of(&self.name);
        brush.set(id, value)?;
        self.own.insert(self.name.clone(), brush);
        Ok(())
    }

    /// How large it is, in the unit it has: the setting, and its number.
    pub fn size(&self) -> (&'static Setting, f64) {
        let id = if self.same.has("unit", "scene") {
            "radius"
        } else {
            "pixels"
        };
        let setting = brush_settings()
            .iter()
            .find(|s| *s.id == *id)
            .expect("every brush has one");
        (setting, self.same.number(id))
    }
}
