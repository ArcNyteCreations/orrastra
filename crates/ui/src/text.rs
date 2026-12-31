// SPDX-License-Identifier: GPL-3.0-or-later
//! Words into letters on the card. Every line is shaped once and kept while it is in use.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError};

use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontWeight, GenericFamily, Layout, LayoutContext,
    PlainEditor, PositionedLayoutItem, StyleProperty,
};
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::{Format, Vector};
use swash::{CacheKey, FontRef};

use crate::draw::{ATLAS, Color, EVERYWHERE, Letter, Letters, Quad};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Face {
    #[default]
    Plain,
    Strong,
    /// Digits of one width, for numbers that change.
    Mono,
}

impl Face {
    /// From one line to the next.
    pub fn line(self, size: f32) -> f32 {
        size * if self == Face::Mono { 1.32 } else { 1.21 }
    }
}

/// A shaped line, ready to draw: letters around its left end on the baseline, in pixels.
#[derive(Debug, Default)]
pub struct Line {
    pub width: f32,
    letters: Vec<Placed>,
}

#[derive(Clone, Copy, Debug)]
struct Placed {
    at: [f32; 2],
    uv: [f32; 4],
}

impl Line {
    /// Adds its letters to `quads`; `at` is where its baseline starts.
    pub fn draw(&self, at: [f32; 2], color: Color, clip: [f32; 4], quads: &mut Vec<Quad>) {
        let [x, y] = at.map(f32::round);
        quads.extend(self.letters.iter().map(|l| Quad {
            rect: [x + l.at[0], y + l.at[1], l.uv[2], l.uv[3]],
            clip,
            uv: l.uv,
            color,
            kind: 2,
            ..Quad::default()
        }));
    }
}

/// A letter in one size, as the atlas keeps it.
#[derive(PartialEq, Eq, Hash)]
struct Glyph {
    font: (u64, u32),
    coords: u64,
    id: u32,
    size: u32,
    shift: u8, // quarters of a pixel to the right
}

type Lines = HashMap<Box<str>, (Arc<Line>, u32)>;

pub struct Text {
    pub(crate) fonts: FontContext,
    pub(crate) layouts: LayoutContext<()>,
    scaler: ScaleContext,
    keys: HashMap<(u64, u32), CacheKey>,
    lines: HashMap<(Face, u32), Lines>,
    glyphs: HashMap<Glyph, Option<Placed>>,
    pub(crate) icons: HashMap<(&'static str, u32), Option<[f32; 4]>>,
    next: [u32; 2], // where the atlas is free, and how tall its row is
    row: u32,
    letters: Letters,
    frame: u32,
    full: bool,
    round: u64,
}

impl Default for Text {
    fn default() -> Text {
        let mut fonts = FontContext::new();
        for file in [
            &include_bytes!("../../../assets/fonts/Inter-Regular.ttf")[..],
            include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf"),
            include_bytes!("../../../assets/fonts/JetBrainsMono.ttf"),
        ] {
            fonts.collection.register_fonts(file.to_vec().into(), None);
        }
        Text {
            fonts,
            layouts: LayoutContext::new(),
            scaler: ScaleContext::new(),
            keys: HashMap::new(),
            lines: HashMap::new(),
            glyphs: HashMap::new(),
            icons: HashMap::new(),
            next: [0; 2],
            row: 0,
            letters: Letters::default(),
            frame: 0,
            full: false,
            round: 0,
        }
    }
}

/// The families of a face, then whatever the system has for letters these lack, such as Japanese.
fn family(face: Face) -> FontFamily<'static> {
    let first = if face == Face::Mono { "JetBrains Mono" } else { "Inter" };
    FontFamily::List(
        vec![
            parley::FontFamilyName::Named(first.into()),
            GenericFamily::SystemUi.into(),
            GenericFamily::SansSerif.into(),
        ]
        .into(),
    )
}

fn weight(face: Face) -> FontWeight {
    FontWeight::new(if face == Face::Strong { 600.0 } else { 400.0 })
}

impl Text {
    /// Forgets lines that were not used for a while. Once a frame.
    pub(crate) fn begin(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        if self.full {
            // Start the atlas anew; everything on screen is shaped again with this frame.
            self.full = false;
            self.lines.clear();
            self.glyphs.clear();
            self.icons.clear();
            (self.next, self.row) = ([0; 2], 0);
            let mut atlas = self.letters.lock().unwrap_or_else(PoisonError::into_inner);
            atlas.letters.clear();
            atlas.round += 1;
            self.round = atlas.round;
        }
        if self.frame.is_multiple_of(256) {
            let now = self.frame;
            for lines in self.lines.values_mut() {
                lines.retain(|_, (_, used)| now.wrapping_sub(*used) < 512);
            }
        }
    }

    /// Where the thread that draws finds new letters. Not in the frames, because some are never drawn.
    pub fn letters(&self) -> Letters {
        self.letters.clone()
    }

