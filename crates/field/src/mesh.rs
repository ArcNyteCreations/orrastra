// SPDX-License-Identifier: GPL-3.0-or-later
//! Points and faces on the surface of a shape. Space is cut into cells of one size. Each edge of a cell that goes through the surface
//! gives a spot on it, and each cell with such edges one point: where the planes of its spots meet, so edges and corners stay sharp
//! (Ju and others, 2002). Four cells around an edge make a face. Cells far from the surface are never looked at.

use std::collections::HashMap;

use anyhow::{Result, ensure};

use crate::gauge::Probe;
use crate::vec3::{add, cross, dot, long, scale, sub};

type P3 = [f64; 3];

/// Cells along each side of a block. The old app went by blocks of this size, so the order of its faces comes from it.
const BLOCK: u32 = 8;
/// Cells along each side of a piece of the work.
const PIECE: u32 = 2 * BLOCK;
/// How many blocks the old app did at once, one direction of edges after the other.
const AT_ONCE: usize = 1371;
/// Planes that lean less than this against each other count as one.
const FLAT: f64 = 0.1;

/// Cuts space into cells and finds points on the surface. Its pieces can be done side by side.
#[derive(Clone, Copy, Debug)]
pub struct Mesher {
    low: P3,
    cell: f64,
    count: [u32; 3],
}

/// Where an edge between two corners of cells goes through the surface.
#[derive(Clone, Copy, Debug)]
pub struct Crossing {
    /// The lower of its two corners, and which way it goes.
    corner: [u32; 3],
    axis: u8,
    /// Whether the lower one is inside.
    out: bool,
    at: P3,
    normal: P3,
}

/// Points on the surface, which way it faces there, and faces of four, against the clock from outside.
#[derive(Clone, Debug, Default)]
pub struct Meshed {
    pub place: Vec<P3>,
    pub normal: Vec<P3>,
    pub faces: Vec<[u32; 4]>,
    /// Which way the surface faces where each face stands on it.
    pub facing: Vec<P3>,
}

impl Mesher {
    /// So many cells along the longest side of a box.
    pub fn new([low, high]: [P3; 2], cells: u32) -> Result<Mesher> {
        let size = sub(high, low);
        let longest = size.into_iter().fold(0.0, f64::max);
        ensure!(
            size.iter().all(|x| x.is_finite() && *x >= 0.0) && longest > 0.0,
            "There is nothing to make a mesh of in this box"
        );
        let cell = longest / f64::from(cells);
        let count = size.map(|x| ((x / cell - 1e-9).ceil() as u32).max(1));
        Ok(Mesher { low, cell, count })
    }

    pub fn cell(&self) -> f64 {
        self.cell
    }

    fn sides(&self) -> [u32; 3] {
        self.count.map(|n| n.div_ceil(PIECE))
    }

    pub fn pieces(&self) -> usize {
        self.sides().map(|n| n as usize).iter().product()
    }

    fn corner(&self, at: [u32; 3]) -> P3 {
        std::array::from_fn(|k| self.low[k] + f64::from(at[k]) * self.cell)
    }

    /// The crossings of one piece.
    pub fn piece(&self, i: usize, probe: &mut Probe) -> Vec<Crossing> {
        let [_, b, c] = self.sides().map(|n| n as usize);
        let first = [i / (b * c), i / c % b, i % c].map(|x| x as u32 * PIECE);
        let mut all = vec![];
        let mut known = vec![f64::NAN; (PIECE as usize + 1).pow(3)];
        self.look(first, first, PIECE, probe, &mut known);
        let at = |[x, y, z]: [u32; 3]| ((x * (PIECE + 1) + y) * (PIECE + 1) + z) as usize;
        for x in 0..=PIECE {
            for y in 0..=PIECE {
                for z in 0..=PIECE {
                    let here = [x, y, z];
                    let value = known[at(here)];
                    if value.is_nan() {
                        continue;
                    }
                    for axis in 0..3 {
                        if here[axis] == PIECE {
                            continue;
                        }
                        let mut next = here;
                        next[axis] += 1;
                        let other = known[at(next)];
                        // an edge on the far side is the next piece's; one on the side of the box has no four cells around it
                        let corner: [u32; 3] = std::array::from_fn(|k| first[k] + here[k]);
                        let whole =
                            (0..3).all(|k| k == axis || here[k] < PIECE && corner[k] > 0 && corner[k] < self.count[k]);
                        if !other.is_nan() && (value < 0.0) != (other < 0.0) && whole {
                            all.push(self.crossing(corner, axis, [value, other], probe));
                        }
                    }
                }
            }
        }
        all
    }

