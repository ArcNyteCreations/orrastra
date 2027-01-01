// SPDX-License-Identifier: GPL-3.0-or-later
//! Our own shapes that a material moves for real: no formula says where such a surface is, so its distances are worked out into tiles, and
//! the shape keeps its steps below them. Nothing is cut into faces. The same for shapes that are too much for a card as they are, which then
//! are tiles and nothing else ([`alone`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{Bend, Change, Contour, Ends, Gauge, Probe, Pulled, Shape, ShapeKind, Tiles, Within, dot, long};
use orrastra_geometry::Bench;
use orrastra_geometry::vector::{less, plus};

use super::Moved;
use super::spots::Spots;
use crate::surfaces::SHOWN;

pub(crate) type P3 = [f64; 3];
pub(crate) type I3 = [i64; 3];

/// About so many tiles the moved surface gets, a cell of them about as large as what faces are cut into.
const TILES: f64 = 8_000.0;
/// So many tiles at most lie along the longest side. Each is one cell of the coarse tiles that fill all the room.
const ALONG: f64 = 96.0;
/// A thin shape gets smaller cells, or it could lie between two of them. So many tiles to have its thickness right, so many to have it at all,
/// and so many blocks of large cells around it.
const SOME_TILES: f64 = 12_000.0;
const MANY_TILES: f64 = 40_000.0;
const MANY_BLOCKS: f64 = 8_000.0;
/// So much of a surface may be thinner than its cells: the tips and edges that are there on any shape.
const TIPS: f64 = 0.02;
const SIDE: i64 = Tiles::SIDE as i64;
pub(crate) const CELLS: i64 = Tiles::CELLS as i64;

/// How the parts of a shape move: by the number of what they are made of, and last those that say nothing.
pub(crate) type Ways = Arc<[Option<Arc<Moved>>]>;

/// How far off the surface is, which way it faces there, and what it is made of.
pub(crate) type Seen = (f64, P3, Option<u32>);

/// Half a tile, in cells.
pub(crate) const HALF: f64 = 0.5 * CELLS as f64;

/// How far off the surface is at 27 places of a tile, from side to side and halfway between, and what it is all made of.
pub(crate) struct Bent {
    far: [f64; 27],
    of: Option<u32>,
}

impl Bent {
    /// What is seen at a place from 0 to 2 along each axis.
    pub fn at(&self, at: P3) -> Seen {
        // of a parabola through 0, 1 and 2: what each of the three counts, and for the slope
        let [(x, dx), (y, dy), (z, dz)] = at.map(|t| {
            let value = [0.5 * (t - 1.0) * (t - 2.0), t * (2.0 - t), 0.5 * t * (t - 1.0)];
            (value, [t - 1.5, 2.0 - 2.0 * t, t - 0.5])
        });
        let sum = |x: [f64; 3], y: [f64; 3], z: [f64; 3]| {
            let row = |i: usize| (0..3).map(|k| z[k] * self.far[i + k]).sum::<f64>();
            let side = |i: usize| (0..3).map(|k| y[k] * row(i + 3 * k)).sum::<f64>();
            (0..3).map(|k| x[k] * side(9 * k)).sum::<f64>()
        };
        let slope = [sum(dx, y, z), sum(x, dy, z), sum(x, y, dz)];
        let much = long(slope);
        let up = if much > 0.0 { slope.map(|x| x / much) } else { [0.0; 3] };
        (sum(x, y, z), up, self.of)
    }
}

pub(crate) struct Moving {
    pub gauge: Arc<Gauge>,
    pub ways: Ways,
    pub cell: f64,
    /// What the gauge says is how far off the surface is. In what is bent it can say less.
    pub is_even: bool,
    /// Else the surface is measured from these, once it is known what size the cells have.
    pub spots: Option<Spots>,
}

/// How large cells can be where a shape is thin, and whether it ends near there as a tip does.
type Thin = (f64, bool);

/// What became of a shape that a material moves.
pub(crate) enum Became {
    Moved(Arc<Shape>),
    /// It has no end, or there is nothing of it.
    Same,
    /// It is too thin for its size to be worked out.
    TooThin,
}

/// The shape as its materials move it.
pub(crate) fn moved(shape: &Arc<Shape>, gauge: &Arc<Gauge>, ways: Ways, bench: &Bench) -> Result<Became> {
    if gauge.is_endless() {
        return Ok(Became::Same);
    }
    let Filled { coarse, fine, room } = match filled(gauge, ways, false, bench)? {
        Ok(filled) => filled,
        Err(became) => return Ok(became),
    };
    let all = [coarse, fine].map(|tiles| (Within::Instead, Arc::new(tiles))).into();
    let (of, change) = (shape.clone(), Change::Tiles { all, room });
    Ok(Became::Moved(Shape::new(ShapeKind::Changed { of, change }, &shape.by)))
}

