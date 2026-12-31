// SPDX-License-Identifier: GPL-3.0-or-later
//! Where Orrastra keeps what belongs to the person and not to a scene.

use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Folders {
    /// What a person would take along to another PC: preferences, keys, scripts.
    pub person: PathBuf,
    /// What belongs to this PC: sessions, the cache, add-ons, layouts of its screens.
    pub local: PathBuf,
}

impl Folders {
    /// Those of whoever is signed in. `ORRASTRA_HOME` puts both into one folder, to try things out beside one's own.
    /// They are made by whoever writes there first.
    pub fn usual() -> Option<Folders> {
        let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        if let Some(home) = set("ORRASTRA_HOME") {
            return Some(Folders {
                person: home.join("person"),
                local: home.join("local"),
            });
        }
        if cfg!(windows) {
            return Some(Folders {
                person: set("APPDATA")?.join("Orrastra"),
                local: set("LOCALAPPDATA")?.join("Orrastra"),
            });
        }
        let home = std::env::home_dir()?;
        Some(Folders {
            person: set("XDG_CONFIG_HOME").unwrap_or(home.join(".config")).join("orrastra"),
            local: set("XDG_DATA_HOME")
                .unwrap_or(home.join(".local/share"))
                .join("orrastra"),
        })
    }
}
