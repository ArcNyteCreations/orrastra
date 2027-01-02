// SPDX-License-Identifier: GPL-3.0-or-later
//! One finished picture or two beside each other, as a render window shows them: zoomed and moved, parted by a line, or what differs.

use std::sync::Arc;

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{Card, Compute, Image, Work};

/// How two are shown. The first is alone without one of these.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Together {
    #[default]
    Alone,
    /// The second is where `[x, y] . pixel` is more than the last number.
    Wipe([f32; 3]),
    /// Each has half of the image, zoomed and moved the same.
    Side,
    /// How far apart their colors are, so many times as strong.
    Difference(f32),
}

/// How they lie in the image.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Lies {
    pub together: Together,
    /// Where the first one's whole begins, in pixels of the image.
    pub at: [f32; 2],
    /// So many pixels of the image for each of the first one's. The second is scaled to the same width.
    pub zoom: [f32; 2],
    /// Only this one of red, green and blue, as gray.
    pub only: Option<usize>,
}

/// A picture with the colors of a screen, and which part of a whole one it is.
#[derive(Clone, Copy)]
pub(crate) struct Sheet<'a> {
    pub image: &'a Image,
    pub begin: [i32; 2],
    pub whole: [u32; 2],
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Told {
    image: u32,
    size: [u32; 2],
    begin: [i32; 2],
    scale: f32,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Compares {
    sheets: [Told; 2],
    into: u32,
    how: u32,
    size: [u32; 2],
    at: [f32; 2],
    zoom: [f32; 2],
    line: [f32; 3],
    channel: u32,
    gain: f32,
}

/// Draws them, for whoever shows them.
pub(crate) struct Comparer(Compute);

impl Comparer {
    pub fn new(card: &Arc<Card>) -> Result<Comparer> {
        Ok(Comparer(Compute::new(card, orrastra_gpu::code!("compare"), "compare")?))
    }

    pub fn draw(&self, work: &mut Work, sheets: [Option<Sheet>; 2], lies: &Lies, into: &Image) -> Result<()> {
        let wide = sheets[0].map_or(1.0, |s| s.whole[0] as f32);
        let told = |s: Option<Sheet>| {
            s.map_or(
                Told {
                    image: u32::MAX,
                    ..Told::zeroed()
                },
                |s| Told {
                    image: s.image.number(),
                    size: s.image.size(),
                    begin: s.begin,
                    scale: s.whole[0] as f32 / wide,
                },
            )
        };
        let (how, line, gain) = match lies.together {
            Together::Alone => (0, [0.0; 3], 1.0),
            Together::Wipe(line) => (1, line, 1.0),
            Together::Side => (2, [0.0; 3], 1.0),
            Together::Difference(gain) => (3, [0.0; 3], gain),
        };
        let size = into.size();
        let told = work.put(&[Compares {
            sheets: sheets.map(told),
            into: into.number(),
            how,
            size,
            at: lies.at,
            zoom: lies.zoom,
            line,
            channel: lies.only.map_or(0, |k| k as u32 + 1),
            gain,
        }])?;
        work.compute(&self.0, &told, [size[0].div_ceil(8), size[1].div_ceil(8), 1]);
        Ok(())
    }
}
