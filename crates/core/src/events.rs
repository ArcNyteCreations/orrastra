// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts that run by themselves: with the start of Orrastra, and those a scene brings along. Opening a scene never runs
//! any that the person has not allowed, letter for letter.

use std::collections::HashSet;
use std::fs::{self, File};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use orrastra_scene::{Name, Scene, Value};

use crate::python::contents;
use crate::rights::Rights;
use crate::{Desk, Folders, LineKind, Script, lock};

/// When a script of a scene runs. "never" is one that is only kept there.
pub(crate) const WHEN: [&str; 6] = ["never", "opened", "saved", "before_render", "frame", "after_render"];
/// Those that run in the process that renders, on its copy of the scene: before the first picture, before each, and after the last.
pub(crate) const RENDERS: [&str; 3] = ["before_render", "frame", "after_render"];

/// A script a scene brings along.
#[derive(Clone, Debug)]
pub struct SceneScript {
    pub name: Name,
    pub code: Name,
    /// One of `never`, `opened`, `saved`, `before_render`, `frame` and `after_render`.
    pub when: Name,
}

/// What the person says about the scripts of a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allow {
    /// As long as this scene is open.
    Once,
    /// Whenever a scene has a script with exactly this text.
    Always,
    No,
}

#[derive(Default)]
pub(crate) struct Events {
    now: Mutex<Now>,
    going: Arc<AtomicUsize>,
}

#[derive(Default)]
struct Now {
    once: HashSet<String>,
    refused: HashSet<String>,
    waiting: Arc<[SceneScript]>,
}

/// The scripts in a scene.
pub fn scene_scripts(scene: &Scene) -> Vec<SceneScript> {
    let Some(Value::Map(all)) = scene.top("scripts") else {
        return vec![];
    };
    let read = |(name, v): (&Name, &Value)| {
        let Value::Map(v) = v else { return None };
        let when = v.text("on").filter(|w| WHEN.contains(&&***w));
        Some(SceneScript {
            name: name.clone(),
            code: v.text("code")?.clone(),
            when: when.cloned().unwrap_or("never".into()),
        })
    };
    all.iter().filter_map(read).collect()
}

/// The scripts of a scene that run with its renders.
pub fn scripts_of_render(scene: &Scene) -> Vec<Name> {
    let all = scene_scripts(scene).into_iter();
    all.filter(|s| RENDERS.contains(&&*s.when)).map(|s| s.name).collect()
}

impl Events {
    /// The scripts that would run by themselves and wait for the person's word.
    pub fn waiting(&self) -> Arc<[SceneScript]> {
        lock(&self.now).waiting.clone()
    }

    /// Something happened to the scene. Only starts a thread.
    pub fn happened(&self, desk: &Desk, rights: &Rights, event: &'static str) {
        let all: Vec<SceneScript> = scene_scripts(&desk.now().scene)
            .into_iter()
            .filter(|k| *k.when != *WHEN[0])
            .collect();
        let mut run = vec![];
        {
            let mut now = lock(&self.now);
            if event == "opened" {
                *now = Now::default();
            }
            let mut waiting = vec![];
            for script in all {
                let sum = contents(&script.code);
                if rights.allows(&sum) || now.once.contains(&sum) {
                    run.extend((*script.when == *event).then_some(script));
                } else if !now.refused.contains(&sum) {
                    waiting.push(script);
                }
            }
            now.waiting = waiting.into();
        }
        self.go(desk, run, event);
    }

    /// The scripts of a scene that run with a render, as far as the person allows them.
    pub fn of_render(&self, scene: &Scene, rights: &Rights) -> Vec<Name> {
        let now = lock(&self.now);
        let may = |s: &SceneScript| {
            let sum = contents(&s.code);
            RENDERS.contains(&&*s.when) && (rights.allows(&sum) || now.once.contains(&sum))
        };
        scene_scripts(scene).into_iter().filter(may).map(|s| s.name).collect()
    }

