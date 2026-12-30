// SPDX-License-Identifier: GPL-3.0-or-later
//! What a value wire carries: not numbers, but how to get them for any row, from its place, its attributes and other
//! formulas. It is worked out where it is used, a block of rows at a time, with 32-bit numbers as in the old app and later
//! on the card.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, ensure};

/// What the numbers of a formula mean, which decides how one input takes the output of another kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Number,
    Whole,
    Yes,
    Vector,
    Color,
}

impl ValueKind {
    pub fn size(self) -> usize {
        match self {
            ValueKind::Number | ValueKind::Whole | ValueKind::Yes => 1,
            ValueKind::Vector | ValueKind::Color => 3,
        }
    }
}

/// Something done to one number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Math {
    Negate,
    Absolute,
    Sign,
    Floor,
    Ceil,
    /// Halves go up.
    Round,
    Fraction,
    /// 0 for negative numbers.
    Root,
    Exponent,
    Logarithm,
    Sine,
    Cosine,
    Tangent,
    Arcsine,
    Arccosine,
    Arctangent,
}

/// Something done to two numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MathTwo {
    Add,
    Subtract,
    Multiply,
    /// 0 when divided by 0.
    Divide,
    Minimum,
    Maximum,
    /// Of a number above 0.
    Power,
    /// With the sign of the second one.
    Modulo,
    Arctangent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Compare {
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Equal,
    NotEqual,
    And,
    Or,
}

/// A formula. A copy is the same one, and what is used twice in it is worked out once.
#[derive(Clone)]
pub struct Formula(Arc<Term>);

struct Term {
    step: Step,
    size: usize,
    kind: ValueKind,
    deep: usize,
}

enum Step {
    Number([f32; 3]),
    /// Of the row, and what counts where there is none of this name.
    Attribute(Arc<str>, [f32; 3]),
    Index,
    /// 0 to 1, always the same for the same `id` attribute, or the same number of a row without one.
    Random,
    One(Math, Formula),
    Two(MathTwo, Formula, Formula),
    Compare(Compare, Formula, Formula),
    /// The second where the first is not 0, else the third.
    Choose(Formula, Formula, Formula),
    /// One of several numbers.
    Pick(Formula, usize),
    Join([Formula; 3]),
}

impl Step {
    fn parts(&self) -> Vec<&Formula> {
        match self {
            Step::Number(_) | Step::Attribute(..) | Step::Index | Step::Random => vec![],
            Step::One(_, a) | Step::Pick(a, _) => vec![a],
            Step::Two(_, a, b) | Step::Compare(_, a, b) => vec![a, b],
            Step::Choose(a, b, c) | Step::Join([a, b, c]) => vec![a, b, c],
        }
    }
}

/// Of formulas inside formulas. The numbers a graph makes one after the other stay far below.
const DEEPEST: usize = 10_000;

impl Drop for Formula {
    /// Without calling itself for each formula inside another, for which a long one has too many.
    fn drop(&mut self) {
        if self.0.deep < 100 || Arc::strong_count(&self.0) > 1 {
            return;
        }
        let none = Arc::new(Term {
            step: Step::Index,
            size: 1,
            kind: ValueKind::Whole,
            deep: 0,
        });
        let mut left = vec![std::mem::replace(&mut self.0, none)];
        while let Some(term) = left.pop() {
            let Some(mut term) = Arc::into_inner(term) else {
                continue;
            };
            let step = std::mem::replace(&mut term.step, Step::Index);
            left.extend(step.parts().into_iter().map(|f| f.0.clone()));
        }
    }
}

impl From<&Formula> for Formula {
    fn from(other: &Formula) -> Formula {
        other.clone()
    }
}

impl From<f64> for Formula {
    fn from(x: f64) -> Formula {
        Formula::number(x)
    }
}

impl Formula {
    fn new(step: Step, size: usize, kind: ValueKind) -> Formula {
        let deep = 1 + step.parts().iter().map(|f| f.0.deep).max().unwrap_or(0);
        Formula(Arc::new(Term { step, size, kind, deep }))
    }

    pub fn number(x: f64) -> Formula {
        Formula::new(Step::Number([x as f32; 3]), 1, ValueKind::Number)
    }

    pub fn vector(v: [f64; 3]) -> Formula {
        Formula::new(Step::Number(v.map(|x| x as f32)), 3, ValueKind::Vector)
    }

