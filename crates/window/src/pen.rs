// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the window's pictures on the thread that draws.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use orrastra_gpu::{Buffer, Card, Image, Work};
use orrastra_ui::Brush;

use crate::Picture;
use crate::thumbnail::{Taker, Thumbnail};
use crate::view_pen::ViewPen;

/// Draws pictures. Lives on the thread that draws; its letters come from [`orrastra_ui::Text::letters`].
pub struct Pen {
    card: Arc<Card>,
    brush: Brush,
    view: ViewPen,
    gray: Image,
    taker: Taker,
    thumbnails: Vec<(Arc<Thumbnail>, Image)>,
}

impl Pen {
    pub fn new(card: &Arc<Card>, letters: orrastra_ui::Letters) -> Result<Pen> {
        Ok(Pen {
            brush: Brush::new(card, letters)?,
            view: ViewPen::new(card)?,
            gray: Image::new(card, [1, 1], orrastra_gpu::Format::Gray)?,
            taker: Taker::new(card),
            thumbnails: vec![],
            card: card.clone(),
        })
    }

    /// Gives a time when the view is only drawn roughly: if nothing changes until then, drawing the same again draws all of it.
    pub fn draw(&mut self, work: &mut Work, canvas: &Image, picture: &Picture) -> Result<Option<Duration>> {
        self.thumbnails
            .retain(|(t, _)| picture.thumbnails.iter().any(|p| Arc::ptr_eq(p, t)));
        for new in &picture.thumbnails {
            if !self.thumbnails.iter().any(|(t, _)| Arc::ptr_eq(t, new)) {
                let image = Image::new(&self.card, new.size, orrastra_gpu::Format::Color)?;
                work.fill(&image, [0, 0], new.size, &Buffer::of(&self.card, &new.pixels)?, 0);
                self.thumbnails.push((new.clone(), image));
            }
        }
        let small = picture.thumbnails.iter().filter_map(|p| {
            let there = self.thumbnails.iter().find(|(t, _)| Arc::ptr_eq(p, t));
            there.map(|(_, image)| image)
        });
        let Some((shown, size)) = &picture.view else {
            let all: Vec<&Image> = [&self.gray].into_iter().chain(small).collect();
            self.brush.draw(work, canvas, &picture.frame, &all)?;
            return Ok(None);
        };
        let view = self.view.draw(work, shown, *size)?;
        work.part("window");
        let all: Vec<&Image> = [view].into_iter().chain(small).collect();
        self.brush.draw(work, canvas, &picture.frame, &all)?;
        let rough = self.view.again();
        let mut later = self.taker.collect()?;
        if let Some(wanted) = picture.wanted.as_ref().filter(|w| w.is_open() && rough.is_none()) {
            let view = self.view.draw(work, shown, *size)?; // what was just drawn
            later = Some(self.taker.take(work, &mut self.brush, view, wanted)?);
        }
        Ok(rough.into_iter().chain(later).min())
    }
}
