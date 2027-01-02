// SPDX-License-Identifier: GPL-3.0-or-later
//! What a compositor gets beside a picture: its light by what the first surface did with it, and whose surfaces a pixel shows.

use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{Buffer, Memory};

use crate::tracer::{Tracer, begun_beside, took};

/// Bytes of a pixel's `Kinds` in shaders/paths.slang.
pub(crate) const KINDS: u64 = 10 * 3 * 8;

/// The light of a pixel in parts that add up to all of it. Where there are two, the first came straight from what shines to the surface that
/// is seen, and the second over others. So with smoke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Kinds {
    /// Scattered by the surface that is seen first.
    pub scattered: [[f32; 3]; 2],
    /// Off it as from a mirror, sharp or not.
    pub shining: [[f32; 3]; 2],
    /// Through it.
    pub passed_on: [[f32; 3]; 2],
    /// Of what glows and is seen itself.
    pub glowing: [f32; 3],
    /// Of the sky, seen itself.
    pub around: [f32; 3],
    /// Scattered before any surface, by smoke or in something cloudy.
    pub in_air: [[f32; 3]; 2],
}

/// Whose surfaces the samples of a pixel met first, and how much of white light those give back. What they are cut out of counts as not there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Shows {
    /// Sums over all its samples.
    pub scattered: [f32; 3],
    pub shining: [f32; 3],
    pub passed_on: [f32; 3],
    pub samples: u32,
    /// Those that met something.
    pub hits: u32,
    /// The [`crate::Thing::id`] and its material.
    pub whose: [[u32; 2]; SHOWS_MOST],
    /// So many samples met it. 0: nothing more in this pixel.
    pub many: [u32; SHOWS_MOST],
}

pub const SHOWS_MOST: usize = 6;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Tells {
    engine: u64,
    all: u64,
    first: u32,
    sample: u32,
    samples: u32,
    spare: u32,
}

/// Pixels that are asked at once: their answers take 32 MB.
const AT_ONCE: u32 = 1 << 18;
/// Samples of each in one work, at most.
const SAMPLES_MOST: u32 = 64;

impl Tracer {
    /// Hands over what each pixel of a finished picture shows, some rows at a time, from the top down. `goes` is asked before each work and
    /// may end it: then this gives false.
    pub fn shows(&mut self, mut goes: impl FnMut() -> Result<bool>, mut each: impl FnMut(&[Shows])) -> Result<bool> {
        ensure!(self.is_finished(), "the picture is not finished");
        let first = self.first.clone();
        let tell = first.tell(&self.card, self.limits.own_walk)?;
        let [wide, high] = self.size().context("no picture was begun")?;
        let engine = self.engine.as_ref().context("no picture was begun")?.address();
        let many = self.samples_all.div_ceil(u64::from(wide) * u64::from(high)) as u32;
        let rows = (AT_ONCE / wide / 8 * 8).max(8);
        let bytes = |rows: u32| u64::from(rows) * u64::from(wide) * size_of::<Shows>() as u64;
        let all = Buffer::new(&self.card, bytes(rows), Memory::Card)?;
        let mut samples = 1;
        for from in (0..high).step_by(rows as usize) {
            let rows = rows.min(high - from);
            let mut sample = 0;
            while sample < many {
                if !goes()? {
                    return Ok(false);
                }
                let mut work = begun_beside(&mut self.turns, &mut self.load)?;
                if let Some(took) = took(work.times(), "tell") {
                    samples = match took / self.limits.work {
                        part if part < 0.3 => (samples * 2).min(SAMPLES_MOST),
                        part if part > 1.0 => (samples / 2).max(1),
                        _ => samples,
                    };
                }
                let tells = Tells {
                    engine,
                    all: all.address(),
                    first: from,
                    sample,
                    samples,
                    spare: 0,
                };
                work.part("tell");
                work.compute(tell, &tells, [wide.div_ceil(8), rows.div_ceil(8), 1]);
                work.send()?;
                sample += samples;
            }
            let to = Buffer::new(&self.card, bytes(rows), Memory::Read)?;
            let mut work = begun_beside(&mut self.turns, &mut self.load)?;
            work.copy(&all, 0, &to, 0, bytes(rows));
            work.send()?;
            self.turns.finish()?;
            each(&to.read::<Shows>());
        }
        Ok(true)
    }
}
