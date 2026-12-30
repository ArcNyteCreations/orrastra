// SPDX-License-Identifier: GPL-3.0-or-later
//! Keeps how Orrastra broke, for a report at the next start.

use std::path::PathBuf;

use orrastra_core::Folders;

fn file() -> Option<PathBuf> {
    Some(Folders::usual()?.local.join("broke.txt"))
}

/// Writes down how it broke. Nothing is said when that fails too: there is worse to tell.
pub fn note(how: &str) {
    let Some(file) = file() else { return };
    let _ = file.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(file, how);
}

/// How it broke last time, told once.
pub fn last_time() -> Option<String> {
    let file = file()?;
    let how = std::fs::read(&file).ok()?;
    let _ = std::fs::rename(&file, file.with_file_name("broke-before.txt"));
    Some(String::from_utf8_lossy(&how[..how.len().min(20_000)]).into_owned())
}