/// The same for a shape that is too much for a card as it is: made of tiles and nothing else, and all of one thing, that of its first part.
/// However thin it is, it gets what there is room for, and of one without an end there is the middle. None: there is nothing of it.
pub(crate) fn alone(shape: &Arc<Shape>, gauge: &Arc<Gauge>, ways: Ways, bench: &Bench) -> Result<Option<Arc<Shape>>> {
    let Ok(Filled { coarse, mut fine, room }) = filled(gauge, ways, true, bench)? else {
        return Ok(None);
    };
    // where the tiles end with the room a ray would meet the box at its way out
    let less = 0.25 * coarse.cell;
    fine.ends = Some(coarse.into());
    let none = Bend::default();
    let half = [0, 1, 2].map(|k| 0.5 * (room[1][k] - room[0][k]));
    let box_ = Pulled {
        at: [0, 1, 2].map(|k| room[0][k] + half[k]),
        degrees: [0.0; 3],
        off: [0.0; 3],
        along: 2,
        outline: Contour::Box,
        half: [half[0] - less, half[1] - less],
        tall: half[2] - less,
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
    let mut made = ShapeKind::Changed {
        of: Shape::new(ShapeKind::Pulled(box_), &shape.by),
        change: Change::Tiles {
            all: vec![(Within::Laid, Arc::new(fine))],
            room,
        },
    };
    let mut part = shape;
    loop {
        part = match &part.kind {
            ShapeKind::Changed {
                change: Change::Material(material),
                ..
            } => {
                made = ShapeKind::Changed {
                    of: Shape::new(made, &shape.by),
                    change: Change::Material(material.clone()),
                };
                break;
            }
            ShapeKind::Changed { of, .. } | ShapeKind::Placed(_, of) => of,
            ShapeKind::Joined { a, .. } => a,
            _ => break,
        };
    }
    Ok(Some(Shape::new(made, &shape.by)))
}

/// How far off a surface is: in all the room around it, and finer along it.
struct Filled {
    coarse: Tiles,
    fine: Tiles,
    /// Where the surface is.
    room: [P3; 2],
}

/// `anyway`: also when it is too thin for its size.
fn filled(gauge: &Arc<Gauge>, ways: Ways, anyway: bool, bench: &Bench) -> Result<Result<Filled, Became>> {
    let [low, high] = gauge.whole().map(|p| p.map(|x| x.clamp(-SHOWN, SHOWN)));
    if (0..3).any(|k| high[k] <= low[k]) {
        return Ok(Err(Became::Same));
    }
    let longest = (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max);
    let rough = longest / 24.0;
    let seen = near(gauge, [low, high], rough, bench)?;
    let is_even = {
        let mut probe = gauge.probe();
        let some = seen.iter().step_by(seen.len().div_ceil(512).max(1));
        let all = some.map(|tile| slope(tile.map(|x| (x as f64 + 0.5) * rough), 0.02 * rough, &mut probe).1);
        let (flat, many) = all.fold((0, 0), |(flat, many), much| (flat + usize::from(much < 0.97), many + 1));
        probe.check()?;
        flat * 100 <= many
    };
    let seen = seen.len() as f64;
    // four times as many of half the size
    let mut size = (rough * (seen / TILES).sqrt()).max(longest / ALONG);
    // the gauge of what is bent thinks the surface near to many tiles that it isn't in
    let mut is_counted = is_even;
    let (mut moving, there) = loop {
        let moving = Arc::new(Moving {
            gauge: gauge.clone(),
            ways: ways.clone(),
            cell: size / CELLS as f64,
            is_even,
            spots: None,
        });
        // where the surface goes, and how far at most
        let some: Arc<[I3]> = near(gauge, [low, high], size, bench)?.into();
        let (way, all) = (moving.clone(), some.clone());
        let there = bench.job.share(some.len().div_ceil(256), move |i| {
            let places = all[i * 256..].iter().take(256);
            let places = places.map(|tile| tile.map(|x| (x as f64 + 0.5) * size));
            let mut probe = way.gauge.probe();
            let there = way.goes(places, &mut probe);
            probe.check()?;
            Ok(there)
        })?;
        let many = if is_even {
            some.len()
        } else {
            there.iter().flatten().count()
        };
        if !is_counted {
            let finer = (size * (many.max(1) as f64 / TILES).sqrt()).max(longest / ALONG);
            if finer < 0.8 * size {
                size = finer;
                continue;
            }
            is_counted = true;
        }
        let mut thin: Vec<_> = there.iter().flatten().filter_map(|(.., thin)| *thin).collect();
        thin.sort_by(|a, b| a.0.total_cmp(&b.0));
        // a sheet counts however little of the whole it is
        let sheet = thin.iter().find(|(_, is_tip)| !is_tip);
        let tip = thin
            .iter()
            .filter(|(_, is_tip)| *is_tip)
            .nth((TIPS * many as f64) as usize);
        // what has no end gets the tiles it has: smaller ones would never be enough for all of it
        let cell = [sheet, tip].into_iter().flatten().map(|t| t.0).min_by(f64::total_cmp);
        let Some(cell) = cell.filter(|_| !gauge.is_endless()) else {
            break (moving, there);
        };
        // cells half as large as it is thick tell how thick it is, and those a little smaller than it still meet it everywhere
        let (well, just) = (cell * CELLS as f64, 2.0 * cell * CELLS as f64);
        let at_most = |tiles: f64| size * (many as f64 / tiles).sqrt();
        let finer = well.max(at_most(SOME_TILES)).min(just);
        if size <= just && finer > 0.95 * size {
            break (moving, there);
        }
        let blocks: f64 = (0..3)
            .map(|k| ((high[k] - low[k] + 4.0 * finer) / (finer * CELLS as f64)).ceil() + 1.0)
            .product();
        if finer < at_most(MANY_TILES) || blocks > MANY_BLOCKS {
            if !anyway {
                return Ok(Err(Became::TooThin));
            }
            let least = at_most(MANY_TILES).max(finer * (blocks / MANY_BLOCKS).cbrt());
            if least > 0.95 * size {
                break (moving, there);
            }
            size = least;
            continue;
        }
        size = finer;
    };
    if !is_even {
        let to_tile = |p: P3| p.map(|x| (x / size).floor() as i64);
        let room = [to_tile(low), to_tile(high)];
        let feet = there.iter().flatten().map(|(at, ..)| to_tile(*at)).collect();
        let cell = moving.cell;
        moving = Arc::new(Moving {
            gauge: gauge.clone(),
            ways,
            cell,
            is_even,
            spots: Some(Spots::new(gauge, feet, room, cell, bench)?),
        });
    }
    let mut farthest = 0.0f64;
    let (mut asked, mut wave) = (HashSet::new(), vec![]);
    // the gauge can think it far larger than it is
    let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
    for (at, by, _) in there.into_iter().flatten() {
        low = [0, 1, 2].map(|k| low[k].min(at[k] - 0.5 * size));
        high = [0, 1, 2].map(|k| high[k].max(at[k] + 0.5 * size));
        farthest = farthest.max(long(by));
        let tile = plus(at, by, 1.0).map(|x| (x / size).floor() as i64);
        if asked.insert(tile) {
            wave.push(tile);
        }
    }
    for tile in moving.spots.iter().flat_map(Spots::tiles) {
        low = [0, 1, 2].map(|k| low[k].min(tile[k] as f64 * size));
        high = [0, 1, 2].map(|k| high[k].max((tile[k] + 1) as f64 * size));
        if farthest == 0.0 && asked.insert(tile) {
            wave.push(tile);
        }
    }
    if wave.is_empty() {
        return Ok(Err(Became::Same));
    }

    // all the room in large cells, one for each tile: it says on which side a place is, wherever the surface went
    let room = farthest + 2.0 * size;
    let block = size * CELLS as f64;
    let [first, last] = [low.map(|x| x - room), high.map(|x| x + room)].map(|p| p.map(|x| (x / block).floor() as i64));
    let blocks: Arc<[I3]> = every(first, last).collect();
    let (way, all) = (moving.clone(), blocks.clone());
    let filled = bench
        .job
        .share(blocks.len(), move |i| way.coarse(all[i], size, farthest))?;
    let mut coarse = Tiles::new(size);
    let mut needed = HashSet::new();
    for (block, corners) in blocks.iter().zip(filled) {
        for tile in every([0; 3], [CELLS - 1; 3]) {
            let signs = every([0; 3], [1; 3]).map(|by| corners[index([0, 1, 2].map(|k| tile[k] + by[k]))] > 0.0);
            let out = signs.filter(|s| *s).count();
            let tile = [0, 1, 2].map(|k| block[k] * CELLS + tile[k]);
            if out % 8 != 0 {
                needed.insert(tile);
                if asked.insert(tile) {
                    wave.push(tile);
                }
            }
        }
        coarse.set(*block, corners);
    }

    // fine ones along the surface, each telling where it goes on
    let mut fine = BTreeMap::new();
    while !wave.is_empty() {
        let (way, all) = (moving.clone(), Arc::<[I3]>::from(std::mem::take(&mut wave)));
        let tiles = all.clone();
        let made = bench.job.share(all.len(), move |i| way.corners(tiles[i]))?;
        for (tile, corners) in all.iter().zip(made) {
            // a little more than it touches, so that which way it faces is read from tiles alone
            let close = |all: &mut dyn Iterator<Item = f32>| {
                let [least, most] = all.fold([f32::MAX, f32::MIN], |[a, b], v| [a.min(v), b.max(v)]);
                let near = 2.5 * moving.cell as f32;
                least < near && most > -near
            };
            if !needed.contains(tile) && !close(&mut corners.iter().copied()) {
                continue;
            }
            for (axis, side) in (0..3).flat_map(|axis| [(axis, 0), (axis, 1)]) {
                let (mut from, mut to) = ([0; 3], [CELLS; 3]);
                (from[axis], to[axis]) = (side * CELLS, side * CELLS);
                let mut next = *tile;
                next[axis] += 2 * side - 1;
                // what has no end is filled as far as it is shown
                let is_in = next[axis].div_euclid(CELLS) >= first[axis] && next[axis].div_euclid(CELLS) <= last[axis];
                if is_in && close(&mut every(from, to).map(|i| corners[index(i)])) && asked.insert(next) {
                    wave.push(next);
                }
            }
            fine.insert(*tile, corners);
        }
    }
    let Some(first) = fine.keys().next() else {
        return Ok(Err(Became::Same));
    };
    let around = fine.keys().fold([*first, *first], |[low, high], tile| {
        [0, 1].map(|end| [0, 1, 2].map(|k| [low[k].min(tile[k]), high[k].max(tile[k])][end]))
    });
    let room = [around[0], around[1].map(|x| x + 1)].map(|tile| tile.map(|x| x as f64 * size));
    let mut tiles = Tiles::new(moving.cell);
    for (tile, corners) in fine {
        tiles.set(tile, corners);
    }
    let fine = tiles;
    Ok(Ok(Filled { coarse, fine, room }))
}

/// Which way the value of a gauge grows, and by how much on a meter: where two sides meet, on one of them.
fn slope(p: P3, step: f64, probe: &mut Probe) -> (P3, f64) {
    let here = probe.value(p);
    let mut sides = [[0.0; 3]; 2];
    for (k, by) in [(0, -step), (0, step), (1, -step), (1, step), (2, -step), (2, step)] {
        let mut at = p;
        at[k] += by;
        sides[usize::from(by > 0.0)][k] = (probe.value(at) - here) / by;
    }
    let middle = plus(sides[0], sides[1], 1.0);
    let most = long([0, 1, 2].map(|k| sides[0][k].abs().max(sides[1][k].abs())));
    (middle.map(|x| x / long(middle).max(1e-30)), most.clamp(1e-3, 1.0))
}

/// The tiles of this size that the surface may go through.
pub(crate) fn near(gauge: &Arc<Gauge>, [low, high]: [P3; 2], size: f64, bench: &Bench) -> Result<Vec<I3>> {
    let [low, high] = [low, high].map(|p| p.map(|x| (x / size).floor() as i64));
    let gauge = gauge.clone();
    let rows = (high[0] - low[0] + 1) as usize;
    let made = bench.job.share(rows, move |i| {
        let mut probe = gauge.probe();
        let x = low[0] + i as i64;
        let row = every([x, low[1], low[2]], [x, high[1], high[2]]).filter(|tile| {
            let [least, most] = probe.look(tile.map(|x| (x as f64 + 0.5) * size), 0.867 * size);
            least <= 0.0 && most >= 0.0
        });
        let row: Vec<_> = row.collect();
        probe.check()?;
        Ok(row)
    })?;
    Ok(made.concat())
}

pub(crate) fn every(from: I3, to: I3) -> impl Iterator<Item = I3> {
    (from[0]..=to[0]).flat_map(move |x| (from[1]..=to[1]).flat_map(move |y| (from[2]..=to[2]).map(move |z| [x, y, z])))
}

/// Of a corner of a tile, in the order [`Tiles::corner`] has them.
pub(crate) fn index([x, y, z]: I3) -> usize {
    ((x * SIDE + y) * SIDE + z) as usize
}

/// A corner of a tile, counted from the tile's first.
pub(crate) fn place(tile: I3, at: I3, cell: f64) -> P3 {
    [0, 1, 2].map(|k| (tile[k] * CELLS + at[k]) as f64 * cell)
}

impl Moving {
    /// The nearest place on the surface, as far as the slope at each of these tells, and how far that goes. Where the shape is so thin that
    /// it could lie between the corners of a cell, also how large cells can be, and whether it ends near there as a tip does.
    fn goes(&self, places: impl Iterator<Item = P3>, probe: &mut Probe) -> Vec<(P3, P3, Option<Thin>)> {
        // as far as the corners of a tile, and a little
        let reach = CELLS as f64 * self.cell;
        let (places, seen): (Vec<_>, Vec<_>) = places.filter_map(|p| Some((p, self.finds(p, reach, probe)?))).unzip();
        let on = self.ways(&places, &seen);
        // a thin shape looks to its other side from there
        let deep = 3.0 * self.cell;
        let places: Vec<P3> = on
            .iter()
            .zip(&seen)
            .map(|((at, _), (_, up, _))| plus(*at, *up, -deep))
            .collect();
        // what is so far off that it isn't thin is somewhere else
        let none = (f64::MAX, [0.0; 3], None);
        let below: Vec<_> = places
            .iter()
            .map(|p| self.finds(*p, reach, probe).unwrap_or(none))
            .collect();
        let other = self.ways(&places, &below);
        let all = on.into_iter().zip(other).zip(seen.iter().zip(&below));
        all.map(|(((at, by), (_, other)), ((_, up, _), (far, down, _)))| {
            let thick = deep - far + dot(by, *up) + dot(other, *down);
            // twice that and it could lie between corners
            let cell = thick / (2.1 * up.iter().map(|x| x.abs()).sum::<f64>());
            let is_thin = dot(*up, *down) < -0.5 && thick > 0.0 && cell < self.cell;
            // so far from there its two sides meet
            let end = thick / long(plus(*up, *down, 1.0)).max(1e-9);
            (at, by, is_thin.then_some((cell, end < 4.0 * CELLS as f64 * self.cell)))
        })
        .collect()
    }

    fn seen(&self, p: P3, probe: &mut Probe) -> Seen {
        let (value, owner) = probe.owner(p);
        let (far, up) = match &self.spots {
            Some(spots) => spots.from(p, value, probe),
            None => (value, probe.normal(p, self.cell)),
        };
        (far, up, owner.material)
    }

    /// The same while there are no spots yet. None: the surface is farther than `reach`, as far as the slope tells.
    fn finds(&self, p: P3, reach: f64, probe: &mut Probe) -> Option<Seen> {
        if self.is_even {
            return Some(self.seen(p, probe));
        }
        let (value, owner) = probe.owner(p);
        if value.abs() > 2.0 * reach {
            return None;
        }
        let (mut at, mut left) = (p, value);
        for _ in 0..16 {
            let (up, much) = slope(at, 0.25 * self.cell, probe);
            at = plus(at, up, -left / much);
            let way = less(p, at);
            let far = long(way).copysign(value);
            if far.abs() > reach {
                return None;
            }
            left = probe.value(at);
            if left.abs() < 0.01 * self.cell * much {
                let way = if far == 0.0 { up } else { way.map(|x| x / far) };
                return Some((far, way, owner.material));
            }
        }
        None
    }

    /// As `seen` for many places close together, of which so many lie in the same tile that it is worked out as a whole.
    fn again(&self, p: P3, cell: f64, probe: &mut Probe, known: &mut HashMap<I3, Option<Bent>>) -> Seen {
        if cell > self.cell {
            return self.seen(p, probe);
        }
        let at = p.map(|x| x / (self.cell * CELLS as f64));
        let tile = at.map(|x| x.floor() as i64);
        let bent = known.entry(tile).or_insert_with(|| self.bent(tile, probe));
        match bent {
            Some(bent) => bent.at([0, 1, 2].map(|k| 2.0 * (at[k] - tile[k] as f64))),
            None => self.seen(p, probe),
        }
    }

    /// The same where it is known how far off the surface is, which way it faces, and what it is made of.
    fn ways(&self, places: &[P3], seen: &[Seen]) -> Vec<(P3, P3)> {
        let on: Vec<P3> = places
            .iter()
            .zip(seen)
            .map(|(p, (far, up, _))| plus(*p, *up, -far))
            .collect();
        let mut all: Vec<_> = on.iter().map(|at| (*at, [0.0; 3])).collect();
        let last = self.ways.len() - 1;
        let mut each: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, (.., of)) in seen.iter().enumerate() {
            each.entry(of.map_or(last, |of| of as usize)).or_default().push(i);
        }
        for (of, some) in each {
            let Some(how) = &self.ways[of] else { continue };
            let ups = some.iter().map(|i| seen[*i].1.map(|x| x as f32)).collect();
            let by = how.at(some.iter().map(|i| on[*i]).collect(), ups, self.cell);
            for (i, by) in some.into_iter().zip(by) {
                all[i].1 = by;
            }
        }
        all
    }

    /// The corners of a tile of large cells. Farther from the surface than that goes only the side counts.
    fn coarse(&self, tile: I3, cell: f64, farthest: f64) -> Result<Vec<f32>> {
        let places: Vec<P3> = every([0; 3], [CELLS; 3]).map(|at| place(tile, at, cell)).collect();
        let mut probe = self.gauge.probe();
        let mut all: Vec<f64> = places.iter().map(|p| probe.value(*p)).collect();
        if farthest == 0.0 {
            probe.check()?;
            return Ok(all.into_iter().map(|x| x as f32).collect());
        }
        let close = |far: f64| far.abs() < 1.1 * farthest + 2.0 * cell;
        let some: Vec<usize> = (0..all.len()).filter(|i| close(all[*i])).collect();
        let near: Vec<P3> = some.iter().map(|i| places[*i]).collect();
        let seen = near.iter().map(|p| self.seen(*p, &mut probe)).collect();
        let moved = self.moved(&near, seen, cell, &mut probe);
        all.iter_mut().for_each(|far| *far -= farthest.copysign(*far));
        for (i, far) in some.into_iter().zip(moved) {
            all[i] = far;
        }
        probe.check()?;
        Ok(all.into_iter().map(|x| x as f32).collect())
    }

    fn corners(&self, tile: I3) -> Result<Vec<f32>> {
        let mut probe = self.gauge.probe();
        let places: Vec<P3> = every([0; 3], [CELLS; 3]).map(|at| place(tile, at, self.cell)).collect();
        let is_still = self.ways.iter().all(Option::is_none);
        let seen = match self.spots.as_ref().filter(|_| is_still) {
            Some(spots) if spots.is_near(tile) => {
                let values: Vec<f64> = places.iter().map(|p| probe.value(*p)).collect();
                let seen = spots.corners(tile, &values, &mut probe).into_iter();
                seen.map(|(far, up)| (far, up, None)).collect()
            }
            // only the side counts there
            Some(_) => {
                let most = CELLS as f64 * self.cell;
                let side = |p: &P3| (most.copysign(probe.value(*p)), [0.0; 3], None);
                places.iter().map(side).collect()
            }
            None => match self.bent(tile, &mut probe) {
                Some(bent) => every([0; 3], [CELLS; 3])
                    .map(|at| bent.at(at.map(|x| x as f64 / HALF)))
                    .collect(),
                None => places.iter().map(|p| self.seen(*p, &mut probe)).collect(),
            },
        };
        let moved = self.moved(&places, seen, self.cell, &mut probe);
        probe.check()?;
        Ok(moved.into_iter().map(|x| x as f32).collect())
    }

    /// What is seen all over a tile, from 27 places in it: away from edges a surface is hardly more than bent there. None where it is.
    pub fn bent(&self, tile: I3, probe: &mut Probe) -> Option<Bent> {
        let mut ask = |at: P3| {
            let at = [0, 1, 2].map(|k| ((tile[k] * CELLS) as f64 + at[k] * HALF) * self.cell);
            let (value, owner) = probe.owner(at);
            let far = self
                .spots
                .as_ref()
                .map_or(value, |spots| spots.from(at, value, probe).0);
            (far, owner.material)
        };
        let (_, of) = ask([1.0; 3]);
        let mut bent = Bent { far: [0.0; 27], of };
        for (far, at) in bent.far.iter_mut().zip(every([0; 3], [2; 3])) {
            let (seen, its) = ask(at.map(|x| x as f64));
            if its != of {
                return None;
            }
            *far = seen;
        }
        let holds = every([0; 3], [1; 3]).all(|at| {
            let at = at.map(|x| 0.5 + x as f64);
            let (seen, its) = ask(at);
            its == of && (seen - bent.at(at).0).abs() < 0.02 * self.cell
        });
        holds.then_some(bent)
    }

    /// How far these are from the surface once that has moved.
    fn moved(&self, places: &[P3], seen: Vec<Seen>, cell: f64, probe: &mut Probe) -> Vec<f64> {
        let mut by = self.ways(places, &seen);
        let mut far: Vec<f64> = seen
            .iter()
            .zip(&by)
            .map(|((far, up, _), (_, by))| far - dot(*by, *up))
            .collect();
        // what goes sideways came from another place than the nearest: it is looked for from there
        let off = (0..by.len()).filter(|i| {
            let (up, by) = (seen[*i].1, by[*i].1);
            long(less(by, up.map(|x| x * dot(by, up)))) > 0.25 * cell
        });
        let off: Vec<usize> = off.collect();
        let mut known = HashMap::new();
        // large cells only have to know the side
        let goes = if cell > self.cell { 0 } else { 2 };
        for go in 0..=goes {
            let back: Vec<P3> = off.iter().map(|i| less(places[*i], by[*i].1)).collect();
            if go == goes {
                off.iter()
                    .zip(back)
                    .for_each(|(i, p)| far[*i] = self.again(p, cell, probe, &mut known).0);
                break;
            }
            let seen: Vec<_> = back.iter().map(|p| self.again(*p, cell, probe, &mut known)).collect();
            for (i, now) in off.iter().zip(self.ways(&back, &seen)) {
                by[*i] = now;
            }
        }
        far
    }
}

