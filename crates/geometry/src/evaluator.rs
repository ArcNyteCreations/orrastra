// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs formulas: as a list of steps on single numbers, each worked out once, for a few rows at a time.

use std::collections::HashMap;
use std::sync::Arc;

use crate::formula::{Asked, Compare, Formula, Math, MathTwo, Shared, Step, Term, steps};
use crate::noise::{SEEDS, noise};
use crate::row_math::{MOST, RowMath, random};

/// Formulas made ready to run: here, or by whoever goes through its lines, as the card does.
pub struct Evaluator {
    lines: Vec<Line>,
    /// How many numbers a row needs while it is worked out.
    wide: usize,
    pub(crate) reads: Vec<Read>,
    /// Where the numbers of each formula are at the end.
    outs: Vec<Vec<Source>>,
}

/// What has to be there before formulas can run.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum Read {
    Attribute(Arc<str>),
    /// A column that a look gives.
    Look(Shared<Asked>, usize),
}

/// One step on rows.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Line {
    pub what: What,
    pub from: Vec<Source>,
    /// Which places its answers go to.
    pub to: Vec<usize>,
}

/// Where a step gets a number from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// What an earlier step put into this place.
    Made(usize),
    /// The same everywhere, by its bits.
    Number(u32),
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum What {
    /// Number `k` of a row of what is read, as `size` numbers. [`Evaluator::attribute`] says what that is.
    Read {
        which: usize,
        size: usize,
        k: usize,
    },
    Place,
    Count,
    /// By the place of the row.
    Random,
    One(Math),
    Two(MathTwo),
    Compare(Compare),
    Choose,
    Row(RowMath),
}

/// The numbers of an attribute for the rows of a block, `size` for each.
#[derive(Clone, Copy)]
pub struct Numbers<'a> {
    pub numbers: &'a [f32],
    pub size: usize,
}

const BATCH: usize = 512; // rows at a time, so that all of them stay in the processor's own memory

/// Puts lines together, and each only once.
struct Maker {
    lines: Vec<Line>,
    known: HashMap<(What, Vec<Source>), Vec<Source>>,
    reads: Vec<Read>,
    made: usize,
}

impl Maker {
    fn read(&mut self, read: Read, size: usize) -> Vec<Source> {
        let known = self.reads.iter().position(|r| *r == read);
        let which = known.unwrap_or_else(|| {
            self.reads.push(read);
            self.reads.len() - 1
        });
        (0..size)
            .map(|k| self.line(What::Read { which, size, k }, vec![], 1)[0])
            .collect()
    }

    fn line(&mut self, what: What, from: Vec<Source>, many: usize) -> Vec<Source> {
        let id = (what, from);
        if let Some(known) = self.known.get(&id) {
            return known.clone();
        }
        let (what, from) = id.clone();
        let varies = matches!(
            what,
            What::Read { .. } | What::Place | What::Count | What::Random | What::Row(RowMath::Rays(_))
        );
        let line = Line {
            what,
            from,
            to: (self.made..self.made + many).collect(),
        };
        let outs = if !varies && line.from.iter().all(|f| matches!(f, Source::Number(_))) {
            // the same everywhere: done here, once
            let line = Line {
                to: (0..many).collect(),
                ..line
            };
            let mut work = vec![vec![0.0]; many];
            line.run(&mut work, Rows::default(), 0, 1, &[]);
            work.iter().map(|x| Source::Number(x[0].to_bits())).collect()
        } else {
            self.made += many;
            let outs = line.to.iter().map(|to| Source::Made(*to)).collect();
            self.lines.push(line);
            outs
        };
        self.known.insert(id, Vec::clone(&outs));
        outs
    }
}

