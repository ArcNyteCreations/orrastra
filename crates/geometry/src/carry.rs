// SPDX-License-Identifier: GPL-3.0-or-later
//! Attributes as another part of the geometry sees them, as Blender does it: a face gets the average of its corners, a point
//! the average of the corners that use it.

use anyhow::{Result, ensure};

use crate::Bench;
use crate::column::{Column, ColumnKind, Cuts};
use crate::geometry::{Domain, Geometry};

impl Geometry {
    /// Whether [`Geometry::seen_from`] gives something.
    pub(crate) fn has(&self, domain: Domain, name: &str) -> bool {
        match self.found_from(domain, name) {
            Some((Domain::Whole, _)) if name == "N" => domain == Domain::Whole || self.faces.many() > 0,
            Some(_) => true,
            None => name == "N" && self.faces.many() > 0,
        }
    }

    /// An attribute, or a group by its name, and where it is, first here, then elsewhere.
    fn found_from(&self, domain: Domain, name: &str) -> Option<(Domain, &Column)> {
        let order = [domain, Domain::Point, Domain::Corner, Domain::Face, Domain::Whole];
        order.into_iter().find_map(|d| {
            let rows = self.rows(d);
            Some((d, rows.get(name).or_else(|| rows.group(name).filter(|_| name != "N"))?))
        })
    }

    /// An attribute for each row of this domain, from there or from where it is. `N`, which way things face, is worked out from
    /// the faces when it is no attribute.
    pub fn seen_from(&self, bench: &Bench, domain: Domain, name: &str) -> Result<Option<Column>> {
        let known = self.found_from(domain, name);
        if name == "N" {
            return match known.filter(|(d, _)| *d != Domain::Whole || domain == Domain::Whole) {
                Some((from, column)) => {
                    let column = self.carried(bench, column, from, domain)?;
                    Ok(Some(facing(bench, &column, &self.rows(domain).cuts)?))
                }
                None if self.faces.many() > 0 => Ok(Some(self.normals(bench, domain)?)),
                None => Ok(None),
            };
        }
        let Some((from, column)) = known else { return Ok(None) };
        ensure!(
            column.kind != ColumnKind::Text,
            "{name} holds text on each {}, not numbers",
            from.said()
        );
        self.carried(bench, column, from, domain).map(Some)
    }

    /// A column of one domain as another sees it.
    pub fn carried(&self, bench: &Bench, column: &Column, from: Domain, to: Domain) -> Result<Column> {
        if from == to {
            return Ok(column.clone());
        }
        let size = column.size();
        let there = self.rows(to);
        bench.needs(self.carry_needs(from, size) + self.carry_needs(to, size))?;
        let all = column.all_reals()?;
        let row = move |i: usize| i * size..(i + 1) * size;
        if from == Domain::Whole {
            return Column::make(bench, &there.cuts, size, move |rows| {
                Ok(rows.flat_map(|_| all[..size].iter().copied()).collect())
            });
        }
        if to == Domain::Whole {
            return spread(
                bench,
                average(all.chunks_exact(size).map(|r| (0, r)), size, 1),
                &there.cuts,
                size,
            );
        }
        // by way of the corners, which know their point and their face
        let points: Vec<i64> = self.build.point.all()?;
        let faces = match (from, to) {
            (Domain::Face, _) | (_, Domain::Face) => self.face_of_corners()?,
            _ => vec![],
        };
        if to == Domain::Corner {
            return Column::make(bench, &there.cuts, size, move |rows| {
                let of = |corner: u64| match from {
                    Domain::Point => points[corner as usize] as usize,
                    _ => faces[corner as usize] as usize,
                };
                Ok(rows.flat_map(|c| all[row(of(c))].iter().copied()).collect())
            });
        }
        let corners = (0..points.len()).map(|c| {
            let read = match from {
                Domain::Point => points[c] as usize,
                Domain::Face => faces[c] as usize,
                _ => c,
            };
            let goes = if to == Domain::Point {
                points[c] as usize
            } else {
                faces[c] as usize
            };
            (goes, &all[row(read)])
        });
        let made = average(corners, size, there.many() as usize);
        spread(bench, made, &there.cuts, size)
    }

    fn carry_needs(&self, domain: Domain, size: usize) -> u64 {
        8 * size as u64 * self.rows(domain).many() + 16 * self.corners.many()
    }

