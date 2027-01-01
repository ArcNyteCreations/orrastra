// SPDX-License-Identifier: GPL-3.0-or-later
//! A picture with one sample a pixel without its grain, for a view that moves: shaders/calm.slang says how. What the pictures before it knew
//! is kept here, for each view.

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_gpu::{Buffer, Card, Code, Compute, Format, Image, Memory, Turns, Work};

use crate::camera::View;
use crate::moved::{Moved, MovedOnCard};
use crate::paths::{ViewOnCard, shared};
use crate::placed::sent;
use crate::subject::Subject;
use crate::tracer::{Load, begun_beside};

const CODE: Code = orrastra_gpu::code!("calm");

/// Bytes of a pixel: `near`, `light` and `mark` in shaders/calm.slang, and `one` with `color`, and `other`.
const KEPT: u64 = 20;
const PASSES: u64 = 20;

/// What is known counts for so many samples at most: while only the eye moves, and while anything else does, when old light has to go soon.
const KNOWN: f32 = 32.0;
const KNOWN_CHANGED: f32 = 4.0;
/// How often a pixel of the half picture takes the mean of those around it, each time from twice as far.
const SPREADS: u32 = 4;
/// A picture at rest is the plain mean from so many samples on. Before that, what is cleaned counts like so many.
const PLAIN_FROM: f32 = 128.0;
const COUNTS_LIKE: f32 = 16.0;
/// How more things than these moved takes too long to find out. Then a picture where something did knows only its own samples.
const FOLLOWED: usize = 1 << 16;
/// A picture with fewer pixels a side keeps its grain: there is not enough around one to tell.
const LEAST: u32 = 32;
/// The first picture after a rest has few pixels (`FEW` in renderer.rs). For so many of them the one with all stays what is known.
const SMALL: u32 = 2;
/// With so many samples a picture at rest knows more than those that moved before it.
const KEEPS: f32 = 8.0;

shared!(CalmsOnCard {
    view: ViewOnCard,
    was: ViewOnCard,
    moved: MovedOnCard,
    given: u64,
    near: u64,
    near_before: u64,
    light: u64,
    light_before: u64,
    mark: u64,
    mark_before: u64,
    color: u64,
    one: u64,
    other: u64,
    size: [u32; 2],
    size_before: [u32; 2],
    picture: u32,
    flat: u32,
    steady: u32,
    steady_before: u32,
    into: u32,
    most: f32,
    changed: u32,
    samples: u32,
});

/// A picture whose grain is to go, as the tracer has it.
pub(crate) struct Grainy<'a> {
    pub size: [u32; 2],
    /// Where the card counts from.
    pub middle: [f64; 3],
    pub given: &'a Buffer,
    pub picture: &'a Image,
}

pub(crate) struct Programs([Compute; 9]);

impl Programs {
    pub fn new(card: &Arc<Card>) -> Result<Programs> {
        let names = [
            "gather",
            "reuse",
            "spread",
            "halve",
            "spread_half",
            "colors",
            "settle",
            "mix",
            "keep",
        ];
        Ok(Programs(crate::programs::side_by_side(card, names.map(|n| (CODE, n)))?))
    }
}

/// What is known of the pixels of one picture.
struct Known {
    size: [u32; 2],
    kept: Buffer,
    steady: Image,
    /// None: nothing yet.
    of: Option<(Arc<Subject>, View)>,
}

/// A program by its name, what it is told, and how many pixels it goes over.
type Step<'a> = (&'static str, &'a Compute, u32, [u32; 2]);

/// What is kept for a view from one picture to the next.
pub struct Calm {
    card: Arc<Card>,
    now: Known,
    before: Known,
    passes: Buffer,
    /// While it works, the picture with the steps along its edges. Then what was mixed last.
    into: Image,
    /// What is known is what the samples of a picture at rest say, as of [`Calm::keep`].
    keeps: bool,
    /// Pictures in a row that were too small to know much.
    small: u32,
}

impl Known {
    fn new(card: &Arc<Card>, size: [u32; 2]) -> Result<Known> {
        Ok(Known {
            size,
            kept: Buffer::new(card, many(size) * KEPT, Memory::Card)?,
            steady: Image::new(card, size, Format::Light)?,
            of: None,
        })
    }

