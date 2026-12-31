// SPDX-License-Identifier: GPL-3.0-or-later
use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_field::{Tree, V3, add, cross, dot, scale, sub};

use crate::body::{Beam, Seen};

/// Triangles, lines or dots between points.
#[derive(Debug)]
pub struct Mesh {
    pub points: Vec<MeshPoint>,
    /// Which point each corner is: three for a triangle, two for a line, one for a dot.
    corners: Vec<u32>,
    pub kind: MeshKind,
    tree: Tree,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MeshKind {
    Dots = 1,
    Lines = 2,
    Triangles = 3,
}

/// As the card reads it.
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct MeshPoint {
    pub at: V3,
    normal: u32,
}

impl MeshPoint {
    /// Without a normal its triangles look flat.
    pub fn new(at: V3, normal: Option<V3>) -> MeshPoint {
        // on an octahedron whose lower half is unfolded to a square
        let packed = normal.map(|n| {
            let [x, y, z] = scale(n, 1.0 / n.iter().map(|x| x.abs()).sum::<f32>().max(f32::MIN_POSITIVE));
            let fold = |a: f32, b: f32| if z < 0.0 { (1.0 - b.abs()).copysign(a) } else { a };
            let [x, y] = [fold(x, y), fold(y, x)].map(|x| (x * 32767.0).round() as i16 as u16);
            u32::from(x) | u32::from(y) << 16
        });
        let normal = packed.unwrap_or(0x8000_8000);
        MeshPoint { at, normal }
    }
}

/// A ray, and how far beside it a line or a dot is still met: so far where it starts, and so much more for each length along it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ray {
    pub from: V3,
    pub way: V3,
    pub near: f32,
    pub grow: f32,
}

