// SPDX-License-Identifier: GPL-3.0-or-later
//! What a value wire carries: not numbers, but how to get them for any row, from its place, its attributes and other
//! formulas. It is worked out where it is used, a block of rows at a time, with 32-bit numbers as in the old app and later
//! on the card.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use anyhow::{Result, bail, ensure};

use crate::coat::Coat;
use crate::evaluator::Evaluator;
use crate::look::Look;
use crate::row_math::RowMath;

/// What the numbers of a formula mean, which decides how one input takes the output of another kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueKind {
    Number,
    Whole,
    Yes,
    Vector,
    Color,
    /// How something is turned: a quaternion, w first.
    Rotation,
    /// This many numbers, 2 or 4, that mean nothing by themselves, as a row of a matrix.
    Several(usize),
}

impl ValueKind {
    pub fn size(self) -> usize {
        match self {
            ValueKind::Number | ValueKind::Whole | ValueKind::Yes => 1,
            ValueKind::Vector | ValueKind::Color => 3,
            ValueKind::Rotation => 4,
            ValueKind::Several(many) => many,
        }
    }

    /// What so many numbers are when nobody says it.
    pub fn of(size: usize) -> ValueKind {
        match size {
            1 => ValueKind::Number,
            3 => ValueKind::Vector,
            many => ValueKind::Several(many),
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
pub struct Formula {
    term: Arc<Term>,
    kind: ValueKind,
}

pub(crate) struct Term {
    pub step: Step,
    pub size: usize,
    deep: usize,
    /// The same, counting only steps that look at a whole geometry.
    looks: usize,
    /// Why it can't be worked out, from the first inside it that says so.
    wrong: Option<Arc<str>>,
}

pub(crate) enum Step {
    Number([f32; 4]),
    /// Of the row, and what counts where there is none of this name.
    Attribute(Arc<str>, Formula),
    /// Its place among the others.
    Place,
    /// How many rows there are.
    Count,
    Random,
    One(Math, Formula),
    Two(MathTwo, Formula, Formula),
    Compare(Compare, Formula, Formula),
    /// The second where the first is not 0, else the third.
    Choose(Formula, Formula, Formula),
    /// One of several numbers.
    Pick(Formula, usize),
    /// The numbers of all, one after the other.
    Join(Vec<Formula>),
    Row(RowMath, Vec<Formula>),
    /// One of the columns that a look gives.
    Look(Shared<Asked>, usize),
}

/// A look with the formulas it reads itself, wherever and as often as it likes.
pub(crate) struct Asked {
    pub how: Arc<dyn Look>,
    pub asks: Vec<Formula>,
}

/// What [`Formula::sees`] finds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sees {
    /// As wide as the widest picture, and as high as the highest. 0 without any.
    pub picture: [usize; 2],
    /// One of them is made of several, side by side.
    pub tiles: bool,
    /// They ask what is around, which only the picture engine knows.
    pub rays: bool,
}

/// Two are the same when they are one thing in memory.
pub struct Shared<T: ?Sized>(pub(crate) Arc<T>);

impl<T: ?Sized> Shared<T> {
    pub fn held(&self) -> &Arc<T> {
        &self.0
    }
}

impl<T: ?Sized> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(self.0.clone())
    }
}

impl<T: ?Sized> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T: ?Sized> Eq for Shared<T> {}

impl<T: ?Sized> Hash for Shared<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).cast::<()>().hash(state);
    }
}

impl Step {
    /// The formulas inside it. Those of a look are not worked out before it, for it asks for them itself.
    pub fn parts(&self) -> Vec<&Formula> {
        match self {
            Step::Number(_) | Step::Place | Step::Count | Step::Random => vec![],
            Step::Attribute(_, a) | Step::One(_, a) | Step::Pick(a, _) => vec![a],
            Step::Two(_, a, b) | Step::Compare(_, a, b) => vec![a, b],
            Step::Choose(a, b, c) => vec![a, b, c],
            Step::Join(all) | Step::Row(_, all) => all.iter().collect(),
            Step::Look(asked, _) => asked.0.asks.iter().collect(),
        }
    }

