// SPDX-License-Identifier: GPL-3.0-or-later
//! One stroke while it is laid: which tiles its dabs reach, and what they do to the distances there.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_field::{add, dot, long, scale, sub};
use orrastra_jobs::Job;
use orrastra_scene::{across, unit, way};
use orrastra_strokes::{Dab, Stroke, has_size};

use crate::Below;
use crate::apart::Apart;
use crate::below::Look;
use crate::blocks::{Around, Block, Blocks, MANY, Now, between, border, inward, on_border};
use crate::carry::{Arrival, Carry, Loose, Ways, Went, carries};
use crate::clay::{After, Clay, Ground, I3, P3, PAGE, Page, Slot, touching};
use crate::grain::noise;
use crate::mask::{Mask, masks};
use crate::onto::{as_fine_as_goes, over_all};
use crate::reach::Reach;
use crate::rules::{Does, POSE, Plane, Press, Rule, SOLID};
use crate::settle;

/// Points of a stroke that are worked out before the next dabs are made: there can be a thousand copies of each.
const PORTION: usize = 32;

/// More pages than this no stroke goes through, and more tiles no dab changes: some 200 MB.
const FARTHEST: usize = 20_000;
const MOST: usize = 20_000;
const TOO_FAR: &str = "This stroke goes too far for so small a brush: make the brush larger";

/// A dab changes more tiles than that.
#[derive(Debug)]
pub(crate) struct TooMuch;

impl std::error::Error for TooMuch {}

impl std::fmt::Display for TooMuch {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("This brush has too many cells at once: make it smaller, or its Detail less")
    }
}

/// The middle and the half sides of a box of tiles this large.
fn middle(low: I3, high: I3, size: f64) -> [P3; 2] {
    [
        std::array::from_fn(|k| 0.5 * size * (low[k] as f64 + high[k] as f64 + 1.0)),
        std::array::from_fn(|k| 0.5 * size * (high[k] as f64 - low[k] as f64 + 1.0)),
    ]
}

/// Goes through a box, half by half down to single places, as far as `look` says that it is worth it. It is told whether there is
/// only one place left.
fn boxes(all: [I3; 2], job: &Job, look: &mut impl FnMut([I3; 2], bool) -> Result<bool>) -> Result<()> {
    job.check()?;
    let [low, high] = all;
    if (0..3).any(|k| low[k] > high[k]) {
        return Ok(());
    }
    let one = low == high;
    if !look(all, one)? || one {
        return Ok(());
    }
    let k = (0..3).max_by_key(|k| high[*k] - low[*k]).unwrap_or(0);
    let half = low[k] + (high[k] - low[k]) / 2;
    let (mut first, mut second) = (all, all);
    (first[1][k], second[0][k]) = (half, half + 1);
    boxes(first, job, look)?;
    boxes(second, job, look)
}

/// A stroke that is being laid. Its dabs come point by point, and at any time [`Sculpting::clay`] says what is there.
pub struct Sculpting {
    job: Arc<Job>,
    now: Now,
    /// What was there before.
    began: Arc<Ground>,
    rule: Rule,
    /// All there was before.
    room: [P3; 2],
    /// Where nothing is and a finer tile lies inside.
    parted: HashSet<Slot>,
    /// What was there before with tiles cut up, and which, until all are found that a dab needs.
    cut: Option<(Clay, Vec<Slot>)>,
    /// How near the surface is to the sides of such a place by what was there before the stroke.
    beside: HashMap<Slot, f64>,
    /// The pages its dabs were in.
    reached: BTreeSet<Page>,
    /// The first and the last dab of each copy so far, and the plane of the first.
    copies: HashMap<usize, (Dab, Dab, Option<Plane>)>,
    /// What a stroke that only masks left.
    masks: Option<Mask>,
    /// What goes, when this is no brush.
    loose: Option<Loose>,
    /// What went before it, without anything else in between: then `began` is what was there before those.
    went: Vec<Stroke>,
    /// What was there just before it, whose mask goes with it.
    last: Option<Clay>,
    /// All that went, with this.
    carried: Option<(Mask, After)>,
    /// What [`Sculpting::clay`] last said.
    settled: Option<settle::Settled>,
}

/// Lays a whole stroke on what others left.
pub fn play(job: &Arc<Job>, below: &Arc<Below>, clay: &Clay, stroke: &Stroke) -> Result<Clay> {
    let lay = |stroke: &Stroke| {
        let mut sculpting = Sculpting::new(job, below, clay, stroke)?;
        sculpting.lay(stroke, 0..stroke.points.len())?;
        sculpting.clay()
    };
    match over_all(below, clay, stroke)? {
        Some(whole) => as_fine_as_goes(whole, lay),
        None => lay(stroke),
    }
}

impl Sculpting {
    pub fn new(job: &Arc<Job>, below: &Arc<Below>, clay: &Clay, stroke: &Stroke) -> Result<Sculpting> {
        ensure!(
            has_size(&stroke.world),
            "This object is flat, so there is nothing to sculpt on: give it a size on every axis"
        );
        let goes = carries(&stroke.brush);
        let (from, went) = if goes {
            Went::before(clay)
        } else {
            (clay.clone(), vec![])
        };
        let ground = Arc::new(Ground {
            below: below.clone(),
            clay: from.clone(),
            whole: from,
        });
        Ok(Sculpting {
            job: job.clone(),
            now: Now::new(&ground, &Arc::default()),
            began: ground.clone(),
            room: ground.whole(),
            rule: Rule::of(stroke, &below.world(&stroke.world))?,
            parted: HashSet::new(),
            cut: None,
            beside: HashMap::new(),
            reached: BTreeSet::new(),
            copies: HashMap::new(),
            masks: masks(&stroke.brush).then(|| clay.mask.clone()),
            loose: None,
            went,
            last: goes.then(|| clay.clone()),
            carried: None,
            settled: None,
        })
    }

    /// Lays the dabs of these points, which come after those before. A brush that grabs takes only the first and the last there is.
    pub fn lay(&mut self, stroke: &Stroke, points: Range<usize>) -> Result<()> {
        if self.masks.is_some() {
            let stroke = Stroke {
                points: stroke.points[..points.end].to_vec(),
                ..stroke.clone()
            };
            self.masks = Some(self.began.clay.mask.with(&stroke)?);
            return Ok(());
        }
        if self.now.ground.below.is_empty() {
            return Ok(());
        }
        if self.rule.does == Does::Carry {
            return self.carry(stroke);
        }
        let through = self.through(stroke);
        if self.rule.does.whole() {
            let last = points.end.min(stroke.points.len());
            if self.copies.is_empty() && !points.is_empty() {
                let first = self.dabs(stroke, 0..1);
                self.copies = first.into_iter().map(|d| (d.copy, (d.clone(), d, None))).collect();
            }
            for dab in self.dabs(stroke, last.saturating_sub(1)..last) {
                if let Some(copy) = self.copies.get_mut(&dab.copy) {
                    copy.1 = dab;
                }
            }
            return self.grab(through);
        }
        for from in points.clone().step_by(PORTION) {
            let dabs = self.dabs(stroke, from..points.end.min(from + PORTION));
            for same in dabs.chunk_by(|a, b| a.point == b.point) {
                self.job.check()?;
                self.press(same, through)?;
            }
        }
        Ok(())
    }

    fn dabs(&self, stroke: &Stroke, points: Range<usize>) -> Vec<Dab> {
        let below = &self.now.ground.below;
        stroke.dabs(points).into_iter().map(|dab| below.here(dab)).collect()
    }

