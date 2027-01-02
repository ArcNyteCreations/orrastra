// SPDX-License-Identifier: GPL-3.0-or-later
//! Moves, turns and sizes what the mask leaves free. A place that is half free goes half the way, so what lies between what goes and what
//! stays bends along.
//!
//! A place p of the surface that is free by w goes to T(w)·p. What is at a place afterwards is all that came there: every w for which
//! T(w)⁻¹·p is free by just that much. Where a part folds over itself several come, and one of two comes turned inside out: `joined`.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::{Probe, Tiles, long, scale, sub};
use orrastra_jobs::Job;
use orrastra_scene::{
    Map, Matrix, Rotation, STILL, Turn, V3, Value, after, back, lengths, minus, plus, unit, volume, way,
};
use orrastra_strokes::{Brush, Stroke};

use crate::Below;
use crate::below::Look;
use crate::blocks::{MANY, STEPS, number, on as on_corner};
use crate::clay::{After, Clay, Ground, I3, P3, Slot, cell, near, ways};
use crate::mask::Masked;
use crate::rules::FINES;

/// Its brush's `does`, and where the brush has how.
pub(crate) const CARRIES: &str = "transform";

/// Whether this is no brush, but what moves, turns and sizes what the mask leaves free.
pub fn carries(brush: &Brush) -> bool {
    brush.has("does", CARRIES)
}

/// What to turn a part about, in the object's own space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Middles {
    /// Of the surface that is free.
    pub free: V3,
    /// Of where the mask begins. None when nothing is masked, or the border isn't on the surface.
    pub border: Option<V3>,
}

impl Middles {
    /// None when all is masked.
    pub fn of(job: &Arc<Job>, below: &Arc<Below>, clay: &Clay) -> Result<Option<Middles>> {
        if below.is_endless() || below.is_empty() {
            return Ok(None);
        }
        let ground = Ground {
            below: below.clone(),
            clay: clay.clone(),
            whole: clay.clone(),
        };
        let all = Loose::surface(job, &Arc::new(ground), true)?.sources;
        let middle = |much: &dyn Fn(&Source) -> f64| {
            let (mut sum, mut many) = ([0.0; 3], 0.0);
            for one in &all {
                let by = much(one) * one.slot.size().powi(2);
                sum = std::array::from_fn(|k| sum[k] + 0.5 * by * (one.room[0][k] + one.room[1][k]));
                many += by;
            }
            (many > 0.0).then(|| std::array::from_fn(|k| sum[k] / many / below.stretch[k]))
        };
        let free = middle(&|one| 0.5 * (one.free[0] + one.free[1]));
        let border = middle(&|one| f64::from(u8::from(one.free[0] < 0.5 && one.free[1] > 0.5)));
        Ok(free.map(|free| Middles { free, border }))
    }
}

/// How what is free goes. Ways and sizes are those of the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carry {
    /// What stays in its place, in the object's own space.
    pub pivot: V3,
    pub shift: V3,
    /// The axis it turns about, as long as the degrees.
    pub turn: V3,
    /// How it is sized, without a turn in it: the same read by rows and by columns.
    pub size: Turn,
    /// Quick and rough, while the hand still moves it.
    pub rough: bool,
}

impl Carry {
    /// Sized so much along these axes, which are columns of length 1.
    pub fn sized(axes: &Turn, by: V3) -> Turn {
        std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| axes[r][k] * by[k] * axes[c][k]).sum()))
    }

    /// As a stroke of an object that lies in the world like this.
    pub fn stroke(&self, world: &Turn) -> Stroke {
        let mut how = Map::default();
        how.set("pivot", self.pivot.into());
        how.set("shift", self.shift.into());
        how.set("turn", self.turn.into());
        how.set("size", Value::List(self.size.map(Value::from).into()));
        if self.rough {
            how.set("rough", true.into());
        }
        let mut brush = Brush::default();
        brush.set("does", CARRIES.into()).expect("any text will do");
        brush.set(CARRIES, Value::Map(how)).expect("any map will do");
        Stroke {
            world: *world,
            ..Stroke::new(brush)
        }
    }

    pub(crate) fn read(brush: &Brush) -> Result<Carry> {
        const WRONG: &str = "How the part of this sculpt was moved is damaged";
        let how = brush.get(CARRIES);
        let how = how.map().context(WRONG)?;
        let sound = |v: &V3| v.iter().all(|x| x.abs() < 1e9);
        let three = |id: &str| how.get(id).and_then(Value::numbers).filter(sound).context(WRONG);
        let rows = how.get("size").and_then(Value::list).context(WRONG)?;
        let rows: Option<Vec<V3>> = rows.iter().map(|row| row.numbers().filter(sound)).collect();
        let size = rows.and_then(|rows| Turn::try_from(rows).ok()).context(WRONG)?;
        ensure!(
            volume(&size) > 0.0 && back(&size).is_some(),
            "A part can't be made flat or turned inside out: size it by more than 0"
        );
        Ok(Carry {
            pivot: three("pivot")?,
            shift: three("shift")?,
            turn: three("turn")?,
            size,
            rough: how.get("rough") == Some(&Value::Bool(true)),
        })
    }
}

