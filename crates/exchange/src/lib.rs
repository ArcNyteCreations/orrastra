// SPDX-License-Identifier: GPL-3.0-or-later
//! Model files of other programs. A [`Model`] knows what is in a file; the points and faces themselves are read when somebody
//! wants them, one piece at a time, so a large file is never in memory as a whole. Whatever the file used, what comes out is in
//! meters with Z up. Knows no scene and no nodes.

mod fbx;
mod gltf;
pub mod mtlx;
mod place;
mod track;
pub mod usd;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};

pub use gltf::out::written;
pub use place::{Place, V3};
use place::{UPRIGHT, back, is_straight, larger, within};

/// What the names of files end in that [`Model::open`] reads, in small letters.
pub const ENDINGS: [&str; 4] = ["glb", "gltf", "fbx", "obj"];

/// Longer movements are a mistake in the file.
const MOST_FRAMES: f64 = 100_000.0;

/// Whether a file is a model that can be read, by its name.
pub fn is_model(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    ENDINGS.iter().any(|known| ending.eq_ignore_ascii_case(known))
}

/// Where a thing stands whose points are kept so, when the file has it there.
fn stands_as(place: &Place, plain: bool, upright: &Place) -> Place {
    match back(upright).filter(|_| !plain) {
        Some(way) => within(place, &way),
        None => *place,
    }
}

fn is_gltf(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    ENDINGS[..2].iter().any(|known| ending.eq_ignore_ascii_case(known))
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
    file: File,
    /// Where the thing with an own name is.
    own_names: HashMap<Arc<str>, usize>,
}

enum File {
    Gltf(gltf::File),
    Fbx(fbx::File),
}

pub struct Thing {
    /// As in the file, where several can have the same.
    pub name: Arc<str>,
    /// What only this one is called.
    pub own_name: Arc<str>,
    pub parent: Option<usize>,
    /// What it holds is elsewhere, or has another form, at another frame.
    pub moves: bool,
    /// What it holds has another form at another frame, seen from itself: bones and shapes change it.
    pub bends: bool,
    /// How its points are best kept for it alone, see [`Model::read_own`]: so that it is neither turned nor sized where it stands.
    pub plain: bool,
    /// The file hides it, or has a finer form of it. Whoever names it gets it all the same.
    pub spare: bool,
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
    /// The color that is left of white light after so many meters of it. 0: it has no color of its own inside.
    pub inside: ([f32; 3], f64),
    /// How much it splits light into its colors, as glTF counts it: 20 through its Abbe number.
    pub splits: f64,
    /// Without an inside: it bends nothing.
    pub thin: bool,
    /// How much of the light that is scattered comes out behind it, as of a leaf.
    pub behind: f64,
    /// How much it shines: 1 is as its IOR says.
    pub specular: f64,
    /// Linear.
    pub specular_color: [f32; 3],
    /// How far its shine is stretched, and which way: 1 is a full turn.
    pub brushed: f64,
    pub brushed_turn: f64,
    pub coat: f64,
    pub coat_roughness: f64,
    /// Linear. Black is none.
    pub sheen: [f32; 3],
    pub sheen_roughness: f64,
    /// How thick a film on it is, in nanometers. 0 is none.
    pub film: f64,
    pub film_ior: f64,
    /// It gives its color whatever light falls on it.
    pub unlit: bool,
    /// Linear. Black gives no light.
    pub glow: [f32; 3],
    pub glow_strength: f64,
    /// How much its picture of normals counts.
    pub bump: f64,
    /// What can be seen through is its alpha.
    pub color_picture: Option<Shown>,
    pub rough_picture: Option<Shown>,
    /// That one says how smooth it is.
    pub upside_down: bool,
    pub metal_picture: Option<Shown>,
    /// Where it is another one than the alpha of the color.
    pub opacity_picture: Option<Shown>,
    pub normal_picture: Option<Shown>,
    /// How far it stands out.
    pub height_picture: Option<Shown>,
    pub glow_picture: Option<Shown>,
    /// How it is brushed: red and green are the way, from -1 at 0 to 1 at 1, and blue is how far.
    pub brushed_picture: Option<Shown>,
    /// All others.
    pub pictures: Vec<Picture>,
    /// What the file says of it and nobody gets to see, in words.
    pub lost: Vec<String>,
    /// That as the file says it, in JSON.
    pub kept: Option<String>,
}

