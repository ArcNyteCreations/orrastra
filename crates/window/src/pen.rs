// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the window's pictures on the thread that draws.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use orrastra_gpu::{Card, Image, Work};
use orrastra_ui::{Brush, Frame};

use crate::Picture;
use crate::view_pen::ViewPen;

/// Draws pictures. Lives on the thread that draws; its letters come from [`orrastra_ui::Text::letters`].
pub struct Pen {
    brush: Brush,
    view: ViewPen,
    gray: Image,
    /// What was drawn last.
    last: Option<Arc<Frame>>,
}

impl Pen {
    pub fn new(card: &Arc<Card>, letters: orrastra_ui::Letters) -> Result<Pen> {
        Ok(Pen {
            brush: Brush::new(card, letters)?,
            view: ViewPen::new(card)?,
            gray: Image::new(card, [1, 1], orrastra_gpu::Format::Gray)?,
            last: None,
        })
    }

    /// Gives a time when the view is only drawn roughly: if nothing changes until then, drawing the same again draws all of it.
    pub fn draw(&mut self, work: &mut Work, canvas: &Image, picture: &Picture) -> Result<Option<Duration>> {
        let again = self.last.as_ref().is_some_and(|l| Arc::ptr_eq(l, &picture.frame));
        self.last = Some(picture.frame.clone());
        let mut views = self.view.draw(work, &picture.views, again)?;
        if views.is_empty() {
            views.push(&self.gray);
        }
        work.part("window");
        self.brush.draw(work, canvas, &picture.frame, &views)?;
        Ok(self.view.again())
    }
}
