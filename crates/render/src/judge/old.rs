// SPDX-License-Identifier: GPL-3.0-or-later
//! When a picture of ours counts as the same as one of the old app's (`tests/old-app/pictures.tsv`).

use std::path::Path;

use anyhow::{Context, Result, ensure};

use super::Limits;

pub struct OldPicture {
    pub name: String,
    pub limits: Limits,
    /// The stage of the plan that brings the last kind of node its scene needs.
    pub stage: u32,
    /// What it waits for, and what is known to look different.
    pub notes: String,
}

/// Reads the table. `folder` is `tests/old-app`.
pub fn old_pictures(folder: &Path) -> Result<Vec<OldPicture>> {
    let file = folder.join("pictures.tsv");
    let text = std::fs::read_to_string(&file).with_context(|| format!("can't read {}", file.display()))?;
    let read = |line: &str| -> Result<OldPicture> {
        let cells: Vec<&str> = line.split('\t').collect();
        ensure!(cells.len() == 6, "it has {} columns, not 6", cells.len());
        let limits = Limits {
            mean: cells[1].parse()?,
            p99: cells[2].parse()?,
            worst_tile: cells[3].parse()?,
        };
        Ok(OldPicture {
            name: cells[0].into(),
            limits,
            stage: cells[4].parse()?,
            notes: cells[5].into(),
        })
    };
    text.lines()
        .skip(1)
        .map(|line| read(line).with_context(|| format!("pictures.tsv: {line:?}")))
        .collect()
}