    /// For each corner its face. Ask [`Bench::needs`] for 8 bytes each first.
    pub fn face_of_corners(&self) -> Result<Vec<u64>> {
        let starts = self.starts()?;
        let mut all = Vec::with_capacity(self.corners.many() as usize);
        for (face, ends) in starts.windows(2).enumerate() {
            all.extend((ends[0]..ends[1]).map(|_| face as u64));
        }
        Ok(all)
    }

    /// Which way each row faces, from the faces: bigger ones count for more. Curves face nowhere, which counts as up.
    fn normals(&self, bench: &Bench, domain: Domain) -> Result<Column> {
        let many = self.rows(domain).many() + self.corners.many() + self.faces.many() + self.points.many();
        bench.needs(24 * many)?;
        let place = self.points.get("P").expect("points have a place").all_reals()?;
        let points: Vec<i64> = self.build.point.all()?;
        let closed: Vec<u8> = self.build.closed.all()?;
        let starts = self.starts()?;
        let at = |corner: u64| -> [f64; 3] {
            let p = points[corner as usize] as usize * 3;
            std::array::from_fn(|k| f64::from(place[p + k]))
        };
        let faces: Vec<[f64; 3]> = starts
            .windows(2)
            .zip(&closed)
            .map(|(ends, closed)| {
                let mut sum = [0.0; 3];
                if *closed == 0 || ends[0] == ends[1] {
                    return sum;
                }
                let first = at(ends[0]); // near the origin numbers are finer
                let from = |c| {
                    let p = at(c);
                    [0, 1, 2].map(|k| p[k] - first[k])
                };
                for c in ends[0]..ends[1] {
                    let (a, b) = (from(c), from(if c + 1 == ends[1] { ends[0] } else { c + 1 }));
                    let part = |i: usize, j: usize| a[i] * b[j] - a[j] * b[i];
                    let more = [part(1, 2), part(2, 0), part(0, 1)];
                    sum = std::array::from_fn(|k| sum[k] + more[k]);
                }
                sum
            })
            .collect();
        let mut sums = vec![[0f64; 3]; self.rows(domain).many() as usize];
        for (ends, face) in starts.windows(2).zip(&faces) {
            let mut add = |i: usize| (0..3).for_each(|k| sums[i][k] += face[k]);
            match domain {
                Domain::Whole => add(0),
                Domain::Face => {}
                Domain::Corner => (ends[0]..ends[1]).for_each(|c| add(c as usize)),
                Domain::Point => (ends[0]..ends[1]).for_each(|c| add(points[c as usize] as usize)),
            }
        }
        let all = if domain == Domain::Face { faces } else { sums };
        let flat = all.into_iter().flat_map(|n| unit(n).map(|x| x as f32)).collect();
        spread(bench, flat, &self.rows(domain).cuts, 3)
    }
}

fn unit(n: [f64; 3]) -> [f64; 3] {
    let long = n.iter().map(|x| x * x).sum::<f64>().sqrt();
    if long > 1e-30 {
        n.map(|x| x / long)
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// The same directions, all of length 1.
fn facing(bench: &Bench, column: &Column, cuts: &Cuts) -> Result<Column> {
    let (old, store) = (column.clone(), bench.store.clone());
    let blocks = bench.job.share(cuts.blocks(), move |i| {
        let size = old.size();
        let row = |r: &[f32]| unit(std::array::from_fn(|k| f64::from(r.get(k).copied().unwrap_or(0.0))));
        let new: Vec<f32> = old.reals(i, |all| {
            let rows = all.chunks_exact(size).flat_map(row);
            rows.map(|x| x as f32).collect()
        })?;
        store.put(bytemuck::cast_slice(&new))
    })?;
    Ok(Column::from_blocks(ColumnKind::Real(3), blocks))
}

/// The average of the rows that go to each place, 0 where none do.
fn average<'a>(rows: impl Iterator<Item = (usize, &'a [f32])>, size: usize, places: usize) -> Vec<f32> {
    let (mut sums, mut many) = (vec![0f64; places * size], vec![0u32; places]);
    for (to, row) in rows {
        many[to] += 1;
        let sum = &mut sums[to * size..][..size];
        sum.iter_mut().zip(row).for_each(|(s, x)| *s += f64::from(*x));
    }
    let of = |i: usize| f64::from(many[i / size].max(1));
    sums.iter().enumerate().map(|(i, s)| (s / of(i)) as f32).collect()
}

/// Numbers that are all here, as a column.
fn spread(bench: &Bench, all: Vec<f32>, cuts: &Cuts, size: usize) -> Result<Column> {
    Column::make(bench, cuts, size, move |rows| {
        Ok(all[rows.start as usize * size..rows.end as usize * size].to_vec())
    })
}
