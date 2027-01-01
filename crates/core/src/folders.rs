// SPDX-License-Identifier: GPL-3.0-or-later
//! Where Orrastra keeps what belongs to the person and not to a scene.

use std::path::PathBuf;
use std::sync::OnceLock;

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

    /// Where pictures go of a scene that has no file yet, so there is no place beside it. What only tries things out keeps them with
    /// its own.
    pub(crate) fn pictures(&self) -> PathBuf {
        static OWN: OnceLock<Option<(PathBuf, PathBuf)>> = OnceLock::new();
        let own = OWN.get_or_init(|| {
            let is_set = std::env::var_os("ORRASTRA_HOME").is_some_and(|home| !home.is_empty());
            Some((Folders::usual().filter(|_| !is_set)?.local, pictures()?))
        });
        match own {
            Some((local, pictures)) if *local == self.local => pictures.join("Orrastra"),
            _ => self.local.join("pictures"),
        }
    }
}

/// The folder Pictures of whoever is signed in. On Windows it can lie in OneDrive, or wherever else the person put it.
#[cfg(windows)]
fn pictures() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;

    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Pictures, SHGetKnownFolderPath};

    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: on success it makes `text` a text that ends with 0. That is read to there and no farther, and given back once.
    unsafe {
        let did = SHGetKnownFolderPath(&FOLDERID_Pictures, 0, std::ptr::null_mut(), &mut text);
        let path = (did == 0 && !text.is_null()).then(|| {
            let long = (0..).take_while(|i| *text.add(*i) != 0).count();
            std::ffi::OsString::from_wide(std::slice::from_raw_parts(text, long)).into()
        });
        CoTaskMemFree(text.cast());
        path
    }
}

#[cfg(not(windows))]
fn pictures() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join("Pictures"))
}
