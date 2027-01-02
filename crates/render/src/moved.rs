// SPDX-License-Identifier: GPL-3.0-or-later
//! How things moved between two pictures, and where what one shows is in the other: the other half of shaders/moved.slang.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use orrastra_field::V3;
use orrastra_gpu::{Buffer, Card, Compute, Turns};

use crate::camera::View;
use crate::paths::GIVEN;
use crate::placed::{sent, undone};
use crate::subject::{Form, Rows, Subject, Thing};
use crate::tracer::{Strips, begun, took};

/// How things got from where they are in one subject to where they are in another.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moved {
    /// By [`Thing::id`]: from the world to the world, and the id it has there. None when nobody knows. Empty when nothing moved at all.
    all: Vec<Option<(Rows, u32)>>,
}

/// `Move` in shaders/moved.slang.
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct MoveOnCard {
    rows: [[f32; 4]; 3],
    id: u32,
    spare: [u32; 3],
}

/// `Moved` in shaders/moved.slang.
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct MovedOnCard {
    /// The address of what [`Moved::on_card`] gives.
    pub all: u64,
    pub aside: V3,
    pub many: u32,
}

const STILL: Rows = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

/// From one place to another. Not of numbers for something flat.
fn way(from: &Rows, to: &Rows) -> Rows {
    let back = undone(from);
    to.map(|row| {
        let turn = [0, 1, 2].map(|c| (0..3).map(|k| row[k] * back[k][c]).sum::<f64>());
        let at = row[3] - (0..3).map(|k| turn[k] * from[k][3]).sum::<f64>();
        [turn[0], turn[1], turn[2], at]
    })
}

/// Whether this brings a place there, as exactly as the card tells places apart.
fn brings(way: &Rows, from: &Rows, to: &Rows) -> bool {
    (0..3).all(|r| {
        let long = to[r][..3].iter().map(|x| x.abs()).sum::<f64>();
        (0..4).all(|c| {
            let moved = (0..3).map(|k| way[r][k] * from[k][c]).sum::<f64>() + if c == 3 { way[r][3] } else { 0.0 };
            let off = if c == 3 { 1e-5 } else { 1e-6 * long + 1e-12 };
            (moved - to[r][c]).abs() <= off
        })
    })
}

/// The things of each id, in the order they have.
fn by_id(subject: &Subject) -> Vec<&Thing> {
    let mut all: Vec<&Thing> = subject.things.iter().collect();
    if !all.is_sorted_by_key(|t| t.id) {
        all.sort_by_key(|t| t.id);
    }
    all
}

impl Moved {
    /// The things of an id go together: when they moved in different ways, or some are new, nobody knows how that id moved. Neither when its
    /// form is another one; forms are only compared by where they are kept.
    pub fn between(now: &Subject, then: &Subject) -> Moved {
        if std::ptr::eq(now, then) {
            return Moved::default();
        }
        let (here, there) = (by_id(now), by_id(then));
        let random = |of: &Subject, id: u32| of.objects.get(id as usize).map(|o| o.random.to_bits());
        // an object that comes or goes shifts the ids of others, but each keeps its chance
        let mut moved_on = None;
        let mut called = |id: u32| {
            let chance = random(now, id);
            if chance == random(then, id) {
                return Some(id);
            }
            let known = moved_on.get_or_insert_with(|| {
                let mut known = HashMap::<u32, Option<u32>>::new();
                for (i, object) in then.objects.iter().enumerate() {
                    let entry = known.entry(object.random.to_bits());
                    entry.and_modify(|k| *k = None).or_insert(Some(i as u32));
                }
                known
            });
            *known.get(&chance?)?
        };
        // how these moved nobody asks yet: only plain views have them
        let mut still = now.crowds == then.crowds && now.larges == then.larges;
        let mut all = vec![];
        for group in here.chunk_by(|a, b| a.id == b.id) {
            let id = group[0].id;
            let to = called(id).and_then(|to| {
                let from = there.partition_point(|t| t.id < to);
                let others = &there[from..];
                let others = &others[..others.partition_point(|t| t.id == to)];
                let form = |t: &Thing, of: &Subject| of.forms.get(t.form as usize).map(Arc::as_ptr);
                let mut both = group.iter().zip(others);
                if group.len() != others.len() || !both.all(|(a, b)| form(a, now) == form(b, then)) {
                    return None;
                }
                let mut both = group.iter().zip(others);
                if both.clone().all(|(a, b)| a.place == b.place) {
                    return Some((STILL, to));
                }
                let way = way(&group[0].place, &others[0].place);
                both.all(|(a, b)| brings(&way, &a.place, &b.place)).then_some((way, to))
            });
            still &= to == Some((STILL, id));
            let at = id as usize;
            if all.len() <= at {
                all.resize(at + 1, None);
            }
            all[at] = to;
        }
        if all.is_empty() && !still {
            all.push(None); // empty would say that nothing moved
        }
        Moved {
            all: if still { vec![] } else { all },
        }
    }

