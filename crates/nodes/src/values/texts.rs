// SPDX-License-Identifier: GPL-3.0-or-later
//! Texts: put together, changed, read and written. A list of texts is points with a text each.

use std::sync::Arc;

use anyhow::{Context, Result, anyhow, ensure};
use orrastra_geometry::{Bench, Column, ColumnKind, Cuts, Domain, Formula, Geometry, ValueKind};

use super::lists::{listed, whole};
use super::pictures::{chosen, file};
use super::{quick, values, writing};
use crate::{Call, Data, NodeCode, Reads, Sort};

pub(super) const CODES: &[NodeCode] = &[
    quick("text_change", |call| text(change(call)?)),
    quick("text_find", find),
    NodeCode {
        version: 2,
        ..quick("text_format", |call| {
            let form = match call.texts("form").next() {
                Some(form) => form.clone(),
                None => typed(call.word("form")).into(),
            };
            let mut numbers = vec![];
            for id in ["a", "b", "c", "d"] {
                if let Some(value) = call.any(id) {
                    numbers.push((id, one(&value, id)?));
                }
            }
            let texts: Vec<&str> = call.texts("texts").map(|text| &**text).collect();
            text(writing::filled(&form, &numbers, &texts)?)
        })
    },
    quick("text_from_number", from_number),
    rows("text_from_points", from_points),
    NodeCode {
        version: 2,
        ..rows("text_join", |call| {
            let mut all: Vec<Arc<str>> = call.texts("texts").cloned().collect();
            let name = call.word("name").trim();
            if call.geometries("list").next().is_some() && !name.is_empty() {
                let list = call.geometry("list")?;
                let texts = list.points.get(name);
                let texts = texts.ok_or_else(|| anyhow!("The points of the list have no text called {name}"))?;
                all.extend(said(texts)?);
            }
            text(all.join(&typed(call.word("between"))))
        })
    },
    rows("text_names", names),
    quick("text_number", number),
    NodeCode {
        version: 2,
        ..quick("text_split", |call| {
            let (text, at) = (call.text("text"), call.text("at"));
            let at = typed(&at);
            let parts: Vec<Arc<str>> = match (text.is_empty(), at.is_empty()) {
                (true, _) => vec![],
                (_, true) => text.chars().map(|c| c.to_string().into()).collect(),
                _ => text.split(&at).map(Into::into).collect(),
            };
            ensure!(parts.len() <= MOST, "That is too many parts");
            Ok(vec![listed(call.bench, parts, "text")?.into()])
        })
    },
    file("text_file", &[Reads::File("file")], |call| {
        let path = chosen(call, "file")?.context("Choose a file")?;
        ensure!(
            std::fs::metadata(&path)?.len() <= 4 * MOST as u64,
            "{} is too long for a text",
            path.display()
        );
        let bytes = std::fs::read(&path)?;
        let read = String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes));
        text(read.replace("\r\n", "\n"))
    }),
    quick("text_tags", |call| {
        let (want, have) = (call.text("filter"), call.text("tags"));
        let have: Vec<&str> = have.split(',').map(str::trim).collect();
        let fits = |all: &str| {
            let mut tags = all.split('+').map(str::trim).filter(|tag| !tag.is_empty());
            tags.all(|tag| match tag.strip_prefix('!') {
                Some(not) => !have.contains(&not.trim()),
                None => have.contains(&tag),
            })
        };
        let mut want = want.split(',').map(str::trim).filter(|w| !w.is_empty()).peekable();
        values([Formula::yes(want.peek().is_none() || want.any(fits))])
    }),
    NodeCode {
        version: 2,
        ..quick("text_text", |call| text(typed(call.word("text"))))
    },
    quick("text_warning", |call| {
        let geometry = call.with_copies("geometry")?;
        if one(&call.yes("show"), "show")? == 0.0 {
            return Ok(vec![geometry.clone().into()]);
        }
        let message = call.text("message");
        ensure!(call.word("level") != "error", "{message}");
        let mut noted = geometry.clone();
        let note = Column::texts(call.bench, &Cuts::even(1), move |_| Ok(vec![message.clone()]))?;
        noted.whole.set("note", note);
        Ok(vec![noted.into()])
    }),
];

const fn rows(of: &'static str, work: super::Work) -> NodeCode {
    NodeCode {
        sort: Sort::Rows,
        ..quick(of, work)
    }
}

const MOST: usize = 1_000_000; // letters in one text

fn text(text: String) -> Result<Vec<Data>> {
    let long = text.len() > MOST && text.chars().count() > MOST;
    ensure!(!long, "The text would be longer than a million letters");
    Ok(vec![Data::Text(text.into())])
}

/// A value that is one number for everything, as a text needs it.
fn one(value: &Formula, what: &str) -> Result<f64> {
    value.check()?;
    let all = value.everywhere().ok_or_else(|| {
        anyhow!(
            "{what} changes from point to point, and a text is one for all of them; read one point with Sample Index"
        )
    })?;
    Ok(all[0].into())
}

