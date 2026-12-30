// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that make values. Each gives formulas; the numbers come when somebody uses them.

use std::f64::consts::PI;

use anyhow::{Result, bail};
use orrastra_geometry::{Compare, Formula, Math, MathTwo, ValueKind};

use crate::{Call, Data, NodeCode, Reads, Sort};

pub(crate) const CODES: &[NodeCode] = &[
    NodeCode {
        of: "value_math",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: math,
    },
    NodeCode {
        of: "value_number",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: |call| Ok(vec![Data::Value(Formula::number(call.number("number")))]),
    },
    NodeCode {
        of: "value_position",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: position,
    },
    NodeCode {
        of: "value_time",
        version: 1,
        reads: &[Reads::Time],
        sort: Sort::Quick,
        work: |call| {
            let time = call.time();
            Ok([time.seconds(), time.frame]
                .map(|x| Data::Value(Formula::number(x)))
                .into())
        },
    },
    NodeCode {
        of: "value_vector",
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work: |call| Ok(vec![Data::Value(Formula::vector(call.numbers("vector")))]),
    },
];

fn position(_: &Call) -> Result<Vec<Data>> {
    let normal = Formula::attribute("N", ValueKind::Vector, [0.0, 0.0, 1.0]);
    let all = [Formula::place(), normal, Formula::index(), Formula::random()];
    Ok(all.map(Data::Value).into())
}

fn math(call: &Call) -> Result<Vec<Data>> {
    let [a, b, c] = ["a", "b", "c"].map(|id| call.value(id));
    let zero = || Formula::number(0.0);
    let one = |how| a.math(how);
    let round = |x: &Formula| x.is(Compare::GreaterEqual, 0.0).choose(&x.floor(), &x.math(Math::Ceil));
    // the rest of a division, with the sign of what is divided
    let rest = |a: &Formula, b: &Formula| b.is(Compare::Equal, 0.0).choose(&zero(), &(a - b * round(&(a / b))));
    let softly = |a: Formula, b: Formula| {
        let h = (&c - (&a - &b).abs()).max(0.0) / &c;
        let least = a.min(&b);
        let soft = &least - &h * &h * &h * &c * (1.0 / 6.0);
        c.is(Compare::NotEqual, 0.0).choose(&soft, &least)
    };
    let made = match call.word("operation") {
        "add" => &a + &b,
        "subtract" => &a - &b,
        "multiply" => &a * &b,
        "divide" => &a / &b,
        "multiply_add" => &a * &b + &c,
        "power" => {
            // of a negative number only to a whole power
            let p = a.abs().with(MathTwo::Power, &b);
            let odd = rest(&b.abs(), &Formula::number(2.0)).is(Compare::NotEqual, 0.0);
            let whole = b.is(Compare::Equal, b.floor());
            let below = whole.choose(&odd.choose(&p.math(Math::Negate), &p), &zero());
            let both = a.is(Compare::Equal, 0.0).is(Compare::And, b.is(Compare::Equal, 0.0));
            a.is(Compare::Less, 0.0)
                .choose(&below, &both.choose(&Formula::number(1.0), &p))
        }
        "logarithm" => {
            let above = a
                .is(Compare::Greater, 0.0)
                .is(Compare::And, b.is(Compare::Greater, 0.0));
            above.choose(&(a.math(Math::Logarithm) / b.math(Math::Logarithm)), &zero())
        }
        "square_root" => one(Math::Root),
        "inverse_square_root" => {
            let root = Formula::number(1.0) / a.math(Math::Root);
            a.is(Compare::Greater, 0.0).choose(&root, &zero())
        }
        "absolute" => a.abs(),
        "exponent" => one(Math::Exponent),
        "minimum" => a.min(&b),
        "maximum" => a.max(&b),
        "less_than" => a.is(Compare::Less, &b),
        "greater_than" => a.is(Compare::Greater, &b),
        "sign" => one(Math::Sign),
        "compare" => (&a - &b).abs().is(Compare::LessEqual, c.max(f64::from(f32::EPSILON))),
        "smooth_minimum" => softly(a, b),
        "smooth_maximum" => softly(a.math(Math::Negate), b.math(Math::Negate)).math(Math::Negate),
        "round" => one(Math::Round),
        "floor" => a.floor(),
        "ceil" => one(Math::Ceil),
        "truncate" => round(&a),
        "fraction" => one(Math::Fraction),
        "truncated_modulo" => rest(&a, &b),
        "floored_modulo" => a.with(MathTwo::Modulo, &b),
        "wrap" => {
            let wide = &b - &c;
            let inside = &a - &wide * ((&a - &c) / &wide).floor();
            wide.is(Compare::NotEqual, 0.0).choose(&inside, &c)
        }
        "snap" => (&a / &b).floor() * &b,
        "ping_pong" => {
            let there = ((&a - &b) / (&b * 2.0)).math(Math::Fraction);
            b.is(Compare::NotEqual, 0.0)
                .choose(&(there * &b * 2.0 - &b).abs(), &zero())
        }
        "sine" => one(Math::Sine),
        "cosine" => one(Math::Cosine),
        "tangent" => one(Math::Tangent),
        "arcsine" => one(Math::Arcsine),
        "arccosine" => one(Math::Arccosine),
        "arctangent" => one(Math::Arctangent),
        "arctan2" => a.with(MathTwo::Arctangent, &b),
        "hyperbolic_sine" => (one(Math::Exponent) - a.math(Math::Negate).math(Math::Exponent)) * 0.5,
        "hyperbolic_cosine" => (one(Math::Exponent) + a.math(Math::Negate).math(Math::Exponent)) * 0.5,
        "hyperbolic_tangent" => Formula::number(1.0) - Formula::number(2.0) / ((&a * 2.0).math(Math::Exponent) + 1.0),
        "to_radians" => &a * (PI / 180.0),
        "to_degrees" => &a * (180.0 / PI),
        other => bail!("there is no operation {other}"),
    };
    let made = if call.on("clamp") { made.max(0.0).min(1.0) } else { made };
    let made = made.to(match call.word("operation") {
        "less_than" | "greater_than" | "compare" => ValueKind::Yes,
        _ => ValueKind::Number,
    });
    made.check()?;
    Ok(vec![Data::Value(made)])
}