impl Evaluator {
    /// `has` says which attributes there are; the others count as what a formula says for that.
    pub fn new(formulas: &[Formula], has: impl Fn(&str) -> bool) -> Evaluator {
        let mut maker = Maker {
            lines: vec![],
            known: HashMap::new(),
            reads: vec![],
            made: 0,
        };
        let mut places: HashMap<*const Term, Vec<Source>> = HashMap::new();
        for f in &steps(formulas) {
            let size = f.size();
            let at = |f: &Formula| &places[&Arc::as_ptr(f.term())];
            let one = |all: &[Source], k: usize| all[k.min(all.len() - 1)];
            let mut made = Vec::with_capacity(size);
            match &f.term().step {
                Step::Number(x) => made.extend(x[..size].iter().map(|x| Source::Number(x.to_bits()))),
                Step::Attribute(name, _) if has(name) => {
                    made = maker.read(Read::Attribute(name.clone()), size);
                }
                Step::Attribute(_, without) => made = at(without).clone(),
                Step::Place => made = maker.line(What::Place, vec![], 1),
                Step::Count => made = maker.line(What::Count, vec![], 1),
                Step::Random => {
                    let by = ["random", "id", "index"].into_iter().find(|name| has(name));
                    made = match by {
                        None => maker.line(What::Random, vec![], 1),
                        Some(name) => maker.read(Read::Attribute(name.into()), 1),
                    };
                    if by.is_some_and(|name| name != "random") {
                        made = maker.line(What::Row(RowMath::Random), made, 1);
                    }
                }
                Step::One(how, a) => {
                    for a in at(a) {
                        made.extend(maker.line(What::One(*how), vec![*a], 1));
                    }
                }
                Step::Two(how, a, b) => {
                    for k in 0..size {
                        let from = vec![one(at(a), k), one(at(b), k)];
                        made.extend(maker.line(What::Two(*how), from, 1));
                    }
                }
                Step::Compare(how, a, b) => {
                    made = maker.line(What::Compare(*how), vec![at(a)[0], at(b)[0]], 1);
                }
                Step::Choose(a, b, c) => {
                    let by = at(a)[0];
                    for k in 0..size {
                        let (yes, no) = (one(at(b), k), one(at(c), k));
                        match by {
                            Source::Number(x) => made.push(if f32::from_bits(x) != 0.0 { yes } else { no }),
                            _ if yes == no => made.push(yes),
                            by => made.extend(maker.line(What::Choose, vec![by, yes, no], 1)),
                        }
                    }
                }
                Step::Pick(a, i) => made.push(at(a)[*i]),
                Step::Join(all) => all.iter().for_each(|a| made.extend(at(a))),
                Step::Row(how, all) => {
                    let from: Vec<Source> = all.iter().flat_map(|a| at(a).iter().copied()).collect();
                    assert!(from.len() <= MOST, "a step on rows gets {MOST} numbers at the most");
                    made = maker.line(What::Row(how.clone()), from, size);
                }
                Step::Look(asked, which) => {
                    made = maker.read(Read::Look(asked.clone(), *which), size);
                }
            }
            places.insert(Arc::as_ptr(f.term()), made);
        }
        let outs: Vec<Vec<Source>> = formulas
            .iter()
            .map(|f| places[&Arc::as_ptr(f.term())].clone())
            .collect();
        Evaluator::placed(maker, outs)
    }

    /// The steps, in their order.
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// How many places they need.
    pub fn wide(&self) -> usize {
        self.wide
    }

    /// Where the numbers of each formula are at the end.
    pub fn outs(&self) -> &[Vec<Source>] {
        &self.outs
    }

    /// How many different things its steps read: [`Evaluator::run`] wants as many inputs, in this order.
    pub fn attributes(&self) -> usize {
        self.reads.len()
    }

    /// The name of the attribute that a [`What::Read`] reads. `None`: it is a look at the whole geometry.
    pub fn attribute(&self, which: usize) -> Option<&str> {
        match &self.reads[which] {
            Read::Attribute(name) => Some(name),
            Read::Look(..) => None,
        }
    }

    /// Whether every row gets the same.
    pub(crate) fn is_same(&self) -> bool {
        self.outs.iter().flatten().all(|out| matches!(out, Source::Number(_)))
    }

