// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the window's pictures on the thread that draws.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use orrastra_gpu::{Card, Image, Work};
use orrastra_ui::Brush;

use crate::Picture;
use crate::view_pen::ViewPen;

/// Draws pictures. Lives on the thread that draws; its letters come from [`orrastra_ui::Text::letters`].
pub struct Pen {
    brush: Brush,
    view: ViewPen,
    gray: Image,
}

impl Pen {
    pub fn new(card: &Arc<Card>, letters: orrastra_ui::Letters) -> Result<Pen> {
        Ok(Pen {
            brush: Brush::new(card, letters)?,
            view: ViewPen::new(card)?,
            gray: Image::new(card, [1, 1], orrastra_gpu::Format::Gray)?,
        })
    }

    /// Gives a time when the view is only drawn roughly: if nothing changes until then, drawing the same again draws all of it.
    pub fn draw(&mut self, work: &mut Work, canvas: &Image, picture: &Picture) -> Result<Option<Duration>> {
        let Some((shown, size)) = &picture.view else {
            self.brush.draw(work, canvas, &picture.frame, &[&self.gray])?;
            return Ok(None);
        };
        let view = self.view.draw(work, shown, *size)?;
        work.part("window");
        self.brush.draw(work, canvas, &picture.frame, &[view])?;
        Ok(self.view.again())
    }
}
