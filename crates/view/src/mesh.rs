// SPDX-License-Identifier: GPL-3.0-or-later
use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use orrastra_field::{Tree, V3, cross, dot, scale, sub};
use orrastra_geometry::Geometry;

/// Triangles between points.
#[derive(Debug, Default)]
pub struct Mesh {
    pub points: Vec<MeshPoint>,
    pub triangles: Vec<[u32; 3]>,
    tree: Tree,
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

impl PartialEq for Mesh {
    fn eq(&self, other: &Mesh) -> bool {
        self.data() == other.data()
    }
}

impl Mesh {
    pub fn new(points: Vec<MeshPoint>, triangles: Vec<[u32; 3]>) -> Mesh {
        let tree = Tree::default();
        Mesh {
            points,
            triangles,
            tree,
        }
    }

    /// The faces of a geometry, in millimeters around its middle, and where that is in meters. `stop` is asked now and
    /// then.
    pub fn of(geometry: &Geometry, stop: &dyn Fn() -> Result<()>) -> Result<(Mesh, [f64; 3])> {
        let build = &geometry.build;
        let places = geometry.points.get("P").expect("points have a place").all::<f32>()?;
        let places = places.as_chunks::<3>().0;
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in places {
            (low, high) = (
                std::array::from_fn(|i| low[i].min(p[i])),
                std::array::from_fn(|i| high[i].max(p[i])),
            );
        }
        let middle: [f64; 3] = match places {
            [] => [0.0; 3],
            _ => std::array::from_fn(|i| (f64::from(low[i]) + f64::from(high[i])) / 2.0),
        };
        let own = |p: &V3| std::array::from_fn(|i| ((f64::from(p[i]) - middle[i]) * 1000.0) as f32);
        let points: Vec<_> = places.iter().map(|p| MeshPoint::new(own(p), None)).collect();
        let (corners, starts) = (build.point.all::<i64>()?, build.start.all::<i64>()?);
        let closed = build.closed.all::<u8>()?;
        let ends = starts.iter().skip(1).copied().chain([corners.len() as i64]);
        let mut triangles = vec![];
        for (i, ((start, end), closed)) in starts.iter().zip(ends).zip(closed).enumerate() {
            if i % 65536 == 0 {
                stop()?;
            }
            if closed == 0 {
                continue;
            }
            let face = corners.get(*start as usize..end as usize);
            let face = face.filter(|f| f.iter().all(|i| (0..points.len() as i64).contains(i)));
            let face = face.context("a face goes through a point that isn't there")?;
            let fan = face
                .windows(2)
                .skip(1)
                .map(|two| [face[0], two[0], two[1]].map(|i| i as u32));
            triangles.extend(fan);
        }
        Ok((Mesh::new(points, triangles), middle))
    }

    pub(crate) fn data(&self) -> [&[u8]; 2] {
        [
            bytemuck::cast_slice(&self.points),
            bytemuck::cast_slice(&self.triangles),
        ]
    }

    /// Of its triangles. A point that none uses doesn't count.
    pub(crate) fn bounds(&self) -> Option<(V3, V3)> {
        let all = self.triangles.iter().flatten().map(|i| self.points[*i as usize].at);
        all.fold(None, |all, p| {
            let (low, high) = all.unwrap_or((p, p));
            Some((
                std::array::from_fn(|i| low[i].min(p[i])),
                std::array::from_fn(|i| high[i].max(p[i])),
            ))
        })
    }

    pub(crate) fn speed_up(&mut self, stop: &dyn Fn() -> Result<()>) -> Result<()> {
        let boxes = self.triangles.iter().map(|t| {
            let [a, b, c] = t.map(|i| self.points[i as usize].at);
            let end = |pick: fn(f32, f32) -> f32| std::array::from_fn(|i| pick(pick(a[i], b[i]), c[i]));
            [end(f32::min), end(f32::max)]
        });
        self.tree = Tree::new(&boxes.collect::<Vec<_>>(), stop)?;
        Ok(())
    }

    /// Where a ray meets it, from either side.
    pub(crate) fn hit(&self, from: V3, way: V3) -> Option<f32> {
        let over = way.map(|x| 1.0 / if x.abs() < 1e-9 { 1e-9 } else { x });
        let enter = |low: V3, high: V3| {
            let (mut enter, mut leave) = (0f32, f32::MAX);
            for i in 0..3 {
                let (a, b) = ((low[i] - from[i]) * over[i], (high[i] - from[i]) * over[i]);
                (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
            }
            // a flat box has to be met too
            if enter <= leave * (1.0 + 1e-5) + 1e-3 {
                f64::from(enter)
            } else {
                f64::INFINITY
            }
        };
        let mut best = f64::INFINITY;
        self.tree.search(f64::INFINITY, enter, |i, most| {
            let [a, b, c] = self.triangles[i as usize].map(|i| self.points[i as usize].at);
            if let Some(far) = through(from, way, a, b, c).map(f64::from)
                && far < most
            {
                best = far;
                return far;
            }
            most
        });
        best.is_finite().then_some(best as f32)
    }
}

/// How far along a ray a triangle is.
fn through(from: V3, way: V3, a: V3, b: V3, c: V3) -> Option<f32> {
    let (ab, ac) = (sub(b, a), sub(c, a));
    let across = cross(way, ac);
    let volume = dot(ab, across);
    if volume == 0.0 {
        return None;
    }
    let to = sub(from, a);
    let u = dot(to, across) / volume;
    let turned = cross(to, ab);
    let v = dot(way, turned) / volume;
    // a hair wide, so nothing slips through between two of them
    let slack = -1e-5;
    let far = dot(ac, turned) / volume;
    (u >= slack && v >= slack && u + v <= 1.0 - slack && far >= 0.0).then_some(far)
}
