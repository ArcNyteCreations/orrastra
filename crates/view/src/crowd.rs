// SPDX-License-Identifier: GPL-3.0-or-later
//! From geometry to what is drawn: its faces, curves and points, and all its copies without making them real.

use std::sync::Arc;

use anyhow::{Context, Result};
use orrastra_field::{Tree, V3};
use orrastra_geometry::copies::{Copy, DEEPEST, LOST, both, for_normals, turned, volume};
use orrastra_geometry::{ColumnKind, Geometry, Rows};
use orrastra_scene::{Matrix, lengths};

use crate::mesh::{Mesh, MeshKind, MeshPoint, Ray, nearest};

const MM: f64 = 1000.0;
/// So many dots, and so many copies, are drawn of one geometry. Of more, some are left out evenly: they would fill the card
/// and can't be told apart anyway.
/// Making four million copies ready takes about 1 GB, which no budget counts yet (piece 21).
const MOST: u64 = 1 << 22;

/// The places where a body is drawn over and over, all at once.
pub struct Crowd {
    /// In the shape's space, in meters.
    pub middle: [f64; 3],
    /// Around the middle, in millimeters.
    pub low: V3,
    pub high: V3,
    /// How each is turned and sized, by rows, and at the end of each row where it stands from the middle, in millimeters.
    pub spots: Vec<[[f32; 4]; 3]>,
    pub(crate) tree: Tree,
}

/// One copy: its place in meters.
#[derive(Clone, Copy)]
struct Spot {
    at: [f64; 3],
    turn: [V3; 3],
}

impl Spot {
    fn new(copy: &Copy) -> Spot {
        Spot {
            at: copy.place,
            turn: copy.turn.map(|row| row.map(|x| x as f32)),
        }
    }

    fn copy(&self) -> Copy {
        Copy {
            thing: None,
            place: self.at,
            turn: self.turn.map(|row| row.map(f64::from)),
        }
    }

    /// Made flat, so there is nothing to see, as with an object.
    fn is_flat(&self) -> bool {
        let turn = self.copy().turn;
        // as 32 bits have it, something flat and turned is a little thick
        volume(&turn).abs() <= (1e-6 * lengths(&turn).iter().product::<f64>()).max(1e-60)
    }

    /// This one inside another.
    fn inside(&self, outer: &Spot) -> Spot {
        let (own, outer) = (self.copy(), outer.copy());
        Spot::new(&Copy {
            place: moved(&outer, own.place),
            turn: both(&outer.turn, &own.turn),
            thing: None,
        })
    }
}

fn moved(copy: &Copy, p: [f64; 3]) -> [f64; 3] {
    let p = turned(&copy.turn, p);
    std::array::from_fn(|i| copy.place[i] + p[i])
}

/// What one level of a geometry looks like, without its copies.
pub struct Look {
    /// Around `middle`, in millimeters.
    pub meshes: Vec<Mesh>,
    /// In meters.
    pub middle: [f64; 3],
    /// Where it stands. Once, as it is, when there is none.
    pub crowd: Option<Crowd>,
}

#[derive(Default)]
pub struct Looks {
    pub all: Vec<Look>,
    /// Something had to be left out.
    pub partly: bool,
    /// What only stands for something that is lost: what that was called, and where the first one is, in meters.
    pub lost: Vec<(Arc<str>, [f64; 3])>,
}

/// All of it. `stop` is asked now and then.
pub fn looks(geometry: &Geometry, stop: &dyn Fn() -> Result<()>) -> Result<Looks> {
    let mut made = Looks::default();
    level(geometry, None, DEEPEST, &mut made, stop)?;
    Ok(made)
}

fn level(
    geometry: &Geometry,
    outer: Option<&[Spot]>,
    deep: usize,
    made: &mut Looks,
    stop: &dyn Fn() -> Result<()>,
) -> Result<()> {
    let (meshes, middle) = own(geometry, &mut made.partly, stop)?;
    if let Some(name) = geometry.whole.get(LOST).filter(|c| c.kind == ColumnKind::Text) {
        let at = outer.map_or(middle, |spots| moved(&spots[0].copy(), middle));
        made.lost.extend(name.all_texts()?.into_iter().map(|name| (name, at)));
    }
    if !meshes.is_empty() {
        let crowd = outer
            .map(|spots| Crowd::new(spots, &meshes, middle, stop))
            .transpose()?;
        made.all.push(Look { meshes, middle, crowd });
    }
    if !geometry.may_have_copies() || deep == 0 {
        made.partly |= deep == 0;
        return Ok(());
    }
    let times = outer.map_or(1, <[Spot]>::len) as u64;
    let every = (geometry.points.many().saturating_mul(times)).div_ceil(MOST).max(1);
    made.partly |= every > 1;
    let mut spots: Vec<Vec<Spot>> = vec![vec![]; geometry.things.len()];
    let mut row = 0;
    for i in 0..geometry.points.cuts.blocks() {
        stop()?;
        for copy in geometry.copies_in(i)? {
            if let Some(thing) = copy.thing {
                let spot = Spot::new(&copy);
                match outer {
                    None if row % every == 0 => spots[thing].push(spot),
                    None => {}
                    Some(outer) => {
                        let first = (every - row * times % every) % every;
                        let some = outer.iter().skip(first as usize).step_by(every as usize);
                        spots[thing].extend(some.map(|outer| spot.inside(outer)));
                    }
                }
            }
            row += 1;
        }
    }
    for (thing, mut spots) in geometry.things.iter().zip(spots) {
        spots.retain(|spot| !spot.is_flat());
        if !spots.is_empty() {
            level(thing, Some(&spots), deep - 1, made, stop)?;
        }
    }
    Ok(())
}

