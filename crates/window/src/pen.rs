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
    card: Arc<Card>,
    /// One for each 3D view in the window.
    views: Vec<ViewPen>,
    gray: Image,
}

impl Pen {
    pub fn new(card: &Arc<Card>, letters: orrastra_ui::Letters) -> Result<Pen> {
        Ok(Pen {
            brush: Brush::new(card, letters)?,
            card: card.clone(),
            views: vec![ViewPen::new(card)?],
            gray: Image::new(card, [1, 1], orrastra_gpu::Format::Gray)?,
        })
    }

    /// Gives a time when the view is only drawn roughly: if nothing changes until then, drawing the same again draws all of it.
    pub fn draw(&mut self, work: &mut Work, canvas: &Image, picture: &Picture) -> Result<Option<Duration>> {
        self.views.truncate(picture.views.len().max(1));
        while self.views.len() < picture.views.len() {
            self.views.push(ViewPen::new(&self.card)?);
        }
        let mut views = vec![];
        for (pen, (shown, size)) in self.views.iter_mut().zip(&picture.views) {
            views.push(pen.draw(work, shown, *size)?);
        }
        if views.is_empty() {
            views.push(&self.gray);
        }
        work.part("window");
        self.brush.draw(work, canvas, &picture.frame, &views)?;
        let drawn = self.views.iter().take(picture.views.len());
        Ok(drawn.filter_map(ViewPen::again).min())
    }
}
