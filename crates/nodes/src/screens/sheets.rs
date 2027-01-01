// SPDX-License-Identifier: GPL-3.0-or-later
//! The sheets of light a window is made of: flat faces with a color and a level at each point, which Energy Surface turns into light.
//! They have no thickness, so there is no solid they could be a part of.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use orrastra_geometry::{Bench, Column, Domain, Geometry};

use super::looks::Rgb;
use crate::shapes::meshes::built;
use crate::shapes::text::area::Area;

pub(super) type P2 = [f64; 2];
pub(super) type P3 = [f64; 3];

/// From the one furthest back to the one in front.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Layer {
    Panel,
    Halo,
    Frame,
    Bars,
    Text,
}

pub(super) const LAYERS: [Layer; 5] = [Layer::Panel, Layer::Halo, Layer::Frame, Layer::Bars, Layer::Text];

/// A point of a sheet: its color, and how much of its full light it has.
#[derive(Clone, Copy)]
pub(super) struct Lit {
    pub at: P3,
    pub color: Rgb,
    pub level: f64,
}

impl Lit {
    fn between(self, other: Lit, t: f64) -> Lit {
        let mix = |a: f64, b: f64| a * (1.0 - t) + b * t;
        let three = |a: P3, b: P3| std::array::from_fn(|k| mix(a[k], b[k]));
        Lit {
            at: three(self.at, other.at),
            color: three(self.color, other.color),
            level: mix(self.level, other.level),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Sheet {
    pub points: Vec<Lit>,
    pub faces: Vec<[usize; 3]>,
    /// What each face belongs to.
    pub parts: Vec<&'static str>,
}

impl Sheet {
    pub fn add(
        &mut self,
        points: impl IntoIterator<Item = Lit>,
        faces: impl IntoIterator<Item = [usize; 3]>,
        part: &'static str,
    ) {
        let from = self.points.len();
        self.points.extend(points);
        self.faces.extend(faces.into_iter().map(|f| f.map(|i| i + from)));
        self.parts.resize(self.faces.len(), part);
    }

    pub fn join(&mut self, other: Sheet) {
        let from = self.points.len();
        self.points.extend(other.points);
        self.faces.extend(other.faces.into_iter().map(|f| f.map(|i| i + from)));
        self.parts.extend(other.parts);
    }

    pub fn middle(&self, face: usize) -> P3 {
        let at = self.faces[face].map(|i| self.points[i].at);
        std::array::from_fn(|k| (at[0][k] + at[1][k] + at[2][k]) / 3.0)
    }

    /// The same faces, with none reaching across one of these lines, where `axis` is as much as each says. From the lowest to the highest.
    pub fn split(&mut self, axis: usize, lines: &[f64]) {
        const ON: f64 = 1e-9;
        // where two faces meet both are cut at the same points
        let mut cut: HashMap<([usize; 2], usize), usize> = HashMap::new();
        for i in 0..self.faces.len() {
            let mut face = self.faces[i];
            let far = |p: usize| self.points[p].at[axis];
            let first = (0..3).min_by(|a, b| far(face[*a]).total_cmp(&far(face[*b])));
            face.rotate_left(first.unwrap_or(0));
            // from the lowest corner over the middle one to the highest, and straight there
            let [low, x, y] = face;
            let turned = far(x) > far(y);
            let (middle, high) = if turned { (y, x) } else { (x, y) };
            let (from, to) = (far(low) + ON, far(high) - ON);
            let all = lines.partition_point(|at| *at <= from)..lines.partition_point(|at| *at < to);
            if all.is_empty() {
                continue;
            }
            let apart = far(middle);
            let points = &mut self.points;
            let mut on = |p: usize, q: usize, line: usize| {
                let key = [p.min(q), p.max(q)];
                *cut.entry((key, line)).or_insert_with(|| {
                    let [p, q] = key.map(|i| points[i]);
                    let (from, to) = (p.at[axis] - lines[line], q.at[axis] - lines[line]);
                    let mut made = p.between(q, from / (from - to));
                    made.at[axis] = lines[line];
                    points.push(made);
                    points.len() - 1
                })
            };
            let mut pieces: Vec<[usize; 3]> = vec![];
            // the piece that is begun, along the way over the middle and back along the other
            let (mut over, mut back, mut is_past) = (vec![low], low, false);
            for line in all.clone().map(Some).chain([None]) {
                let at = line.map_or(f64::INFINITY, |line| lines[line]);
                let is_on = (at - apart).abs() < ON;
                if !is_past && (at > apart || is_on) {
                    over.push(middle);
                    is_past = true;
                }
                let ends = line.map(|line| {
                    let side = match is_on {
                        true => middle,
                        false if is_past => on(middle, high, line),
                        false => on(low, middle, line),
                    };
                    [side, on(low, high, line)]
                });
                let [side, other] = ends.unwrap_or([high; 2]);
                over.extend([side, other, back]);
                over.dedup();
                if over.len() > 1 && over[0] == over[over.len() - 1] {
                    over.pop();
                }
                for k in 2..over.len() {
                    let [a, b, c] = [over[0], over[k - 1], over[k]];
                    pieces.push(if turned { [a, c, b] } else { [a, b, c] });
                }
                (over, back) = (vec![side], other);
            }
            self.faces[i] = pieces[0];
            self.faces.extend(&pieces[1..]);
            self.parts.resize(self.faces.len(), self.parts[i]);
        }
    }

    /// Only the faces whose middle is in here.
    pub fn keep(&mut self, here: impl Fn(P3) -> bool) {
        let keep: Vec<bool> = (0..self.faces.len()).map(|i| here(self.middle(i))).collect();
        let (mut a, mut b) = (keep.iter(), keep.iter());
        self.faces.retain(|_| *a.next().expect("one for each"));
        self.parts.retain(|_| *b.next().expect("one for each"));
        let mut now = HashMap::new();
        let mut left = vec![];
        for p in self.faces.iter_mut().flatten() {
            *p = *now.entry(*p).or_insert_with(|| {
                left.push(self.points[*p]);
                left.len() - 1
            });
        }
        self.points = left;
    }

    /// Only what lies between two lines.
    pub fn clip(&mut self, axis: usize, low: f64, high: f64) {
        self.split(axis, &if low < high { [low, high] } else { [high, low] });
        self.keep(|p| p[axis] > low && p[axis] < high);
    }

    /// As faces with what Energy Surface reads of points: `Cd` and `energy`.
    pub fn geometry(&self, bench: &Bench) -> Result<Geometry> {
        if self.faces.is_empty() {
            return Ok(Geometry::empty());
        }
        let place: Vec<P3> = self.points.iter().map(|p| p.at).collect();
        let mut made = built(bench, &place, &self.faces, true)?;
        let color = self.points.iter().flat_map(|p| p.color).map(|x| x as f32);
        let color = Column::from_vec(bench, &made.points.cuts, 3, color.collect())?;
        let level = self.points.iter().map(|p| p.level as f32);
        let level = Column::from_vec(bench, &made.points.cuts, 1, level.collect())?;
        made.points.set("Cd", color);
        made.points.set("energy", level);
        let parts = self.parts.clone();
        let name = move |rows: std::ops::Range<u64>| Ok(rows.map(|i| parts[i as usize].into()).collect());
        let parts = Column::texts(bench, &made.rows(Domain::Face).cuts, name)?;
        made.faces.set("part", parts);
        Ok(made)
    }
}

/// Any geometry that stands in a window: which one, how much larger, and where its middle goes.
pub(super) struct Stands {
    pub which: usize,
    pub size: f64,
    pub at: P2,
}

/// The layers as they are being made.
#[derive(Default)]
pub(super) struct Sheets {
    pub of: [Sheet; 5],
    pub shapes: Vec<Stands>,
}

pub(super) fn lit([x, y]: P2, color: Rgb, level: f64) -> Lit {
    Lit {
        at: [x, y, 0.0],
        color,
        level,
    }
}

/// What a part is drawn with: its color and level, where it goes and whose it is.
#[derive(Clone, Copy)]
pub(super) struct Ink {
    pub color: Rgb,
    pub level: f64,
    pub at: P2,
    pub part: &'static str,
}

pub(super) fn ink(color: Rgb, level: f64, at: P2, part: &'static str) -> Ink {
    Ink { color, level, at, part }
}

pub(super) fn plus(a: P2, b: P2) -> P2 {
    [a[0] + b[0], a[1] + b[1]]
}

impl Sheets {
    pub fn on(&mut self, layer: Layer) -> &mut Sheet {
        &mut self.of[layer as usize]
    }

    pub fn area(&mut self, layer: Layer, area: &Area, ink: Ink) {
        let flat = area.filled();
        let points = flat.place.iter().map(|p| lit(plus(*p, ink.at), ink.color, ink.level));
        self.on(layer).add(points, flat.triangles, ink.part);
    }

    /// Four corners against the clock.
    pub fn four(&mut self, layer: Layer, corners: [P2; 4], levels: [f64; 4], ink: Ink) {
        let points = corners.iter().zip(levels);
        let points = points.map(|(p, level)| lit(plus(*p, ink.at), ink.color, level * ink.level));
        self.on(layer).add(points, [[0, 1, 2], [0, 2, 3]], ink.part);
    }

    /// A soft edge round an area, or inside it: bright at its outline, and gone `far` from it. `soft` has more steps, for a wide one.
    pub fn glow(&mut self, area: &Area, far: f64, inwards: bool, soft: bool, ink: Ink) {
        let steps: &[[f64; 4]] = match soft {
            true => &[
                [0.0, 0.15, 1.0, 0.62],
                [0.15, 0.4, 0.62, 0.26],
                [0.4, 0.7, 0.26, 0.07],
                [0.7, 1.0, 0.07, 0.0],
            ],
            false => &[[0.0, 0.35, 1.0, 0.4], [0.35, 1.0, 0.4, 0.0]],
        };
        for [from, to, near, out] in steps {
            let band = Band::new(area, far * from, far * to, inwards, 32);
            let level = |is_near: bool| ink.level * if is_near { near } else { out };
            let points = band
                .place
                .iter()
                .map(|(p, is_near)| lit(plus(*p, ink.at), ink.color, level(*is_near)));
            self.on(Layer::Halo).add(points, band.faces, ink.part);
        }
    }

    /// A line through points, so wide, its corners kept sharp but not long.
    pub fn stroke(&mut self, layer: Layer, line: &[Lit], wide: f64, closed: bool, at: P2, part: &'static str) {
        let far = |a: &Lit, b: &Lit| libm::hypot(b.at[0] - a.at[0], b.at[1] - a.at[1]);
        let mut line = line.to_vec();
        line.dedup_by(|b, a| far(a, b) <= 1e-9);
        if closed && line.len() > 1 && far(&line[0], &line[line.len() - 1]) <= 1e-9 {
            line.pop();
        }
        let n = line.len();
        if n < 2 || wide <= 0.0 {
            return;
        }
        let closed = closed && n > 2;
        // to the left of each piece
        let side = |i: usize| {
            let (a, b) = (&line[i % n], &line[(i + 1) % n]);
            let long = far(a, b).max(1e-12);
            [-(b.at[1] - a.at[1]) / long, (b.at[0] - a.at[0]) / long]
        };
        let out = |i: usize| {
            let (before, after) = match closed {
                true => (side(i + n - 1), side(i)),
                false => (side(i.max(1) - 1), side(i.min(n - 2))),
            };
            let both = plus(before, after);
            let long = libm::hypot(both[0], both[1]);
            let middle = if long > 1e-6 { both.map(|x| x / long) } else { after };
            let much = (middle[0] * after[0] + middle[1] * after[1]).clamp(0.4, 1.0);
            middle.map(|x| 0.5 * wide * x / much)
        };
        let of = |sign: f64| {
            let line = &line;
            (0..n).map(move |i| {
                let (p, [x, y]) = (line[i], out(i));
                Lit {
                    at: [p.at[0] + sign * x + at[0], p.at[1] + sign * y + at[1], p.at[2]],
                    ..p
                }
            })
        };
        let points: Vec<Lit> = of(1.0).chain(of(-1.0)).collect();
        let pieces = if closed { n } else { n - 1 };
        let faces = (0..pieces).flat_map(|i| {
            let j = (i + 1) % n;
            [[i + n, j + n, j], [i + n, j, i]]
        });
        self.on(layer).add(points, faces, part);
    }

    /// The same, of one color.
    pub fn line(&mut self, layer: Layer, line: &[P2], wide: f64, closed: bool, ink: Ink) {
        let all: Vec<Lit> = line.iter().map(|p| lit(*p, ink.color, ink.level)).collect();
        self.stroke(layer, &all, wide, closed, ink.at, ink.part);
    }
}

/// What lies between two distances from the outline of an area.
pub(super) struct Band {
    /// Each point, and whether it is on the side near the outline.
    pub place: Vec<(P2, bool)>,
    pub faces: Vec<[usize; 3]>,
}

impl Band {
    pub fn new(area: &Area, from: f64, to: f64, inwards: bool, steps: usize) -> Band {
        let sign = if inwards { -1.0 } else { 1.0 };
        let near = match from {
            0.0 => area.clone(),
            _ => area.grown(sign * from, steps),
        };
        let far = area.grown(sign * to, steps);
        let band = match inwards {
            true if far.is_empty() => Area::new(&[]),
            true => near.without(&far),
            false => far.without(&near),
        };
        let own: HashSet<[u64; 2]> = near.outlines().iter().flatten().map(|p| p.map(f64::to_bits)).collect();
        let flat = band.filled();
        Band {
            place: (flat.place.iter().map(|p| (*p, own.contains(&p.map(f64::to_bits))))).collect(),
            faces: flat.triangles,
        }
    }
}

pub(super) fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Area {
    Area::new(&[vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]])
}

/// The outline of a window or a bar round the middle, its corners `c` large.
pub(super) fn outline(wide: f64, high: f64, kind: &str, c: f64) -> Area {
    let (a, b) = (0.5 * wide, 0.5 * high);
    let c = c.min(a).min(b);
    if c <= 1e-9 || kind == "square" {
        return rect(-a, -b, a, b);
    }
    const ROUND: usize = 16;
    let quarter = std::f64::consts::FRAC_PI_2;
    let mut line: Vec<P2> = vec![];
    // against the clock, from the corner at the top right
    for (k, [x, y]) in [[a, b], [-a, b], [-a, -b], [a, -b]].into_iter().enumerate() {
        let [sx, sy] = [x.signum(), y.signum()];
        let ends = [[x, y - sy * c], [x - sx * c, y]];
        let ends = if k % 2 == 0 { ends } else { [ends[1], ends[0]] };
        match kind {
            "two cut" if k % 2 == 0 => line.push([x, y]),
            "cut" | "two cut" => line.extend(ends),
            _ => line.extend((0..=ROUND).map(|i| {
                let t = i as f64 / ROUND as f64;
                match kind {
                    "scooped" => {
                        let (sin, cos) = libm::sincos(quarter * (k as f64 - t) - quarter);
                        [x + c * cos, y + c * sin]
                    }
                    _ => {
                        let (sin, cos) = libm::sincos(quarter * (k as f64 + t));
                        [x - sx * c + c * cos, y - sy * c + c * sin]
                    }
                }
            })),
        }
    }
    Area::new(&[line])
}

/// What of an area is no further than this from its outline.
pub(super) fn ring(of: &Area, wide: f64) -> Area {
    of.without(&smaller(of, wide))
}

pub(super) fn smaller(of: &Area, by: f64) -> Area {
    of.grown(-by, 32)
}

/// A square that stands on a corner.
pub(super) fn diamond(s: f64) -> Area {
    Area::new(&[vec![[0.0, -s], [s, 0.0], [0.0, s], [-s, 0.0]]])
}

pub(super) fn disc(r: f64) -> Area {
    outline(2.0 * r, 2.0 * r, "round", r)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As many pieces as there are strips, which fill what was there and face the same way. They grew with the square of the lines before,
    /// and a window bent by 60 degrees took 17 seconds.
    #[test]
    fn a_face_is_cut_once_for_each_line() {
        for corners in [[0, 1, 2], [1, 2, 0], [2, 1, 0], [1, 0, 2]] {
            for middle in [0.0, 0.25, 0.3, 1.0] {
                let at = [[0.0, 0.0], [middle, 1.0], [1.0, 0.1]];
                let mut sheet = Sheet::default();
                sheet.add(at.map(|p| lit(p, [1.0; 3], 1.0)), [corners], "it");
                let area = |sheet: &Sheet, face: &[usize; 3]| {
                    let [a, b, c] = face.map(|p| sheet.points[p].at);
                    0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]))
                };
                let whole = area(&sheet, &corners);
                let lines: Vec<f64> = (-3..30).map(|i| 0.05 * f64::from(i)).collect();
                sheet.split(0, &lines);
                let parts: Vec<f64> = sheet.faces.iter().map(|face| area(&sheet, face) / whole).collect();
                assert!(
                    (parts.iter().sum::<f64>() - 1.0).abs() < 1e-9 && parts.iter().all(|x| *x > 0.0),
                    "{parts:?}"
                );
                assert!(parts.len() <= 41 && sheet.points.len() <= 41, "{} pieces", parts.len());
                for face in &sheet.faces {
                    let x = face.map(|p| sheet.points[p].at[0]);
                    let wide = x.into_iter().fold(f64::MIN, f64::max) - x.into_iter().fold(f64::MAX, f64::min);
                    assert!(wide < 0.05 + 1e-9);
                }
            }
        }
    }
}