    /// What is there now.
    pub fn clay(&mut self) -> Result<Clay> {
        if let Some(mask) = &self.masks {
            let mut clay = self.began.clay.clone();
            (clay.mask, clay.went) = (mask.clone(), After::default());
            return Ok(clay);
        }
        self.read()?;
        let settled = settle::settle(&self.job, &self.now, self.settled.as_ref())?;
        let mut clay = settled.clay.clone();
        clay.went = After::default();
        if let Some((mask, went)) = &self.carried {
            (clay.mask, clay.went) = (mask.clone(), went.clone());
        }
        self.settled = Some(settled);
        clay.reach(&self.reached);
        Ok(clay)
    }

    /// Reads what brushes moved from where it came.
    fn read(&mut self) -> Result<()> {
        let blocks = self.now.blocks.iter().filter(|(_, block)| !block.unread.is_empty());
        let all: Arc<[(Slot, Arc<Block>)]> = blocks.map(|(slot, block)| (*slot, block.clone())).collect();
        if all.is_empty() {
            return Ok(());
        }
        let (ground, of) = (self.now.ground.clone(), all.clone());
        let made = self.job.share(all.len(), move |i| {
            let (slot, block) = &of[i];
            let (mut look, mut block) = (ground.below.look(), Block::clone(block));
            let unread = std::mem::take(&mut block.unread);
            for (i, _) in unread.iter().enumerate().filter(|(_, is)| **is) {
                let way = block.moved[i];
                if way == [0.0; 3] && !on_border(i) {
                    block.now[i] = block.start[i]; // nothing moved there
                    continue;
                }
                block.now[i] = ground.moved(&mut look, *slot, slot.corner(i), way.map(f64::from)) as f32;
            }
            look.check()?;
            Ok(block)
        })?;
        self.now.put(all.iter().map(|(slot, _)| *slot).zip(made));
        Ok(())
    }

    /// The tiles that a dab may reach, in its own size, and where the surface is or may come. Looks at large boxes first, so that
    /// what is empty costs nothing, however far the brush reaches.
    fn slots_of(&mut self, press: &Press, found: &mut Vec<Slot>) -> Result<()> {
        let fine = self.rule.fine;
        let job = self.job.clone();
        let ends = press.reach.map(|p| Slot::of(p, fine).at);
        let size = Slot { fine, at: [0; 3] }.size();
        let solid = (self.rule.does == Does::Boolean).then(|| {
            // nothing changes farther from it than the seam
            let seam = 4.0 * self.rule.seam * press.dab.radius / SOLID * press.longest();
            (self.rule.solid, seam + 2.0 * crate::clay::cell(fine))
        });
        let comes_to = |[low, high]: [I3; 2], size: f64| {
            let [middle, half] = middle(low, high, size);
            let meets = |(solid, seam)| press.solid(solid, middle) <= long(half) + seam;
            press.comes_to(middle, half) && solid.is_none_or(meets)
        };
        let pages = ends.map(|at| at.map(|x| x.div_euclid(PAGE)));
        boxes(pages, &job, &mut |all, one| {
            let comes = comes_to(all, PAGE as f64 * size);
            if comes && one {
                self.reached.insert((fine, all[0]));
                ensure!(self.reached.len() <= FARTHEST, TOO_FAR);
            }
            Ok(comes)
        })?;
        let reach = Arc::new(Reach {
            now: self.now.clone(),
            rule: self.rule.clone(),
            press: press.clone(),
        });
        let moves = reach.moves();
        let mut places = vec![];
        let below = self.now.ground.below.clone();
        let mut probe = below.probe();
        boxes(ends, &job, &mut |all, one| {
            if !comes_to(all, size) {
                return Ok(false);
            }
            if one {
                places.push(Slot { fine, at: all[0] });
                if places.len() == MOST {
                    self.cover_all(&std::mem::take(&mut places), &reach, found)?;
                }
                return Ok(true);
            }
            let [middle, half] = middle(all[0], all[1], size);
            let near = long(half) + moves + 2.0 * crate::clay::cell(fine);
            let far = probe.distance(middle);
            // all between the two is filled or emptied
            let between = reach.onto().is_some_and(|onto| {
                let to = onto.probe().distance(middle);
                far.min(to) <= near && far.max(to) >= -near
            });
            Ok(far.abs() <= near
                || between
                || self.rule.does.levels() && press.plane.over(middle).abs() <= near
                || self.rule.does == Does::Boolean && press.solid(self.rule.solid, middle).abs() <= near
                || self.now.any(fine, all))
        })?;
        self.cover_all(&places, &reach, found)?;
        let Some((clay, parted)) = self.cut.take() else {
            return Ok(());
        };
        let whole = self.now.ground.whole.clone();
        let ground = Arc::new(Ground { below, clay, whole });
        if let Some(settled) = &mut self.settled {
            settled.split(&self.now.ground, &ground, parted.into_iter());
        }
        self.now.ground = ground;
        Ok(())
    }

    /// The tiles of these places that the dab needs.
    fn cover_all(&mut self, places: &[Slot], reach: &Arc<Reach>, found: &mut Vec<Slot>) -> Result<()> {
        // what the shape below says is asked by all threads, and the rest goes one by one
        let new = places.iter().filter(|slot| !self.now.blocks.contains_key(slot));
        let new = new.map(|slot| (*slot, self.beside.get(slot).copied(), self.parted.contains(slot)));
        let (new, of): (Vec<_>, _) = (new.collect(), reach.clone());
        let asked = self.job.share(new.len(), move |i| {
            let ((slot, beside, is_cut), mut all) = (new[i], vec![]);
            of.asks(slot, beside, is_cut, &mut all);
            Ok(all)
        })?;
        let mut asked: HashMap<Slot, (bool, Option<f64>)> = asked.into_iter().flatten().collect();
        for slot in places {
            self.cover(*slot, reach, &mut asked, found)?;
            ensure!(found.len() <= MOST, TooMuch);
        }
        Ok(())
    }

    /// Works out what the first dab of a stroke will ask about the shape below, and lays nothing. A stroke that begins there on the same
    /// [`Below`] doesn't wait for that any more.
    pub fn look_ahead(mut self, stroke: &Stroke) -> Result<()> {
        if self.now.ground.below.is_empty() {
            return Ok(());
        }
        if self.masks.is_some() {
            return Ok(());
        }
        let dabs = self.dabs(stroke, 0..1);
        let through = self.through(stroke);
        let (_, slots) = self.reaches(&dabs, through)?;
        let ground = self.now.ground.clone();
        let many = slots.len();
        let ready = self.job.share(many, move |i| {
            let mut look = ground.below.look();
            let base = look.base(slots[i]);
            look.off(slots[i], &base.all);
            look.check()
        });
        ready.map(|_| ())
    }

    fn through(&self, stroke: &Stroke) -> Option<[P3; 2]> {
        stroke.brush.has("reach", "through").then_some(self.room)
    }

    /// How these copies of one dab press, and the tiles they reach.
    fn reaches(&mut self, dabs: &[Dab], through: Option<[P3; 2]>) -> Result<(Vec<Press>, Vec<Slot>)> {
        let mut all = vec![];
        for dab in dabs {
            let before = self.copies.get(&dab.copy).map_or(dab.at, |(_, last, _)| last.at);
            let mut dab = dab.clone();
            if self.rule.does == Does::Boolean {
                dab.radius *= SOLID;
            }
            let step = sub(dab.at, before);
            all.push(Press::new(dab, step, through));
        }
        let mut slots = vec![];
        for press in &all {
            self.slots_of(press, &mut slots)?;
        }
        slots.sort_unstable();
        slots.dedup();
        Ok((all, slots))
    }