    /// Leaves out what nobody needs, and lets steps use the same place one after the other.
    fn placed(maker: Maker, mut outs: Vec<Vec<Source>>) -> Evaluator {
        let made = |from: &Source| match from {
            Source::Made(at) => Some(*at),
            Source::Number(_) => None,
        };
        let mut needed = vec![false; maker.made];
        outs.iter().flatten().filter_map(made).for_each(|at| needed[at] = true);
        let mut lines = vec![];
        for line in maker.lines.into_iter().rev() {
            if line.to.iter().any(|to| needed[*to]) {
                line.from.iter().filter_map(made).for_each(|at| needed[at] = true);
                lines.push(line);
            }
        }
        lines.reverse();
        // the last step that reads each number: after it, its place is free again
        let mut last = vec![0; maker.made];
        for (i, line) in lines.iter().enumerate() {
            line.to.iter().for_each(|to| last[*to] = i);
            line.from.iter().filter_map(made).for_each(|at| last[at] = i);
        }
        outs.iter()
            .flatten()
            .filter_map(made)
            .for_each(|at| last[at] = usize::MAX);
        let (mut at, mut free, mut wide) = (vec![0; maker.made], vec![], 0);
        for (i, line) in lines.iter_mut().enumerate() {
            let old: Vec<usize> = line.from.iter().filter_map(made).chain(line.to.clone()).collect();
            // where it writes is taken before anything it reads is let go of, so the two are never the same
            for to in &mut line.to {
                at[*to] = free.pop().unwrap_or_else(|| {
                    wide += 1;
                    wide - 1
                });
                *to = at[*to];
            }
            for from in &mut line.from {
                if let Source::Made(from) = from {
                    *from = at[*from];
                }
            }
            for old in old {
                if last[old] == i {
                    free.push(at[old]);
                    last[old] = usize::MAX; // once
                }
            }
        }
        for out in outs.iter_mut().flatten() {
            if let Source::Made(from) = out {
                *from = at[*from];
            }
        }
        // several attributes may have been needed for nothing
        let mut place = vec![None; maker.reads.len()];
        let mut reads = vec![];
        for line in &mut lines {
            if let What::Read { which, .. } = &mut line.what {
                *which = *place[*which].get_or_insert_with(|| {
                    reads.push(maker.reads[*which].clone());
                    reads.len() - 1
                });
            }
        }
        Evaluator {
            lines,
            wide,
            reads,
            outs,
        }
    }

    /// Works out these rows; `first` is the number of the first, `count` how many there are in all. `inputs` are what it reads,
    /// in the order of [`Evaluator::reads`]. Gives the numbers of each formula, row after row.
    pub fn run(&self, first: u64, rows: usize, count: u64, inputs: &[Numbers]) -> Vec<Vec<f32>> {
        let mut outs: Vec<Vec<f32>> = self.outs.iter().map(|out| vec![0.0; rows * out.len()]).collect();
        let mut work = vec![vec![0f32; BATCH.min(rows)]; self.wide];
        let all = Rows { first, count };
        for from in (0..rows).step_by(BATCH) {
            let many = BATCH.min(rows - from);
            for line in &self.lines {
                line.run(&mut work, all, from, many, inputs);
            }
            for (out, places) in outs.iter_mut().zip(&self.outs) {
                let size = places.len();
                for (k, place) in places.iter().enumerate() {
                    let out = out[from * size + k..].iter_mut().step_by(size).take(many);
                    match place {
                        Source::Made(at) => out.zip(&work[*at]).for_each(|(o, x)| *o = *x),
                        Source::Number(x) => out.for_each(|o| *o = f32::from_bits(*x)),
                    }
                }
            }
        }
        outs
    }
}

#[derive(Clone, Copy, Default)]
struct Rows {
    first: u64,
    count: u64,
}

/// Some rows of a number, or one for all of them.
#[derive(Clone, Copy)]
enum Operand<'a> {
    Rows(&'a [f32]),
    One(f32),
}

