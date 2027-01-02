// SPDX-License-Identifier: GPL-3.0-or-later
//! Takes the grain out of a picture, on the graphics card, with the network of Open Image Denoise. Any card does it: the network runs in
//! programs of our own. Knows no renderer: whoever has a picture writes its pixels as `render/shaders/grainy.slang` says.
//!
//! A network guesses, and would blur a fine scratch that the plain mean of all samples shows well. So it only has a say where there is
//! grain to be seen: the cleaner a pixel is, the more of its plain mean stays, until nothing else is left.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
pub use half::f16;
use orrastra_gpu::{Buffer, Card, Code, Compute, Memory, Turns, Work};

mod network;
mod steady;

use network::{BLOCK, From, Network};
pub use steady::{Borrows, Other, Steady};

const CODE: Code = orrastra_gpu::code!("denoise");

/// A pixel that comes in, as render/shaders/grainy.slang has it.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Grainy {
    pub light: [f32; 3],
    /// How much brighter the mean of half of the samples is.
    pub off: f32,
    /// Which way the surface faces: the mean of ways of length 1, or of 0 where nothing is.
    pub facing: [f16; 3],
    /// How much of white light it gives back.
    pub color: [f16; 3],
}

/// A pixel that comes out.
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Cleaned {
    pub light: [f32; 3],
    /// How much brighter its light could be and the grain it had still be the reason. 0 where there was none to be seen.
    pub loose: f16,
    /// As it came in.
    pub color: [f16; 3],
}

/// Bytes of a pixel that comes in, and of one that comes out.
const GRAINY: u64 = size_of::<Grainy>() as u64;
const CLEANED: u64 = size_of::<Cleaned>() as u64;

/// The network halves the picture four times.
const STEP: u32 = 16;
/// What comes out at a pixel depends on what is nearer than this, 87 pixels. So tiles that share twice as much give the same as one tile.
const AROUND: u32 = 96;
/// Sides of a tile, whichever is the first to fit.
const SIDES: [u32; 6] = [2048, 1536, 1024, 768, 512, 384];
/// Pixels that one group of a program works out, each way.
const GROUP: u32 = 8;

/// How long a work may take, in milliseconds: others need the card too.
const WORK: f32 = 4.0;
/// Multiplications in the first work, and in each where the card has no clock.
const FIRST: u64 = 50_000_000;
/// What a pixel costs on its way in or out, in multiplications of the network. A guess.
const PASS: u64 = 2000;
/// Works that wait for the card or run there.
const IN_LINE: usize = 3;
/// Bytes that come to main memory in one work.
const STRIP: u64 = 16 << 20;

/// Takes the grain out of pictures. It keeps its programs and its weights, and has nothing else of the card between two pictures.
pub struct Denoiser {
    card: Arc<Card>,
    turns: Turns,
    programs: Programs,
    network: Network,
    weights: Buffer,
    add: Buffer,
    side: u32,
    load: Load,
}

/// What a picture cost the card, in milliseconds. The last works of a small picture are missing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Load {
    pub works: u32,
    pub took: f32,
    pub longest: f32,
}

impl Load {
    fn count(&mut self, work: &Work) -> f32 {
        let time = work.times().iter().map(|t| t.1).sum();
        if time > 0.0 {
            self.works += 1;
            self.took += time;
            self.longest = self.longest.max(time);
        }
        time
    }
}

