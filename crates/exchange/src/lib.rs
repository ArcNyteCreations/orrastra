// SPDX-License-Identifier: GPL-3.0-or-later
//! Model files of other programs. A [`Model`] knows what is in a file; the points and faces themselves are read when somebody
//! wants them, one piece at a time, so a large file is never in memory as a whole. Whatever the file used, what comes out is in
//! meters with Z up. Knows no scene and no nodes.

mod gltf;
mod place;
mod track;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};

pub use place::{Place, V3};

/// What the names of files end in that [`Model::open`] reads, in small letters.
pub const ENDINGS: [&str; 2] = ["glb", "gltf"];

/// Whether a file is a model that can be read, by its name.
pub fn is_model(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    ENDINGS.iter().any(|known| ending.eq_ignore_ascii_case(known))
}

/// A model file that was opened.
pub struct Model {
    /// Its tree: parents come before what hangs on them.
    pub things: Vec<Thing>,
    /// Their names differ.
    pub materials: Vec<Material>,
    /// What the file has and nobody gets to see, in words.
    pub left_out: Vec<String>,
    /// The file, and those it keeps its points in. They need not be there.
    pub files: Vec<PathBuf>,
    /// The first and the last frame of what moves in it.
    pub frames: [f64; 2],
    file: gltf::File,
}

pub struct Thing {
    pub name: Arc<str>,
    pub parent: Option<usize>,
    /// What it holds is elsewhere, or has another form, at another frame.
    pub moves: bool,
    /// What there is to read of it, without what hangs on it.
    pub size: Size,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub points: u64,
    pub corners: u64,
    pub faces: u64,
}

/// How a surface looks. Where there is a picture too, both are multiplied.
pub struct Material {
    pub name: Arc<str>,
    /// Linear.
    pub color: [f32; 3],
    pub opacity: f64,
    pub see_through: SeeThrough,
    pub metallic: f64,
    pub roughness: f64,
    pub ior: f64,
    /// How much light goes through it, as through glass.
    pub clear: f64,
    pub coat: f64,
    pub coat_roughness: f64,
    /// Linear. Black gives no light.
    pub glow: [f32; 3],
    pub glow_strength: f64,
    /// How much its picture of normals counts.
    pub bump: f64,
    /// What can be seen through is its alpha.
    pub color_picture: Option<Shown>,
    /// Green is how rough it is, blue how much of a metal.
    pub rough_picture: Option<Shown>,
    pub normal_picture: Option<Shown>,
    pub glow_picture: Option<Shown>,
}

/// What its opacity, and the alpha of its picture, mean.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SeeThrough {
    /// Nothing.
    No,
    /// Where it is below this there is nothing, elsewhere all.
    Cut(f64),
    Mixed,
}

/// A picture of a material.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub file: PathBuf,
    /// What it is called in there, when the file is the model itself.
    pub inside: Option<Arc<str>>,
    pub outside: Outside,
}

/// What there is beside a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outside {
    Repeat,
    Hold,
    Mirror,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Triangles,
    /// Each curve has so many corners, one after the other. They are open.
    Curves,
    Dots,
}

/// Points of one thing that are of one material.
pub struct Piece {
    /// Which of [`Model::things`].
    pub thing: usize,
    /// Which of [`Model::materials`].
    pub material: Option<usize>,
    pub form: Form,
    pub points: Vec<[f32; 3]>,
    /// The point of each corner. None for dots.
    pub corners: Vec<u32>,
    /// How many corners each curve has.
    pub curves: Vec<u32>,
    /// One for each point, or none at all.
    pub normals: Vec<[f32; 3]>,
    /// The same, counted upward from the lower edge of a picture.
    pub uv: Vec<[f32; 2]>,
}