    /// The copies of one dab, laid together: where they lie over each other, as at a mirror, the place gets the most of them and
    /// not all, so there is no ridge.
    fn press(&mut self, dabs: &[Dab], through: Option<[P3; 2]>) -> Result<()> {
        let (mut all, slots) = self.reaches(dabs, through)?;
        self.begin(&slots)?;
        if self.rule.does.levels() {
            self.find_planes(&slots, &mut all)?;
        }
        let all = Arc::new(all);
        for (dab, press) in dabs.iter().zip(&*all) {
            let plane = Some(press.plane);
            let copy = self.copies.entry(dab.copy);
            copy.or_insert_with(|| (dab.clone(), dab.clone(), plane)).1 = dab.clone();
        }
        if self.rule.does.evens() {
            return self.smooth(&slots, &all, self.rule.does, |_, press| press.dab.strength);
        }
        let parts: Vec<f64> = all.iter().map(|press| self.rule.part(&press.dab)).collect();
        self.each(&slots, &all, &parts)?;
        if self.rule.auto_smooth > 0.0 {
            self.smooth(&slots, &all, Does::Smooth, |rule, press| {
                rule.auto_smooth * press.dab.strength
            })?;
        }
        Ok(())
    }

    /// Smooths as far as a part of the brush's size, however fine the cells are. Each time spreads by about a cell, so a brush of
    /// many cells takes more times.
    fn smooth(
        &mut self,
        slots: &[Slot],
        all: &Arc<Vec<Press>>,
        does: Does,
        strong: fn(&Rule, &Press) -> f64,
    ) -> Result<()> {
        /// A whole pass at full strength takes out what is smaller than this part of the radius.
        const FAR: f64 = 0.5;
        /// More times cost too much where a large brush goes over fine cells.
        const TIMES: f64 = 12.0;
        let cells = |press: &Press| press.dab.radius * press.longest() / crate::clay::cell(self.rule.fine);
        let most = |of: &dyn Fn(&Press) -> f64| all.iter().map(of).fold(0.0, f64::max);
        let whole = most(&|press| {
            strong(&self.rule, press) * press.dab.flow * press.dab.share * 1.5 * (FAR * cells(press)).powi(2)
        });
        // it gives much back, so it goes farther
        let more = if does == Does::Relax { 1.5 } else { 1.0 };
        let whole = more * whole;
        let times = (whole / 0.6).ceil().min(more * TIMES);
        let each = (whole / times.max(1.0)).min(0.6);
        let strongest = most(&|press| strong(&self.rule, press));
        if whole == 0.0 {
            return Ok(());
        }
        let parts: Arc<[f64]> = all
            .iter()
            .map(|press| each * strong(&self.rule, press) / strongest)
            .collect();
        // how much of it is anywhere stays the same each time
        let (now, rule, all, of): (_, _, _, Arc<[Slot]>) =
            (self.now.clone(), self.rule.clone(), all.clone(), slots.into());
        let by = self.job.share(slots.len(), move |i| {
            let own = &now.blocks[&of[i]].now;
            // it spreads by a cell each time, so what is farther off the surface makes no difference to it
            let far = (times + 2.0) * of[i].cell();
            let near = |j: usize| f64::from(own[j].abs()) <= far;
            if !(0..MANY).any(near) {
                return Ok(vec![]);
            }
            let around = now.around(of[i], &|b| &b.now);
            let one = |j: usize| {
                if !near(j) {
                    return 0.0;
                }
                let p = of[i].corner(j);
                let each = all.iter().zip(&*parts).map(|(press, part)| {
                    let reach = rule.reach(press, p) * part * now.blocks[&of[i]].free(j);
                    if reach > 0.0 {
                        let bend = || (around.middle(own, j) - f64::from(own[j])) / of[i].cell();
                        let reach = reach * rule.left(press, p, bend);
                        reach * press.dab.faces(around.slope(own, j, of[i].cell()))
                    } else {
                        0.0
                    }
                });
                each.fold(0.0, f64::max)
            };
            Ok((0..MANY).map(one).collect::<Vec<f64>>())
        })?;
        let touched = slots
            .iter()
            .copied()
            .zip(by)
            .filter(|(_, by)| by.iter().any(|by| *by > 0.0));
        let touched: Arc<[(Slot, Vec<f64>)]> = touched.collect();
        if does != Does::Relax {
            let mut now = self.now.clone();
            self.even(&mut now, &touched, does, times as u32)?;
            self.now = now;
            return Ok(());
        }
        // What smoothing took away is smoothed the same and given back: so what is small goes, and round things stay as large as
        // they are.
        let mut smooth = self.now.clone();
        self.even(&mut smooth, &touched, Does::Smooth, times as u32)?;
        let less = |(slot, _): &(Slot, Vec<f64>)| {
            let mut block = Block::clone(&self.now.blocks[slot]);
            let after = &smooth.blocks[slot].now;
            block.now.iter_mut().zip(after).for_each(|(old, new)| *old -= new);
            (*slot, Arc::new(block))
        };
        let mut lost = Now::new(&self.now.ground, &Arc::new(touched.iter().map(less).collect()));
        self.even(&mut lost, &touched, Does::Smooth, times as u32)?;
        let whole = touched.iter().map(|(slot, _)| {
            let mut block = Block::clone(&smooth.blocks[slot]);
            let back = &lost.blocks[slot].now;
            block.now.iter_mut().zip(back).for_each(|(new, back)| *new += back);
            (*slot, block)
        });
        self.now.put(whole);
        Ok(())
    }

    /// Takes each corner of these tiles toward the middle of those beside it, by so much of the way, so many times.
    fn even(&self, now: &mut Now, touched: &Arc<[(Slot, Vec<f64>)]>, does: Does, times: u32) -> Result<()> {
        let sign = self.rule.sign;
        for _ in 0..times {
            let (from, of) = (now.clone(), touched.clone());
            let made = self.job.share(touched.len(), move |i| {
                let (slot, by) = &of[i];
                let mut block = Block::clone(&from.blocks[slot]);
                let (own, around) = (&from.blocks[slot].now, from.around(*slot, &|b| &b.now));
                for (j, by) in by.iter().enumerate().filter(|(_, by)| **by > 0.0) {
                    let old = f64::from(own[j]);
                    let to = around.middle(own, j) - old;
                    let to = match does {
                        // only where it is sharper than about a quarter of the brush
                        Does::Edge => to * (24.0 * to.abs() / slot.cell() - 1.0).clamp(0.0, 1.0),
                        // only inner corners fill, or turned round, only outer ones
                        Does::Fillet if sign > 0.0 => to.min(0.0),
                        Does::Fillet => to.max(0.0),
                        _ => to,
                    };
                    block.now[j] = (old + by * to) as f32;
                }
                Ok(block)
            })?;
            now.put(touched.iter().map(|(slot, _)| *slot).zip(made));
        }
        Ok(())
    }

