// SPDX-License-Identifier: GPL-3.0-or-later
//! Smooth surfaces for a plain view: how far off they are, worked out into tiles that a card gets through several times as quickly as through
//! their own steps. A render, and a view that follows light, take the steps. And shapes with more steps than a card gets through at all:
//! those are tiles everywhere.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use orrastra_field::{Change, Gauge, Shape, ShapeKind, Tile, Tiles, Within, Written};
use orrastra_geometry::Bench;

use crate::moved::shapes::{Bent, CELLS, HALF, I3, Moving, alone, every, near, place};
use crate::surfaces::AT_ONCE;

/// About so many tiles lie along a surface. With these a ball of 1 m is off by less than 0.05 mm, a tenth of what a pixel sees of it when it
/// fills a screen of 3840 x 2160.
const TILES: f64 = 4_000.0;
/// So many at least, when there are many surfaces.
const FEWEST: f64 = 500.0;
/// So many at most lie along its longest side.
const ALONG: f64 = 96.0;
/// So many tiles all surfaces of a scene together get, as long as each has its [`FEWEST`]. They take 1 KB each on the card.
const ALL: f64 = 250_000.0;

/// By where it lies, each with what came of it. It is held so that no other can lie there.
type Known<T> = HashMap<usize, (Arc<Shape>, T)>;

/// Shapes as tiles. It never changes: the next one replaces it.
#[derive(Clone, Default)]
pub(crate) struct Laid {
    /// Smooth surfaces with tiles over them, and shapes that are too much for a card, which are tiles alone.
    shapes: Known<Arc<Shape>>,
    /// The smooth surfaces take their own steps.
    is_exact: bool,
    /// Shapes of which all that they need is there, and what that is.
    done: Known<Vec<Arc<Shape>>>,
}

/// Something has no tiles yet.
#[derive(Debug)]
pub(crate) struct NotLaid;

impl std::error::Error for NotLaid {}

impl std::fmt::Display for NotLaid {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("A shape is not ready for this view yet")
    }
}

impl Laid {
    /// For light, which follows what is exact: these, which are too much for a card, are tiles, and nothing else is.
    pub fn exact(too_much: &[Arc<Shape>], bench: &Bench) -> Result<Laid> {
        let all = too_much
            .iter()
            .map(|shape| Ok((key(shape), (shape.clone(), in_tiles(shape, bench)?))));
        Ok(Laid {
            shapes: all.collect::<Result<_>>()?,
            is_exact: true,
            ..Laid::default()
        })
    }

    /// Whether these are there.
    pub fn has(&self, shapes: &[Arc<Shape>]) -> bool {
        shapes.iter().all(|shape| self.shapes.contains_key(&key(shape)))
    }

