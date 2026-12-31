// SPDX-License-Identifier: GPL-3.0-or-later
//! Meshes of the shapes that the card can't draw as they are: rough ones at once, so a hand that drags sees something, and
//! finer ones after them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_field::{Change, Gauge, Mesher, Shape, ShapeKind, Spot, add, dot, scale, sub, unit};
use orrastra_jobs::Job;

use crate::Parts;
use crate::body::Body;
use crate::mesh::{Mesh, MeshPoint};
use crate::parts::MM;

/// How many cells of a mesh lie along the longest side of its shape, first and last.
const ROUGH: u32 = 32;
const FINE: u32 = 128;
/// As many for a shape with something in it that would fall through those.
const FINEST: u32 = 320;
/// A finer mesh has four times as many triangles or more. It isn't made when it would have more than this.
const MANY: usize = 2_000_000;
/// Of a shape without an end, at most so much is shown on each side of the middle, in meters.
const SHOWN: f64 = 50.0;
/// Faces that lean less than this against each other, as a cosine, look like one round surface.
const ROUND: f64 = 0.86;

/// So long new meshes are made before the picture is told: one by one, hundreds of them would mean hundreds of rounds.
const AT_ONCE: Duration = Duration::from_millis(100);

/// All meshes that some [`Parts`] need. It never changes: the next one replaces it.
#[derive(Default)]
pub struct Surfaces {
    /// By where the shape lies in memory. Each keeps its shape, so no other one can come to lie there.
    all: HashMap<usize, Arc<Surface>>,
    /// Counts up, so another number means there are new ones.
    pub number: u64,
}

/// The mesh of one shape, and the shape itself, to know where it really is.
pub(crate) struct Surface {
    shape: Arc<Shape>,
    pub gauge: Arc<Gauge>,
    cells: u32,
    /// How many cells it gets in the end.
    most: u32,
    /// Meters.
    pub cell: f64,
    middle: [f64; 3],
    /// Each with where it is from the middle, in meters, and which way the surface faces.
    points: Vec<[[f32; 3]; 2]>,
    triangles: Vec<[u32; 3]>,
    /// It can't be shown.
    pub partly: bool,
}

impl Surfaces {
    /// Whether something in `parts` has no mesh yet, or could have a finer one.
    pub fn lack(&self, parts: &Parts, finer: bool) -> bool {
        let has = |shape| self.get(shape).is_some_and(|made| !finer || made.cells == made.most);
        !parts.surfaces.iter().all(has)
    }

    /// These and more: what has no mesh gets a rough one, then each a finer one, as far as it gets in [`AT_ONCE`]. What `parts`
    /// don't need goes.
    pub fn more(&self, parts: &Parts, job: &Arc<Job>) -> Result<Surfaces> {
        let began = Instant::now();
        let shapes = parts.surfaces.iter();
        let known = shapes.filter_map(|shape| Some((key(shape), self.get(shape)?.clone())));
        let mut all: HashMap<_, Arc<Surface>> = known.collect();
        let is_new = parts.surfaces.iter().any(|shape| !all.contains_key(&key(shape)));
        for shape in parts.surfaces.iter() {
            let cells = match all.get(&key(shape)) {
                None => ROUGH,
                Some(made) if !is_new && made.cells < made.most => made.most.min(2 * made.cells),
                Some(_) => continue,
            };
            all.insert(key(shape), Surface::new(shape, cells, job)?);
            if began.elapsed() > AT_ONCE {
                break;
            }
        }
        let number = self.number + 1;
        Ok(Surfaces { all, number })
    }

    pub(crate) fn get(&self, shape: &Arc<Shape>) -> Option<&Arc<Surface>> {
        self.all.get(&key(shape)).filter(|made| Arc::ptr_eq(&made.shape, shape))
    }
}

fn key(shape: &Arc<Shape>) -> usize {
    Arc::as_ptr(shape).addr()
}

impl Surface {
    /// Fails only when it is to stop.
    fn new(shape: &Arc<Shape>, cells: u32, job: &Arc<Job>) -> Result<Arc<Surface>> {
        let made = Surface::made(shape, cells, job).or_else(|_| {
            job.check()?;
            Ok::<_, anyhow::Error>(Surface {
                partly: true,
                ..Surface::nothing(shape, cells)
            })
        })?;
        Ok(Arc::new(made))
    }

    fn nothing(shape: &Arc<Shape>, cells: u32) -> Surface {
        Surface {
            shape: shape.clone(),
            gauge: Arc::new(Gauge::new(shape)),
            cells,
            most: cells,
            cell: 0.0,
            middle: [0.0; 3],
            points: vec![],
            triangles: vec![],
            partly: false,
        }
    }

