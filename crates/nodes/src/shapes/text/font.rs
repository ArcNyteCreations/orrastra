// SPDX-License-Identifier: GPL-3.0-or-later
//! Fonts: the outlines and widths of letters, and which pairs of them stand closer. In units of the font's tallest box, so letters
//! of size 1 have lines 1 m high.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use anyhow::{Context, Result, ensure};
use harfrust::font::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use harfrust::{Buffer, Feature, Font, ShapeOptions, ShaperFont, Tag};
use orrastra_scene::outside;

use crate::Call;

type P2 = [f64; 2];

macro_rules! own {
    ($($name:literal),* $(,)?) => {
        /// The files that come with Orrastra.
        const FILES: &[&[u8]] = &[$(include_bytes!(concat!("../../../../../assets/fonts/", $name, ".woff"))),*];
    };
}
own!(
    "inter-latin-400-normal",
    "inter-latin-ext-400-normal",
    "inter-greek-400-normal",
    "inter-cyrillic-400-normal",
    "inter-latin-600-normal",
    "inter-latin-ext-600-normal",
    "rajdhani-latin-500-normal",
    "rajdhani-latin-ext-500-normal",
    "rajdhani-latin-700-normal",
    "rajdhani-latin-ext-700-normal",
    "cinzel-latin-600-normal",
    "cinzel-latin-ext-600-normal",
    "eb-garamond-latin-500-normal",
    "eb-garamond-latin-ext-500-normal",
);

/// Each is unpacked when it is first needed.
static READ: [OnceLock<Option<Font>>; FILES.len()] = [const { OnceLock::new() }; FILES.len()];

/// A font by its name, and which of [`FILES`] are its own.
const FAMILIES: [(&str, &[usize]); 6] = [
    ("Inter", &[0, 1, 2, 3]),
    ("Inter Bold", &[4, 5]),
    ("Rajdhani", &[6, 7]),
    ("Rajdhani Bold", &[8, 9]),
    ("Cinzel", &[10, 11]),
    ("EB Garamond", &[12, 13]),
];

/// A font. Several files stand in for each other's missing letters.
#[derive(Clone)]
pub(crate) struct Face {
    files: Vec<Font>,
    /// One unit of the first file in lines.
    unit: f64,
    /// How far the letters go up from the base line, and down.
    pub up: f64,
    pub down: f64,
    /// How wide each of the letters is that stand for an icon, [`ICONS`] and those behind it. 0 when it has none.
    pub icons: f64,
    /// What [`Face::pairs`] found so far.
    pairs: Arc<Mutex<HashMap<[char; 2], f64>>>,
}

/// The first of the letters that are left free for everyone's own signs.
pub(crate) const ICONS: u32 = 0xe000;

/// Whether this is a font that comes with Orrastra.
pub(crate) fn is_own(name: &str) -> bool {
    FAMILIES.iter().any(|(own, _)| *own == name)
}

impl Face {
    /// A font that comes with Orrastra by its name, or one in a file. Nothing is Inter.
    pub fn new(call: &Call, name: &str) -> Result<Face> {
        let name = name.trim().trim_matches('"');
        let family = if name.is_empty() { "Inter" } else { name };
        let own = FAMILIES.iter().find(|(own, _)| *own == family);
        let files = match own {
            Some((_, files)) => {
                // Inter's letters stand in for what the others lack
                let more = FAMILIES[0].1.iter().filter(|_| !name.is_empty() && family != "Inter");
                let all = files.iter().chain(more);
                let read = all.map(|i| READ[*i].get_or_init(|| read(FILES[*i].to_vec())).clone());
                read.collect::<Option<Vec<_>>>().context("The font can't be read")?
            }
            None => {
                ensure!(
                    outside::is_full(name),
                    "There is no font \"{name}\". Type the path of a font file, or Inter, Rajdhani, Cinzel or EB Garamond"
                );
                let bytes = std::fs::read(call.file_named(name)?).with_context(|| format!("{name} can't be read"))?;
                vec![read(bytes).with_context(|| format!("{name} can't be read as a font"))?]
            }
        };
        let metrics = files[0].metrics();
        let tall = (metrics.bounds.y_max - metrics.bounds.y_min).to_f64();
        let line = metrics.hhea_line.unwrap_or_default();
        let unit = 1.0 / tall.max(1.0);
        Ok(Face {
            unit,
            up: line.ascender.to_f64() * unit,
            down: -line.descender.to_f64() * unit,
            files,
            icons: 0.0,
            pairs: Arc::default(),
        })
    }

    /// With letters as large as those of another font that it stands beside in a row, and the same icons.
    pub fn beside(mut self, other: &Face) -> Face {
        let [own, others] = [&self, other].map(|face| f64::from(face.files[0].units_per_em()));
        let by = other.unit * others / own / self.unit;
        (self.unit, self.up, self.down) = (self.unit * by, self.up * by, self.down * by);
        self.icons = other.icons;
        self.pairs = Arc::default();
        self
    }

    /// The file that has a letter, and its number there. The box for a missing one when none has it.
    fn find(&self, letter: char) -> (usize, harfrust::GlyphId) {
        let mut all = self.files.iter().enumerate();
        let found = all.find_map(|(i, file)| Some((i, file.charmap().map_unicode(letter)?)));
        found.unwrap_or_default()
    }

    /// One unit of a file in lines.
    fn unit(&self, file: usize) -> f64 {
        let [first, own] = [0, file].map(|i| f64::from(self.files[i].units_per_em()));
        self.unit * first / own
    }