/// The faces, curves and points of a geometry itself, around their middle.
fn own(geometry: &Geometry, partly: &mut bool, stop: &dyn Fn() -> Result<()>) -> Result<(Vec<Mesh>, [f64; 3])> {
    let mut used = vec![];
    let (mut points, mut triangles, mut lines) = (vec![], vec![], vec![]);
    let mut middle = Middle::default();
    if geometry.corners.many() > 0 {
        used = vec![false; geometry.points.many() as usize];
        let held = geometry.held_now()?;
        let right = held.start.is_sorted()
            && held.start.last() == Some(&held.point.len())
            && held.point.iter().all(|p| *p < used.len());
        right
            .then_some(())
            .context("a face goes through a point that isn't there")?;
        held.point.iter().for_each(|p| used[*p] = true);
        middle = Middle::of(held.point.iter().map(|p| held.place[*p]));
        // one for each point, or for each corner when these have normals of their own
        let normals = |rows: &Rows| {
            let normal = rows.get("N").filter(|n| n.kind == ColumnKind::Real(3));
            normal.map(|n| n.all::<f32>()).transpose()
        };
        let by_corner = normals(&geometry.corners)?;
        let by_point = if by_corner.is_none() {
            normals(&geometry.points)?
        } else {
            None
        };
        let normal = |all: &Option<Vec<f32>>, row: usize| {
            let n = all.as_ref().map(|all| all.as_chunks::<3>().0[row]);
            n.filter(|n| n.iter().any(|x| *x != 0.0))
        };
        points = match &by_corner {
            Some(_) => {
                let one = |(i, p): (usize, &usize)| MeshPoint::new(middle.own(held.place[*p]), normal(&by_corner, i));
                held.point.iter().enumerate().map(one).collect()
            }
            None => {
                let one = |(i, p): (usize, &[f64; 3])| MeshPoint::new(middle.own(*p), normal(&by_point, i));
                held.place.iter().enumerate().map(one).collect()
            }
        };
        let end = |corner: usize| if by_corner.is_some() { corner } else { held.point[corner] } as u32;
        for i in 0..held.faces() {
            if i % 65536 == 0 {
                stop()?;
            }
            let face = held.face(i);
            if held.closed[i] && face.len() > 2 {
                held.triangles(i, &mut |t| triangles.push(t.map(end)));
            } else {
                let sides = face.len() - usize::from(!face.is_empty());
                lines.extend((0..sides).flat_map(|k| [face.start + k, face.start + k + 1]).map(end));
                // a curve of one point is a point
                if sides == 0 && !face.is_empty() {
                    used[held.point[face.start]] = false;
                }
            }
        }
    }
    let copies = geometry.may_have_copies();
    let mut dots = vec![];
    let loose = geometry.points.many() - used.iter().filter(|used| **used).count() as u64;
    let every = loose.div_ceil(MOST).max(1);
    *partly |= every > 1;
    let (mut row, mut seen) = (0, 0u64);
    let blocks = if loose > 0 { geometry.points.cuts.blocks() } else { 0 };
    for i in 0..blocks {
        stop()?;
        let mut take = |at: [f64; 3], alone: bool| {
            if alone && !used.get(row).is_some_and(|used| *used) {
                if seen.is_multiple_of(every) {
                    dots.push(at);
                }
                seen += 1;
            }
            row += 1;
        };
        if copies {
            let all = geometry.copies_in(i)?;
            all.iter().for_each(|copy| take(copy.place, copy.thing.is_none()));
        } else {
            let place = geometry.points.get("P").context("points without a place")?;
            place.block(i, |rows: &[f32]| {
                let rows = rows.as_chunks::<3>().0.iter();
                rows.for_each(|p| take(p.map(f64::from), true));
            })?;
        }
    }
    if points.is_empty() {
        middle = Middle::of(dots.iter().copied());
    }
    let mut meshes = vec![];
    if !lines.is_empty() {
        meshes.push(Mesh::of(points.clone(), lines, MeshKind::Lines));
    }
    if !triangles.is_empty() {
        meshes.push(Mesh::new(points, triangles));
    }
    if !dots.is_empty() {
        let points: Vec<_> = dots.iter().map(|p| MeshPoint::new(middle.own(*p), None)).collect();
        let corners = (0..points.len() as u32).collect();
        meshes.push(Mesh::of(points, corners, MeshKind::Dots));
    }
    Ok((meshes, middle.0))
}