/// A ball with waves and one that is pushed aside are where they should be, and every place is on the right side of them.
#[test]
fn shapes_are_moved() {
    use super::Moves;
    use orrastra_field::{Deform, nurbs, unit};
    use orrastra_geometry::{Formula, Math, ValueKind};
    use orrastra_render::Object;
    let (bench, _all) = super::bench();
    let name: Arc<str> = "a".into();
    let ball = Shape::new(ShapeKind::Surface(nurbs::Surface::sphere(0.5)), &name);
    let [n, p, own] = ["N", "P", "obj_own"].map(|name| Formula::attribute(name, ValueKind::Vector, [0.0; 3]));
    let waves = |by: &Formula| &n * ((by.pick(0) * 20.0).math(Math::Sine) * 0.05 + 0.1);
    let aside = Formula::vector([0.3, 0.0, 0.1]);
    let round = |at: P3| long(at) - (0.6 + 0.05 * (10.0 * unit(at)[0]).sin());
    let off = |at: P3| long(less(at, [0.3, 0.0, 0.1])) - 0.5;
    let plain = ShapeKind::Torus {
        at: [0.0; 3],
        degrees: [0.0; 3],
        size: [0.0, 0.5],
    };
    let plain = Shape::new(plain, &name);
    // a ball that is twisted is one still, but its gauge says less than how far off it is
    let change = Change::Deform(Deform::Twist { axis: 2, rate: 3.0 });
    let twisted = Shape::new(
        ShapeKind::Changed {
            of: plain.clone(),
            change,
        },
        &name,
    );
    // the way goes along the axes of the world, however the object is turned and mirrored
    let off_turned = |at: P3| long(less(at, [0.0, -0.3, -0.1])) - 0.5;
    let turned = Object {
        place: [[0.0, -1.0, 0.0, 5.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0]],
        ..Object::default()
    };
    for (ball, by, object, truth) in [
        (&ball, waves(&p), Object::default(), &round as &dyn Fn(P3) -> f64),
        (&ball, waves(&own), turned, &round),
        (&plain, aside.clone(), Object::default(), &off),
        (&plain, aside, turned, &off_turned),
        (&twisted, waves(&p), Object::default(), &round),
    ] {
        let moves = Moves { by, and_bumps: false };
        let how = Arc::new(Moved::new(moves, &object));
        let gauge = Arc::new(Gauge::new(ball));
        let Became::Moved(made) = moved(ball, &gauge, [Some(how)].into(), &bench).unwrap() else {
            panic!("it stays as it was")
        };
        let gauge = Gauge::new(&made);
        let mut probe = gauge.probe();
        let (mut worst, mut wrong) = (0f64, 0);
        for i in 0..20_000 {
            let at = [0.618_034, 0.754_878, 0.569_840].map(|by| (f64::from(i) * by).fract() * 2.0 - 1.0);
            let (is, was) = (probe.value(at), truth(at));
            wrong += usize::from(was.abs() > 2e-3 && (is > 0.0) != (was > 0.0));
            if was.abs() < 0.01 {
                worst = worst.max((is - was).abs());
            }
        }
        assert!(wrong == 0 && worst < 2e-3, "{wrong} on the wrong side, {worst} off");
        assert!(orrastra_field::Written::all(&gauge).1.is_empty());
    }
}

