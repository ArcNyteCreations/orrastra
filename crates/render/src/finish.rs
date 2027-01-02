// SPDX-License-Identifier: GPL-3.0-or-later
//! Finishing a picture in parts: with a [`Finish`] it goes in rounds, and each round gives more samples only to the tiles of 8 by 8 pixels that
//! are not clean yet. Whether one is clean is settled between two rounds, when all samples of the last are in. So it never depends on how the
//! works were cut, and a picture that was broken off goes on to the same bits.

use std::ops::Range;
use std::sync::Arc;

use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use orrastra_gpu::{Buffer, Card, Compute, Memory, Turns};

use crate::paths::{FinishOnCard, SUMS};
use crate::placed::{put, sent};
use crate::programs::QUEUES;
use crate::tracer::{Tracer, begun_beside};

/// Pixels along a side of a tile: the squares of `pixel_at` in shaders/engine.slang.
const SIDE: u32 = 8;
/// Of each tile, for the lamps it has not found: `HEAPS` in there.
const MISSED: u64 = 64 * 4;
/// `first` of a tile that is not in the round.
const NONE: u32 = u32::MAX;

/// When a part of a picture has had enough samples.
#[derive(Clone)]
pub struct Finish {
    /// How far a tile may be from the picture that endless samples give, as the screen shows it, where white is 1.
    pub limit: f32,
    /// Samples that every pixel gets before that is looked at. 0: as many as the limit asks for.
    pub least: u32,
    /// The picture may be made so many stops brighter or darker later, and is clean then too.
    pub room: f32,
    pub curve: Arc<Curve>,
}

impl Finish {
    /// As Cycles has it: a sharper look needs more to go by.
    fn least(&self) -> u32 {
        match self.least {
            0 => (16.0 / self.limit.clamp(1e-4, 1.0).powf(0.3)).ceil() as u32,
            least => least,
        }
        .max(4)
    }

    /// Where a tile counts as clean. Its own samples only guess how far it is, and those that guess too low would be the ones that stop.
    fn aim(&self) -> f32 {
        0.8 * self.limit
    }
}

/// What a screen shows of gray light, from 0 to 1, for the card to look up.
#[derive(Debug, PartialEq)]
pub struct Curve(Vec<f32>);

impl Curve {
    /// The same numbers as in shaders/queues.slang.
    const FIRST_STOP: f32 = -14.0;
    const STEPS: u32 = 8;
    const STOPS: u32 = 24;

    pub fn of(shown: impl Fn(f32) -> f32) -> Curve {
        let at = |i: u32| (Curve::FIRST_STOP + i as f32 / Curve::STEPS as f32).exp2();
        Curve((0..=Curve::STOPS * Curve::STEPS).map(|i| shown(at(i))).collect())
    }
}

/// How much grain a picture has, as the screen shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Noise {
    /// Over the whole picture, and of its worst tile.
    pub whole: f32,
    pub worst: f32,
    /// As `whole`, of each of its [`Noise::PARTS`] alone.
    pub parts: [f32; 2],
    /// The share of its tiles that are under the limit, and of those that only wait for a lamp they never found. 0 without a limit.
    pub clean: f32,
    pub hidden: f32,
}

impl Noise {
    pub const PARTS: [&str; 2] = ["light straight from lamps and sky", "light over other surfaces"];
}