impl Ray {
    /// Where it comes into a box. A flat box can be met too.
    pub fn enter(&self, low: V3, high: V3) -> Option<f32> {
        let mut slack = self.near;
        if self.grow > 0.0 {
            let (middle, half) = (scale(add(low, high), 0.5), scale(sub(high, low), 0.5));
            let far = dot(sub(middle, self.from), self.way) + dot(half, half).sqrt();
            slack += self.grow * far.max(0.0);
        }
        let (mut enter, mut leave) = (0f32, f32::MAX);
        for i in 0..3 {
            let step = if self.way[i].abs() < 1e-9 { 1e-9 } else { self.way[i] };
            let (a, b) = (
                (low[i] - slack - self.from[i]) / step,
                (high[i] + slack - self.from[i]) / step,
            );
            (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
        }
        (enter <= leave * (1.0 + 1e-5) + 1e-3).then_some(enter)
    }

    /// The same one, from farther on.
    pub fn after(&self, far: f32) -> Ray {
        Ray {
            from: add(self.from, scale(self.way, far)),
            near: self.near + self.grow * far,
            ..*self
        }
    }

    /// How far along it passes a line between two points, or a dot, when it is close enough.
    fn passes(&self, a: V3, b: V3) -> Option<f32> {
        let (along, to) = (sub(b, a), sub(a, self.from));
        // the way of the line and to it, across the ray
        let across = |v: V3| sub(v, scale(self.way, dot(v, self.way)));
        let (line, start) = (across(along), across(to));
        let long = dot(line, line);
        let share = if long > 0.0 {
            (-dot(line, start) / long).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let beside = add(start, scale(line, share));
        let far = dot(add(to, scale(along, share)), self.way);
        let most = self.near + self.grow * far;
        (far >= 0.0 && dot(beside, beside) <= most * most).then_some(far)
    }

    /// How far along it a triangle is.
    fn through(&self, a: V3, b: V3, c: V3) -> Option<f32> {
        let (ab, ac) = (sub(b, a), sub(c, a));
        let across = cross(self.way, ac);
        let volume = dot(ab, across);
        if volume == 0.0 {
            return None;
        }
        let to = sub(self.from, a);
        let u = dot(to, across) / volume;
        let turned = cross(to, ab);
        let v = dot(self.way, turned) / volume;
        // a hair wide, so nothing slips through between two of them
        let slack = -1e-5;
        let far = dot(ac, turned) / volume;
        (u >= slack && v >= slack && u + v <= 1.0 - slack && far >= 0.0).then_some(far)
    }
}

impl PartialEq for Mesh {
    fn eq(&self, other: &Mesh) -> bool {
        self.kind == other.kind && self.data() == other.data()
    }
}

impl Mesh {
    pub fn new(points: Vec<MeshPoint>, triangles: Vec<[u32; 3]>) -> Mesh {
        Mesh::of(points, triangles.into_flattened(), MeshKind::Triangles)
    }

    pub fn of(points: Vec<MeshPoint>, corners: Vec<u32>, kind: MeshKind) -> Mesh {
        let tree = Tree::default();
        Mesh {
            points,
            corners,
            kind,
            tree,
        }
    }

    pub(crate) fn data(&self) -> [&[u8]; 2] {
        [bytemuck::cast_slice(&self.points), bytemuck::cast_slice(&self.corners)]
    }

    /// So many corners the card draws: a line and a dot are two triangles each.
    pub(crate) fn drawn(&self) -> usize {
        match self.kind {
            MeshKind::Triangles => self.corners.len(),
            kind => self.corners.len() / kind as usize * 6,
        }
    }

    /// Of what is drawn. A point that nothing uses doesn't count.
    pub(crate) fn bounds(&self) -> Option<(V3, V3)> {
        let all = self.corners.iter().map(|i| self.points[*i as usize].at);
        all.fold(None, |all, p| {
            let (low, high) = all.unwrap_or((p, p));
            Some((
                std::array::from_fn(|i| low[i].min(p[i])),
                std::array::from_fn(|i| high[i].max(p[i])),
            ))
        })
    }

    /// The places of one triangle, line or dot. The last one stands for those it doesn't have.
    fn places(&self, i: usize) -> [V3; 3] {
        let many = self.kind as usize;
        std::array::from_fn(|k| self.points[self.corners[i * many + k.min(many - 1)] as usize].at)
    }

    pub(crate) fn speed_up(&mut self, stop: &dyn Fn() -> Result<()>) -> Result<()> {
        let boxes = (0..self.corners.len() / self.kind as usize).map(|i| {
            let [a, b, c] = self.places(i);
            let end = |pick: fn(f32, f32) -> f32| std::array::from_fn(|i| pick(pick(a[i], b[i]), c[i]));
            [end(f32::min), end(f32::max)]
        });
        self.tree = Tree::new(&boxes.collect::<Vec<_>>(), stop)?;
        Ok(())
    }

    /// Whether some of it is in a ray.
    pub(crate) fn is_near(&self, beam: &Beam) -> bool {
        let seen = &beam.seen;
        let ray = Ray {
            from: beam.from,
            way: beam.way,
            near: 0.0,
            grow: 0.0,
        };
        seen.any_near(&self.tree, beam.from, |i| {
            let [a, b, c] = self.places(i as usize);
            let is_solid = self.kind == MeshKind::Triangles;
            is_solid && ray.through(a, b, c).is_some() || {
                let [a, b, c] = [a, b, c].map(|p| seen.world(sub(p, beam.from)));
                let sides = [[a, b], [b, c], [c, a]];
                let many = if is_solid { 3 } else { 1 };
                sides.into_iter().take(many).any(|ends| seen.reaches(ends))
            }
        })
    }

    /// Where a ray meets it, from either side.
    pub(crate) fn hit(&self, ray: Ray) -> Option<f32> {
        nearest(&self.tree, ray, |i| {
            let [a, b, c] = self.places(i as usize);
            match self.kind {
                MeshKind::Triangles => ray.through(a, b, c),
                _ => ray.passes(a, b),
            }
        })
    }
}

/// The nearest of what a ray meets in a tree.
pub(crate) fn nearest(tree: &Tree, ray: Ray, meets: impl Fn(u32) -> Option<f32>) -> Option<f32> {
    let mut best = f64::INFINITY;
    let enter = |low, high| ray.enter(low, high).map_or(f64::INFINITY, f64::from);
    tree.search(f64::INFINITY, enter, |i, most| {
        if let Some(far) = meets(i).map(f64::from)
            && far < most
        {
            best = far;
            return far;
        }
        most
    });
    best.is_finite().then_some(best as f32)
}

impl Seen {
    /// A way from the shape's own space.
    fn world(&self, to: V3) -> V3 {
        self.turn.map(|r| dot(r, to))
    }

    /// Whether anything in a tree is in the ray, which starts at `from`. `is_near` says it of one thing whose box may be.
    pub(crate) fn any_near(&self, tree: &Tree, from: V3, mut is_near: impl FnMut(u32) -> bool) -> bool {
        // by the ball around each box: 0 when it may be in there
        let may = |low: V3, high: V3| {
            let half = scale(sub(high, low), 0.5);
            let round = self.turn.map(|r| (0..3).map(|i| (r[i] * half[i]).abs()).sum::<f32>());
            let round = dot(round, round).sqrt() * 1.0001;
            let to = self.world(sub(scale(add(low, high), 0.5), from));
            let slack = 1e-6 * (1.0 + dot(to, to).sqrt()) + round * (1.0 + self.wide[1]);
            if self.outside(to) <= slack { 0.0 } else { f64::INFINITY }
        };
        let mut found = false;
        tree.search(1.0, may, |i, most| {
            found = found || is_near(i);
            if found { -1.0 } else { most }
        });
        found
    }

    /// How far outside the ray a place is, counted from where the ray starts. Below 0 it is inside.
    fn outside(&self, to: V3) -> f32 {
        let ahead = dot(to, self.way);
        let off = sub(to, scale(self.way, ahead));
        dot(off, off).sqrt() - self.wide[0] - self.wide[1] * ahead
    }

    /// Whether some of a line between two places is in it.
    fn reaches(&self, [a, b]: [V3; 2]) -> bool {
        let left = |part: f32| self.outside(add(a, scale(sub(b, a), part)));
        // it falls and then rises, so the lowest is found by halves
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..24 {
            let [one, two] = [low + (high - low) * 0.4, low + (high - low) * 0.6];
            let [l, r] = [left(one), left(two)];
            if l <= 0.0 || r <= 0.0 {
                return true;
            }
            (low, high) = if l < r { (low, two) } else { (one, high) };
        }
        left(0.0) <= 0.0 || left(1.0) <= 0.0
    }
}
