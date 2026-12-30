// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the part and the flat marks over it. Runs on the thread that draws.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_field::{Cells, Recipe, V3};
use orrastra_gpu::{Buffer, Card, Compute, Format, How, Image, Memory, Paint, Work};

use crate::camera::Camera;
use crate::marks::{Letters, Mark};

/// Everything one picture shows.
#[derive(Clone)]
pub struct Shown {
    pub recipe: Recipe,
    pub camera: Camera,
    /// Steps to light up: the chosen cut and the one under the pointer.
    pub lit: [Option<usize>; 2],
    pub marks: Vec<Mark>,
    /// A mouse button holds something: a pause is not a rest then.
    pub held: bool,
}

/// Cells along the part's longest side. More make rays quicker and sorting slower.
const CELLS: u32 = 96;
/// Rays for each pixel once nothing moves; then the picture is finished.
const FINISHED: u32 = 64;
/// What the rays of one picture may take of the card, in milliseconds.
const BUDGET: f32 = 4.0;
/// How long nothing may have moved before more rays are added. A slow drag has pauses of a few pictures, and edges that turn
/// finer in each and rough again after it would flicker.
const REST: Duration = Duration::from_millis(150);
/// Names for the time of 1 to 4 rays a pixel, so a time read back later says what it was for.
const RAYS: [&str; 4] = ["1 ray", "2 rays", "3 rays", "4 rays"];
/// The same for a picture that leaves some pixels as they were.
const SOME: [&str; 4] = ["1 ray in some", "2 rays in some", "3 rays in some", "4 rays in some"];

// Bits of `View::what`; view.slang says what they mean.
const AFRESH: u32 = 1;
const CHANGED: u32 = 2;
/// Pixels along the side of a tile: `TILE` in view.slang.
const TILE: u32 = 8;

