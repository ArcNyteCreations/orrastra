// SPDX-License-Identifier: GPL-3.0-or-later
//! What is left where grain was is a little different in each picture, so an animation flickers there. The mean over some pictures beside
//! each other does so less, when each pixel takes of another picture only what shows the same place in the same light.

use std::sync::Arc;

use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{Buffer, Card, Code, Compute, Memory, Turns};

use crate::{Cleaned, GROUP, Load, STRIP, begun, bring_down};

const CODE: Code = orrastra_gpu::code!("steady");

/// Pixels in one work. None takes long for a pixel.
const PIXELS: u32 = 1 << 18;

const FIRST: u32 = 1;
const RAW: u32 = 2;

/// Keeps the pictures of an animation steady, one after the other.
pub struct Steady {
    card: Arc<Card>,
    turns: Turns,
    borrow: Compute,
    settle: Compute,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Steadies {
    own: u64,
    sums: u64,
    into: u64,
    others: [OtherOnCard; 2],
    size: [u32; 2],
    rows: [u32; 2],
    how: u32,
    spare: u32,
}

#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
struct OtherOnCard {
    all: u64,
    places: u64,
    size: [u32; 2],
}

/// Another picture, on the card.
pub struct Other {
    /// [`Cleaned`] for each of its pixels.
    pub all: Buffer,
    pub size: [u32; 2],
    /// Two numbers for each pixel of ours: where this one shows the same, in pixels from its upper left corner, and far below 0 where it
    /// doesn't.
    pub places: Buffer,
}

/// A picture that borrows from others.
pub struct Borrows<'a> {
    steady: &'a mut Steady,
    told: Steadies,
    own: Buffer,
    sums: Buffer,
}

impl Steady {
    pub fn new(card: &Arc<Card>) -> Result<Steady> {
        Ok(Steady {
            card: card.clone(),
            turns: Turns::of(card, 3)?,
            borrow: Compute::new(card, CODE, "borrow")?,
            settle: Compute::new(card, CODE, "settle")?,
        })
    }

    /// These on the card. None when `goes` ends it.
    pub fn send<T: Pod>(&mut self, all: &[T], goes: &mut dyn FnMut() -> Result<bool>) -> Result<Option<Buffer>> {
        let bytes: &[u8] = bytemuck::cast_slice(all);
        let to = Buffer::new(&self.card, bytes.len() as u64, Memory::Card)?;
        for (strip, at) in bytes.chunks(STRIP as usize).zip((0..).step_by(STRIP as usize)) {
            if !goes()? {
                self.turns.finish()?;
                return Ok(None);
            }
            let from = Buffer::of(&self.card, strip)?;
            let mut work = begun(&mut self.turns)?;
            work.copy(&from, 0, &to, at, strip.len() as u64);
            work.send()?;
        }
        Ok(Some(to))
    }

    /// Begins a picture of this size. `raw`: it still has its grain, so it takes all it can from others.
    pub fn begin(&mut self, own: Buffer, size: [u32; 2], raw: bool) -> Result<Borrows<'_>> {
        let many = u64::from(size[0]) * u64::from(size[1]);
        ensure!(
            many > 0 && own.bytes() >= many * crate::CLEANED,
            "there is no such picture"
        );
        let sums = Buffer::new(&self.card, many * 16, Memory::Card)?;
        Ok(Borrows {
            told: Steadies {
                own: own.address(),
                sums: sums.address(),
                into: 0,
                others: Default::default(),
                size,
                rows: [0; 2],
                how: FIRST | if raw { RAW } else { 0 },
                spare: 0,
            },
            steady: self,
            own,
            sums,
        })
    }
}

impl Borrows<'_> {
    pub fn steady(&mut self) -> &mut Steady {
        self.steady
    }

    fn run(&mut self, settle: bool, goes: &mut dyn FnMut() -> Result<bool>) -> Result<bool> {
        let size = self.told.size;
        let high = (PIXELS / size[0] / GROUP * GROUP).max(GROUP);
        for from in (0..size[1]).step_by(high as usize) {
            if !goes()? {
                self.steady.turns.finish()?;
                return Ok(false);
            }
            let rows = [from, high.min(size[1] - from)];
            let program = if settle {
                &self.steady.settle
            } else {
                &self.steady.borrow
            };
            let mut work = begun(&mut self.steady.turns)?;
            let groups = [size[0].div_ceil(GROUP), rows[1].div_ceil(GROUP), 1];
            work.compute(program, &Steadies { rows, ..self.told }, groups);
            work.send()?;
        }
        Ok(true)
    }

    /// Takes what it can use of one picture before it and one after it, as many frames away, or of one of them alone. False when `goes`
    /// ends it.
    pub fn from(&mut self, others: [Option<&Other>; 2], goes: &mut dyn FnMut() -> Result<bool>) -> Result<bool> {
        self.told.others = others.map(|o| {
            o.map_or(OtherOnCard::default(), |o| OtherOnCard {
                all: o.all.address(),
                places: o.places.address(),
                size: o.size,
            })
        });
        let did = self.run(false, goes)?;
        self.told.how &= !FIRST;
        Ok(did)
    }

    /// The light of each pixel, row by row. None when `goes` ends it.
    pub fn made(mut self, goes: &mut dyn FnMut() -> Result<bool>) -> Result<Option<Vec<[f32; 3]>>> {
        debug_assert!(self.own.address() == self.told.own && self.sums.address() == self.told.sums);
        if self.told.how & FIRST != 0 {
            let own = bring_down::<Cleaned>(
                &self.steady.card,
                &mut self.steady.turns,
                &mut Load::default(),
                &self.own,
                &mut |_| goes(),
            )?;
            return Ok(own.map(|all| all.into_iter().map(|c| c.light).collect()));
        }
        let many = u64::from(self.told.size[0]) * u64::from(self.told.size[1]);
        let into = Buffer::new(&self.steady.card, many * 12, Memory::Card)?;
        self.told.into = into.address();
        if !self.run(true, goes)? {
            return Ok(None);
        }
        bring_down(
            &self.steady.card,
            &mut self.steady.turns,
            &mut Load::default(),
            &into,
            &mut |_| goes(),
        )
    }
}
