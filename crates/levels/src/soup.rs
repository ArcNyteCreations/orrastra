// SPDX-License-Identifier: GPL-3.0-or-later
//! Triangles, lines and dots on their way into a patch: joined, made fewer, cut into bytes.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use meshopt::{SimplifyOptions, VertexDataAdapter};

pub(crate) type V3 = [f32; 3];

/// As the graphics card reads it.
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct MeshPoint {
    pub at: V3,
    pub(crate) normal: u32,
}

const NONE: u32 = 0x8000_8000;

impl MeshPoint {
    /// Without a normal its triangles look flat.
    pub fn new(at: V3, normal: Option<V3>) -> MeshPoint {
        // on an octahedron whose lower half is unfolded to a square
        let packed = normal.map(|n| {
            let long = n.iter().map(|x| x.abs()).sum::<f32>().max(f32::MIN_POSITIVE);
            let [x, y, z] = n.map(|x| x / long);
            let fold = |a: f32, b: f32| if z < 0.0 { (1.0 - b.abs()).copysign(a) } else { a };
            let [x, y] = [fold(x, y), fold(y, x)].map(|x| (x * 32767.0).round() as i16 as u16);
            u32::from(x) | u32::from(y) << 16
        });
        let normal = packed.unwrap_or(NONE);
        MeshPoint { at, normal }
    }

    pub fn normal(&self) -> Option<V3> {
        let [x, y] = [self.normal, self.normal >> 16].map(|n| f32::from(n as u16 as i16) / 32767.0);
        let z = 1.0 - x.abs() - y.abs();
        let fold = |a: f32, b: f32| if z < 0.0 { (1.0 - b.abs()).copysign(a) } else { a };
        let n = [fold(x, y), fold(y, x), z];
        let long = dot(n, n).sqrt();
        (self.normal != NONE).then(|| n.map(|x| x / long))
    }

    fn bits(&self) -> [u32; 4] {
        // 0 and -0 are one place
        let [x, y, z] = self.at.map(|x| (x + 0.0).to_bits());
        [x, y, z, self.normal]
    }
}

/// A point on its way into a patch, and the row of the geometry's points it is.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Traced {
    pub point: MeshPoint,
    pub from: u32,
}

/// In place of a row, for a point that is none of the geometry's.
pub(crate) const NOWHERE: u32 = u32::MAX;

pub(crate) fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| a[k] - b[k])
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// One kind of it: which points make each triangle, line or dot.
#[derive(Clone, Default)]
pub(crate) struct Part {
    pub points: Vec<MeshPoint>,
    /// Which row of the geometry's points each is, or [`NOWHERE`].
    pub from: Vec<u32>,
    /// Points that became one with another, which has the same place now, when it was last made tidy: which one, and the row
    /// that is gone.
    pub merged: Vec<[u32; 2]>,
    /// Where the mesh was cut in two through this point, so on the other side something else may be drawn.
    pub cut: Vec<bool>,
    pub corners: Vec<u32>,
}

/// Triangles, lines and dots, by [`KINDS`].
#[derive(Clone, Default)]
pub(crate) struct Soup {
    pub parts: [Part; 3],
}

/// How many corners one of each kind has.
pub(crate) const KINDS: [usize; 3] = [3, 2, 1];

impl Part {
    fn push(&mut self, Traced { point, from }: Traced, cut: bool) -> u32 {
        self.points.push(point);
        self.from.push(from);
        self.cut.push(cut);
        self.points.len() as u32 - 1
    }

    /// Only the points that corners use, each once.
    fn tidy(&mut self) {
        let old = std::mem::take(self);
        let mut known = HashMap::with_capacity(old.points.len());
        let mut now = vec![u32::MAX; old.points.len()];
        self.corners = old.corners;
        for corner in &mut self.corners {
            let i = *corner as usize;
            if now[i] == u32::MAX {
                let point = old.points[i];
                now[i] = *known.entry(point.bits()).or_insert_with(|| {
                    self.points.push(point);
                    self.from.push(old.from[i]);
                    self.cut.push(false);
                    self.points.len() as u32 - 1
                });
                if self.from[now[i] as usize] != old.from[i] {
                    self.merged.push([now[i], old.from[i]]);
                }
            }
            *corner = now[i];
            self.cut[now[i] as usize] |= old.cut[i];
        }
    }