impl Line {
    /// The numbers of one step for some rows. They lie number by number, not row by row, so that the processor can do several
    /// rows at once.
    fn run(&self, work: &mut [Vec<f32>], rows: Rows, from: usize, many: usize, inputs: &[Numbers]) {
        if let What::Row(how) = &self.what {
            return self.run_rows(how, work, many);
        }
        let mut place = std::mem::take(&mut work[self.to[0]]); // it reads from others only
        let made = &mut place[..many];
        let part = |n: usize| match self.from[n] {
            Source::Made(at) => Operand::Rows(&work[at][..many]),
            Source::Number(x) => Operand::One(f32::from_bits(x)),
        };
        let row = |i: usize| rows.first + (from + i) as u64;
        match &self.what {
            What::Read { which, size, k } => {
                let input = inputs[*which];
                let all = &input.numbers[from * input.size..][..many * input.size];
                if input.size == 1 {
                    made.copy_from_slice(all);
                } else if *size > 1 && *k < input.size {
                    let all = all[*k..].iter().step_by(input.size);
                    made.iter_mut().zip(all).for_each(|(m, x)| *m = *x);
                } else if *size > 1 {
                    made.fill(0.0);
                } else {
                    let mean = |row: &[f32]| row.iter().sum::<f32>() / row.len() as f32;
                    let all = all.chunks_exact(input.size);
                    made.iter_mut().zip(all).for_each(|(m, row)| *m = mean(row));
                }
            }
            What::Place => made.iter_mut().enumerate().for_each(|(i, m)| *m = row(i) as f32),
            What::Count => made.fill(rows.count as f32),
            What::Random => made
                .iter_mut()
                .enumerate()
                .for_each(|(i, m)| *m = random(row(i) as i64)),
            What::One(how) => one(*how, made, part(0)),
            What::Two(how) => two(*how, made, part(0), part(1)),
            What::Compare(how) => compare(*how, made, part(0), part(1)),
            What::Choose => {
                let Operand::Rows(by) = part(0) else {
                    unreachable!("decided when it was made ready")
                };
                let of = |some: Operand<'_>, i: usize| match some {
                    Operand::Rows(all) => all[i],
                    Operand::One(x) => x,
                };
                let (yes, no) = (part(1), part(2));
                if let (Operand::Rows(yes), Operand::Rows(no)) = (yes, no) {
                    let all = by.iter().zip(yes.iter().zip(no));
                    let pick = |(m, (by, (yes, no))): (&mut f32, (&f32, (&f32, &f32)))| {
                        *m = if *by != 0.0 { *yes } else { *no }
                    };
                    made.iter_mut().zip(all).for_each(pick);
                } else {
                    let all = made.iter_mut().zip(by).enumerate();
                    all.for_each(|(i, (m, by))| *m = if *by != 0.0 { of(yes, i) } else { of(no, i) });
                }
            }
            What::Row(_) => unreachable!("done above"),
        }
        work[self.to[0]] = place;
    }

    fn run_noise(&self, work: &mut [Vec<f32>], many: usize) {
        const ROWS: usize = 16;
        for at in (0..many).step_by(ROWS) {
            let there = ROWS.min(many - at);
            let read = |n: usize| match self.from[n] {
                Source::Number(bits) => [f32::from_bits(bits); ROWS],
                Source::Made(from) => {
                    let mut all = [0.0; ROWS];
                    all[..there].copy_from_slice(&work[from][at..at + there]);
                    all
                }
            };
            let [time, octaves, seed, x, y, z] = std::array::from_fn(read);
            let mut keep =
                |k: usize, made: [f32; ROWS]| work[self.to[k]][at..at + there].copy_from_slice(&made[..there]);
            if self.to.len() == 1 {
                let [made] = noise([x, y, z], time, octaves, [seed]);
                keep(0, made);
            } else {
                let made = noise([x, y, z], time, octaves, SEEDS.map(|more| seed.map(|s| s + more)));
                (0..self.to.len()).for_each(|k| keep(k, made[k]));
            }
        }
    }

    fn run_rows(&self, how: &RowMath, work: &mut [Vec<f32>], many: usize) {
        if let RowMath::PointNoise = how {
            return self.run_noise(work, many);
        }
        let mut row = [0f32; MOST];
        for (x, from) in row.iter_mut().zip(&self.from) {
            if let Source::Number(bits) = from {
                *x = f32::from_bits(*bits);
            }
        }
        for i in 0..many {
            for (x, from) in row.iter_mut().zip(&self.from) {
                if let Source::Made(at) = from {
                    *x = work[*at][i];
                }
            }
            let made = how.run(&row[..self.from.len()]);
            for (to, x) in self.to.iter().zip(made) {
                work[*to][i] = x;
            }
        }
    }
}

