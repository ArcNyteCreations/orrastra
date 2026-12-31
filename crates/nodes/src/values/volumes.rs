// SPDX-License-Identifier: GPL-3.0-or-later
//! What a volume holds at any place. A volume is points, one in the middle of each voxel that counts, in the group `gas`, with any
//! attributes. The whole geometry says where the grid is: `gas_origin` its low corner, `gas_dx` how wide a voxel is.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_geometry::vector::{Vector, less, plus};
use orrastra_geometry::{Bench, Column, Domain, Formula, Geometry, Here, ValueKind};

use super::near::{self, Asked, over, target};
use super::values;
use crate::{Call, Data, Matrix, NodeCode, Sort};

pub(super) const CODES: &[NodeCode] = &[
    volume("volume_info", info),
    volume("volume_sample", sample),
    volume("volume_slope", slope),
];

/// A type that looks through the voxels.
const fn volume(of: &'static str, work: fn(&Call) -> Result<Vec<Data>>) -> NodeCode {
    NodeCode {
        sort: Sort::Rows,
        ..super::quick(of, work)
    }
}

type Voxel = [i64; 3];
type Row = [f64; 4];

/// The voxels of a volume, found by their numbers.
struct Grid {
    /// The middle of voxel 0, 0, 0.
    first: Vector,
    /// How wide a voxel is.
    wide: f64,
    /// The point of each voxel that counts, and its numbers.
    rows: Vec<usize>,
    voxels: Vec<Voxel>,
    find: HashMap<Voxel, u32>,
}

/// What a volume is in the numbers of the whole geometry.
fn told<const N: usize>(geometry: &Geometry, name: &str) -> Result<Option<[f64; N]>> {
    let Some(column) = geometry.whole.get(name) else {
        return Ok(None);
    };
    let all = column.all_reals()?;
    ensure!(!all.is_empty(), "{name} of this volume is empty");
    Ok(Some(std::array::from_fn(|k| f64::from(all[k.min(all.len() - 1)]))))
}

impl Grid {
    fn new(bench: &Bench, geometry: &Geometry) -> Result<Grid> {
        let wide = told::<1>(geometry, "gas_dx")?;
        let [wide] = wide.ok_or_else(|| anyhow!("What is wired into target is no volume"))?;
        let low = told::<3>(geometry, "gas_origin")?.unwrap_or_default();
        ensure!(wide > 0.0, "The voxels of this volume have no size");
        bench.needs(80 * geometry.points.many())?;
        let counts = match geometry.points.group("gas") {
            Some(group) => group.all::<u8>()?,
            None => vec![],
        };
        let rows: Vec<usize> = (0..counts.len()).filter(|row| counts[*row] != 0).collect();
        let voxel = geometry.points.get("voxel").filter(|column| column.size() == 3);
        let voxels: Vec<Voxel> = match voxel {
            Some(column) => {
                let all = column.all_reals()?;
                let one = |row: &usize| std::array::from_fn(|k| all[row * 3 + k].round() as i64);
                rows.iter().map(one).collect()
            }
            None if rows.is_empty() => vec![],
            None => bail!("The points of this volume don't say which voxel they are"),
        };
        Ok(Grid {
            first: low.map(|x| x + 0.5 * wide),
            wide,
            find: voxels.iter().enumerate().map(|(i, v)| (*v, i as u32)).collect(),
            rows,
            voxels,
        })
    }

    /// Voxel numbers on wires count from the middle of the scene where the grid lines up with it, as in Blender and in VDB files.
    fn shift(&self) -> Voxel {
        self.first.map(|x| -(x / self.wide + 0.5).floor() as i64)
    }

    /// Where a place is, counted in voxels.
    fn at(&self, p: Vector) -> Vector {
        // farther out there is nothing, and whole numbers have an end
        less(p, self.first).map(|x| (x / self.wide).clamp(-1e15, 1e15))
    }

    fn has(&self, voxel: Voxel) -> bool {
        self.find.contains_key(&voxel)
    }

    /// What a voxel holds of `all`, a row for each.
    fn held(&self, all: &[Row], voxel: Voxel, outside: &Row) -> Row {
        self.find.get(&voxel).map_or(*outside, |i| all[*i as usize])
    }

    /// Between the voxels round a place: `smooth` mixes 8, `cubic` 27 (as the quadratic way of OpenVDB), `nearest` takes one.
    fn mixed(&self, all: &[Row], p: Vector, outside: &Row, how: How) -> Row {
        let at = self.at(p);
        let near = at.map(|x| (x + 0.5).floor() as i64);
        let base = at.map(|x| x.floor() as i64);
        let part = |k: usize| at[k] - at[k].floor();
        let (from, many) = match how {
            How::Nearest => return self.held(all, near, outside),
            How::Smooth => (0, 2),
            How::Cubic => (-1, 3),
        };
        let weigh = |k: usize| {
            let f = part(k);
            match how {
                How::Cubic => [0.5 * f * (f - 1.0), 1.0 - f * f, 0.5 * f * (f + 1.0)],
                _ => [1.0 - f, f, 0.0],
            }
        };
        let (weights, mut sum) = ([0, 1, 2].map(weigh), [0.0; 4]);
        for i in 0..many * many * many {
            let c = [i / (many * many), i / many % many, i % many];
            let much: f64 = (0..3).map(|k| weights[k][c[k]]).product();
            let row = self.held(all, std::array::from_fn(|k| base[k] + c[k] as i64 + from), outside);
            sum.iter_mut().zip(row).for_each(|(sum, x)| *sum += much * x);
        }
        sum
    }