/// A wide and thin sheet is there wherever it stands, as thick as it was. One that is thinner yet says so.
#[test]
fn a_thin_sheet_stays() {
    use super::Moves;
    use orrastra_field::{Bend, Contour, Ends, Lean, Pulled};
    use orrastra_geometry::{Formula, ValueKind};
    use orrastra_render::Object;
    let (bench, _all) = super::bench();
    let sheet = |thick: f64, up: f64| {
        let none = Bend::default();
        let pulled = Pulled {
            at: [0.0, 0.0, up],
            degrees: [0.0; 3],
            off: [0.0; 3],
            along: 2,
            outline: Contour::Box,
            half: [5.0; 2],
            tall: 0.5 * thick,
            corner: none,
            low: none,
            high: none,
            turn: 0.0,
            lean: Lean::default(),
            ends: Ends::Edged,
            wall: 0.0,
            names: vec![],
            points: vec![],
        };
        let shape = Shape::new(ShapeKind::Pulled(pulled), &"a".into());
        let by = Formula::attribute("N", ValueKind::Vector, [0.0; 3]) * (0.05 * thick);
        let how = Arc::new(Moved::new(Moves { by, and_bumps: false }, &Object::default()));
        moved(&shape, &Arc::new(Gauge::new(&shape)), [Some(how)].into(), &bench).unwrap()
    };
    for up in [0.0, 0.004, 0.008, 0.012] {
        let Became::Moved(made) = sheet(0.01, 1.0 + up) else {
            panic!("it stays as it was")
        };
        let gauge = Gauge::new(&made);
        let mut probe = gauge.probe();
        for i in 0..100 {
            let at = [0.95 * f64::from(i % 10) - 4.3, 0.95 * f64::from(i / 10) - 4.3];
            let mut hit = |from: f64| {
                probe
                    .hit([at[0], at[1], 1.0 + from], [0.0, 0.0, -from], 2.0)
                    .unwrap()
                    .at[2]
            };
            let thick = hit(1.0) - hit(-1.0);
            assert!((thick - 0.011).abs() < 4e-3, "{thick} at {at:?}, {up} up");
        }
    }
    assert!(matches!(sheet(0.001, 0.0), Became::TooThin));
}