struct Programs {
    measure: [Compute; 3],
    enter: Compute,
    convolve: Compute,
    leave: Compute,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Measures {
    grainy: u64,
    lights: u64,
    rows: u64,
    scale: u64,
    size: [u32; 2],
    squares: [u32; 2],
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Passes {
    grainy: u64,
    scale: u64,
    known: u64,
    made: u64,
    into: u64,
    size: [u32; 2],
    from: [u32; 2],
    tile: [u32; 2],
    first: [u32; 2],
    end: [u32; 2],
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Convolves {
    weights: u64,
    add: u64,
    one: u64,
    other: u64,
    into: u64,
    size: [u32; 2],
    one_blocks: u32,
    other_blocks: u32,
    into_blocks: u32,
    how: u32,
    first: [u32; 2],
}

const GROWS: u32 = 1;
const SHRINKS: u32 = 2;

/// A part of the picture that goes through the network at once.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tile {
    from: [u32; 2],
    size: [u32; 2],
    /// What is taken of it, in the picture.
    first: [u32; 2],
    end: [u32; 2],
}

/// Tiles of at most this side, which share enough that nobody can tell where they meet.
fn tiles(size: [u32; 2], side: u32) -> Vec<Tile> {
    let along = |long: u32| -> Vec<[u32; 4]> {
        let full = long.next_multiple_of(STEP);
        if full <= side {
            return vec![[0, full, 0, long]];
        }
        let step = side - 2 * AROUND;
        let many = (full - 2 * AROUND).div_ceil(step);
        let from = |i: u32| (i * step).min(full - side);
        (0..many)
            .map(|i| {
                let first = if i == 0 { 0 } else { from(i - 1) + side - AROUND };
                let end = if i + 1 == many { long } else { from(i) + side - AROUND };
                [from(i), side, first, end]
            })
            .collect()
    };
    let across = along(size[0]);
    let down = along(size[1]);
    let all = down.iter().flat_map(|y| across.iter().map(move |x| [x, y]));
    all.map(|both| {
        let of = |k: usize| both.map(|b| b[k]);
        Tile {
            from: of(0),
            size: of(1),
            first: of(2),
            end: of(3),
        }
    })
    .collect()
}

/// Where each grid of numbers lies, in bytes for each pixel of a tile times 256, so that all sizes come out whole. The last is what goes
/// into the network. And how much all of them take.
fn places(network: &Network) -> (Vec<u64>, u64) {
    let last = network.all.len();
    // the grids with their size, and from when to when somebody needs them
    let mut grids: Vec<(u64, [usize; 2])> = network
        .all
        .iter()
        .enumerate()
        .map(|(i, c)| ((c.blocks * BLOCK * 2 * 256 / (c.smaller * c.smaller)) as u64, [i, i]))
        .collect();
    grids.push(((BLOCK * 2 * 256) as u64, [0, last])); // the strength of the grain in it is read at the very end
    grids[last - 1].1[1] = last;
    for (i, c) in network.all.iter().enumerate() {
        for from in c.from.iter().flatten() {
            if let From::Made(k) = from {
                grids[*k].1[1] = i;
            }
        }
    }
    let mut order: Vec<usize> = (0..grids.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(grids[*i].0));
    let mut places = vec![0; grids.len()];
    let mut done: Vec<usize> = vec![];
    for i in order {
        let (long, [from, to]) = grids[i];
        let mut beside: Vec<[u64; 2]> = done
            .iter()
            .filter(|k| grids[**k].1[0] <= to && from <= grids[**k].1[1])
            .map(|k| [places[*k], places[*k] + grids[*k].0])
            .collect();
        beside.sort_unstable();
        for [begin, end] in beside {
            if begin >= places[i] + long {
                break;
            }
            places[i] = places[i].max(end);
        }
        done.push(i);
    }
    let all = (0..grids.len()).map(|i| places[i] + grids[i].0).max();
    (places, all.unwrap_or(0))
}

/// One program over some pixels, and what it costs.
enum Step {
    Measure(usize, Measures, [u32; 3]),
    Enter(Passes),
    Convolve(Convolves, [u32; 3]),
    Leave(Passes),
}

/// Hands the card works that are short, as long as the steps are.
struct Line<'a> {
    turns: &'a mut Turns,
    /// What those cost that the card may still be busy with.
    sent: VecDeque<u64>,
    most: u64,
    load: &'a mut Load,
}

impl Line<'_> {
    fn begin(&mut self) -> Result<Work<'_>> {
        let work = begun(self.turns)?;
        let time = self.load.count(&work);
        if self.sent.len() == IN_LINE {
            let cost = self.sent.pop_front().expect("just counted");
            if time > 0.0 && cost > 0 {
                let fits = (cost as f32 * WORK / time.max(1e-3)) as u64;
                self.most = fits.clamp(FIRST / 50, self.most.min(cost).max(FIRST / 50) * 4);
            }
        }
        Ok(work)
    }
}

impl Denoiser {
    pub fn new(card: &Arc<Card>) -> Result<Denoiser> {
        let network = Network::read()?;
        let make = |name| Compute::new(card, CODE, name);
        let programs = Programs {
            measure: [make("measure_squares")?, make("measure_rows")?, make("measure_all")?],
            enter: make("enter")?,
            convolve: make("convolve")?,
            leave: make("leave")?,
        };
        let mut turns = Turns::of(card, IN_LINE)?;
        let mut bring = |bytes: &[u8]| -> Result<Buffer> {
            let from = Buffer::of(card, bytes)?;
            let to = Buffer::new(card, from.bytes(), Memory::Card)?;
            let mut work = begun(&mut turns)?;
            work.copy(&from, 0, &to, 0, from.bytes());
            work.send()?;
            Ok(to)
        };
        Ok(Denoiser {
            weights: bring(bytemuck::cast_slice(
                &network.weights.iter().map(|w| w.to_bits()).collect::<Vec<u16>>(),
            ))?,
            add: bring(bytemuck::cast_slice(&network.add))?,
            card: card.clone(),
            turns,
            programs,
            network,
            side: SIDES[0],
            load: Load::default(),
        })
    }

