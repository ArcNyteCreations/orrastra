// SPDX-License-Identifier: GPL-3.0-or-later
//! The flat things over the 3D view: boxes, lines, pieces of a ring and text. Only for this test; the real panels come from
//! the window toolkit, and nothing here counts in the contest for it.

use ab_glyph::{Font, FontVec, Glyph, ScaleFont, point};
use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};

pub type Color = [f32; 4];

pub const fn gray(v: f32, a: f32) -> Color {
    [v, v, v, a]
}

pub const AMBER: Color = [0.96, 0.66, 0.18, 1.0];

/// One mark as `marks.slang` reads it. `area` is its left, top, right and bottom in pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Mark {
    area: [f32; 4],
    color: Color,
    shape: [f32; 4],
    kind: u32,
    more: [f32; 3],
}

/// Marks from back to front.
#[derive(Default)]
pub struct Marks(pub Vec<Mark>);

impl Marks {
    /// A box with round corners, filled, or only its edge when `line` is above 0.
    pub fn boxed(&mut self, area: [f32; 4], round: f32, line: f32, color: Color) {
        self.0.push(Mark {
            area,
            color,
            shape: [round, line, 0.0, 0.0],
            ..Mark::default()
        });
    }

    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Color) {
        let grown = 0.5 * width + 1.0;
        self.0.push(Mark {
            area: [
                a[0].min(b[0]) - grown,
                a[1].min(b[1]) - grown,
                a[0].max(b[0]) + grown,
                a[1].max(b[1]) + grown,
            ],
            color,
            shape: [a[0], a[1], b[0], b[1]],
            kind: 1,
            more: [width, 0.0, 0.0],
        });
    }

    /// A piece of a ring round `at` between two radii, `half` to each side of the angle `middle` (from the top,
    /// clockwise). A whole ring with `half` at pi, a dot with the inner radius at 0.
    pub fn ring(&mut self, at: [f32; 2], from: f32, to: f32, middle: f32, half: f32, color: Color) {
        self.0.push(Mark {
            area: [at[0] - to - 1.0, at[1] - to - 1.0, at[0] + to + 1.0, at[1] + to + 1.0],
            color,
            shape: [at[0], at[1], from, to],
            kind: 2,
            more: [middle, half, 0.0],
        });
    }

    pub fn dot(&mut self, at: [f32; 2], radius: f32, color: Color) {
        self.ring(at, 0.0, radius, 0.0, std::f32::consts::PI, color);
    }

    /// Text whose middle line is at `at[1]`; `side` is 0 to start at `at[0]`, 0.5 to center on it, 1 to end there.
    pub fn text(&mut self, letters: &Letters, at: [f32; 2], side: f32, text: &str, color: Color) {
        let mut x = (at[0] - side * letters.long(text)).round();
        let base = (at[1] + 0.36 * letters.size).round();
        for c in text.chars() {
            let letter = letters.of(c);
            let [left, top, width, height] = letter.area;
            if width > 0.0 {
                self.0.push(Mark {
                    area: [x + left, base + top, x + left + width, base + top + height],
                    color,
                    shape: [letter.start as f32, width, 0.0, 0.0],
                    kind: 3,
                    ..Mark::default()
                });
            }
            x += letter.step;
        }
    }
}

struct Letter {
    /// From the pen: left, top, width, height.
    area: [f32; 4],
    start: usize,
    step: f32,
}

/// The letters of the system's own font, drawn once at one size.
pub struct Letters {
    size: f32,
    letters: Vec<Letter>,
    /// How much of each pixel is covered, 0 to 255, letter after letter.
    pub cover: Vec<u8>,
}

const FONTS: [&str; 5] = [
    r"C:\Windows\Fonts\segoeui.ttf",
    r"C:\Windows\Fonts\arial.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
];

impl Letters {
    pub fn new(size: f32) -> Result<Letters> {
        let found = FONTS.iter().find_map(|f| std::fs::read(f).ok());
        let font = FontVec::try_from_vec(found.context("no font was found on this computer")?)?;
        let drawn = font.as_scaled(font.pt_to_px_scale(0.72 * size).context("the font has no size")?);
        let mut cover = vec![];
        let letters = (' '..='~')
            .map(|c| {
                let id = drawn.glyph_id(c);
                let glyph: Glyph = id.with_scale_and_position(drawn.scale(), point(0.0, 0.0));
                let start = cover.len();
                let mut area = [0.0; 4];
                if let Some(shape) = font.outline_glyph(glyph) {
                    let b = shape.px_bounds();
                    area = [b.min.x, b.min.y, b.width(), b.height()];
                    let wide = b.width() as usize;
                    cover.resize(start + wide * b.height() as usize, 0);
                    shape.draw(|x, y, c| cover[start + y as usize * wide + x as usize] = (c * 255.0) as u8);
                }
                Letter {
                    area,
                    start,
                    step: drawn.h_advance(id),
                }
            })
            .collect();
        cover.resize(cover.len().next_multiple_of(4).max(4), 0);
        Ok(Letters { size, letters, cover })
    }

    fn of(&self, c: char) -> &Letter {
        let known = if (' '..='~').contains(&c) { c } else { '?' };
        &self.letters[known as usize - ' ' as usize]
    }

    pub fn long(&self, text: &str) -> f32 {
        text.chars().map(|c| self.of(c).step).sum()
    }
}
