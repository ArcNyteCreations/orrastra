// SPDX-License-Identifier: GPL-3.0-or-later
//! Formulas over a whole stretch of what they read at once: what comes out lies between two numbers, whatever is read there.

use crate::evaluator::{Evaluator, Line, Source, What};
use crate::formula::{Compare, Math, MathTwo};

/// The least and the most.
pub type Span = [f64; 2];

pub const ANYTHING: Span = [f64::NEG_INFINITY, f64::INFINITY];

/// So much of a number the card may be off after one step, and after one that is a row of others for it, as a sine is.
const OFF: f64 = 1e-6;
const FAR_OFF: f64 = 1e-3;

impl Evaluator {
    /// What the formulas give, number after number, where each line that reads gives what `read` says. Never too narrow, for the card either,
    /// whose numbers are rough; often wider than it has to be, and [`ANYTHING`] for what isn't followed. `work` is only room.
    pub fn between(&self, read: impl Fn(&Line) -> Span, work: &mut Vec<Span>) -> Vec<Span> {
        work.clear();
        work.resize(self.wide(), ANYTHING);
        for line in self.lines() {
            let of = |k: usize| held(line.from[k], work);
            let made = match &line.what {
                What::Read { .. } => read(line),
                What::One(how) => one(*how, of(0)),
                What::Two(how) => two(*how, of(0), of(1)),
                What::Compare(how) => compare(*how, of(0), of(1)),
                What::Choose => match is(of(0)) {
                    Some(true) => of(1),
                    Some(false) => of(2),
                    None => around([of(1), of(2)].concat()),
                },
                What::Place | What::Count | What::Random | What::Row(_) => ANYTHING,
            };
            line.to.iter().for_each(|to| work[*to] = in_32_bits(made));
        }
        self.outs().iter().flatten().map(|out| held(*out, work)).collect()
    }
}

/// What is too large or too small for the card's numbers is endless there, or 0.
fn in_32_bits([a, b]: Span) -> Span {
    let low = if a < -1e37 { f64::NEG_INFINITY } else { a };
    let high = if b > 1e37 { f64::INFINITY } else { b };
    [
        if (0.0..1e-37).contains(&low) { 0.0 } else { low },
        if -1e-37 < high && high < 0.0 { 0.0 } else { high },
    ]
}

fn held(from: Source, work: &[Span]) -> Span {
    match from {
        Source::Made(at) => work[at],
        Source::Number(bits) => [f64::from(f32::from_bits(bits)); 2],
    }
}

/// From the least of them to the most. One that is no number may be any.
fn around(all: impl IntoIterator<Item = f64> + Clone) -> Span {
    if all.clone().into_iter().any(f64::is_nan) {
        return ANYTHING;
    }
    let least = all.clone().into_iter().fold(f64::INFINITY, f64::min);
    [least, all.into_iter().fold(f64::NEG_INFINITY, f64::max)]
}

fn wider([a, b]: Span, by: f64) -> Span {
    [a - by * a.abs(), b + by * b.abs()]
}

/// Whether it counts as yes, where that is the same everywhere.
fn is([a, b]: Span) -> Option<bool> {
    match (a == 0.0 && b == 0.0, a > 0.0 || b < 0.0) {
        (true, _) => Some(false),
        (_, true) => Some(true),
        _ => None,
    }
}