    /// For two pictures that are counted from these points. What comes beside it still lacks the address of the first.
    pub(crate) fn on_card(&self, from: [f64; 3], to: [f64; 3]) -> (Vec<MoveOnCard>, MovedOnCard) {
        let one = |one: &Option<(Rows, u32)>| {
            let (way, id) = one.unwrap_or(([[0.0; 4]; 3], u32::MAX));
            MoveOnCard {
                rows: std::array::from_fn(|r| {
                    let [x, y, z, at] = way[r];
                    let at = x * from[0] + y * from[1] + z * from[2] + at - to[r];
                    [x, y, z, at].map(|x| x as f32)
                }),
                id,
                spare: [0; 3],
            }
        };
        let told = MovedOnCard {
            all: 0,
            aside: std::array::from_fn(|k| (from[k] - to[k]) as f32),
            many: self.all.len() as u32,
        };
        (self.all.iter().map(one).collect(), told)
    }
}

impl Subject {
    /// What [`Moved::between`] needs of it. Forms that are the same as some of `before` become the very same ones, whoever made them anew.
    pub fn places(&self, before: Option<&Subject>) -> Subject {
        let box_of = |form: &Arc<Form>| [form.low, form.high].map(|p| p.map(f32::to_bits));
        let mut by_box = None;
        let mut known = |(i, form): (usize, &Arc<Form>)| {
            let before = before?;
            // most often it has the same number there
            if let Some(same) = before.forms.get(i).filter(|b| b.same(form)) {
                return Some(same.clone());
            }
            let by_box = by_box.get_or_insert_with(|| {
                let mut all = HashMap::<_, Vec<&Arc<Form>>>::new();
                for form in &before.forms {
                    all.entry(box_of(form)).or_default().push(form);
                }
                all
            });
            let same = by_box.get(&box_of(form))?.iter().find(|b| b.same(form));
            same.map(|form| Arc::clone(form))
        };
        Subject {
            forms: self
                .forms
                .iter()
                .enumerate()
                .map(|(i, form)| known((i, form)).unwrap_or_else(|| form.clone()))
                .collect(),
            things: self.things.clone(),
            crowds: self.crowds.clone(),
            larges: self.larges.clone(),
            objects: self.objects.clone(),
            ..Subject::default()
        }
    }
}

/// What a picture shows, for whoever looks for it in another one.
#[derive(Clone, Copy)]
pub struct Sight<'a> {
    pub view: &'a View,
    pub size: [u32; 2],
    pub subject: &'a Subject,
    /// [`crate::Given`] of each pixel, on the card.
    pub given: &'a Buffer,
}

/// Finds what one picture shows in another.
pub struct Finder {
    card: Arc<Card>,
    turns: Turns,
    find: Compute,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Finds {
    now: u64,
    then: u64,
    given: u64,
    given_then: u64,
    into: u64,
    moved: MovedOnCard,
    size: [u32; 2],
    size_then: [u32; 2],
    rows: [u32; 2],
}

/// How long a work may take, in milliseconds.
const WORK: f32 = 4.0;

impl Finder {
    pub fn new(card: &Arc<Card>) -> Result<Finder> {
        Ok(Finder {
            card: card.clone(),
            turns: Turns::of(card, 3)?,
            find: Compute::new(card, orrastra_gpu::code!("moved"), "find")?,
        })
    }

    /// Writes two numbers for each pixel of `now` into `into`, row by row: where in `then` what it shows is, in pixels from the upper left
    /// corner. Far below 0 where `then` doesn't show it or nobody knows. `goes` is asked before each work and may end it: then it gives false.
    /// The card may still be at it afterwards: what is sent to it next finds all of it.
    pub fn find(
        &mut self,
        now: &Sight,
        then: &Sight,
        into: &Buffer,
        goes: &mut dyn FnMut() -> Result<bool>,
    ) -> Result<bool> {
        let many = |size: [u32; 2]| u64::from(size[0]) * u64::from(size[1]);
        ensure!(
            now.given.bytes() >= many(now.size) * GIVEN
                && then.given.bytes() >= many(then.size) * GIVEN
                && into.bytes() >= many(now.size) * 8,
            "there are no such pictures"
        );
        let (moves, mut moved) =
            Moved::between(now.subject, then.subject).on_card(now.view.middle(), then.view.middle());
        let moves = sent(&self.card, &mut self.turns, bytemuck::cast_slice(&moves))?;
        moved.all = moves.address();
        let of = |sight: &Sight| sight.view.on_card(sight.view.middle(), sight.size);
        let views = sent(&self.card, &mut self.turns, bytemuck::cast_slice(&[of(now), of(then)]))?;
        let mut strips = Strips::new(now.size, WORK);
        while strips.from < now.size[1] {
            if !goes()? {
                self.turns.finish()?;
                return Ok(false);
            }
            let mut work = begun(&mut self.turns)?;
            let (rows, groups) = strips.next(took(work.times(), "find"));
            work.part("find");
            let told = Finds {
                now: views.address(),
                then: views.address() + views.bytes() / 2,
                given: now.given.address(),
                given_then: then.given.address(),
                into: into.address(),
                moved,
                size: now.size,
                size_then: then.size,
                rows,
            };
            work.compute(&self.find, &told, groups);
            work.send()?;
        }
        Ok(true)
    }
}