    /// Finds the tiles that a dab changes in the room of one: that one, or finer ones that lie there already.
    fn cover(
        &mut self,
        slot: Slot,
        reach: &Reach,
        asked: &mut HashMap<Slot, (bool, Option<f64>)>,
        found: &mut Vec<Slot>,
    ) -> Result<()> {
        let press = &reach.press;
        if !slot.meets(press.reach) || !press.comes_to(slot.middle(), [0.5 * slot.size(); 3]) {
            return Ok(());
        }
        if self.now.blocks.contains_key(&slot) {
            found.push(slot);
            return Ok(());
        }
        let clay = self.cut.as_ref().map_or(&self.now.ground.clay, |(clay, _)| clay);
        // what comes in from finer tiles would lose what is small on it
        let finer = self.parted.contains(&slot) || clay.has_finer(slot, reach.comes()) || reach.meets_edge(slot);
        let large = {
            let mut all = clay.kinds().take_while(|f| *f <= slot.fine);
            all.find(|f| clay.get(slot.around(*f)).is_some())
        };
        if let Some(large) = large {
            if large < slot.fine || finer {
                // the pictures and undo keep the old one
                let (clay, parted) = self.cut.get_or_insert_with(|| (self.now.ground.clay.clone(), vec![]));
                for fine in large..slot.fine + i32::from(finer) {
                    clay.split(slot.around(fine));
                    parted.push(slot.around(fine));
                }
            }
            if !finer {
                found.push(slot);
                return Ok(());
            }
        }
        if finer {
            self.parted.insert(slot);
            let mut parts = slot.parts().into_iter();
            return parts.try_for_each(|part| self.cover(part, reach, asked, found));
        }
        let (is, beside) = asked
            .remove(&slot)
            .unwrap_or_else(|| reach.needs(slot, self.beside.get(&slot).copied()));
        if let Some(beside) = beside {
            self.beside.insert(slot, beside);
        }
        if is {
            found.push(slot);
        }
        Ok(())
    }

    /// Makes the tiles ready that no dab of this stroke has reached yet.
    fn begin(&mut self, slots: &[Slot]) -> Result<()> {
        let blocks = &self.now.blocks;
        let new: Arc<[Slot]> = slots.iter().copied().filter(|s| !blocks.contains_key(s)).collect();
        if new.is_empty() {
            return Ok(());
        }
        let (now, all, rule) = (self.now.clone(), new.clone(), self.rule.clone());
        let made = self.job.share(new.len(), move |i| {
            let mut probe = now.ground.below.look();
            let made = Block::new(&now, all[i], &mut probe, &rule);
            probe.check()?;
            Ok(made)
        })?;
        let mut unsure = vec![];
        let mut blocks = Blocks::clone(&self.now.blocks);
        for (slot, (block, goes_on)) in new.iter().zip(made) {
            blocks.insert(*slot, Arc::new(block));
            if goes_on {
                unsure.push(*slot);
            }
        }
        // each went on from what was there before, so where two of them meet the first one says how it is, and keeps its own
        let (unsure, all): (Arc<[Slot]>, _) = (unsure.into(), Arc::new(blocks));
        let (of, there) = (unsure.clone(), all.clone());
        let agreed = self.job.share(unsure.len(), move |i| Ok(agreed(&there, of[i])))?;
        let mut blocks = Arc::unwrap_or_clone(all);
        for (slot, block) in unsure.iter().zip(agreed) {
            if let Some(block) = block {
                blocks.insert(*slot, Arc::new(block));
            }
        }
        self.now = Now::new(&self.now.ground, &Arc::new(blocks));
        Ok(())
    }

    /// The planes that the surface under each dab lies about in.
    fn find_planes(&self, slots: &[Slot], all: &mut [Press]) -> Result<()> {
        const NEAR: f64 = 1.5; // cells
        let kept = |press: &Press| self.copies.get(&press.dab.copy).and_then(|c| c.2);
        if self.rule.keep_plane && all.iter().all(|p| kept(p).is_some()) {
            for press in all {
                press.plane = kept(press).expect("just seen");
            }
            return Ok(());
        }
        let (now, slots, of): (_, Arc<[Slot]>, Arc<[Press]>) = (self.now.clone(), slots.into(), all.to_vec().into());
        let sums = self.job.share(slots.len(), move |i| {
            let slot = slots[i];
            let own = &now.blocks[&slot].now;
            let around = now.around(slot, &|b| &b.now);
            let mut sums = vec![[0f64; 7]; of.len()];
            for j in (0..MANY).filter(|j| f64::from(own[*j]).abs() < NEAR * slot.cell()) {
                let p = slot.corner(j);
                let slope = around.slope(own, j, slot.cell());
                // a corner counts less and less the farther it is, so the plane doesn't jump when the brush goes on
                let near = 1.0 - f64::from(own[j]).abs() / (NEAR * slot.cell());
                let on = sub(p, scale(slope, f64::from(own[j]) / dot(slope, slope).max(0.25)));
                for (press, sum) in of.iter().zip(&mut sums) {
                    let by = near * press.dab.reaches(on) * press.dab.faces(slope);
                    for k in 0..3 {
                        sum[k] += by * on[k];
                        sum[3 + k] += by * slope[k];
                    }
                    sum[6] += by;
                }
            }
            Ok(sums)
        })?;
        for (n, press) in all.iter_mut().enumerate() {
            let mut sum = [0f64; 7];
            for one in &sums {
                (0..7).for_each(|k| sum[k] += one[n][k]);
            }
            let out = [sum[3], sum[4], sum[5]];
            if sum[6] > 0.0 && long(out) > 0.1 * sum[6] {
                press.plane = Plane {
                    at: [sum[0], sum[1], sum[2]].map(|x| x / sum[6]),
                    out: scale(out, 1.0 / long(out)),
                };
            }
            let on = add(press.step, scale(press.plane.out, -dot(press.step, press.plane.out)));
            if self.rule.plane_tilt != 0.0 && long(on) > 0.0 {
                let (sin, cos) = self.rule.plane_tilt.sin_cos();
                press.plane.out = add(scale(press.plane.out, cos), scale(on, -sin / long(on)));
            }
            let by = self.rule.sign * self.rule.plane_offset * press.dab.radius * press.longest();
            press.plane.at = add(press.plane.at, scale(press.plane.out, by));
        }
        Ok(())
    }

    /// Presses all of these tiles at once: each sees the others as they were before.
    fn each(&mut self, slots: &[Slot], all: &Arc<Vec<Press>>, parts: &[f64]) -> Result<()> {
        let (now, rule, all) = (self.now.clone(), self.rule.clone(), all.clone());
        let slots: Arc<[Slot]> = slots.into();
        let of = slots.clone();
        let parts = parts.to_vec();
        let made = self.job.share(slots.len(), move |i| {
            let slot = of[i];
            let own = now.blocks[&slot].clone();
            let weights = rule.weights(&all, slot, &own);
            if weights.iter().all(|w| *w == 0.0) {
                return Ok(None);
            }
            let mut block = Block::clone(&own);
            let mut site = Site {
                slot,
                around: OnceCell::new(),
                probe: now.ground.below.look(),
                block: &mut block,
                own: &own,
                now: &now,
                all: &all,
                parts: &parts,
                weights: vec![0.0; all.len()],
            };
            let mut new = own.now.clone();
            for (i, new) in new.iter_mut().enumerate() {
                site.weights.copy_from_slice(&weights[i * all.len()..][..all.len()]);
                if site.reached(&rule, i) {
                    *new = rule.press(&mut site, i);
                }
            }
            site.probe.check()?;
            block.now = new;
            // one that stays the same isn't made into a tile again
            let other = block.now != own.now || block.laid != own.laid || block.moved != own.moved;
            Ok(other.then_some(block))
        })?;
        let made = slots.iter().zip(made);
        self.now.put(made.filter_map(|(slot, block)| Some((*slot, block?))));
        Ok(())
    }

