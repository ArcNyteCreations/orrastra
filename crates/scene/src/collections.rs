// SPDX-License-Identifier: GPL-3.0-or-later
//! A collection: a group of objects that are hidden, locked or left out together. It can be in another one, and moves nothing.

use crate::{Map, Name, Value};

/// The colors a collection can be marked with.
pub const COLORS: [&str; 8] = ["Red", "Orange", "Yellow", "Green", "Blue", "Violet", "Pink", "Brown"];

/// What the file says about a collection. What is not known here stays as it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collection {
    all: Map,
}

impl Collection {
    pub fn new(label: &str) -> Collection {
        let mut new = Collection::default();
        new.all.set("label", label.into());
        new
    }

    pub(crate) fn read(all: Map) -> Collection {
        Collection { all }
    }

    /// What the file says about it, all of it.
    pub fn all(&self) -> &Map {
        &self.all
    }

    /// What people call it. The collections of old files have only their id.
    pub fn label(&self) -> Option<&Name> {
        self.all.text("label")
    }

    /// The collection it is in.
    pub fn parent(&self) -> Option<&Name> {
        self.all.text("parent").filter(|p| !p.is_empty())
    }

    /// Whether a switch is on: "view", "viewport", "render", "selectable", or "include", without which nothing in it counts.
    pub fn is(&self, switch: &str) -> bool {
        let (key, off) = written(switch);
        self.all.get(key) != Some(&Value::Bool(off))
    }

    pub fn switch(&mut self, switch: &str, on: bool) {
        let (key, off) = written(switch);
        self.set(key, if on { Value::Null } else { off.into() });
    }

    /// Whether what is in it can be seen in the "view" or a "render", or is "selectable", as far as this one goes.
    pub fn lets(&self, what: &str) -> bool {
        self.is("include") && self.is(what) && (what != "view" || self.is("viewport"))
    }

    pub fn color(&self) -> Option<&Name> {
        self.all.text("color")
    }

    /// Writes something down; null takes it away.
    pub fn set(&mut self, name: &str, value: Value) {
        if value == Value::Null {
            self.all.take(name);
        } else {
            self.all.set(name, value);
        }
    }
}

/// How the file calls a switch, and the value that turns it off. The old app had "pick".
fn written(switch: &str) -> (&str, bool) {
    match switch {
        "selectable" => ("pick", false),
        "include" => ("exclude", true),
        other => (other, false),
    }
}