/// One of those that go one after another, in a space where a step is `to` in the world.
struct One {
    how: Carry,
    pivot: P3,
    shift: V3,
    to: Turn,
    from: Turn,
}

/// The ways of all places, by how free they are. The mask goes with what it lies on, so what is free by half goes half of each way, one
/// after the other.
pub(crate) struct Ways(Vec<One>);

/// The way of those that are free by one number.
#[derive(Clone, Copy)]
pub(crate) struct Way {
    pub there: Matrix,
    pub back: Matrix,
    /// So much of a length is left at least, and at most.
    pub sizes: [f64; 2],
}

impl One {
    fn at(&self, free: f64) -> Way {
        let size: Turn =
            std::array::from_fn(|r| std::array::from_fn(|c| STILL[r][c] + free * (self.how.size[r][c] - STILL[r][c])));
        let degrees = long(self.how.turn);
        let turn = unit(self.how.turn).map_or(STILL, |[x, y, z]| Rotation::AxisAngle([free * degrees, x, y, z]).turn());
        let turn = after(&self.from, &after(&after(&turn, &size), &self.to));
        let there = Matrix {
            turn,
            at: minus(plus(self.pivot, scale(self.shift, free)), way(&turn, self.pivot)),
        };
        let small = back(&size).map_or(1.0, |less| lengths(&less).into_iter().fold(0.0, f64::max));
        Way {
            there,
            back: there.back().unwrap_or(there), // it isn't flat, and no part of the way to it is
            sizes: [1.0 / small, lengths(&size).into_iter().fold(0.0, f64::max)],
        }
    }

    fn only_shifts(&self) -> bool {
        self.how.turn == [0.0; 3] && self.how.size == STILL
    }
}

impl Ways {
    /// Of these strokes, on a shape that is seen like this.
    pub fn of(strokes: &[Stroke], below: &Below) -> Result<Ways> {
        Ways::seen(strokes, below.stretch, |world| below.world(world))
    }

    /// For places so many times as long as the object's own, by how a step there is in the world.
    pub fn seen(strokes: &[Stroke], stretch: V3, world: impl Fn(&Turn) -> Turn) -> Result<Ways> {
        let mut all: Vec<One> = vec![];
        for stroke in strokes {
            let how = Carry::read(&stroke.brush)?;
            let to = world(&stroke.world);
            let from = back(&to)
                .context("This object is flat, so there is nothing to sculpt on: give it a size on every axis")?;
            let one = One {
                how,
                pivot: std::array::from_fn(|k| how.pivot[k] * stretch[k]),
                shift: way(&from, how.shift),
                to,
                from,
            };
            match all.last_mut() {
                Some(last) if last.only_shifts() && one.only_shifts() => last.shift = plus(last.shift, one.shift),
                _ => all.push(one),
            }
        }
        Ok(Ways(all))
    }

    pub fn at(&self, free: f64) -> Way {
        let mut all = self.0.iter().map(|one| one.at(free));
        let first = all.next().expect("something goes");
        all.fold(first, |first, then| Way {
            there: then.there.of(&first.there),
            back: first.back.of(&then.back),
            sizes: [0, 1].map(|k| first.sizes[k] * then.sizes[k]),
        })
    }
}

/// What lay there before something went, and how it went since, in one go or in many. Each goes on from the first of them, so a part
/// that is put in its place bit by bit is as exact as one that went there at once.
pub(crate) struct Went {
    pub clay: Clay,
    pub strokes: Vec<Stroke>,
}

impl Went {
    /// After so many, what is there then counts as the first.
    const MANY: usize = 32;

    /// Another one went, and more go right after it, which all begin where the first did: so nobody needs the shape between, and it is not
    /// worked out. None when it is needed.
    pub fn passed(clay: &Clay, stroke: &Stroke) -> Result<Option<Clay>> {
        let (from, mut strokes) = Went::before(clay);
        strokes.push(stroke.clone());
        if strokes.len() >= Went::MANY {
            return Ok(None);
        }
        let mut passed = clay.clone();
        passed.mask = clay.mask.with(stroke)?;
        passed.went = After(Some(Arc::new(Went { clay: from, strokes })));
        Ok(Some(passed))
    }

    /// What one more on top of this goes on from.
    pub fn before(clay: &Clay) -> (Clay, Vec<Stroke>) {
        match &clay.went.0 {
            Some(went) if went.strokes.len() < Went::MANY => (went.clay.clone(), went.strokes.clone()),
            _ => (clay.clone(), vec![]),
        }
    }
}

/// A tile that the surface goes through, and how free that is: at least, and at most.
#[derive(Clone, Copy, Debug)]
struct Source {
    slot: Slot,
    free: [f64; 2],
    /// The box of the surface in it.
    room: [P3; 2],
}

