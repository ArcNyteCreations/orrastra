// SPDX-License-Identifier: GPL-3.0-or-later
//! Values that need more than their own row: what is nearest, a sum over a group, a place along a curve. Each is worked out for
//! all rows of a domain at once, the first time one of its columns is asked for.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_store::{Block, Bytes};

use crate::evaluator::{Evaluator, Numbers, Read};
use crate::formula::{Asked, Formula, Shared, ValueKind};
use crate::{Bench, Column, ColumnKind, Domain, Geometry, Rows};

/// Gives columns of numbers for all rows of a geometry's domain.
pub trait Look: Send + Sync {
    /// The columns, of the sizes that were promised to [`Formula::look`]. `asks` are the formulas it was given for that.
    fn look(&self, here: &Here, asks: &[Formula]) -> Result<Vec<Column>>;
}

impl<F: Fn(&Here, &[Formula]) -> Result<Vec<Column>> + Send + Sync> Look for F {
    fn look(&self, here: &Here, asks: &[Formula]) -> Result<Vec<Column>> {
        self(here, asks)
    }
}

type Known = Rc<RefCell<HashMap<(Shared<Asked>, Domain), Rc<Vec<Column>>>>>;

/// Where formulas are worked out: the rows of a domain of a geometry. Remembers what looks gave there.
pub struct Here<'a> {
    pub geometry: &'a Geometry,
    pub bench: &'a Bench,
    pub domain: Domain,
    known: Known,
}

impl<'a> Here<'a> {
    pub fn new(geometry: &'a Geometry, bench: &'a Bench, domain: Domain) -> Here<'a> {
        Here {
            geometry,
            bench,
            domain,
            known: Known::default(),
        }
    }

    /// Another domain of the same geometry.
    pub fn on(&self, domain: Domain) -> Here<'a> {
        Here {
            domain,
            known: self.known.clone(),
            ..*self
        }
    }

    pub fn rows(&self) -> &'a Rows {
        self.geometry.rows(self.domain)
    }

    pub fn many(&self) -> usize {
        self.rows().many() as usize
    }

    /// The numbers of a formula, row after row, all at once.
    pub fn read(&self, formula: &Formula) -> Result<Vec<f32>> {
        self.bench.needs(4 * formula.size() as u64 * self.rows().many())?;
        self.columns(std::slice::from_ref(formula))?[0].all()
    }

    /// The same for one that has `N` numbers.
    pub fn rows_of<const N: usize>(&self, formula: &Formula) -> Result<Vec<[f32; N]>> {
        let all = self.read(&formula.sized(N))?;
        Ok(all.as_chunks::<N>().0.to_vec())
    }

    /// Whole numbers.
    pub fn whole(&self, formula: &Formula) -> Result<Vec<i64>> {
        let all = self.read(&formula.sized(1))?;
        Ok(all.into_iter().map(|x| (f64::from(x) + 0.5).floor() as i64).collect())
    }

    /// Where the formula is not 0; everywhere without one.
    pub fn mask(&self, formula: Option<&Formula>) -> Result<Option<Vec<bool>>> {
        let Some(formula) = formula else { return Ok(None) };
        let all = self.read(&formula.to(ValueKind::Yes))?;
        Ok(Some(all.into_iter().map(|x| x > 0.5).collect()))
    }

    /// A column for each formula, block by block, with decimals whatever its kind.
    pub fn columns(&self, all: &[Formula]) -> Result<Vec<Column>> {
        self.work(all, false)
    }

    /// The same; `whole`: whole numbers and yes and no as whole numbers.
    pub(crate) fn work(&self, all: &[Formula], whole: bool) -> Result<Vec<Column>> {
        let is_whole = |f: &Formula| whole && matches!(f.kind(), ValueKind::Whole | ValueKind::Yes);
        let round: Vec<bool> = all.iter().map(is_whole).collect();
        let (rounded, store) = (round.clone(), self.bench.store.clone());
        let blocks: Vec<Vec<Block>> = self.each(all, move |_, made| {
            let put = made.iter().zip(&rounded).map(|(numbers, round)| {
                if !round {
                    return store.put(bytemuck::cast_slice(numbers));
                }
                let whole = numbers.iter().map(|x| (f64::from(*x) + 0.5).floor() as i64);
                store.put(bytemuck::cast_slice(&whole.collect::<Vec<i64>>()))
            });
            put.collect()
        })?;
        let column = |(k, f): (usize, &Formula)| {
            let kind = if round[k] {
                ColumnKind::Whole
            } else {
                ColumnKind::Real(f.size())
            };
            Column::from_blocks(kind, blocks.iter().map(|b| b[k].clone()).collect())
        };
        Ok(all.iter().enumerate().map(column).collect())
    }

    /// Does something with the numbers of each block, for which it gets the first row too.
    pub(crate) fn each<T: Send + 'static>(
        &self,
        all: &[Formula],
        with: impl Fn(u64, Vec<Vec<f32>>) -> Result<T> + Send + Sync + 'static,
    ) -> Result<Vec<T>> {
        all.iter().try_for_each(Formula::check)?;
        let evaluator = Evaluator::new(all, |name| self.geometry.has(self.domain, name));
        let reads = evaluator.reads.iter().map(|read| match read {
            Read::Attribute(name) => {
                let seen = self.geometry.seen_from(self.bench, self.domain, name)?;
                let seen = seen.expect("it was there a moment ago");
                ensure!(seen.kind != ColumnKind::Text, "{name} holds text, not numbers");
                Ok(seen)
            }
            Read::Look(asked, which) => Ok(self.looked(asked)?[*which].clone()),
        });
        let reads = reads.collect::<Result<Vec<Column>>>()?;
        let cuts = self.rows().cuts.clone();
        self.bench.job.share(cuts.blocks(), move |i| {
            let held = reads.iter().map(|c| c.hold(i)).collect::<Result<Vec<Loaded>>>()?;
            let inputs = held.iter().zip(&reads).map(|(held, column)| Numbers {
                numbers: held,
                size: column.size(),
            });
            let inputs: Vec<Numbers> = inputs.collect();
            let rows = cuts.of(i);
            let made = evaluator.run(rows.start, (rows.end - rows.start) as usize, cuts.rows(), &inputs);
            ensure!(
                // without stopping at the first, which is quicker
                made.iter().flatten().fold(true, |fine, x| fine & x.is_finite()),
                "a value is not a number or is infinite somewhere (a power that is too large?)"
            );
            with(rows.start, made)
        })
    }

    fn looked(&self, asked: &Shared<Asked>) -> Result<Rc<Vec<Column>>> {
        let id = (asked.clone(), self.domain);
        if let Some(known) = self.known.borrow().get(&id) {
            return Ok(known.clone());
        }
        let made = Rc::new(asked.0.how.look(self, &asked.0.asks)?);
        self.known.borrow_mut().insert(id, made.clone());
        Ok(made)
    }

    /// Numbers for all rows as a column, `size` for each.
    pub fn column(&self, numbers: Vec<f32>, size: usize) -> Result<Column> {
        assert_eq!(numbers.len(), self.many() * size, "numbers for each row");
        Column::make(self.bench, &self.rows().cuts, size, move |rows| {
            Ok(numbers[rows.start as usize * size..rows.end as usize * size].to_vec())
        })
    }

    /// The same from rows.
    pub fn from_rows<const N: usize>(&self, rows: Vec<[f32; N]>) -> Result<Column> {
        self.column(rows.into_flattened(), N)
    }
}