    /// Moves, turns and sizes what is free, all in one go and anew from the start each time.
    fn carry(&mut self, stroke: &Stroke) -> Result<()> {
        let rough = Carry::read(&stroke.brush)?.rough;
        let (began, below) = (self.began.clone(), self.began.below.clone());
        let strokes: Vec<Stroke> = self.went.iter().chain([stroke]).cloned().collect();
        let ways = Arc::new(Ways::of(&strokes, &below)?);
        let loose = match &self.loose {
            Some(known) => known,
            None => self.loose.insert(Loose::of(&self.job, &began, rough)?),
        };
        let landing = loose.lands(&self.job, &ways, &began)?;
        let (clay, whole) = (landing.clay, began.whole.clone());
        let now = Now::new(&Arc::new(Ground { below, clay, whole }), &Arc::default());
        self.reached = landing.slots.iter().map(|slot| slot.page()).collect();
        let last = self.last.as_ref().unwrap_or(&began.clay);
        self.reached.extend(last.reached());
        let mask = last.mask.with(stroke)?;
        let slots: Arc<[Slot]> = landing.slots.into();
        let (of, there, rule) = (slots.clone(), now.clone(), self.rule.clone());
        let blocks = self.job.share(slots.len(), move |i| {
            let slot = of[i];
            let mut look = there.ground.below.look();
            let (mut block, _) = Block::new(&there, slot, &mut look, &rule);
            let mut arrival = Arrival {
                ground: &there.ground,
                ways: &ways,
                look,
            };
            block.now = arrival.lay(slot);
            arrival.look.check()?;
            // most of those around an edge meet nothing
            let near = |all: &[f32]| all.iter().any(|v| f64::from(v.abs()) < settle::NEAR * slot.cell());
            let same = || {
                block
                    .now
                    .iter()
                    .zip(&*block.start)
                    .all(|(a, b)| (*a < 0.0) == (*b < 0.0))
            };
            let is = there.ground.clay.get(slot).is_some() || near(&block.now) || near(&block.start) || !same();
            Ok(is.then(|| Arc::new(block)))
        })?;
        let blocks = slots.iter().zip(blocks);
        let blocks: Blocks = blocks.filter_map(|(slot, block)| Some((*slot, block?))).collect();
        let slots: Arc<[Slot]> = blocks.keys().copied().collect();
        // where two of them meet the first one says how it is
        let (there, of) = (Arc::new(blocks), slots.clone());
        let all = there.clone();
        let same = self.job.share(slots.len(), move |i| Ok(agreed(&all, of[i])))?;
        let mut blocks = Arc::unwrap_or_clone(there);
        let same = slots.iter().zip(same);
        blocks.extend(same.filter_map(|(slot, block)| Some((*slot, Arc::new(block?)))));
        self.now = Now::new(&now.ground, &Arc::new(blocks));
        let clay = began.clay.clone();
        self.carried = Some((mask, After(Some(Arc::new(Went { clay, strokes })))));
        Ok(())
    }

    /// What was under the first dab goes to the last one. It is done anew from the start each time, so the hand can go back.
    fn grab(&mut self, through: Option<[P3; 2]>) -> Result<()> {
        let mut pulls = vec![];
        let mut copies: Vec<_> = self.copies.values().cloned().collect();
        copies.sort_by_key(|(first, ..)| first.copy);
        for (first, last, _) in copies {
            let way = sub(last.at, first.at);
            if way == [0.0; 3] {
                continue;
            }
            let mut press = Press::new(first, way, through);
            if self.rule.does == Does::Pose {
                // the pivot lies inside, under the brush
                let mut dab = press.dab.clone();
                dab.at = add(dab.at, press.there([0.0, 0.0, -0.5 * dab.radius]));
                dab.radius *= POSE;
                press = Press::new(dab, way, through);
            }
            for k in (0..3).filter(|_| self.rule.does == Does::Grab) {
                press.reach[0][k] += way[k].min(0.0);
                press.reach[1][k] += way[k].max(0.0);
            }
            press.goes = [press.dab.at, add(press.dab.at, way)];
            pulls.push(press);
        }
        self.now = Now::new(&self.began, &Arc::default());
        self.reached.clear();
        let mut slots = vec![];
        for press in &pulls {
            self.slots_of(press, &mut slots)?;
        }
        slots.sort_unstable();
        slots.dedup();
        let (now, of, pulls): (_, Arc<[Slot]>, _) = (self.now.clone(), slots.clone().into(), Arc::new(pulls));
        let rule = self.rule.clone();
        let apart = if rule.connected {
            let of = |press| Apart::of(&self.job, &self.began, press, rule.fine);
            pulls.iter().map(of).collect::<Result<Vec<_>>>()?
        } else {
            vec![]
        };
        let made = self.job.share(slots.len(), move |i| {
            let (slot, ground) = (of[i], &now.ground);
            let mut probe = ground.below.look();
            let has = ground.clay.get(slot).is_some();
            if !has {
                // a look at some places says whether the surface went through here, or does now
                let half = 0.5 * 3f64.sqrt() * slot.size();
                let mut look = |p: P3| {
                    let (from, most) = pulled(&rule, &pulls, p);
                    let (was, is) = (
                        probe.value(p),
                        comes(ground, &mut probe, apart.get(most), [p, from], slot.fine),
                    );
                    was * is <= 0.0 || was != is && was.abs().min(is.abs()) <= half
                };
                let corner = |i: usize| slot.corner([0, 7, 56, 63, 448, 455, 504, 511][i]);
                let seen = look(slot.middle()) || (0..8).any(|i| look(corner(i)));
                // the brush can reach only into the middle of a side
                let reached = |i: usize| pulled(&rule, &pulls, slot.corner(i)).0 != slot.corner(i);
                if !seen && (probe.value(slot.middle()).abs() > half || !(0..MANY).any(reached)) {
                    return Ok(None);
                }
            }
            let (mut block, _) = Block::new(&now, slot, &mut probe, &rule);
            for (i, now) in block.now.iter_mut().enumerate() {
                let p = slot.corner(i);
                let (from, most) = pulled(&rule, &pulls, p);
                let free = block.free.get(i).map_or(1.0, |free| f64::from(*free));
                let from = if free < 1.0 {
                    add(p, scale(sub(from, p), free))
                } else {
                    from
                };
                if from != p {
                    *now = comes(ground, &mut probe, apart.get(most), [p, from], slot.fine) as f32;
                }
            }
            probe.check()?;
            Ok((has || block.now[..] != block.start[..]).then_some(block))
        })?;
        let made = slots.into_iter().zip(made);
        let blocks = made.filter_map(|(slot, block)| Some((slot, Arc::new(block?))));
        self.now = Now::new(&self.now.ground, &Arc::new(blocks.collect()));
        Ok(())
    }
}

/// A tile whose sides say the same as the first of those that meet there. None where it is that itself.
fn agreed(blocks: &Blocks, slot: Slot) -> Option<Block> {
    let own = &blocks[&slot];
    let mut new: Option<(Block, Vec<f32>)> = None;
    for i in border() {
        let p = slot.corner(i);
        let others = std::iter::once(Slot::of(p, slot.fine)).chain(touching(p, slot.fine));
        let first = others.filter(|o| blocks.contains_key(o)).min().unwrap_or(slot);
        if first != slot {
            let (from, low) = (&blocks[&first], first.low());
            let j = (0..3).fold(0, |j, k| 8 * j + ((p[k] - low[k]) / slot.cell()).round() as usize);
            let (block, start) = new.get_or_insert_with(|| (Block::clone(own), own.start.to_vec()));
            start[i] = from.start[j];
            block.take(i, from, j);
        }
    }
    let (mut block, start) = new?;
    block.start = start.into();
    Some(block)
}

