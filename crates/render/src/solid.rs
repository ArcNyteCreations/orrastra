// SPDX-License-Identifier: GPL-3.0-or-later
//! What each pixel sees first: which thing, how far away and which way it faces there. No material is asked and no light followed, so all
//! pixels of a 4K picture are there in time for a hand that moves something. How a plain view looks comes of it afterwards.

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{Buffer, Card, Compute, Memory, Turns};

use crate::camera::View;
use crate::paths::{ShapesOnCard, SubjectOnCard};
use crate::placed::SubjectThere;
use crate::plain::Wires;
use crate::programs::side_by_side;
use crate::tracer::{Load, begun_beside, took};

/// Pixels of a block each way: `SIDE` in shaders/solid.slang.
const SIDE: u32 = 16;
/// Rays there is a place for in a list of those that go on, and what each takes: `LEFTS_MOST` and `Left`.
const LEFTS: u64 = 1 << 18;
const LEFT: u64 = 32;
/// What stands before them: how many groups, and how many rays.
const HEAD: u64 = 16;
/// Times that rays go on in one work, before anyone looks whether there are some left. One or two are enough for nearly every picture.
const ROUNDS: usize = 4;

/// What a pixel sees.
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Seen {
    /// Meters along its ray.
    pub far: f32,
    pub facing: u32,
    /// The [`crate::Thing::id`]. `u32::MAX`: nothing is there.
    pub id: u32,
    /// Of a recipe: which of its steps made this surface.
    pub step: u32,
}

#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
struct Told {
    subject: u64,
    view: u64,
    seen: u64,
    begins: u64,
    from: u64,
    to: u64,
    size: [u32; 2],
    shift: [f32; 2],
    rows: u32,
    own_walk: u32,
}

/// What it holds for a picture of one size.
struct There {
    size: [u32; 2],
    seen: Buffer,
    begins: Buffer,
}

pub(crate) struct Solid {
    begin: Compute,
    see: Compute,
    go_on: Compute,
    /// Rays that go on, from one to the other and back.
    left: [Buffer; 2],
    empty: Buffer,
    counts: Buffer,
    there: Option<There>,
}

/// From where a picture is taken: which part of a pixel beside its middle.
pub(crate) struct Aim<'a> {
    pub view: &'a View,
    pub size: [u32; 2],
    pub shift: [f32; 2],
    pub wires: Wires,
    /// See [`crate::Limits`].
    pub own_walk: bool,
    pub work: f32,
}

impl Solid {
    pub fn new(card: &Arc<Card>) -> Result<Solid> {
        let code = orrastra_gpu::code!("solid");
        let [begin, see, go_on] = side_by_side(card, ["blocks_begin", "see", "go_on"].map(|name| (code, name)))?;
        let list = || Buffer::new(card, HEAD + LEFTS * LEFT, Memory::Card);
        Ok(Solid {
            begin,
            see,
            go_on,
            left: [list()?, list()?],
            empty: Buffer::of(card, &[0u32, 1, 1, 0])?,
            counts: Buffer::new(card, HEAD, Memory::Read)?,
            there: None,
        })
    }

    pub fn bytes(&self) -> u64 {
        let there = self.there.as_ref().map_or(0, |t| t.seen.bytes() + t.begins.bytes());
        self.left.iter().map(Buffer::bytes).sum::<u64>() + there
    }

    /// Works out what every pixel sees, and waits for the card.
    pub fn see(
        &mut self,
        card: &Arc<Card>,
        turns: &mut Turns,
        load: &mut Load,
        subject: &SubjectThere,
        aim: &Aim,
    ) -> Result<()> {
        let [w, h] = aim.size;
        ensure!(
            aim.size.iter().all(|s| (1..=1 << 16).contains(s)),
            "a picture of {w} x {h} can't be made"
        );
        if self.there.as_ref().is_none_or(|t| t.size != aim.size) {
            self.there = None; // first, or the card has to hold both
            let many = |w: u32, h: u32, each: u64| u64::from(w) * u64::from(h) * each;
            self.there = Some(There {
                size: aim.size,
                seen: Buffer::new(card, many(w, h, size_of::<Seen>() as u64), Memory::Card)?,
                begins: Buffer::new(card, many(w.div_ceil(SIDE), h.div_ceil(SIDE), 4), Memory::Card)?,
            });
        }
        let there = self.there.as_ref().expect("just made");
        let view = aim.view.on_card(subject.middle, aim.size);
        let shapes = ShapesOnCard {
            eye: view.at,
            wire_wide: aim.wires.wide,
            wire_grows: aim.wires.grows,
            ..subject.told.shapes
        };
        let on_card = SubjectOnCard { shapes, ..subject.told };
        let told = Told {
            seen: there.seen.address(),
            begins: there.begins.address(),
            size: aim.size,
            shift: aim.shift,
            own_walk: aim.own_walk.into(),
            ..Told::default()
        };
        // in strips, as nobody knows yet how long this takes
        let (mut rows, mut from) = (128, 0);
        while from < h {
            let mut work = begun_beside(turns, load)?;
            if let Some(took) = took(&work, "see") {
                rows = if took < aim.work / 3.0 { rows * 2 } else { rows };
                rows = if took > aim.work { rows / 2 } else { rows };
                rows = rows.max(SIDE);
            }
            let told = Told {
                subject: work.put(&[on_card])?,
                view: work.put(&[view])?,
                to: self.left[0].address(),
                rows: from,
                ..told
            };
            work.part("see");
            if from == 0 {
                work.copy(&self.empty, 0, &self.left[0], 0, HEAD);
                work.compute(
                    &self.begin,
                    &told,
                    [w.div_ceil(SIDE).div_ceil(8), h.div_ceil(SIDE).div_ceil(8), 1],
                );
            }
            work.compute(&self.see, &told, [w.div_ceil(8), rows.min(h - from).div_ceil(8), 1]);
            work.send()?;
            from += rows;
        }
        let mut now = 0;
        loop {
            let mut work = begun_beside(turns, load)?;
            let told = Told {
                subject: work.put(&[on_card])?,
                view: work.put(&[view])?,
                ..told
            };
            work.part("go on");
            for _ in 0..ROUNDS {
                let [from, to] = [&self.left[now], &self.left[1 - now]];
                work.copy(&self.empty, 0, to, 0, HEAD);
                let told = Told {
                    from: from.address(),
                    to: to.address(),
                    ..told
                };
                work.compute_by(&self.go_on, &told, from, 0);
                now = 1 - now;
            }
            work.copy(&self.left[now], 0, &self.counts, 0, HEAD);
            work.send()?;
            turns.finish()?;
            if self.counts.read::<u32>()[3] == 0 {
                return Ok(());
            }
        }
    }

    /// What it saw last, row by row. Waits for the card.
    pub fn read(&self, card: &Arc<Card>, turns: &mut Turns, load: &mut Load) -> Result<Vec<Seen>> {
        let there = self.there.as_ref().context("nothing was seen yet")?;
        let to = Buffer::new(card, there.seen.bytes(), Memory::Read)?;
        let mut work = begun_beside(turns, load)?;
        work.copy(&there.seen, 0, &to, 0, there.seen.bytes());
        work.send()?;
        turns.finish()?;
        Ok(to.read())
    }
}
