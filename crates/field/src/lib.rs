// SPDX-License-Identifier: GPL-3.0-or-later
//! Shapes as recipes: solids joined and cut one after another, with rounded or flat seams.
//!
//! The recipe is the truth. Nothing here samples it into a mesh or a grid: a question about the surface is answered by
//! working the steps out at that point. `shaders/field.slang` does the same on the graphics card, where a grid of
//! cells first notes which few steps matter where. Lengths are millimeters around the part's own middle.

mod apart;
mod bevel;
mod cage;
mod deform;
mod flow;
mod gauge;
mod grid;
mod handles;
mod hang;
mod inset;
mod leaf;
mod loft;
mod mesh;
mod mouths;
pub mod nurbs;
pub mod outline;
mod shape;
mod solid;
mod sweep;
mod tiles;
mod tree;
mod vec3;
mod written;

use std::collections::HashSet;

use anyhow::{Result, ensure};

pub use apart::{changed, moved_onto};
pub use bevel::{Bevel, BevelEnd, BevelStop, Corner, Wall};
pub use cage::{Belt, Cage, CageFace, CagePoint, Parted, Raise, RaisedWall, off_line};
pub use deform::{Deform, Heights};
pub use flow::{FlowSection, ring};
pub use gauge::{Face, Found, Gauge, Gone, Owner, Probe, Which};
pub use handles::{
    Bearing, Bevels, Course, Eye, FaceOutline, Handle, HandleKind, Kinds, Made, Net, NetEdge, NetFace, NetMaker,
    NetPiece, NetPoint, Reached, Rim, RimSide, Rims, Sight, Standing, Twin, Unbeveled, face_axes,
};
pub use hang::{Ground, Stand, Stands, goes_round, rises, stand};
pub use loft::{Loft, Section, SectionForm};
pub use mesh::{Crossing, Meshed, Mesher};
pub use shape::{
    Bar, Bend, Change, Contour, Ends, Inside, Lean, Material, Operation, Pattern, Pulled, Relief, Seam, SeamKind,
    Shape, ShapeKind, Spot, Thread, turned,
};
pub use solid::{Edge, Outline, Place, Point, Solid};
pub use sweep::{Profile, Stop, Sweep, first_axis};
pub use tiles::{Span, Tile, Tiles, Within};
pub use tree::{Tree, TreeStep};
pub use vec3::{V3, add, cross, dot, long, scale, sub, unit};
pub use written::{StepOnCard, Written};

/// How a step meets what the steps before it made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Join {
    Add,
    Cut,
    /// Only what lies inside it stays.
    Keep,
}

/// One solid, and what it does to the shape so far. `seam` is the rounding or bevel where the two meet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub solid: Solid,
    pub join: Join,
    pub seam: Edge,
}

/// Steps in the order they happen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    pub steps: Vec<Step>,
    /// What [`Outline::Drawn`], [`Outline::Tube`] and [`Outline::Bevel`] go through.
    pub points: Vec<Point>,
}

/// Where a ray meets the surface. `step` is the one that made that spot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub far: f32,
    pub at: V3,
    pub normal: V3,
    pub step: usize,
}

/// A step as the graphics card reads it (`Step` in field.slang).
pub type Packed = [[f32; 4]; 6];

/// The cells a recipe is sorted into on the graphics card (`Field` in field.slang): the corner of the first, the side of
/// each, and how many there are each way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cells {
    pub low: V3,
    pub size: f32,
    pub count: [u32; 3],
}

impl Cells {
    /// Bytes for each cell.
    pub const BYTES: u64 = 24;

    pub fn many(&self) -> u64 {
        self.count.iter().map(|&c| u64::from(c)).product()
    }
}

/// Stands for "nothing here yet": farther than any part is big.
const FAR: f32 = 1.0e6;

impl Recipe {
    /// The most steps one recipe may have on the graphics card: a cell keeps one bit for each.
    pub const MOST: usize = 128;

    /// How far `p` is from the surface, negative inside the material, and which step made the nearest spot. Exact where
    /// it is 0; farther away it is only a guide.
    pub fn value(&self, p: V3) -> (f32, usize) {
        let (v, _, owner) = self.look(p);
        (v, owner)
    }