/// What shaders/queues.slang says of a tile.
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Judged {
    off: f32,
    hidden: f32,
    parts: [f32; SUMS],
    samples: u32,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Judges {
    engine: u64,
    into: u64,
    curve: u64,
    room: f32,
    spare: u32,
}

/// The order in which the samples of a picture are begun: in each round so many of each pixel that is in it, one sample of all after the other.
pub(crate) struct Rounds {
    finish: Option<Finish>,
    size: [u32; 2],
    /// Samples a pixel gets at most.
    most: u32,
    /// This round brings its pixels from so many to so many.
    from: u32,
    to: u32,
    /// Samples of pixels begun before it.
    before: u64,
    /// In it.
    pixels: u64,
    /// Where tiles lie that are side by side in it: the place in the round, and the turn of the pixel there.
    runs: Vec<[u32; 2]>,
    tiles: Vec<Tile>,
    /// No round comes after this one.
    last: bool,
    /// Samples of pixels that all rounds are likely to come to.
    likely: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Tile {
    until: u32,
    clean: bool,
}

/// What [`Rounds`] write down of themselves, before a number for each tile: its samples, and the highest bit when it is clean.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Head {
    from: u32,
    to: u32,
    last: u32,
    spare: u32,
    before: u64,
    likely: u64,
}
const CLEAN: u32 = 1 << 31;

pub(crate) fn tiles_of(size: [u32; 2]) -> [u32; 2] {
    size.map(|s| s.div_ceil(SIDE))
}

impl Rounds {
    pub fn new(finish: Option<Finish>, size: [u32; 2], most: u32) -> Rounds {
        let pixels = u64::from(size[0]) * u64::from(size[1]);
        let to = finish
            .as_ref()
            .map_or(most, |f| f.least().next_multiple_of(2).min(most));
        let many = finish.as_ref().map_or(0, |_| tiles_of(size).iter().product::<u32>());
        Rounds {
            size,
            most,
            from: 0,
            to,
            before: 0,
            pixels,
            runs: vec![[0, 0]],
            tiles: vec![
                Tile {
                    until: to,
                    clean: false
                };
                many as usize
            ],
            last: to == most,
            likely: pixels * u64::from(most),
            finish,
        }
    }

    /// Where the samples of this round end.
    pub fn end(&self) -> u64 {
        self.before + self.pixels * u64::from(self.to - self.from)
    }

    pub fn is_last(&self) -> bool {
        self.last
    }

    pub fn likely(&self) -> u64 {
        self.likely.max(self.end())
    }

    /// Samples of the pixels that have the most.
    pub fn deepest(&self) -> u32 {
        self.to
    }

    /// The pixels of a tile: the turn of the first, and how many.
    fn turns(&self, tile: usize) -> Range<u32> {
        let wide = tiles_of(self.size)[0];
        let at = [tile as u32 % wide, tile as u32 / wide].map(|t| t * SIDE);
        let [w, h] = [0, 1].map(|k| (self.size[k] - at[k]).min(SIDE));
        let first = at[1] * self.size[0] + at[0] * h;
        first..first + w * h
    }

    fn pixels_in(&self, tile: usize) -> u32 {
        self.turns(tile).len() as u32
    }

    /// How many pixels of this round come before that turn.
    fn rank(&self, turn: u64) -> u64 {
        let i = self.runs.partition_point(|[_, t]| u64::from(*t) <= turn);
        let Some(i) = i.checked_sub(1) else { return 0 };
        let [first, from] = self.runs[i].map(u64::from);
        let end = self.runs.get(i + 1).map_or(self.pixels, |[next, _]| u64::from(*next));
        (first + turn - from).min(end)
    }

    /// The band of eight rows in which the next path begins, when so many were begun.
    pub fn band(&self, begun: u64) -> u32 {
        if self.pixels == 0 {
            return 0;
        }
        let on = (begun - self.before) % self.pixels;
        let i = self.runs.partition_point(|[first, _]| u64::from(*first) <= on) - 1;
        let [first, turn] = self.runs[i].map(u64::from);
        ((turn + on - first) / (u64::from(SIDE) * u64::from(self.size[0]))) as u32
    }

    /// How far paths may begin when so many were begun and then `rows` rows were copied, from that band on and around.
    pub fn until(&self, begun: u64, rows: u32) -> u64 {
        if self.pixels == 0 {
            return begun;
        }
        let [wide, high] = self.size.map(u64::from);
        let first = u64::from(self.band(begun) * SIDE);
        let before = self.rank(first * wide);
        let end = first + u64::from(rows);
        let copied = if end <= high {
            self.rank(end * wide) - before
        } else {
            self.pixels - before + self.rank((end - high) * wide)
        };
        let on = (begun - self.before) % self.pixels;
        begun - (on - before) + copied
    }

    /// Settles by what the card says of each tile which of them go on, when all samples of this round are in.
    fn go_on(&mut self, judged: &[Judged]) {
        let finish = self.finish.as_ref().expect("only with a limit there is a second round");
        let limit = finish.aim();
        let wants = self.wanting(judged, limit);
        self.before = self.end();
        self.from = self.to;
        // Half as much again: few enough rounds for the card to stay busy, and no tile gets many more than it needs.
        let next = (self.to + (self.to / 2).max(2)).next_multiple_of(2);
        self.to = if next + next / 4 >= self.most { self.most } else { next };
        let mut likely = self.before;
        for i in 0..self.tiles.len() {
            if self.tiles[i].clean {
                continue;
            }
            if !wants[i] {
                self.tiles[i].clean = true;
                continue;
            }
            self.tiles[i].until = self.to;
            let off = judged[i].off.sqrt().max(judged[i].hidden.sqrt() * limit.sqrt()) / limit;
            let needs = (f64::from(self.from) * f64::from(off * off)) as u32;
            likely += u64::from(self.pixels_in(i)) * u64::from(needs.clamp(self.to, self.most) - self.from);
        }
        self.likely = likely;
        self.list();
        self.last = self.to == self.most || self.pixels == 0;
        if self.pixels == 0 {
            self.to = self.from;
        }
    }

    /// Lists the pixels of the tiles that aren't clean.
    fn list(&mut self) {
        (self.pixels, self.runs) = (0, vec![]);
        let mut end = None;
        for i in (0..self.tiles.len()).filter(|i| !self.tiles[*i].clean) {
            let turns = self.turns(i);
            if end != Some(turns.start) {
                self.runs.push([self.pixels as u32, turns.start]);
            }
            end = Some(turns.end);
            self.pixels += turns.len() as u64;
        }
        if self.pixels == 0 {
            self.runs = vec![[0, 0]];
        }
    }

    /// Which tiles are over the limit, or have one beside them that makes it likely that they are: a tile sees only its own few samples, and
    /// light that one of them found by luck may shine on both.
    fn wanting(&self, judged: &[Judged], limit: f32) -> Vec<bool> {
        let [wide, high] = tiles_of(self.size).map(|s| s as usize);
        let around = |i: usize| {
            let (x, y) = (i % wide, i / wide);
            let (mut all, mut many) = (0.0, 0.0);
            for y in y.saturating_sub(1)..(y + 2).min(high) {
                for x in x.saturating_sub(1)..(x + 2).min(wide) {
                    let pixels = self.pixels_in(y * wide + x) as f32;
                    all += pixels * judged[y * wide + x].off;
                    many += pixels;
                }
            }
            all / many
        };
        let over = |i: usize| judged[i].hidden > limit || judged[i].off.max(around(i)) > limit * limit;
        (0..judged.len()).map(over).collect()
    }

    fn noise(&self, judged: &[Judged]) -> Noise {
        let pixels = |i: usize| f64::from(self.pixels_in(i));
        let all: f64 = (0..judged.len()).map(pixels).sum();
        let mean = |of: &dyn Fn(&Judged) -> f32| {
            let sum: f64 = judged
                .iter()
                .enumerate()
                .map(|(i, j)| f64::from(of(j)) * pixels(i))
                .sum();
            (sum / all).sqrt() as f32
        };
        let mut noise = Noise {
            whole: mean(&|j| j.off),
            worst: judged.iter().map(|j| j.off).fold(0.0, f32::max).sqrt(),
            parts: std::array::from_fn(|k| mean(&|j| j.parts[k])),
            ..Noise::default()
        };
        if let Some(finish) = &self.finish {
            let open: Vec<Judged> = judged.iter().map(|j| Judged { hidden: 0.0, ..*j }).collect();
            let (wants, seen) = (self.wanting(judged, finish.aim()), self.wanting(&open, finish.aim()));
            let share =
                |is: &dyn Fn(usize) -> bool| (0..judged.len()).filter(|i| is(*i)).count() as f32 / judged.len() as f32;
            noise.clean = share(&|i| self.tiles[i].clean || !wants[i]);
            noise.hidden = share(&|i| !self.tiles[i].clean && wants[i] && !seen[i]);
        }
        noise
    }

    /// All that has to be known to go on from here. Empty without a limit.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        self.finish.as_ref()?;
        let head = Head {
            from: self.from,
            to: self.to,
            last: self.last.into(),
            spare: 0,
            before: self.before,
            likely: self.likely,
        };
        let mut all = bytemuck::bytes_of(&head).to_vec();
        for tile in &self.tiles {
            all.extend((tile.until | if tile.clean { CLEAN } else { 0 }).to_le_bytes());
        }
        Some(all)
    }

    /// Bytes of that, and of what each tile holds on the card, for a picture of this size.
    pub fn lengths(size: [u32; 2]) -> [u64; 2] {
        let many = tiles_of(size).iter().map(|t| u64::from(*t)).product::<u64>();
        [many * MISSED, size_of::<Head>() as u64 + 4 * many]
    }

    /// Goes on from where others were that wrote this down.
    pub fn goes_on_from(&mut self, all: &[u8]) {
        let (head, tiles) = all.split_at(size_of::<Head>());
        let head: Head = bytemuck::pod_read_unaligned(head);
        (self.from, self.to, self.last) = (head.from, head.to, head.last != 0);
        (self.before, self.likely) = (head.before, head.likely);
        for (tile, says) in self.tiles.iter_mut().zip(tiles.as_chunks().0) {
            let says = u32::from_le_bytes(*says);
            *tile = Tile {
                until: says & !CLEAN,
                clean: says & CLEAN != 0,
            };
        }
        self.list();
    }

    fn on_card(&self, there: &FinishThere) -> FinishOnCard {
        FinishOnCard {
            before: self.before,
            // the last round may have none, and the card divides by them
            pixels: self.pixels.max(1) as u32,
            from: self.from,
            runs_many: self.runs.len() as u32,
            tiles_wide: tiles_of(self.size)[0],
            tiles: there.tiles.address(),
            missed: there.missed.address(),
            runs: there.runs.address(),
        }
    }
}

