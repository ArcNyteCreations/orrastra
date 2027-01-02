// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the pictures of renders for the render windows, on the thread that draws.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use orrastra_color::Colors;
use orrastra_core::KeptPicture;
use orrastra_gpu::{Buffer, Card, Format, Image, Work};
use orrastra_render::ToScreen;

use crate::compare::{Comparer, Lies, Sheet};

/// So many bytes of a new picture go to the card with each picture of the window: all of a large one at once would hold up whatever moves.
const AT_ONCE: u64 = 12 << 20;

/// What a render window shows of a slot.
#[derive(Clone)]
pub enum Pixels {
    /// Its light, with the scene's colors.
    Light(Arc<KeptPicture>),
    /// How far away things are, as gray: see [`KeptPicture::depth`].
    Depth(Arc<KeptPicture>, Arc<Vec<[u8; 4]>>),
}

impl Pixels {
    fn of(&self) -> &Arc<KeptPicture> {
        let (Pixels::Light(picture) | Pixels::Depth(picture, _)) = self;
        picture
    }

    fn same(&self, other: &Pixels) -> bool {
        let depth = |p: &Pixels| matches!(p, Pixels::Depth(..));
        Arc::ptr_eq(self.of(), other.of()) && depth(self) == depth(other)
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Pixels::Light(picture) => bytemuck::cast_slice(&picture.light),
            Pixels::Depth(_, gray) => bytemuck::cast_slice(gray),
        }
    }

    fn format(&self) -> Format {
        match self {
            Pixels::Light(_) => Format::Light,
            Pixels::Depth(..) => Format::Color,
        }
    }
}

/// What one render window shows. A window has one for each panel of this kind.
#[derive(Clone)]
pub struct ShownSlots {
    /// The one that is shown, and the one it is compared with, with the places of their slots.
    pub(crate) all: [Option<(usize, Pixels)>; 2],
    pub(crate) colors: Option<Arc<Colors>>,
    pub(crate) lies: Lies,
    pub(crate) size: [u32; 2],
}

/// A picture on the card.
struct There {
    slot: usize,
    of: Pixels,
    image: Image,
    /// Rows that are there.
    rows: u32,
    /// How it looks on the screen, and with whose colors.
    seen: Option<(Arc<Colors>, Image)>,
}

impl There {
    fn is_whole(&self) -> bool {
        self.rows == self.image.size()[1]
    }

    /// Brings more of it to the card.
    fn goes_on(&mut self, work: &mut Work, left: &mut u64) -> Result<()> {
        let [wide, high] = self.image.size();
        let row = self.image.bytes() / u64::from(high);
        let many = (*left / row).clamp(1, u64::from(high - self.rows)) as u32;
        let from = (u64::from(self.rows) * row) as usize;
        let bytes = &self.of.bytes()[from..from + (u64::from(many) * row) as usize];
        let fresh = Buffer::of(work.card(), bytes)?;
        work.fill(&self.image, [0, self.rows], [wide, many], &fresh, 0);
        self.rows += many;
        *left = left.saturating_sub(u64::from(many) * row);
        Ok(())
    }

    fn colored(&mut self, work: &mut Work, to_screen: &mut ToScreen, colors: &Option<Arc<Colors>>) -> Result<()> {
        let Some(colors) = colors.as_ref().filter(|_| self.is_whole()) else {
            return Ok(());
        };
        if matches!(self.of, Pixels::Depth(..)) || self.seen.as_ref().is_some_and(|(c, _)| Arc::ptr_eq(c, colors)) {
            return Ok(());
        }
        let into = match self.seen.take() {
            Some((_, image)) if image.format() == ToScreen::format(colors) => image,
            _ => Image::new(work.card(), self.image.size(), ToScreen::format(colors))?,
        };
        to_screen.draw(work, colors, &self.image, &into)?;
        self.seen = Some((colors.clone(), into));
        Ok(())
    }

    fn shown(&self) -> Option<&Image> {
        match &self.of {
            Pixels::Depth(..) => self.is_whole().then_some(&self.image),
            Pixels::Light(_) => self.seen.as_ref().map(|(_, image)| image),
        }
    }
}

pub(crate) struct SlotPen {
    card: Arc<Card>,
    /// Made when a render window opens.
    programs: Option<(ToScreen, Comparer)>,
    there: Vec<There>,
    drawn: Vec<Image>,
}

impl SlotPen {
    pub fn new(card: &Arc<Card>) -> SlotPen {
        SlotPen {
            card: card.clone(),
            programs: None,
            there: vec![],
            drawn: vec![],
        }
    }

    /// Gives a time after which to draw again when a picture is still on its way to the card.
    pub fn draw(&mut self, work: &mut Work, all: &[ShownSlots]) -> Result<Option<Duration>> {
        if all.is_empty() {
            (self.there, self.drawn) = (vec![], vec![]);
            return Ok(None);
        }
        let (to_screen, comparer) = match &mut self.programs {
            Some(programs) => programs,
            none => none.insert((ToScreen::new(&self.card)?, Comparer::new(&self.card)?)),
        };
        work.part("window");
        let wanted: Vec<&(usize, Pixels)> = all.iter().flat_map(|s| s.all.iter().flatten()).collect();
        for (slot, of) in &wanted {
            if !self.there.iter().any(|t| t.slot == *slot && t.of.same(of)) {
                self.there.push(There {
                    slot: *slot,
                    of: of.clone(),
                    image: Image::new(&self.card, of.of().size, of.format())?,
                    rows: 0,
                    seen: None,
                });
            }
        }
        let mut left = AT_ONCE;
        for there in &mut self.there {
            if !there.is_whole() && left > 0 {
                there.goes_on(work, &mut left)?;
            }
            there.colored(work, to_screen, &all[0].colors)?;
        }
        // the one before of a slot stays until the new one can be seen
        let is_wanted = |t: &There| wanted.iter().any(|(slot, of)| *slot == t.slot && t.of.same(of));
        let came: Vec<usize> = self
            .there
            .iter()
            .filter(|t| is_wanted(t) && t.shown().is_some())
            .map(|t| t.slot)
            .collect();
        let slots: Vec<usize> = wanted.iter().map(|w| w.0).collect();
        self.there
            .retain(|t| is_wanted(t) || slots.contains(&t.slot) && !came.contains(&t.slot) && t.shown().is_some());

        self.drawn.truncate(all.len());
        for (i, one) in all.iter().enumerate() {
            if self.drawn.get(i).is_none_or(|image| image.size() != one.size) {
                let image = Image::new(&self.card, one.size, Format::Color)?;
                match self.drawn.get_mut(i) {
                    Some(old) => *old = image,
                    None => self.drawn.push(image),
                }
            }
            let sheet = |slot: &Option<(usize, Pixels)>| {
                let (slot, of) = slot.as_ref()?;
                let exact = self
                    .there
                    .iter()
                    .find(|t| t.slot == *slot && t.of.same(of) && t.shown().is_some());
                let there = exact.or_else(|| self.there.iter().find(|t| t.slot == *slot && t.shown().is_some()))?;
                let about = there.of.of();
                Some(Sheet {
                    image: there.shown()?,
                    begin: about.begin,
                    whole: about.whole,
                })
            };
            let sheets = [sheet(&one.all[0]), sheet(&one.all[1])];
            comparer.draw(work, sheets, &one.lies, &self.drawn[i])?;
        }
        Ok(self.there.iter().any(|t| !t.is_whole()).then_some(Duration::ZERO))
    }

    pub fn drawn(&self) -> &[Image] {
        &self.drawn
    }
}