/// The middle of a box around places.
#[derive(Clone, Copy, Default)]
struct Middle([f64; 3]);

impl Middle {
    fn of(places: impl Iterator<Item = [f64; 3]>) -> Middle {
        let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
        for p in places {
            low = std::array::from_fn(|i| low[i].min(p[i]));
            high = std::array::from_fn(|i| high[i].max(p[i]));
        }
        if low[0] > high[0] {
            return Middle::default();
        }
        Middle(std::array::from_fn(|i| (low[i] + high[i]) / 2.0))
    }

    /// From here, in millimeters.
    fn own(&self, p: [f64; 3]) -> V3 {
        std::array::from_fn(|i| ((p[i] - self.0[i]) * MM) as f32)
    }
}

impl Crowd {
    /// `around` is the middle of the meshes in their own space, in meters.
    fn new(spots: &[Spot], meshes: &[Mesh], around: [f64; 3], stop: &dyn Fn() -> Result<()>) -> Result<Crowd> {
        let places: Vec<[f64; 3]> = spots.iter().map(|spot| moved(&spot.copy(), around)).collect();
        let middle = Middle::of(places.iter().copied());
        stop()?;
        let mut low = [f32::MAX; 3];
        let mut high = [f32::MIN; 3];
        for (a, b) in meshes.iter().filter_map(Mesh::bounds) {
            low = std::array::from_fn(|i| low[i].min(a[i]));
            high = std::array::from_fn(|i| high[i].max(b[i]));
        }
        let half: V3 = std::array::from_fn(|i| (high[i] - low[i]) / 2.0);
        let off: V3 = std::array::from_fn(|i| (high[i] + low[i]) / 2.0);
        let rows = spots.iter().zip(&places).map(|(spot, place)| {
            let at = middle.own(*place);
            std::array::from_fn(|k| [spot.turn[k][0], spot.turn[k][1], spot.turn[k][2], at[k]])
        });
        let rows: Vec<[[f32; 4]; 3]> = rows.collect();
        let boxes = rows.iter().map(|rows| {
            let ends = rows.map(|[x, y, z, at]| {
                let at = at + x * off[0] + y * off[1] + z * off[2];
                let reach = x.abs() * half[0] + y.abs() * half[1] + z.abs() * half[2];
                [at - reach, at + reach]
            });
            [ends.map(|e| e[0]), ends.map(|e| e[1])]
        });
        let boxes: Vec<[V3; 2]> = boxes.collect();
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for [a, b] in &boxes {
            low = std::array::from_fn(|i| low[i].min(a[i]));
            high = std::array::from_fn(|i| high[i].max(b[i]));
        }
        Ok(Crowd {
            middle: middle.0,
            low,
            high,
            spots: rows,
            tree: Tree::new(&boxes, stop)?,
        })
    }

    /// How one of them stands in the shape's space, in meters, when their middle is at `at`.
    pub(crate) fn place(&self, i: u32, at: [f64; 3]) -> Matrix {
        let rows = self.spots[i as usize].map(|row| row.map(f64::from));
        Matrix {
            turn: rows.map(|[x, y, z, _]| [x, y, z]),
            at: std::array::from_fn(|k| at[k] + rows[k][3] / MM),
        }
    }

    /// Where a ray meets the first of them, in millimeters. `each` says where one meets the body itself, in its own space.
    pub(crate) fn hit(&self, ray: Ray, each: impl Fn(Ray) -> Option<f32>) -> Option<f32> {
        nearest(&self.tree, ray, |i| {
            let rows = self.spots[i as usize].map(|row| row.map(f64::from));
            // the way back, by rows
            let turn = rows.map(|[x, y, z, _]| [x, y, z]);
            let away = for_normals(&turn);
            let back = |v: [f64; 3]| -> [f64; 3] { std::array::from_fn(|k| (0..3).map(|r| away[r][k] * v[r]).sum()) };
            let from = back(std::array::from_fn(|k| f64::from(ray.from[k]) - rows[k][3]));
            let way = back(ray.way.map(f64::from));
            let long = way.iter().map(|x| x * x).sum::<f64>().sqrt();
            let own = Ray {
                from: from.map(|x| x as f32),
                way: way.map(|x| (x / long) as f32),
                near: ray.near * long as f32,
                grow: ray.grow,
            };
            each(own).map(|far| (f64::from(far) / long) as f32)
        })
    }
}