/// What the card holds of the rounds.
pub(crate) struct FinishThere {
    told: Buffer,
    tiles: Buffer,
    runs: Buffer,
    pub missed: Buffer,
}

impl FinishThere {
    pub fn new(card: &Arc<Card>, turns: &mut Turns, rounds: &Rounds) -> Result<FinishThere> {
        let many = rounds.tiles.len() as u64;
        let there = FinishThere {
            told: Buffer::new(card, size_of::<FinishOnCard>() as u64, Memory::Card)?,
            tiles: Buffer::new(card, many * 8, Memory::Card)?,
            runs: Buffer::new(card, many * 8, Memory::Card)?,
            missed: Buffer::new(card, many * MISSED, Memory::Card)?,
        };
        there.tell(card, turns, rounds)?;
        Ok(there)
    }

    /// Says what the round is. None of the last may be under way.
    fn tell(&self, card: &Arc<Card>, turns: &mut Turns, rounds: &Rounds) -> Result<()> {
        let mut place = 0;
        let tiles = rounds.tiles.iter().enumerate().map(|(i, tile)| {
            let first = if tile.clean { NONE } else { place };
            if !tile.clean {
                place += rounds.pixels_in(i);
            }
            [tile.until, first]
        });
        let tiles: Vec<[u32; 2]> = tiles.collect();
        put(card, turns, bytemuck::cast_slice(&tiles), &self.tiles)?;
        put(card, turns, bytemuck::cast_slice(&rounds.runs), &self.runs)?;
        put(card, turns, bytemuck::bytes_of(&rounds.on_card(self)), &self.told)?;
        turns.send_kept() // the paths go to the card in another line
    }