    /// Whether one of these shapes isn't there, or a smooth surface in it. Quick.
    pub fn lacks<'a>(&self, mut shapes: impl Iterator<Item = &'a Arc<Shape>>) -> bool {
        shapes.any(|shape| !self.done.contains_key(&key(shape)))
    }

    /// With these shapes where they are too much for a card, and else with the smooth surfaces in them, as far as it gets in [`AT_ONCE`]. All
    /// others go.
    pub fn more(&self, shapes: &[&Arc<Shape>], bench: &Bench) -> Result<Laid> {
        let began = Instant::now();
        let (mut next, mut seen) = (Laid::default(), HashSet::new());
        let all = shapes.iter().map(|shape| match self.done.get(&key(shape)) {
            Some((_, parts)) => parts.clone(),
            None if is_too_much(&Gauge::new(shape)) => vec![Arc::clone(shape)],
            None => smooth(shape, &mut HashSet::new()),
        });
        let all: Vec<_> = all.collect();
        for part in all.iter().flatten().filter(|part| seen.insert(key(part))) {
            if let Some(known) = self.shapes.get(&key(part)) {
                next.shapes.insert(key(part), known.clone());
            }
        }
        let tiles = (ALL / seen.len().max(1) as f64).clamp(FEWEST, TILES);
        for (shape, parts) in shapes.iter().zip(all) {
            for part in &parts {
                if next.shapes.contains_key(&key(part)) {
                    continue;
                }
                if began.elapsed() > AT_ONCE {
                    return Ok(next);
                }
                let made = match part.kind {
                    ShapeKind::Surface(_) if !is_too_much(&Gauge::new(part)) => {
                        laid(part, tiles, bench)?.unwrap_or_else(|| part.clone())
                    }
                    _ => in_tiles(part, bench)?,
                };
                next.shapes.insert(key(part), (part.clone(), made));
            }
            next.done.insert(key(shape), (Arc::clone(shape), parts));
        }
        Ok(next)
    }

    /// A shape with the tiles that there are. None: it has nothing that needs some. Fails with [`NotLaid`].
    pub fn shape(&self, shape: &Arc<Shape>) -> Result<Option<Arc<Shape>>> {
        self.within(shape, &mut HashMap::new())
    }

    /// `known`: what came of parts that the shape has more than once.
    fn within(&self, shape: &Arc<Shape>, known: &mut HashMap<usize, Option<Arc<Shape>>>) -> Result<Option<Arc<Shape>>> {
        if let Some((_, made)) = self.shapes.get(&key(shape)) {
            return Ok(Some(made.clone()));
        }
        if matches!(shape.kind, ShapeKind::Surface(_)) && !self.is_exact {
            return Err(NotLaid.into());
        }
        if let Some(known) = known.get(&key(shape)) {
            return Ok(known.clone());
        }
        let made: Vec<_> = parts(shape)
            .map(|part| self.within(part, known))
            .collect::<Result<_>>()?;
        let made = if made.iter().any(Option::is_some) {
            let mut made = made.into_iter();
            let mut next = |was: &Arc<Shape>| made.next().flatten().unwrap_or_else(|| was.clone());
            let kind = match &shape.kind {
                ShapeKind::Placed(spot, of) => ShapeKind::Placed(*spot, next(of)),
                ShapeKind::Joined { a, b, how, seam } => ShapeKind::Joined {
                    a: next(a),
                    b: b.iter().map(&mut next).collect(),
                    how: *how,
                    seam: *seam,
                },
                ShapeKind::Between { a, b, amount, grown } => ShapeKind::Between {
                    a: next(a),
                    b: next(b),
                    amount: *amount,
                    grown: *grown,
                },
                ShapeKind::Changed { of, change } => ShapeKind::Changed {
                    of: next(of),
                    change: change.clone(),
                },
                _ => unreachable!("it has no parts"),
            };
            Some(Shape::new(kind, &shape.by))
        } else {
            None
        };
        known.insert(key(shape), made.clone());
        Ok(made)
    }
}

fn key(shape: &Arc<Shape>) -> usize {
    Arc::as_ptr(shape).addr()
}

/// Whether a card can't go through the steps of a shape.
pub(crate) fn is_too_much(gauge: &Gauge) -> bool {
    !Written::all(gauge).1.is_empty()
}

/// A shape as tiles and nothing else. Of nothing there is nothing.
fn in_tiles(shape: &Arc<Shape>, bench: &Bench) -> Result<Arc<Shape>> {
    let gauge = Arc::new(Gauge::new(shape));
    let ways = vec![None; gauge.materials().len() + 1].into();
    Ok(alone(shape, &gauge, ways, bench)?.unwrap_or_else(|| shape.clone()))
}

/// The smooth surfaces in a shape, each once.
fn smooth(shape: &Arc<Shape>, seen: &mut HashSet<usize>) -> Vec<Arc<Shape>> {
    if !seen.insert(key(shape)) {
        return vec![];
    }
    if matches!(shape.kind, ShapeKind::Surface(_)) {
        return vec![shape.clone()];
    }
    parts(shape).flat_map(|part| smooth(part, seen)).collect()
}

/// What a shape is made of directly.
fn parts(shape: &Shape) -> impl Iterator<Item = &Arc<Shape>> {
    let (one, more): (Option<&Arc<Shape>>, &[Arc<Shape>]) = match &shape.kind {
        ShapeKind::Placed(_, of) | ShapeKind::Changed { of, .. } => (Some(of), &[]),
        ShapeKind::Joined { a, b, .. } => (Some(a), b),
        ShapeKind::Between { a, b, .. } => (Some(a), std::slice::from_ref(b)),
        _ => (None, &[]),
    };
    one.into_iter().chain(more)
}