impl Default for Material {
    fn default() -> Material {
        Material {
            name: "material".into(),
            color: [1.0; 3],
            opacity: 1.0,
            see_through: SeeThrough::No,
            metallic: 0.0,
            roughness: 0.5,
            ior: 1.5,
            clear: 0.0,
            inside: ([1.0; 3], 0.0),
            splits: 0.0,
            thin: false,
            behind: 0.0,
            specular: 1.0,
            specular_color: [1.0; 3],
            brushed: 0.0,
            brushed_turn: 0.0,
            coat: 0.0,
            coat_roughness: 0.0,
            sheen: [0.0; 3],
            sheen_roughness: 0.0,
            film: 0.0,
            film_ior: 1.33,
            unlit: false,
            glow: [0.0; 3],
            glow_strength: 1.0,
            bump: 1.0,
            color_picture: None,
            rough_picture: None,
            upside_down: false,
            metal_picture: None,
            opacity_picture: None,
            normal_picture: None,
            height_picture: None,
            glow_picture: None,
            brushed_picture: None,
            pictures: vec![],
            lost: vec![],
            kept: None,
        }
    }
}

/// A picture that gives one of a material's numbers: times `by`, and then `plus`. A color is multiplied with that of the material.
pub struct Picture {
    pub gives: Gives,
    pub shown: Shown,
    pub by: f64,
    pub plus: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gives {
    Clear,
    Behind,
    Specular,
    SpecularColor,
    Coat,
    CoatRoughness,
    Sheen,
    SheenRoughness,
    /// In nanometers.
    Film,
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
    /// What of it counts.
    pub channel: Channel,
    /// On the `uv` of its model as that comes out of here.
    pub lies: Lies,
    /// The same on texture coordinates as they are in the file, for who wants the material without the model.
    pub lies_alone: Lies,
}

/// How a picture lies: where its dots are looked up. Texture coordinates are sized first, then turned, then moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lies {
    pub size: [f64; 2],
    /// In radians, to the left.
    pub turn: f64,
    pub away: [f64; 2],
}