    pub fn address(&self) -> u64 {
        self.told.address()
    }

    pub fn bytes(&self) -> u64 {
        [&self.told, &self.tiles, &self.runs, &self.missed]
            .map(Buffer::bytes)
            .iter()
            .sum()
    }
}

/// The program that says how far each tile is, and the curve it goes by.
pub(crate) struct Judge {
    program: Compute,
    curve: Option<(Arc<Curve>, Buffer)>,
}

impl Tracer {
    /// From which pictures on parts are finished one by one. None: each pixel gets the samples of its [`crate::Quality`], of which there are never
    /// more.
    pub fn finishes(&mut self, finish: Option<Finish>) {
        self.finish = finish;
    }

    /// Which share of its samples is in, as far as anybody can tell before all is clean.
    pub fn part(&self) -> f64 {
        let likely = self.rounds.as_ref().map_or(1, Rounds::likely);
        (self.done().samples as f64 / likely.max(1) as f64).min(1.0)
    }

    /// How much grain the picture has by now, for an eye that sees it by this curve. Waits for the card. Paths under way may make it look like a
    /// little more.
    pub fn noise(&mut self, curve: &Arc<Curve>, room: f32) -> Result<Noise> {
        let judged = self.judged(curve, room)?;
        Ok(self.rounds.as_ref().context("no picture was begun")?.noise(&judged))
    }

    /// Begins the next round when this one is over, and nobody brings its sums down.
    pub(crate) fn next_round(&mut self) -> Result<()> {
        let Some(Finish { curve, room, .. }) = self.rounds.as_ref().and_then(|r| r.finish.clone()) else {
            return Ok(());
        };
        let judged = self.judged(&curve, room)?;
        let (Some(rounds), Some(there)) = (&mut self.rounds, &self.finish_there) else {
            return Ok(());
        };
        let meant = (rounds.tiles.iter().enumerate()).all(|(i, t)| judged[i].samples == t.until * rounds.pixels_in(i));
        debug_assert!(meant, "samples went to other tiles than meant");
        rounds.go_on(&judged);
        there.tell(&self.card, &mut self.turns, rounds)
    }

