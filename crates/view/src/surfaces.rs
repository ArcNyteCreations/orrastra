// SPDX-License-Identifier: GPL-3.0-or-later
//! Meshes of the shapes that the card can't draw as they are: rough ones at once, so a hand that drags sees something, and
//! finer ones after them. And levels of detail of the geometry that takes long to get ready.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_field::{Change, Gauge, Mesher, Shape, ShapeKind, Spot, Written, add, dot, sub, unit};
use orrastra_geometry::{Bench, Geometry};
use orrastra_jobs::Urgency;
use orrastra_levels::{Levels, Maker, MeshPoint};
use orrastra_scene::{Name, V3};
use orrastra_store::Lost;

use crate::Parts;
use crate::laid::Laid;
use crate::parts::{Bodies, Source, Stood};

/// How many cells of a mesh lie along the longest side of its shape, first and last.
const ROUGH: u32 = 32;
const FINE: u32 = 128;
/// As many for a shape with something in it that would fall through those.
const FINEST: u32 = 320;
/// A finer mesh has four times as many triangles or more. It isn't made when it would have more than this.
const MANY: usize = 2_000_000;
/// Of a shape without an end, at most so much is shown on each side of the middle, in meters.
pub(crate) const SHOWN: f64 = 50.0;
/// Faces that lean less than this against each other, as a cosine, look like one round surface.
const ROUND: f64 = 0.86;

/// So long new meshes are made before the picture is told: one by one, hundreds of them would mean hundreds of rounds.
pub(crate) const AT_ONCE: Duration = Duration::from_millis(100);

/// Geometry with more corners, or points without faces, than this is made ready beside the picture, which goes on with what was
/// there before.
const QUICK: u64 = 50_000;

/// All meshes that some [`Parts`] need. It never changes: the next one replaces it.
#[derive(Default)]
pub struct Surfaces {
    /// By where the shape lies in memory. Each keeps its shape, so no other one can come to lie there.
    all: HashMap<usize, Arc<Surface>>,
    /// The same of geometry. `None`: it can't be read.
    levels: HashMap<usize, (Source, Option<Arc<Levels>>)>,
    /// By node: what was last made ready here for it.
    last: HashMap<Name, Ready>,
    /// The same of what has some of its meshes, but not all.
    begun: HashMap<Name, Ready>,
    /// Smooth surfaces as the picture engine draws them in plain views.
    pub(crate) laid: Arc<Laid>,
    maker: Arc<Maker>,
    /// See [`Surfaces::exact`].
    is_exact: bool,
    /// Counts up, so another number means there are new ones.
    pub number: u64,
}

/// What a node made at some version of the scene, for a view that goes on with it while the next is on its way.
#[derive(Clone)]
pub(crate) struct Ready {
    pub bodies: Arc<Bodies>,
    /// That version.
    pub of: u64,
    /// Where the objects stood around that time.
    pub stood: Arc<HashMap<Name, Stood>>,
}

/// The mesh of one shape, and the shape itself, to know where it really is.
pub(crate) struct Surface {
    pub shape: Arc<Shape>,
    pub gauge: Arc<Gauge>,
    cells: u32,
    /// How many cells it gets in the end.
    most: u32,
    /// Meters.
    pub cell: f64,
    /// In meters.
    points: Vec<[f32; 3]>,
    pub levels: Arc<Levels>,
    /// It can't be shown.
    pub partly: bool,
    /// It has no mesh: the picture engine draws the shape from its own steps.
    pub bare: bool,
}

impl Surfaces {
    /// None yet, for someone else who shows some of the same geometry.
    pub(crate) fn anew(&self) -> Surfaces {
        Surfaces {
            maker: self.maker.clone(),
            ..Surfaces::default()
        }
    }

    /// The same for someone who measures: with no levels that were only moved, however urgent it is.
    pub fn exact(&self) -> Surfaces {
        let made = self.levels.iter().filter(|(_, (_, made))| !is_moved(made));
        Surfaces {
            all: self.all.clone(),
            laid: self.laid.clone(),
            levels: made.map(|(key, made)| (*key, made.clone())).collect(),
            is_exact: true,
            number: self.number + 1,
            ..self.anew()
        }
    }

    /// Whether [`Surfaces::keep`] has something to do.
    pub fn has_unkept(&self) -> bool {
        self.maker.has_unkept()
    }

