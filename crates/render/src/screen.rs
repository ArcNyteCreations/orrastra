// SPDX-License-Identifier: GPL-3.0-or-later
//! The last steps of a picture: from light to what a screen or a file shows, and into an image of another size.

use std::sync::Arc;

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_color::{Colors, Output};
use orrastra_gpu::{Buffer, Card, Code, Compute, Format, Image, Memory, Work};

pub(crate) const SCREEN: Code = orrastra_gpu::code!("screen");

/// Turns light into colors. Whoever shows or saves a picture has one.
pub struct ToScreen {
    program: Arc<Compute>,
    /// The table that is on the card, and whose it is.
    table: Option<(Colors, Buffer)>,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Shows {
    colors: u64,
    from: u32,
    into: u32,
    size: [u32; 2],
}

impl ToScreen {
    pub fn new(card: &Arc<Card>) -> Result<ToScreen> {
        Ok(ToScreen::of(Arc::new(Compute::new(card, SCREEN, "screen")?)))
    }

    pub(crate) fn of(program: Arc<Compute>) -> ToScreen {
        ToScreen { program, table: None }
    }

    /// The image colors for this output belong into: more than 8 bits where the screen goes on past white.
    pub fn format(colors: &Colors) -> Format {
        if matches!(colors.output(), Output::Bright(_)) {
            Format::Light
        } else {
            Format::Color
        }
    }

    /// Fills `into`, which is as large as `from` and of the format [`ToScreen::format`] says, with the colors of its light.
    pub fn draw(&mut self, work: &mut Work, colors: &Colors, from: &Image, into: &Image) -> Result<()> {
        assert_eq!(from.size(), into.size(), "one color for each pixel");
        let mut told = colors.told();
        if let Some(table) = colors.table() {
            if self.table.as_ref().is_none_or(|(of, _)| !of.same_table(colors)) {
                let fresh = Buffer::of(work.card(), table.all())?;
                let kept = Buffer::new(work.card(), fresh.bytes(), Memory::Card)?;
                work.copy(&fresh, 0, &kept, 0, fresh.bytes());
                self.table = Some((colors.clone(), kept));
            }
            told.table = self.table.as_ref().map_or(0, |(_, b)| b.address());
        }
        told.zones = work.put(&Colors::zones())?;
        let [w, h] = into.size();
        let shows = Shows {
            colors: work.put(&[told])?,
            from: from.number(),
            into: into.number(),
            size: [w, h],
        };
        work.compute(&self.program, &shows, [w.div_ceil(8), h.div_ceil(8), 1]);
        Ok(())
    }
}

/// Puts a finished picture into an image of another size: for whoever shows it, on a thread of their own. Gray as long as there is none.
pub struct Lay(Compute);

impl Lay {
    pub fn new(card: &Arc<Card>) -> Result<Lay> {
        Ok(Lay(Compute::new(card, SCREEN, "lay")?))
    }

    pub fn lay(&self, work: &mut Work, from: Option<&Image>, into: &Image) {
        let [w, h] = into.size();
        work.compute(
            &self.0,
            &[from.map_or(u32::MAX, Image::number), into.number(), w, h],
            [w.div_ceil(8), h.div_ceil(8), 1],
        );
    }
}