    pub fn attribute(name: &str, kind: ValueKind, without: [f32; 3]) -> Formula {
        Formula::new(Step::Attribute(name.into(), without), kind.size(), kind)
    }

    /// Where a row is.
    pub fn place() -> Formula {
        Formula::attribute("P", ValueKind::Vector, [0.0; 3])
    }

    /// The number of a row: its attribute `index`, or its place among the others.
    pub fn index() -> Formula {
        Formula::new(Step::Index, 1, ValueKind::Whole)
    }

    pub fn random() -> Formula {
        Formula::new(Step::Random, 1, ValueKind::Number)
    }

    pub fn kind(&self) -> ValueKind {
        self.0.kind
    }

    pub fn size(&self) -> usize {
        self.0.size
    }

    /// Fails when it has become too long to work with.
    pub fn check(&self) -> Result<()> {
        ensure!(self.0.deep <= DEEPEST, "more than {DEEPEST} values build on each other");
        Ok(())
    }

    /// How an input of this kind takes it: a number fills a vector, a vector gives its average, a color its brightness.
    pub fn to(&self, kind: ValueKind) -> Formula {
        match (kind, self.kind()) {
            (a, b) if a == b => self.clone(),
            (ValueKind::Whole, ValueKind::Yes) => self.clone(),
            (ValueKind::Whole, _) => {
                let x = self.sized(1);
                let cut = x.is(Compare::GreaterEqual, 0.0).choose(&x.floor(), &x.math(Math::Ceil));
                cut.named(ValueKind::Whole)
            }
            (ValueKind::Yes, _) => self.sized(1).is(Compare::Greater, 0.0),
            _ => self.sized(kind.size()).named(kind),
        }
    }

    /// The same numbers, meant as something else.
    fn named(&self, kind: ValueKind) -> Formula {
        let zero = Formula::number(0.0);
        match self.size() {
            1 => Formula::new(Step::Pick(self.clone(), 0), 1, kind),
            _ => Formula::new(Step::Two(MathTwo::Add, self.clone(), zero), self.size(), kind),
        }
    }

    fn sized(&self, size: usize) -> Formula {
        match (self.size(), size) {
            (a, b) if a == b => self.clone(),
            (1, _) => Formula::join([self.clone(), self.clone(), self.clone()]),
            _ => {
                let [x, y, z] = [0, 1, 2].map(|i| self.pick(i));
                match self.kind() {
                    ValueKind::Color => x * 0.2126729 + y * 0.7151522 + z * 0.0721750,
                    _ => (x + y + z) / 3.0,
                }
            }
        }
    }

    pub fn join(all: [Formula; 3]) -> Formula {
        Formula::new(Step::Join(all.map(|f| f.sized(1))), 3, ValueKind::Vector)
    }

    pub fn pick(&self, i: usize) -> Formula {
        match &self.0.step {
            _ if self.size() == 1 => self.clone(),
            Step::Join(all) => all[i].clone(),
            _ => Formula::new(Step::Pick(self.clone(), i), 1, ValueKind::Number),
        }
    }

    pub fn math(&self, how: Math) -> Formula {
        Formula::new(Step::One(how, self.clone()), self.size(), self.kind())
    }

    pub fn floor(&self) -> Formula {
        self.math(Math::Floor)
    }

    pub fn abs(&self) -> Formula {
        self.math(Math::Absolute)
    }

    pub fn with(&self, how: MathTwo, other: impl Into<Formula>) -> Formula {
        let other = other.into();
        let bigger = if self.size() >= other.size() { self } else { &other };
        let (size, kind) = match bigger.size() {
            1 => (1, ValueKind::Number),
            n => (n, bigger.kind()),
        };
        Formula::new(Step::Two(how, self.clone(), other), size, kind)
    }

    pub fn min(&self, other: impl Into<Formula>) -> Formula {
        self.with(MathTwo::Minimum, other)
    }

    pub fn max(&self, other: impl Into<Formula>) -> Formula {
        self.with(MathTwo::Maximum, other)
    }

    pub fn is(&self, how: Compare, other: impl Into<Formula>) -> Formula {
        let (a, b) = (self.sized(1), other.into().sized(1));
        Formula::new(Step::Compare(how, a, b), 1, ValueKind::Yes)
    }

