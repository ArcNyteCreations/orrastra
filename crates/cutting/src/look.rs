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
    before: u32,
    _gap: u32,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Told {
    view: u64,
    sum: u64,
    whose: u64,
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
    trace: Compute,
    show: Paint,
    fill: Paint,
    cover: Buffer,
    cells: Buffer,
    sum: Buffer,
    /// The steps each pixel's first rays hit, so a cut lights up without its light being worked out again.
    whose: Buffer,
    /// What `sum` holds rays of, and how many a pixel.
    of: Option<Shown>,
    rays: u32,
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
    /// Set to have each picture's work counted.
    pub counter: Option<Counter>,
}

/// Counts what the rays of a picture ask for, which is the same on every card.
pub struct Counter {
    count: Compute,
    zero: Buffer,
    counted: Buffer,
}

impl Counter {
    pub fn new(card: &Arc<Card>) -> Result<Counter> {
        Ok(Counter {
            count: Compute::new(card, orrastra_gpu::code!("view"), "count")?,
            zero: Buffer::of(card, &[0u32; 3])?,
            counted: Buffer::new(card, 12, Memory::Read)?,
        })
    }

    /// For each ray of the last picture: how often the part's value was worked out, and how many solids that took. Good
    /// once the card is done with it.
    pub fn read(&self) -> [f32; 2] {
        let counted: Vec<u32> = self.counted.read();
        [1, 2].map(|i| counted[i] as f32 / counted[0].max(1) as f32)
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
            trace: Compute::new(card, view, "trace")?,
            show: Paint::new(card, view, "whole", "show", how(false))?,
            fill: Paint::new(card, marks, "corner", "fill", how(true))?,
            cover: Buffer::of(card, &letters.cover)?,
            cells: Buffer::new(card, 4, Memory::Card)?,
            sum: Buffer::new(card, 4, Memory::Card)?,
            whose: Buffer::new(card, 4, Memory::Card)?,
            of: None,
            rays: 0,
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
            }
        }
        let [width, height] = canvas.size();
        let pixels = u64::from(width) * u64::from(height);
        let camera = Camera {
            size: [width as f32, height as f32],
            ..shown.camera
        };
        let same = self
            .of
            .as_ref()
            .is_some_and(|of| of.recipe == shown.recipe && of.camera == camera && self.sum.bytes() == 16 * pixels);
        let sorted = self.of.as_ref().is_some_and(|of| of.recipe == shown.recipe);
        let grid = shown.recipe.cells(CELLS).expect("the block is always there");
        let samples = (BUDGET / self.ray).clamp(1.0, RAYS.len() as f32) as u32;
        if !same {
            if self.finished() {
                self.steady = samples;
            } else if self.ray * self.steady as f32 > 1.5 * BUDGET {
                self.steady = self.steady.min(samples);
            }
            self.rays = 0;
            self.moved = Instant::now();
            if self.sum.bytes() != 16 * pixels {
                self.sum = Buffer::new(&self.card, 16 * pixels, Memory::Card)?;
                self.whose = Buffer::new(&self.card, 4 * pixels, Memory::Card)?;
            }
            if self.cells.bytes() < grid.many() * Cells::BYTES {
                self.cells = Buffer::new(&self.card, grid.many() * Cells::BYTES, Memory::Card)?;
            }
        }
        let samples = self.fixed.unwrap_or(if same { samples } else { self.steady });
        let [right, up, ahead] = camera.axes();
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
            before: self.rays,
            _gap: 0,
        };
        let told = Told {
            view: work.put(&[view])?,
            sum: self.sum.address(),
            whose: self.whose.address(),
            counted: self.counter.as_ref().map_or(0, |c| c.counted.address()),
        };
        if !sorted {
            work.part("sort");
            work.compute(&self.sort, &told, grid.count.map(|c| c.div_ceil(4)));
        }
        if !same || !self.finished() && (self.fixed.is_some() || !shown.held && self.moved.elapsed() >= self.rest) {
            work.part(RAYS[samples as usize - 1]);
            work.compute(&self.trace, &told, [width.div_ceil(8), height.div_ceil(8), 1]);
            self.rays += samples;
        }
        if let Some(c) = &self.counter {
            work.copy(&c.zero, 0, &c.counted, 0, 12);
            work.compute(&c.count, &told, [width.div_ceil(8), height.div_ceil(8), 1]);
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