    /// `size` in pixels.
    pub fn line(&mut self, text: &str, face: Face, size: f32) -> Arc<Line> {
        let size = (size * 4.0).round() / 4.0;
        let key = (face, size.to_bits());
        if let Some((line, used)) = self.lines.get_mut(&key).and_then(|l| l.get_mut(text)) {
            *used = self.frame;
            return line.clone();
        }
        let mut builder = self.layouts.ranged_builder(&mut self.fonts, text, 1.0, false);
        builder.push_default(StyleProperty::FontSize(size));
        builder.push_default(StyleProperty::FontFamily(family(face)));
        builder.push_default(StyleProperty::FontWeight(weight(face)));
        let mut layout: Layout<()> = builder.build(text);
        layout.break_all_lines(None);
        layout.set_alignment(Alignment::Start, AlignmentOptions::default());
        let base = layout.first_baseline().unwrap_or(0.0);
        let mut line = self.place(&layout);
        line.letters.iter_mut().for_each(|l| l.at[1] -= base.round());
        let line = Arc::new(line);
        let lines = self.lines.entry(key).or_default();
        lines.insert(text.into(), (line.clone(), self.frame));
        line
    }

    pub fn width(&mut self, text: &str, face: Face, size: f32) -> f32 {
        self.line(text, face, size).width
    }

    /// An editor for text in this face.
    pub(crate) fn editor(face: Face, size: f32, text: &str) -> PlainEditor<()> {
        let mut editor = PlainEditor::new(size);
        Self::dress(&mut editor, face, size);
        editor.set_text(text);
        editor
    }

    pub(crate) fn dress(editor: &mut PlainEditor<()>, face: Face, size: f32) {
        let styles = editor.edit_styles();
        styles.insert(StyleProperty::FontSize(size));
        styles.insert(StyleProperty::FontFamily(family(face)));
        styles.insert(StyleProperty::FontWeight(weight(face)));
    }

    /// The letters of a whole layout, from its top left corner.
    pub(crate) fn place(&mut self, layout: &Layout<()>) -> Line {
        let mut letters = vec![];
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                    continue;
                };
                let run = glyphs.run();
                let font = run.font();
                let id = (font.data.id(), font.index);
                let key = *self.keys.entry(id).or_default();
                let Some(mut face) = FontRef::from_index(font.data.data(), font.index as usize) else {
                    continue;
                };
                face.key = key;
                let coords: Vec<i16> = run.normalized_coords().iter().map(|c| c.to_bits()).collect();
                let hash = coords
                    .iter()
                    .fold(0u64, |h, c| h.wrapping_mul(65_599).wrapping_add(*c as u16 as u64));
                let size = run.font_size();
                for g in glyphs.positioned_glyphs() {
                    let quarters = (g.x * 4.0).round();
                    let whole = (quarters / 4.0).floor();
                    let shift = (quarters - whole * 4.0) as u8;
                    let glyph = Glyph {
                        font: id,
                        coords: hash,
                        id: g.id,
                        size: size.to_bits(),
                        shift,
                    };
                    let placed = match self.glyphs.get(&glyph) {
                        Some(placed) => *placed,
                        None => {
                            let mut scaler = self
                                .scaler
                                .builder(face)
                                .size(size)
                                .hint(true)
                                .normalized_coords(&coords)
                                .build();
                            let image = Render::new(&[Source::Outline])
                                .format(Format::Alpha)
                                .offset(Vector::new(f32::from(shift) / 4.0, 0.0))
                                .render(&mut scaler, g.id as u16);
                            let placed = image.and_then(|i| {
                                let p = i.placement;
                                let uv = self.keep([p.width, p.height], i.data)?;
                                Some(Placed {
                                    at: [p.left as f32, -p.top as f32],
                                    uv,
                                })
                            });
                            self.glyphs.insert(glyph, placed);
                            placed
                        }
                    };
                    if let Some(p) = placed {
                        letters.push(Placed {
                            at: [whole + p.at[0], g.y.round() + p.at[1]],
                            uv: p.uv,
                        });
                    }
                }
            }
        }
        Line {
            width: layout.width(),
            letters,
        }
    }

    /// Puts a small picture of coverage into the atlas, and gives its place there.
    pub(crate) fn keep(&mut self, size: [u32; 2], bytes: Vec<u8>) -> Option<[f32; 4]> {
        let [w, h] = size;
        if w == 0 || h == 0 || w > ATLAS || h > ATLAS {
            return None;
        }
        if self.next[0] + w + 1 > ATLAS {
            self.next = [0, self.next[1] + self.row + 1];
            self.row = 0;
        }
        if self.next[1] + h > ATLAS {
            self.full = true; // the next frame starts a new one
            return None;
        }
        let at = self.next;
        self.next[0] += w + 1;
        self.row = self.row.max(h);
        self.letters
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .letters
            .push(Arc::new(Letter { at, size, bytes }));
        Some([at[0] as f32, at[1] as f32, w as f32, h as f32])
    }

    pub(crate) fn full(&self) -> bool {
        self.full
    }

    /// Another number when the atlas was started anew: letters are in other places since.
    pub(crate) fn round(&self) -> u64 {
        self.round
    }
}

/// One quad for something kept in the atlas.
pub(crate) fn stamp(at: [f32; 2], uv: [f32; 4], color: Color) -> Quad {
    Quad {
        rect: [at[0], at[1], uv[2], uv[3]],
        clip: EVERYWHERE,
        uv,
        color,
        kind: 2,
        ..Quad::default()
    }
}
