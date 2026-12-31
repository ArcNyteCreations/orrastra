// SPDX-License-Identifier: GPL-3.0-or-later
//! Taking a geometry apart: into the parts that hang together, or by an attribute.

use std::cmp::Ordering;
use std::ops::Range;
use std::sync::Arc;

use anyhow::{Result, bail};

use crate::column::{BLOCK, Column, ColumnKind, Cuts, Element, packed};
use crate::{Bench, Domain, Faces, Geometry, Ids, Rows};

impl Geometry {
    /// For each point the number of the part it belongs to: points that faces and curves join are one part, a loose point is one
    /// by itself. Counted in the order of their first points.
    pub fn parts(&self) -> Result<Vec<i64>> {
        let (starts, point) = (self.starts()?, self.build.point.all::<i64>()?);
        // each points to one of its part that comes before it, the first to itself
        let mut up: Vec<usize> = (0..self.points.many() as usize).collect();
        fn first(up: &mut [usize], mut at: usize) -> usize {
            while up[at] != at {
                up[at] = up[up[at]];
                at = up[at];
            }
            at
        }
        for face in starts.windows(2) {
            let face = &point[face[0] as usize..face[1] as usize];
            for pair in face.windows(2) {
                let (a, b) = (first(&mut up, pair[0] as usize), first(&mut up, pair[1] as usize));
                up[a.max(b)] = a.min(b);
            }
        }
        let mut numbers = vec![0; up.len()];
        let mut next = 0;
        for at in 0..up.len() {
            let top = first(&mut up, at);
            if top == at {
                numbers[at] = next;
                next += 1;
            } else {
                numbers[at] = numbers[top];
            }
        }
        Ok(numbers)
    }

    /// For each point or face the number its value has among all different values of an attribute, smallest first. None when
    /// there is no such attribute.
    pub fn values(&self, domain: Domain, attribute: &str) -> Result<Option<Vec<i64>>> {
        let Some(column) = self.rows(domain).get(attribute) else {
            return Ok(None);
        };
        Ok(Some(match column.kind {
            ColumnKind::Real(size) => {
                let all = column.all::<f32>()?;
                let row = |i: usize| &all[i * size..][..size];
                let compare = |a: &[f32], b: &[f32]| {
                    let each = a.iter().zip(b).map(|(a, b)| a.total_cmp(b));
                    each.fold(Ordering::Equal, Ordering::then)
                };
                ranks(all.len() / size.max(1), |a, b| compare(row(a), row(b)))
            }
            ColumnKind::Whole => column.all::<i64>()?,
            ColumnKind::Yes => column.all::<u8>()?.into_iter().map(i64::from).collect(),
            ColumnKind::Text => {
                let all = column.all_texts()?;
                ranks(all.len(), |a, b| all[a].cmp(&all[b]))
            }
        }))
    }

    /// One geometry for each different label of the points or faces, by the labels' order. A face goes with its points when they
    /// all have one label; points go with every face that uses them. Holds [`Geometry::pieces_need`] bytes.
    pub fn pieces(&self, bench: &Bench, domain: Domain, labels: &[i64]) -> Result<Vec<Geometry>> {
        let (starts, point) = (self.starts()?, self.build.point.all::<i64>()?);
        let face_points = |face: u64| &point[starts[face as usize] as usize..starts[face as usize + 1] as usize];
        let groups = groups(labels);
        // the points and the faces of each piece
        let rows: Vec<(Vec<u64>, Vec<u64>)> = match domain {
            Domain::Point => {
                let mut all: Vec<_> = groups.into_iter().map(|(_, points)| (points, vec![])).collect();
                let mut piece_of = vec![0; labels.len()];
                for (piece, (points, _)) in all.iter().enumerate() {
                    points.iter().for_each(|p| piece_of[*p as usize] = piece);
                }
                for face in 0..self.faces.many() {
                    let mut pieces = face_points(face).iter().map(|p| piece_of[*p as usize]);
                    if let Some(piece) = pieces.next()
                        && pieces.all(|p| p == piece)
                    {
                        all[piece].1.push(face);
                    }
                }
                all
            }
            Domain::Face => {
                let with_points = |(_, faces): (i64, Vec<u64>)| {
                    let used = faces.iter().flat_map(|f| face_points(*f)).map(|p| *p as u64);
                    let mut points: Vec<u64> = used.collect();
                    points.sort_unstable();
                    points.dedup();
                    (points, faces)
                };
                groups.into_iter().map(with_points).collect()
            }
            _ => bail!("only points and faces make pieces"),
        };
        let held = Held {
            points: HeldRows::of(&self.points)?,
            corners: HeldRows::of(&self.corners)?,
            faces: HeldRows::of(&self.faces)?,
            whole: self.whole.clone(),
            things: self.things.clone(),
            closed: self.build.closed.all()?,
            starts,
            point,
        };
        let bench_too = bench.clone();
        // many small ones at a time
        let many = rows.len().div_ceil(256).max(1);
        let some = rows.len().div_ceil(many);
        let made = bench.job.share(many, move |i| {
            let here = rows.iter().skip(i * some).take(some);
            here.map(|(points, faces)| held.take(&bench_too, points, faces))
                .collect::<Result<Vec<_>>>()
        })?;
        Ok(made.into_iter().flatten().collect())
    }

    /// The bytes [`Geometry::pieces`] and what makes its labels hold at once, about.
    pub fn pieces_need(&self) -> u64 {
        let all: u64 = self.blocks().map(|b| b.len() as u64).sum();
        all + 48 * self.points.many() + 32 * self.faces.many()
    }
}