impl Default for Lies {
    fn default() -> Lies {
        Lies {
            size: [1.0; 2],
            turn: 0.0,
            away: [0.0; 2],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    All,
    Red,
    Green,
    Blue,
    Alpha,
}

/// What there is beside a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outside {
    Repeat,
    Hold,
    Mirror,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Form {
    #[default]
    Faces,
    /// They are open.
    Curves,
    Dots,
}

/// Points of one thing, and what is made of them.
#[derive(Default)]
pub struct Piece {
    /// Which of [`Model::things`].
    pub thing: usize,
    pub form: Form,
    pub points: Vec<[f32; 3]>,
    /// The point of each corner. None for dots.
    pub corners: Vec<u32>,
    /// How many of them each face or curve has, one after the other. None when all are triangles.
    pub many: Vec<u32>,
    /// How many faces or curves, one after the other, are of which of [`Model::materials`].
    pub materials: Vec<(usize, Option<usize>)>,
    /// One for each corner of a face, or none at all.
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
        let open = if is_gltf(path) { gltf::open } else { fbx::open };
        open(path, fps).with_context(|| format!("{name} can't be read"))
    }

    /// The things that these names stand for, with all that hangs on them. Between names there are commas or spaces, `*` stands for
    /// any letters and `?` for one. All that are not spare when nothing is named.
    pub fn chosen(&self, names: &str) -> Vec<bool> {
        if names.trim().is_empty() {
            return self.things.iter().map(|t| !t.spare).collect();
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

    /// Which of its things is called so, see [`Thing::own_name`].
    pub fn called(&self, own_name: &str) -> Option<usize> {
        self.own_names.get(own_name).copied()
    }

    /// Whether any of these moves.
    pub fn moves(&self, chosen: &[bool]) -> bool {
        self.things.iter().zip(chosen).any(|(thing, is)| *is && thing.moves)
    }

    /// Reads these things as they are at a frame of the file, each piece in turn. Before the first frame and after the last they
    /// stand still.
    pub fn read(&self, frame: f64, chosen: &[bool], mut each: impl FnMut(Piece) -> Result<()>) -> Result<()> {
        self.pieces(frame, chosen, None, &mut each)
    }

    /// Reads one thing alone, as it is seen from itself. When `plain` its points are as the file has them, otherwise they are stood
    /// upright and in meters. [`Model::places`] goes by [`Thing::plain`]. Whoever keeps such a place keeps that beside it: in a later
    /// version of the file the other may seem better.
    pub fn read_own(
        &self,
        frame: f64,
        thing: usize,
        plain: bool,
        mut each: impl FnMut(Piece) -> Result<()>,
    ) -> Result<()> {
        let chosen: Vec<bool> = (0..self.things.len()).map(|i| i == thing).collect();
        self.pieces(frame, &chosen, Some(plain), &mut each)
    }

    fn pieces(
        &self,
        frame: f64,
        chosen: &[bool],
        own: Option<bool>,
        each: &mut dyn FnMut(Piece) -> Result<()>,
    ) -> Result<()> {
        let frame = frame.clamp(self.frames[0], self.frames[1]);
        let read = match &self.file {
            File::Gltf(file) => file.read(self, frame, chosen, own, each),
            File::Fbx(file) => file.read(self, frame, chosen, own, each),
        };
        read.with_context(|| format!("{} can't be read", self.name()))
    }

    /// Where each thing stands at a frame, in the world.
    pub fn places(&self, frame: f64) -> Result<Vec<Place>> {
        let frame = frame.clamp(self.frames[0], self.frames[1]);
        let (places, upright) = match &self.file {
            File::Gltf(file) => (file.places(&self.things, file.seconds(frame)), UPRIGHT),
            File::Fbx(file) => file
                .places(self, frame)
                .with_context(|| format!("{} can't be read", self.name()))?,
        };
        let all = places.iter().zip(&self.things);
        Ok(all
            .map(|(place, thing)| stands_as(place, thing.plain, &upright))
            .collect())
    }

    /// What can be said once all things are known, and where they stand first: above all how the points of each are best kept. Some
    /// programs say by the place of a thing which way is up and how long a meter is, others by the whole file.
    fn settle(mut self, first: &[Place], upright: &Place) -> Model {
        self.own_names = (0..).zip(&self.things).map(|(i, t)| (t.own_name.clone(), i)).collect();
        for (thing, place) in self.things.iter_mut().zip(first) {
            let stood = stands_as(place, false, upright);
            let [with, without] = [&stood, place].map(|p| larger(p).abs());
            thing.plain = match (with - without).abs() < 1e-3 {
                true => is_straight(place) && !is_straight(&stood),
                false => without < with,
            };
        }
        self
    }

    /// The bytes of memory that it keeps to be read quickly once more.
    pub fn held(&self) -> u64 {
        match &self.file {
            File::Gltf(_) => 0,
            File::Fbx(file) => file.held(),
        }
    }

    /// Gives that memory back. It can still be read.
    pub fn let_go(&self) {
        if let File::Fbx(file) = &self.file {
            file.let_go();
        }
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
    match is_gltf(path) {
        true => gltf::beside(path),
        false => Ok(vec![]), // an OBJ can be read without its materials
    }
}

/// Whether pictures can lie in a file of this name.
pub fn has_pictures(path: &Path) -> bool {
    is_model(path) || usd::is_usd(path)
}

/// A picture that lies in a model file, by its name, or the first one. As it was packed: PNG, JPEG or WebP.
pub fn picture(path: &Path, name: &str) -> Result<Vec<u8>> {
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let picture = match () {
        () if usd::is_usd(path) => usd::picture,
        () if is_gltf(path) => gltf::picture,
        () => fbx::picture,
    };
    picture(path, name).with_context(|| format!("No picture can be read from {file}"))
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

/// Gives names out, each only once.
#[derive(Default)]
struct Names {
    known: HashSet<Arc<str>>,
    /// The next number to try behind a name.
    next: HashMap<Arc<str>, u32>,
}

impl Names {
    /// The name, or one with a number behind it when it is taken.
    fn free(&mut self, name: &str) -> Arc<str> {
        let plain: Arc<str> = name.into();
        let mut one = plain.clone();
        while !self.known.insert(one.clone()) {
            let next = self.next.entry(plain.clone()).or_insert(1);
            one = format!("{plain}.{next:03}").into();
            *next += 1;
        }
        one
    }
}
