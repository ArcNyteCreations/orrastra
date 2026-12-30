// SPDX-License-Identifier: GPL-3.0-or-later
// Follows the maths nodes of Cycles (kernel/svm/math_util.h, map_range.h), SPDX-FileCopyrightText: 2011-2026 Blender Foundation,
// Apache-2.0.
//! Sums on numbers, vectors, whole numbers and yes and no.

use std::f64::consts::PI;

use anyhow::{Result, bail};
use orrastra_geometry::{BitMath, Compare, Formula, Math, MathTwo, RowMath, ValueKind};

use super::{clamped, cut, each, quick, values};
use crate::{Call, Data, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("value_boolean", boolean),
    quick("value_clamp", |call| {
        let (x, low, high) = (some_value(call), call.value("low"), call.value("high"));
        let made = x.max(low.min(&high)).min(low.max(&high));
        values([made.named(broken(x.kind()))])
    }),
    quick("value_compare", compare),
    quick("value_integer_math", whole_math),
    quick("value_math", |call| {
        let [a, b, c] = ["a", "b", "c"].map(|id| call.value(id));
        let made = math(call.word("operation"), &a, &b, &c)?;
        values([if call.on("clamp") {
            clamped(&made).named(made.kind())
        } else {
            made
        }])
    }),
    quick("value_range", range),
    quick("value_round", |call| {
        let x = call.value("value");
        let made = match call.word("how") {
            "round" => x.math(Math::Round),
            "floor" => x.floor(),
            "ceil" => x.math(Math::Ceil),
            _ => cut(&x),
        };
        values([made.named(ValueKind::Whole)])
    }),
    quick("value_vector_math", vector_math),
];

/// What becomes of a kind when the numbers don't stay whole.
pub(super) fn broken(kind: ValueKind) -> ValueKind {
    match kind {
        ValueKind::Whole | ValueKind::Yes => ValueKind::Number,
        kind => kind,
    }
}

/// What is wired into `value`, else a half.
pub(super) fn some_value(call: &Call) -> Formula {
    call.free("value").unwrap_or_else(|| Formula::number(0.5))
}

fn both(a: Formula, b: Formula) -> Formula {
    a.is(Compare::And, b)
}

/// The rest of a division, with the sign of what is divided. 0 when divided by 0.
pub(super) fn rest(a: &Formula, b: &Formula) -> Formula {
    b.is(Compare::Equal, 0.0).choose(&0.0.into(), &(a - b * cut(&(a / b))))
}

/// A negative number only to a whole power, else 0.
fn power(a: &Formula, b: &Formula) -> Formula {
    let p = a.abs().with(MathTwo::Power, b);
    let odd = rest(&b.abs(), &2.0.into()).is(Compare::NotEqual, 0.0);
    let whole = b.is(Compare::Equal, b.floor());
    let below = whole.choose(&odd.choose(&-&p, &p), &0.0.into());
    let nothing = both(a.is(Compare::Equal, 0.0), b.is(Compare::Equal, 0.0));
    a.is(Compare::Less, 0.0)
        .choose(&below, &nothing.choose(&1.0.into(), &p))
}

fn math(how: &str, a: &Formula, b: &Formula, c: &Formula) -> Result<Formula> {
    let zero = Formula::number(0.0);
    let one = |how| a.math(how);
    let grown = |x: &Formula| x.math(Math::Exponent);
    let softly = |a: &Formula, b: &Formula| {
        let h = (c - (a - b).abs()).max(0.0) / c;
        let least = a.min(b);
        let soft = &least - &h * &h * &h * c * (1.0 / 6.0);
        c.is(Compare::NotEqual, 0.0).choose(&soft, &least)
    };
    Ok(match how {
        "add" => a + b,
        "subtract" => a - b,
        "multiply" => a * b,
        "divide" => a / b,
        "multiply_add" => a * b + c,
        "power" => power(a, b),
        "logarithm" => {
            let above = both(a.is(Compare::Greater, 0.0), b.is(Compare::Greater, 0.0));
            above.choose(&(a.math(Math::Logarithm) / b.math(Math::Logarithm)), &zero)
        }
        "square_root" => one(Math::Root),
        "inverse_square_root" => {
            let root = 1.0 / a.math(Math::Root);
            a.is(Compare::Greater, 0.0).choose(&root, &zero)
        }
        "absolute" => a.abs(),
        "exponent" => grown(a),
        "minimum" => a.min(b),
        "maximum" => a.max(b),
        "less_than" => a.is(Compare::Less, b),
        "greater_than" => a.is(Compare::Greater, b),
        "sign" => one(Math::Sign),
        "compare" => (a - b).abs().is(Compare::LessEqual, c.max(f64::from(f32::EPSILON))),
        "smooth_minimum" => softly(a, b),
        "smooth_maximum" => -softly(&-a, &-b),
        "round" => one(Math::Round),
        "floor" => a.floor(),
        "ceil" => one(Math::Ceil),
        "truncate" => cut(a),
        "fraction" => one(Math::Fraction),
        "truncated_modulo" => rest(a, b),
        "floored_modulo" => a.with(MathTwo::Modulo, b),
        "wrap" => {
            let wide = b - c;
            let inside = a - &wide * ((a - c) / &wide).floor();
            wide.is(Compare::NotEqual, 0.0).choose(&inside, c)
        }
        "snap" => (a / b).floor() * b,
        "ping_pong" => {
            let there = ((a - b) / (b * 2.0)).math(Math::Fraction);
            b.is(Compare::NotEqual, 0.0).choose(&(there * b * 2.0 - b).abs(), &zero)
        }
        "sine" => one(Math::Sine),
        "cosine" => one(Math::Cosine),
        "tangent" => one(Math::Tangent),
        "arcsine" => one(Math::Arcsine),
        "arccosine" => one(Math::Arccosine),
        "arctangent" => one(Math::Arctangent),
        "arctan2" => a.with(MathTwo::Arctangent, b),
        "hyperbolic_sine" => (grown(a) - grown(&-a)) * 0.5,
        "hyperbolic_cosine" => (grown(a) + grown(&-a)) * 0.5,
        "hyperbolic_tangent" => 1.0 - 2.0 / (grown(&(a * 2.0)) + 1.0),
        "to_radians" => a * (PI / 180.0),
        "to_degrees" => a * (180.0 / PI),
        other => bail!("there is no operation {other}"),
    })
}

