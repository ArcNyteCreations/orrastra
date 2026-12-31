// SPDX-License-Identifier: GPL-3.0-or-later
//! What the person allowed scripts and add-ons to do. It is kept on this PC and never in a scene.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use orrastra_scene::{Map, Name, Value};

use crate::lock;
use crate::paper::Paper;

#[derive(Clone)]
pub(crate) struct Rights(Arc<Shared>);

type Change = Box<dyn Fn(&mut Map) + Send>;

struct Shared {
    all: Mutex<Map>,
    paper: Option<(PathBuf, Paper)>,
    /// What the file doesn't have yet.
    changes: Arc<Mutex<Vec<Change>>>,
    offline: bool,
}

impl Rights {
    /// `offline`: nothing goes online this time, whatever was allowed.
    pub fn open(path: Option<PathBuf>, offline: bool, failed: impl Fn(String) + Send + 'static) -> Rights {
        let all = path.as_deref().and_then(read).unwrap_or_default(); // nothing is allowed that is not written there
        Rights(Arc::new(Shared {
            all: Mutex::new(all),
            paper: path.map(|p| (p.clone(), Paper::new(p, failed))),
            changes: Arc::default(),
            offline,
        }))
    }

    /// Changes one thing, here and in the file. Another Orrastra may have changed others there since.
    fn change(&self, what: impl Fn(&mut Map) + Send + 'static) {
        let mut all = lock(&self.0.all);
        what(&mut all);
        let Some((path, paper)) = &self.0.paper else { return };
        lock(&self.0.changes).push(Box::new(what));
        let (path, changes, here) = (path.clone(), self.0.changes.clone(), all.clone());
        paper.write(move || {
            let mut all = read(&path).unwrap_or(here);
            for change in std::mem::take(&mut *lock(&changes)) {
                change(&mut all);
            }
            Value::Map(all).write()
        });
    }

    fn set(&self, name: &'static str, value: Value) {
        self.change(move |all| all.set(name, value.clone()));
    }

    /// Changes one entry of a map in it.
    fn set_in(&self, name: &'static str, id: &str, value: Option<Value>) {
        let id = Name::from(id);
        self.change(move |all| {
            let mut each = all.map(name).cloned().unwrap_or_default();
            match &value {
                Some(value) => each.set(&id, value.clone()),
                None => drop(each.take(&id)),
            }
            all.set(name, Value::Map(each));
        });
    }

    pub fn flush(&self) {
        self.0.paper.iter().for_each(|(_, paper)| paper.flush());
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
        self.set_in("scripts", contents, Some(name.into()));
    }

    /// What is set for AI programs: `on`, and under `levels` how much each may do.
    pub fn ai(&self) -> Map {
        lock(&self.0.all).map("ai").cloned().unwrap_or_default()
    }

    pub fn set_ai(&self, to: Map) {
        self.set("ai", Value::Map(to));
    }

    /// What is set for an add-on: `on`, and its own settings under `settings`.
    pub fn addon(&self, id: &str) -> Map {
        let all = lock(&self.0.all);
        all.map("addons").and_then(|a| a.map(id)).cloned().unwrap_or_default()
    }

    pub fn set_addon(&self, id: &str, to: Option<Map>) {
        self.set_in("addons", id, to.map(Value::Map));
    }
}

fn read(path: &Path) -> Option<Map> {
    match Value::read(&std::fs::read_to_string(path).ok()?) {
        Ok(Value::Map(all)) => Some(all),
        _ => None,
    }
}