    /// `yes` where this is not 0, else `no`.
    pub fn choose(&self, yes: &Formula, no: &Formula) -> Formula {
        let size = yes.size().max(no.size());
        let kind = if yes.size() == size { yes.kind() } else { no.kind() };
        let all = Step::Choose(self.sized(1), yes.clone(), no.clone());
        Formula::new(all, size, kind)
    }
}

macro_rules! operator {
    ($($trait:ident $name:ident $how:ident)*) => {$(
        impl<T: Into<Formula>> std::ops::$trait<T> for Formula {
            type Output = Formula;
            fn $name(self, other: T) -> Formula {
                self.with(MathTwo::$how, other)
            }
        }

        impl<T: Into<Formula>> std::ops::$trait<T> for &Formula {
            type Output = Formula;
            fn $name(self, other: T) -> Formula {
                self.with(MathTwo::$how, other)
            }
        }
    )*};
}

operator!(Add add Add  Sub sub Subtract  Mul mul Multiply  Div div Divide);

/// Formulas as a list of steps, each worked out once, for a few rows at a time.
pub struct Evaluator {
    steps: Vec<Line>,
    /// How many numbers a row needs while it is worked out.
    wide: usize,
    /// The attributes it reads.
    pub reads: Vec<Arc<str>>,
    outs: Vec<(usize, usize)>, // where each result is, and its size
}

struct Line {
    what: What,
    /// Where the results of up to three steps before are, and their sizes.
    from: [(usize, usize); 3],
    to: usize,
    size: usize,
}

#[derive(Clone, Copy)]
enum What {
    Number([f32; 3]),
    Attribute(usize, [f32; 3]),
    Index(usize),
    Random(usize),
    One(Math),
    Two(MathTwo),
    Compare(Compare),
    Choose,
    Pick(usize),
    Join,
}

/// The numbers of an attribute for the rows of a block, `size` for each.
#[derive(Clone, Copy)]
pub struct Numbers<'a> {
    pub numbers: &'a [f32],
    pub size: usize,
}

const BATCH: usize = 512; // rows at a time, so that all of them stay in the processor's own memory

impl Evaluator {
    pub fn new(formulas: &[Formula]) -> Evaluator {
        // each step once, after those it needs
        let mut order: Vec<&Formula> = vec![];
        let mut places: HashMap<*const Term, usize> = HashMap::new();
        let mut left: Vec<(&Formula, bool)> = formulas.iter().rev().map(|f| (f, false)).collect();
        while let Some((f, ready)) = left.pop() {
            let id = Arc::as_ptr(&f.0);
            if places.contains_key(&id) {
                continue;
            }
            if ready {
                places.insert(id, order.len());
                order.push(f);
            } else {
                left.push((f, true));
                left.extend(f.0.step.parts().into_iter().rev().map(|p| (p, false)));
            }
        }
        // the last step that reads each result: after it, its place is free again
        let place = |f: &Formula| places[&Arc::as_ptr(&f.0)];
        let mut last = vec![0; order.len()];
        for (i, f) in order.iter().enumerate() {
            f.0.step.parts().into_iter().for_each(|p| last[place(p)] = i);
        }
        formulas.iter().for_each(|f| last[place(f)] = usize::MAX);
        let (mut free, mut wide): ([Vec<usize>; 4], usize) = (Default::default(), 0);
        let mut at: Vec<(usize, usize)> = vec![];
        let mut reads: Vec<Arc<str>> = vec![];
        let mut read = |name: &str| {
            reads.iter().position(|n| **n == *name).unwrap_or_else(|| {
                reads.push(name.into());
                reads.len() - 1
            })
        };
        let mut steps = vec![];
        for (i, f) in order.iter().enumerate() {
            let parts = f.0.step.parts();
            let mut from = [(0, 1); 3];
            for (slot, p) in from.iter_mut().zip(&parts) {
                *slot = at[place(p)];
            }
            let size = f.size();
            let to = free[size].pop().unwrap_or_else(|| {
                wide += size;
                wide - size
            });
            at.push((to, size));
            let mut done: Vec<usize> = parts.iter().map(|p| place(p)).filter(|p| last[*p] == i).collect();
            done.dedup();
            done.sort_unstable();
            done.dedup();
            for p in done {
                free[at[p].1].push(at[p].0);
            }
            let what = match &f.0.step {
                Step::Number(x) => What::Number(*x),
                Step::Attribute(name, without) => What::Attribute(read(name), *without),
                Step::Index => What::Index(read("index")),
                Step::Random => What::Random(read("id")),
                Step::One(how, _) => What::One(*how),
                Step::Two(how, ..) => What::Two(*how),
                Step::Compare(how, ..) => What::Compare(*how),
                Step::Choose(..) => What::Choose,
                Step::Pick(_, i) => What::Pick(*i),
                Step::Join(_) => What::Join,
            };
            steps.push(Line { what, from, to, size });
        }
        let outs = formulas.iter().map(|f| at[place(f)]).collect();
        Evaluator {
            steps,
            wide,
            reads,
            outs,
        }
    }