/// What is free of a sculpt as it was, which stays the same however far it goes.
pub(crate) struct Loose {
    sources: Vec<Source>,
    /// How fine they are where nothing bends.
    fine: i32,
}

/// So many tiles the surface of what is free is parted into at least, and about so many at most with what is fine on it.
const FEW: usize = 500;
const SOME: usize = 9000;
/// While the hand moves it.
const ROUGH: usize = 150;
/// Tiles that an edge of the shape below goes through are parted so many times.
const MORE: i32 = 2;
/// So many tiles, some 300 MB.
const MOST: usize = 24_000;
/// The same with all that lie there already and those around them.
pub(crate) const MOST_AT_ONCE: usize = 4 * MOST;
pub(crate) const TOO_MUCH: &str =
    "What is not masked is too large for how fine it is sculpted. Mask more of it, so that less goes";

impl Loose {
    pub fn of(job: &Arc<Job>, ground: &Arc<Ground>, rough: bool) -> Result<Loose> {
        let loose = Loose::surface(job, ground, rough)?;
        ensure!(
            !loose.sources.is_empty(),
            "All of this object is masked, so nothing of it can go"
        );
        ensure!(loose.sources.len() <= MOST, TOO_MUCH);
        Ok(loose)
    }

    fn surface(job: &Arc<Job>, ground: &Arc<Ground>, rough: bool) -> Result<Loose> {
        ensure!(
            !ground.below.is_endless(),
            "This shape has no end, so no part of it can be moved. Cut it to a size first"
        );
        let [low, high] = ground.whole();
        let size = long(sub(high, low));
        let few = if rough { ROUGH } else { FEW };
        // as if all of it were a cube
        let mut fine = (8.0 * (few as f64 / 12.0).sqrt() / size.max(1e-9)).log2().floor() as i32;
        let mut more = if rough { 0 } else { MORE };
        let bent = Arc::new(bent(job, ground)?);
        let mut found: Option<(i32, Vec<Source>)> = None;
        for _ in 0..16 {
            fine = fine.clamp(FINES[0], FINES[1]);
            let all = gather(job, ground, &bent, [low, high], fine, more)?;
            if all.len() > SOME && more > 0 {
                more -= 1;
                continue;
            }
            if all.len() > SOME && found.is_some() {
                break; // the last ones are fine enough
            }
            // as many as they were without those that were parted
            let whole = |one: &Source| 0.25f64.powi((one.slot.fine - fine).max(0));
            let is_enough = all.iter().map(whole).sum::<f64>() >= few as f64 || fine == FINES[1];
            found = Some((fine, all));
            if is_enough {
                break;
            }
            fine += 1;
        }
        let (fine, sources) = found.unwrap_or_default();
        Ok(Loose { sources, fine })
    }
}

/// All places for tiles that hold a finer one which is needed: the surface bends in it, or the brush would have left a coarser one.
fn bent(job: &Arc<Job>, ground: &Arc<Ground>) -> Result<HashSet<Slot>> {
    /// Of a cell, from one corner to the one after the next.
    const BENDS: f64 = 0.075;
    let coarsest = ground.clay.kinds().next().unwrap_or_default();
    let finer = ground
        .clay
        .tiles()
        .map(|(slot, _)| slot)
        .filter(|slot| slot.fine > coarsest);
    let all: Arc<Vec<Slot>> = Arc::new(finer.collect());
    let (of, on) = (all.clone(), ground.clone());
    let is = job.share(all.len(), move |i| {
        let slot = of[i];
        let mut look = on.below.look();
        let values: Vec<f64> = (0..MANY)
            .map(|i| on.value(&mut look, slot.corner(i), slot.fine, 0.0))
            .collect();
        let bends = |i: usize| {
            values[i].abs() < 2.0 * slot.cell()
                && (0..3).any(|k| {
                    let inner = (1..Tiles::SIDE - 1).contains(&on_corner(i)[k]);
                    inner && (values[i - STEPS[k]] + values[i + STEPS[k]] - 2.0 * values[i]).abs() > BENDS * slot.cell()
                })
        };
        look.check()?;
        Ok((0..MANY).any(bends))
    })?;
    let bends = all.iter().zip(is).filter(|(_, is)| *is);
    Ok(bends
        .flat_map(|(slot, _)| (coarsest - 24..slot.fine).map(|fine| slot.around(fine)))
        .collect())
}

