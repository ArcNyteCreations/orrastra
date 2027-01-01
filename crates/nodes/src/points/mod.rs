// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that make points, faces, curves and copies, or change them.

mod attributes;
mod by_point;
mod change;
mod close;
mod copies;
mod curves;
mod lay_out;
mod make;
mod scatter;

pub(crate) use close::close;
pub(crate) use copies::lost;
pub(crate) use curves::{directions, sides};

use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_geometry::{Bits, Column, ColumnKind, Domain, Element, Formula, Geometry, Rows, ValueKind};

pub(crate) use change::with_turns;

use crate::{Call, Data, NodeCode, Sort};

pub(crate) const CODES: &[&[NodeCode]] = &[
    attributes::CODES,
    by_point::CODES,
    change::CODES,
    copies::CODES,
    curves::CODES,
    lay_out::CODES,
    make::CODES,
    scatter::CODES,
];

const fn code(of: &'static str, sort: Sort, work: fn(&Call) -> Result<Vec<Data>>) -> NodeCode {
    NodeCode {
        of,
        version: 1,
        reads: &[],
        sort,
        work,
    }
}

/// The part of a geometry that a setting names, in the words of the old app.
pub(crate) fn domain(call: &Call, id: &str) -> Domain {
    match call.word(id) {
        "vertex" => Domain::Corner,
        "prim" => Domain::Face,
        "detail" => Domain::Whole,
        _ => Domain::Point,
    }
}

/// What someone typed as the name of an attribute or group.
pub(crate) fn named<'a>(what: &str, typed: &'a str) -> Result<&'a str> {
    let name = typed.trim();
    let name = name.strip_prefix('@').unwrap_or(name);
    let good = |c: char| c.is_ascii_alphanumeric() || c == '_';
    ensure!(
        !name.is_empty()
            && name.len() <= 64
            && name.chars().all(good)
            && !name.starts_with(|c: char| c.is_ascii_digit()),
        "{what} must be a name like Cd or pscale: a letter first, then letters, digits or _; got \"{typed}\""
    );
    Ok(name)
}

/// Whether a name fits a pattern: `*` is any text, `?` any letter, `[ab]` one of these and `[!ab]` none of them.
pub(crate) fn fits(name: &[u8], pattern: &[u8]) -> bool {
    let Some((first, rest)) = pattern.split_first() else {
        return name.is_empty();
    };
    if *first == b'*' {
        return (0..=name.len()).any(|cut| fits(&name[cut..], rest));
    }
    let Some((letter, name)) = name.split_first() else {
        return false;
    };
    let end = rest.iter().skip(1).position(|c| *c == b']').map(|i| i + 1);
    match (first, end) {
        (b'?', _) => fits(name, rest),
        (b'[', Some(end)) => {
            let (not, mut letters) = match rest[0] {
                b'!' => (true, &rest[1..end]),
                _ => (false, &rest[..end]),
            };
            let mut found = false;
            while let Some(from) = letters.first() {
                let to = if letters.len() > 2 && letters[1] == b'-' {
                    letters[2]
                } else {
                    *from
                };
                found |= (*from..=to).contains(letter);
                letters = &letters[if letters.len() > 2 && letters[1] == b'-' { 3 } else { 1 }..];
            }
            found != not && fits(name, &rest[end + 1..])
        }
        _ => letter == first && fits(name, rest),
    }
}

/// The rows that the setting `group` names. None for all.
fn group(call: &Call, geometry: &Geometry, domain: Domain) -> Result<Option<Column>> {
    geometry.chosen(call.bench, domain, call.word("group"))
}

/// What a formula gives, as a column of its own.
fn worked(call: &Call, geometry: &Geometry, domain: Domain, of: &Formula) -> Result<Column> {
    let made = geometry.set(call.bench, domain, &[("", of.clone())], None)?;
    Ok(made.rows(domain).get("").expect("just set").clone())
}

/// The rows where the value in `where` is yes, as a group. None when nothing is wired in, which means all.
pub(crate) fn only(call: &Call, geometry: &Geometry, domain: Domain) -> Result<Option<Column>> {
    let Some(only) = call.wired("where", ValueKind::Yes) else {
        return Ok(None);
    };
    let from = worked(call, geometry, domain, &only)?;
    let cuts = &geometry.rows(domain).cuts;
    let yes = |rows: &[f32]| rows.iter().map(|x| u8::from(*x > 0.5)).collect();
    Column::make_from(call.bench, cuts, 1, vec![from], move |_, from| Ok(yes(&from[0]))).map(Some)
}

/// As [`only`], all rows when nothing is wired in.
fn only_bits(call: &Call, geometry: &Geometry, domain: Domain) -> Result<Bits> {
    match only(call, geometry, domain)? {
        Some(only) => only.bits(call.bench),
        None => Ok(Bits::same(true, geometry.rows(domain).many())),
    }
}

/// `value` on the rows that `only` says. The others keep what they had in `old`, or get `rest`.
fn filled<T: Element>(
    call: &Call,
    rows: &Rows,
    (old, only): (Option<Column>, Option<Column>),
    value: Vec<T>,
    rest: T,
) -> Result<Column> {
    let size = value.len();
    Column::make_each(call.bench, &rows.cuts, size, move |i, rows| {
        let mut all = match &old {
            Some(old) => old.block(i, |old: &[T]| old.to_vec())?,
            None => vec![rest; (rows.end - rows.start) as usize * size],
        };
        let each = all.chunks_exact_mut(size);
        match &only {
            None => each.for_each(|row| row.copy_from_slice(&value)),
            Some(only) => only.block(i, |only: &[u8]| {
                let some = each.zip(only).filter(|(_, only)| **only != 0);
                some.for_each(|(row, _)| row.copy_from_slice(&value));
            })?,
        }
        Ok(all)
    })
}

/// As [`filled`], for a text.
fn filled_texts(
    call: &Call,
    rows: &Rows,
    (old, only): (Option<Column>, Option<Column>),
    value: &str,
) -> Result<Column> {
    let (value, none): (Arc<str>, Arc<str>) = (value.into(), "".into());
    Column::texts_each(call.bench, &rows.cuts, move |i, rows| {
        let mut all = match &old {
            Some(old) => old.text_block(i)?,
            None => vec![none.clone(); (rows.end - rows.start) as usize],
        };
        match &only {
            None => all.fill(value.clone()),
            Some(only) => only.block(i, |only: &[u8]| {
                let some = all.iter_mut().zip(only).filter(|(_, only)| **only != 0);
                some.for_each(|(row, _)| *row = value.clone());
            })?,
        }
        Ok(all)
    })
}

/// An attribute with numbers, on this part and no other.
fn numbers_of<'a>(geometry: &'a Geometry, domain: Domain, name: &str) -> Result<&'a Column> {
    let found = attribute(geometry, domain, name)?;
    ensure!(found.kind != ColumnKind::Text, "{name} holds text, not numbers");
    Ok(found)
}

/// An attribute on this part and no other.
fn attribute<'a>(geometry: &'a Geometry, domain: Domain, name: &str) -> Result<&'a Column> {
    let rows = geometry.rows(domain);
    rows.get(name).ok_or_else(|| {
        let there: Vec<&str> = rows.attributes.iter().map(|(name, _)| &**name).collect();
        let there = match there[..] {
            [] => "there are none".into(),
            _ => format!("there are: {}", there.join(", ")),
        };
        anyhow::anyhow!("There is no {} attribute called {name}; {there}", domain.said())
    })
}