/// A thin plate on something large is there wherever it stands, also when it is a small part of the whole.
#[test]
fn a_plate_on_a_large_block_stays() {
    use super::Moves;
    use orrastra_field::{Bend, Contour, Ends, Lean, Operation, Pulled, Seam};
    use orrastra_geometry::{Formula, ValueKind};
    use orrastra_render::Object;
    let (bench, _all) = super::bench();
    let none = Bend::default();
    let slab = |at: P3, half: [f64; 2], tall: f64| {
        let pulled = Pulled {
            at,
            degrees: [0.0; 3],
            off: [0.0; 3],
            along: 2,
            outline: Contour::Box,
            half,
            tall,
            corner: none,
            low: none,
            high: none,
            turn: 0.0,
            lean: Lean::default(),
            ends: Ends::Edged,
            wall: 0.0,
            names: vec![],
            points: vec![],
        };
        Shape::new(ShapeKind::Pulled(pulled), &"a".into())
    };
    for up in [0.0, 0.011, 0.023] {
        let a = slab([0.0; 3], [2.5; 2], 0.5);
        let b = vec![slab([2.85, 0.0, 0.1 + up], [0.4, 0.35], 0.005)];
        let (how, seam) = (Operation::Union, Seam::SHARP);
        let shape = Shape::new(ShapeKind::Joined { a, b, how, seam }, &"j".into());
        let by = Formula::attribute("N", ValueKind::Vector, [0.0; 3]) * 0.0005;
        let moves = Arc::new(Moved::new(Moves { by, and_bumps: false }, &Object::default()));
        let gauge = Arc::new(Gauge::new(&shape));
        let Became::Moved(made) = moved(&shape, &gauge, [Some(moves)].into(), &bench).unwrap() else {
            continue;
        };
        let gauge = Gauge::new(&made);
        let met = gauge.probe().hit([2.9, 0.1, 2.0], [0.0, 0.0, -1.0], 4.0);
        assert!(met.is_some(), "{up} up");
    }
}
