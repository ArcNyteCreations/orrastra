// SPDX-License-Identifier: GPL-3.0-or-later
//! Another place, size or material for a single copy, however deep it is in copies of copies. A copy is found by its way: the ids
//! of the copies it is in, from the outside in, and its own. Only the blocks its row is in are written anew.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, ensure};

use crate::copies::{AXES, NO_TURN, Turn, WHICH, both};
use crate::vector::{Vector, plus};
use crate::{Bench, Column, ColumnKind, Element, Geometry, Ids};

/// What becomes different about a copy.
#[derive(Clone, Debug)]
pub struct CopyChange {
    /// So far from where it stands, in the space of what holds it.
    pub moved: Vector,
    /// Turned about its own point, and sized before that along its own axes.
    pub turn: Turn,
    pub size: Vector,
    pub hidden: bool,
    /// What all its faces are of from now on.
    pub material: Option<Arc<str>>,
}

impl Geometry {
    /// The same with one copy changed. None when no copy has this way.
    pub fn with_copy_changed(&self, bench: &Bench, way: &[i64], change: &CopyChange) -> Result<Option<Geometry>> {
        let Some((id, further)) = way.split_first() else {
            return Ok(None);
        };
        if !self.may_have_copies() {
            return Ok(None);
        }
        let Some((block, k)) = self.row_of(bench, *id)? else {
            return Ok(None);
        };
        let copy = self.copies_in(block)?[k];
        let Some(thing) = copy.thing else { return Ok(None) };
        let mut new = self.clone();
        let old = &self.things[thing];
        let other = if !further.is_empty() {
            match old.with_copy_changed(bench, further, change)? {
                Some(other) => Some(other),
                None => return Ok(None),
            }
        } else if change.hidden {
            Some(Geometry::empty())
        } else if let Some(material) = &change.material {
            Some(old.all_of(bench, material, &mut HashMap::new())?)
        } else {
            None
        };
        if let Some(other) = other {
            let which = self.points.get(WHICH).expect("it has copies");
            let things = self.things.iter().cloned().chain([Arc::new(other)]);
            new.things = things.collect();
            let at = self.things.len();
            let which = match which.kind {
                ColumnKind::Whole => which.with(bench, block, |rows: &mut [i64]| rows[k] = at as i64)?,
                _ => which.with(bench, block, |rows: &mut [f32]| {
                    let size = rows.len() / self.points.cuts.of(block).count();
                    rows[k * size] = at as f32;
                })?,
            };
            new.points.set(WHICH, which);
        }
        if further.is_empty() && !change.hidden {
            let put = |rows: &mut [f32], to: Vector| {
                (0..3).for_each(|i| rows[3 * k + i] = to[i] as f32);
            };
            let place = self.points.get("P").expect("points have a place");
            let moved = plus(copy.place, change.moved, 1.0);
            new.points.set("P", place.with(bench, block, |rows| put(rows, moved))?);
            let sized = copy.turn.map(|row| std::array::from_fn(|i| row[i] * change.size[i]));
            let turn = both(&change.turn, &sized);
            for (row, name) in AXES.iter().enumerate() {
                let axis = match self.points.get(name).filter(|c| c.kind == ColumnKind::Real(3)) {
                    Some(axis) => axis.clone(),
                    None => Column::make(bench, &self.points.cuts, 3, move |rows| {
                        Ok(rows.flat_map(|_| NO_TURN[row].map(|x| x as f32)).collect::<Vec<f32>>())
                    })?,
                };
                new.points
                    .set(name, axis.with(bench, block, |rows| put(rows, turn[row]))?);
            }
        }
        Ok(Some(new))
    }

    /// In which block of the points the one with this id is, and where in it. The first, if several have it.
    fn row_of(&self, bench: &Bench, id: i64) -> Result<Option<(usize, usize)>> {
        let cuts = &self.points.cuts;
        if let Ids::Places = self.points.ids {
            let is_there = (0..cuts.rows() as i64).contains(&id);
            return Ok(is_there.then(|| {
                let block = cuts.block_of(id as u64);
                (block, id as usize - cuts.of(block).start as usize)
            }));
        }
        let of = self.clone();
        let found = bench.job.share(cuts.blocks(), move |i| {
            let ids = of.points.ids.block(&of.points.cuts, i)?;
            Ok(ids.iter().position(|one| *one == id).map(|k| (i, k)))
        })?;
        Ok(found.into_iter().flatten().next())
    }

    /// With all faces of this material, also those of the things in it.
    fn all_of(
        &self,
        bench: &Bench,
        material: &Arc<str>,
        known: &mut HashMap<*const Geometry, Arc<Geometry>>,
    ) -> Result<Geometry> {
        let mut new = self.clone();
        let mut things = vec![];
        for thing in &*self.things {
            if let Some(known) = known.get(&Arc::as_ptr(thing)) {
                things.push(known.clone());
                continue;
            }
            let made = Arc::new(thing.all_of(bench, material, known)?);
            known.insert(Arc::as_ptr(thing), made.clone());
            things.push(made);
        }
        new.things = things.into();
        if self.faces.many() > 0 {
            let name = material.clone();
            let all = Column::texts(bench, &self.faces.cuts, move |rows| {
                Ok(rows.map(|_| name.clone()).collect())
            })?;
            new.faces.set("material", all);
        }
        Ok(new)
    }

    /// The id of the copy of a thing that stands nearest to a place, among those turned nearly so. None when no copy is there.
    pub fn copy_near(&self, bench: &Bench, thing: usize, place: Vector, turn: &Turn) -> Result<Option<i64>> {
        ensure!(self.may_have_copies(), "it has no copies");
        let (of, turn) = (self.clone(), *turn);
        let found = bench.job.share(self.points.cuts.blocks(), move |i| {
            let copies = of.copies_in(i)?;
            let far = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>();
            let all = copies.iter().enumerate().filter(|(_, copy)| copy.thing == Some(thing));
            let all = all.map(|(k, copy)| {
                let off = far(&copy.place, &place) + far(copy.turn.as_flattened(), turn.as_flattened());
                (off, k)
            });
            let Some((off, k)) = all.min_by(|a, b| a.0.total_cmp(&b.0)) else {
                return Ok(None);
            };
            Ok(Some((off, of.points.ids.block(&of.points.cuts, i)?[k])))
        })?;
        let best = found.into_iter().flatten().min_by(|a, b| a.0.total_cmp(&b.0));
        Ok(best.map(|(_, id)| id))
    }
}

impl Column {
    /// With other rows in one block.
    fn with<T: Element>(&self, bench: &Bench, block: usize, change: impl FnOnce(&mut [T])) -> Result<Column> {
        let mut rows = self.block(block, |rows: &[T]| rows.to_vec())?;
        change(&mut rows);
        let mut blocks = self.blocks().to_vec();
        blocks[block] = bench.store.put(bytemuck::cast_slice(&rows))?;
        Ok(Column::from_blocks(self.kind, blocks))
    }
}