    /// The numbers of a formula at each voxel.
    fn read(&self, there: &Here, of: &Formula) -> Result<Vec<Row>> {
        let (size, all) = (of.size(), there.read(of)?);
        let row = |row: &usize| std::array::from_fn(|k| if k < size { f64::from(all[row * size + k]) } else { 0.0 });
        Ok(self.rows.iter().map(row).collect())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    Smooth,
    Nearest,
    Cubic,
}

/// The name of a value that volumes hold.
fn channel(call: &Call) -> Result<String> {
    let typed = call.word("channel");
    let mut names = typed.split([',', ' ', '\t', '\n']).filter(|name| !name.is_empty());
    let (Some(name), None) = (names.next(), names.next()) else {
        bail!("Channel takes one name, like density; got \"{typed}\"");
    };
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !name.as_bytes()[0].is_ascii_digit();
    ensure!(plain, "\"{name}\" is no name of a channel: use letters, digits and _");
    ensure!(
        !["voxel", "vel", "pressure", "P"].contains(&name),
        "{name} belongs to the volume itself; pick another channel"
    );
    Ok(name.into())
}

/// What is wired in, or the channel that is named.
fn asked(call: &Call, target: &Geometry) -> Result<Asked> {
    if call.all("value").next().is_some() {
        return Ok(Asked::new(call));
    }
    let name = channel(call)?;
    let column = target.points.get(&name).filter(|column| column.size() <= 4);
    let kind = match column.map(Column::size) {
        Some(1) => ValueKind::Number,
        Some(3) => ValueKind::Vector,
        Some(many) => ValueKind::Several(many),
        None => bail!("The volume has no {name}"),
    };
    Ok(Asked::of(Formula::attribute(&name, kind, [0.0; 3])))
}

/// What a value is where there are no voxels: 0, unless the volume says something else of an attribute.
fn outside(target: &Geometry, of: &Formula) -> Result<Row> {
    let told = match of.is_attribute() {
        Some(name) => target.whole.get(&format!("outside_{name}")),
        None => None,
    };
    let Some(column) = told else { return Ok([0.0; 4]) };
    let all = column.all_reals()?;
    let fits = all.len() == 1 || all.len() == of.size();
    Ok(std::array::from_fn(|k| match all.get(k.min(all.len().max(1) - 1)) {
        Some(x) if fits && k < of.size() => f64::from(*x),
        _ => 0.0,
    }))
}

fn sample(call: &Call) -> Result<Vec<Data>> {
    let target = target(call)?;
    let asked = asked(call, &target)?;
    let by_voxel = call.wired("voxel", ValueKind::Vector);
    let how = match call.word("how") {
        "nearest" => How::Nearest,
        "cubic" => How::Cubic,
        _ => How::Smooth,
    };
    let numbers = by_voxel.is_some();
    let look = move |here: &Here, asks: &[Formula]| {
        let grid = Arc::new(Grid::new(here.bench, &target)?);
        let (there, at) = (
            Here::new(&target, here.bench, Domain::Point),
            near::places(here, &asks[0])?,
        );
        // a voxel's number is the place in its middle
        let at: Arc<Vec<Vector>> = Arc::new(match numbers {
            false => at,
            true => {
                let shift = grid.shift();
                let middle = |v: Vector| {
                    plus(
                        grid.first,
                        [0, 1, 2].map(|k| (v[k] + 0.5).floor() + shift[k] as f64),
                        grid.wide,
                    )
                };
                at.into_iter().map(middle).collect()
            }
        });
        let how = if numbers { How::Nearest } else { how };
        let (g, places) = (grid.clone(), at.clone());
        let inside = over(here.bench, at.len(), move |i| {
            f32::from(u8::from(g.has(g.at(places[i]).map(|x| (x + 0.5).floor() as i64))))
        })?;
        let mut made = vec![here.column(inside, 1)?];
        for value in &asks[1..] {
            let (all, outside, size) = (grid.read(&there, value)?, outside(&target, value)?, value.size());
            let (grid, places) = (grid.clone(), at.clone());
            let rows = over(here.bench, at.len(), move |i| {
                grid.mixed(&all, places[i], &outside, how)
            })?;
            made.push(here.column(near::narrow(&rows, size), size)?);
        }
        Ok(made)
    };
    let mut asks = vec![by_voxel.unwrap_or_else(|| call.place("position"))];
    asks.extend(asked.all.iter().cloned());
    let mut kinds = vec![ValueKind::Yes];
    kinds.extend(asked.mixed_kinds());
    let made = Formula::looks(look, asks, &kinds);
    Ok(vec![asked.back(&made[1..])?, Data::Value(made[0].clone())])
}

/// How a value changes round a place.
fn slope(call: &Call) -> Result<Vec<Data>> {
    let target = target(call)?;
    let asked = asked(call, &target)?;
    let [value] = &asked.all[..] else {
        bail!("This takes a number or a vector, not a matrix");
    };
    let size = value.size();
    let look = move |here: &Here, asks: &[Formula]| {
        let grid = Arc::new(Grid::new(here.bench, &target)?);
        let there = Here::new(&target, here.bench, Domain::Point);
        let all = grid.read(&there, &asks[1])?;
        let outside = outside(&target, &asks[1])?;
        // at each voxel: how all numbers change along x, y and z, and how much they differ from their surroundings
        let g = grid.clone();
        let slopes = over(here.bench, grid.rows.len(), move |i| {
            let (mut slope, mut differ) = ([[0.0; 4]; 3], all[i].map(|x| -6.0 * x));
            for (k, slope) in slope.iter_mut().enumerate() {
                let step = |by: i64| {
                    let mut voxel = g.voxels[i];
                    voxel[k] += by;
                    g.held(&all, voxel, &outside)
                };
                let (high, low) = (step(1), step(-1));
                *slope = std::array::from_fn(|n| (high[n] - low[n]) / (2.0 * g.wide));
                differ = std::array::from_fn(|n| differ[n] + high[n] + low[n]);
            }
            (slope, differ.map(|x| x / (g.wide * g.wide)))
        })?;
        let up = |[x, y, z]: &[Row; 3]| [x, y, z].map(|row| row[..size].iter().sum::<f64>() / size as f64);
        let curl = |[x, y, z]: &[Row; 3]| [y[2] - z[1], z[0] - x[2], x[1] - y[0]];
        let vectors = |of: &dyn Fn(&[Row; 3]) -> Vector| {
            let rows = slopes.iter().map(|(slope, _)| of(slope));
            rows.map(|[x, y, z]| [x, y, z, 0.0]).collect::<Vec<Row>>()
        };
        let out = slopes.iter().map(|(s, _)| [s[0][0] + s[1][1] + s[2][2], 0.0, 0.0, 0.0]);
        let parts = [
            (vectors(&up), 3),
            (vectors(&curl), 3),
            (out.collect(), 1),
            (slopes.iter().map(|(_, differ)| *differ).collect(), size),
        ];
        let at = Arc::new(near::places(here, &asks[0])?);
        let column = |(all, size): (Vec<Row>, usize)| {
            let (grid, at) = (grid.clone(), at.clone());
            let rows = over(here.bench, at.len(), move |i| {
                grid.mixed(&all, at[i], &[0.0; 4], How::Smooth)
            })?;
            here.column(near::narrow(&rows, size), size)
        };
        parts.into_iter().map(column).collect()
    };
    let asks = vec![call.place("position"), value.clone()];
    let kinds = [
        ValueKind::Vector,
        ValueKind::Vector,
        ValueKind::Number,
        asked.mixed_kinds()[0],
    ];
    let [up, mut curl, mut out, differ] = Formula::look(look, asks, kinds);
    if size != 3 {
        (curl, out) = (Formula::vector([0.0; 3]), 0.0.into()); // only a flow has these
    }
    values([up, curl, out, differ])
}

fn info(call: &Call) -> Result<Vec<Data>> {
    let target = target(call)?;
    let grid = Grid::new(call.bench, &target)?;
    let outside = outside(
        &target,
        &Formula::attribute(&channel(call)?, ValueKind::Number, [0.0; 3]),
    )?;
    let zero = plus(grid.first, grid.shift().map(|x| x as f64), grid.wide);
    let matrix: Matrix = std::array::from_fn(|r| {
        std::array::from_fn(|c| match (r, c) {
            (3, 3) => 1.0.into(),
            (3, _) => 0.0.into(),
            (_, 3) => zero[r].into(),
            _ if r == c => grid.wide.into(),
            _ => 0.0.into(),
        })
    });
    let ends = |of: fn(i64, i64) -> i64, half: f64| {
        let all = grid.voxels.iter().copied();
        let end = all.reduce(|a, b| std::array::from_fn(|k| of(a[k], b[k])));
        end.map_or([0.0; 3], |v| plus(grid.first, v.map(|x| x as f64 + half), grid.wide))
    };
    let rest = [
        grid.wide.into(),
        Formula::fixed(&[grid.rows.len() as f64], ValueKind::Whole),
        Formula::vector(ends(i64::min, -0.5)),
        Formula::vector(ends(i64::max, 0.5)),
        outside[0].into(),
    ];
    let mut all = vec![Data::Matrix(matrix.into())];
    all.extend(rest.map(Data::Value));
    Ok(all)
}
