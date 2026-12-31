// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window hands to the thread that draws: a list of quads, and the program that draws them.

use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{Buffer, Card, Format, How, Image, Paint, Work};

use crate::Theme;

/// A color as on screen, `rgba(0x2b2b2b, 1.0)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
#[repr(transparent)]
pub struct Color(u32);

impl Color {
    pub const NONE: Color = Color(0);

    /// Its color, and how much of it is there.
    pub(crate) const fn split(self) -> (u32, u32) {
        (self.0 & 0x00ff_ffff, self.0 & 0xff00_0000)
    }

    pub(crate) const fn joined((color, alpha): (u32, u32)) -> Color {
        Color(color | alpha)
    }

    /// From the way designers write it, red first.
    pub const fn hex(rgb: u32) -> Color {
        Color((rgb >> 16) & 255 | (rgb & 0xff00) | (rgb & 255) << 16 | 0xff00_0000)
    }

    /// The same, seen through: 0 is not there.
    pub const fn thin(self, alpha: f32) -> Color {
        Color(self.0 & 0x00ff_ffff | (((self.0 >> 24) as f32 * alpha) as u32) << 24)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn middle(&self) -> [f32; 2] {
        [self.x + self.w / 2.0, self.y + self.h / 2.0]
    }

    pub fn has(&self, [x, y]: [f32; 2]) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    pub fn inside(&self, by: f32) -> Rect {
        self.shrink(by, by)
    }

    pub fn shrink(&self, x: f32, y: f32) -> Rect {
        rect(
            self.x + x,
            self.y + y,
            (self.w - 2.0 * x).max(0.0),
            (self.h - 2.0 * y).max(0.0),
        )
    }

    /// What both have.
    pub fn both(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(
            x,
            y,
            (self.right().min(o.right()) - x).max(0.0),
            (self.bottom().min(o.bottom()) - y).max(0.0),
        )
    }

    /// Cuts a strip off the left, which is given back; this keeps the rest.
    pub fn left(&mut self, w: f32) -> Rect {
        let w = w.min(self.w);
        let cut = rect(self.x, self.y, w, self.h);
        (self.x, self.w) = (self.x + w, self.w - w);
        cut
    }

    pub fn cut_right(&mut self, w: f32) -> Rect {
        let w = w.min(self.w);
        self.w -= w;
        rect(self.right(), self.y, w, self.h)
    }

    pub fn top(&mut self, h: f32) -> Rect {
        let h = h.min(self.h);
        let cut = rect(self.x, self.y, self.w, h);
        (self.y, self.h) = (self.y + h, self.h - h);
        cut
    }

    pub fn cut_bottom(&mut self, h: f32) -> Rect {
        let h = h.min(self.h);
        self.h -= h;
        rect(self.x, self.bottom(), self.w, h)
    }

    /// One of this size in its middle.
    pub fn center(&self, w: f32, h: f32) -> Rect {
        rect(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h)
    }
}

/// One thing to draw (`Quad` in shaders/quads.slang says what each part means).
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
#[repr(C)]
pub struct Quad {
    pub rect: [f32; 4],
    pub clip: [f32; 4],
    pub uv: [f32; 4],
    pub color: Color,
    pub other: Color,
    pub border: Color,
    pub kind: u32,
    pub radius: f32,
    pub edge: f32,
    pub image: u32,
    /// 1: its colors are the same in every theme.
    pub fixed: u32,
}

pub(crate) const EVERYWHERE: [f32; 4] = [-1e9, -1e9, 1e9, 1e9];

impl Quad {
    pub fn plain(r: Rect, color: Color) -> Quad {
        Quad {
            rect: [r.x, r.y, r.w, r.h],
            clip: EVERYWHERE,
            color,
            other: color,
            ..Quad::default()
        }
    }

    pub fn round(self, radius: f32) -> Quad {
        Quad { radius, ..self }
    }

    pub fn fade(self, other: Color) -> Quad {
        Quad { other, ..self }
    }

    pub fn border(self, border: Color, edge: f32) -> Quad {
        Quad { border, edge, ..self }
    }

    pub fn shadow(r: Rect, color: Color, radius: f32, soft: f32) -> Quad {
        Quad {
            kind: 1,
            radius,
            edge: soft,
            ..Quad::plain(r, color)
        }
    }

    /// The picture is one of [`Frame::pictures`]' places, filled in by the thread that draws.
    pub fn picture(r: Rect, place: u32) -> Quad {
        Quad {
            kind: 3,
            uv: [0.0, 0.0, 1.0, 1.0],
            image: place,
            ..Quad::plain(r, Color::hex(0xffffff))
        }
    }