/// All tiles that the surface of what is free goes through, as fine as this, and finer where it bends.
fn gather(
    job: &Arc<Job>,
    ground: &Arc<Ground>,
    bent: &Arc<HashSet<Slot>>,
    [low, high]: [P3; 2],
    fine: i32,
    more: i32,
) -> Result<Vec<Source>> {
    /// So many cells across the radius of a dab of the mask.
    const ACROSS: f64 = 6.0;
    // large boxes first, each in eight
    let size = |fine: i32| Slot { fine, at: [0; 3] }.size();
    let long = long(sub(high, low));
    let coarse = (FINES[0]..fine).rev().find(|fine| size(*fine) > 0.25 * long);
    let mut all = vec![];
    each_in([low, high], coarse.unwrap_or(FINES[0]), |slot| all.push(slot));
    let mut found = vec![];
    while !all.is_empty() {
        let (of, on, bent) = (Arc::new(all), ground.clone(), bent.clone());
        let slots = of.clone();
        let made = job.share(of.len().div_ceil(16), move |i| {
            let mut look = on.below.look();
            let mut next = vec![];
            for slot in slots[16 * i..].iter().take(16) {
                let has = on.clay.any(&near(slot.fine, [slot.at; 2]));
                if !has && Probe::distance(&mut look, slot.middle()).abs() > 0.87 * slot.size() + 2.0 * cell(fine) {
                    continue;
                }
                let masked = on.masked(slot.middle(), 2.0 * slot.size());
                if masked.same() == Some(0.0) {
                    continue;
                }
                // so that a small spot is not lost between two corners
                let is_small = on.thin(&masked) < ACROSS * slot.cell();
                let known = on.clay.kinds().take_while(|f| *f <= slot.fine);
                let is_known = { known }.any(|f| on.clay.get(slot.around(f)).is_some());
                let parted = slot.fine < fine
                    || bent.contains(slot)
                    || is_small && slot.fine < fine + (2 * more).max(1)
                    || !is_known && slot.fine < fine + more && on.below.has_edge(*slot);
                if parted {
                    next.extend(slot.parts().map(Err));
                } else if let Some(one) = passes(&on, &mut look, *slot).filter(|one| one.free[1] > 0.0) {
                    next.push(Ok(one));
                }
            }
            look.check()?;
            Ok(next)
        })?;
        all = vec![];
        for one in made.into_iter().flatten() {
            match one {
                Ok(source) => found.push(source),
                Err(slot) => all.push(slot),
            }
        }
        if found.len() > 4 * MOST || all.len() > 16 * MOST {
            break; // too many in any case
        }
    }
    Ok(found)
}

/// The surface in a tile. None where it doesn't come through.
fn passes(ground: &Ground, look: &mut Look, slot: Slot) -> Option<Source> {
    /// Every second corner.
    const EACH: usize = 5;
    let (low, size, cell) = (slot.low(), slot.size(), slot.cell());
    let place = |i: usize| {
        let on = [i / (EACH * EACH), i / EACH % EACH, i % EACH];
        std::array::from_fn(|k| low[k] + size * on[k] as f64 / (EACH - 1) as f64)
    };
    // the surface comes by so near one of them, and no nearer than its number says
    let near = 2.0 * cell;
    let mut places = vec![];
    for i in 0..EACH.pow(3) {
        let value = ground.value(look, place(i), slot.fine, 0.0);
        if value.abs() <= near {
            places.push((place(i), value));
        }
    }
    let mut room = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for (p, value) in &places {
        for k in 0..3 {
            room[0][k] = room[0][k].min(p[k] - value.abs() - 0.5 * cell);
            room[1][k] = room[1][k].max(p[k] + value.abs() + 0.5 * cell);
        }
    }
    if places.is_empty() {
        return None;
    }
    let masked = ground.masked(slot.middle(), 0.87 * size + 2.0 * near);
    let mut free = [1f64, 0f64];
    if let Some(same) = masked.same() {
        free = [same; 2];
    } else {
        for (p, _) in &places {
            let one = free_at(ground, look, &masked, *p, slot.fine);
            free = [free[0].min(one), free[1].max(one)];
        }
        // between the places that were asked it can be a little more or less
        let more = if free[1] - free[0] > 1e-3 { 0.15 } else { 0.0 };
        free = [(free[0] - more).max(0.0), (free[1] + more).min(1.0)];
    }
    Some(Source { slot, free, room })
}

/// How free a place is, in the shape as well as on its surface. This never jumps: where the nearest place of the surface is suddenly another one,
/// as in the middle of a part, the nearest one's own freeness would, and what goes with it would tear.
fn free_at(ground: &Ground, look: &mut Look, masked: &Masked, p: P3, fine: i32) -> f64 {
    /// Slopes of less than this are in the middle between surfaces that face away from each other.
    const SLOPE: f64 = 0.7;
    if let Some(same) = masked.same() {
        return same;
    }
    if !masked.asks_out() {
        return ground.free_by(masked, [p, [0.0, 0.0, 1.0]], 0.0);
    }
    let step = ground.value(look, p, fine, 0.0).abs().max(cell(fine));
    let slope: P3 = std::array::from_fn(|k| {
        let mut beside = |by: f64| {
            let mut p = p;
            p[k] += by;
            ground.value(look, p, fine, 0.0)
        };
        (beside(step) - beside(-step)) / (2.0 * step)
    });
    let counts = (long(slope) / SLOPE).min(1.0);
    if counts < 1e-6 {
        return 1.0;
    }
    1.0 - counts * (1.0 - ground.free_by(masked, [p, slope], 0.0))
}