/// The numbers of one block, as they are or made ones with decimals.
pub enum Loaded {
    There(Arc<Bytes>),
    Made(Vec<f32>),
}

impl std::ops::Deref for Loaded {
    type Target = [f32];

    fn deref(&self) -> &[f32] {
        match self {
            Loaded::There(bytes) => bytemuck::cast_slice(bytes),
            Loaded::Made(all) => all,
        }
    }
}

/// What a formula gives on the first points, for who only wants to tell of it.
pub enum First {
    /// The same everywhere.
    Same(Vec<f32>),
    /// Another one on each point, made from these attributes. No numbers when the points are not known or it takes more than
    /// their own rows to say.
    Each(Option<Vec<f32>>, Vec<Arc<str>>),
}

impl Formula {
    /// Works it out on no more than so many points, and at most the first block. Takes no time.
    pub fn first(&self, on: Option<&Geometry>, many: usize) -> Result<First> {
        let has = |name: &str| on.is_none_or(|g| g.has(Domain::Point, name));
        let evaluator = Evaluator::new(std::slice::from_ref(self), has);
        if evaluator.is_same() {
            return Ok(First::Same(evaluator.run(0, 1, 1, &[]).remove(0)));
        }
        let name = |read: &Read| match read {
            Read::Attribute(name) => Some(name.clone()),
            Read::Look(..) => None,
        };
        let names: Vec<Arc<str>> = evaluator.reads.iter().filter_map(name).collect();
        let Some(rows) = on.map(|g| &g.points) else {
            return Ok(First::Each(None, names));
        };
        let own: Vec<&Column> = names.iter().filter_map(|name| rows.get(name)).collect();
        if own.len() < evaluator.reads.len() || own.iter().any(|c| c.kind == ColumnKind::Text) {
            return Ok(First::Each(None, names));
        }
        let many = (many as u64).min(crate::column::BLOCK).min(rows.many()) as usize;
        if many == 0 {
            return Ok(First::Each(Some(vec![]), names));
        }
        let held = own
            .iter()
            .map(|c| c.reals(0, |all| all[..many * c.size()].to_vec()))
            .collect::<Result<Vec<_>>>()?;
        let sizes = own.iter().map(|c| c.size());
        let inputs: Vec<Numbers> = held
            .iter()
            .zip(sizes)
            .map(|(numbers, size)| Numbers { numbers, size })
            .collect();
        let made = evaluator.run(0, many, rows.many(), &inputs).remove(0);
        Ok(First::Each(Some(made), names))
    }
}