/// A smooth surface as distances in tiles, which a ray gets through several times as quickly as through the surface's own steps. Where it
/// is more than bent, as at creases, there are no tiles and its steps stay.
fn laid(shape: &Arc<Shape>, tiles: f64, bench: &Bench) -> Result<Option<Arc<Shape>>> {
    let gauge = Arc::new(Gauge::new(shape));
    let [low, high] = gauge.whole();
    if gauge.is_endless() || (0..3).any(|k| high[k] <= low[k]) {
        return Ok(None);
    }
    let longest = (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max);
    let rough = longest / 24.0;
    let seen = near(&gauge, [low, high], rough, bench)?.len() as f64;
    let size = (rough * (seen / tiles).sqrt()).max(longest / ALONG);
    let moving = Arc::new(Moving {
        gauge: gauge.clone(),
        ways: Arc::default(),
        cell: size / CELLS as f64,
        is_even: true,
        spots: None,
    });
    let some: Arc<[I3]> = near(&gauge, [low, high], size, bench)?.into();
    let (way, all) = (moving.clone(), some.clone());
    let made = bench.job.share(some.len().div_ceil(64), move |i| {
        let mut probe = way.gauge.probe();
        let all = all[i * 64..].iter().take(64);
        let all: Vec<_> = all.map(|tile| (*tile, way.bent(*tile, &mut probe))).collect();
        probe.check()?;
        Ok(all)
    })?;
    let mut fine = Tiles::new(moving.cell);
    let mut sharp = HashSet::new();
    let mut waves = vec![];
    for (tile, bent) in made.into_iter().flatten() {
        match bent {
            Some(bent) => waves.push((tile, bent)),
            None => {
                sharp.insert(tile);
            }
        }
    }
    let waves: Arc<[(I3, Bent)]> = waves.into();
    let corners = bench.job.share(waves.len(), {
        let waves = waves.clone();
        move |i| {
            let all = every([0; 3], [CELLS; 3]).map(|at| waves[i].1.at(at.map(|x| x as f64 / HALF)).0 as f32);
            Ok(all.collect::<Vec<_>>())
        }
    })?;
    for ((tile, _), corners) in waves.iter().zip(corners) {
        fine.set(*tile, corners);
    }
    let room = 2.0 * size;
    let block = size * CELLS as f64;
    let [from, to] = [low.map(|x| x - room), high.map(|x| x + room)].map(|p| p.map(|x| (x / block).floor() as i64));
    let blocks: Arc<[I3]> = every(from, to).collect();
    let (way, all) = (moving.clone(), blocks.clone());
    let filled = bench.job.share(blocks.len(), move |i| {
        let mut probe = way.gauge.probe();
        let all = every([0; 3], [CELLS; 3]).map(|at| probe.value(place(all[i], at, size)) as f32);
        let all: Vec<f32> = all.collect();
        probe.check()?;
        Ok(all)
    })?;
    let mut coarse = Tiles::new(size);
    for (block, corners) in blocks.iter().zip(filled) {
        coarse.set(*block, corners);
    }
    let hole = Arc::new(Tile::hole());
    sharp.into_iter().for_each(|tile| fine.put(tile, Some(hole.clone())));
    fine.ends = Some(coarse.into());
    let all = vec![(Within::Laid, Arc::new(fine))];
    let room = [low, high]; // it gets no larger
    Ok(Some(Shape::new(
        ShapeKind::Changed {
            of: shape.clone(),
            change: Change::Tiles { all, room },
        },
        &shape.by,
    )))
}

/// The tiles are as near to the surface as its doc says, with a cut beside it, where it folds and where it has no thickness.
#[test]
fn a_laid_surface_is_where_it_was() {
    use orrastra_field::nurbs::Surface;
    use orrastra_field::{Operation, Seam, SeamKind, Spot};
    use orrastra_geometry::vector::plus;
    let (bench, _all) = crate::moved::bench();
    let name: Arc<str> = "a".into();
    let mut folded = Surface::torus(0.35, 0.14);
    for (i, p) in folded.points.iter_mut().enumerate() {
        p[2] += 0.05 * ((i * 7919 % 13) as f64 / 13.0 - 0.5);
    }
    let mut thin = Surface::sheet([1.0; 2], [7, 7]);
    for (i, p) in thin.points.iter_mut().enumerate() {
        p[2] = 0.2 * ((i * 7919 % 13) as f64 / 13.0 - 0.5);
    }
    for (what, surface, most) in [
        ("ring", Surface::torus(0.35, 0.14), 5e-5),
        ("folded", folded, 1e-3),
        ("thin", thin, 1e-3),
    ] {
        let smooth = Shape::new(ShapeKind::Surface(surface), &name);
        let ball = Shape::new(ShapeKind::Surface(Surface::sphere(0.1)), &name);
        let aside = Spot {
            at: [0.35, 0.0, 0.1],
            ..Spot::HERE
        };
        let cut = Shape::new(
            ShapeKind::Joined {
                a: smooth,
                b: vec![Shape::new(ShapeKind::Placed(aside, ball), &name)],
                how: Operation::Subtract,
                seam: Seam {
                    kind: SeamKind::Sharp,
                    size: 0.0,
                    steps: 0,
                },
            },
            &name,
        );
        let mut all = Laid::default();
        assert!(all.shape(&cut).unwrap_err().is::<NotLaid>());
        while all.lacks([&cut].into_iter()) {
            all = all.more(&[&cut], &bench).unwrap();
        }
        let made = all.shape(&cut).unwrap().unwrap();
        let (was, is) = (Gauge::new(&cut), Gauge::new(&made));
        let (mut was, mut is) = (was.probe(), is.probe());
        let mut seen = 0;
        for i in 0..2_000 {
            let at = [0.618_034, 0.754_878, 0.569_840].map(|by| (f64::from(i) * by).fract() * 1.3 - 0.65);
            let far = was.value(at);
            // half of them onto it
            let at = if i % 2 == 0 {
                plus(at, was.normal(at, 1e-4), -far)
            } else {
                at
            };
            let (a, b) = (was.value(at), is.value(at));
            let near = if a.abs() < 1e-3 { most } else { 0.5 * a.abs() };
            seen += i32::from(a.abs() < 1e-3);
            assert!((a - b).abs() <= near, "{what}, {at:?}: {a} and {b}");
        }
        assert!(seen > 500, "{what}: {seen}");
    }
}