    /// Works out these rows; `first` is the number of the first. `inputs` are the attributes of [`Evaluator::reads`], none for
    /// one that isn't there. Gives the numbers of each formula, row after row.
    pub fn run(&self, first: u64, rows: usize, inputs: &[Option<Numbers>]) -> Vec<Vec<f32>> {
        let mut outs: Vec<Vec<f32>> = self.outs.iter().map(|(_, size)| vec![0.0; rows * size]).collect();
        let mut work = vec![0f32; self.wide * BATCH];
        for from in (0..rows).step_by(BATCH) {
            let many = BATCH.min(rows - from);
            for step in &self.steps {
                step.run(&mut work, first, from, many, inputs);
            }
            for (out, (at, size)) in outs.iter_mut().zip(&self.outs) {
                for k in 0..*size {
                    let numbers = &work[(at + k) * BATCH..][..many];
                    let out = out[from * size + k..].iter_mut().step_by(*size);
                    out.zip(numbers).for_each(|(o, x)| *o = *x);
                }
            }
        }
        outs
    }
}

impl Line {
    /// The numbers of one step for some rows. They lie number by number, not row by row, so that the processor can do several
    /// rows at once.
    fn run(&self, work: &mut [f32], first: u64, from: usize, many: usize, inputs: &[Option<Numbers>]) {
        let row = |i: usize| (first + (from + i) as u64) as i64;
        for k in 0..self.size {
            // A step may never write where it still reads, so what it makes is put together beside the rest.
            let mut made = [0f32; BATCH];
            let made = &mut made[..many];
            let part = |n: usize| {
                let (at, size) = self.from[n];
                &work[(at + k.min(size - 1)) * BATCH..][..many]
            };
            match self.what {
                What::Number(x) => made.fill(x[k]),
                What::Attribute(which, without) => match inputs[which] {
                    None => made.fill(without[k]),
                    Some(input) => {
                        let all = input.numbers[from * input.size..].chunks_exact(input.size);
                        made.iter_mut()
                            .zip(all)
                            .for_each(|(m, row)| *m = resized(row, self.size, k));
                    }
                },
                What::Index(which) => match inputs[which] {
                    Some(input) => {
                        let all = input.numbers[from * input.size..].chunks_exact(input.size);
                        made.iter_mut().zip(all).for_each(|(m, row)| *m = resized(row, 1, 0));
                    }
                    None => made.iter_mut().enumerate().for_each(|(i, m)| *m = row(i) as f32),
                },
                What::Random(which) => match inputs[which] {
                    Some(input) => {
                        let all = input.numbers[from * input.size..].chunks_exact(input.size);
                        made.iter_mut()
                            .zip(all)
                            .for_each(|(m, row)| *m = random(resized(row, 1, 0) as i64));
                    }
                    None => made.iter_mut().enumerate().for_each(|(i, m)| *m = random(row(i))),
                },
                What::One(how) => {
                    let each = made.iter_mut().zip(part(0));
                    macro_rules! each {
                        ($f:expr) => {
                            each.for_each(|(m, a)| *m = $f(*a))
                        };
                    }
                    match how {
                        Math::Negate => each!(|a: f32| -a),
                        Math::Absolute => each!(f32::abs),
                        Math::Sign => each!(|a: f32| if a == 0.0 { 0.0 } else { a.signum() }),
                        Math::Floor => each!(f32::floor),
                        Math::Ceil => each!(f32::ceil),
                        Math::Round => each!(|a: f32| (a + 0.5).floor()),
                        Math::Fraction => each!(|a: f32| a - a.floor()),
                        Math::Root => each!(|a: f32| a.max(0.0).sqrt()),
                        Math::Exponent => each!(|a: f32| libm::expf(a.min(80.0))),
                        Math::Logarithm => each!(|a: f32| libm::logf(a.max(1e-30))),
                        Math::Sine => each!(libm::sinf),
                        Math::Cosine => each!(libm::cosf),
                        Math::Tangent => each!(libm::tanf),
                        Math::Arcsine => each!(|a: f32| libm::asinf(a.clamp(-1.0, 1.0))),
                        Math::Arccosine => each!(|a: f32| libm::acosf(a.clamp(-1.0, 1.0))),
                        Math::Arctangent => each!(libm::atanf),
                    }
                }
                What::Two(how) => {
                    let each = made.iter_mut().zip(part(0).iter().zip(part(1)));
                    macro_rules! each {
                        ($f:expr) => {
                            each.for_each(|(m, (a, b))| *m = $f(*a, *b))
                        };
                    }
                    match how {
                        MathTwo::Add => each!(|a, b| a + b),
                        MathTwo::Subtract => each!(|a, b| a - b),
                        MathTwo::Multiply => each!(|a, b| a * b),
                        MathTwo::Divide => each!(divided),
                        MathTwo::Minimum => each!(f32::min),
                        MathTwo::Maximum => each!(f32::max),
                        MathTwo::Power => each!(|a: f32, b| libm::powf(a.max(1e-30), b)),
                        MathTwo::Modulo => each!(|a, b| a - b * divided(a, b).floor()),
                        MathTwo::Arctangent => each!(libm::atan2f),
                    }
                }
                What::Compare(how) => {
                    let each = made.iter_mut().zip(part(0).iter().zip(part(1)));
                    macro_rules! each {
                        ($f:expr) => {
                            each.for_each(|(m, (a, b))| *m = f32::from(u8::from($f(*a, *b))))
                        };
                    }
                    match how {
                        Compare::Less => each!(|a, b| a < b),
                        Compare::LessEqual => each!(|a, b| a <= b),
                        Compare::Greater => each!(|a, b| a > b),
                        Compare::GreaterEqual => each!(|a, b| a >= b),
                        Compare::Equal => each!(|a, b| a == b),
                        Compare::NotEqual => each!(|a, b| a != b),
                        Compare::And => each!(|a, b| a != 0.0 && b != 0.0),
                        Compare::Or => each!(|a, b| a != 0.0 || b != 0.0),
                    }
                }
                What::Choose => {
                    let both = part(1).iter().zip(part(2));
                    let all = part(0).iter().zip(both);
                    made.iter_mut()
                        .zip(all)
                        .for_each(|(m, (c, (a, b)))| *m = if *c != 0.0 { *a } else { *b });
                }
                What::Pick(i) => made.copy_from_slice(&work[(self.from[0].0 + i) * BATCH..][..many]),
                What::Join => made.copy_from_slice(&work[self.from[k].0 * BATCH..][..many]),
            }
            work[(self.to + k) * BATCH..][..many].copy_from_slice(made);
        }
    }
}