    fn made(shape: &Arc<Shape>, cells: u32, job: &Arc<Job>) -> Result<Surface> {
        let mut made = Surface::nothing(shape, cells);
        let gauge = made.gauge.clone();
        let [low, high] = gauge.bounds();
        if (0..3).any(|k| high[k] < low[k]) {
            return Ok(made);
        }
        let thin = thinnest(shape, &mut HashSet::new());
        let most = match gauge.is_endless() {
            true => SHOWN.min(0.25 * f64::from(FINE) * thin),
            false => f64::INFINITY,
        };
        let [low, high] = [low.map(|x| x.max(-most)), high.map(|x| x.min(most))];
        let long = sub(high, low).into_iter().fold(0.0, f64::max);
        made.most = ((2.0 * long / thin).min(f64::from(FINEST)) as u32).max(FINE);
        made.cells = cells.min(made.most);
        // away from round numbers, where flat sides like to be
        let off = 0.37 * long / f64::from(made.cells);
        let mesher = Mesher::new([low.map(|x| x - 2.0 * off), high.map(|x| x + 2.5 * off)], made.cells)?;
        let of = gauge.clone();
        let pieces = job.share(mesher.pieces(), move |i| {
            let mut probe = of.probe();
            let piece = mesher.piece(i, &mut probe);
            probe.check()?;
            Ok(piece)
        })?;
        let meshed = mesher.join(pieces, true);
        made.cell = mesher.cell();
        made.middle = scale(add(low, high), 0.5);
        // a point on an edge is there once for each side of it
        let mut around: Vec<(u32, u32)> = vec![];
        for (face, corners) in meshed.faces.iter().enumerate() {
            around.extend((0..).zip(corners).map(|(k, point)| (*point, (4 * face + k) as u32)));
        }
        around.sort_unstable();
        let mut own = vec![0; around.len()];
        for all in around.chunk_by(|a, b| a.0 == b.0) {
            let at = sub(meshed.place[all[0].0 as usize], made.middle).map(|x| x as f32);
            let first = made.points.len();
            for (_, corner) in all {
                let facing = meshed.facing[*corner as usize / 4];
                let beside = all.iter().map(|(_, other)| meshed.facing[*other as usize / 4]);
                let normal = beside.filter(|other| dot(*other, facing) > ROUND).fold([0.0; 3], add);
                let point = [at, unit(normal).map(|x| x as f32)];
                let known = made.points[first..].iter().position(|known| *known == point);
                own[*corner as usize] = (first + known.unwrap_or(made.points.len() - first)) as u32;
                if known.is_none() {
                    made.points.push(point);
                }
            }
        }
        let corner = |(face, k): (u32, u8)| own[4 * face as usize + usize::from(k)];
        made.triangles = meshed.triangles().into_iter().map(|t| t.map(corner)).collect();
        if made.triangles.len() > MANY / 4 {
            made.most = made.cells;
        }
        Ok(made)
    }

    /// What is drawn when it stands there, and where its middle is then.
    pub fn body(&self, spot: &Spot) -> Option<(Body, [f64; 3])> {
        let size = spot.size * MM;
        let points = self.points.iter().map(|[at, normal]| {
            let at = scale(spot.turn(at.map(f64::from)), size);
            let normal = spot.turn(normal.map(f64::from));
            MeshPoint::new(at.map(|x| x as f32), Some(normal.map(|x| x as f32)))
        });
        let body = Body::mesh(Mesh::new(points.collect(), self.triangles.clone()))?;
        Some((body, spot.outside(self.middle)))
    }
}

/// The size of the smallest thing that a step in it makes: a wall, a bar, a hole.
fn thinnest(shape: &Shape, seen: &mut HashSet<*const Shape>) -> f64 {
    let own = match &shape.kind {
        ShapeKind::Lattice { thickness, .. } => *thickness,
        ShapeKind::Pulled(pulled) if pulled.wall > 0.0 => pulled.wall,
        ShapeKind::Pulled(pulled) => 2.0 * pulled.half[0].min(pulled.half[1]).min(pulled.tall),
        ShapeKind::Torus { size, .. } => 2.0 * size[1],
        ShapeKind::Changed {
            change: Change::Shell(thick),
            ..
        } => *thick,
        _ => f64::INFINITY,
    };
    let own = if own > 0.0 { own } else { f64::INFINITY };
    let from = shape.from();
    from.into_iter().fold(own, |thin, from| {
        if seen.insert(Arc::as_ptr(from)) {
            thin.min(thinnest(from, seen))
        } else {
            thin
        }
    })
}