/// The tiles in which something is another afterwards. And what was there, cut up as they are.
pub(crate) struct Landing {
    pub slots: Vec<Slot>,
    pub clay: Clay,
}

/// Tiles that are wanted, by how fine they are.
type Wanted = BTreeMap<i32, HashSet<I3>>;

fn want(wanted: &mut Wanted, slot: Slot) {
    wanted.entry(slot.fine).or_default().insert(slot.at);
}

impl Loose {
    pub fn lands(&self, job: &Arc<Job>, ways_of: &Arc<Ways>, ground: &Arc<Ground>) -> Result<Landing> {
        let mut wanted = self.goes_to(ways_of)?;
        fill(job, ways_of, ground, &mut wanted)?;
        let landing = evenly(wanted, ground.clay.clone());
        ensure!(landing.slots.len() <= MOST_AT_ONCE, TOO_MUCH);
        Ok(landing)
    }

    /// The tiles that the surface leaves, and those it comes to.
    fn goes_to(&self, ways_of: &Ways) -> Result<Wanted> {
        /// So many steps at most from the least free to the freest.
        const STEPS: f64 = 400.0;
        let whole = ways_of.at(1.0);
        // what becomes larger needs no finer cells
        let coarser = whole.sizes[1].log2().floor() as i32;
        let mut wanted = Wanted::new();
        for source in self.sources.iter() {
            let (slot, [low, high]) = (source.slot, source.free);
            let fine = (slot.fine - coarser).clamp(FINES[0], FINES[1]);
            let more = 1.5 * slot.cell();
            let room = [source.room[0].map(|x| x - more), source.room[1].map(|x| x + more)];
            // where all of it goes nothing fine is left
            let left = if low > 0.0 { slot.fine.min(self.fine) } else { slot.fine };
            each_in(room, left, |slot| want(&mut wanted, slot));
            let middle = slot.middle();
            let steps = if low == high {
                0.0
            } else {
                let along = (0..=8).map(|i| ways_of.at(low + (high - low) * f64::from(i) / 8.0).there.point(middle));
                let along: Vec<P3> = along.collect();
                let far: f64 = along.windows(2).map(|w| long(sub(w[1], w[0]))).sum();
                (far / (2.0 * cell(fine))).ceil().clamp(1.0, STEPS)
            };
            let step = (high - low) / steps.max(1.0);
            // what comes may be looked at some cells around it, and between two steps it goes on
            let more = (1.5 + if steps > 0.0 { 1.0 } else { 0.0 }) * cell(fine);
            for i in 0..=steps as u32 {
                let free = low + f64::from(i) * step;
                let goes = ways_of.at(free);
                let mut room = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
                for i in 0..8 {
                    let p = goes.there.point(std::array::from_fn(|k| source.room[i >> k & 1][k]));
                    for k in 0..3 {
                        room[0][k] = room[0][k].min(p[k] - more);
                        room[1][k] = room[1][k].max(p[k] + more);
                    }
                }
                each_in(room, fine, |slot| {
                    want(&mut wanted, slot);
                });
            }
            ensure!(
                wanted.values().map(HashSet::len).sum::<usize>() <= MOST_AT_ONCE,
                TOO_MUCH
            );
        }
        Ok(wanted)
    }
}

fn each_in(room: [P3; 2], fine: i32, mut one: impl FnMut(Slot)) {
    let [first, last] = room.map(|p| Slot::of(p, fine).at);
    for x in first[0]..=last[0] {
        for y in first[1]..=last[1] {
            (first[2]..=last[2]).for_each(|z| one(Slot { fine, at: [x, y, z] }));
        }
    }
}