    /// Whether it does the same with the formulas inside it, whatever those are.
    fn is_alike(&self, other: &Step) -> bool {
        match (self, other) {
            (Step::Number(a), Step::Number(b)) => a.map(f32::to_bits) == b.map(f32::to_bits),
            (Step::Attribute(a, _), Step::Attribute(b, _)) => a == b,
            (Step::One(a, _), Step::One(b, _)) => a == b,
            (Step::Two(a, ..), Step::Two(b, ..)) => a == b,
            (Step::Compare(a, ..), Step::Compare(b, ..)) => a == b,
            (Step::Pick(_, a), Step::Pick(_, b)) => a == b,
            (Step::Row(a, _), Step::Row(b, _)) => a == b,
            (Step::Look(a, i), Step::Look(b, k)) => i == k && Arc::ptr_eq(&a.0.how, &b.0.how),
            (Step::Place, Step::Place) | (Step::Count, Step::Count) | (Step::Random, Step::Random) => true,
            (Step::Choose(..), Step::Choose(..)) | (Step::Join(_), Step::Join(_)) => true,
            _ => false,
        }
    }

    /// The same with other formulas inside.
    fn with(&self, mut parts: Vec<Formula>, looks: &mut HashMap<Shared<Asked>, Shared<Asked>>) -> Step {
        let mut next = parts.drain(..);
        let mut one = || next.next().expect("as many as before");
        match self {
            Step::Number(x) => Step::Number(*x),
            Step::Place => Step::Place,
            Step::Count => Step::Count,
            Step::Random => Step::Random,
            Step::Attribute(name, _) => Step::Attribute(name.clone(), one()),
            Step::One(how, _) => Step::One(*how, one()),
            Step::Pick(_, i) => Step::Pick(one(), *i),
            Step::Two(how, ..) => Step::Two(*how, one(), one()),
            Step::Compare(how, ..) => Step::Compare(*how, one(), one()),
            Step::Choose(..) => Step::Choose(one(), one(), one()),
            Step::Join(_) => Step::Join(next.collect()),
            Step::Row(how, _) => Step::Row(how.clone(), next.collect()),
            Step::Look(asked, which) => {
                let new = looks.entry(asked.clone()).or_insert_with(|| {
                    let how = asked.0.how.clone();
                    Shared(Arc::new(Asked {
                        how,
                        asks: next.collect(),
                    }))
                });
                Step::Look(new.clone(), *which)
            }
        }
    }
}

/// Of formulas inside formulas. The numbers a graph makes one after the other stay far below.
const DEEPEST: usize = 10_000;
/// Of looks inside looks, each of which begins inside the one before.
const DEEPEST_LOOK: usize = 100;

impl Drop for Term {
    /// Without calling itself for each formula inside another, for which a long one has too many.
    fn drop(&mut self) {
        if self.deep < 100 {
            return;
        }
        let mut left = vec![std::mem::replace(&mut self.step, Step::Place)];
        while let Some(step) = left.pop() {
            let mut inside = |all: Vec<Formula>| {
                for formula in all {
                    if let Some(mut term) = Arc::into_inner(formula.term) {
                        left.push(std::mem::replace(&mut term.step, Step::Place));
                        term.deep = 0;
                    }
                }
            };
            match step {
                Step::Number(_) | Step::Place | Step::Count | Step::Random => {}
                Step::Attribute(_, a) | Step::One(_, a) | Step::Pick(a, _) => inside(vec![a]),
                Step::Two(_, a, b) | Step::Compare(_, a, b) => inside(vec![a, b]),
                Step::Choose(a, b, c) => inside(vec![a, b, c]),
                Step::Join(all) | Step::Row(_, all) => inside(all),
                Step::Look(asked, _) => inside(Arc::into_inner(asked.0).map(|a| a.asks).unwrap_or_default()),
            }
        }
    }
}