/// What is at a place where something else came by a pull.
fn comes(ground: &Ground, probe: &mut Look, apart: Option<&Option<Apart>>, [p, from]: [P3; 2], fine: i32) -> f64 {
    let soft = (long(sub(from, p)) / crate::clay::cell(fine)).min(1.0);
    match apart {
        Some(Some(apart)) => apart.joined(p, from, |p| ground.value(probe, p, fine, 0.0)),
        _ => ground.value(probe, from, fine, soft),
    }
}

/// Where that came from which was pulled here, and by which of them the most. A long pull is done in steps so short that nothing folds over itself: in each, a
/// place goes along by how much of the brush reaches where it was, and the brush goes along whole.
fn pulled(rule: &Rule, pulls: &[Press], p: P3) -> (P3, usize) {
    let mut whole = [0.0; 3];
    let (mut most, mut sum, mut which) = (0f64, 0f64, 0);
    for (n, press) in pulls.iter().enumerate() {
        if rule.does != Does::Grab {
            let by = turned(rule, press, p);
            let far = long(by);
            whole = add(whole, scale(by, far));
            which = if far > most { n } else { which };
            (most, sum) = (most.max(far), sum + far);
            continue;
        }
        let far = long(way(&press.dab.frame, press.step)) / press.dab.radius;
        let steps = (far / 0.2).ceil().max(1.0);
        let step = scale(press.step, 1.0 / steps);
        let strength = press.dab.strength;
        let mut at = p;
        for k in (0..steps as u32).rev() {
            // the brush as it stood at the beginning of this step
            let stood = scale(step, f64::from(k));
            let reaches = |x: P3| strength * press.dab.reaches(sub(x, stood));
            let mut from = at;
            for _ in 0..12 {
                let next = sub(at, scale(step, reaches(from)));
                let still = next == from;
                from = next;
                if still {
                    break;
                }
            }
            at = from;
        }
        let by = sub(at, p);
        let far = long(by);
        whole = add(whole, scale(by, far));
        which = if far > most { n } else { which };
        (most, sum) = (most.max(far), sum + far);
    }
    // where two copies meet, as much as the stronger one, in between their ways
    let from = if sum > 0.0 { add(p, scale(whole, 1.0 / sum)) } else { p };
    (from, which)
}

/// The way to where that came from which *Rotate* or *Pose* turned here. A turn keeps how far a place is from the middle of the
/// brush, and with it how much of the brush reaches it, so this is exact.
fn turned(rule: &Rule, press: &Press, p: P3) -> P3 {
    let dab = &press.dab;
    let weight = dab.reaches(p) * dab.strength * rule.sign;
    if weight == 0.0 {
        return [0.0; 3];
    }
    let step = press.here;
    let along = [step[0], step[1], 0.0];
    // what is pushed to one side turns about the axis across it, which lies in the surface
    let (axis, angle) = if rule.does == Does::Rotate {
        ([0.0, 0.0, 1.0], long(along) / dab.radius)
    } else {
        let Some(along) = unit(along) else { return [0.0; 3] };
        ([-along[1], along[0], 0.0], long(step) / dab.radius)
    };
    let here = way(&dab.frame, sub(p, dab.at));
    let (sin, cos) = (-angle * weight).sin_cos();
    let side = across(axis, here);
    let lies = scale(axis, dot(axis, here) * (1.0 - cos));
    let from = add(add(scale(here, cos), scale(side, sin)), lies);
    press.there(sub(from, here))
}

/// What a rule sees of the tile it works on.
struct Site<'a> {
    slot: Slot,
    now: &'a Now,
    own: &'a Block,
    block: &'a mut Block,
    around: OnceCell<Around>,
    probe: Look<'a>,
    all: &'a [Press],
    /// How far each dab goes toward what it is after.
    parts: &'a [f64],
    /// How much of each dab reaches the place.
    weights: Vec<f64>,
}

impl Site<'_> {
    /// Whether any dab does something at a corner that is in its reach. Works out by how much.
    fn reached(&mut self, rule: &Rule, i: usize) -> bool {
        if self.weights.iter().all(|w| *w == 0.0) {
            return false;
        }
        let p = self.slot.corner(i);
        let mut weights = std::mem::take(&mut self.weights);
        let (own, cell) = (&self.own.now, self.slot.cell());
        // working out which way it faces takes longer than all the rest
        let slope = (!rule.reads_last()).then(|| self.around().slope(own, i, cell));
        let bend = || (self.around().middle(own, i) - f64::from(own[i])) / cell;
        for (press, weight) in self.all.iter().zip(&mut weights).filter(|(_, w)| **w > 0.0) {
            *weight *= slope.map_or(1.0, |slope| press.dab.faces(slope)) * rule.left(press, p, bend);
        }
        self.weights = weights;
        self.weights.iter().any(|w| *w > 0.0)
    }

    /// The dab that reaches a place the most.
    fn most(&self) -> usize {
        let all = self.weights.iter().enumerate();
        let best = all.fold((0, 0.0), |best, (i, w)| if *w > best.1 { (i, *w) } else { best });
        best.0
    }

    /// As [`Now::way_at`], most often in this tile.
    fn way_at(&self, p: P3) -> P3 {
        let (low, cell) = (self.slot.low(), self.slot.cell());
        let on: P3 = std::array::from_fn(|k| (p[k] - low[k]) / cell);
        if on.iter().all(|x| (0.0..=7.0).contains(x)) {
            ways_between(self.own, on)
        } else {
            self.now.way_at(p)
        }
    }

    fn around(&self) -> &Around {
        self.around.get_or_init(|| self.now.around(self.slot, &|b| &b.now))
    }

    fn slope(&self, i: usize) -> P3 {
        self.around().slope(&self.own.now, i, self.slot.cell())
    }
}

impl Rule {
    /// How much of each dab may reach each corner of a tile, one corner after the other. Nothing where the stroke has its full
    /// strength by now and does nothing else.
    fn weights(&self, all: &[Press], slot: Slot, own: &Block) -> Vec<f64> {
        let ends = !self.build_up && matches!(self.does, Does::Draw | Does::Inflate | Does::Randomize);
        let mut weights = Vec::with_capacity(MANY * all.len());
        let strongest = all.iter().map(|press| press.dab.strength).fold(0.0, f64::max);
        for (i, laid) in own.laid.iter().enumerate() {
            if ends && f64::from(*laid) >= strongest {
                weights.resize(weights.len() + all.len(), 0.0);
                continue;
            }
            let p = slot.corner(i);
            let free = own.free(i);
            weights.extend(all.iter().map(|press| free * self.reach(press, p)));
            let here = weights.len() - all.len()..;
            let lacks = |(press, weight): (&Press, &f64)| press.dab.strength * weight > f64::from(*laid);
            if ends && !all.iter().zip(&weights[here.clone()]).any(lacks) {
                weights[here].fill(0.0);
            }
        }
        weights
    }

