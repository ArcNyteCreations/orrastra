// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the window's pictures on the thread that draws. A 3D view the card is too slow for is drawn with fewer pixels while
//! it moves, and whole, in strips, once it rests.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_gpu::{Card, Image, Work};
use orrastra_ui::Brush;
use orrastra_view::{Shown, Viewer};

use crate::Picture;

/// Draws pictures. Lives on the thread that draws; its letters come from [`orrastra_ui::Text::letters`].
pub struct Pen {
    brush: Brush,
    viewer: Viewer,
    gray: Image,
    last: Option<Last>,
    /// While the view moves only one of so many pixels is drawn, each way, when all of them would take the card too long.
    fewer: u32,
    /// What all pixels would take, in milliseconds.
    whole: f32,
}

/// The 3D view of the last picture, since when it is that one, and how it was drawn.
struct Last {
    shown: Shown,
    size: [u32; 2],
    since: Instant,
    fewer: u32,
    /// How many parts of the whole picture are drawn, and of how many. A long one comes in parts, so keys needn't wait for it.
    parts: Option<(u32, u32)>,
}

/// By `fewer`, what the card's times are kept under.
const VIEWS: [&str; 4] = ["", "view", "half view", "third view"];
/// The longest a moving view may keep the card busy, in milliseconds.
const MOVING: f32 = 12.0;
/// A view that rests this long is drawn whole.
const RESTS: Duration = Duration::from_millis(150);

impl Pen {
    pub fn new(card: &Arc<Card>, letters: orrastra_ui::Letters) -> Result<Pen> {
        Ok(Pen {
            brush: Brush::new(card, letters)?,
            viewer: Viewer::new(card)?,
            gray: Image::new(card, [1, 1], orrastra_gpu::Format::Gray)?,
            last: None,
            fewer: 1,
            whole: 0.0,
        })
    }

    /// Gives a time when the view is only drawn roughly: if nothing changes until then, drawing the same again draws all of it.
    pub fn draw(&mut self, work: &mut Work, canvas: &Image, picture: &Picture) -> Result<Option<Duration>> {
        let Some((shown, size)) = &picture.view else {
            self.brush.draw(work, canvas, &picture.frame, &[&self.gray])?;
            return Ok(None);
        };
        for (name, took) in work.times() {
            if let Some(n) = VIEWS.iter().position(|v| v == name) {
                // Pixels are what costs. It takes more pixels again only once that is surely quick enough.
                let whole = took * (n * n) as f32;
                self.whole = whole;
                let enough = |n: u32, most: f32| n == 3 || whole <= most * (n * n) as f32;
                let need = |most| (1..=3).find(|n| enough(*n, most)).unwrap_or(3);
                self.fewer = self.fewer.clamp(need(MOVING), need(0.7 * MOVING));
            }
        }
        let same = self.last.take().filter(|l| l.shown.same(shown) && l.size == *size);
        let fresh = same.is_none();
        let mut last = same.unwrap_or_else(|| Last {
            shown: shown.clone(),
            size: *size,
            since: Instant::now(),
            fewer: self.fewer,
            parts: None,
        });
        let left = RESTS.saturating_sub(last.since.elapsed());
        if last.fewer > 1 && left.is_zero() && !self.viewer.waits() {
            let (part, parts) = last
                .parts
                .unwrap_or((0, (self.whole / MOVING).ceil().clamp(1.0, 32.0) as u32));
            work.part("part of the view");
            self.viewer.draw_part(work, shown, *size, part, parts)?;
            last.parts = Some((part + 1, parts));
            if part + 1 == parts {
                last.fewer = 1;
            }
        }
        let rough = last.fewer > 1;
        // one that is there already takes no time, which says nothing
        work.part(if fresh { VIEWS[last.fewer as usize] } else { "window" });
        let view = self.viewer.draw(work, shown, size.map(|s| s.div_ceil(last.fewer)))?;
        self.last = Some(last);
        work.part("window");
        self.brush.draw(work, canvas, &picture.frame, &[view])?;
        Ok(if self.viewer.waits() {
            Some(Duration::ZERO)
        } else {
            rough.then_some(left)
        })
    }
}