/// Two are the same when they work out the same from the same, step by step. A look is only the same as itself.
impl PartialEq for Formula {
    fn eq(&self, other: &Formula) -> bool {
        // not one inside the other: some are ten thousand deep. And no pair twice, or one that is used twice in each step takes forever.
        let (mut left, mut seen) = (vec![(self, other)], HashSet::new());
        while let Some((a, b)) = left.pop() {
            let pair = (Arc::as_ptr(&a.term), Arc::as_ptr(&b.term));
            if a.kind != b.kind {
                return false;
            }
            if pair.0 == pair.1 || !seen.insert(pair) {
                continue;
            }
            let (parts, others) = (a.term.step.parts(), b.term.step.parts());
            let alike = a.term.size == b.term.size && a.term.wrong == b.term.wrong && parts.len() == others.len();
            if !alike || !a.term.step.is_alike(&b.term.step) {
                return false;
            }
            left.extend(parts.into_iter().zip(others));
        }
        true
    }
}

impl std::fmt::Debug for Formula {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a formula of {} steps", Formula::long(std::slice::from_ref(self)))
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
        let parts = step.parts();
        let deep = 1 + parts.iter().map(|f| f.term.deep).max().unwrap_or(0);
        let looks = parts.iter().map(|f| f.term.looks).max().unwrap_or(0);
        let looks = looks + usize::from(matches!(step, Step::Look(..)));
        let wrong = parts.iter().find_map(|f| f.term.wrong.clone());
        let term = Arc::new(Term {
            step,
            size,
            deep,
            looks,
            wrong,
        });
        Formula { term, kind }
    }

    /// Stands for one that there can't be. What is made with it fails with this reason.
    pub fn wrong(why: impl Into<Arc<str>>) -> Formula {
        let term = Term {
            step: Step::Number([0.0; 4]),
            size: 1,
            deep: 1,
            looks: 0,
            wrong: Some(why.into()),
        };
        Formula {
            term: Arc::new(term),
            kind: ValueKind::Number,
        }
    }

    pub(crate) fn term(&self) -> &Arc<Term> {
        &self.term
    }

    pub fn number(x: f64) -> Formula {
        Formula::new(Step::Number([x as f32; 4]), 1, ValueKind::Number)
    }

    /// The same numbers everywhere.
    pub fn fixed(x: &[f64], kind: ValueKind) -> Formula {
        let of = |k: usize| x.get(k).copied().unwrap_or(0.0) as f32;
        Formula::new(Step::Number(std::array::from_fn(of)), kind.size(), kind)
    }

    pub fn vector(v: [f64; 3]) -> Formula {
        Formula::fixed(&v, ValueKind::Vector)
    }

    pub fn yes(yes: bool) -> Formula {
        Formula::fixed(&[f64::from(u8::from(yes))], ValueKind::Yes)
    }

    pub fn attribute(name: &str, kind: ValueKind, without: [f32; 3]) -> Formula {
        let without: Vec<f64> = without[..kind.size().min(3)].iter().map(|x| f64::from(*x)).collect();
        Formula::attribute_or(name, &Formula::fixed(&without, kind))
    }

    /// An attribute of the kind of `without`, which counts where there is none of this name.
    pub fn attribute_or(name: &str, without: &Formula) -> Formula {
        let step = Step::Attribute(name.into(), without.clone());
        Formula::new(step, without.size(), without.kind)
    }

    /// Where a row is.
    pub fn place() -> Formula {
        Formula::attribute("P", ValueKind::Vector, [0.0; 3])
    }

    /// The number of a row: its attribute `index`, or its place among the others.
    pub fn index() -> Formula {
        Formula::attribute_or("index", &Formula::row())
    }

    /// The place of a row among the others, from 0.
    pub fn row() -> Formula {
        Formula::new(Step::Place, 1, ValueKind::Whole)
    }

    /// How many rows there are where it is used.
    pub fn count() -> Formula {
        Formula::new(Step::Count, 1, ValueKind::Whole)
    }

    /// 0 to 1: its attribute `random`, or always the same for the same `id`, or the same `index`.
    pub fn random() -> Formula {
        Formula::new(Step::Random, 1, ValueKind::Number)
    }

    /// Something done to a row at a time.
    pub fn rows(how: RowMath, from: &[&Formula], kind: ValueKind) -> Formula {
        let from = from.iter().map(|f| (*f).clone()).collect();
        Formula::new(Step::Row(how, from), kind.size(), kind)
    }

    /// What a look at the whole geometry gives, a formula for each of its columns. It gets `asks` to read.
    pub fn look<const N: usize>(how: impl Look + 'static, asks: Vec<Formula>, kinds: [ValueKind; N]) -> [Formula; N] {
        let mut all = Formula::looks(how, asks, &kinds).into_iter();
        std::array::from_fn(|_| all.next().expect("one for each kind"))
    }

    /// The same for a number of columns that isn't known before.
    pub fn looks(how: impl Look + 'static, asks: Vec<Formula>, kinds: &[ValueKind]) -> Vec<Formula> {
        let asked = Shared(Arc::new(Asked {
            how: Arc::new(how),
            asks,
        }));
        let each = kinds.iter().enumerate();
        each.map(|(i, kind)| Formula::new(Step::Look(asked.clone(), i), kind.size(), *kind))
            .collect()
    }

    pub fn kind(&self) -> ValueKind {
        self.kind
    }

    pub fn size(&self) -> usize {
        self.term.size
    }

    /// Its name, when it is an attribute as it is.
    pub fn is_attribute(&self) -> Option<&str> {
        match &self.term.step {
            Step::Attribute(name, _) => Some(name),
            _ => None,
        }
    }

    /// The attributes these read that are 0 where there is none of the name.
    pub fn attributes(all: &[Formula]) -> BTreeSet<Arc<str>> {
        let read = |f: &Formula| match &f.term.step {
            Step::Attribute(name, without) => {
                let nothing = without.everywhere().is_some_and(|x| x.iter().all(|x| *x == 0.0));
                nothing.then(|| name.clone())
            }
            _ => None,
        };
        steps(all).iter().filter_map(read).collect()
    }

    /// The names of all attributes they read, whatever counts where there is none, and how many numbers of each.
    pub fn all_attributes(all: &[Formula]) -> BTreeSet<(Arc<str>, usize)> {
        let read = |f: &Formula| match &f.term.step {
            Step::Attribute(name, _) => Some((name.clone(), f.size())),
            _ => None,
        };
        steps(all).iter().filter_map(read).collect()
    }

    /// Whether it is what the first of these attributes says, longer or shorter, and how much so isn't told by any of them. Then it turns as
    /// they do.
    pub fn goes_along(&self, ways: &[&str]) -> bool {
        #[derive(Clone, Copy, PartialEq)]
        enum Goes {
            Along,
            /// It doesn't look at them.
            Apart,
            Else,
        }
        let all = steps(std::slice::from_ref(self));
        let mut known: std::collections::HashMap<*const Term, Goes> = Default::default();
        for f in &all {
            let of = |f: &Formula| known[&Arc::as_ptr(&f.term)];
            let goes = match &f.term.step {
                Step::Attribute(name, _) if ways.first() == Some(&&**name) => Goes::Along,
                Step::Attribute(name, _) if ways.contains(&&**name) => Goes::Else,
                step => match (step, step.parts().into_iter().map(of).collect::<Vec<_>>()[..].as_ref()) {
                    (_, all) if all.iter().all(|goes| *goes == Goes::Apart) => Goes::Apart,
                    (Step::One(Math::Negate, _), [Goes::Along]) => Goes::Along,
                    (Step::Two(MathTwo::Add | MathTwo::Subtract, ..), [Goes::Along, Goes::Along]) => Goes::Along,
                    (Step::Two(MathTwo::Multiply | MathTwo::Divide, _, by), [Goes::Along, Goes::Apart])
                        if by.size() == 1 =>
                    {
                        Goes::Along
                    }
                    (Step::Two(MathTwo::Multiply, by, _), [Goes::Apart, Goes::Along]) if by.size() == 1 => Goes::Along,
                    (Step::Choose(..), [Goes::Apart, Goes::Along, Goes::Along]) => Goes::Along,
                    _ => Goes::Else,
                },
            };
            known.insert(Arc::as_ptr(&f.term), goes);
        }
        known[&Arc::as_ptr(&self.term)] == Goes::Along
    }

    /// Fails when it can't be worked out, or has become too long to work with.
    pub fn check(&self) -> Result<()> {
        if let Some(why) = &self.term.wrong {
            bail!("{why}");
        }
        ensure!(
            self.term.deep <= DEEPEST,
            "more than {DEEPEST} values build on each other"
        );
        ensure!(
            self.term.looks <= DEEPEST_LOOK,
            "more than {DEEPEST_LOOK} values that look at the whole shape build on each other"
        );
        Ok(())
    }

    /// Its numbers, when they are the same on every row of anything.
    pub fn everywhere(&self) -> Option<Vec<f32>> {
        let mut all = steps(std::slice::from_ref(self)).into_iter();
        let varies = all.any(|f| {
            matches!(
                f.term.step,
                Step::Attribute(..)
                    | Step::Place
                    | Step::Count
                    | Step::Random
                    | Step::Look(..)
                    | Step::Row(RowMath::Rays(_), _)
            )
        });
        (!varies).then(|| {
            let made = Evaluator::new(std::slice::from_ref(self), |_| false).run(0, 1, 1, &[]);
            made.into_iter().next().expect("one formula")
        })
    }

    /// These with other formulas in place of some attributes, also where a look asks for them.
    pub fn filled(all: &[Formula], given: &HashMap<Arc<str>, Formula>) -> Vec<Formula> {
        Formula::filled_by(all, |name, size| Some(given.get(name)?.sized(size)))
    }

    /// The same, where what is put in may hang on how many numbers are asked for.
    pub fn filled_by(all: &[Formula], given: impl Fn(&Arc<str>, usize) -> Option<Formula>) -> Vec<Formula> {
        Formula::remade(all, |f, _| match &f.term.step {
            Step::Attribute(name, _) => given(name, f.size()),
            _ => None,
        })
    }

    /// The same a little to the side: with other formulas in place of some attributes, and the attribute `name` moved by `by` where there is one.
    pub fn moved(all: &[Formula], given: &HashMap<Arc<str>, Formula>, name: &str, by: &Formula) -> Vec<Formula> {
        Formula::remade(all, |f, now| match &f.term.step {
            Step::Attribute(own, _) if **own == *name => {
                let there = Formula::new(Step::Attribute(own.clone(), now[0].clone()), f.size(), f.kind);
                Some((there + by.sized(f.size())).named(f.kind))
            }
            Step::Attribute(own, _) => Some(given.get(own)?.sized(f.size())),
            _ => None,
        })
    }

    /// What they look at beside the numbers of their row.
    pub fn sees(all: &[Formula]) -> Sees {
        let mut sees = Sees::default();
        let mut larger = |size: [usize; 2]| sees.picture = [0, 1].map(|k| sees.picture[k].max(size[k]));
        let (mut tiles, mut rays) = (false, false);
        for f in steps(all) {
            match &f.term.step {
                Step::Row(RowMath::Picture(picture, ..), _) => larger(picture.held().size()),
                Step::Row(RowMath::Tiles(all, ..), _) => {
                    all.held().all().iter().for_each(|(_, picture)| larger(picture.size()));
                    tiles |= all.held().all().len() > 1;
                }
                Step::Row(RowMath::Rays(_), _) => rays = true,
                _ => {}
            }
        }
        Sees { tiles, rays, ..sees }
    }

    /// The coats in them that stand for something still to be laid.
    pub fn awaited(all: &[Formula]) -> Vec<Arc<Coat>> {
        let mut found: Vec<Arc<Coat>> = vec![];
        for f in steps(all) {
            if let Step::Row(RowMath::Coat(coat, _), _) = &f.term.step
                && coat.held().awaits().is_some()
                && !found.iter().any(|one| Arc::ptr_eq(one, coat.held()))
            {
                found.push(coat.held().clone());
            }
        }
        found
    }

    /// These with what was laid in the place of each awaited coat.
    pub fn laid(all: &[Formula], laid: &[(Arc<Coat>, Arc<Coat>)]) -> Vec<Formula> {
        Formula::remade(all, |f, from| {
            let Step::Row(RowMath::Coat(coat, channel), _) = &f.term.step else {
                return None;
            };
            let (_, now) = laid.iter().find(|(before, _)| Arc::ptr_eq(before, coat.held()))?;
            let step = Step::Row(RowMath::coat(now.clone(), *channel), from.to_vec());
            Some(Formula::new(step, f.size(), f.kind))
        })
    }

    /// These with others in place of some steps. `other` is given each one and what it reads now.
    fn remade(all: &[Formula], other: impl Fn(&Formula, &[Formula]) -> Option<Formula>) -> Vec<Formula> {
        let mut new: HashMap<*const Term, Formula> = HashMap::new();
        let mut looks = HashMap::new();
        for f in steps(all) {
            let parts = f.term.step.parts();
            let now: Vec<Formula> = parts.iter().map(|p| new[&Arc::as_ptr(&p.term)].named(p.kind)).collect();
            let made = match other(&f, &now) {
                Some(other) => other,
                None if now.iter().zip(&parts).all(|(a, b)| Arc::ptr_eq(&a.term, &b.term)) => f.clone(),
                None => Formula::new(f.term.step.with(now, &mut looks), f.size(), f.kind),
            };
            new.insert(Arc::as_ptr(&f.term), made);
        }
        let one = |f: &Formula| new[&Arc::as_ptr(&f.term)].named(f.kind);
        all.iter().map(one).collect()
    }

    /// How many steps they have together.
    pub fn long(all: &[Formula]) -> usize {
        steps(all).len()
    }

    /// How an input of this kind takes it: a number fills a vector, a vector gives its average, a color its brightness, a
    /// rotation its angles.
    pub fn to(&self, kind: ValueKind) -> Formula {
        match (kind, self.kind()) {
            (a, b) if a == b => self.clone(),
            (ValueKind::Whole, ValueKind::Yes) => self.named(kind),
            (ValueKind::Rotation, _) => from_angles(&self.sized(3)),
            (_, ValueKind::Rotation) => angles_of(self).to(kind),
            (ValueKind::Whole, _) => {
                let x = self.sized(1);
                let cut = x.is(Compare::GreaterEqual, 0.0).choose(&x.floor(), &x.math(Math::Ceil));
                cut.named(ValueKind::Whole)
            }
            (ValueKind::Yes, _) => self.sized(1).is(Compare::Greater, 0.0),
            _ => self.sized(kind.size()).named(kind),
        }
    }

    /// The same numbers, meant as something else of that size.
    pub fn named(&self, kind: ValueKind) -> Formula {
        debug_assert_eq!(self.size(), kind.size());
        Formula {
            term: self.term.clone(),
            kind,
        }
    }

    /// With so many numbers: one fills all, fewer get 0 behind them, several become one by their average.
    pub fn sized(&self, size: usize) -> Formula {
        let many = self.size();
        match (many, size) {
            (a, b) if a == b => self.clone(),
            (1, _) => Formula::new(Step::Join(vec![self.clone(); size]), size, ValueKind::of(size)),
            (_, 1) => {
                let mut all = (0..many).map(|i| self.pick(i));
                if self.kind == ValueKind::Color {
                    let light = [0.2126729, 0.7151522, 0.0721750];
                    return add(all.zip(light).map(|(x, much)| x * much));
                }
                add(&mut all) / many as f64
            }
            _ => {
                let all = (0..size).map(|i| match i < many {
                    true => self.pick(i),
                    false => Formula::number(0.0),
                });
                Formula::new(Step::Join(all.collect()), size, ValueKind::of(size))
            }
        }
    }

    pub fn join(all: [Formula; 3]) -> Formula {
        Formula::together(&all.map(|f| f.sized(1))).named(ValueKind::Vector)
    }

    /// The numbers of all, one after the other: 4 at the most.
    pub fn together(all: &[Formula]) -> Formula {
        let size = all.iter().map(Formula::size).sum();
        assert!((1..=4).contains(&size), "1 to 4 numbers");
        match all {
            [one] => one.clone(),
            _ => Formula::new(Step::Join(all.to_vec()), size, ValueKind::of(size)),
        }
    }

    pub fn pick(&self, i: usize) -> Formula {
        match &self.term.step {
            _ if self.size() == 1 => self.clone(),
            Step::Join(all) if all.iter().all(|f| f.size() == 1) => all[i].clone(),
            _ => Formula::new(Step::Pick(self.clone(), i), 1, ValueKind::Number),
        }
    }

    /// Its numbers one by one.
    pub fn picks<const N: usize>(&self) -> [Formula; N] {
        std::array::from_fn(|i| self.pick(i))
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
        let size = self.size().max(other.size());
        let kind = match size {
            1 => ValueKind::Number,
            _ if self.size() == size => self.kind,
            _ => other.kind,
        };
        Formula::new(Step::Two(how, self.beside(size), other.beside(size)), size, kind)
    }

    /// As it goes together with something of this size.
    fn beside(&self, size: usize) -> Formula {
        if self.size() == 1 {
            self.clone()
        } else {
            self.sized(size)
        }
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
        let all = Step::Choose(self.sized(1), yes.beside(size), no.beside(size));
        Formula::new(all, size, kind)
    }

    /// All its products with the numbers of the other one, added up.
    pub fn dot(&self, other: &Formula) -> Formula {
        let product = self * other;
        add((0..product.size()).map(|i| product.pick(i)))
    }

    pub fn length(&self) -> Formula {
        match self.size() {
            1 => self.abs(),
            _ => self.dot(self).math(Math::Root),
        }
    }

    /// With length 1. 0 stays 0.
    pub fn unit(&self) -> Formula {
        self / self.length()
    }

    /// Straight up from both, for vectors.
    pub fn cross(&self, other: &Formula) -> Formula {
        let ([a, b, c], [x, y, z]) = (self.sized(3).picks(), other.sized(3).picks());
        Formula::join([&b * &z - &c * &y, &c * &x - &a * &z, &a * &y - &b * &x])
    }
}

