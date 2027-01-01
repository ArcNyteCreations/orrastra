// SPDX-License-Identifier: GPL-3.0-or-later
//! Moves, turns and sizes what the mask leaves free. A place that is half free goes half the way, so what lies between what goes and what
//! stays bends along.
//!
//! A place p of the surface that is free by w goes to T(w)·p. What is at a place afterwards is all that came there: every w for which
//! T(w)⁻¹·p is free by just that much.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::{Probe, Tiles, dot, long, scale, sub};
use orrastra_jobs::Job;
use orrastra_scene::{
    Map, Matrix, Rotation, STILL, Turn, V3, Value, after, back, lengths, minus, plus, unit, volume, way,
};
use orrastra_strokes::{Brush, Stroke};

use crate::Below;
use crate::below::Look;
use crate::blocks::{MANY, STEPS, number, on as on_corner};
use crate::clay::{After, Clay, Ground, I3, P3, Slot, cell, near, ways};
use crate::mask::{Masked, nearest};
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
        for (p, value) in &places {
            let one = free_at(ground, look, &masked, *p, *value, slot.fine);
            free = [free[0].min(one), free[1].max(one)];
        }
        // between the places that were asked it can be a little more or less
        let more = if free[1] - free[0] > 1e-3 { 0.15 } else { 0.0 };
        free = [(free[0] - more).max(0.0), (free[1] + more).min(1.0)];
    }
    Some(Source { slot, free, room })
}

fn free_at(ground: &Ground, look: &mut Look, masked: &Masked, p: P3, value: f64, fine: i32) -> f64 {
    let step = cell(fine);
    let slope = std::array::from_fn(|k| {
        let mut beside = |by: f64| {
            let mut p = p;
            p[k] += by;
            ground.value(look, p, fine, 0.0)
        };
        (beside(step) - beside(-step)) / (2.0 * step)
    });
    ground.free_by(masked, nearest(p, value, slope), 0.0)
}

/// The tiles in which something is another afterwards, with how free those are that come there. And what was there, cut up as they are.
pub(crate) struct Landing {
    pub slots: Vec<(Slot, [f64; 2])>,
    pub clay: Clay,
}

/// A tile that is wanted.
#[derive(Clone)]
struct Want {
    /// How free those are at least and at most that come there.
    free: [f64; 2],
    /// Where in it. Of eight finer ones in its place only those are wanted that have some of this.
    rooms: Vec<[P3; 2]>,
}

type Wanted = BTreeMap<i32, HashMap<I3, Want>>;

fn want(wanted: &mut Wanted, slot: Slot, [low, high]: [f64; 2], room: [P3; 2]) {
    let all = wanted.entry(slot.fine).or_default();
    let want = all.entry(slot.at).or_insert(Want {
        free: [low, high],
        rooms: vec![],
    });
    want.free = [want.free[0].min(low), want.free[1].max(high)];
    want.rooms.push(room);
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
            each_in(room, left, |slot| want(&mut wanted, slot, [1.0, 0.0], room));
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
                    want(&mut wanted, slot, [free - step, free + step], room);
                });
            }
            ensure!(
                wanted.values().map(HashMap::len).sum::<usize>() <= MOST_AT_ONCE,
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
        for at in all.keys() {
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
        let is_wanted = |slot: &Slot| wanted.get(&slot.fine).is_some_and(|all| all.contains_key(&slot.at));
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
                Some(true) => {
                    let low = slot.low();
                    want(wanted, *slot, [0.0, 1.0], [low, low.map(|x| x + slot.size())]);
                }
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
        let of = wanted.get_mut(&slot.fine).and_then(|all| all.remove(&slot.at));
        if let Some(of) = of {
            for part in slot.parts() {
                for room in of.rooms.iter().filter(|room| part.meets(**room)) {
                    want(wanted, part, of.free, *room);
                }
            }
        }
        clay.split(slot);
    };
    for fine in (coarsest + 1..=finest).rev() {
        let here = wanted.get(&fine).into_iter().flat_map(|all| all.keys().copied());
        let mut here: HashSet<I3> = here.collect();
        // tiles of before that lie in a wanted one, or beside it
        let of_clay = clay.tiles().map(|(slot, _)| slot).filter(|slot| slot.fine == fine);
        let meets = |slot: &Slot| {
            (coarsest..=fine).any(|f| {
                let Some(all) = wanted.get(&f) else { return false };
                let own = slot.around(f);
                all.contains_key(&own.at) || ways().any(|way| all.contains_key(&own.beside(way).at))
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
                    let has = wanted.get(&f).is_some_and(|all| all.contains_key(&large.at));
                    if has || clay.get(large).is_some() {
                        cut(&mut wanted, &mut clay, large);
                    }
                }
            }
        }
    }
    let slots = wanted
        .into_iter()
        .flat_map(|(fine, all)| all.into_iter().map(move |(at, want)| (Slot { fine, at }, want.free)));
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
    /// At some corners, what was where that comes from, and how free it was.
    rough: Vec<[f64; 2]>,
}