#[inline]
fn each(made: &mut [f32], a: Operand, f: impl Fn(f32) -> f32) {
    match a {
        Operand::Rows(a) => made.iter_mut().zip(a).for_each(|(m, a)| *m = f(*a)),
        Operand::One(a) => made.fill(f(a)),
    }
}

#[inline]
fn each_two(made: &mut [f32], a: Operand, b: Operand, f: impl Fn(f32, f32) -> f32) {
    match (a, b) {
        (Operand::Rows(a), Operand::Rows(b)) => {
            made.iter_mut()
                .zip(a.iter().zip(b))
                .for_each(|(m, (a, b))| *m = f(*a, *b));
        }
        (Operand::Rows(a), Operand::One(b)) => made.iter_mut().zip(a).for_each(|(m, a)| *m = f(*a, b)),
        (Operand::One(a), Operand::Rows(b)) => made.iter_mut().zip(b).for_each(|(m, b)| *m = f(a, *b)),
        (Operand::One(a), Operand::One(b)) => made.fill(f(a, b)),
    }
}

fn one(how: Math, made: &mut [f32], a: Operand) {
    match how {
        Math::Negate => each(made, a, |a| -a),
        Math::Absolute => each(made, a, f32::abs),
        Math::Sign => each(made, a, |a| if a == 0.0 { 0.0 } else { a.signum() }),
        Math::Floor => each(made, a, f32::floor),
        Math::Ceil => each(made, a, f32::ceil),
        Math::Round => each(made, a, |a| (a + 0.5).floor()),
        Math::Fraction => each(made, a, |a| a - a.floor()),
        Math::Root => each(made, a, |a| a.max(0.0).sqrt()),
        Math::Exponent => each(made, a, |a| libm::expf(a.min(80.0))),
        Math::Logarithm => each(made, a, |a| libm::logf(a.max(1e-30))),
        Math::Sine => each(made, a, libm::sinf),
        Math::Cosine => each(made, a, libm::cosf),
        Math::Tangent => each(made, a, libm::tanf),
        Math::Arcsine => each(made, a, |a| libm::asinf(a.clamp(-1.0, 1.0))),
        Math::Arccosine => each(made, a, |a| libm::acosf(a.clamp(-1.0, 1.0))),
        Math::Arctangent => each(made, a, libm::atanf),
    }
}

fn two(how: MathTwo, made: &mut [f32], a: Operand, b: Operand) {
    match how {
        MathTwo::Add => each_two(made, a, b, |a, b| a + b),
        MathTwo::Subtract => each_two(made, a, b, |a, b| a - b),
        MathTwo::Multiply => each_two(made, a, b, |a, b| a * b),
        MathTwo::Divide => each_two(made, a, b, divided),
        MathTwo::Minimum => each_two(made, a, b, f32::min),
        MathTwo::Maximum => each_two(made, a, b, f32::max),
        MathTwo::Power => each_two(made, a, b, |a, b| libm::powf(a.max(1e-30), b)),
        MathTwo::Modulo => each_two(made, a, b, |a, b| a - b * divided(a, b).floor()),
        MathTwo::Arctangent => each_two(made, a, b, libm::atan2f),
    }
}

fn compare(how: Compare, made: &mut [f32], a: Operand, b: Operand) {
    macro_rules! is {
        ($f:expr) => {
            each_two(made, a, b, |a, b| f32::from(u8::from($f(a, b))))
        };
    }
    match how {
        Compare::Less => is!(|a, b| a < b),
        Compare::LessEqual => is!(|a, b| a <= b),
        Compare::Greater => is!(|a, b| a > b),
        Compare::GreaterEqual => is!(|a, b| a >= b),
        Compare::Equal => is!(|a, b| a == b),
        Compare::NotEqual => is!(|a, b| a != b),
        Compare::And => is!(|a, b| a != 0.0 && b != 0.0),
        Compare::Or => is!(|a, b| a != 0.0 || b != 0.0),
    }
}

/// 0 when divided by 0.
fn divided(a: f32, b: f32) -> f32 {
    if b == 0.0 { 0.0 } else { a / b }
}