    /// Works out the corners of cells near the surface in a cube from `at`, by halves.
    fn look(&self, first: [u32; 3], at: [u32; 3], size: u32, probe: &mut Probe, known: &mut [f64]) {
        if (0..3).any(|k| at[k] >= self.count[k]) {
            return;
        }
        let half = 0.5 * f64::from(size) * self.cell;
        let middle = self.corner(at).map(|x| x + half);
        let [low, high] = probe.look(middle, half * 3f64.sqrt() * (1.0 + 1e-9));
        if low > 0.0 || high < 0.0 {
            return;
        }
        if size > 2 {
            for i in 0..8 {
                let next = std::array::from_fn(|k| at[k] + (i >> k & 1) * size / 2);
                self.look(first, next, size / 2, probe, known);
            }
            return;
        }
        for i in 0..27 {
            let corner: [u32; 3] = [at[0] + i / 9, at[1] + i / 3 % 3, at[2] + i % 3];
            if (0..3).any(|k| corner[k] > self.count[k]) {
                continue;
            }
            let [x, y, z] = std::array::from_fn(|k| corner[k] - first[k]);
            let value = &mut known[((x * (PIECE + 1) + y) * (PIECE + 1) + z) as usize];
            if value.is_nan() {
                *value = probe.value(self.corner(corner));
            }
        }
    }

    fn crossing(&self, corner: [u32; 3], axis: usize, [first, last]: [f64; 2], probe: &mut Probe) -> Crossing {
        let from = self.corner(corner);
        let place = |t: f64| {
            let mut p = from;
            p[axis] += t * self.cell;
            p
        };
        let ((mut a, mut b), (mut low, mut high)) = ((0.0, 1.0), (first, last));
        let mut found = None;
        for _ in 0..12 {
            // where a straight line would cross, but never too near to an end, so it always gets closer
            let wide = b - a;
            let t = (a + wide * low / (low - high)).clamp(a + 0.1 * wide, b - 0.1 * wide);
            let value = probe.value(place(t));
            if value.abs() < 1e-3 * self.cell {
                found = Some(t);
                break;
            }
            if (value < 0.0) == (low < 0.0) {
                (a, low) = (t, value);
            } else {
                (b, high) = (t, value);
            }
        }
        let t = found.unwrap_or_else(|| a + (b - a) * low / (low - high));
        let at = place(t.clamp(0.0, 1.0));
        Crossing {
            corner,
            axis: axis as u8,
            out: first < 0.0,
            at,
            normal: probe.normal(at, 1e-5),
        }
    }

