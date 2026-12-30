// SPDX-License-Identifier: GPL-3.0-or-later
//! What Orrastra keeps for the person and not in a scene: the files they had open, and the scene that New starts with. It is in
//! their own folder on this computer. Several Orrastras share it, so each change reads what is there now.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use anyhow::{Context, Result, anyhow};
use orrastra_scene::{Map, Scene, Value, write_whole};

use crate::lock;

const MANY: usize = 20;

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

/// The person's own folder.
pub struct Home(PathBuf);

/// One change at a time.
static ONE: Mutex<()> = Mutex::new(());

pub(crate) fn seconds() -> i64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}

impl Home {
    pub fn new(folder: PathBuf) -> Home {
        Home(folder)
    }

    /// Where the system wants such things. None when it doesn't say.
    pub fn usual() -> Option<Home> {
        let from = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let folder = if cfg!(windows) {
            from("APPDATA")?.join("Orrastra")
        } else {
            from("XDG_CONFIG_HOME")
                .or_else(|| Some(std::env::home_dir()?.join(".config")))?
                .join("orrastra")
        };
        Some(Home(folder))
    }

    /// The scene that New starts with, once the person saved one.
    pub(crate) fn startup(&self) -> PathBuf {
        self.0.join("startup.orrastra")
    }

    /// The scene for New. One that is damaged is set aside, and Orrastra's own is given with a word about it.
    pub(crate) fn first(&self) -> (Scene, Option<String>) {
        let path = self.startup();
        if !path.exists() {
            return (Scene::new(), None);
        }
        match orrastra_scene::open(&path, |_| Ok(())) {
            Ok(scene) => (scene, None),
            Err(e) => {
                let aside = path.with_file_name("startup-damaged.orrastra");
                let _ = std::fs::rename(&path, &aside);
                let why = format!(
                    "Your startup scene can't be opened, so this is Orrastra's own. Yours is now {}. {e:#}",
                    aside.display()
                );
                (Scene::new(), Some(why))
            }
        }
    }

    fn list(&self) -> PathBuf {
        self.0.join("recent.json")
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

    /// Puts a file first.
    pub(crate) fn remember(&self, path: &Path, objects: usize) -> Result<()> {
        let path = std::path::absolute(path)?;
        let now = Recent {
            path: path.clone(),
            when: seconds(),
            objects,
            there: true,
        };
        self.change(|all| {
            all.retain(|r| r.path != path);
            all.insert(0, now);
            all.truncate(MANY);
        })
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
        std::fs::create_dir_all(&self.0).with_context(|| format!("{} can't be made", self.0.display()))?;
        write_whole(&self.list(), &mut Value::Map(text).write_short().as_bytes())
            .map_err(|e| anyhow!("The list of recent files was not written: {e:#}"))
    }
}