/// Wants tiles too where no surface is, but there was nothing and now is something, or the other way round. The shape below says there what
/// was. They are as large as they can be.
fn fill(job: &Arc<Job>, ways_of: &Arc<Ways>, ground: &Arc<Ground>, wanted: &mut Wanted) -> Result<()> {
    let mut room = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    let mut finest = FINES[0];
    let mut within: HashSet<Slot> = HashSet::new(); // all that have a wanted one in them
    for (fine, all) in wanted.iter() {
        finest = finest.max(*fine);
        for at in all {
            let slot = Slot { fine: *fine, at: *at };
            let (low, size) = (slot.low(), slot.size());
            for k in 0..3 {
                room[0][k] = room[0][k].min(low[k]);
                room[1][k] = room[1][k].max(low[k] + size);
            }
            let larger = (1..).map(|n| slot.around(fine - n));
            let _ = { larger }
                .take_while(|slot| slot.fine >= FINES[0])
                .all(|slot| within.insert(slot));
        }
    }
    let long = long(sub(room[1], room[0]));
    let coarsest = (FINES[0]..finest).rev().find(|fine| {
        Slot {
            fine: *fine,
            at: [0; 3],
        }
        .size()
            > 0.25 * long
    });
    let mut level = vec![];
    each_in(room, coarsest.unwrap_or(FINES[0]), |slot| level.push(slot));
    let base = wanted.keys().next().copied().unwrap_or(finest);
    let within = Arc::new(within);
    while !level.is_empty() {
        let is_wanted = |slot: &Slot| wanted.get(&slot.fine).is_some_and(|all| all.contains(&slot.at));
        level.retain(|slot| !is_wanted(slot));
        let of: Arc<Vec<Slot>> = Arc::new(level);
        let (all, within, on, ways) = (of.clone(), within.clone(), ground.clone(), ways_of.clone());
        let found = job.share(of.len().div_ceil(16), move |i| {
            let mut arrival = Arrival {
                ground: &on,
                ways: &ways,
                look: on.below.look(),
            };
            let some = all[16 * i..].iter().take(16);
            let found = some.map(|slot| {
                let half = 0.87 * slot.size();
                let middle = slot.middle();
                let was = on.value(&mut arrival.look, middle, slot.fine, 0.0);
                if within.contains(slot) || was.abs() <= half && slot.fine < base {
                    return None;
                }
                // what stays can have its surface in here
                let places = if was.abs() <= half { 9 } else { 1 };
                let size = slot.size();
                Some((0..places).any(|i| {
                    let p = std::array::from_fn(|k| match i {
                        0 => middle[k],
                        _ => middle[k] + size * (((i - 1) >> k & 1) as f64 - 0.5),
                    });
                    let was = on.value(&mut arrival.look, p, slot.fine, 0.0);
                    (was < 0.0) != (arrival.at(*slot, p) < 0.0)
                }))
            });
            let found: Vec<_> = found.collect();
            arrival.look.check()?;
            Ok(found)
        })?;
        level = vec![];
        for (slot, is) in of.iter().zip(found.into_iter().flatten()) {
            match is {
                None => level.extend(slot.parts()),
                Some(true) => want(wanted, *slot),
                Some(false) => {}
            }
        }
        ensure!(level.len() <= 16 * MOST, TOO_MUCH);
    }
    Ok(())
}

/// Cuts up tiles until no place has two and beside each lie ones at most twice as fine.
fn evenly(mut wanted: Wanted, mut clay: Clay) -> Landing {
    let fines = || wanted.keys().copied().chain(clay.kinds());
    let (Some(finest), Some(coarsest)) = (fines().max(), fines().min()) else {
        return Landing { slots: vec![], clay };
    };
    let cut = |wanted: &mut Wanted, clay: &mut Clay, slot: Slot| {
        // all eight: in those without a surface can be nothing where something was
        if wanted.get_mut(&slot.fine).is_some_and(|all| all.remove(&slot.at)) {
            slot.parts().into_iter().for_each(|part| want(wanted, part));
        }
        clay.split(slot);
    };
    for fine in (coarsest + 1..=finest).rev() {
        let mut here = wanted.get(&fine).cloned().unwrap_or_default();
        // tiles of before that lie in a wanted one, or beside it
        let of_clay = clay.tiles().map(|(slot, _)| slot).filter(|slot| slot.fine == fine);
        let meets = |slot: &Slot| {
            (coarsest..=fine).any(|f| {
                let Some(all) = wanted.get(&f) else { return false };
                let own = slot.around(f);
                all.contains(&own.at) || ways().any(|way| all.contains(&own.beside(way).at))
            })
        };
        here.extend(of_clay.filter(meets).map(|slot| slot.at));
        for at in here {
            let slot = Slot { fine, at };
            for way in ways().chain([[0; 3]]) {
                let beside = slot.beside(way);
                // one that lies here itself goes down to as fine as this
                let most = if way == [0; 3] { fine } else { fine - 1 };
                for f in coarsest..most {
                    let large = beside.around(f);
                    let has = wanted.get(&f).is_some_and(|all| all.contains(&large.at));
                    if has || clay.get(large).is_some() {
                        cut(&mut wanted, &mut clay, large);
                    }
                }
            }
        }
    }
    let slots = wanted
        .into_iter()
        .flat_map(|(fine, all)| all.into_iter().map(move |at| Slot { fine, at }));
    Landing {
        slots: slots.collect(),
        clay,
    }
}

/// Says what is at the corners of a tile once all has gone its way.
pub(crate) struct Arrival<'a> {
    pub ground: &'a Ground,
    pub ways: &'a Ways,
    pub look: Look<'a>,
}

/// What comes into a tile of those that are free by one number.
struct Coming<'a> {
    free: f64,
    way: Way,
    masked: Masked<'a>,
    /// At some corners, where that comes from.
    from: Vec<P3>,
    /// And how much freer that is.
    over: Vec<f64>,
    /// And what was there, once that is asked.
    values: Option<Vec<f64>>,
}