    /// The new value of a corner under a dab.
    fn press(&self, site: &mut Site, i: usize) -> f32 {
        let most = site.most();
        let press = &{ site.all }[most];
        let (dab, weight, part) = (&press.dab, site.weights[most], site.parts[most]);
        let old = f64::from(site.own.now[i]);
        let p = site.slot.corner(i);
        // what adds up goes by how much was laid here before
        let before = f64::from(site.own.laid[i]);
        let mut laid = self.quick() * weight * dab.strength * dab.flow * dab.share;
        if !self.build_up {
            laid = laid.min(dab.strength * weight - before).max(0.0);
        }
        let high = self.sign * self.height * dab.radius;
        let lays = |site: &mut Site| site.block.laid[i] = (before + laid) as f32;
        let up = |slope: P3| way(&press.slope, slope);
        // how far it is out of a surface that faces this way, in the brush's own space: how steep the values are by now says nothing
        let out = |slope: P3| unit(slope).map_or(0.0, |slope| long(up(slope)));
        let new = match self.does {
            Does::Inflate => {
                lays(site);
                old - laid * high * out(site.slope(i))
            }
            Does::Clay => {
                lays(site);
                let level = press.plane.over(p) - laid * high * press.longest();
                let gets = laid * high * up(site.slope(i))[2];
                // hollows fill sooner than the rest rises
                let hollow = if self.sign > 0.0 {
                    (old - level).max(0.0)
                } else {
                    (old - level).min(0.0)
                };
                // by the square: this goes on anew with each dab, and a brush with a steep rim would leave each rim
                old - gets - 0.5 * weight * weight * part * hollow
            }
            Does::Flatten => old + weight * part * (press.plane.over(p) - old),
            Does::Fill | Does::Scrape => {
                let to = press.plane.over(p) - old;
                let fills = (self.does == Does::Fill) == (self.sign > 0.0);
                old + weight * part * if fills { to.min(0.0) } else { to.max(0.0) }
            }
            Does::MultiplaneScrape => {
                let (out, on) = (press.plane.out, press.step);
                let Some(side) = unit(across(out, on)) else {
                    return old as f32; // which way a ridge goes is known from the second dab on
                };
                let (sin, cos) = self.lean.sin_cos();
                let (high, aside) = (cos * press.plane.over(p), sin * dot(sub(p, press.plane.at), side).abs());
                // a ridge along the stroke, or turned round, a valley
                let to = high + self.sign * aside - old;
                old + weight * part * if self.sign > 0.0 { to.max(0.0) } else { to.min(0.0) }
            }
            Does::Randomize => {
                lays(site);
                let size = self.grain_size * dab.radius * press.longest();
                let bump = 2.0 * noise(p.map(|x| x / size)) - 1.0;
                old - laid * high * bump * long(up(site.slope(i)))
            }
            Does::Thickness => {
                lays(site);
                old - self
                    .lacks(site, i, press.longest())
                    .min(laid * high.abs() * press.longest())
            }
            Does::Boolean => {
                let solid = press.solid(self.solid, p);
                let near = solid.min(f64::from(site.own.added[i]));
                site.block.added[i] = near as f32;
                let start = self.sign * f64::from(site.own.start[i]);
                let seam = 4.0 * self.seam * dab.radius / SOLID * press.longest();
                let soft = (1.0 - (start - near).abs() / seam.max(1e-12)).max(0.0);
                let new = self.sign * (start.min(near) - 0.25 * seam * soft * soft);
                let (free, start) = (site.own.free(i), f64::from(site.own.start[i]));
                if free < 1.0 { start + free * (new - start) } else { new }
            }
            Does::Project => {
                let Some(onto) = &site.own.onto else { return old as f32 };
                let to = f64::from(onto[i]);
                // by where the surface was when the stroke began, or it would come nearer bit by bit and go on
                let far = (to - f64::from(site.own.start[i])).abs();
                let most = self.distance * dab.radius * press.longest();
                let near = ((1.0 - far / most) / 0.2).clamp(0.0, 1.0);
                let step = to - old;
                let goes = if step > 0.0 { self.goes[0] } else { self.goes[1] };
                let by = if goes { near * near * (3.0 - 2.0 * near) } else { 0.0 };
                let by = weight * part * by;
                // the folds of the shape below are not those of the other, also where both are as far away
                if step != 0.0 {
                    let all = &mut site.block.whole;
                    all.resize(MANY, 0.0);
                    all[i] += by as f32 * (1.0 - all[i]);
                }
                old + by * step
            }
            Does::Erase => old + weight * part * (f64::from(site.own.base[i]) - old),
            Does::Draw
            | Does::Crease
            | Does::Pinch
            | Does::Nudge
            | Does::SnakeHook
            | Does::Twist
            | Does::Blob
            | Does::Thumb
            | Does::Gather => {
                return self.moves(site, i, laid);
            }
            // they go another way
            Does::Smooth
            | Does::Edge
            | Does::Relax
            | Does::Fillet
            | Does::Grab
            | Does::Rotate
            | Does::Pose
            | Does::Carry => old,
        };
        new as f32
    }

    /// Whether no dab looks at what the ones before it made of the values, so that they are read all at once when someone asks for the clay:
    /// that costs more than all else that a large dab does.
    pub(crate) fn reads_last(&self) -> bool {
        let ends = matches!(self.does, Does::Draw | Does::Crease) && !self.build_up;
        ends && self.all_around && self.auto_smooth == 0.0 && self.cavity == 0.0
    }

    /// Where that comes from which a dab moves here, and what is there.
    fn moves(&self, site: &mut Site, i: usize, laid: f64) -> f32 {
        let p = site.slot.corner(i);
        let high = |dab: &Dab| laid * self.sign * self.height * dab.radius;
        let (mut by, mut sum) = ([0.0; 3], 0f64);
        for (press, weight) in site.all.iter().zip(&site.weights).filter(|(_, w)| **w > 0.0) {
            let dab = &press.dab;
            let [x, y, _] = way(&dab.frame, sub(p, dab.at));
            let share = self.quick() * weight * dab.strength * dab.flow * dab.share;
            let step = match self.does {
                Does::Draw => press.there([0.0, 0.0, -high(dab)]),
                Does::Crease => press.there([x * self.pinch * share, y * self.pinch * share, high(dab)]),
                Does::Pinch => press.there([x, y, 0.0].map(|x| x * self.sign * share)),
                Does::Blob => press.there([x, y, 0.0].map(|x| -x * self.pinch * self.sign * share)),
                Does::Gather => {
                    let along = unit(press.here).unwrap_or_default();
                    press.there(scale(along, self.sign * share * (x * along[0] + y * along[1])))
                }
                Does::Nudge | Does::SnakeHook => scale(press.step, -weight * dab.strength),
                Does::Thumb => scale(press.step, -0.5 * weight * dab.strength),
                Does::Twist => press.there([y, -x, 0.0].map(|x| x * self.sign * share)),
                _ => [0.0; 3],
            };
            by = add(by, scale(step, *weight));
            sum += weight;
        }
        // where copies meet, in between their ways
        let by = scale(by, 1.0 / sum);
        let from = add(p, by);
        // the ways of this stroke so far, read where this one comes from
        let way_so_far = add(by, site.way_at(from));
        site.block.moved[i] = way_so_far.map(|x| x as f32);
        if matches!(self.does, Does::Draw | Does::Crease) {
            site.block.laid[i] += laid as f32;
        }
        if self.reads_last() {
            site.block.unread.resize(MANY, false);
            site.block.unread[i] = true;
            return site.own.now[i];
        }
        let mut value = site.now.ground.moved(&mut site.probe, site.slot, p, way_so_far);
        if matches!(self.does, Does::Blob | Does::Thumb) {
            let most = site.most();
            let press = &{ site.all }[most];
            let adds = match self.does {
                Does::Blob => -high(&press.dab) * unit(site.slope(i)).map_or(0.0, |s| long(way(&press.slope, s))),
                // it is flattened under the thumb
                _ => 0.5 * site.weights[most] * site.parts[most] * (press.plane.over(p) - f64::from(site.own.now[i])),
            };
            let added = f64::from(site.own.added[i]) + adds;
            site.block.added[i] = added as f32;
            site.block.laid[i] += laid as f32;
            value += added;
        }
        value as f32
    }
}