    /// Writes what took long to get ready to the disk, for the next time. For when nothing has changed for a while.
    pub fn keep(&self, bench: &Bench) -> Result<()> {
        self.maker.keep(bench)
    }

    /// Whether something in `parts` is not ready yet, or could have a finer mesh.
    pub fn lack(&self, parts: &Parts, finer: bool) -> bool {
        let has = |need: &Source| match need {
            Source::Shape(shape) => self.get(shape).is_some_and(|made| !finer || made.cells == made.most),
            Source::Geometry(geometry) => match self.levels(need) {
                Some(made) => !finer || !is_moved(&made),
                None => !finer && !self.is_exact && self.maker.has_soon(geometry).is_some(),
            },
        };
        !parts.needs.iter().all(has)
    }

    /// Whether a smooth surface has no tiles yet for the picture engine. It takes longer than a mesh of it, so a hand doesn't wait for it.
    pub fn lacks_tiles(&self, parts: &Parts) -> bool {
        self.laid.lacks(shapes(parts))
    }

    /// The same meshes, and more of those tiles. For jobs only.
    pub fn with_tiles(&self, parts: &Parts, bench: &Bench) -> Result<Surfaces> {
        Ok(Surfaces {
            all: self.all.clone(),
            levels: self.levels.clone(),
            last: self.last.clone(),
            begun: self.begun.clone(),
            laid: Arc::new(self.laid.more(&shapes(parts).collect::<Vec<_>>(), bench)?),
            maker: self.maker.clone(),
            is_exact: self.is_exact,
            number: self.number + 1,
        })
    }

    /// These and more: what has no mesh gets a rough one, then each a finer one, as far as it gets in [`AT_ONCE`]. What `parts`
    /// don't need goes. For a job of the hand, geometry with the faces of the one before is that one's levels moved, until nothing
    /// is missing any more.
    pub fn more(&self, parts: &Parts, bench: &Bench) -> Result<Surfaces> {
        let began = Instant::now();
        // what is begun goes on, though a hand may be at another shape by now: with a new one in each round none would ever be done
        let waiting = parts.waiting().map(|(node, bodies)| {
            let old = self
                .begun
                .get(node)
                .filter(|old| old.bodies.needs().any(|n| self.has(&n)));
            let new = || Ready {
                bodies: bodies.clone(),
                of: parts.comes,
                stood: parts.stood.clone(),
            };
            (node.clone(), old.cloned().unwrap_or_else(new))
        });
        let waiting: Vec<(Name, Ready)> = waiting.collect();
        let is_new = parts.needs.iter().any(|need| !self.has(need));
        let (mut all, mut levels) = (HashMap::new(), HashMap::new());
        let begun = waiting.iter().flat_map(|(_, ready)| ready.bodies.needs());
        for need in parts.needs.iter().cloned().chain(begun) {
            match &need {
                Source::Shape(shape) => drop(self.get(shape).map(|made| all.insert(key(shape), made.clone()))),
                Source::Geometry(_) => drop(self.levels(&need).map(|made| levels.insert(need.key(), (need, made)))),
            }
        }
        let mut lacks: Vec<(&Name, &Ready, Vec<Source>)> = waiting
            .iter()
            .map(|(node, ready)| (node, ready, ready.bodies.needs().filter(|n| !self.has(n)).collect()))
            .collect();
        lacks.sort_by_key(|(.., lacks)| lacks.len()); // what is soon there doesn't wait for a node with hundreds
        let begun = lacks.into_iter().flat_map(|(.., lacks)| lacks);
        let mut made = 0;
        for need in begun.chain(parts.needs.iter().cloned()) {
            if made > 0 && began.elapsed() > AT_ONCE {
                break;
            }
            match &need {
                Source::Shape(shape) => {
                    let cells = match all.get(&key(shape)) {
                        None => ROUGH,
                        Some(made) if !is_new && made.cells < made.most => made.most.min(2 * made.cells),
                        Some(_) => continue,
                    };
                    all.insert(key(shape), Surface::new(shape, cells, bench)?);
                }
                Source::Geometry(geometry) => {
                    let new = match levels.get(&need.key()) {
                        None if !self.is_exact && bench.job.urgency() <= Urgency::Hand => {
                            self.read(self.maker.soon(bench, geometry), bench)?
                        }
                        None => self.make(geometry, bench)?,
                        Some((_, made)) if !is_new && is_moved(made) => self.make(geometry, bench)?,
                        Some(_) => continue,
                    };
                    levels.insert(need.key(), (need, new));
                }
            }
            made += 1;
        }
        let is_there = |need: Source| match &need {
            Source::Shape(shape) => all.contains_key(&key(shape)),
            Source::Geometry(_) => levels.contains_key(&need.key()),
        };
        let (last, begun) = waiting
            .into_iter()
            .partition(|(_, ready)| ready.bodies.needs().all(is_there));
        Ok(Surfaces {
            all,
            last,
            begun,
            levels,
            laid: self.laid.clone(),
            maker: self.maker.clone(),
            is_exact: self.is_exact,
            number: self.number + 1,
        })
    }