fn one(how: Math, [a, b]: Span) -> Span {
    // for what only grows
    let grows = |f: fn(f64) -> f64, off: f64| {
        let [a, b] = [f(a), f(b)];
        [a - off * a.abs().max(1.0), b + off * b.abs().max(1.0)]
    };
    // for what never changes quicker than what it gets
    let turns = |f: fn(f64) -> f64| {
        let (middle, half) = (f(0.5 * (a + b)), 0.5 * (b - a) + FAR_OFF);
        if half.is_finite() {
            [(middle - half).max(-1.0), (middle + half).min(1.0)]
        } else {
            [-1.0, 1.0]
        }
    };
    match how {
        Math::Negate => [-b, -a],
        Math::Absolute if a >= 0.0 => [a, b],
        Math::Absolute if b <= 0.0 => [-b, -a],
        Math::Absolute => [0.0, b.max(-a)],
        Math::Sign => [a, b].map(|x| if x == 0.0 { 0.0 } else { x.signum() }),
        Math::Floor => [a.floor(), b.floor()],
        Math::Ceil => [a.ceil(), b.ceil()],
        Math::Round => {
            let [a, b] = wider([a + 0.5, b + 0.5], OFF);
            [a.floor(), b.floor()]
        }
        Math::Fraction => match a.floor() == b.floor() {
            true => [a - a.floor() - OFF, b - a.floor() + OFF],
            false => [0.0, 1.0],
        },
        Math::Root => grows(|a| a.max(0.0).sqrt(), OFF),
        Math::Exponent => wider([a, b].map(|a| a.min(80.0).exp()), FAR_OFF),
        Math::Logarithm => grows(|a| a.max(1e-30).ln(), FAR_OFF),
        Math::Sine => turns(f64::sin),
        Math::Cosine => turns(f64::cos),
        Math::Tangent => ANYTHING,
        Math::Arcsine => grows(|a| a.clamp(-1.0, 1.0).asin(), FAR_OFF),
        Math::Arccosine => {
            let [a, b] = grows(|a| -a.clamp(-1.0, 1.0).acos(), FAR_OFF);
            [-b, -a]
        }
        Math::Arctangent => grows(f64::atan, FAR_OFF),
    }
}

fn two(how: MathTwo, a: Span, b: Span) -> Span {
    let all = |f: fn(f64, f64) -> f64| around([f(a[0], b[0]), f(a[0], b[1]), f(a[1], b[0]), f(a[1], b[1])]);
    let divided = || match b[0] > 0.0 || b[1] < 0.0 {
        true => wider(all(|a, b| a / b), OFF),
        false => ANYTHING,
    };
    match how {
        // a sum of two large numbers that is small is as rough as they are
        MathTwo::Add | MathTwo::Subtract => {
            let large = a.iter().chain(&b).fold(0.0, |most: f64, x| most.max(x.abs()));
            let exact = a[0] == a[1] && b[0] == b[1];
            let b = if how == MathTwo::Add { b } else { [-b[1], -b[0]] };
            let off = if exact { 0.0 } else { OFF * large };
            around([a[0] + b[0] - off, a[1] + b[1] + off])
        }
        MathTwo::Multiply => wider(all(|a, b| a * b), OFF),
        MathTwo::Divide => divided(),
        MathTwo::Minimum => [a[0].min(b[0]), a[1].min(b[1])],
        MathTwo::Maximum => [a[0].max(b[0]), a[1].max(b[1])],
        MathTwo::Power => wider(all(|a, b| (b * a.max(1e-30).ln()).exp()), FAR_OFF),
        MathTwo::Modulo => {
            let [low, high] = divided();
            if low.floor() == high.floor() && low.is_finite() {
                let whole = [low.floor(); 2];
                return two(MathTwo::Subtract, a, two(MathTwo::Multiply, b, whole));
            }
            match (b[0] > 0.0, b[1] < 0.0) {
                (true, _) => [-OFF * b[1], b[1] * (1.0 + OFF)],
                (_, true) => [b[0] * (1.0 + OFF), -OFF * b[0]],
                _ => ANYTHING,
            }
        }
        MathTwo::Arctangent => [-3.15, 3.15],
    }
}