    /// The person's word on those that wait.
    pub fn allow(&self, desk: &Desk, rights: &Rights, how: Allow) {
        let waiting = {
            let mut now = lock(&self.now);
            let waiting = std::mem::take(&mut now.waiting);
            for script in waiting.iter() {
                let sum = contents(&script.code);
                match how {
                    Allow::Once => drop(now.once.insert(sum)),
                    Allow::Always => rights.allow(&sum, &script.name),
                    Allow::No => drop(now.refused.insert(sum)),
                }
            }
            waiting
        };
        if how != Allow::No {
            let opened = waiting.iter().filter(|s| *s.when == *"opened").cloned().collect();
            self.go(desk, opened, "");
        }
        desk.wake();
    }

    /// Runs these one after the other, and then the add-ons that listen.
    fn go(&self, desk: &Desk, scripts: Vec<SceneScript>, event: &'static str) {
        let listens = desk.addons().all().iter().any(|a| a.on && a.hears(event));
        if scripts.is_empty() && !listens {
            return;
        }
        let (desk, going) = (desk.clone(), self.go_on());
        std::thread::spawn(move || {
            for script in scripts {
                desk.python().wait(
                    &desk,
                    Script {
                        name: script.name.to_string(),
                        code: script.code.to_string(),
                        event: true,
                        ..Script::default()
                    },
                );
            }
            desk.addons().happened(&desk, event);
            drop(going);
        });
    }

    /// Something that runs by itself goes on for as long as this is kept.
    pub fn go_on(&self) -> Going {
        self.going.fetch_add(1, Ordering::AcqRel);
        Going(self.going.clone())
    }

    /// Whether any of them still runs.
    pub fn going(&self) -> bool {
        self.going.load(Ordering::Acquire) > 0
    }
}

pub(crate) struct Going(Arc<AtomicUsize>);

impl Drop for Going {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Loads the add-ons, opens what the person started Orrastra with, and runs the scripts of their `startup` folder on that. When
/// Orrastra did not come through that last time, nothing runs by itself this once.
pub(crate) fn start(desk: &Desk, folders: &Folders, open: impl FnOnce(&Desk)) {
    let mark = folders.local.join("starting");
    let _ = fs::create_dir_all(&folders.local);
    // Whoever is still starting holds the file, so one that is there and free was left by a crash.
    let broke = mark.is_file() && File::open(&mark).is_ok_and(|f| f.try_lock().is_ok());
    if broke {
        let _ = fs::remove_file(&mark);
    }
    if broke && !desk.safe() {
        desk.be_safe();
        let text = "Orrastra broke off while it started last time, so add-ons, and scripts that run by themselves, are off this once";
        desk.python().say(desk, text, LineKind::Bad);
        desk.tell(text, true);
    }
    desk.addons().read(desk);
    open(desk);
    if desk.safe() {
        return;
    }
    let held = File::create(&mark).ok().filter(|f| f.try_lock().is_ok());
    let mut files: Vec<_> = fs::read_dir(folders.person.join("startup"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "py"))
        .collect();
    files.sort();
    let mut failed = vec![];
    for file in files.into_iter().take_while(|_| !desk.over()) {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let good = match fs::read_to_string(&file) {
            Ok(code) => desk.python().wait(
                desk,
                Script {
                    name: name.clone(),
                    code,
                    event: true,
                    ..Script::default()
                },
            ),
            Err(e) => {
                desk.python()
                    .say(desk, &format!("{name} can't be read: {e}"), LineKind::Bad);
                false
            }
        };
        if !good {
            failed.push(name);
        }
    }
    desk.addons().happened(desk, "start");
    let off = desk
        .addons()
        .all()
        .iter()
        .filter(|a| a.broken.is_some())
        .map(|a| a.name.to_string())
        .collect::<Vec<_>>();
    failed.extend(off);
    if !failed.is_empty() && !desk.over() {
        let text = format!(
            "Not everything started: {}. The output of the Python panel says why",
            failed.join(", ")
        );
        desk.tell(&text, true);
    }
    for addon in desk.addons().all().iter() {
        if let Some(why) = &addon.broken {
            let text = format!("The add-on {} is off: {why}", addon.name);
            desk.python().say(desk, &text, LineKind::Bad);
        }
    }
    if held.is_some() {
        drop(held);
        let _ = fs::remove_file(&mark);
    }
}