    /// Never takes tiles larger than this, for tests and small cards. None of it changes the picture.
    pub fn tiles_of(&mut self, side: u32) {
        self.side = side;
    }

    /// Of the last picture.
    pub fn load(&self) -> Load {
        self.load
    }

    /// Each pixel of `grainy` without its grain, row by row. `goes` hears before each work how far it is, from 0 to 1, and may
    /// end it: then there is none.
    pub fn clean(
        &mut self,
        grainy: &Buffer,
        size: [u32; 2],
        mut goes: impl FnMut(f32) -> Result<bool>,
    ) -> Result<Option<Vec<Cleaned>>> {
        let pixels = u64::from(size[0]) * u64::from(size[1]);
        ensure!(
            pixels > 0 && grainy.bytes() >= pixels * GRAINY,
            "there is no such picture"
        );
        self.load = Load::default();
        let (places, each) = places(&self.network);
        let into = Buffer::new(&self.card, pixels * CLEANED, Memory::Card)?;
        let (tiles, grids) = self.room(size, each)?;
        let squares = size.map(|s| s.div_ceil(16));
        let many = u64::from(squares[0]) * u64::from(squares[1]);
        let measured = Buffer::new(&self.card, 8 + 8 * u64::from(squares[1]) + 4 * many, Memory::Card)?;
        let scale = measured.address();
        let rows = scale + 8;
        let measures = Measures {
            grainy: grainy.address(),
            lights: rows + 8 * u64::from(squares[1]),
            rows,
            scale,
            size,
            squares,
        };
        let mut steps = VecDeque::from([
            Step::Measure(0, measures, [squares[0].div_ceil(8), squares[1].div_ceil(8), 1]),
            Step::Measure(1, measures, [squares[1].div_ceil(8), 1, 1]),
            Step::Measure(2, measures, [1; 3]),
        ]);
        for tile in &tiles {
            let area = u64::from(tile.size[0]) * u64::from(tile.size[1]);
            let at = |i: usize| grids.address() + places[i] * area / 256;
            let passes = Passes {
                grainy: grainy.address(),
                scale,
                known: at(self.network.all.len()),
                made: at(self.network.all.len() - 1),
                into: into.address(),
                size,
                from: tile.from,
                tile: tile.size,
                first: tile.from,
                end: [0, 1].map(|k| tile.from[k] + tile.size[k]),
            };
            steps.push_back(Step::Enter(passes));
            for (i, c) in self.network.all.iter().enumerate() {
                let from = |k: usize| match c.from[k] {
                    None => 0,
                    Some(From::Known) => at(self.network.all.len()),
                    Some(From::Made(i)) => at(i),
                };
                let size = tile.size.map(|s| s / c.over as u32);
                let convolves = Convolves {
                    weights: self.weights.address() + 2 * c.weights as u64,
                    add: self.add.address() + 4 * c.add as u64,
                    one: from(0),
                    other: from(1),
                    into: at(i),
                    size,
                    one_blocks: c.from_blocks[0] as u32,
                    other_blocks: c.from_blocks[1] as u32,
                    into_blocks: c.blocks as u32,
                    how: if c.grows { GROWS } else { 0 } | if c.shrinks { SHRINKS } else { 0 },
                    first: [0; 2],
                };
                let groups = size.map(|s| s.div_ceil(GROUP));
                steps.push_back(Step::Convolve(convolves, [groups[0], groups[1], c.blocks as u32]));
            }
            let (first, end) = (tile.first, tile.end);
            steps.push_back(Step::Leave(Passes { first, end, ..passes }));
        }
        if !self.run(steps, &mut goes)? {
            return Ok(None);
        }
        self.bring_down(&into, &mut goes)
    }

    /// Tiles as large as the card has room for, and room for the numbers of one.
    fn room(&self, size: [u32; 2], each: u64) -> Result<(Vec<Tile>, Buffer)> {
        let sides = SIDES.iter().copied().filter(|s| *s < self.side);
        let sides: Vec<u32> = std::iter::once(self.side).chain(sides).collect();
        let free = self.card.memory_free();
        for side in &sides {
            let tiles = tiles(size, *side);
            let area = u64::from(tiles[0].size[0]) * u64::from(tiles[0].size[1]);
            let bytes = area * each / 256;
            let last = Some(side) == sides.last();
            if bytes > free / 2 && !last {
                continue; // whoever else is on the card needs some too
            }
            match Buffer::new(&self.card, bytes, Memory::Card) {
                Err(e) if last || self.card.is_lost() => return Err(e),
                Err(_) => {}
                Ok(grids) => return Ok((tiles, grids)),
            }
        }
        unreachable!("the last one came back with an answer")
    }