/// What a person typed, with \n as a new line and \t as a tab. A Windows path stays as it is, and so does a piece of one, such as
/// `\textures\wood.png`: it is known by a backslash before a letter that means nothing with it.
pub(crate) fn typed(text: &str) -> String {
    let start = text.trim_start();
    let start = start.strip_prefix('"').unwrap_or(start);
    let drive = start.starts_with(|c: char| c.is_ascii_alphabetic()) && start[1..].starts_with(":\\");
    let server = start.strip_prefix("\\\\").is_some_and(|rest| {
        let name = rest.split(['\\', '\n']).next().unwrap_or("");
        name.starts_with(|c: char| c.is_alphanumeric() || c == '_') && rest[name.len()..].starts_with('\\')
    });
    if drive || server {
        return text.into();
    }
    let mut made = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(c) = letters.next() {
        let meant = match (c, letters.peek()) {
            ('\\', Some('n')) => '\n',
            ('\\', Some('t')) => '\t',
            ('\\', Some('\\')) => '\\',
            ('\\', Some(c)) if c.is_alphanumeric() || "._".contains(*c) => return text.into(),
            _ => {
                made.push(c);
                continue;
            }
        };
        letters.next();
        made.push(meant);
    }
    made
}

fn change(call: &Call) -> Result<String> {
    let text = call.text("text");
    Ok(match call.word("change") {
        "lower case" => text.to_lowercase(),
        "backwards" => text.chars().rev().collect(),
        "part" => {
            let (from, long) = (call.number("start"), call.number("length"));
            let from_letter = from.max(0.0) as usize;
            text.chars()
                .take((from + long).max(0.0) as usize)
                .skip(from_letter)
                .collect()
        }
        "replace" => {
            let (find, with) = (call.text("find"), call.text("with"));
            if find.is_empty() {
                return Ok(text.to_string());
            }
            let many = text.matches(&*find).count();
            ensure!(
                text.len() + many * with.len() <= 4 * MOST + many * find.len(),
                "The text would be longer than a million letters"
            );
            text.replace(&*find, &with)
        }
        "trim" => {
            let off = call.text("find");
            let gone = |c: char| off.contains(c) || call.on("spaces") && c.is_whitespace();
            match call.word("ends") {
                "start" => text.trim_start_matches(gone).into(),
                "end" => text.trim_end_matches(gone).into(),
                _ => text.trim_matches(gone).into(),
            }
        }
        _ => text.to_uppercase(),
    })
}

fn find(call: &Call) -> Result<Vec<Data>> {
    let (text, find) = (call.text("text"), call.text("find"));
    let first = match call.word("from") {
        "end" => text.rfind(&*find),
        _ => text.find(&*find),
    };
    let first = first.filter(|_| !find.is_empty()).unwrap_or(0);
    let many = if find.is_empty() {
        0
    } else {
        text.matches(&*find).count()
    };
    values([
        whole(text.chars().count() as u64),
        whole(text[..first].chars().count() as u64),
        whole(many as u64),
        Formula::yes(text.contains(&*find)),
        Formula::yes(text.starts_with(&*find)),
        Formula::yes(text.ends_with(&*find)),
        Formula::yes(text == find),
    ])
}

/// The number a text starts with, and how many letters it took.
fn number(call: &Call) -> Result<Vec<Data>> {
    let text = call.text("text");
    let minus = usize::from(text.starts_with('-'));
    let digits = |text: &str, base: u32| text.len() - text.trim_start_matches(|c: char| c.is_digit(base)).len();
    if call.on("whole") {
        let base = call.number("base") as u32;
        let long = digits(&text[minus..], base);
        let found = i64::from_str_radix(&text[..minus + long], base).ok();
        let found = found.filter(|n| long > 0 && i32::try_from(*n).is_ok());
        let long = found.map_or(0, |_| minus + long);
        let found = Formula::fixed(&[found.unwrap_or(0) as f64], ValueKind::Whole);
        return values([found, whole(long as u64)]);
    }
    let rest = &text[minus..];
    let word = ["infinity", "inf", "nan"].into_iter().find(|word| {
        rest.get(..word.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(word))
    });
    let long = word.map_or_else(
        || {
            let before = digits(rest, 10);
            let point = usize::from(rest[before..].starts_with('.'));
            let behind = if point == 1 { digits(&rest[before + 1..], 10) } else { 0 };
            if before + behind == 0 {
                return 0;
            }
            let long = before + point + behind;
            let power = rest[long..].strip_prefix(['e', 'E']).map_or(0, |power| {
                let sign = usize::from(power.starts_with(['-', '+']));
                match digits(&power[sign..], 10) {
                    0 => 0,
                    many => 1 + sign + many,
                }
            });
            long + power
        },
        str::len,
    );
    let found: f64 = match long {
        0 => 0.0,
        _ => text[..minus + long].parse()?,
    };
    let found = if found.is_nan() { 0.0 } else { found };
    values([
        Formula::number(found),
        whole(if long == 0 { 0 } else { minus + long } as u64),
    ])
}