fn vector_math(call: &Call) -> Result<Vec<Data>> {
    let [a, b, c] = ["a", "b", "c"].map(|id| call.vector(id));
    let scale = call.value("scale");
    values([match call.word("operation") {
        "modulo" => each([&a, &b], |[a, b]| rest(&a, &b)),
        "cross" => a.cross(&b),
        "project" => a.dot(&b) / b.dot(&b) * &b,
        "reflect" => {
            let n = b.unit();
            &a - &n * a.dot(&n) * 2.0
        }
        "refract" => {
            let n = b.unit();
            let d = n.dot(&a);
            let k = 1.0 - &scale * &scale * (1.0 - &d * &d);
            let bent = &a * &scale - n * (&scale * &d + k.math(Math::Root));
            k.is(Compare::Less, 0.0).choose(&Formula::vector([0.0; 3]), &bent)
        }
        "faceforward" => c.dot(&b).is(Compare::Less, 0.0).choose(&a, &-&a),
        "dot" => a.dot(&b),
        "distance" => (&a - &b).length(),
        "length" => a.length(),
        "scale" => &a * &scale,
        "normalize" => a.unit(),
        how => {
            let [a, b, c]: [[Formula; 3]; 3] = [a.picks(), b.picks(), c.picks()];
            let part = |i: usize| math(how, &a[i], &b[i], &c[i]);
            Formula::join([part(0)?, part(1)?, part(2)?])
        }
    }])
}

fn whole_math(call: &Call) -> Result<Vec<Data>> {
    let all = ["a", "b", "c"].map(|id| call.vector(id));
    let how = call.word("operation");
    if call.word("parts") == "number" {
        // a setting shows its first number then; what is wired in gives its average
        let one = |id: &str, all: &Formula| match call.wired(id, ValueKind::Vector) {
            Some(wired) => wired.sized(1),
            None => all.pick(0),
        };
        let [a, b, c] = ["a", "b", "c"].map(|id| cut(&one(id, &call.vector(id))));
        return values([whole(how, &a, &b, &c)?.named(ValueKind::Whole)]);
    }
    let [a, b, c]: [[Formula; 3]; 3] = all.map(|v| v.picks().map(|x| cut(&x)));
    let part = |i: usize| whole(how, &a[i], &b[i], &c[i]);
    values([Formula::join([part(0)?, part(1)?, part(2)?])])
}

fn whole(how: &str, a: &Formula, b: &Formula, c: &Formula) -> Result<Formula> {
    let bits = |how| Formula::rows(RowMath::Bits(how), &[a, b], ValueKind::Number);
    let zero = Formula::number(0.0);
    let by_zero = b.is(Compare::Equal, 0.0);
    Ok(match how {
        "divide" => cut(&(a / b)),
        "power" => bits(BitMath::Power),
        "negate" => -a,
        "divide_round" => {
            let size = b.abs();
            let q = ((a.abs() * 2.0 + &size) / (&size * 2.0)).floor();
            let signed = a.is(Compare::GreaterEqual, 0.0).choose(&q, &-&q) * b.math(Math::Sign);
            by_zero.choose(&zero, &signed)
        }
        "divide_floor" => (a / b).floor(),
        "divide_ceil" => (a / b).math(Math::Ceil),
        "floored_modulo" => by_zero.choose(&zero, &a.with(MathTwo::Modulo, b)),
        "modulo" => rest(a, b),
        "greatest_common_divisor" => bits(BitMath::GreatestDivisor),
        "least_common_multiple" => bits(BitMath::LeastMultiple),
        "bit_and" => bits(BitMath::And),
        "bit_or" => bits(BitMath::Or),
        "bit_exclusive_or" => bits(BitMath::ExclusiveOr),
        "bit_not" => bits(BitMath::Not),
        "bit_shift" => bits(BitMath::Shift),
        "bit_rotate" => bits(BitMath::Rotate),
        how => math(how, a, b, c)?,
    })
}