    /// Whether this has what is drawn of it, however rough.
    fn has(&self, need: &Source) -> bool {
        match need {
            Source::Shape(shape) => self.get(shape).is_some(),
            Source::Geometry(_) => self.levels(need).is_some(),
        }
    }

    /// Whether a geometry is ready so soon that a picture can wait for it.
    pub(crate) fn is_quick(&self, geometry: &Arc<Geometry>) -> bool {
        fn many(geometry: &Geometry) -> u64 {
            let things = geometry.things.iter().map(|thing| many(thing)).sum::<u64>();
            geometry.corners.many().max(geometry.points.many()) + things
        }
        self.maker.has(geometry).is_some() || many(geometry) <= QUICK
    }

    /// Whether what stands for a geometry has to be as if it had never moved.
    pub(crate) fn is_exact(&self) -> bool {
        self.is_exact
    }

    /// The levels of the frame before moved, when that is all there is to do. See [`Maker::at_once`].
    pub(crate) fn at_once(&self, geometry: &Arc<Geometry>, bench: &Bench) -> Result<Option<Arc<Levels>>> {
        match self.is_exact {
            true => Ok(None),
            false => self.maker.at_once(bench, geometry),
        }
    }

    /// Fails when it is to stop, and when something is lost that can be made again. `None`: it can't be read.
    pub(crate) fn make(&self, geometry: &Arc<Geometry>, bench: &Bench) -> Result<Option<Arc<Levels>>> {
        self.read(self.maker.make(bench, geometry), bench)
    }

    fn read(&self, made: Result<Arc<Levels>>, bench: &Bench) -> Result<Option<Arc<Levels>>> {
        match made {
            Ok(made) => Ok(Some(made)),
            Err(e) if e.chain().any(|e| e.is::<Lost>()) => Err(e),
            Err(_) => bench.job.check().map(|()| None),
        }
    }

    /// The levels of a geometry that was made ready here. `Some(None)`: it can't be read.
    pub(crate) fn levels(&self, of: &Source) -> Option<Option<Arc<Levels>>> {
        let (from, made) = self.levels.get(&of.key())?;
        let is_lost = made.as_ref().is_some_and(|made| made.is_lost());
        (from.same(of) && !is_lost).then(|| made.clone())
    }

    /// What was last made ready for a node, if that was not there yet at this number.
    pub(crate) fn since(&self, number: u64, node: &Name) -> Option<&Ready> {
        self.last.get(node).filter(|_| self.number > number)
    }

    pub(crate) fn get(&self, shape: &Arc<Shape>) -> Option<&Arc<Surface>> {
        self.all.get(&key(shape)).filter(|made| Arc::ptr_eq(&made.shape, shape))
    }
}

/// The shapes that the `Viewer` needs a mesh of: every smooth surface is in one of them.
fn shapes(parts: &Parts) -> impl Iterator<Item = &Arc<Shape>> {
    parts.needs.iter().filter_map(|need| match need {
        Source::Shape(shape) => Some(shape),
        Source::Geometry(_) => None,
    })
}

/// See [`Levels::moved`].
fn is_moved(made: &Option<Arc<Levels>>) -> bool {
    made.as_ref().is_some_and(|made| made.moved)
}

fn key(shape: &Arc<Shape>) -> usize {
    Arc::as_ptr(shape).addr()
}

