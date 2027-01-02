// SPDX-License-Identifier: GPL-3.0-or-later
//! A material on its way into a file for other programs.

use std::path::{Path, PathBuf};

use anyhow::Result;
use orrastra_geometry::{Bench, Formula};
use orrastra_nodes::Results;
use orrastra_scene::{Material, Scene};

use crate::gltf_out::Gltf;
use crate::open_pbr_out::OpenPbr;
use crate::surface::{Surface, bound, by_place};

/// Pictures are so large at most when nobody says how large.
const LARGEST: usize = 4096;
const SMALLEST: usize = 64;
/// Without a picture to go by.
const USUAL: usize = 1024;

/// The kinds of files a material goes into.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaterialFile {
    #[default]
    Gltf,
    MaterialX,
    Usd,
}

impl MaterialFile {
    pub const ALL: [MaterialFile; 3] = [MaterialFile::Gltf, MaterialFile::MaterialX, MaterialFile::Usd];

    /// What people call it, and what the names of such files end in.
    pub fn named(self) -> (&'static str, &'static str) {
        match self {
            MaterialFile::Gltf => ("glTF", "glb"),
            MaterialFile::MaterialX => ("MaterialX", "mtlx"),
            MaterialFile::Usd => ("USD", "usdz"),
        }
    }

    pub fn of(path: &Path) -> Option<MaterialFile> {
        let ending = path.extension()?.to_str()?;
        (MaterialFile::ALL.into_iter()).find(|file| file.named().1.eq_ignore_ascii_case(ending))
    }
}

/// What a material becomes in a file, before anything is written.
pub struct Leaving {
    /// What it is called in the file.
    pub name: String,
    /// What of it goes out as pictures, in words.
    pub baked: Vec<String>,
    /// What doesn't go along, in words.
    pub lost: Vec<String>,
    /// How many dots its pictures have across and down when nobody says so.
    pub size: [usize; 2],
    /// Its pattern goes by the place on the object.
    pub by_place: bool,
    pub(crate) what: Box<dyn Files>,
}

/// What a kind of file makes of it.
pub(crate) trait Files: Send + Sync {
    /// The files it takes, with pictures of so many dots across and down. The first is at `path`.
    fn files(&self, name: &str, path: &Path, bench: &Bench, size: [usize; 2]) -> Result<Vec<(PathBuf, Vec<u8>)>>;

    /// The color it has in the end, for tests.
    #[cfg(test)]
    fn color(&self) -> Formula;
}

/// What a kind of file says of a surface: its numbers, what of it becomes pictures, and what is lost beside what the surface lost.
pub(crate) struct Told {
    pub differ: Vec<Formula>,
    pub baked: Vec<String>,
    pub lost: Vec<String>,
    pub what: Box<dyn Files>,
}

impl Leaving {
    pub fn of(scene: &Scene, material: &Material, results: &Results, file: MaterialFile) -> Result<Leaving> {
        let surface = Surface::of(scene, material, results)?;
        let told = match file {
            MaterialFile::Gltf => Gltf::told(&surface, material),
            MaterialFile::MaterialX => OpenPbr::told(&surface, material, false),
            MaterialFile::Usd => OpenPbr::told(&surface, material, true),
        };
        let mut lost = surface.lost;
        lost.extend(told.lost);
        lost.extend(bound(&told.differ));
        let size = match Formula::sees(&told.differ).picture {
            [0, 0] => [USUAL; 2],
            size => size.map(|x| x.clamp(SMALLEST, LARGEST)),
        };
        Ok(Leaving {
            name: material.label().map_or_else(|| "material".into(), |l| l.to_string()),
            baked: told.baked,
            lost,
            size,
            by_place: by_place(&told.differ),
            what: told.what,
        })
    }

    pub fn files(&self, path: &Path, bench: &Bench, size: [usize; 2]) -> Result<Vec<(PathBuf, Vec<u8>)>> {
        self.what.files(&self.name, path, bench, size)
    }
}

/// Both as they are where they are the same everywhere.
pub(crate) fn flat(f: &Formula) -> Option<Vec<f32>> {
    f.everywhere()
}