    pub fn line(from: [f32; 2], to: [f32; 2], width: f32, color: Color) -> Quad {
        Quad {
            clip: EVERYWHERE,
            uv: [from[0], from[1], to[0], to[1]],
            color,
            kind: 4,
            edge: width / 2.0,
            ..Quad::default()
        }
    }
}

/// Many quads in coordinates of their own that stay on the card. Moving or zooming them costs nothing.
pub struct Sheet {
    pub quads: Vec<Quad>,
}

pub enum Draw {
    /// These of the frame's own quads.
    Quads(std::ops::Range<u32>),
    /// A sheet: seen only in `within`, its own middle point 0 at `at` in the window, `zoom` times as big.
    Sheet {
        sheet: Arc<Sheet>,
        within: Rect,
        at: [f32; 2],
        zoom: f32,
    },
}

/// What the atlas holds, for the thread that draws.
pub type Letters = Arc<Mutex<Atlas>>;

/// Every letter in the atlas, the newest last. They stay here, because a new graphics card needs them all again.
#[derive(Default)]
pub struct Atlas {
    pub(crate) letters: Vec<Arc<Letter>>,
    /// How often it was full and begun anew.
    pub(crate) round: u64,
}

pub struct Letter {
    pub at: [u32; 2],
    pub size: [u32; 2],
    pub bytes: Vec<u8>,
}

/// One picture of the window's inside, in pixels.
#[derive(Default)]
pub struct Frame {
    pub theme: Theme,
    pub quads: Vec<Quad>,
    pub draws: Vec<Draw>,
}

pub(crate) const ATLAS: u32 = 2048;

/// Draws frames. Lives on the thread that draws.
pub struct Brush {
    card: Arc<Card>,
    program: Paint,
    atlas: Image,
    letters: Letters,
    /// How many letters of which round are in `atlas`.
    has: (usize, u64),
    sheets: Vec<(Arc<Sheet>, Buffer)>,
    /// What the sheets are colored in.
    theme: Theme,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Told {
    quads: u64,
    whole: [f32; 2],
    at: [f32; 2],
    zoom: f32,
    atlas: u32,
    atlas_size: [f32; 2],
}

impl Brush {
    pub fn new(card: &Arc<Card>, letters: Letters) -> Result<Brush> {
        let how = How {
            into: Format::Color,
            over: true,
            sorts: false,
        };
        Ok(Brush {
            card: card.clone(),
            program: Paint::new(card, orrastra_gpu::code!("quads"), "corner", "color", how)?,
            atlas: Image::new(card, [ATLAS, ATLAS], Format::Gray)?,
            letters,
            has: (0, 0),
            sheets: vec![],
            theme: Theme::default(),
        })
    }

    /// Draws a frame over the whole canvas. `pictures` are the images its picture quads name by place.
    pub fn draw(&mut self, work: &mut Work, canvas: &Image, frame: &Frame, pictures: &[&Image]) -> Result<()> {
        let new = {
            let all = self.letters.lock().unwrap_or_else(PoisonError::into_inner);
            let from = if self.has.1 == all.round { self.has.0 } else { 0 };
            self.has = (all.letters.len(), all.round);
            all.letters[from..].to_vec()
        };
        if !new.is_empty() {
            let bytes: Vec<u8> = new.iter().flat_map(|l| &l.bytes).copied().collect();
            let (bytes, mut at) = (Buffer::of(&self.card, &bytes)?, 0);
            for letter in new {
                work.fill(&self.atlas, letter.at, letter.size, &bytes, at);
                at += letter.bytes.len() as u64;
            }
        }
        let mut quads = frame.theme.color(&frame.quads);
        for q in quads.iter_mut().filter(|q| q.kind == 3) {
            q.image = pictures.get(q.image as usize).map_or(0, |i| i.number());
        }
        let whole = canvas.size().map(|s| s as f32);
        let mut told = Told {
            quads: 0,
            whole,
            at: [0.0; 2],
            zoom: 1.0,
            atlas: self.atlas.number(),
            atlas_size: [ATLAS as f32; 2],
        };
        let all = work.put(&quads)?;
        // sheets that are no longer shown go
        let shown = |s: &Arc<Sheet>| {
            let is = |d: &Draw| matches!(d, Draw::Sheet { sheet, .. } if Arc::ptr_eq(sheet, s));
            frame.draws.iter().any(is)
        };
        let same = std::mem::replace(&mut self.theme, frame.theme) == frame.theme;
        self.sheets.retain(|(s, _)| same && shown(s));
        for draw in &frame.draws {
            if let Draw::Sheet { sheet, .. } = draw
                && !sheet.quads.is_empty()
                && !self.sheets.iter().any(|(s, _)| Arc::ptr_eq(s, sheet))
            {
                self.sheets
                    .push((sheet.clone(), Buffer::of(&self.card, &frame.theme.color(&sheet.quads))?));
            }
        }
        let (program, sheets) = (&self.program, &self.sheets);
        work.paint(canvas, None, Some([0.0, 0.0, 0.0, 1.0]), |p| {
            for draw in &frame.draws {
                match draw {
                    Draw::Quads(range) if !range.is_empty() => {
                        told.quads = all + u64::from(range.start) * size_of::<Quad>() as u64;
                        p.draw(program, &told, 6, range.len() as u32);
                    }
                    Draw::Sheet {
                        sheet,
                        within,
                        at,
                        zoom,
                    } => {
                        let Some((_, buffer)) = sheets.iter().find(|(s, _)| Arc::ptr_eq(s, sheet)) else {
                            continue;
                        };
                        let r = within.both(&rect(0.0, 0.0, whole[0], whole[1]));
                        let (x, y, w, h) = (r.x as u32, r.y as u32, r.w as u32, r.h as u32);
                        if w == 0 || h == 0 {
                            continue;
                        }
                        p.within([x, y], [w, h]);
                        let there = Told {
                            quads: buffer.address(),
                            whole: [w as f32, h as f32],
                            at: [at[0] - x as f32, at[1] - y as f32],
                            zoom: *zoom,
                            ..told
                        };
                        p.draw(program, &there, 6, sheet.quads.len() as u32);
                        p.within([0, 0], canvas.size());
                    }
                    Draw::Quads(_) => {}
                }
            }
        });
        Ok(())
    }
}