/// Number `k` of a row read as `size` numbers.
fn resized(row: &[f32], size: usize, k: usize) -> f32 {
    match (row.len(), size) {
        (1, _) => row[0],
        (many, 1) => row.iter().sum::<f32>() / many as f32,
        _ => row.get(k).copied().unwrap_or(0.0),
    }
}

fn divided(a: f32, b: f32) -> f32 {
    if b == 0.0 { 0.0 } else { a / b }
}

/// From 0 to 1 by a whole number: Bob Jenkins' lookup3 of its bits as a number with decimals, as Blender and the old app do it.
/// Those stop telling numbers apart at 16.7 million; from there on the rest of it is stirred in too.
fn random(id: i64) -> f32 {
    const EXACT: i64 = 1 << 24;
    let start = 0xdead_beefu32.wrapping_add(4 + 13);
    let (low, high) = if (-EXACT..=EXACT).contains(&id) {
        ((id as f32).to_bits(), 0)
    } else {
        (id as u32, (id >> 32) as u32 ^ 0x9e37_79b9)
    };
    let (mut a, mut b, mut c) = (start.wrapping_add(low), start.wrapping_add(high), start);
    let turn = |x: u32, y: u32, by| (x ^ y).wrapping_sub(y.rotate_left(by));
    c = turn(c, b, 14);
    a = turn(a, c, 11);
    b = turn(b, a, 25);
    c = turn(c, b, 16);
    a = turn(a, c, 4);
    b = turn(b, a, 14);
    c = turn(c, b, 24);
    c as f32 * (1.0 / u32::MAX as f32)
}