impl Surface {
    /// Fails only when it is to stop.
    fn new(shape: &Arc<Shape>, cells: u32, bench: &Bench) -> Result<Arc<Surface>> {
        let made = Surface::made(shape, cells, bench).or_else(|_| {
            bench.job.check()?;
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
            points: vec![],
            levels: Arc::default(),
            partly: false,
            bare: false,
        }
    }

    /// For a view that only the picture engine draws. None for what it has no steps for, or not such that a ray is quick in them.
    pub(crate) fn bare(shape: &Arc<Shape>) -> Option<Arc<Surface>> {
        let made = Surface::nothing(shape, ROUGH);
        let (all, left) = Written::all(&made.gauge);
        if made.gauge.is_endless() || !left.is_empty() || all.iter().any(|(written, _)| written.is_slow()) {
            return None;
        }
        let ends = made.gauge.tight();
        let points = match made.gauge.is_empty() {
            true => vec![],
            false => (0..8)
                .map(|i| std::array::from_fn(|k| ends[i >> k & 1][k] as f32))
                .collect(),
        };
        Some(Arc::new(Surface {
            points,
            bare: true,
            ..made
        }))
    }

    fn made(shape: &Arc<Shape>, cells: u32, bench: &Bench) -> Result<Surface> {
        let mut made = Surface::nothing(shape, cells);
        let gauge = made.gauge.clone();
        let [low, high] = gauge.whole();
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
        let pieces = bench.job.share(mesher.pieces(), move |i| {
            let mut probe = of.probe();
            let piece = mesher.piece(i, &mut probe);
            probe.check()?;
            Ok(piece)
        })?;
        let meshed = mesher.join(pieces, true);
        made.cell = mesher.cell();
        let mut points: Vec<[[f32; 3]; 2]> = vec![];
        // a point on an edge is there once for each side of it
        let mut around: Vec<(u32, u32)> = vec![];
        for (face, corners) in meshed.faces.iter().enumerate() {
            around.extend((0..).zip(corners).map(|(k, point)| (*point, (4 * face + k) as u32)));
        }
        around.sort_unstable();
        let mut own = vec![0; around.len()];
        for all in around.chunk_by(|a, b| a.0 == b.0) {
            let at = meshed.place[all[0].0 as usize].map(|x| x as f32);
            let first = points.len();
            for (_, corner) in all {
                let facing = meshed.facing[*corner as usize / 4];
                let beside = all.iter().map(|(_, other)| meshed.facing[*other as usize / 4]);
                let normal = beside.filter(|other| dot(*other, facing) > ROUND).fold([0.0; 3], add);
                let point = [at, unit(normal).map(|x| x as f32)];
                let known = points[first..].iter().position(|known| *known == point);
                own[*corner as usize] = (first + known.unwrap_or(points.len() - first)) as u32;
                if known.is_none() {
                    points.push(point);
                }
            }
        }
        let corner = |(face, k): (u32, u8)| own[4 * face as usize + usize::from(k)];
        let triangles: Vec<[u32; 3]> = meshed.triangles().into_iter().map(|t| t.map(corner)).collect();
        if triangles.len() > MANY / 4 {
            made.most = made.cells;
        }
        let lit: Vec<_> = points
            .iter()
            .map(|[at, normal]| MeshPoint::new(*at, Some(*normal)))
            .collect();
        made.levels = Arc::new(Maker::of_mesh(bench, &lit, &triangles)?);
        made.points = points.into_iter().map(|[at, _]| at).collect();
        Ok(made)
    }

    /// The box around it when it stands there. None when there is nothing of it.
    pub fn bounds(&self, spot: &Spot) -> Option<[V3; 2]> {
        let all = self.points.iter().map(|at| spot.outside(at.map(f64::from)));
        all.fold(None, |all, p| {
            let [low, high] = all.unwrap_or([p, p]);
            Some([
                std::array::from_fn(|k| low[k].min(p[k])),
                std::array::from_fn(|k| high[k].max(p[k])),
            ])
        })
    }
}

/// The size of the smallest thing that a step in it makes: a wall, a bar, a hole.
fn thinnest(shape: &Shape, seen: &mut HashSet<*const Shape>) -> f64 {
    let own = match &shape.kind {
        ShapeKind::Lattice { thickness, .. } => *thickness,
        ShapeKind::Thread(thread) => 0.5 * thread.pitch.abs(),
        ShapeKind::Pulled(pulled) if pulled.wall > 0.0 => pulled.wall,
        ShapeKind::Pulled(pulled) => 2.0 * pulled.half[0].min(pulled.half[1]).min(pulled.tall),
        ShapeKind::Torus { size, .. } => 2.0 * size[1],
        ShapeKind::Loft(loft) => {
            let all = loft.sections.iter().flat_map(|s| s.half);
            2.0 * all.fold(f64::INFINITY, f64::min)
        }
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