/// The corners along a side that are asked for all: at most three apart.
const SOME_CORNERS: [usize; 4] = [0, 2, 5, 7];
const WIDE: usize = SOME_CORNERS.len();
/// Farther from the surface than so many cells it is enough to know about how far.
const NEAR: f64 = 3.0;

impl Coming<'_> {
    /// At a corner, between those that were asked.
    fn about(&self, i: usize) -> [f64; 2] {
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
        let mut sum = [0.0; 2];
        for j in 0..8usize {
            let (mut at, mut by) = (0, 1.0);
            for (k, (low, part)) in lies.iter().enumerate() {
                let high = j >> k & 1;
                at = at * WIDE + (low + high).min(WIDE - 1);
                by *= if high == 1 { *part } else { 1.0 - part };
            }
            if by > 0.0 {
                sum = [0, 1].map(|n| sum[n] + by * self.rough[at][n]);
            }
        }
        sum
    }
}

impl<'a> Arrival<'a> {
    /// `start`: what was there, and `free`: how free that was. The least free and the freest that come here are so free.
    pub fn lay(&mut self, slot: Slot, [low, high]: [f64; 2], start: &[f32], free: impl Fn(usize) -> f64) -> Vec<f32> {
        /// Between what stays and what goes all the way.
        const STEPS: f64 = 8.0;
        let whole = self.comes(slot, 1.0);
        let is_bent = low < high && low < 1.0 && high > 0.0;
        let [low, high] = [low.max(0.0), high.min(1.0)];
        let many = (STEPS * (high - low)).ceil().max(2.0) as u32;
        let steps = if is_bent { 0..many + 1 } else { 0..0 };
        let steps = steps.map(|i| low + (high - low) * f64::from(i) / f64::from(many));
        let between: Vec<Coming> = steps.map(|free| self.comes(slot, free)).collect();
        let near = NEAR * slot.cell();
        let mut all = Vec::with_capacity(MANY);
        for (i, start) in start.iter().enumerate() {
            let p = slot.corner(i);
            // it may stay, go all the way, or bend
            let mut least = (free(i) == 0.0).then_some(f64::from(*start));
            let mut take = |value: f64| least = Some(least.map_or(value, |least| least.min(value)));
            let [value, is] = whole.about(i);
            if is > 1.0 - 1e-9 {
                take(if value.abs() > near {
                    value
                } else {
                    self.value(slot, &whole.way, p)
                });
            }
            let abouts: Vec<[f64; 2]> = between.iter().map(|one| one.about(i)).collect();
            for (j, of) in abouts.windows(2).enumerate() {
                let over = [of[0][1] - between[j].free, of[1][1] - between[j + 1].free];
                if over[0] * over[1] > 0.0 || over == [0.0; 2] {
                    continue;
                }
                let part = over[0] / (over[0] - over[1]);
                let value = of[0][0] + part * (of[1][0] - of[0][0]);
                let moves = (of[1][0] - of[0][0]).abs();
                take(if value.abs() > near + moves {
                    value
                } else {
                    let ends = [(between[j].free, over[0]), (between[j + 1].free, over[1])];
                    self.meets(slot, p, ends, Some(&between[j].masked))
                });
            }
            let value = least.unwrap_or_else(|| self.meets(slot, p, [(0.0, 1.0), (1.0, -1.0)], None));
            all.push(value as f32);
        }
        all
    }

    /// What is at a place afterwards.
    fn at(&mut self, slot: Slot, p: P3) -> f64 {
        const STEPS: u32 = 8;
        let mut least = None::<f64>;
        let mut last: Option<(f64, f64)> = None;
        for i in 0..=STEPS {
            let s = f64::from(i) / f64::from(STEPS);
            let (value, over) = self.over(slot, &self.ways.at(s), s, p, None);
            let here = match last {
                _ if over == 0.0 => Some(value),
                Some(last) if last.1 * over < 0.0 => Some(self.meets(slot, p, [last, (s, over)], None)),
                _ => None,
            };
            least = least.into_iter().chain(here).reduce(f64::min);
            last = Some((s, over));
        }
        least.unwrap_or(f64::INFINITY)
    }

