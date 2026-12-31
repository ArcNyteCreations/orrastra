// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts that run by themselves: with the start of Orrastra, and those a scene brings along. Opening a scene never runs
//! any that the person has not allowed, letter for letter.

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use orrastra_scene::{Name, Scene, Value};

use crate::python::contents;
use crate::rights::Rights;
use crate::{Desk, LineKind, Script, lock};

/// When a script of a scene runs. "never" is one that is only kept there.
pub(crate) const WHEN: [&str; 3] = ["never", "opened", "saved"];

/// A script a scene brings along.
#[derive(Clone, Debug)]
pub struct SceneScript {
    pub name: Name,
    pub code: Name,
    /// One of `never`, `opened` and `saved`.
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
        let (desk, going) = (desk.clone(), self.going.clone());
        going.fetch_add(1, Ordering::AcqRel);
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
            going.fetch_sub(1, Ordering::AcqRel);
        });
    }

    /// Waits until none of them runs any more.
    pub fn wait(&self) {
        while self.going.load(Ordering::Acquire) > 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Loads the add-ons and runs the scripts of the person's `startup` folder, after the window is there. When Orrastra did not
/// come through that last time, it leaves both out.
pub(crate) fn start(desk: &Desk, startup: &Path, local: &Path) {
    let mark = local.join("starting");
    let _ = fs::create_dir_all(local);
    // Whoever is still starting holds the file, so one that is there and free was left by a crash.
    let broke = mark.is_file() && File::open(&mark).is_ok_and(|f| f.try_lock().is_ok());
    if broke {
        let _ = fs::remove_file(&mark);
        let text = "Orrastra broke off while it started last time, so add-ons and start scripts are off this once";
        desk.python().say(desk, text, LineKind::Bad);
        desk.tell(text, true);
        return;
    }
    let held = File::create(&mark).ok().filter(|f| f.try_lock().is_ok());
    desk.addons().read(desk);
    let mut files: Vec<_> = fs::read_dir(startup)
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "py"))
        .collect();
    files.sort();
    let mut failed = vec![];
    for file in files {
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
    if !failed.is_empty() {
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
    drop(held);
    let _ = fs::remove_file(&mark);
}