    /// One step after the other, cut into works that are short.
    fn run(&mut self, steps: VecDeque<Step>, goes: &mut dyn FnMut(f32) -> Result<bool>) -> Result<bool> {
        let across = |p: &Passes| p.end[0] - p.first[0];
        // what one piece of a step costs: a row of groups, of one block for a convolution. And how many it has
        let pieces = |step: &Step| match step {
            Step::Measure(_, m, _) => (u64::from(m.size[0]) * u64::from(m.size[1]) * PASS / 20, 1),
            Step::Enter(p) | Step::Leave(p) => (
                u64::from(across(p)) * u64::from(GROUP) * PASS,
                (p.end[1] - p.first[1]).div_ceil(GROUP),
            ),
            Step::Convolve(c, [x, y, blocks]) => {
                let each = (9 * BLOCK * BLOCK) as u64 * u64::from(c.one_blocks + c.other_blocks);
                (each * u64::from(x * GROUP * GROUP), y * blocks)
            }
        };
        let all: u64 = steps.iter().map(|s| pieces(s).0 * u64::from(pieces(s).1)).sum();
        let mut done = 0;
        let mut line = Line {
            turns: &mut self.turns,
            sent: VecDeque::new(),
            most: FIRST,
            load: &mut self.load,
        };
        line.turns.finish()?;
        let (mut steps, mut from) = (steps, 0);
        while !steps.is_empty() {
            if !goes(done as f32 / all as f32)? {
                line.turns.finish()?;
                return Ok(false);
            }
            let (most, mut cost) = (line.most, 0);
            let programs = &self.programs;
            let mut work = line.begin()?;
            work.part("denoise");
            while let Some(step) = steps.front() {
                let (each, many) = pieces(step);
                let fit = most.saturating_sub(cost) / each.max(1);
                if fit == 0 && cost > 0 {
                    break;
                }
                let mut now = (fit.max(1)).min(u64::from(many - from)) as u32;
                match step {
                    Step::Measure(i, told, groups) => work.compute(&programs.measure[*i], told, *groups),
                    Step::Enter(p) | Step::Leave(p) => {
                        let first = [p.first[0], p.first[1] + from * GROUP];
                        let end = [p.end[0], (first[1] + now * GROUP).min(p.end[1])];
                        let program = match step {
                            Step::Enter(_) => &programs.enter,
                            _ => &programs.leave,
                        };
                        work.compute(
                            program,
                            &Passes { first, end, ..*p },
                            [across(p).div_ceil(GROUP), now, 1],
                        );
                    }
                    Step::Convolve(c, [x, y, _]) => {
                        // the rest of a block, or as many whole ones as fit
                        let (row, block) = (from % y, from / y);
                        let (rows, blocks) = match row {
                            0 if now >= *y => (*y, now / y),
                            _ => (now.min(y - row), 1),
                        };
                        now = rows * blocks;
                        work.compute(
                            &programs.convolve,
                            &Convolves {
                                first: [row, block],
                                ..*c
                            },
                            [*x, rows, blocks],
                        );
                    }
                }
                cost += each * u64::from(now);
                from += now;
                if from == many {
                    steps.pop_front();
                    from = 0;
                }
            }
            work.part("end");
            work.send()?;
            line.sent.push_back(cost);
            done += cost;
        }
        Ok(true)
    }

    /// What is in a buffer, strip by strip. None when `goes` ends it.
    pub fn bring_down<T: Pod>(
        &mut self,
        from: &Buffer,
        goes: &mut dyn FnMut(f32) -> Result<bool>,
    ) -> Result<Option<Vec<T>>> {
        bring_down(&self.card, &mut self.turns, &mut self.load, from, goes)
    }
}

fn begun(turns: &mut Turns) -> Result<Work<'_>> {
    turns.begin(Duration::MAX)?.context("the graphics card did not finish")
}

fn bring_down<T: Pod>(
    card: &Arc<Card>,
    turns: &mut Turns,
    load: &mut Load,
    from: &Buffer,
    goes: &mut dyn FnMut(f32) -> Result<bool>,
) -> Result<Option<Vec<T>>> {
    let each = size_of::<T>() as u64;
    let mut all = Vec::with_capacity((from.bytes() / each) as usize);
    let strip = STRIP / each * each;
    let mut at = 0;
    while at < from.bytes() {
        if !goes(1.0)? {
            return Ok(None);
        }
        let bytes = strip.min(from.bytes() - at);
        let to = Buffer::new(card, bytes, Memory::Read)?;
        let mut work = begun(turns)?;
        load.count(&work);
        work.copy(from, at, &to, 0, bytes);
        work.send()?;
        turns.finish()?;
        all.extend(to.read::<T>());
        at += bytes;
    }
    Ok(Some(all))
}
