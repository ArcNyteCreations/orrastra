// SPDX-License-Identifier: GPL-3.0-or-later
//! What Orrastra keeps for the person and not in a scene: the files they had open, and the scene that New starts with. It is in
//! their own folder on this computer. Several Orrastras share it, so each change reads what is there now.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use anyhow::{Context, Result, anyhow};
use orrastra_scene::{Map, Scene, Value, data, write_whole};

use crate::desk::Put;
use crate::{Folders, lock};

/// A file that was open before.
#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    pub path: PathBuf,
    /// When it was opened or saved last, in seconds since 1970.
    pub when: i64,
    pub objects: usize,
    /// Whether the file is there now.
    pub there: bool,
}

/// The person's own folders, and how many files they want to be remembered.
pub struct Home(pub(crate) Folders, pub(crate) usize);

/// One change at a time.
static ONE: Mutex<()> = Mutex::new(());

pub(crate) fn seconds() -> i64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}

/// Gives a damaged startup scene another name, with its data.
fn set_aside(path: &Path) -> Option<PathBuf> {
    let name = |n: usize| match n {
        1 => "startup-damaged.orrastra".to_owned(),
        _ => format!("startup-damaged-{n}.orrastra"),
    };
    let mut free = (1..).map(|n| path.with_file_name(name(n)));
    let aside = free.find(|p| !p.exists() && !data::folder(p).exists())?;
    std::fs::rename(path, &aside).ok()?;
    let _ = std::fs::rename(data::folder(path), data::folder(&aside)); // most have none
    Some(aside)
}

impl Home {
    /// The scene that New starts with, once the person saved one.
    pub(crate) fn startup(&self) -> PathBuf {
        self.0.person.join("startup.orrastra")
    }

    /// The scene for New, and the file it is from. One that is damaged is set aside, and Orrastra's own is given with a word
    /// about it.
    pub(crate) fn first(&self) -> (Put, Option<String>) {
        let path = self.startup();
        if !path.exists() {
            return (Put::new(Scene::new()), None);
        }
        match orrastra_scene::open(&path, |_| Ok(())) {
            Ok(scene) => (Put::like(scene, Some(path)), None),
            Err(e) => {
                // one that another program holds, or that is on a disk that is away, may be fine
                let aside = std::fs::read(&path).ok().and_then(|_| set_aside(&path));
                let now = aside.map_or(String::new(), |a| format!(" Yours is now {}.", a.display()));
                let why = format!("Your startup scene can't be opened, so this is Orrastra's own.{now} {e:#}");
                (Put::new(Scene::new()), Some(why))
            }
        }
    }

    fn list(&self) -> PathBuf {
        self.0.local.join("recent.json")
    }

    /// The newest first. Looks whether each is there, which can take long for one on a server that is gone.
    pub fn recent(&self) -> Vec<Recent> {
        let mut all = self.read();
        all.iter_mut().for_each(|r| r.there = r.path.is_file());
        all
    }

    fn read(&self) -> Vec<Recent> {
        let text = std::fs::read_to_string(self.list()).unwrap_or_default();
        let Ok(Value::Map(all)) = Value::read(&text) else {
            return vec![]; // none yet, or somebody broke it
        };
        let one = |v: &Value| {
            let all = v.map()?;
            let number = |name| all.get(name).and_then(Value::number).unwrap_or_default();
            Some(Recent {
                path: PathBuf::from(&**all.text("path")?),
                when: number("when") as i64,
                objects: number("objects") as usize,
                there: true,
            })
        };
        let all = all.get("files").and_then(Value::list).unwrap_or_default();
        all.iter().filter_map(one).collect()
    }

    /// Puts a file first, or behind those of later turns: jobs don't end in the order they were asked for. `turns` has the
    /// latest turn of each file so far.
    pub(crate) fn remember(
        &self,
        path: &Path,
        objects: usize,
        turn: u64,
        turns: &mut HashMap<PathBuf, u64>,
    ) -> Result<()> {
        let path = std::path::absolute(path)?;
        let later = |path: &Path| turns.get(path).is_some_and(|t| *t > turn);
        if later(&path) {
            return Ok(());
        }
        let now = Recent {
            path: path.clone(),
            when: seconds(),
            objects,
            there: true,
        };
        self.change(|all| {
            all.retain(|r| r.path != path);
            let at = all.iter().rposition(|r| later(&r.path)).map_or(0, |i| i + 1);
            all.insert(at, now);
            all.truncate(self.1);
        })?;
        turns.insert(path, turn);
        Ok(())
    }

    /// Takes one out of the list, or all.
    pub(crate) fn forget(&self, path: Option<&Path>) -> Result<()> {
        self.change(|all| all.retain(|r| path.is_some_and(|p| r.path != p)))
    }

    fn change(&self, how: impl FnOnce(&mut Vec<Recent>)) -> Result<()> {
        let _one = lock(&ONE);
        let mut all = self.read();
        how(&mut all);
        let one = |r: &Recent| {
            let path = r.path.to_string_lossy();
            let all = [
                ("path", Value::from(&*path)),
                ("when", r.when.into()),
                ("objects", (r.objects as i64).into()),
            ];
            Value::Map(all.map(|(n, v)| (n.into(), v)).into_iter().collect())
        };
        let mut text = Map::default();
        text.set("files", Value::List(all.iter().map(one).collect()));
        std::fs::create_dir_all(&self.0.local).with_context(|| format!("{} can't be made", self.0.local.display()))?;
        write_whole(&self.list(), &mut Value::Map(text).write_short().as_bytes())
            .map_err(|e| anyhow!("The list of recent files was not written: {e:#}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_that_is_noted_late_does_not_go_before_a_later_one() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        let folders = Folders {
            person: at("home"),
            local: at("here"),
        };
        let (home, mut turns) = (Home(folders, 10), HashMap::new());
        for (name, objects, turn) in [("b", 3, 3), ("b", 2, 2), ("a", 1, 1), ("c", 4, 4)] {
            home.remember(&at(name), objects, turn, &mut turns).unwrap();
        }
        let all: Vec<_> = home.recent().into_iter().map(|r| (r.path, r.objects)).collect();
        assert_eq!(all, [(at("c"), 4), (at("b"), 3), (at("a"), 1)]);
    }
}