fn from_number(call: &Call) -> Result<Vec<Data>> {
    let x = one(&call.value("value"), "The value")?;
    if !call.on("whole") {
        let digits = call.number("decimals") as usize;
        return text(format!("{x:.digits$}").to_lowercase());
    }
    ensure!(x.is_finite(), "The value is not a number that can be written whole");
    let (mut rest, base) = (x.abs() as u128, call.number("base") as u32);
    let mut digits = vec![];
    while rest > 0 || digits.is_empty() {
        digits.push(char::from_digit((rest % u128::from(base)) as u32, base).expect("below the base"));
        rest /= u128::from(base);
    }
    let minus = if x <= -1.0 { "-" } else { "" };
    let long = (call.number("digits") as usize).saturating_sub(minus.len());
    let digits: String = digits.into_iter().rev().collect();
    text(format!("{minus}{digits:0>long$}"))
}

fn domain(word: &str) -> Domain {
    match word {
        "vertex" => Domain::Corner,
        "prim" => Domain::Face,
        "detail" => Domain::Whole,
        _ => Domain::Point,
    }
}

/// Each row as a text.
fn said(column: &Column) -> Result<Vec<Arc<str>>> {
    if column.kind == ColumnKind::Text {
        return column.all_texts();
    }
    let is_whole = matches!(column.kind, ColumnKind::Whole | ColumnKind::Yes);
    let say = |x: &f32| {
        if is_whole {
            x.to_string()
        } else {
            writing::plain((*x).into())
        }
    };
    let rows = column.all_reals()?;
    let rows = rows.chunks(column.size()).map(|row| match row {
        [x] => say(x).into(),
        row => format!("[{}]", row.iter().map(say).collect::<Vec<_>>().join(" ")).into(),
    });
    Ok(rows.collect())
}

fn from_points(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.geometry("geometry")?;
    let (domain, name) = (domain(call.word("on")), call.word("name").trim());
    let row = one(&call.whole("index"), "The index")?;
    let rows = geometry.rows(domain);
    let column = rows
        .get(name)
        .ok_or_else(|| anyhow!("There is no {} attribute called {name}", domain.said()))?;
    let is_there = row >= 0.0 && row < rows.many() as f64;
    let text = match is_there {
        true => said(&column.picked(call.bench, &Cuts::even(1), &Arc::new(vec![row as u64]))?)?.remove(0),
        false => "".into(),
    };
    Ok(vec![Data::Text(text), Data::Value(Formula::yes(is_there))])
}

/// The names of all materials on faces, in the order they first come. The first face that has each is known so too.
pub(super) fn materials(bench: &Bench, geometry: &Geometry) -> Result<Vec<Arc<str>>> {
    let Some(column) = geometry.faces.get("material").filter(|c| c.kind == ColumnKind::Text) else {
        return Ok(vec![]);
    };
    let of = column.clone();
    let blocks = bench.job.share(column.blocks().len(), move |i| {
        let mut names: Vec<Arc<str>> = vec![];
        for name in of.text_block(i)? {
            // most faces have what the one before them had
            if names.last() != Some(&name) && !names.contains(&name) {
                names.push(name);
            }
        }
        Ok(names)
    })?;
    let mut names: Vec<Arc<str>> = vec![];
    for name in blocks.into_iter().flatten() {
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

/// What a gas has: its channels are written down for the whole geometry.
fn channels(geometry: &Geometry) -> Result<Vec<Arc<str>>> {
    let written = geometry
        .whole
        .get("gas_channels")
        .filter(|c| c.kind == ColumnKind::Text);
    let written = written.map_or(Ok(vec![]), Column::all_texts)?;
    let names = written.iter().flat_map(|all| all.split([',', ' ']));
    Ok(names.map(|name| name.trim().into()).collect())
}

fn names(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let domains: Vec<Domain> = match call.word("on") {
        "anything" => Domain::ALL.into(),
        one => vec![domain(one)],
    };
    let mut names: Vec<Arc<str>> = match call.word("of") {
        "groups" => {
            let groups = domains.iter().flat_map(|domain| &geometry.rows(*domain).groups);
            groups.map(|(name, _)| name.clone()).collect()
        }
        "materials" => materials(call.bench, &*call.geometry("geometry")?)?,
        "pieces" => match geometry.faces.get("piece") {
            Some(pieces) => said(pieces)?,
            None => vec![],
        },
        "volume channels" => channels(geometry)?,
        _ => {
            let wanted = |kind: ColumnKind, size: usize| match call.word("type") {
                "number" => (kind, size) == (ColumnKind::Real(1), 1),
                "integer" => kind == ColumnKind::Whole,
                "vector" => (kind, size) == (ColumnKind::Real(3), 3),
                "color or four" => (kind, size) == (ColumnKind::Real(4), 4),
                "text" => kind == ColumnKind::Text,
                _ => true,
            };
            let all = domains.iter().flat_map(|domain| &geometry.rows(*domain).attributes);
            let all = all.filter(|(_, column)| wanted(column.kind, column.size()));
            all.map(|(name, _)| name.clone()).collect()
        }
    };
    let mut seen = std::collections::HashSet::new();
    names.retain(|name| !name.is_empty() && seen.insert(name.clone()));
    let many = names.len() as u64;
    let list = listed(call.bench, names, "name")?;
    Ok(vec![list.into(), Data::Value(whole(many))])
}