impl Model {
    /// Looks at what is in a file. Its animations are read as so many frames in a second.
    pub fn open(path: &Path, fps: f64) -> Result<Model> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        ensure!(
            is_model(path),
            "{name} can't be read as a model. Those that can end in {}",
            ENDINGS.map(|e| format!(".{e}")).join(" or ")
        );
        gltf::open(path, fps).with_context(|| format!("{name} can't be read"))
    }

    /// The things that these names stand for, with all that hangs on them. Between names there are commas or spaces, `*` stands for
    /// any letters and `?` for one. All of them when nothing is named.
    pub fn chosen(&self, names: &str) -> Vec<bool> {
        if names.trim().is_empty() {
            return vec![true; self.things.len()];
        }
        let mut words = vec![];
        for part in names.split(',').map(str::trim) {
            // a name may have spaces in it
            match self.things.iter().any(|t| *t.name == *part) {
                true => words.push(part),
                false => words.extend(part.split_whitespace()),
            }
        }
        let mut chosen: Vec<bool> = Vec::with_capacity(self.things.len());
        for thing in &self.things {
            let own = || words.iter().any(|word| fits(word, &thing.name));
            chosen.push(thing.parent.is_some_and(|p| chosen[p]) || own());
        }
        chosen
    }

    /// How much there is to read of these.
    pub fn size(&self, chosen: &[bool]) -> Size {
        let all = self.things.iter().zip(chosen).filter(|(_, is)| **is);
        all.fold(Size::default(), |all, (thing, _)| Size {
            points: all.points.saturating_add(thing.size.points),
            corners: all.corners.saturating_add(thing.size.corners),
            faces: all.faces.saturating_add(thing.size.faces),
        })
    }

    /// Whether any of these moves.
    pub fn moves(&self, chosen: &[bool]) -> bool {
        self.things.iter().zip(chosen).any(|(thing, is)| *is && thing.moves)
    }

    /// Reads these things as they are at a frame of the file, each piece in turn. Before the first frame and after the last they
    /// stand still.
    pub fn read(&self, frame: f64, chosen: &[bool], mut each: impl FnMut(Piece) -> Result<()>) -> Result<()> {
        self.file
            .read(self, frame.clamp(self.frames[0], self.frames[1]), chosen, &mut each)
            .with_context(|| format!("{} can't be read", self.name()))
    }

    /// What the file is called.
    pub fn name(&self) -> String {
        let name = self.files[0].file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}

/// Whether a name is what a word stands for.
fn fits(word: &str, name: &str) -> bool {
    let (word, name): (Vec<char>, Vec<char>) = (word.chars().collect(), name.chars().collect());
    let (mut w, mut n) = (0, 0);
    let mut again = None; // behind the last star, and where in the name it goes on when what follows doesn't fit
    while n < name.len() {
        match word.get(w) {
            Some('*') => {
                w += 1;
                again = Some((w, n));
            }
            Some(c) if *c == '?' || *c == name[n] => (w, n) = (w + 1, n + 1),
            _ => match &mut again {
                Some((star, from)) => {
                    *from += 1;
                    (w, n) = (*star, *from);
                }
                None => return false,
            },
        }
    }
    word[w..].iter().all(|c| *c == '*')
}

/// The files that a model keeps its points in, besides itself. They need not be there.
pub fn beside(path: &Path) -> Result<Vec<PathBuf>> {
    gltf::beside(path)
}

/// A picture that lies in a model file, by its name, or the first one. As it was packed: PNG, JPEG or WebP.
pub fn picture(path: &Path, name: &str) -> Result<Vec<u8>> {
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    gltf::picture(path, name).with_context(|| format!("No picture can be read from {file}"))
}

/// Where a file lies that a model names beside itself. Never outside its folder: what is in there would be read as points.
fn in_folder(model: &Path, name: &str) -> Result<PathBuf> {
    let folder = model.parent().unwrap_or(Path::new(""));
    let mut at = folder.to_path_buf();
    let mut deep = 0;
    let outside = format!("it points at {name}, which is outside its own folder");
    ensure!(!name.contains(':') && !name.starts_with(['/', '\\']), "{outside}");
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." if deep == 0 => bail!("{outside}"),
            ".." => {
                at.pop();
                deep -= 1;
            }
            _ => {
                at.push(part);
                deep += 1;
            }
        }
    }
    if let (Ok(there), Ok(home)) = (at.canonicalize(), folder.canonicalize()) {
        ensure!(there.starts_with(home), "{outside}");
    }
    Ok(at)
}