/// A shape that is too much for a card is where it was, also where it is thin, is of what it was made of, and ends where it is shown no more.
#[test]
fn a_shape_in_tiles_is_where_it_was() {
    use orrastra_field::{Deform, Material};
    use orrastra_geometry::vector::plus;
    let (bench, _all) = crate::moved::bench();
    let name: Arc<str> = "a".into();
    let twisted = |mut shape: Arc<Shape>| {
        for _ in 0..6 {
            let change = Change::Deform(Deform::Twist { axis: 2, rate: 0.1 });
            shape = Shape::new(ShapeKind::Changed { of: shape, change }, &name);
        }
        let steel = Material {
            by: name.clone(),
            name: "steel".into(),
            thickness: None,
            grain: [0.0; 3],
            bar: None,
        };
        let change = Change::Material(steel.into());
        Shape::new(ShapeKind::Changed { of: shape, change }, &name)
    };
    let ring = Shape::new(
        ShapeKind::Torus {
            at: [0.1, 0.0, 0.0],
            degrees: [30.0, 0.0, 0.0],
            size: [0.35, 0.1],
        },
        &name,
    );
    let ground = ShapeKind::HalfSpace {
        normal: [0.0, 0.0, 1.0],
        offset: 0.0,
    };
    for (what, shape, wide, most) in [
        ("ring", ring, 1.2, 2e-4),
        ("ground", Shape::new(ground, &name), 90.0, 1e-2),
    ] {
        let shape = twisted(shape);
        assert!(is_too_much(&Gauge::new(&shape)));
        let mut all = Laid::default();
        while all.lacks([&shape].into_iter()) {
            all = all.more(&[&shape], &bench).unwrap();
        }
        let made = all.shape(&shape).unwrap().unwrap();
        let (was, is) = (Gauge::new(&shape), Gauge::new(&made));
        assert!(!is_too_much(&is) && is.materials()[0].name == "steel");
        let (mut was, mut is) = (was.probe(), is.probe());
        for i in 0..1_000 {
            let at = [0.618_034, 0.754_878, 0.569_840].map(|by| ((f64::from(i) * by).fract() - 0.5) * wide);
            // what is bent says less than how far off it is
            let at = match what {
                "ground" => [at[0], at[1], 0.0],
                _ => (0..20).fold(at, |at, _| plus(at, was.normal(at, 1e-4), -was.value(at))),
            };
            let off = was.value(at) - is.value(at);
            assert!(off.abs() <= most, "{what}, {at:?}: {off} off");
        }
    }
}