    fn bytes(&self) -> u64 {
        self.kept.bytes() + self.steady.bytes()
    }
}

fn many(size: [u32; 2]) -> u64 {
    u64::from(size[0]) * u64::from(size[1])
}

/// Whether there is room for a picture of this size, and not very much more.
fn roomy(buffer: &Buffer, size: [u32; 2], each: u64) -> bool {
    let wants = many(size) * each;
    (wants..=wants * 100).contains(&buffer.bytes())
}

/// How much of a picture at rest is the plain mean.
fn share(samples: f32) -> f32 {
    if samples <= 1.0 {
        return 0.0;
    }
    let part = (samples / PLAIN_FROM).min(1.0);
    samples / (samples + COUNTS_LIKE * (1.0 - part))
}

impl Calm {
    pub fn fits(size: [u32; 2]) -> bool {
        size.iter().all(|s| *s >= LEAST)
    }

    /// Whether the picture would be the plain mean all over.
    pub fn is_plain(samples: f32) -> bool {
        share(samples) >= 1.0
    }

    pub fn new(card: &Arc<Card>, size: [u32; 2]) -> Result<Calm> {
        Ok(Calm {
            card: card.clone(),
            now: Known::new(card, size)?,
            before: Known::new(card, size)?,
            passes: Buffer::new(card, many(size) * PASSES, Memory::Card)?,
            into: Image::new(card, size, Format::Light)?,
            keeps: false,
            small: 0,
        })
    }

    pub fn bytes(&self) -> u64 {
        self.now.bytes() + self.before.bytes() + self.passes.bytes() + self.into.bytes()
    }

    /// What was mixed last.
    pub(crate) fn picture(&self) -> &Image {
        &self.into
    }

    /// Room for a picture of this size. What was known before it stays.
    fn sized(&mut self, size: [u32; 2]) -> Result<()> {
        if self.now.size != size {
            self.now.of = None;
            self.now.steady = Image::new(&self.card, size, Format::Light)?;
            if !roomy(&self.now.kept, size, KEPT) {
                self.now.kept = Buffer::new(&self.card, many(size) * KEPT, Memory::Card)?;
            }
            self.now.size = size;
        }
        if self.into.size() != size {
            if !roomy(&self.passes, size, PASSES) {
                self.passes = Buffer::new(&self.card, many(size) * PASSES, Memory::Card)?;
            }
            self.into = Image::new(&self.card, size, Format::Light)?;
        }
        Ok(())
    }

    fn told(&self, grainy: &Grainy, samples: f32) -> Result<CalmsOnCard> {
        let (_, view) = self.now.of.as_ref().context("nothing was cleaned yet")?;
        let before = self.before.of.as_ref();
        // the larger numbers first, so that each lies where it has to
        let parts = |buffer: &Buffer, size| [0, 8, 16].map(|at| buffer.address() + at * many(size));
        let [near, light, mark] = parts(&self.now.kept, self.now.size);
        let [near_before, light_before, mark_before] =
            before.map_or([0; 3], |_| parts(&self.before.kept, self.before.size));
        let [one, other, color] = parts(&self.passes, self.now.size);
        Ok(CalmsOnCard {
            view: view.on_card(grainy.middle, self.now.size),
            was: before.map_or_else(Default::default, |(_, v)| v.on_card(v.middle(), self.before.size)),
            given: grainy.given.address(),
            near,
            near_before,
            light,
            light_before,
            mark,
            mark_before,
            color,
            one,
            other,
            size: self.now.size,
            size_before: self.before.size,
            picture: grainy.picture.number(),
            flat: self.into.number(),
            steady: self.now.steady.number(),
            steady_before: self.before.steady.number(),
            into: self.into.number(),
            samples: samples as u32,
            ..Default::default()
        })
    }

