// SPDX-License-Identifier: GPL-3.0-or-later
//! One of several values, or something between two.

use anyhow::{Result, bail, ensure};
use orrastra_geometry::{Compare, Formula, ValueKind};

use super::colors::blend;
use super::maths::broken;
use super::rotations::{between, identity, no_turn};
use super::{clamped, mixed, quick, values};
use crate::{Call, Data, Matrix, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("value_choose", choose),
    quick("value_mix", mix),
    quick("value_switch", |call| {
        let a = one(call, "no").unwrap_or_else(|| Data::Value(Formula::vector(call.numbers("when_no"))));
        let b = one(call, "yes").unwrap_or_else(|| Data::Value(Formula::vector(call.numbers("when_yes"))));
        given(match Alike::of(vec![a, b]) {
            Alike::Matrices(all) => Data::Matrix(Box::new(either(&call.yes("switch"), &all[1], &all[0]))),
            Alike::Values(all) => Data::Value(call.yes("switch").choose(&all[1], &all[0])),
        })
    }),
];

/// What is wired in here, a value or a matrix.
fn one(call: &Call, input: &str) -> Option<Data> {
    let is_value = |data: &&Data| matches!(data, Data::Value(_) | Data::Matrix(_));
    call.all(input).find(is_value).cloned()
}

fn given(data: Data) -> Result<Vec<Data>> {
    match &data {
        Data::Value(formula) => formula.check()?,
        Data::Matrix(matrix) => matrix.iter().flatten().try_for_each(Formula::check)?,
        _ => {}
    }
    Ok(vec![data])
}

/// Things that take turns on one wire: all matrices, or values of the size of the largest.
pub(super) enum Alike {
    Matrices(Vec<Matrix>),
    Values(Vec<Formula>),
}

impl Alike {
    pub(super) fn of(all: Vec<Data>) -> Alike {
        if all.iter().any(|data| matches!(data, Data::Matrix(_))) {
            let of = |data| match data {
                Data::Matrix(matrix) => *matrix,
                _ => identity(),
            };
            return Alike::Matrices(all.into_iter().map(of).collect());
        }
        let of = |data| match data {
            Data::Value(formula) => Some(formula),
            _ => None,
        };
        let all: Vec<Formula> = all.into_iter().filter_map(of).collect();
        let turns = all.iter().any(|f| f.kind() == ValueKind::Rotation);
        let size = all.iter().map(Formula::size).max().unwrap_or(1);
        let kind = all.iter().find(|f| f.size() == size).map(Formula::kind);
        let same = |f: &Formula| match kind {
            _ if turns => f.to(ValueKind::Rotation),
            Some(kind) => f.sized(size).named(kind),
            None => f.clone(),
        };
        Alike::Values(all.iter().map(same).collect())
    }
}

fn either(test: &Formula, yes: &Matrix, no: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| test.choose(&yes[r][c], &no[r][c])))
}

const INPUTS: [&str; 8] = [
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth",
];

fn choose(call: &Call) -> Result<Vec<Data>> {
    let all: Vec<Option<Data>> = INPUTS.iter().map(|input| one(call, input)).collect();
    let many = all.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    ensure!(many > 0, "wire at least one value in");
    let menu = call.word("menu").split(',').map(str::trim);
    let names: Vec<&str> = menu.filter(|name| !name.is_empty()).take(many).collect();
    let pick = call.word("pick").trim();
    if !pick.is_empty() {
        let Some(i) = names.iter().position(|name| *name == pick) else {
            let there = if names.is_empty() {
                "it has no names".into()
            } else {
                format!("the names are {}", names.join(", "))
            };
            bail!("no input is called {pick:?}; {there}");
        };
        return match &all[i] {
            Some(data) => given(data.clone()),
            None => bail!("nothing is wired into {pick:?}"),
        };
    }
    let all = all.into_iter().take(many);
    let all = all.map(|data| data.unwrap_or_else(|| Data::Value(0.0.into())));
    let which = call.whole("which");
    let is = |i: usize| which.is(Compare::Equal, i as f64);
    given(match Alike::of(all.collect()) {
        Alike::Matrices(all) => {
            let turns = all.iter().enumerate();
            let made = turns.fold(identity(), |sum, (i, m)| either(&is(i), m, &sum));
            Data::Matrix(Box::new(made))
        }
        Alike::Values(all) => {
            let kind = all[0].kind();
            let nothing = match kind {
                ValueKind::Rotation => no_turn(),
                _ => Formula::fixed(&[], kind),
            };
            let turns = all.iter().enumerate();
            Data::Value(turns.fold(nothing, |sum, (i, f)| is(i).choose(f, &sum)).named(kind))
        }
    })
}

fn mix(call: &Call) -> Result<Vec<Data>> {
    let side = |input, setting: &str| {
        let color = || Data::Value(Formula::fixed(&call.numbers::<3>(setting), ValueKind::Color));
        one(call, input).unwrap_or_else(color)
    };
    let t = call.value("factor");
    let t = if call.on("clamp_factor") { clamped(&t) } else { t };
    let Alike::Values(all) = Alike::of(vec![side("a", "colour_a"), side("b", "colour_b")]) else {
        bail!("take matrices apart to mix them");
    };
    let ([a, b], mode) = ([&all[0], &all[1]], call.word("mode"));
    let kind = broken(a.kind());
    if kind == ValueKind::Rotation {
        return values([between(a, b, &t)]);
    }
    let made = if mode == "mix" || a.size() == 1 {
        mixed(a, b, &t).named(kind)
    } else {
        blend(mode, &a.sized(3), &b.sized(3), &clamped(&t))?
    };
    let kind = made.kind();
    values([if call.on("clamp") {
        clamped(&made).named(kind)
    } else {
        made
    }])
}