/// The corners along a side that are asked for all: at most three apart.
const SOME_CORNERS: [usize; 4] = [0, 2, 5, 7];
const WIDE: usize = SOME_CORNERS.len();
/// Between what stays and what goes all the way.
const PARTS: u32 = 32;
/// Farther from the surface than so many cells it is enough to know about how far.
const NEAR: f64 = 3.0;

/// At a corner, between those that were asked: which of them lie around it, and how much each counts.
fn about(i: usize) -> impl Iterator<Item = (usize, f64)> {
    /// Each corner along a side: after which of those, and how far toward the next.
    const LIES: [(usize, f64); Tiles::SIDE] = [
        (0, 0.0),
        (0, 0.5),
        (1, 0.0),
        (1, 1.0 / 3.0),
        (1, 2.0 / 3.0),
        (2, 0.0),
        (2, 0.5),
        (3, 0.0),
    ];
    let lies = on_corner(i).map(|x| LIES[x]);
    let all = (0..8usize).map(move |j| {
        let (mut at, mut by) = (0, 1.0);
        for (k, (low, part)) in lies.iter().enumerate() {
            let high = j >> k & 1;
            at = at * WIDE + (low + high).min(WIDE - 1);
            by *= if high == 1 { *part } else { 1.0 - part };
        }
        (at, by)
    });
    all.filter(|(_, by)| *by > 0.0)
}

/// Whether a place is freer than the way that leads here. What stays goes no way at all, and what goes all the way can't be freer than that.
fn is_freer(over: f64, free: f64) -> bool {
    over > 0.0 || over == 0.0 && free >= 1.0
}

/// How far the surface is from a place that these come to, each with what was where it comes from, and whether it comes as it was (1) or
/// turned inside out (-1), as where a part folds over itself. There is always one more of the first. A place is inside when that holds of
/// those that come out of the shape: two at a fold cancel each other, so nothing jumps where they come or go.
fn joined(mut all: Vec<(f64, i32)>, cell: f64) -> f64 {
    /// Two surfaces so little apart, in cells, are as good as none, as where a flat face slides along itself.
    const SAME: f64 = 0.05;
    /// Where a fold ends in an edge thinner than this, cells can't hold it: there it is cut off.
    const THIN: f64 = 1.5;
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    // if the surface lay farther out, or farther in: from where to where this place would be in the shape
    let mut inside: Vec<[f64; 2]> = vec![];
    let mut sum = 0;
    for (value, turns) in all {
        let was = sum > 0;
        sum += turns;
        match (was, sum > 0) {
            (false, true) => match inside.last_mut() {
                Some(last) if value - last[1] < SAME * cell => last[1] = f64::INFINITY,
                _ => inside.push([value, f64::INFINITY]),
            },
            (true, false) => inside.last_mut().expect("it began")[1] = value,
            _ => {}
        }
    }
    let far = inside
        .iter()
        .map(|[from, to]| from.max(-to).max(THIN * cell - (to - from)));
    far.fold(f64::INFINITY, f64::min)
}

impl<'a> Arrival<'a> {
    /// What is at the corners of a tile afterwards.
    pub fn lay(&mut self, slot: Slot) -> Vec<f32> {
        let mut steps: Vec<Coming> = (0..=PARTS)
            .map(|i| self.comes(slot, f64::from(i) / f64::from(PARTS)))
            .collect();
        let mut all = Vec::with_capacity(MANY);
        for i in 0..MANY {
            let p = slot.corner(i);
            let around: Vec<(usize, f64)> = about(i).collect();
            let mut found = vec![];
            let mut last = true;
            for j in 0..steps.len() {
                let step = &steps[j];
                let is = self.is_freer(slot, step, &around, p);
                if j == 0 && !is {
                    found.push((self.whole(slot, &mut steps[j], &around, p), 1)); // it stays
                } else if is != last {
                    let value = [j - 1, j].map(|j| self.about(slot, &mut steps[j], &around));
                    let moves = (value[1] - value[0]).abs();
                    let middle = 0.5 * (value[0] + value[1]);
                    let value = if middle.abs() > NEAR * slot.cell() + moves {
                        middle
                    } else {
                        self.meets(slot, p, [steps[j - 1].free, steps[j].free], last, &steps[j].masked)
                    };
                    found.push((value, if last { 1 } else { -1 }));
                }
                last = is;
            }
            if last {
                let end = steps.len() - 1;
                found.push((self.whole(slot, &mut steps[end], &around, p), 1)); // it goes all the way
            }
            all.push(joined(found, slot.cell()) as f32);
        }
        all
    }

    fn whole(&mut self, slot: Slot, step: &mut Coming, around: &[(usize, f64)], p: P3) -> f64 {
        let value = self.about(slot, step, around);
        if value.abs() > NEAR * slot.cell() {
            value
        } else {
            self.value(slot, &step.way, p)
        }
    }