    /// What was at the place that goes to this one when it is so free, and how much freer it is.
    fn over(&mut self, slot: Slot, way: &Way, s: f64, p: P3, known: Option<&Masked>) -> (f64, f64) {
        let from = way.back.point(p);
        let value = self.ground.value(&mut self.look, from, slot.fine, 0.0);
        let own;
        let masked = match known {
            Some(known) => known,
            None => {
                own = self.ground.masked(from, 1.5 * value.abs() + 2.0 * slot.cell());
                &own
            }
        };
        let free = masked.same();
        let free = free.unwrap_or_else(|| free_at(self.ground, &mut self.look, masked, from, value, slot.fine));
        (value * way.sizes[0], free - s)
    }

    fn comes(&mut self, slot: Slot, free: f64) -> Coming<'a> {
        let way = self.ways.at(free);
        let middle = way.back.point(slot.middle());
        let half = 0.87 * slot.size() / way.sizes[0];
        let far = self.ground.value(&mut self.look, middle, slot.fine, 0.0).abs() + half;
        // and what comes a step later
        let masked = self.ground.masked(middle, 2.0 * half + 1.5 * far + 2.0 * slot.cell());
        let places = (0..WIDE.pow(3)).map(|i| {
            let corner = [i / (WIDE * WIDE), i / WIDE % WIDE, i % WIDE].map(|x| SOME_CORNERS[x]);
            way.back.point(slot.corner(number(corner)))
        });
        let places: Vec<P3> = places.collect();
        let values = places
            .iter()
            .map(|p| self.ground.value(&mut self.look, *p, slot.fine, 0.0));
        let values: Vec<f64> = values.collect();
        let same = masked.same();
        let rough = (0..places.len()).map(|i| {
            let free = same.unwrap_or_else(|| {
                // the way to the surface by what is beside it: that is exact enough to know where to look
                let mut sum = [0.0; 3];
                for step in [1, WIDE, WIDE * WIDE] {
                    let on = i / step % WIDE;
                    let low = i - if on > 0 { step } else { 0 };
                    let high = i + if on + 1 < WIDE { step } else { 0 };
                    let far = sub(places[high], places[low]);
                    let slope = (values[high] - values[low]) / dot(far, far);
                    sum = std::array::from_fn(|k| sum[k] + far[k] * slope);
                }
                self.ground.free_by(&masked, nearest(places[i], values[i], sum), 0.0)
            });
            [values[i] * way.sizes[0], free]
        });
        let rough = rough.collect();
        Coming {
            free,
            way,
            masked,
            rough,
        }
    }

    /// What was at the place that goes to this one.
    fn value(&mut self, slot: Slot, way: &Way, p: P3) -> f64 {
        let from = way.back.point(p);
        let soft = (long(sub(from, p)) / slot.cell()).min(1.0);
        self.ground.value(&mut self.look, from, slot.fine, soft) * way.sizes[0]
    }

    /// The value where a place is just as free as the way says that leads here. That lies between these two, each with how much freer it is.
    fn meets(&mut self, slot: Slot, p: P3, ends: [(f64, f64); 2], known: Option<&Masked>) -> f64 {
        /// Of a cell.
        const NEAR: f64 = 0.05;
        let [mut a, mut b] = ends;
        let mut way = self.ways.at(a.0);
        for i in 0..24 {
            // where a straight line between them says, and every third time in the middle
            let part = if i % 3 == 2 {
                0.5
            } else {
                (a.1 / (a.1 - b.1)).clamp(0.02, 0.98)
            };
            let s = a.0 + part * (b.0 - a.0);
            let last = way.back.point(p);
            way = self.ways.at(s);
            let from = way.back.point(p);
            if i > 0 && long(sub(from, last)) < NEAR * slot.cell() {
                break;
            }
            let (_, over) = self.over(slot, &way, s, p, known);
            if over == 0.0 {
                break;
            }
            if over * a.1 > 0.0 {
                a = (s, over);
            } else {
                b = (s, over);
            }
        }
        self.value(slot, &way, p)
    }
}