/// Six bends, twists and waves on top of each other: rays meet it in tiles where they meet it in its steps, and the tiles are there soon. They
/// took two minutes once.
#[test]
fn a_strongly_bent_shape_is_ready_soon() {
    use orrastra_field::Deform;
    let (bench, _all) = crate::moved::bench();
    let name: Arc<str> = "a".into();
    let ring = ShapeKind::Torus {
        at: [0.1, 0.2, -0.1],
        degrees: [50.0, 20.0, 0.0],
        size: [0.5, 0.15],
    };
    let wave = |height, length| Deform::Wave {
        axis: 0,
        toward: 1,
        height,
        length,
        phase: 0.5,
    };
    let bend = |axis: usize, radius| Deform::Bend {
        axis,
        toward: (axis + 1) % 3,
        radius,
    };
    let all = [
        bend(1, 2.4),
        wave(0.01, 0.5),
        Deform::Twist { axis: 1, rate: 1.5 },
        bend(2, 2.0),
        wave(0.005, 0.55),
        Deform::Twist { axis: 2, rate: -1.3 },
    ];
    let shape = all.into_iter().fold(Shape::new(ring, &name), |of, change| {
        let change = Change::Deform(change);
        Shape::new(ShapeKind::Changed { of, change }, &name)
    });
    let gauge = Gauge::new(&shape);
    assert!(is_too_much(&gauge));
    let began = Instant::now();
    let made = in_tiles(&shape, &bench).unwrap();
    let took = began.elapsed();
    assert!(took.as_secs() < 20, "{took:?}");
    let is = Gauge::new(&made);
    let (mut was, mut is) = (gauge.probe(), is.probe());
    let (mut met, mut off) = (0, 0);
    for i in 0..3_000 {
        let at = [0.618_034, 0.754_878].map(|by| ((f64::from(i) * by).fract() - 0.5) * 2.0);
        let ways = [[at[0], at[1], 3.0], [3.0, at[0], at[1]], [at[1], 3.0, at[0]]];
        let (from, way) = (
            ways[i as usize % 3],
            [[0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
        );
        let [a, b] = [&mut was, &mut is].map(|probe| probe.hit(from, way[i as usize % 3], 6.0).map(|found| found.far));
        met += usize::from(a.is_some());
        off += usize::from(match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() > 1e-3,
            (a, b) => a.is_some() != b.is_some(),
        });
    }
    // some only just touch it
    assert!(met > 300 && off * 200 < met, "{off} of {met} are off");
}

/// A shape that is folded over itself has no pieces in the air, and none of the box that its tiles stand in is seen: both happened to this one.
#[test]
fn nothing_comes_beside_a_shape_in_tiles() {
    use orrastra_field::{Bend, Contour, Deform, Ends, Operation, Pulled, Seam};
    let (bench, _all) = crate::moved::bench();
    let name: Arc<str> = "a".into();
    let solid = |at, degrees, half, tall| {
        let none = Bend::default();
        let pulled = Pulled {
            at,
            degrees,
            off: [0.0; 3],
            along: 2,
            outline: Contour::Box,
            half,
            tall,
            corner: none,
            low: none,
            high: none,
            turn: 0.0,
            lean: Default::default(),
            ends: Ends::Edged,
            wall: 0.0,
            names: vec![],
            points: vec![],
        };
        Shape::new(ShapeKind::Pulled(pulled), &name)
    };
    let joined = |a, how, b| {
        let (b, seam) = (vec![b], Seam::SHARP);
        Shape::new(ShapeKind::Joined { a, b, how, seam }, &name)
    };
    let a = solid([0.101, -0.159, 0.149], [77.0, -55.2, 57.2], [0.42, 0.246], 0.555);
    let b = solid([0.028, -0.112, -0.198], [0.9, 60.3, -31.1], [0.326, 0.177], 0.145);
    let c = solid([0.107, -0.047, 0.069], [49.7, -6.5, 10.7], [0.196, 0.395], 0.106);
    let mut shape = joined(joined(a, Operation::Subtract, b), Operation::Union, c);
    let bend = Deform::Bend {
        axis: 0,
        toward: 1,
        radius: 1.057,
    };
    for deform in [
        Deform::Taper { axis: 0, rate: -0.291 },
        Deform::Twist { axis: 1, rate: -0.171 },
        Deform::Taper { axis: 0, rate: 0.008 },
        Deform::Taper { axis: 2, rate: 0.187 },
        bend,
        Deform::Taper { axis: 1, rate: -0.037 },
    ] {
        let change = Change::Deform(deform);
        shape = Shape::new(ShapeKind::Changed { of: shape, change }, &name);
    }
    let made = in_tiles(&shape, &bench).unwrap();
    let ShapeKind::Changed {
        change: Change::Tiles { room: [low, high], .. },
        ..
    } = &made.kind
    else {
        panic!("no tiles")
    };
    let (was, is) = (Gauge::new(&shape), Gauge::new(&made));
    let (mut was, mut is) = (was.probe(), is.probe());
    for i in 0..20_000 {
        let mut at = [0.618_034, 0.754_878, 0.569_840].map(|by| (f64::from(i) * by).fract());
        // every other one where the room ends
        if i % 2 == 0 {
            at[i as usize / 2 % 3] = f64::from(i / 6 % 2);
        }
        let at = [0, 1, 2].map(|k| low[k] + at[k] * (high[k] - low[k]) + (at[k] - 0.5) * 1e-6);
        let (a, b) = (was.value(at), is.value(at));
        if a > 0.01 {
            assert!(b > 1e-3, "{at:?}: {a} off, and its tiles say {b}");
        }
    }
}