    /// How far around `p` there is surely nothing of the surface. Negative or 0 in the material.
    pub fn clear(&self, p: V3) -> f32 {
        self.look(p).1
    }

    /// The value, how far around `p` there is surely nothing, and the owner. A seam can make the value grow faster than
    /// the distance, more so where many seams meet, so rays go by the second.
    fn look(&self, p: V3) -> (f32, f32, usize) {
        let (mut v, mut clear, mut owner) = (FAR, FAR, 0);
        for (i, step) in self.steps.iter().enumerate() {
            let (c, r) = (step.solid.value(&self.points, p), step.seam.size);
            let new = match step.join {
                Join::Add if r > 0.0 => -step.seam.both(-v, -c),
                Join::Add => v.min(c),
                Join::Cut if r > 0.0 => step.seam.both(v, -c),
                Join::Cut => v.max(-c),
                Join::Keep if r > 0.0 => step.seam.both(v, c),
                Join::Keep => v.max(c),
            };
            // and one beside a bevel can be that much nearer than its value says
            let c = c / step.solid.slope(&self.points);
            clear = match step.join {
                // the foot of what is added lies within r of both surfaces, and at most r / 2 out of the nearer one
                Join::Add => {
                    let (near, other) = (clear.min(c), clear.max(c));
                    near.min((near - 0.5 * r).max(other - r))
                }
                Join::Cut => clear.max(-c),
                Join::Keep => clear.max(c),
            };
            if new != v {
                owner = i;
            }
            v = new;
        }
        (v, clear, owner)
    }

    /// Which way the surface faces at `p`. Where all sides are the same, as on a sheet without thickness, against `way`.
    fn normal(&self, p: V3, way: V3) -> V3 {
        const H: f32 = 0.02;
        let corners = [[1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, -1.0], [1.0, 1.0, 1.0]];
        let up = corners
            .iter()
            .fold([0.0; 3], |n, &c| add(n, scale(c, self.value(add(p, scale(c, H))).0)));
        if dot(up, up) > 1.0e-8 {
            unit(up)
        } else {
            scale(way, -1.0)
        }
    }