fn compare(how: Compare, a: Span, b: Span) -> Span {
    let is_same = a == b && a[0] == a[1];
    let apart = a[1] < b[0] || b[1] < a[0];
    let less = |a: Span, b: Span| match (a[1] < b[0], b[1] <= a[0]) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    };
    let sure = match how {
        Compare::Less => less(a, b),
        Compare::Greater => less(b, a),
        Compare::LessEqual => less(b, a).map(|x| !x),
        Compare::GreaterEqual => less(a, b).map(|x| !x),
        Compare::Equal => is_same.then_some(true).or(apart.then_some(false)),
        Compare::NotEqual => is_same.then_some(false).or(apart.then_some(true)),
        Compare::And => match (is(a), is(b)) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (Some(true), Some(true)) => Some(true),
            _ => None,
        },
        Compare::Or => match (is(a), is(b)) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        },
    };
    sure.map_or([0.0, 1.0], |yes| [f64::from(u8::from(yes)); 2])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluator::Numbers;
    use crate::formula::{Formula, ValueKind};
    use crate::row_math::random;

    /// A hole that isn't one would let light through a leaf.
    #[test]
    fn what_a_formula_gives_lies_between_what_is_said() {
        let read = |name: &str| Formula::attribute(name, ValueKind::Number, [0.0; 3]);
        let (a, b) = (read("a"), read("b"));
        let ones = [
            Math::Negate,
            Math::Absolute,
            Math::Sign,
            Math::Floor,
            Math::Ceil,
            Math::Round,
            Math::Fraction,
            Math::Root,
            Math::Exponent,
            Math::Logarithm,
            Math::Sine,
            Math::Cosine,
            Math::Tangent,
            Math::Arcsine,
            Math::Arccosine,
            Math::Arctangent,
        ];
        let twos = [
            MathTwo::Add,
            MathTwo::Subtract,
            MathTwo::Multiply,
            MathTwo::Divide,
            MathTwo::Minimum,
            MathTwo::Maximum,
            MathTwo::Power,
            MathTwo::Modulo,
            MathTwo::Arctangent,
        ];
        let compares = [
            Compare::Less,
            Compare::LessEqual,
            Compare::Greater,
            Compare::GreaterEqual,
            Compare::Equal,
            Compare::NotEqual,
            Compare::And,
            Compare::Or,
        ];
        let mut all: Vec<Formula> = ones.iter().map(|how| a.math(*how)).collect();
        all.extend(twos.iter().map(|how| a.with(*how, b.clone())));
        all.extend(compares.iter().map(|how| a.is(*how, b.clone())));
        // and steps after each other
        all.extend(
            twos.iter()
                .map(|how| (a.clone() * 3.0).math(Math::Fraction).with(*how, b.clone())),
        );
        let evaluator = Evaluator::new(&all, |_| true);
        let mut work = vec![];
        let mut sure = 0;
        for i in 0..4000 {
            let some = |k: i64| f64::from(random(8 * i + k));
            let wide = [0.0, 0.01, 0.3, 3.0][i as usize % 4];
            let stretch = |k: i64| {
                let from = ((some(k) * 8.0 - 4.0) * 4.0).round() / 4.0;
                [from, from + wide * some(k + 1)]
            };
            let read = [stretch(0), stretch(2)];
            let name = |line: &Line| match line.what {
                What::Read { which, .. } => read[usize::from(evaluator.attribute(which) == Some("b"))],
                _ => unreachable!(),
            };
            let said = evaluator.between(name, &mut work);
            let at: Vec<[f32; 1]> = (0..2)
                .map(|k| [(read[k][0] + some(4 + k as i64) * (read[k][1] - read[k][0])) as f32])
                .collect();
            let inputs: Vec<Numbers> = (0..evaluator.attributes())
                .map(|k| Numbers {
                    numbers: &at[usize::from(evaluator.attribute(k) == Some("b"))],
                    size: 1,
                })
                .collect();
            for (k, (is, [low, high])) in evaluator.run(0, 1, 1, &inputs).iter().zip(&said).enumerate() {
                let is = f64::from(is[0]);
                assert!(
                    is.is_nan() || (low - 1e-6..=high + 1e-6).contains(&is),
                    "formula {k}: {is} of {read:?}, said {low} to {high}"
                );
                sure += usize::from(high - low < 1.0);
            }
        }
        assert!(sure > 50_000, "{sure} of them say something");
    }
}