impl Rule {
    /// How much is missing on this side of the wall under a place.
    fn lacks(&self, site: &mut Site, i: usize, longest: f64) -> f64 {
        const STEPS: u32 = 16;
        let (old, cell, wall) = (f64::from(site.own.now[i]), site.slot.cell(), self.wall * longest);
        // what is far from the surface is not kept
        let near = (3.0 - old.abs() / (2.0 * cell)).clamp(0.0, 1.0);
        let slope = site.slope(i);
        let steep = long(slope);
        if near == 0.0 || steep < 0.1 {
            return 0.0;
        }
        let inward = scale(slope, -1.0 / steep);
        let on = add(site.slot.corner(i), scale(inward, old / steep));
        // from a bit outside, as the place on the skin is only about right
        let step = wall / f64::from(STEPS);
        let from = -2.0 * cell.max(step);
        let (mut before, mut into) = (0.0, None);
        for k in 0..3 * STEPS {
            let far = from + step * f64::from(k);
            let p = add(on, scale(inward, far));
            let value = site.now.over(p, &mut |p| site.probe.value(p));
            let value = value.unwrap_or_else(|| site.probe.value(p));
            let crosses = far - step * value / (value - before);
            match into {
                None if value < 0.0 => into = Some(if k > 0 { crosses } else { far }),
                Some(into) if value >= 0.0 => return near * 0.5 * (wall - (crosses - into)).max(0.0),
                Some(into) if far - into > wall => break,
                _ => {}
            }
            before = value;
        }
        0.0
    }
}

/// The way of what a brush moved, between the corners of a tile.
fn ways_between(block: &Block, on: P3) -> P3 {
    std::array::from_fn(|k| between(on, |i| f64::from(block.moved[i][k])))
}

impl Now {
    /// The way to where that came from which a brush brought to a place.
    fn way_at(&self, p: P3) -> P3 {
        let way = |slot: Slot| {
            let block = self.blocks.get(&slot)?;
            let low = slot.low();
            let on = std::array::from_fn(|k| ((p[k] - low[k]) / slot.cell()).clamp(0.0, 7.0));
            Some(ways_between(block, on))
        };
        self.find(p, way).unwrap_or([0.0; 3])
    }
}

impl Block {
    /// As it is when the stroke begins, or comes here. Says whether something beside it went on into it.
    fn new(now: &Now, slot: Slot, probe: &mut Look, rule: &Rule) -> (Block, bool) {
        let does = rule.does;
        let base = probe.base(slot).all;
        let tile = now.ground.clay.get(slot);
        let part = |w: &u16| (f64::from(*w) / f64::from(orrastra_field::Tile::ALL)) as f32;
        let whole: Vec<f32> = tile
            .and_then(|t| t.weights())
            .unwrap_or_default()
            .iter()
            .map(part)
            .collect();
        // what strokes left stands on the shape below, or on distances where that has none
        let mut off = probe.off(slot, &base);
        off.iter_mut().zip(&whole).for_each(|(off, whole)| *off *= 1.0 - whole);
        let value = |i: usize| {
            let left = 1.0 - f64::from(*whole.get(i).unwrap_or(&0.0));
            let laid = tile.map_or(0.0, |t| f64::from(t.corners()[i]));
            (left * f64::from(base[i]) + f64::from(*off.get(i).unwrap_or(&0.0)) + laid) as f32
        };
        let start: Arc<[f32]> = (0..MANY).map(value).collect();
        let free = now.ground.free(probe, slot, &start).unwrap_or_default();
        let mut block = Block {
            off,
            whole,
            now: start.to_vec(),
            unread: vec![],
            start,
            base,
            laid: vec![0.0; MANY],
            moved: vec![[0.0; 3]; if does.moves() { MANY } else { 0 }],
            added: match does {
                // no ball or cube yet is one as far away as can be
                Does::Boolean => vec![f32::MAX; MANY],
                _ if does.moves() => vec![0.0; MANY],
                _ => vec![],
            },
            onto: now.ground.below.onto().filter(|_| does == Does::Project).map(|onto| {
                let mut look = onto.look();
                // its edges lie anywhere between the corners
                (0..MANY)
                    .map(|i| look.distance(slot.corner(i), slot.fine, 1.0) as f32)
                    .collect()
            }),
            free,
        };
        if tile.is_some() || !now.any(slot.fine, [slot.at; 2]) {
            return (block, false);
        }
        // Beside what strokes left, the shape below says nothing of the surface that is there now. How far that is from it goes on
        // from the border, from the nearest the most.
        // And so goes on what was moved here so far.
        let mut known = vec![];
        for i in border() {
            let p = slot.corner(i);
            let base = f64::from(block.start[i]);
            known.push(if let Some(is) = now.worked(p, &|b| &b.now) {
                let was = now.worked(p, &|b| &b.start).unwrap_or(is);
                let laid = now.worked(p, &|b| &b.laid).unwrap_or_default();
                let (way, added) = if does.moves() {
                    (now.way_at(p), now.worked(p, &|b| &b.added).unwrap_or_default())
                } else {
                    ([0.0; 3], 0.0)
                };
                Some([was - base, is - base, laid, added, way[0], way[1], way[2]].map(|x| x as f32))
            } else if now.ground.clay.over(p).is_some() {
                let by = (now.ground.value(probe, p, slot.fine, 0.0) - base) as f32;
                Some([by, by, 0.0, 0.0, 0.0, 0.0, 0.0])
            } else {
                None
            });
        }
        let Some(all) = inward(&known) else {
            return (block, false);
        };
        if rule.reads_last() {
            block.unread = vec![true; MANY];
        }
        let mut start = block.start.to_vec();
        for (i, [was, is, laid, added, way @ ..]) in all.into_iter().enumerate() {
            // none of it goes on into what is masked
            let free = block.free(i) as f32;
            let (is, added, way) = (was + free * (is - was), free * added, way.map(|x| free * x));
            block.laid[i] = laid;
            if does.moves() {
                // it reads what was there, and only its way goes on
                if block.unread.is_empty() {
                    let moved = now.ground.moved(probe, slot, slot.corner(i), way.map(f64::from));
                    block.now[i] = (moved + f64::from(added)) as f32;
                }
                block.moved[i] = way;
                block.added[i] = added;
            } else {
                start[i] += was;
                block.now[i] += is;
            }
        }
        block.start = start.into();
        (block, true)
    }

    /// Has the same at one of its corners as another at one of its own.
    fn take(&mut self, i: usize, other: &Block, j: usize) {
        self.now[i] = other.now[j];
        if !self.unread.is_empty() || !other.unread.is_empty() {
            self.unread.resize(MANY, false);
            self.unread[i] = other.unread.get(j) == Some(&true);
        }
        self.laid[i] = other.laid[j];
        if !self.moved.is_empty() {
            self.moved[i] = other.moved[j];
        }
        if !self.added.is_empty() {
            self.added[i] = other.added[j];
        }
    }
}