    /// The first spot where a ray meets the surface from outside. `way` has length 1.
    pub fn hit(&self, from: V3, way: V3) -> Option<Hit> {
        let (low, high) = self.bounds()?;
        let (mut enter, mut leave) = (0.0f32, f32::MAX);
        for i in 0..3 {
            let step = if way[i].abs() < 1.0e-9 { 1.0e-9 } else { way[i] };
            let (a, b) = ((low[i] - from[i]) / step, (high[i] - from[i]) / step);
            (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
        }
        // how much faster than the distance the value can grow (`grown` in field.slang)
        let slopes = self.steps.iter().map(|s| s.solid.slope(&self.points));
        let first = slopes.fold(1.0, f32::max);
        let grows = self.steps.iter().fold(first, |v, s| match s.seam {
            Edge { size: 0.0, .. } => v,
            Edge { flat: true, .. } => v.max((v + 1.0) * std::f32::consts::FRAC_1_SQRT_2),
            _ => (v * v + 1.0).sqrt(),
        });
        let mut far = enter;
        for _ in 0..1000 {
            if far > leave {
                return None;
            }
            let at = add(from, scale(way, far));
            let (v, clear, step) = self.look(at);
            if v < 5.0e-4 {
                let normal = self.normal(at, way);
                return Some(Hit { far, at, normal, step });
            }
            far += clear.max(v / grows);
        }
        None
    }

    /// A box round everything the steps make.
    pub fn bounds(&self) -> Option<(V3, V3)> {
        let mut most = 0.0f32; // the largest seam so far
        let is_there = |(low, high): &(V3, V3)| (0..3).all(|i| low[i] <= high[i]);
        let all = self.steps.iter().fold(None, |all: Option<(V3, V3)>, step| {
            let r = step.seam.size;
            // The seam's foot has a value of at most r on both sides, and can stand out over a low piece. Past a flat edge a
            // value is up to 1.083 times too small, and past an earlier seam by up to 0.3 of that seam.
            let foot = if r > 0.0 { 1.083 * r + 0.3 * most } else { 0.0 };
            most = most.max(r);
            if step.join == Join::Cut {
                return all;
            }
            let (c, d) = step.solid.bounds(&self.points);
            if step.join == Join::Keep {
                let (a, b) = all?;
                let low = std::array::from_fn(|i| a[i].max(c[i]));
                return Some((low, std::array::from_fn(|i| b[i].min(d[i]))));
            }
            let Some((a, b)) = all.filter(is_there) else {
                return Some((c, d));
            };
            Some((
                std::array::from_fn(|i| a[i].min(c[i]).min(a[i].max(c[i]) - foot)),
                std::array::from_fn(|i| b[i].max(d[i]).max(b[i].min(d[i]) + foot)),
            ))
        });
        all.filter(is_there)
    }

    /// The points of a step's outline.
    fn drawn_by(&self, step: &Step) -> &[Point] {
        let [first, many] = step.solid.outline.points();
        &self.points[first as usize..][..many as usize]
    }

    /// A box round every spot where the surface can differ from `old`'s. None when nothing does.
    pub fn changed(&self, old: &Recipe) -> Option<(V3, V3)> {
        let both = [self, old];
        // farther than this from a solid it does nothing to the surface, now or through a later seam: `deep` in field.slang
        let seams = both.iter().flat_map(|r| &r.steps).map(|s| s.seam);
        let deep = seams.fold(0.0f32, |d, e| d.max(e.size * if e.flat { 1.7072 } else { 1.0 }));
        let steps = (0..self.steps.len().max(old.steps.len())).filter(|&i| {
            let [now, before] = both.map(|r| r.steps.get(i).map(|s| (s, r.drawn_by(s))));
            now != before
        });
        steps
            .flat_map(|i| both.map(|r| Some((r, r.steps.get(i)?))))
            .flatten()
            .map(|(r, s)| s.solid.bounds(&r.points))
            .reduce(|(a, b), (c, d)| {
                (
                    std::array::from_fn(|i| a[i].min(c[i])),
                    std::array::from_fn(|i| b[i].max(d[i])),
                )
            })
            .map(|(low, high)| (low.map(|v| v - deep), high.map(|v| v + deep)))
    }

    /// Cells round everything, `most` along the longest side. None for an empty recipe.
    pub fn cells(&self, most: u32) -> Option<Cells> {
        let (low, high) = self.bounds()?;
        let sides = sub(high, low);
        // a little more than needed, so the border lies in the open
        let size = sides.iter().fold(0.0f32, |a, &b| a.max(b)) * 1.002 / most as f32;
        let count = sides.map(|s| ((s * 1.002 / size).ceil() as u32).clamp(1, most));
        let more: V3 = std::array::from_fn(|i| 0.5 * (count[i] as f32 * size - sides[i]));
        Some(Cells {
            low: sub(low, more),
            size,
            count,
        })
    }

    /// All lengths times `by`.
    pub fn scale(&mut self, by: f32) {
        let (mut bevels, mut lines) = (HashSet::new(), HashSet::new());
        for step in &mut self.steps {
            let s = &mut step.solid;
            let edges = [&mut s.corner.size, &mut s.low_edge.size, &mut s.high_edge.size];
            let rest = [
                &mut s.low,
                &mut s.high,
                &mut s.wall,
                &mut s.spacing,
                &mut step.seam.size,
            ];
            let all = s.place.at.iter_mut().chain(&mut s.half).chain(edges).chain(rest);
            all.for_each(|x| *x *= by);
            match s.outline {
                Outline::Bevel { first, many } => _ = bevels.insert([first as usize, many as usize]),
                Outline::Drawn { first, many } => _ = lines.insert([first as usize, many as usize]),
                _ => {}
            }
        }
        let mut all = vec![[true; 4]; self.points.len()];
        for [first, many] in bevels {
            all[first..][..many]
                .iter_mut()
                .zip(bevel::lengths())
                .for_each(|(a, b)| *a = b);
        }
        for [first, many] in lines {
            all[first..][..many].iter_mut().for_each(|a| a[3] = false); // how a side is bent
        }
        for (point, is_long) in self.points.iter_mut().zip(all) {
            point
                .iter_mut()
                .zip(is_long)
                .filter(|x| x.1)
                .for_each(|(x, _)| *x *= by);
        }
    }

    /// The steps as the graphics card reads them, and right behind them the points, padded to the length of a step.
    pub fn packed(&self) -> Result<Vec<Packed>> {
        ensure!(
            self.steps.len() <= Self::MOST,
            "a part can have at most {} steps for now, and this one has {}",
            Self::MOST,
            self.steps.len()
        );
        let points = self.points.chunks(6).map(|six| {
            let mut row = Packed::default();
            row[..six.len()].copy_from_slice(six);
            row
        });
        Ok(self.steps.iter().map(Step::packed).chain(points).collect())
    }
}

impl Recipe {
    /// Adds to what [`Recipe::packed`] gave whatever lets the card look at only a few sides of a drawn outline.
    pub fn speed_up(&self, packed: &mut Vec<Packed>) {
        let most = |all: &[f32]| all.iter().fold(0.0f32, |a, &b| a.max(b));
        let seams = self.steps.iter().fold(0.0f32, |a, s| a.max(s.seam.size));
        let points = 6 * self.steps.len();
        let mut done = std::collections::HashSet::new();
        for step in &self.steps {
            let Outline::Drawn { first, .. } = step.solid.outline else {
                continue;
            };
            if !done.insert(first) {
                continue;
            }
            // beyond 1.71 of its size a seam or an edge does nothing
            let edges =
                |s: &Solid| 1.75 * most(&[seams, s.low_edge.size, s.high_edge.size]) + s.wall + s.corner.size.abs();
            let same = self.steps.iter().filter(|s| s.solid.outline == step.solid.outline);
            // at least 0.1: which way the surface faces is read a little beside it
            let exact = same.fold(0.1f32, |a, s| a.max(edges(&s.solid)));
            let outline = self.drawn_by(step);
            if let Some(grid) = grid::grid(outline, exact) {
                let at = 6 * packed.len();
                packed.as_flattened_mut()[points + first as usize][2] = at as f32;
                packed.resize(packed.len() + grid.len().div_ceil(6), Packed::default());
                packed.as_flattened_mut()[at..at + grid.len()].copy_from_slice(&grid);
            }
        }
    }
}

impl Step {
    fn packed(&self) -> Packed {
        let Solid {
            place,
            outline,
            half,
            corner,
            low,
            high,
            low_edge,
            high_edge,
            wall,
            copies,
            spacing,
            block,
        } = self.solid;
        let sides = match outline {
            Outline::Box => 0,
            Outline::Circle => 1,
            Outline::Sides(n) => n.clamp(3, 64),
            Outline::Bevel { .. } => 253,
            Outline::Drawn { .. } => 254,
            Outline::Tube { .. } => 255,
        };
        let [first, second] = match outline {
            Outline::Sides(_) => [half[0], (std::f32::consts::PI / sides as f32).cos()],
            Outline::Box | Outline::Circle => half,
            other => other.points().map(|n| n as f32),
        };
        let bits = [
            self.join != Join::Add,
            self.seam.flat,
            corner.flat,
            low_edge.flat,
            high_edge.flat,
            block && outline == Outline::Box,
            self.join == Join::Keep,
        ];
        let word = bits
            .iter()
            .enumerate()
            .fold(sides, |w, (i, &on)| w | u32::from(on) << (8 + i));
        let copies = if sides == 254 { 1 } else { copies.max(1) };
        let row = |v: V3, w: f32| [v[0], v[1], v[2], w];
        [
            row(place.at, f32::from_bits(word)),
            row(place.x, first),
            row(place.y, second),
            row(place.out, corner.size),
            [low, high, low_edge.size, high_edge.size],
            [wall, self.seam.size, spacing, copies as f32],
        ]
    }
}