    /// Puts all pieces together. Without `sharp` edges and corners get a little round.
    pub fn join(&self, pieces: Vec<Vec<Crossing>>, sharp: bool) -> Meshed {
        let mut all: Vec<Crossing> = pieces.concat();
        // the old app's order: block after block, many at once, and among those one direction of edges after the other
        let sides = self.count.map(|n| u64::from(n.div_ceil(BLOCK)));
        let number =
            |[x, y, z]: [u32; 3], sides: [u64; 3]| (u64::from(x) * sides[1] + u64::from(y)) * sides[2] + u64::from(z);
        // the far side of the box is the last block's
        let block = |c: &Crossing| {
            number(
                std::array::from_fn(|k| (c.corner[k] / BLOCK).min(sides[k] as u32 - 1)),
                sides,
            )
        };
        let corners = self.count.map(|n| u64::from(n) + 1);
        all.sort_unstable_by_key(|c| (block(c), number(c.corner, corners), c.axis));
        let mut nth = 0;
        let mut order: Vec<(usize, u8, u32)> = vec![];
        for (i, c) in all.iter().enumerate() {
            nth += usize::from(i > 0 && block(c) != block(&all[i - 1]));
            order.push((nth / AT_ONCE, c.axis, i as u32));
        }
        order.sort_unstable();
        // each crossing with the four cells around it, sorted by cell
        let counts = self.count.map(u64::from);
        let mut around: Vec<(u64, u32)> = vec![];
        for (face, (.., i)) in order.iter().enumerate() {
            let c = &all[*i as usize];
            let axis = usize::from(c.axis);
            let (a, b) = [(1, 2), (0, 2), (0, 1)][axis];
            for (slot, (da, db)) in [(0, 0), (1, 0), (1, 1), (0, 1)].into_iter().enumerate() {
                let mut cell = c.corner;
                (cell[a], cell[b]) = (cell[a] - da, cell[b] - db);
                around.push((number(cell, counts), (4 * face + slot) as u32));
            }
        }
        around.sort_unstable();
        let mut made = Meshed {
            faces: vec![[0; 4]; all.len()],
            facing: order.iter().map(|(.., i)| all[*i as usize].normal).collect(),
            ..Meshed::default()
        };
        for cell in around.chunk_by(|a, b| a.0 == b.0) {
            let key = cell[0].0;
            let at = [
                key / (counts[1] * counts[2]),
                key / counts[2] % counts[1],
                key % counts[2],
            ];
            let crossings = cell.iter().map(|(_, k)| &all[order[*k as usize / 4].2 as usize]);
            let (place, normal) = self.point(at.map(|x| x as u32), crossings, sharp);
            for (_, k) in cell {
                let (face, slot) = (*k as usize / 4, *k as usize % 4);
                let c = &all[order[face].2 as usize];
                // against the clock around the way out
                let turned = c.out != (c.axis == 1);
                made.faces[face][if turned { slot } else { 3 - slot }] = made.place.len() as u32;
            }
            made.place.push(place);
            made.normal.push(normal);
        }
        made
    }

    /// The one point of a cell: where the planes at its crossings meet, or come nearest to it.
    fn point<'a>(&self, cell: [u32; 3], all: impl Iterator<Item = &'a Crossing> + Clone, sharp: bool) -> (P3, P3) {
        let (mut middle, mut normal, mut many) = ([0.0; 3], [0.0; 3], 0.0);
        for c in all.clone() {
            (middle, normal, many) = (add(middle, c.at), add(normal, c.normal), many + 1.0);
        }
        let middle = scale(middle, 1.0 / many);
        let normal = scale(normal, 1.0 / long(normal).max(1e-18));
        if !sharp {
            return (middle, normal);
        }
        let (mut planes, mut off) = ([[0.0; 3]; 3], [0.0; 3]);
        for c in all {
            let far = dot(c.normal, sub(c.at, middle));
            for i in 0..3 {
                off[i] += c.normal[i] * far;
                (0..3).for_each(|j| planes[i][j] += c.normal[i] * c.normal[j]);
            }
        }
        let along = dot(normal, planes.map(|row| dot(row, normal)));
        let all_ways = planes[0][0] + planes[1][1] + planes[2][2];
        let to = if all_ways - along <= 0.25 * FLAT * along {
            scale(normal, dot(normal, off) / along.max(1e-30))
        } else {
            // only along the ways that the planes really decide
            let (sizes, ways) = axes_of(planes);
            let most = sizes.into_iter().fold(0.0, f64::max);
            let ways = ways.into_iter().zip(sizes).filter(|(_, size)| *size > FLAT * most);
            ways.fold([0.0; 3], |to, (way, size)| {
                add(to, scale(way, dot(way, off) / size.max(1e-30)))
            })
        };
        let (low, place) = (self.corner(cell), add(middle, to));
        let place = std::array::from_fn(|k| place[k].clamp(low[k] - 0.5 * self.cell, low[k] + 1.5 * self.cell));
        (place, normal)
    }
}