/// `View` in view.slang.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct View {
    steps: u64,
    cells: u64,
    low: V3,
    size: f32,
    count: [u32; 3],
    many: u32,
    eye: V3,
    cone: f32,
    right: V3,
    width: u32,
    up: V3,
    height: u32,
    ahead: V3,
    samples: u32,
    lit: [i32; 2],
    changed_low: V3,
    what: u32,
    changed_high: V3,
    enough: u32,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Told {
    view: u64,
    sum: u64,
    whose: u64,
    seen: u64,
    clear: u64,
    counted: u64,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct MarksTold {
    marks: u64,
    cover: u64,
    size: [f32; 2],
}

pub struct Look {
    card: Arc<Card>,
    sort: Compute,
    clear_tiles: Compute,
    trace: Compute,
    /// The four steps of a quicker picture with one ray a pixel, for while things move, and the pixels one group of each does
    /// along a side.
    quick: [(&'static str, Compute, u32); 4],
    show: Paint,
    fill: Paint,
    cover: Buffer,
    cells: Buffer,
    sum: Buffer,
    /// The steps each pixel's first rays hit, so a cut lights up without its light being worked out again.
    whose: Buffer,
    /// How near and far each pixel's rays went, to tell which pixels a change touches.
    seen: Buffer,
    /// How far the rays of each tile surely meet nothing.
    clear: Buffer,
    /// What `sum` holds rays of, and how many each pixel has at least.
    of: Option<Shown>,
    rays: u32,
    /// Every pixel has the same number.
    even: bool,
    /// Rays for each pixel while things move. With another number fine edges look a little different, so it grows only
    /// after a rest, and falls at once only when pictures take clearly too long.
    steady: u32,
    /// When something last moved.
    moved: Instant,
    /// How long it must be still before more rays are added.
    pub rest: Duration,
    /// Milliseconds the card takes for one ray in every pixel, from the last pictures.
    ray: f32,
    /// Set to always send this many rays, whatever they take.
    pub fixed: Option<u32>,
    /// Set to have the work of each quick picture counted.
    pub counter: Option<Counter>,
}

/// Counts what the rays of a picture ask for, which is the same on every card.
pub struct Counter {
    /// Finding how far tiles are clear, and the first three steps of a quick picture. The last one asks nothing.
    count: [Compute; 4],
    zero: Buffer,
    counted: Buffer,
}

impl Counter {
    pub fn new(card: &Arc<Card>) -> Result<Counter> {
        let program = |name| Compute::new(card, orrastra_gpu::code!("view"), name);
        Ok(Counter {
            count: [
                program("count_tiles")?,
                program("count_spots")?,
                program("count_leaders")?,
                program("count_others")?,
            ],
            zero: Buffer::of(card, &[0u32; 2])?,
            counted: Buffer::new(card, 8, Memory::Read)?,
        })
    }

    /// For the last picture: how often the part's value was worked out, and how many solids that took. Good once the card is
    /// done with it.
    pub fn read(&self) -> [u32; 2] {
        let counted: Vec<u32> = self.counted.read();
        [counted[0], counted[1]]
    }
}

impl Look {
    pub fn new(card: &Arc<Card>, letters: &Letters) -> Result<Look> {
        let view = orrastra_gpu::code!("view");
        let marks = orrastra_gpu::code!("marks");
        let how = |over| How {
            into: Format::Color,
            over,
            sorts: false,
        };
        Ok(Look {
            card: card.clone(),
            sort: Compute::new(card, view, "sort")?,
            clear_tiles: Compute::new(card, view, "clear_tiles")?,
            trace: Compute::new(card, view, "trace")?,
            quick: [
                ("spots", Compute::new(card, view, "spots")?, 8),
                ("leaders", Compute::new(card, view, "leaders")?, 16),
                ("others", Compute::new(card, view, "others")?, 8),
                ("lights", Compute::new(card, view, "lights")?, 16),
            ],
            show: Paint::new(card, view, "whole", "show", how(false))?,
            fill: Paint::new(card, marks, "corner", "fill", how(true))?,
            cover: Buffer::of(card, &letters.cover)?,
            cells: Buffer::new(card, 4, Memory::Card)?,
            sum: Buffer::new(card, 4, Memory::Card)?,
            whose: Buffer::new(card, 4, Memory::Card)?,
            seen: Buffer::new(card, 4, Memory::Card)?,
            clear: Buffer::new(card, 4, Memory::Card)?,
            of: None,
            rays: 0,
            even: true,
            steady: 1,
            moved: Instant::now(),
            rest: REST,
            ray: f32::MAX,
            fixed: None,
            counter: None,
        })
    }

    /// Rays each pixel has so far.
    pub fn rays(&self) -> u32 {
        self.rays
    }

    /// True once more rays would not change the picture.
    pub fn finished(&self) -> bool {
        self.rays >= FINISHED
    }

    pub fn draw(&mut self, work: &mut Work, canvas: &Image, shown: &Shown) -> Result<()> {
        for &(name, took) in work.times() {
            if let Some(i) = RAYS.iter().position(|r| *r == name) {
                self.ray = took / (i + 1) as f32;
            } else if let Some(i) = SOME.iter().position(|r| *r == name) {
                // all pixels would take at least that; what an earlier picture took counts a little less each time
                self.ray = (0.9 * self.ray).max(took / (i + 1) as f32);
            }
        }
        let [width, height] = canvas.size();
        let pixels = u64::from(width) * u64::from(height);
        let camera = Camera {
            size: [width as f32, height as f32],
            ..shown.camera
        };
        let sorted = self.of.as_ref().is_some_and(|of| of.recipe == shown.recipe);
        // the last picture, if it was seen from the same place: what the change doesn't touch stays as it is
        let last = self
            .of
            .as_ref()
            .filter(|of| of.camera == camera && self.sum.bytes() == 16 * pixels);
        let changed = last.and_then(|of| shown.recipe.changed(&of.recipe));
        // when the recipe is another one and nothing says where, all of it is drawn again
        let last = last.filter(|_| sorted || changed.is_some());
        let (afresh, same) = (last.is_none(), last.is_some() && sorted);
        let grid = shown.recipe.cells(CELLS).expect("the block is always there");
        let samples = (BUDGET / self.ray).clamp(1.0, RAYS.len() as f32) as u32;
        if !same {
            if self.finished() {
                self.steady = samples;
            } else if self.ray * self.steady as f32 > 1.5 * BUDGET {
                self.steady = self.steady.min(samples);
            }
            self.moved = Instant::now();
            if self.sum.bytes() != 16 * pixels {
                self.sum = Buffer::new(&self.card, 16 * pixels, Memory::Card)?;
                self.whose = Buffer::new(&self.card, 4 * pixels, Memory::Card)?;
                self.seen = Buffer::new(&self.card, 8 * pixels, Memory::Card)?;
                let tiles = width.div_ceil(TILE) * height.div_ceil(TILE);
                self.clear = Buffer::new(&self.card, 4 * u64::from(tiles), Memory::Card)?;
            }
            if self.cells.bytes() < grid.many() * Cells::BYTES {
                self.cells = Buffer::new(&self.card, grid.many() * Cells::BYTES, Memory::Card)?;
            }
        }
        let samples = self.fixed.unwrap_or(if same { samples } else { self.steady });
        let [right, up, ahead] = camera.axes();
        let what = match (afresh, same) {
            (true, _) => AFRESH,
            (_, true) => 0,
            _ => CHANGED,
        };
        let (low, high) = changed.unwrap_or_default();
        // as wide as a pixel at its far side
        let wide = camera.pixel(1.0)
            * (0..3)
                .map(|i| (low[i] - camera.eye()[i]).abs().max((high[i] - camera.eye()[i]).abs()))
                .sum::<f32>();
        let view = View {
            steps: work.put(&shown.recipe.packed()?)?,
            cells: self.cells.address(),
            low: grid.low,
            size: grid.size,
            count: grid.count,
            many: shown.recipe.steps.len() as u32,
            eye: camera.eye(),
            cone: camera.pixel(1.0),
            right,
            width,
            up,
            height,
            ahead,
            samples,
            lit: shown.lit.map(|s| s.map_or(-1, |s| s as i32)),
            changed_low: low.map(|v| v - wide),
            what,
            changed_high: high.map(|v| v + wide),
            enough: FINISHED,
        };
        let told = Told {
            view: work.put(&[view])?,
            sum: self.sum.address(),
            whose: self.whose.address(),
            seen: self.seen.address(),
            clear: self.clear.address(),
            counted: self.counter.as_ref().map_or(0, |c| c.counted.address()),
        };
        if !sorted {
            work.part("sort");
            work.compute(&self.sort, &told, grid.count.map(|c| c.div_ceil(4)));
        }
        if let Some(c) = &self.counter {
            work.copy(&c.zero, 0, &c.counted, 0, 8);
        }
        let groups = |side: u32| [width.div_ceil(side), height.div_ceil(side), 1];
        if !same {
            work.part("tiles");
            let program = self.counter.as_ref().map_or(&self.clear_tiles, |c| &c.count[0]);
            work.compute(program, &told, groups(TILE * 8));
        }
        if !same || !self.finished() && (self.fixed.is_some() || !shown.held && self.moved.elapsed() >= self.rest) {
            self.even = afresh || same && self.even;
            if !same && samples == 1 {
                for (i, (name, program, side)) in self.quick.iter().enumerate() {
                    work.part(name);
                    let counts = self.counter.as_ref().and_then(|c| c.count.get(i + 1));
                    work.compute(counts.unwrap_or(program), &told, groups(*side));
                }
            } else {
                work.part((if self.even { RAYS } else { SOME })[samples as usize - 1]);
                work.compute(&self.trace, &told, groups(8));
            }
            self.rays = match (afresh, same) {
                (true, _) => samples,
                (_, true) => self.rays + samples,
                _ => self.rays.min(samples),
            };
        }
        work.part("paint");
        let marks = MarksTold {
            marks: work.put(&shown.marks)?,
            cover: self.cover.address(),
            size: camera.size,
        };
        work.paint(canvas, None, None, |p| {
            p.draw(&self.show, &told, 3, 1);
            if !shown.marks.is_empty() {
                p.draw(&self.fill, &marks, 6, shown.marks.len() as u32);
            }
        });
        if !same {
            self.of = Some(Shown {
                camera,
                marks: vec![],
                ..shown.clone()
            });
        }
        Ok(())
    }
}
