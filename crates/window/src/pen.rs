// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the window's pictures on the thread that draws.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use orrastra_core::Desk;
use orrastra_gpu::{Buffer, Card, Image, Work};
use orrastra_ui::{Brush, Frame};

use crate::Picture;
use crate::slot_pen::SlotPen;
use crate::thumbnail::{Taker, Thumbnail};
use crate::view_pen::ViewPen;

/// Draws pictures. Lives on the thread that draws; its letters come from [`orrastra_ui::Text::letters`].
pub struct Pen {
    card: Arc<Card>,
    brush: Brush,
    view: ViewPen,
    slots: SlotPen,
    gray: Image,
    /// What was drawn last.
    last: Option<Arc<Frame>>,
    taker: Taker,
    thumbnails: Vec<(Arc<Thumbnail>, Image)>,
}

impl Pen {
    pub fn new(card: &Arc<Card>, letters: orrastra_ui::Letters, desk: &Desk) -> Result<Pen> {
        Ok(Pen {
            brush: Brush::new(card, letters)?,
            view: ViewPen::new(card, desk)?,
            slots: SlotPen::new(card, desk),
            gray: Image::new(card, [1, 1], orrastra_gpu::Format::Gray)?,
            last: None,
            taker: Taker::new(card),
            thumbnails: vec![],
            card: card.clone(),
        })
    }

    /// Whether the first view has all its pixels or is on the way to them, for tests.
    pub fn view_sharpens(&self) -> bool {
        self.view.sharpens(0)
    }

    /// Gives a time when the view is only drawn roughly: if nothing changes until then, drawing the same again draws all of it.
    pub fn draw(&mut self, work: &mut Work, canvas: &Image, picture: &Picture) -> Result<Option<Duration>> {
        let again = self.last.as_ref().is_some_and(|l| Arc::ptr_eq(l, &picture.frame));
        self.last = Some(picture.frame.clone());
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
        let slots = self.slots.draw(work, &picture.slots)?;
        let mut all = self.view.draw(work, &picture.views, again, picture.hand)?;
        if all.is_empty() {
            all.push(&self.gray);
        }
        all.extend(small);
        all.extend(self.slots.drawn());
        work.part("window");
        self.brush.draw(work, canvas, &picture.frame, &all)?;
        let mut later = self.taker.collect()?;
        if let Some(wanted) = picture
            .wanted
            .as_ref()
            .filter(|w| w.is_open() && self.view.rough().is_none())
            && let Some(view) = self.view.picture(0)
        {
            later = Some(self.taker.take(work, &mut self.brush, view, wanted)?);
        }
        Ok(self.view.again().into_iter().chain(later).chain(slots).min())
    }
}
