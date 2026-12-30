// SPDX-License-Identifier: GPL-3.0-or-later
//! What the person allowed scripts and add-ons to do. It is kept on this PC and never in a scene.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use orrastra_scene::{Map, Value};

use crate::lock;
use crate::paper::Paper;

#[derive(Clone)]
pub(crate) struct Rights(Arc<Shared>);

struct Shared {
    all: Mutex<Map>,
    paper: Option<Paper>,
    offline: bool,
}

impl Rights {
    /// `offline`: nothing goes online this time, whatever was allowed.
    pub fn open(path: Option<PathBuf>, offline: bool, failed: impl Fn(String) + Send + 'static) -> Rights {
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let all = match text.map(|t| Value::read(&t)) {
            Some(Ok(Value::Map(all))) => all,
            _ => Map::default(), // nothing is allowed that is not written there
        };
        Rights(Arc::new(Shared {
            all: Mutex::new(all),
            paper: path.map(|p| Paper::new(p, failed)),
            offline,
        }))
    }

    fn set(&self, name: &str, value: Value) {
        let mut all = lock(&self.0.all);
        all.set(name, value);
        if let Some(paper) = &self.0.paper {
            paper.write(Value::Map(all.clone()).write());
        }
    }

    pub fn flush(&self) {
        self.0.paper.iter().for_each(Paper::flush);
    }

    /// What a script and each add-on may have at most, in GB. 0: as much as there is.
    pub fn memory(&self) -> f64 {
        let set = lock(&self.0.all).get("memory").and_then(Value::number);
        set.filter(|m| (0.0..1e6).contains(m)).unwrap_or(8.0)
    }

    pub fn set_memory(&self, gb: f64) {
        self.set("memory", gb.into());
    }

    pub fn online(&self) -> bool {
        !self.0.offline && lock(&self.0.all).get("online") == Some(&Value::Bool(true))
    }

    pub fn set_online(&self, on: bool) {
        self.set("online", on.into());
    }

    /// Whether the person said of a script with exactly these letters that it may always run by itself.
    pub fn allows(&self, contents: &str) -> bool {
        lock(&self.0.all)
            .map("scripts")
            .is_some_and(|s| s.get(contents).is_some())
    }

    /// `name` is only for people who read the file.
    pub fn allow(&self, contents: &str, name: &str) {
        let mut scripts = lock(&self.0.all).map("scripts").cloned().unwrap_or_default();
        scripts.set(contents, name.into());
        self.set("scripts", Value::Map(scripts));
    }

    /// What is set for an add-on: `on`, and its own settings under `settings`.
    pub fn addon(&self, id: &str) -> Map {
        let all = lock(&self.0.all);
        all.map("addons").and_then(|a| a.map(id)).cloned().unwrap_or_default()
    }

    pub fn set_addon(&self, id: &str, to: Option<Map>) {
        let mut addons = lock(&self.0.all).map("addons").cloned().unwrap_or_default();
        match to {
            Some(to) => addons.set(id, Value::Map(to)),
            None => drop(addons.take(id)),
        }
        self.set("addons", Value::Map(addons));
    }
}