/// The place of each of so many things among all different ones, smallest first.
fn ranks(many: usize, compare: impl Fn(usize, usize) -> Ordering) -> Vec<i64> {
    let mut order: Vec<usize> = (0..many).collect();
    order.sort_unstable_by(|a, b| compare(*a, *b));
    let mut ranks = vec![0; many];
    let mut rank = 0;
    for (i, row) in order.iter().enumerate() {
        rank += i64::from(i > 0 && compare(order[i - 1], *row).is_ne());
        ranks[*row] = rank;
    }
    ranks
}

/// The rows of each label, by the labels' order.
fn groups(labels: &[i64]) -> Vec<(i64, Vec<u64>)> {
    let mut order: Vec<u64> = (0..labels.len() as u64).collect();
    order.sort_by_key(|row| labels[*row as usize]);
    let same = order.chunk_by(|a, b| labels[*a as usize] == labels[*b as usize]);
    same.map(|rows| (labels[rows[0] as usize], rows.to_vec())).collect()
}

/// All of a geometry in memory.
struct Held {
    points: HeldRows,
    corners: HeldRows,
    faces: HeldRows,
    whole: Rows,
    things: Arc<[Arc<Geometry>]>,
    point: Vec<i64>,
    closed: Vec<u8>,
    starts: Vec<u64>,
}

struct HeldRows {
    attributes: Vec<(Arc<str>, HeldColumn)>,
    groups: Vec<(Arc<str>, Vec<u8>)>,
    ids: Option<Vec<i64>>,
}

enum HeldColumn {
    Real(Vec<f32>, usize),
    Whole(Vec<i64>),
    Yes(Vec<u8>),
    Text(Vec<Arc<str>>),
}

impl HeldRows {
    fn of(rows: &Rows) -> Result<HeldRows> {
        let held = |column: &Column| -> Result<HeldColumn> {
            Ok(match column.kind {
                ColumnKind::Real(size) => HeldColumn::Real(column.all()?, size),
                ColumnKind::Whole => HeldColumn::Whole(column.all()?),
                ColumnKind::Yes => HeldColumn::Yes(column.all()?),
                ColumnKind::Text => HeldColumn::Text(column.all_texts()?),
            })
        };
        let attributes = rows.attributes.iter().map(|(name, c)| Ok((name.clone(), held(c)?)));
        let groups = rows.groups.iter().map(|(name, c)| Ok((name.clone(), c.all()?)));
        Ok(HeldRows {
            attributes: attributes.collect::<Result<_>>()?,
            groups: groups.collect::<Result<_>>()?,
            ids: match &rows.ids {
                Ids::Places => None,
                Ids::Kept(ids) => Some(ids.all()?),
            },
        })
    }

    fn take(&self, bench: &Bench, from: &[u64]) -> Result<Rows> {
        let mut rows = Rows::new(Cuts::even(from.len() as u64));
        for (name, column) in &self.attributes {
            let column = match column {
                HeldColumn::Real(all, size) => taken(bench, all, *size, from),
                HeldColumn::Whole(all) => taken(bench, all, 1, from),
                HeldColumn::Yes(all) => taken(bench, all, 1, from),
                HeldColumn::Text(all) => {
                    let rows: Vec<Arc<str>> = from.iter().map(|r| all[*r as usize].clone()).collect();
                    let blocks = rows.chunks(BLOCK as usize).map(|rows| bench.store.put(&packed(rows)?));
                    let blocks = blocks.collect::<Result<_>>();
                    blocks.map(|blocks| Column::from_blocks(ColumnKind::Text, blocks))
                }
            };
            rows.attributes.push((name.clone(), column?));
        }
        for (name, all) in &self.groups {
            rows.groups.push((name.clone(), taken(bench, all, 1, from)?));
        }
        rows.ids = Ids::Kept(match &self.ids {
            Some(ids) => taken(bench, ids, 1, from)?,
            None => put(bench, &from.iter().map(|r| *r as i64).collect::<Vec<_>>(), 1)?,
        });
        Ok(rows)
    }
}

impl Held {
    /// These points, sorted, and these faces, which use no others.
    fn take(&self, bench: &Bench, points: &[u64], faces: &[u64]) -> Result<Geometry> {
        let corners_of = |face: &u64| -> Range<u64> { self.starts[*face as usize]..self.starts[*face as usize + 1] };
        let corners: Vec<u64> = faces.iter().flat_map(corners_of).collect();
        let mut start = Vec::with_capacity(faces.len());
        let mut before = 0;
        for face in faces {
            start.push(before);
            let own = corners_of(face);
            before += (own.end - own.start) as i64;
        }
        let new = |corner: &u64| points.partition_point(|p| (*p as i64) < self.point[*corner as usize]) as i64;
        let point: Vec<i64> = corners.iter().map(new).collect();
        Ok(Geometry {
            points: self.points.take(bench, points)?,
            corners: self.corners.take(bench, &corners)?,
            faces: self.faces.take(bench, faces)?,
            whole: self.whole.clone(),
            things: self.things.clone(),
            build: Faces {
                point: put(bench, &point, 1)?,
                start: put(bench, &start, 1)?,
                closed: taken(bench, &self.closed, 1, faces)?,
            },
        })
    }
}

fn taken<T: Element>(bench: &Bench, all: &[T], size: usize, from: &[u64]) -> Result<Column> {
    let rows = from.iter().flat_map(|r| &all[*r as usize * size..][..size]);
    put(bench, &rows.copied().collect::<Vec<T>>(), size)
}

fn put<T: Element>(bench: &Bench, all: &[T], size: usize) -> Result<Column> {
    let blocks = all.chunks((BLOCK as usize * size).max(1));
    let blocks = blocks.map(|rows| bench.store.put(bytemuck::cast_slice(rows)));
    Ok(Column::from_blocks(T::kind(size), blocks.collect::<Result<_>>()?))
}