fn boolean(call: &Call) -> Result<Vec<Data>> {
    let (a, b) = (call.yes("a"), call.yes("b"));
    let not = |x: &Formula| x.is(Compare::Equal, 0.0);
    values([match call.word("operation") {
        "and" => a.is(Compare::And, b),
        "or" => a.is(Compare::Or, b),
        "not" => not(&a),
        "nand" => not(&a.is(Compare::And, b)),
        "nor" => not(&a.is(Compare::Or, b)),
        "equal" => not(&a).is(Compare::Equal, not(&b)),
        "not_equal" => not(&a).is(Compare::NotEqual, not(&b)),
        "imply" => not(&a).is(Compare::Or, b),
        "subtract" => a.is(Compare::And, not(&b)),
        other => bail!("there is no operation {other}"),
    }])
}

fn compare(call: &Call) -> Result<Vec<Data>> {
    let one = |input, setting| {
        let wired = call.free(input);
        wired.unwrap_or_else(|| Formula::number(call.number(setting)))
    };
    let (mut a, mut b) = (one("a", "number"), one("b", "than"));
    if a.kind() == ValueKind::Rotation && b.kind() == ValueKind::Rotation {
        (a, b) = (a.to(ValueKind::Vector), b.to(ValueKind::Vector));
    }
    let (near, limit) = (call.value("epsilon"), call.value("limit"));
    [&near, &limit].into_iter().try_for_each(Formula::check)?;
    let size = a.size().max(b.size());
    // the average of all, whatever they mean
    let middle = |x: &Formula| match x.size() {
        3 => x.named(ValueKind::Vector).sized(1),
        _ => x.sized(1),
    };
    let how = call.word("operation");
    if how == "brighter" || how == "darker" {
        let light = |x: &Formula| match x.sized(size) {
            x if size == 3 => x.named(ValueKind::Color).sized(1),
            x => x.sized(1),
        };
        let is = match how {
            "brighter" => Compare::Greater,
            _ => Compare::Less,
        };
        return values([light(&a).is(is, light(&b))]);
    }
    let test = |a: &Formula, b: &Formula| match how {
        "equal" => (a - b).abs().is(Compare::LessEqual, &near),
        "not_equal" => (a - b).abs().is(Compare::Greater, &near),
        "less_than" => a.is(Compare::Less, b),
        "less_equal" => a.is(Compare::LessEqual, b),
        "greater_than" => a.is(Compare::Greater, b),
        _ => a.is(Compare::GreaterEqual, b),
    };
    let (a, b) = (a.sized(size), b.sized(size));
    values([match call.word("by") {
        _ if size == 1 => test(&a, &b),
        "length" => test(&a.length(), &b.length()),
        "average" => test(&middle(&a), &middle(&b)),
        "dot" => test(&a.dot(&b), &limit),
        "direction" => test(&a.unit().dot(&b.unit()).math(Math::Arccosine), &limit),
        _ => {
            // all parts, but one that differs is enough to differ
            let all = if how == "not_equal" { Compare::Or } else { Compare::And };
            let parts = (0..size).map(|i| test(&a.pick(i), &b.pick(i)));
            parts.reduce(|x, y| x.is(all, y)).expect("there are parts")
        }
    }])
}

fn range(call: &Call) -> Result<Vec<Data>> {
    let x = some_value(call);
    let names = ["from_low", "from_high", "to_low", "to_high", "steps"];
    let [a, b, c, d, steps] = names.map(|id| call.value(id));
    let how = call.word("how");
    let one = |x: &Formula| {
        let t = (x - &a) / (&b - &a);
        let t = match how {
            "stepped" => {
                let step = (&t * (&steps + 1.0)).floor() / &steps;
                steps.is(Compare::Greater, 0.0).choose(&step, &0.0.into())
            }
            "smooth" => smooth(&clamped(&t)),
            "smoother" => {
                let t = clamped(&t);
                &t * &t * &t * (&t * (&t * 6.0 - 15.0) + 10.0)
            }
            _ => t,
        };
        let made = &c + t * (&d - &c);
        if call.on("clamp") && matches!(how, "linear" | "stepped") {
            return made.max(c.min(&d)).min(c.max(&d));
        }
        made
    };
    if x.size() == 1 {
        let same = a.is(Compare::Equal, &b);
        return values([same.choose(&0.0.into(), &one(&x)).to(ValueKind::Number)]);
    }
    let parts: Vec<Formula> = (0..x.size()).map(|i| one(&x.pick(i))).collect();
    values([Formula::together(&parts).named(x.kind())])
}

/// Slow at both ends.
pub(super) fn smooth(t: &Formula) -> Formula {
    t * t * (3.0 - t * 2.0)
}