fn add(all: impl Iterator<Item = Formula>) -> Formula {
    all.reduce(|a, b| a + b).expect("a formula has a number")
}

/// Every step of these once, after those inside it.
pub(crate) fn steps(all: &[Formula]) -> Vec<Formula> {
    let mut order = vec![];
    let mut seen: std::collections::HashSet<*const Term> = Default::default();
    let mut left: Vec<(&Formula, bool)> = all.iter().rev().map(|f| (f, false)).collect();
    while let Some((f, ready)) = left.pop() {
        if ready {
            order.push(f.clone());
        } else if seen.insert(Arc::as_ptr(&f.term)) {
            left.push((f, true));
            left.extend(f.term.step.parts().into_iter().rev().map(|p| (p, false)));
        }
    }
    order
}

/// The rotation about x, then y, then z, by angles in radians.
pub fn from_angles(angles: &Formula) -> Formula {
    let half: [Formula; 3] = (angles * 0.5).picks();
    let [a, b, c] = half.each_ref().map(|x| x.math(Math::Cosine));
    let [x, y, z] = half.each_ref().map(|x| x.math(Math::Sine));
    let all = [
        &a * &b * &c + &x * &y * &z,
        &x * &b * &c - &a * &y * &z,
        &a * &y * &c + &x * &b * &z,
        &a * &b * &z - &x * &y * &c,
    ];
    Formula::together(&all).named(ValueKind::Rotation)
}