/// The ways in which a symmetric matrix only stretches, and by how much (Jacobi's turns).
fn axes_of(mut m: [P3; 3]) -> (P3, [P3; 3]) {
    let mut ways = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let size = m[0][0].abs() + m[1][1].abs() + m[2][2].abs();
    for _ in 0..16 {
        if m[0][1].abs() + m[0][2].abs() + m[1][2].abs() <= 1e-16 * size {
            break;
        }
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q] == 0.0 {
                continue;
            }
            let by = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
            let t = by.signum() / (by.abs() + (by * by + 1.0).sqrt());
            let t = if by == 0.0 { 1.0 } else { t };
            let cos = 1.0 / (t * t + 1.0).sqrt();
            let sin = t * cos;
            for row in &mut m {
                (row[p], row[q]) = (cos * row[p] - sin * row[q], sin * row[p] + cos * row[q]);
            }
            for k in 0..3 {
                (m[p][k], m[q][k]) = (cos * m[p][k] - sin * m[q][k], sin * m[p][k] + cos * m[q][k]);
            }
            (ways[p], ways[q]) = (
                sub(scale(ways[p], cos), scale(ways[q], sin)),
                add(scale(ways[p], sin), scale(ways[q], cos)),
            );
        }
    }
    (std::array::from_fn(|k| m[k][k]), ways)
}

impl Meshed {
    /// Two triangles for each face, cut the way that lies closer to the surface. Each corner by its face and its place there.
    pub fn triangles(&self) -> Vec<[(u32, u8); 3]> {
        let facing = |f: &[u32; 4], corners: [u8; 3]| {
            let points = corners.map(|k| f[usize::from(k)] as usize);
            let ([a, b, c], [na, nb, nc]) = (points.map(|p| self.place[p]), points.map(|p| self.normal[p]));
            let way = cross(sub(b, a), sub(c, a));
            dot(scale(way, 1.0 / long(way).max(1e-30)), add(add(na, nb), nc))
        };
        const WAYS: [[[u8; 3]; 2]; 2] = [[[0, 1, 2], [0, 2, 3]], [[0, 1, 3], [1, 2, 3]]];
        let mut ways: Vec<usize> = self
            .faces
            .iter()
            .map(|f| {
                let [a, b] = WAYS.map(|two| facing(f, two[0]) + facing(f, two[1]));
                usize::from(a < b)
            })
            .collect();
        // where only two faces are around a point, both could be cut along the same line, and four triangles would share it
        let line = |(f, way): (&[u32; 4], &usize)| {
            let (a, b) = (f[*way], f[way + 2]);
            [a.min(b), a.max(b)]
        };
        let mut lines: HashMap<[u32; 2], u32> = HashMap::new();
        for face in self.faces.iter().zip(&ways) {
            *lines.entry(line(face)).or_default() += 1;
        }
        let twice: Vec<bool> = self
            .faces
            .iter()
            .zip(&ways)
            .map(|face| lines[&line(face)] > 1)
            .collect();
        ways.iter_mut()
            .zip(twice)
            .for_each(|(way, twice)| *way ^= usize::from(twice));
        let cut = ways.into_iter().zip(0u32..);
        cut.flat_map(|(way, face)| WAYS[way].map(|corners| corners.map(|k| (face, k))))
            .collect()
    }
}