    fn judged(&mut self, curve: &Arc<Curve>, room: f32) -> Result<Vec<Judged>> {
        let size = self.size().context("no picture was begun")?;
        let engine = self.engine.as_ref().context("no picture was begun")?.address();
        if self.judge.is_none() {
            self.judge = Some(Judge {
                program: Compute::new(&self.card, QUEUES, "judge")?,
                curve: None,
            });
        }
        let judge = self.judge.as_mut().expect("just made");
        if judge.curve.as_ref().is_none_or(|(there, _)| there != curve) {
            let there = sent(&self.card, &mut self.turns, bytemuck::cast_slice(&curve.0))?;
            judge.curve = Some((curve.clone(), there));
        }
        let (_, curve) = judge.curve.as_ref().expect("just made");
        let tiles = tiles_of(size).iter().product::<u32>();
        let bytes = u64::from(tiles) * size_of::<Judged>() as u64;
        let into = Buffer::new(&self.card, bytes, Memory::Card)?;
        let to = Buffer::new(&self.card, bytes, Memory::Read)?;
        let judges = Judges {
            engine,
            into: into.address(),
            curve: curve.address(),
            room,
            spare: 0,
        };
        let groups = tiles.div_ceil(64);
        let mut work = begun_beside(&mut self.turns, &mut self.load)?;
        work.part("judge");
        work.compute(&judge.program, &judges, [groups.min(1024), groups.div_ceil(1024), 1]);
        work.copy(&into, 0, &to, 0, bytes);
        work.send()?;
        self.turns.finish()?;
        Ok(to.read())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [u32; 2] = [90, 37];

    fn rounds() -> Rounds {
        let finish = Finish {
            limit: 0.01,
            least: 16,
            room: 0.0,
            curve: Arc::new(Curve::of(|l| l)),
        };
        Rounds::new(Some(finish), SIZE, 100)
    }

    /// So noisy, every seventh tile and a stretch in the middle.
    fn judged(rounds: &Rounds) -> Vec<Judged> {
        let one = |i| Judged {
            off: if i % 7 == 0 || (20..24).contains(&i) {
                1e-3
            } else {
                1e-9
            },
            ..Judged::default()
        };
        (0..rounds.tiles.len()).map(one).collect()
    }

    /// Paths only begin in rows that were copied, however few tiles are left and wherever the last save ended.
    #[test]
    fn no_path_begins_in_rows_that_wait_to_be_copied() {
        let mut rounds = rounds();
        let all = judged(&rounds);
        rounds.tiles.iter_mut().step_by(3).for_each(|t| t.clean = true);
        rounds.go_on(&all);
        assert!(rounds.pixels > 0 && rounds.pixels < u64::from(SIZE[0] * SIZE[1]));
        // the turns of this round, one after the other
        let turns: Vec<u32> = (0..rounds.tiles.len())
            .filter(|i| !rounds.tiles[*i].clean)
            .flat_map(|i| rounds.turns(i))
            .collect();
        assert_eq!(turns.len() as u64, rounds.pixels);
        for begun in (rounds.before..rounds.before + 2 * rounds.pixels).step_by(61) {
            let first = rounds.band(begun) * 8;
            // as the copy goes: down to the last row, and on from the top
            let down = SIZE[1] - first;
            let steps = (8..down).step_by(8).chain((0..first).step_by(8).map(|r| down + r));
            for rows in steps {
                let until = rounds.until(begun, rows);
                let row = |number: u64| turns[((number - rounds.before) % rounds.pixels) as usize] / SIZE[0] / 8 * 8;
                let copied = |r: u32| if r >= first { r - first < rows } else { down + r < rows };
                assert!((begun..until).all(|n| copied(row(n))), "{begun} {rows}");
                assert!(until == begun || until <= begun + rounds.pixels);
            }
            assert!(rounds.until(begun, SIZE[1]) > begun);
        }
    }

    #[test]
    fn rounds_go_on_from_what_they_wrote_down() {
        let mut one = rounds();
        let all = judged(&one);
        one.go_on(&all);
        let mut other = rounds();
        other.goes_on_from(&one.bytes().unwrap());
        let of = |r: &Rounds| {
            (
                r.from,
                r.to,
                r.before,
                r.pixels,
                r.runs.clone(),
                r.tiles.clone(),
                r.last,
            )
        };
        assert_eq!(of(&one), of(&other));
        // and all end at the most there may be
        while !one.is_last() {
            one.go_on(&all);
        }
        assert_eq!(one.to, 100);
        assert!(one.tiles.iter().filter(|t| !t.clean).all(|t| t.until == 100));
    }
}