/// A rotation as the rows of a matrix.
pub fn rows_of(rotation: &Formula) -> [[Formula; 3]; 3] {
    let [w, x, y, z]: [Formula; 4] = rotation.picks();
    let one = |a: &Formula, b: &Formula| Formula::number(1.0) - (a * a + b * b) * 2.0;
    let more = |a: &Formula, b: &Formula, c: &Formula| (a * b + &w * c) * 2.0;
    let less = |a: &Formula, b: &Formula, c: &Formula| (a * b - &w * c) * 2.0;
    [
        [one(&y, &z), less(&x, &y, &z), more(&x, &z, &y)],
        [more(&x, &y, &z), one(&x, &z), less(&y, &z, &x)],
        [less(&x, &z, &y), more(&y, &z, &x), one(&x, &y)],
    ]
}

/// The angles about x, y and z of a rotation. There are two ways to say each; this is the one with the smaller angles.
pub fn angles_of(rotation: &Formula) -> Formula {
    let m = rows_of(rotation);
    let at = |a: &Formula, b: &Formula| a.with(MathTwo::Arctangent, b);
    let not = |a: &Formula| a.math(Math::Negate);
    let flat = (&m[0][0] * &m[0][0] + &m[1][0] * &m[1][0]).math(Math::Root);
    let sure = flat.is(Compare::Greater, 16.0 * f64::from(f32::EPSILON));
    let up = not(&m[2][0]);
    let one = Formula::join([at(&m[2][1], &m[2][2]), at(&up, &flat), at(&m[1][0], &m[0][0])]);
    let edge = Formula::join([at(&not(&m[1][2]), &m[1][1]), at(&up, &flat), Formula::number(0.0)]);
    let one = sure.choose(&one, &edge);
    let two = Formula::join([
        at(&not(&m[2][1]), &not(&m[2][2])),
        at(&up, &not(&flat)),
        at(&not(&m[1][0]), &not(&m[0][0])),
    ]);
    let two = sure.choose(&two, &one);
    let long = |v: &Formula| add((0..3).map(|i| v.pick(i).abs()));
    let picked = long(&one).is(Compare::Greater, long(&two)).choose(&two, &one);
    picked.named(ValueKind::Vector)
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

        impl std::ops::$trait<Formula> for f64 {
            type Output = Formula;
            fn $name(self, other: Formula) -> Formula {
                Formula::number(self).with(MathTwo::$how, other)
            }
        }

        impl std::ops::$trait<&Formula> for f64 {
            type Output = Formula;
            fn $name(self, other: &Formula) -> Formula {
                Formula::number(self).with(MathTwo::$how, other)
            }
        }
    )*};
}

operator!(Add add Add  Sub sub Subtract  Mul mul Multiply  Div div Divide);

impl std::ops::Neg for &Formula {
    type Output = Formula;
    fn neg(self) -> Formula {
        self.math(Math::Negate)
    }
}

impl std::ops::Neg for Formula {
    type Output = Formula;
    fn neg(self) -> Formula {
        self.math(Math::Negate)
    }
}
