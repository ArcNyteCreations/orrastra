// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the pictures of renders for the render windows, on the thread that draws.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use orrastra_color::Colors;
use orrastra_core::{Desk, KeptPicture};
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
    desk: Desk,
    /// Made when a render window opens.
    programs: Option<(ToScreen, Comparer)>,
    there: Vec<There>,
    /// Those that the card has no room for. The window is drawn without them, or a picture that is too large would close it.
    refused: Vec<(usize, Pixels)>,
    drawn: Vec<Image>,
}

impl SlotPen {
    pub fn new(card: &Arc<Card>, desk: &Desk) -> SlotPen {
        SlotPen {
            card: card.clone(),
            desk: desk.clone(),
            programs: None,
            there: vec![],
            refused: vec![],
            drawn: vec![],
        }
    }

    /// Gives a time after which to draw again when a picture is still on its way to the card.
    pub fn draw(&mut self, work: &mut Work, all: &[ShownSlots]) -> Result<Option<Duration>> {
        if all.is_empty() {
            (self.there, self.refused, self.drawn) = (vec![], vec![], vec![]);
            return Ok(None);
        }
        let (to_screen, comparer) = match &mut self.programs {
            Some(programs) => programs,
            none => none.insert((ToScreen::new(&self.card)?, Comparer::new(&self.card)?)),
        };
        work.part("window");
        let wanted: Vec<&(usize, Pixels)> = all.iter().flat_map(|s| s.all.iter().flatten()).collect();
        self.refused
            .retain(|(slot, of)| wanted.iter().any(|(s, o)| s == slot && o.same(of)));
        let mut refused = vec![];
        for (slot, of) in &wanted {
            let known = self.there.iter().any(|t| t.slot == *slot && t.of.same(of))
                || self.refused.iter().any(|(s, o)| s == slot && o.same(of));
            if known {
                continue;
            }
            match Image::new(&self.card, of.of().size, of.format()) {
                Ok(image) => self.there.push(There {
                    slot: *slot,
                    of: of.clone(),
                    image,
                    rows: 0,
                    seen: None,
                }),
                Err(e) if self.card.is_lost() => return Err(e),
                Err(_) => refused.push((*slot, of.clone())),
            }
        }
        let mut left = AT_ONCE;
        let mut i = 0;
        while let Some(there) = self.there.get_mut(i) {
            let did = match there.is_whole() || left == 0 {
                true => Ok(()),
                false => there.goes_on(work, &mut left),
            };
            match did.and_then(|()| there.colored(work, to_screen, &all[0].colors)) {
                Ok(()) => i += 1,
                Err(e) if self.card.is_lost() => return Err(e),
                Err(_) => {
                    let gone = self.there.remove(i);
                    refused.push((gone.slot, gone.of));
                }
            }
        }
        for (slot, of) in refused {
            let text = format!(
                "The graphics card has no room for the picture in slot {}. Its file is where it should be",
                slot + 1
            );
            self.desk.tell(&text, true);
            // nor is the one before shown in its place, as if it were this one
            self.there.retain(|t| t.slot != slot);
            self.refused.push((slot, of));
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

#[cfg(test)]
mod tests {
    use half::f16;
    use orrastra_color::{Check, Grade, Output};
    use orrastra_core::{Folders, Start};
    use orrastra_gpu::Turns;

    use super::*;

    /// A render that the card can't hold once closed the window, and again at each start.
    #[test]
    fn a_picture_without_room_on_the_card_is_left_out() {
        let home = tempfile::tempdir().unwrap();
        let folders = Folders {
            person: home.path().join("person"),
            local: home.path().join("local"),
        };
        let desk = Desk::open_in(Some(folders), Start::default(), || {});
        let card = Arc::new(Card::open(None).unwrap());
        let mut pen = SlotPen::new(&card, &desk);
        let mut turns = Turns::new(&card).unwrap();
        let picture = |wide: u32| {
            Pixels::Light(Arc::new(KeptPicture {
                size: [wide, 4],
                whole: [wide, 4],
                begin: [0, 0],
                pixel: 1.0,
                frame: 1,
                finished: true,
                about: vec![],
                made: [].into(),
                light: vec![[f16::ONE; 4]; wide as usize * 4],
                depth: vec![],
            }))
        };
        let colors = Colors::new(&Grade::default(), Output::Srgb, Check::None, None);
        // no card takes an image so wide
        let all = [ShownSlots {
            all: [Some((0, picture(40))), Some((1, picture(200_000)))],
            colors: Some(Arc::new(colors)),
            lies: Lies::default(),
            size: [64, 64],
        }];
        // what was in the slot before doesn't stay there, as if it were the new one
        let mut before = all.clone();
        before[0].all[1] = Some((1, picture(30)));
        for (all, there) in [(&before, 2), (&all, 1), (&all, 1)] {
            let mut work = turns.begin(Duration::MAX).unwrap().unwrap();
            pen.draw(&mut work, all).unwrap();
            work.send().unwrap();
            assert_eq!(pen.there.len(), there);
        }
        assert!(pen.there[0].slot == 0 && pen.there[0].shown().is_some());
        let said = desk.notice().unwrap().text.to_string();
        assert!(said.contains("no room for the picture in slot 2"), "{said}");
        turns.finish().unwrap();
        assert_eq!(card.mistakes(), 0);
    }
}
