// SPDX-License-Identifier: GPL-3.0-or-later
//! Functions. A formula is worked out where it is used, so it is a function already: Function Input marks what it is a function
//! of, the other two say what that is.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_geometry::{Formula, ValueKind};

use super::sources::is_name;
use super::{quick, values};
use crate::{Call, Data, Matrix, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("function_input", input),
    quick("function_repeat", repeat),
    quick("function_use", |call| {
        let Some(function) = call.all("function").next() else {
            return values([0.0.into()]);
        };
        let names = names(call.word("names"))?;
        let given = names.into_iter().zip(["a", "b", "c", "d"]);
        let given = given.filter_map(|(name, id)| Some((name, call.any(id)?)));
        Ok(vec![filled(function, given)?])
    }),
];

const LONGEST: usize = 20_000;

/// An input is an attribute with a name that no geometry can have.
fn slot(name: &str) -> Arc<str> {
    format!("in:{name}").into()
}

/// A formula or matrix with something for each of these inputs.
pub(super) fn filled<'a>(function: &Data, given: impl IntoIterator<Item = (&'a str, Formula)>) -> Result<Data> {
    let given: HashMap<_, _> = given.into_iter().map(|(name, f)| (slot(name), f)).collect();
    let (all, made) = match function {
        Data::Matrix(matrix) => {
            let all = Formula::filled(matrix.as_flattened(), &given);
            let made: Matrix = std::array::from_fn(|r| std::array::from_fn(|c| all[4 * r + c].clone()));
            (all, Data::Matrix(made.into()))
        }
        Data::Value(formula) => {
            let all = Formula::filled(std::slice::from_ref(formula), &given);
            let made = Data::Value(all[0].clone());
            (all, made)
        }
        other => return Ok(other.clone()),
    };
    ensure!(
        Formula::long(&all) <= LONGEST,
        "The function got too long: repeat it fewer times"
    );
    all.iter().try_for_each(Formula::check)?;
    Ok(made)
}

fn names(typed: &str) -> Result<Vec<&str>> {
    let names: Vec<&str> = typed.split([',', ' ', '\t', '\n']).filter(|n| !n.is_empty()).collect();
    let twice = names.iter().enumerate().any(|(i, name)| names[..i].contains(name));
    ensure!(
        names.len() <= 4 && !twice,
        "Inputs takes up to 4 different names with spaces between; got \"{typed}\""
    );
    Ok(names)
}

fn input(call: &Call) -> Result<Vec<Data>> {
    let name = call.word("name").trim();
    ensure!(
        is_name(name),
        "An input has a name like a or height; got \"{}\"",
        call.word("name")
    );
    let kind = match call.word("kind") {
        "integer" => ValueKind::Whole,
        "yes/no" => ValueKind::Yes,
        "vector" => ValueKind::Vector,
        "colour" => ValueKind::Color,
        "rotation" => ValueKind::Rotation,
        _ => ValueKind::Number,
    };
    let nothing = match kind {
        ValueKind::Rotation => Formula::fixed(&[1.0], kind),
        _ => Formula::fixed(&[], kind),
    };
    let without = call.wired("unwired", kind).unwrap_or(nothing);
    values([Formula::attribute_or(&slot(name), &without)])
}

fn repeat(call: &Call) -> Result<Vec<Data>> {
    let mut last = Data::Value(call.any("start").unwrap_or_else(|| 0.0.into()));
    let Some(function) = call.all("function").next() else {
        return Ok(vec![last]);
    };
    let (name, count) = (call.word("name").trim(), call.word("count").trim());
    for pass in 0..call.number("times") as u32 {
        let pass = Formula::fixed(&[f64::from(pass)], ValueKind::Whole);
        // as in the old app the counter wins when both have the same name
        let result = match last {
            Data::Value(formula) => formula,
            _ => anyhow::bail!("The function gives a matrix, which can't go back into it as a number or vector"),
        };
        last = filled(function, [(name, result), (count, pass)])?;
    }
    Ok(vec![last])
}
