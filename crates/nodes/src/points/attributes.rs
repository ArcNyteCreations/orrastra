// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that make, change, move and take away attributes and groups.

use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_geometry::near::{Points, Triangles};
use orrastra_geometry::{Bench, Column, ColumnKind, Cuts, Domain, Formula, Geometry, ValueKind};

use super::{attribute, code, domain, filled, filled_texts, fits, group, named, numbers_of, only, worked};
use crate::{Call, Data, NodeCode, Sort};

pub(super) const CODES: &[NodeCode] = &[
    code("attribute_create", Sort::Rows, create),
    code("attribute_delete", Sort::Rows, delete),
    code("attribute_promote", Sort::Whole(promote_needs), promote),
    code("attribute_randomize", Sort::Rows, randomize),
    code("attribute_transfer", Sort::Whole(transfer_needs), transfer),
    code("group_create", Sort::Rows, group_create),
    code("material_change", Sort::Rows, material_change),
    code("value_group", Sort::Rows, value_group),
    code("value_store", Sort::Rows, store),
];

fn create(call: &Call) -> Result<Vec<Data>> {
    let mut new = call.with_copies("geometry")?.clone();
    let (on, name) = (domain(call, "element"), named("Name", call.word("name"))?);
    let kind = match call.word("type") {
        "int" => ColumnKind::Whole,
        "vector" => ColumnKind::Real(3),
        "string" => ColumnKind::Text,
        _ => ColumnKind::Real(1),
    };
    ensure!(
        on != Domain::Point || name != "P" || kind == ColumnKind::Real(3),
        "P is where the points are; it needs the type vector"
    );
    let value = call.numbers::<3>("value");
    let only = if on == Domain::Whole {
        None
    } else {
        group(call, &new, on)?
    };
    let rows = new.rows_mut(on);
    let had = rows.get(name);
    // sensible for those outside the group
    let rest = match name {
        "pscale" if had.is_none() => 1.0,
        "density" if had.is_none() => 1000.0,
        _ => 0.0,
    };
    let from = (had.filter(|c| c.kind == kind).cloned(), only);
    let made = match kind {
        ColumnKind::Text => filled_texts(call, rows, from, call.word("text"))?,
        ColumnKind::Whole => filled(call, rows, from, vec![value[0].round_ties_even() as i64], 0)?,
        ColumnKind::Real(1) => filled(call, rows, from, vec![value[0] as f32], rest)?,
        _ => filled(call, rows, from, value.map(|x| x as f32).to_vec(), 0.0)?,
    };
    rows.set(name, made);
    Ok(vec![new.into()])
}