    /// Whether the place that comes to this one on this way is freer than that. Near where that changes it is asked itself.
    fn is_freer(&mut self, slot: Slot, step: &Coming, around: &[(usize, f64)], p: P3) -> bool {
        /// Of the difference between two that lie around it.
        const SURE: f64 = 0.5;
        let all = || around.iter().map(|(at, _)| step.over[*at]);
        let (low, high) = all().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), x| {
            (low.min(x), high.max(x))
        });
        if low == high {
            return is_freer(low, step.free);
        }
        let sure = SURE * (high - low);
        if low > sure || high < -sure {
            return low > 0.0;
        }
        let from = step.way.back.point(p);
        is_freer(
            free_at(self.ground, &mut self.look, &step.masked, from, slot.fine) - step.free,
            step.free,
        )
    }

    /// What was where a corner comes from, by those around it that were asked.
    fn about(&mut self, slot: Slot, step: &mut Coming, around: &[(usize, f64)]) -> f64 {
        let values = step.values.get_or_insert_with(|| {
            let all = step.from.iter();
            all.map(|p| self.ground.value(&mut self.look, *p, slot.fine, 0.0) * step.way.sizes[0])
                .collect()
        });
        around.iter().map(|(at, by)| by * values[*at]).sum()
    }

    /// What is at a place afterwards.
    fn at(&mut self, slot: Slot, p: P3) -> f64 {
        let mut found = vec![];
        let mut last = true;
        for i in 0..=PARTS {
            let s = f64::from(i) / f64::from(PARTS);
            let way = self.ways.at(s);
            let from = way.back.point(p);
            let masked = self.ground.masked(from, way_between(self.ways, s, p));
            let is = is_freer(free_at(self.ground, &mut self.look, &masked, from, slot.fine) - s, s);
            if i == 0 && !is {
                found.push((self.value(slot, &way, p), 1));
            } else if is != last {
                let value = self.meets(slot, p, [s - 1.0 / f64::from(PARTS), s], last, &masked);
                found.push((value, if last { 1 } else { -1 }));
            }
            last = is;
        }
        if last {
            found.push((self.value(slot, &self.ways.at(1.0), p), 1));
        }
        joined(found, slot.cell())
    }

    fn comes(&mut self, slot: Slot, free: f64) -> Coming<'a> {
        let way = self.ways.at(free);
        let middle = slot.middle();
        // and what comes a step later
        let half = 0.87 * slot.size() / way.sizes[0] + way_between(self.ways, free, middle) + 2.0 * slot.cell();
        let masked = self.ground.masked(way.back.point(middle), half);
        let places = (0..WIDE.pow(3)).map(|i| {
            let corner = [i / (WIDE * WIDE), i / WIDE % WIDE, i % WIDE].map(|x| SOME_CORNERS[x]);
            way.back.point(slot.corner(number(corner)))
        });
        let from: Vec<P3> = places.collect();
        let over = from
            .iter()
            .map(|p| free_at(self.ground, &mut self.look, &masked, *p, slot.fine) - free);
        let over = over.collect();
        Coming {
            free,
            way,
            masked,
            from,
            over,
            values: None,
        }
    }

    /// What was at the place that goes to this one.
    fn value(&mut self, slot: Slot, way: &Way, p: P3) -> f64 {
        let from = way.back.point(p);
        let soft = (long(sub(from, p)) / slot.cell()).min(1.0);
        self.ground.value(&mut self.look, from, slot.fine, soft) * way.sizes[0]
    }

    /// The value where a place is just as free as the way says that leads here. That lies between these two, and at the first one it is freer or not.
    fn meets(&mut self, slot: Slot, p: P3, [mut a, mut b]: [f64; 2], first: bool, known: &Masked) -> f64 {
        /// Of a cell.
        const NEAR: f64 = 0.02;
        let mut ends = [a, b].map(|s| self.ways.at(s).back.point(p));
        loop {
            let s = 0.5 * (a + b);
            let way = self.ways.at(s);
            if long(sub(ends[0], ends[1])) < NEAR * slot.cell() || b - a < 1e-9 {
                return self.value(slot, &way, p);
            }
            let from = way.back.point(p);
            let over = free_at(self.ground, &mut self.look, known, from, slot.fine) - s;
            if is_freer(over, s) == first {
                (a, ends[0]) = (s, from);
            } else {
                (b, ends[1]) = (s, from);
            }
        }
    }
}

/// How far apart the places are that go to this one, when they are so free and a step freer or less free.
fn way_between(ways: &Ways, free: f64, p: P3) -> f64 {
    let here = ways.at(free).back.point(p);
    let step = 1.0 / f64::from(PARTS);
    let beside = [free - step, free + step].map(|s| long(sub(ways.at(s.clamp(0.0, 1.0)).back.point(p), here)));
    1.5 * beside[0].max(beside[1])
}