    pub fn traced(&self, i: usize) -> Traced {
        Traced {
            point: self.points[i],
            from: self.from[i],
        }
    }

    fn add(&mut self, other: &Part) {
        let first = self.points.len() as u32;
        self.points.extend(&other.points);
        self.from.extend(&other.from);
        self.cut.extend(&other.cut);
        self.corners.extend(other.corners.iter().map(|c| first + c));
    }

    /// Fewer points for lines and dots: one stands for all in its cell. How far one can be from the one that stands for it.
    fn thin(&mut self, kind: usize, most: usize) -> f32 {
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &self.points {
            low = std::array::from_fn(|k| low[k].min(p.at[k]));
            high = std::array::from_fn(|k| high[k].max(p.at[k]));
        }
        let long = sub(high, low).into_iter().fold(0.0, f32::max);
        if self.corners.len() / kind <= most || long <= 0.0 {
            return 0.0;
        }
        // along a line that visits cells before their neighbors, at every size of cells at once
        let key = |p: &MeshPoint| morton(sub(p.at, low).map(|x| (x / long * 2097151.0) as u32));
        let mut order: Vec<(u64, u32)> = self.points.iter().map(key).zip(0..).collect();
        order.sort_unstable();
        // for how many points each size of cells starts a new one
        let mut starts = [0usize; 22];
        starts[0] = 1;
        let split = |a: u64, b: u64| 1 + (a ^ b).leading_zeros().saturating_sub(1) as usize / 3;
        let new = |a: u64, b: u64| if a == b { 22 } else { split(a, b) };
        order
            .windows(2)
            .map(|w| new(w[0].0, w[1].0))
            .filter(|level| *level < 22)
            .for_each(|level| starts[level] += 1);
        let mut many = 0;
        let level = starts.iter().take_while(|s| {
            many += *s;
            many <= most
        });
        let level = level.count().saturating_sub(1);
        let mut stands = vec![0u32; self.points.len()];
        let mut first = order[0];
        for (key, i) in &order {
            if *key != first.0 && new(first.0, *key) <= level {
                first = (*key, *i);
            }
            stands[*i as usize] = first.1;
        }
        let mut kept: Vec<Vec<u32>> = self
            .corners
            .chunks_exact(kind)
            .map(|c| {
                let mut c: Vec<u32> = c.iter().map(|c| stands[*c as usize]).collect();
                c.sort_unstable();
                c
            })
            .filter(|c| kind == 1 || c[0] != c[1])
            .collect();
        kept.sort_unstable();
        kept.dedup();
        self.corners = kept.concat();
        self.tidy();
        long / (1u64 << level) as f32 * 3f32.sqrt()
    }

    /// Fewer triangles, and how far the surface is from where it was.
    fn simplify(&mut self, most: usize) -> f32 {
        let many = self.corners.len() / 3;
        if many <= most {
            return 0.0;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&self.points);
        let points = VertexDataAdapter::new(bytes, size_of::<MeshPoint>(), 0).expect("whole points");
        let mut error = 0f32;
        let options = SimplifyOptions::ErrorAbsolute | SimplifyOptions::Prune;
        let mut left = if self.points.iter().any(|p| p.normal != NONE) {
            let normals: Vec<V3> = self.points.iter().map(|p| p.normal().unwrap_or_default()).collect();
            meshopt::simplify_with_attributes_and_locks(
                &self.corners,
                &points,
                bytemuck::cast_slice(&normals),
                &[0.5; 3],
                size_of::<V3>(),
                &vec![false; self.points.len()],
                3 * most,
                f32::MAX,
                options,
                Some(&mut error),
            )
        } else {
            meshopt::simplify(&self.corners, &points, 3 * most, f32::MAX, options, Some(&mut error))
        };
        if left.len() > 4 * most {
            // it is too many pieces to go by its sides: cells then
            left = meshopt::simplify_sloppy(&self.corners, &points, 3 * most, f32::MAX, Some(&mut error));
            let whole = meshopt::simplify_scale(&points);
            error = if left.is_empty() { whole } else { error * whole };
        }
        self.corners = left;
        self.tidy();
        error
    }
}