    pub fn width(&self, letter: char) -> f64 {
        let (letter, times) = match letter {
            _ if self.icons > 0.0 && (ICONS..ICONS + 256).contains(&u32::from(letter)) => return self.icons,
            '\n' | '\r' => return 0.0,
            '\t' => (' ', 4.0),
            letter => (letter, 1.0),
        };
        let (file, glyph) = self.find(letter);
        f64::from(self.files[file].glyph_metrics().h_advance(glyph)) * self.unit(file) * times
    }

    /// The closed lines of a letter, every bend cut into `steps`.
    pub fn outline(&self, letter: char, steps: usize) -> Result<Vec<Vec<P2>>> {
        if letter.is_whitespace() {
            return Ok(vec![]);
        }
        let (file, glyph) = self.find(letter);
        let mut lines = Lines { steps, all: vec![] };
        if let Some(glyph) = self.files[file].outline_glyphs().get(glyph) {
            glyph
                .draw(&DrawOptions::new(), DrawMemory::Scratch, &mut lines)
                .with_context(|| format!("The font's {letter} can't be read"))?;
        }
        let unit = self.unit(file);
        lines.all.retain(|line| line.len() > 2);
        lines.all.iter_mut().flatten().flatten().for_each(|x| *x *= unit);
        Ok(lines.all)
    }

    /// How much closer or further apart each two letters go, as the font asks.
    pub fn pairs(&self, pairs: impl Iterator<Item = [char; 2]>) -> HashMap<[char; 2], f64> {
        let pairs: HashSet<[char; 2]> = pairs.collect();
        let mut all = self.pairs.lock().unwrap_or_else(PoisonError::into_inner);
        let new: Vec<_> = pairs.iter().filter(|pair| !all.contains_key(*pair)).collect();
        // which takes a moment, and most texts have none
        let shapers: Vec<ShaperFont> = match new[..] {
            [] => vec![],
            _ => self.files.iter().map(ShaperFont::new).collect(),
        };
        for pair in new {
            all.entry(*pair).or_insert_with(|| {
                let [(file, _), (other, _)] = pair.map(|letter| self.find(letter));
                if file != other || pair.iter().any(|letter| letter.is_whitespace()) {
                    return 0.0;
                }
                let wide = |kerned: u32| {
                    let mut text = Buffer::new();
                    text.push_str(&String::from_iter(pair));
                    text.guess_segment_properties();
                    // no letters that melt together: each is a thing of its own
                    let off =
                        [b"liga", b"clig", b"calt", b"dlig", b"rlig"].map(|tag| Feature::new(Tag::new(tag), 0, ..));
                    let mut features = vec![Feature::new(Tag::new(b"kern"), kerned, ..)];
                    features.extend(off);
                    harfrust::shape(&shapers[file], &mut text, ShapeOptions::new().features(&features)).ok()?;
                    Some(
                        text.glyph_positions()
                            .iter()
                            .map(|p| i64::from(p.x_advance))
                            .sum::<i64>(),
                    )
                };
                let apart = wide(1).zip(wide(0)).map_or(0, |(with, without)| with - without);
                apart as f64 * self.unit(file)
            });
        }
        pairs.into_iter().map(|pair| (pair, all[&pair])).collect()
    }
}

/// From the bytes of a .ttf, .otf, .ttc, .woff or .woff2 file.
fn read(bytes: Vec<u8>) -> Option<Font> {
    let bytes = match bytes.get(..4)? {
        b"wOFF" => wuff::decompress_woff1(&bytes).ok()?,
        b"wOF2" => wuff::decompress_woff2(&bytes).ok()?,
        _ => bytes,
    };
    Font::new(bytes, 0)
}

struct Lines {
    steps: usize,
    all: Vec<Vec<P2>>,
}

impl Lines {
    /// To the last of `on`, bent toward the others.
    fn bend<const N: usize>(
        &mut self,
        on: [[f32; 2]; N],
        weights: impl Fn(f64) -> [f64; N],
        start: impl Fn(f64) -> f64,
    ) {
        let Some(line) = self.all.last_mut() else { return };
        let Some(from) = line.last().copied() else { return };
        for k in 1..=self.steps {
            let t = k as f64 / self.steps as f64;
            let (w, first) = (weights(t), start(t));
            line.push([0, 1].map(|i| {
                let rest: f64 = on.iter().zip(w).map(|(p, w)| f64::from(p[i]) * w).sum();
                first * from[i] + rest
            }));
        }
    }
}

impl PathSink for Lines {
    fn move_to(&mut self, x: f32, y: f32) {
        self.all.push(vec![[x, y].map(f64::from)]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.all
            .last_mut()
            .into_iter()
            .for_each(|line| line.push([x, y].map(f64::from)));
    }

    fn quad_to(&mut self, ax: f32, ay: f32, x: f32, y: f32) {
        self.bend(
            [[ax, ay], [x, y]],
            |t| [2.0 * (1.0 - t) * t, t * t],
            |t| (1.0 - t).powi(2),
        );
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let weights = |t: f64| [3.0 * (1.0 - t).powi(2) * t, 3.0 * (1.0 - t) * t * t, t.powi(3)];
        self.bend([[ax, ay], [bx, by], [x, y]], weights, |t| (1.0 - t).powi(3));
    }

    fn close(&mut self) {
        let Some(line) = self.all.last_mut() else { return };
        let same = |a: f64, b: f64| (a - b).abs() <= 1e-5 * b.abs() + 1e-8;
        if line.len() > 1 && line[0].iter().zip(line[line.len() - 1]).all(|(a, b)| same(*a, b)) {
            line.pop();
        }
    }
}