    /// Takes the grain out of a picture of this, which has one sample of each pixel.
    pub(crate) fn clean(
        &mut self,
        programs: &Programs,
        turns: &mut Turns,
        load: &mut Load,
        grainy: &Grainy,
        (subject, view): (&Arc<Subject>, &View),
    ) -> Result<()> {
        let is_small = many(self.now.size) * 4 < many(self.before.size) && self.before.of.is_some();
        if is_small && self.small < SMALL {
            self.small += 1;
        } else {
            self.small = 0;
            std::mem::swap(&mut self.now, &mut self.before);
        }
        self.sized(grainy.size)?;
        self.now.of = Some((subject.clone(), *view));
        let things = subject.things.len();
        self.before
            .of
            .take_if(|(was, _)| !Arc::ptr_eq(was, subject) && things.max(was.things.len()) > FOLLOWED);
        self.keeps = false;
        let changed = match &self.before.of {
            Some((was, _)) if Arc::ptr_eq(was, subject) => 0,
            // a lamp or the sky changes light everywhere, a thing that moves only some
            Some((was, _)) if (&was.lamps, was.sky) != (&subject.lamps, subject.sky) => 2,
            Some(_) => 1,
            None => 0,
        };
        // what the card counts from can be older than this view
        let (moves, mut moved) = match &self.before.of {
            Some((was, then)) => Moved::between(subject, was).on_card(grainy.middle, then.middle()),
            None => Default::default(),
        };
        let moves = match moves.is_empty() {
            true => None,
            false => Some(sent(&self.card, turns, bytemuck::cast_slice(&moves))?),
        };
        moved.all = moves.as_ref().map_or(0, Buffer::address);
        let calms = CalmsOnCard {
            moved,
            most: if changed > 0 { KNOWN_CHANGED } else { KNOWN },
            changed,
            ..self.told(grainy, 1.0)?
        };
        let [gather, reuse, spread, halve, spread_half, colors, settle, ..] = &programs.0;
        let half = grainy.size.map(|s| s.div_ceil(2));
        let steps: [&[Step]; 3] = [
            &[("gather", gather, 0, grainy.size), ("reuse", reuse, 0, grainy.size)],
            &[("spread", spread, 0, grainy.size), ("halve", halve, 0, half)],
            &[
                ("colors", colors, SPREADS, grainy.size),
                ("settle", settle, 0, grainy.size),
            ],
        ];
        for (i, steps) in steps.into_iter().enumerate() {
            let mut work = begun_beside(turns, load)?;
            let at = work.put(&[calms])?;
            for (name, program, step, size) in steps {
                work.part(name);
                run(&mut work, program, at, *step, 0.0, *size);
            }
            if i == 1 {
                work.part("spread half");
                for step in 0..SPREADS {
                    run(&mut work, spread_half, at, step, 0.0, half);
                }
            }
            work.send()?;
        }
        Ok(())
    }

    /// Lays the cleaned picture and the plain mean of so many samples over each other: [`Calm::picture`].
    pub(crate) fn mix(
        &mut self,
        programs: &Programs,
        turns: &mut Turns,
        load: &mut Load,
        grainy: &Grainy,
        samples: f32,
    ) -> Result<()> {
        ensure!(self.now.size == grainy.size, "another picture was cleaned");
        let calms = self.told(grainy, samples)?;
        let mut work = begun_beside(turns, load)?;
        work.part("calm");
        let at = work.put(&[calms])?;
        run(&mut work, &programs.0[7], at, 0, share(samples), grainy.size);
        work.send()
    }

    /// Takes over what a picture at rest knows now, for those that follow. To be asked as long as the tracer still has it.
    pub(crate) fn keep(
        &mut self,
        programs: &Programs,
        turns: &mut Turns,
        load: &mut Load,
        grainy: &Grainy,
        samples: f32,
    ) -> Result<()> {
        if self.keeps || samples < KEEPS || self.now.size != grainy.size {
            return Ok(());
        }
        let calms = self.told(grainy, samples)?;
        let mut work = begun_beside(turns, load)?;
        work.part("calm");
        let at = work.put(&[calms])?;
        run(&mut work, &programs.0[8], at, 0, 0.0, grainy.size);
        work.send()?;
        self.keeps = true;
        Ok(())
    }
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Told {
    calms: u64,
    step: u32,
    share: f32,
}

fn run(work: &mut Work, program: &Compute, calms: u64, step: u32, share: f32, size: [u32; 2]) {
    let [w, h] = size.map(|s| s.div_ceil(8));
    work.compute(program, &Told { calms, step, share }, [w, h, 1]);
}