/// Three numbers of 21 bits, bit by bit in turns.
pub(crate) fn morton(at: [u32; 3]) -> u64 {
    let spread = |x: u32| {
        let mut x = u64::from(x) & 0x1f_ffff;
        for (by, mask) in [
            (32, 0x001f_0000_0000_ffff),
            (16, 0x001f_0000_ff00_00ff),
            (8, 0x100f_00f0_0f00_f00f),
            (4, 0x10c3_0c30_c30c_30c3),
            (2, 0x1249_2492_4924_9249u64),
        ] {
            x = (x | x << by) & mask;
        }
        x
    };
    spread(at[0]) << 2 | spread(at[1]) << 1 | spread(at[2])
}

impl Soup {
    /// The area of its triangles.
    pub fn area(&self) -> f64 {
        let part = &self.parts[0];
        let area = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| part.points[i as usize].at);
            let up = cross(sub(b, a), sub(c, a));
            f64::from(dot(up, up)).sqrt() / 2.0
        };
        part.corners.as_chunks::<3>().0.iter().map(area).sum()
    }

    /// Takes out the triangles that hang together in small pieces of their own, such as leaves, when there are many: each piece
    /// has at most so many.
    pub fn loose(&mut self, most: usize) -> Vec<Soup> {
        const MANY: usize = 64;
        let part = &mut self.parts[0];
        // by place, whatever the normals there
        let mut places = HashMap::with_capacity(part.points.len());
        let mut of: Vec<u32> = vec![];
        for p in &part.points {
            let [x, y, z, _] = p.bits();
            of.push(*places.entry([x, y, z]).or_insert(of.len() as u32));
        }
        fn first(of: &mut [u32], mut i: u32) -> u32 {
            while of[i as usize] != i {
                of[i as usize] = of[of[i as usize] as usize];
                i = of[i as usize];
            }
            i
        }
        let triangles = part.corners.as_chunks::<3>().0;
        for [a, b, c] in triangles {
            for other in [*b, *c] {
                let [p, q] = [first(&mut of, *a), first(&mut of, other)];
                of[p.max(q) as usize] = p.min(q);
            }
        }
        let mut pieces: HashMap<u32, Vec<[u32; 3]>> = HashMap::new();
        for t in triangles {
            pieces.entry(first(&mut of, t[0])).or_default().push(*t);
        }
        let mut small: Vec<_> = pieces.iter().filter(|(_, all)| all.len() <= most).collect();
        if small.len() < MANY {
            return vec![];
        }
        small.sort_unstable_by_key(|(first, _)| **first);
        let own = |all: &Vec<[u32; 3]>| {
            let mut soup = Soup::default();
            all.iter()
                .for_each(|t| soup.push(0, &t.map(|i| part.traced(i as usize))));
            soup.parts[0].tidy();
            soup
        };
        let loose = small.into_iter().map(|(_, all)| own(all)).collect();
        let kept = triangles.iter().filter(|t| pieces[&first(&mut of, t[0])].len() > most);
        part.corners = kept.flatten().copied().collect();
        part.tidy();
        loose
    }

    /// `i` says which kind: see [`KINDS`].
    pub fn push(&mut self, i: usize, points: &[Traced]) {
        for point in &points[..KINDS[i]] {
            let corner = self.parts[i].push(*point, false);
            self.parts[i].corners.push(corner);
        }
    }

    pub fn tidy(&mut self) {
        self.parts.iter_mut().for_each(Part::tidy);
    }

    pub fn add(&mut self, other: &Soup) {
        for (part, other) in self.parts.iter_mut().zip(&other.parts) {
            part.add(other);
        }
    }

    /// How many triangles, lines and dots.
    pub fn many(&self) -> usize {
        let each = self.parts.iter().zip(KINDS);
        each.map(|(part, kind)| part.corners.len() / kind).sum()
    }

    /// At most about so many are left. Gives how far it is from what it was.
    pub fn fewer(&mut self, most: usize) -> f32 {
        let many = self.many();
        if many <= most {
            return 0.0;
        }
        let mut error = 0f32;
        for (part, kind) in self.parts.iter_mut().zip(KINDS) {
            let own = part.corners.len() / kind;
            let most = (own * most / many).max(1);
            error = error.max(match kind {
                3 => part.simplify(most),
                _ => part.thin(kind, most),
            });
        }
        error
    }

    /// The same turned, sized and moved.
    pub fn placed(&self, place: impl Fn(V3) -> V3, turn: impl Fn(V3) -> V3, mirrored: bool) -> Soup {
        let mut new = self.clone();
        for part in &mut new.parts {
            for p in &mut part.points {
                *p = MeshPoint::new(place(p.at), p.normal().map(&turn));
            }
            // it was one thing, whose sides are its own
            part.cut.fill(false);
        }
        if mirrored {
            new.parts[0]
                .corners
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .for_each(|t| t.swap(1, 2));
        }
        new
    }

    pub fn bounds(&self) -> Option<[V3; 2]> {
        let all = self.parts.iter().flat_map(|part| &part.points);
        all.fold(None, |all, p| {
            let [low, high] = all.unwrap_or([p.at; 2]);
            Some([
                std::array::from_fn(|k| low[k].min(p.at[k])),
                std::array::from_fn(|k| high[k].max(p.at[k])),
            ])
        })
    }

    /// Along sides where the surface was cut: a hem of so much, a little below the surface, so that nothing shows through where
    /// what is drawn beside it is finer or coarser. Gives how many corners the hem has.
    pub fn hem(&mut self, wide: f32) -> u32 {
        let part = &mut self.parts[0];
        if wide <= 0.0 || !part.cut.contains(&true) {
            return 0;
        }
        // a place, whatever its normals
        let mut places = HashMap::with_capacity(part.points.len());
        let place: Vec<u32> = part
            .points
            .iter()
            .map(|p| {
                let [x, y, z, _] = p.bits();
                let next = places.len() as u32;
                *places.entry([x, y, z]).or_insert(next)
            })
            .collect();
        let mut sides: Vec<([u32; 2], [u32; 3])> = vec![];
        for [a, b, c] in part.corners.as_chunks::<3>().0 {
            for [a, b, c] in [[*a, *b, *c], [*b, *c, *a], [*c, *a, *b]] {
                if part.cut[a as usize] && part.cut[b as usize] {
                    let [p, q] = [a, b].map(|p| place[p as usize]);
                    sides.push(([p.min(q), p.max(q)], [a, b, c]));
                }
            }
        }
        sides.sort_unstable();
        let before = part.corners.len();
        for same in sides.chunk_by(|a, b| a.0 == b.0).filter(|same| same.len() == 1) {
            let [a, b, c] = same[0].1;
            let [p, q, r] = [a, b, c].map(|i| part.points[i as usize]);
            let along = sub(q.at, p.at);
            let up = cross(along, sub(r.at, p.at));
            let out = cross(along, up);
            let [up_long, out_long] = [up, out].map(|v| dot(v, v).sqrt());
            if !(up_long > 0.0 && out_long > 0.0) {
                continue;
            }
            // wider than that it would stick out above whatever small thing it is a part of, as a house in a town that is one patch
            let wide = wide.min(0.25 * dot(along, along).sqrt());
            // the other side can be off as much, along the surface and across it
            let off: V3 = std::array::from_fn(|k| wide * (1.1 * out[k] / out_long - 2.2 * up[k] / up_long));
            let flat = up.map(|x| x / up_long);
            // lit as the surface is
            let lit = |p: MeshPoint, at: V3| MeshPoint::new(at, p.normal().or(Some(flat)));
            let away = |p: MeshPoint| lit(p, std::array::from_fn(|k| p.at[k] + off[k]));
            let [a, b, c, d] = [lit(p, p.at), lit(q, q.at), away(p), away(q)].map(|point| {
                let from = NOWHERE;
                part.push(Traced { point, from }, false)
            });
            part.corners.extend([b, a, c, b, c, d]);
        }
        (part.corners.len() - before) as u32
    }
}