/// Number `k` of the row, 0 up to 1, always the same for the same seed.
fn chance(row: u64, seed: i64, size: usize, k: usize) -> f64 {
    let x = row.wrapping_mul(size as u64).wrapping_add(k as u64);
    let x = x ^ (seed as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (orrastra_geometry::mixed_id(x as i64, 1) as u64 >> 11) as f64 / (1u64 << 53) as f64
}

fn randomize(call: &Call) -> Result<Vec<Data>> {
    let mut new = call.with_copies("geometry")?.clone();
    let (on, name) = (domain(call, "element"), named("Name", call.word("name"))?);
    let size = if call.word("type") == "vector" { 3 } else { 1 };
    let (low, high, seed) = (
        call.numbers::<3>("min"),
        call.numbers::<3>("max"),
        call.number("seed") as i64,
    );
    let only = group(call, &new, on)?;
    let rows = new.rows_mut(on);
    let had = rows.get(name).cloned();
    if let Some(had) = &had {
        ensure!(
            had.kind == ColumnKind::Real(size),
            "{name} holds {} already, not {}",
            had.kind.said(),
            ColumnKind::Real(size).said()
        );
    }
    let made = Column::make_each(call.bench, &rows.cuts, size, move |i, rows| {
        let many = (rows.end - rows.start) as usize;
        let mut all = match &had {
            Some(had) => had.block(i, |had: &[f32]| had.to_vec())?,
            None => vec![0.0; many * size],
        };
        let picked = match &only {
            Some(only) => only.block(i, |only: &[u8]| only.to_vec())?,
            None => vec![1; many],
        };
        for ((row, all), _) in rows
            .zip(all.chunks_exact_mut(size))
            .zip(picked)
            .filter(|(_, p)| *p != 0)
        {
            for (k, x) in all.iter_mut().enumerate() {
                *x = (low[k] + chance(row, seed, size, k) * (high[k] - low[k])) as f32;
            }
        }
        Ok(all)
    })?;
    rows.set(name, made);
    Ok(vec![new.into()])
}

fn delete(call: &Call) -> Result<Vec<Data>> {
    let mut new = call.geometry("geometry")?.into_owned();
    let on = domain(call, "element");
    for pattern in call.word("names").split_whitespace() {
        let place = |name: &str| on == Domain::Point && name == "P";
        let fits = |name: &str| fits(name.as_bytes(), pattern.as_bytes());
        new.rows_mut(on)
            .attributes
            .retain(|(name, _)| place(name) || !fits(name));
    }
    Ok(vec![new.into()])
}

fn promote_needs(call: &Call) -> Result<u64> {
    let geometry = call.geometry("geometry")?;
    let (from, to) = (domain(call, "from"), domain(call, "to"));
    Ok(match (from, to) {
        (_, Domain::Whole) | (Domain::Whole, _) => 0,
        _ => {
            let bytes = attribute(&geometry, from, call.word("name").trim()).map_or(0, |c| 2 * c.bytes());
            bytes + 8 * geometry.corners.many() + 40 * geometry.rows(to).many()
        }
    })
}

/// What many values become: for each number of a row the sum, the smallest or the biggest, and how many there were.
#[derive(Clone)]
struct Gathered {
    all: Vec<f64>,
    many: Vec<u64>,
    size: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    Average,
    Sum,
    Smallest,
    Biggest,
}

impl How {
    fn both(self, a: f64, b: f64) -> f64 {
        match self {
            How::Average | How::Sum => a + b,
            How::Smallest => a.min(b),
            How::Biggest => a.max(b),
        }
    }
}

impl Gathered {
    fn new(rows: usize, size: usize, how: How) -> Gathered {
        let first = match how {
            How::Average | How::Sum => 0.0,
            How::Smallest => f64::INFINITY,
            How::Biggest => f64::NEG_INFINITY,
        };
        Gathered {
            all: vec![first; rows * size],
            many: vec![0; rows],
            size,
        }
    }

    fn add(&mut self, to: usize, row: &[f64], how: How) {
        self.many[to] += 1;
        let old = &mut self.all[to * self.size..][..self.size];
        old.iter_mut().zip(row).for_each(|(old, x)| *old = how.both(*old, *x));
    }

    fn done(mut self, how: How) -> Vec<f64> {
        for (row, many) in self.all.chunks_exact_mut(self.size).zip(&self.many) {
            for x in row {
                *x = match (how, many) {
                    (_, 0) => 0.0,
                    (How::Average, many) => *x / *many as f64,
                    _ => *x,
                };
            }
        }
        self.all
    }
}

/// The numbers of a block with all their digits.
fn exact(column: &Column, i: usize) -> Result<Vec<f64>> {
    match column.kind {
        ColumnKind::Whole => column.block(i, |all: &[i64]| all.iter().map(|x| *x as f64).collect()),
        _ => column.reals(i, |all| all.iter().map(|x| f64::from(*x)).collect()),
    }
}

/// Numbers as a column of whole ones, or not.
fn column_of(bench: &Bench, cuts: &Cuts, size: usize, whole: bool, all: Vec<f64>) -> Result<Column> {
    match whole {
        true => Column::from_vec(bench, cuts, 1, all.into_iter().map(|x| x as i64).collect()),
        false => Column::from_vec(bench, cuts, size, all.into_iter().map(|x| x as f32).collect()),
    }
}

fn promote(call: &Call) -> Result<Vec<Data>> {
    let mut new = call.geometry("geometry")?.into_owned();
    let (from, to) = (domain(call, "from"), domain(call, "to"));
    let name = named("Name", call.word("name"))?;
    ensure!(from != to, "From and To are the same: the {}", from.said());
    let column = attribute(&new, from, name)?.clone();
    let how = match call.word("method") {
        "first" => None,
        "sum" => Some(How::Sum),
        "min" => Some(How::Smallest),
        "max" => Some(How::Biggest),
        _ => Some(How::Average),
    };
    ensure!(
        how.is_none() || column.kind != ColumnKind::Text,
        "{name} holds text, which only the method \"first\" can move"
    );
    let cuts = new.rows(to).cuts.clone();
    let (bench, size) = (call.bench, column.size());
    let whole = column.kind == ColumnKind::Whole && how != Some(How::Average);
    let made = match how {
        _ if from == Domain::Whole => column.taken(bench, &cuts, |rows| vec![0; (rows.end - rows.start) as usize])?,
        None if to == Domain::Whole => column.beginning().taken(bench, &cuts, |_| vec![0])?,
        Some(how) if to == Domain::Whole => {
            let of = column.clone();
            let parts = bench.job.share(column.blocks().len(), move |i| {
                let mut part = Gathered::new(1, size, how);
                exact(&of, i)?.chunks_exact(size).for_each(|row| part.add(0, row, how));
                Ok(part)
            })?;
            let mut all = Gathered::new(1, size, how);
            for part in parts {
                all.all
                    .iter_mut()
                    .zip(&part.all)
                    .for_each(|(a, b)| *a = how.both(*a, *b));
                all.many[0] += part.many[0];
            }
            column_of(bench, &cuts, size, whole, all.done(how))?
        }
        _ => {
            // each corner takes from its point to its face, or back
            let points: Vec<i64> = new.build.point.all()?;
            let starts = new.starts()?;
            let ends = starts.windows(2).enumerate();
            let corners = ends.flat_map(|(face, ends)| (ends[0]..ends[1]).map(move |c| (face, c as usize)));
            let ways = corners.map(|(face, c)| match from {
                Domain::Point => (points[c] as usize, face),
                _ => (face, points[c] as usize),
            });
            let rows = cuts.rows() as usize;
            match how {
                None => {
                    let mut first = vec![u64::MAX; rows];
                    ways.for_each(|(from, to)| first[to] = if first[to] == u64::MAX { from as u64 } else { first[to] });
                    column.picked(bench, &cuts, &Arc::new(first))?
                }
                Some(how) => {
                    let mut old = vec![];
                    (0..column.blocks().len()).try_for_each(|i| {
                        old.extend(exact(&column, i)?);
                        anyhow::Ok(())
                    })?;
                    let mut all = Gathered::new(rows, size, how);
                    ways.for_each(|(from, to)| all.add(to, &old[from * size..][..size], how));
                    column_of(bench, &cuts, size, whole, all.done(how))?
                }
            }
        }
    };
    if !call.on("keep") && (from, name) != (Domain::Point, "P") {
        new.rows_mut(from).remove(name);
    }
    new.rows_mut(to).set(name, made);
    Ok(vec![new.into()])
}

/// Whether a row is in, by its number and what its columns hold.
type Test = Box<dyn Fn(u64, &[f32]) -> bool + Send + Sync>;

fn group_create(call: &Call) -> Result<Vec<Data>> {
    let mut new = call.with_copies("geometry")?.clone();
    let (on, name) = (domain(call, "element"), named("Group Name", call.word("name"))?);
    let cuts = new.rows(on).cuts.clone();
    let yes = |of: Vec<Column>, yes: Test| {
        let size = of.first().map_or(1, Column::size);
        Column::make_from(call.bench, &cuts, 1, of, move |first, all| {
            let rows = all[0].chunks_exact(size).enumerate();
            Ok(rows.map(|(i, row)| u8::from(yes(first + i as u64, row))).collect())
        })
    };
    let mut made = match call.word("mode") {
        "bounding box" => {
            let [low, high] = ["lo", "hi"].map(|id| call.numbers::<3>(id).map(|x| x as f32));
            let place = new.seen_from(call.bench, on, "P")?.expect("points have a place");
            let inside = move |_, p: &[f32]| (0..3).all(|k| low[k] <= p[k] && p[k] <= high[k]);
            yes(vec![place], Box::new(inside))?
        }
        "numbers" => match new.chosen(call.bench, on, call.word("numbers"))? {
            Some(chosen) => chosen,
            None => Column::nothing(call.bench, ColumnKind::Yes, &cuts)?,
        },
        "random" => {
            let (share, seed) = (call.number("fraction"), call.number("seed") as i64);
            Column::make(call.bench, &cuts, 1, move |rows| {
                Ok(rows.map(|row| u8::from(chance(row, seed, 1, 0) < share)).collect())
            })?
        }
        "attribute" => {
            let of = numbers_of(&new, on, named("Attribute", call.word("attribute"))?)?.clone();
            let (value, compare) = (call.number("value") as f32, call.word("compare").to_string());
            let fits = move |_, row: &[f32]| match &*compare {
                ">" => row[0] > value,
                ">=" => row[0] >= value,
                "<" => row[0] < value,
                "<=" => row[0] <= value,
                "==" => row[0] == value,
                _ => row[0] != value,
            };
            yes(vec![of], Box::new(fits))?
        }
        _ => filled(call, new.rows(on), (None, None), vec![1u8], 0)?,
    };
    let combine = call.word("combine").to_string();
    if let Some(old) = new.rows(on).group(name).filter(|_| combine != "replace") {
        made = Column::make_from(call.bench, &cuts, 1, vec![old.clone(), made], move |_, both| {
            let rows = both[0].iter().zip(&*both[1]).map(|(old, new)| (*old > 0.0, *new > 0.0));
            let both = rows.map(|(old, new)| match &*combine {
                "union" => old || new,
                "intersect" => old && new,
                _ => old && !new,
            });
            Ok(both.map(u8::from).collect())
        })?;
    }
    new.rows_mut(on).set_group(name, made);
    Ok(vec![new.into()])
}

fn value_group(call: &Call) -> Result<Vec<Data>> {
    let mut new = call.with_copies("geometry")?.clone();
    let typed = call.text("name");
    let (on, name) = (domain(call, "on"), named("Group Name", &typed)?);
    let made = match only(call, &new, on)? {
        Some(only) => only,
        None => filled(call, new.rows(on), (None, None), vec![1u8], 0)?,
    };
    new.rows_mut(on).set_group(name, made);
    Ok(vec![new.into()])
}

fn store(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let typed = call.text("name");
    let (on, name) = (domain(call, "on"), named("Name", &typed)?);
    let matrix = call.all("value").find_map(|data| match data {
        Data::Matrix(rows) => Some(rows),
        _ => None,
    });
    let Some(matrix) = matrix else {
        let value = call
            .any("value")
            .unwrap_or_else(|| Formula::vector(call.numbers("number")));
        let only = call.wired("where", ValueKind::Yes);
        let made = geometry.set(call.bench, on, &[(name, value)], only.as_ref())?;
        return Ok(vec![made.into()]);
    };
    let only = only(call, geometry, on)?;
    let mut new = geometry.clone();
    for (row, end) in matrix.iter().zip(["_x", "_y", "_z", "_w"]) {
        let name = format!("{name}{end}");
        let had = geometry.rows(on).get(&name).filter(|c| c.kind == ColumnKind::Real(4));
        let mut from: Vec<Column> = row
            .iter()
            .map(|x| worked(call, geometry, on, x))
            .collect::<Result<_>>()?;
        from.extend(only.clone());
        from.extend(had.filter(|_| only.is_some()).cloned());
        let picks = only.is_some();
        let made = Column::make_from(call.bench, &new.rows(on).cuts, 4, from, move |_, from| {
            let one = |i: usize| -> [f32; 4] {
                match picks && from[4][i] == 0.0 {
                    false => std::array::from_fn(|k| from[k][i]),
                    true => std::array::from_fn(|k| from.get(5).map_or(0.0, |had| had[4 * i + k])),
                }
            };
            Ok((0..from[0].len()).flat_map(one).collect())
        })?;
        new.rows_mut(on).set(&name, made);
    }
    Ok(vec![new.into()])
}

/// One material for another, or each face the material with the number that a value says, of those that are there.
fn material_change(call: &Call) -> Result<Vec<Data>> {
    let mut new = call.geometry("geometry")?.into_owned();
    let (cuts, bench) = (new.faces.cuts.clone(), call.bench);
    let had = match new.faces.get("material").filter(|c| c.kind == ColumnKind::Text) {
        Some(had) => had.clone(),
        None => Column::nothing(bench, ColumnKind::Text, &cuts)?,
    };
    let only = only(call, &new, Domain::Face)?;
    let mut change: Vec<Arc<str>> = vec![];
    let mut which = None;
    let old: Arc<str> = call.word("old").trim().into();
    if call.word("by") == "replace" {
        change.push(call.word("new").trim().into());
        ensure!(!change[0].is_empty(), "Choose the new material");
    } else {
        // the materials in the order they first come
        let of = had.clone();
        let blocks = bench.job.share(had.blocks().len(), move |i| {
            let mut there: Vec<Arc<str>> = vec![];
            for text in of.text_block(i)? {
                if !text.is_empty() && !there.contains(&text) {
                    there.push(text);
                }
            }
            Ok(there)
        })?;
        for text in blocks.into_iter().flatten() {
            if !change.contains(&text) {
                change.push(text);
            }
        }
        let index = call.wired("index", ValueKind::Whole);
        let index = index.unwrap_or_else(|| call.value("index").to(ValueKind::Whole));
        which = Some(worked(call, &new, Domain::Face, &index)?);
    }
    let made = Column::texts_each(bench, &cuts, move |i, _| {
        let mut all = had.text_block(i)?;
        let only = only
            .as_ref()
            .map(|c| c.block(i, |only: &[u8]| only.to_vec()))
            .transpose()?;
        let which = which
            .as_ref()
            .map(|c| c.block(i, |all: &[i64]| all.to_vec()))
            .transpose()?;
        for (k, text) in all
            .iter_mut()
            .enumerate()
            .filter(|(k, _)| only.as_ref().is_none_or(|only| only[*k] != 0))
        {
            let new = match &which {
                Some(which) => usize::try_from(which[k]).ok().and_then(|w| change.get(w)),
                None => change.first().filter(|_| *text == old && !old.is_empty()),
            };
            new.into_iter().for_each(|new| *text = new.clone());
        }
        Ok(all)
    })?;
    new.faces.set("material", made);
    Ok(vec![new.into()])
}

fn transfer_needs(call: &Call) -> Result<u64> {
    let (geometry, source) = (call.geometry("geometry")?, call.geometry("source")?);
    let rows = geometry.rows(domain(call, "on")).many();
    let biggest = Domain::ALL[..3].iter().flat_map(|d| &source.rows(*d).attributes);
    Ok(source.held_needs(8) + 48 * rows + biggest.map(|(_, c)| c.bytes()).max().unwrap_or(0))
}

/// Attributes from another geometry.
fn transfer(call: &Call) -> Result<Vec<Data>> {
    let mut new = call.geometry("geometry")?.into_owned();
    let source = call.geometry("source")?;
    let (bench, on, by) = (call.bench, domain(call, "on"), call.word("by"));
    let words = || call.word("names").split_whitespace();
    let without: Vec<&str> = words().filter_map(|w| w.strip_prefix('^')).collect();
    let mut with: Vec<&str> = words().filter(|w| !w.starts_with('^')).collect();
    if with.is_empty() {
        with.push("*");
    }
    let wanted = |name: &str| {
        let fits = |all: &[&str]| all.iter().any(|w| fits(name.as_bytes(), w.as_bytes()));
        name != "P" && fits(&with) && !fits(&without)
    };
    let from_place = by == "nearest place";
    let places = match from_place {
        true => &[Domain::Point, Domain::Corner, Domain::Face][..],
        false => &[on],
    };
    let mut names: Vec<(Arc<str>, Domain)> = vec![];
    for domain in places {
        for (name, _) in &source.rows(*domain).attributes {
            if wanted(name) && names.iter().all(|(n, _)| n != name) {
                names.push((name.clone(), *domain));
            }
        }
    }
    let cuts = new.rows(on).cuts.clone();
    if cuts.rows() == 0 || names.is_empty() {
        return Ok(vec![new.into()]);
    }
    let at = |geometry: &Geometry| -> Result<Vec<[f64; 3]>> {
        let place = geometry
            .seen_from(bench, on, "P")?
            .expect("points have a place")
            .all_reals()?;
        Ok(place.as_chunks::<3>().0.iter().map(|p| p.map(f64::from)).collect())
    };
    let source = &*source;
    let set = |new: &mut Geometry, name: &str, column| new.rows_mut(on).set(name, column);
    if from_place && source.build.closed.bits(bench)?.many() > 0 {
        let held = Arc::new(source.held(bench)?);
        let (faces, owners) = (
            Arc::new(Triangles::new(&held, &|| bench.job.check())?),
            Arc::new(held.owners()),
        );
        let (at, f, c) = (at(&new)?, faces.clone(), cuts.clone());
        let near = bench.job.share(cuts.blocks(), move |i| {
            let near = c.of(i).map(|row| {
                let near = f.nearest(at[row as usize]);
                near.map(|n| (n.triangle, n.weights))
            });
            Ok(near.collect::<Vec<_>>())
        })?;
        let near = Arc::new(near.concat());
        for (name, domain) in names {
            let column = source.rows(domain).get(&name).expect("found there");
            let (held, owners, faces) = (held.clone(), owners.clone(), faces.clone());
            let row_of = move |corner: usize| match domain {
                Domain::Point => held.point[corner],
                Domain::Face => owners[corner],
                _ => corner,
            };
            let near = near.clone();
            let made = match column.kind {
                ColumnKind::Real(size) => {
                    let all = column.all_reals()?;
                    Column::make(bench, &cuts, size, move |rows| {
                        let mut made = Vec::with_capacity((rows.end - rows.start) as usize * size);
                        for row in rows {
                            let near = near[row as usize].map(|(t, w)| (faces.corners[t].map(&row_of), w));
                            let of = |k: usize| {
                                near.map_or(0.0, |(at, w)| {
                                    (0..3).map(|c| w[c] * f64::from(all[at[c] * size + k])).sum()
                                })
                            };
                            made.extend((0..size).map(|k| of(k) as f32));
                        }
                        Ok(made)
                    })?
                }
                // no mix of these: from the corner that counts most
                _ => column.taken(bench, &cuts, move |rows| {
                    let most = |row: u64| {
                        near[row as usize].map_or(u64::MAX, |(t, w)| {
                            let most = (1..3).fold(0, |most, k| if w[k] > w[most] { k } else { most });
                            row_of(faces.corners[t][most]) as u64
                        })
                    };
                    rows.map(most).collect()
                })?,
            };
            set(&mut new, &name, made);
        }
        return Ok(vec![new.into()]);
    }
    let from: Vec<u64> = match by {
        "order" => (0..cuts.rows()).collect(),
        "number" => {
            let index = call.wired("index", ValueKind::Whole);
            let index = index.unwrap_or_else(|| call.value("index").to(ValueKind::Whole));
            let index = worked(call, &new, on, &index)?.all::<i64>()?;
            index
                .into_iter()
                .map(|i| u64::try_from(i).unwrap_or(u64::MAX))
                .collect()
        }
        _ => {
            names.retain(|(_, domain)| !from_place || *domain == Domain::Point);
            let (points, at, c) = (
                Points::new(at(source)?, &|| bench.job.check())?,
                at(&new)?,
                cuts.clone(),
            );
            let near = bench.job.share(cuts.blocks(), move |i| {
                let near = c.of(i).map(|row| {
                    points
                        .nearest(at[row as usize], 1)
                        .first()
                        .map_or(u64::MAX, |n| n.1 as u64)
                });
                Ok(near.collect::<Vec<_>>())
            })?;
            near.concat()
        }
    };
    let from = Arc::new(from);
    for (name, domain) in names {
        let column = source.rows(domain).get(&name).expect("found there");
        set(&mut new, &name, column.picked(bench, &cuts, &from)?);
    }
    Ok(vec![new.into()])
}
