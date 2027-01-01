// SPDX-License-Identifier: GPL-3.0-or-later
//! How far off the surface of a bent shape is. Its gauge only tells on which side of it a place lies, and going down to the surface from each
//! place takes too long. So the surface is found once, wherever it crosses a line between two corners of a cell, and places are measured
//! from there.

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{Gauge, Probe, Tiles};
use orrastra_geometry::Bench;
use orrastra_geometry::near::Points;
use orrastra_geometry::vector::{dot, less, long, plus};

use super::shapes::{CELLS, I3, P3, every, index, place};

/// Farther than so many cells from the surface it is enough to know about how far it is, and never too much.
const EXACT: f64 = 1.0;
/// No place on the surface is farther than so many cells from a spot.
const APART: f64 = 0.9;
/// Boxes of so many cells along a side aren't halved any more.
const SMALL: i64 = 2;
/// So many tiles at once.
const TILES: usize = 32;

/// A place on the surface.
struct Spot {
    at: P3,
    /// Which way it faces there, and how fast the gauge grows that way. None where the gauge jumps from one side to the other.
    up: Option<(P3, f64)>,
}

/// The surface, by places on it that are less than a cell apart.
pub(crate) struct Spots {
    spots: Vec<Spot>,
    /// Those of each tile.
    of: BTreeMap<I3, Range<usize>>,
    places: Points,
    cell: f64,
}

/// The side of the surface at a spot, and how far off that is from somewhere.
type Side = (f64, usize);

impl Spots {
    /// The tiles that the surface goes through.
    pub fn tiles(&self) -> impl Iterator<Item = I3> {
        self.of.keys().copied()
    }

    /// Whether it goes through this tile or one beside it.
    pub fn is_near(&self, tile: I3) -> bool {
        self.around(tile).next().is_some()
    }

    fn around(&self, tile: I3) -> impl Iterator<Item = Range<usize>> {
        let beside = every([-1; 3], [1; 3]).map(move |by| [0, 1, 2].map(|k| tile[k] + by[k]));
        beside.filter_map(|tile| self.of.get(&tile).cloned())
    }

    /// From some of the tiles that it goes through, all others between the first and the last one along each axis are found.
    pub fn new(gauge: &Arc<Gauge>, some: Vec<I3>, room: [I3; 2], cell: f64, bench: &Bench) -> Result<Spots> {
        let [first, last] = room;
        let is_in = |tile: &I3| (0..3).all(|k| (first[k]..=last[k]).contains(&tile[k]));
        let mut wave = some;
        wave.extend(both_sides(gauge, room, cell, bench)?);
        let (mut asked, mut of) = (HashSet::new(), BTreeMap::new());
        loop {
            wave.retain(|tile| is_in(tile) && asked.insert(*tile));
            if wave.is_empty() {
                break;
            }
            let all = Arc::<[I3]>::from(std::mem::take(&mut wave));
            let (gauge, tiles) = (gauge.clone(), all.clone());
            let made = bench.job.share(all.len().div_ceil(TILES), move |i| {
                let mut probe = gauge.probe();
                let some = tiles[i * TILES..].iter().take(TILES);
                let made: Vec<_> = some.map(|tile| in_tile(*tile, cell, &mut probe)).collect();
                probe.check()?;
                Ok(made)
            })?;
            for (tile, made) in all.iter().zip(made.into_iter().flatten()) {
                // it goes on in the tiles beside its outer cells
                for spot in &made {
                    let at = [0, 1, 2].map(|k| spot.at[k] / cell - (tile[k] * CELLS) as f64);
                    let from = at.map(|x| -i64::from(x < 1.0));
                    let to = at.map(|x| i64::from(x > (CELLS - 1) as f64));
                    wave.extend(every(from, to).map(|by| [0, 1, 2].map(|k| tile[k] + by[k])));
                }
                if !made.is_empty() {
                    of.insert(*tile, made);
                }
            }
        }
        let mut spots = vec![];
        let of = of.into_iter().map(|(tile, made)| {
            let first = spots.len();
            spots.extend(made);
            (tile, first..spots.len())
        });
        let of = of.collect();
        Ok(Spots {
            places: Points::new(spots.iter().map(|spot| spot.at).collect(), &|| bench.job.check())?,
            spots,
            of,
            cell,
        })
    }

    /// How far off the surface is from a place where the gauge has this value, and which way it faces there.
    pub fn from(&self, p: P3, value: f64, probe: &mut Probe) -> (f64, P3) {
        let Some(&(far, first)) = self.places.nearest(p, 1).first() else {
            return (value, [0.0; 3]);
        };
        let far = far.sqrt();
        let mut best = None;
        if far < (EXACT + APART) * self.cell {
            self.places.within(p, far + APART * self.cell, |i| {
                self.side(p, value, i, &mut best);
                true
            });
        } else {
            self.side(p, value, first, &mut best);
        }
        self.down(p, value, best, first, probe)
    }

    /// The same for the corners of a tile, of which these are the values. The surface is near to it. Farther off than a tile is
    /// wide it says no more than that.
    pub fn corners(&self, tile: I3, values: &[f64], probe: &mut Probe) -> Vec<(f64, P3)> {
        let places: Vec<P3> = every([0; 3], [CELLS; 3]).map(|at| place(tile, at, self.cell)).collect();
        let mut best = vec![None; values.len()];
        let reach = EXACT + APART;
        for i in self.around(tile).flatten() {
            let at = [0, 1, 2].map(|k| self.spots[i].at[k] / self.cell - (tile[k] * CELLS) as f64);
            // the corner next to it at least, from where others hear of it
            let next = at.map(|x| (x.round() as i64).clamp(0, CELLS));
            let from = [0, 1, 2].map(|k| ((at[k] - reach).ceil() as i64).clamp(0, next[k]));
            let to = [0, 1, 2].map(|k| ((at[k] + reach).floor() as i64).clamp(next[k], CELLS));
            for corner in every(from, to).map(index) {
                self.side(places[corner], values[corner], i, &mut best[corner]);
            }
        }
        // what is the nearest for a corner can be it for the next one too: all that way and back along each axis
        for (axis, step) in [(0, index([1, 0, 0])), (1, index([0, 1, 0])), (2, index([0, 0, 1]))] {
            let mut last = [CELLS; 3];
            last[axis] = 0;
            for row in every([0; 3], last).map(index) {
                let on = |k: i64| row + k as usize * step;
                for (from, to) in (0..CELLS)
                    .map(|k| (on(k), on(k + 1)))
                    .chain((0..CELLS).rev().map(|k| (on(k + 1), on(k))))
                {
                    if let Some((_, i)) = best[from] {
                        self.side(places[to], values[to], i, &mut best[to]);
                    }
                }
            }
        }
        // what lies beyond the next tiles nobody looked at, and it can be as near as this
        let most = CELLS as f64 * self.cell;
        let all = places.iter().zip(values).zip(best);
        let all = all.map(|((p, value), best)| match best {
            Some((far, i)) if far < most => self.down(*p, *value, best, i, probe),
            Some(_) => (most.copysign(*value), [0.0; 3]),
            None => self.from(*p, *value, probe),
        });
        all.collect()
    }

    /// Looks whether the surface is nearer on the side of this spot. That goes on no farther than to the next spot.
    fn side(&self, p: P3, value: f64, i: usize, best: &mut Option<Side>) {
        let spot = &self.spots[i];
        let way = less(p, spot.at);
        let far = match spot.up {
            Some((up, _)) => {
                let off = dot(way, up);
                if off != 0.0 && (off > 0.0) != (value > 0.0) {
                    return;
                }
                let along = (dot(way, way) - off * off).max(0.0).sqrt();
                let past = (along - APART * self.cell).max(0.0);
                (off * off + past * past).sqrt()
            }
            None => long(way),
        };
        if best.is_none_or(|old| (far, i) < old) {
            *best = Some((far, i));
        }
    }

    /// From a place to the nearest side, or to this spot where there is none.
    fn down(&self, p: P3, value: f64, side: Option<Side>, spot: usize, probe: &mut Probe) -> (f64, P3) {
        let sign = if value > 0.0 { 1.0 } else { -1.0 };
        let to = |q: P3| {
            let way = less(p, q);
            let far = long(way) * sign;
            (far, if far == 0.0 { [0.0; 3] } else { way.map(|x| x / far) })
        };
        let (far, i) = side.unwrap_or((0.0, spot));
        let q = self.spots[i].at;
        let Some((up, much)) = self.spots[i].up.filter(|_| side.is_some()) else {
            return to(q);
        };
        if far > EXACT * self.cell {
            return (far * sign, up);
        }
        let off = dot(less(p, q), up);
        let foot = plus(p, up, -off);
        if let Some(by) = self.lies(foot, up, much, probe) {
            return (((off - by) * sign).max(0.0) * sign, up);
        }
        // it ends between the spot and there, at an edge
        let along = less(foot, q);
        let (mut is, mut ends, mut last) = (0.0, 1.0, q);
        for _ in 0..5 {
            let half = 0.5 * (is + ends);
            let at = plus(q, along, half);
            match self.lies(at, up, much, probe) {
                Some(by) => (is, last) = (half, plus(at, up, by)),
                None => ends = half,
            }
        }
        to(last)
    }

    /// How far up from a place close to it the surface lies. None: not near there.
    fn lies(&self, p: P3, up: P3, much: f64, probe: &mut Probe) -> Option<f64> {
        let (mut by, mut last) = (0.0, None);
        let mut much = much;
        for _ in 0..4 {
            let left = probe.value(plus(p, up, by));
            if left.abs() < 0.005 * self.cell * much {
                return Some(by);
            }
            if let Some((was, before)) = last {
                let slope: f64 = (left - before) / (by - was);
                if slope < 0.3 * much {
                    return None;
                }
                much = slope;
            }
            last = Some((by, left));
            by -= left / much;
            if by.abs() > 0.5 * self.cell {
                return None;
            }
        }
        None
    }
}

/// Of these tiles those with corners on both sides of the surface.
fn both_sides(gauge: &Arc<Gauge>, [first, last]: [I3; 2], cell: f64, bench: &Bench) -> Result<Vec<I3>> {
    let (gauge, size) = (gauge.clone(), CELLS as f64 * cell);
    let wide = [0, 1, 2].map(|k| (last[k] - first[k] + 2) as usize);
    let sheets = bench.job.share(wide[0], move |i| {
        let mut probe = gauge.probe();
        let x = first[0] + i as i64;
        let all = every([x, first[1], first[2]], [x, last[1] + 1, last[2] + 1]);
        let all: Vec<bool> = all.map(|at| probe.value(at.map(|x| x as f64 * size)) > 0.0).collect();
        probe.check()?;
        Ok(all)
    })?;
    let is_out = |at: I3| sheets[at[0] as usize][at[1] as usize * wide[2] + at[2] as usize];
    let all = every([0; 3], [0, 1, 2].map(|k| last[k] - first[k])).filter(|tile| {
        let out = every([0; 3], [1; 3]).filter(|by| is_out([0, 1, 2].map(|k| tile[k] + by[k])));
        out.count() % 8 != 0
    });
    Ok(all.map(|tile| [0, 1, 2].map(|k| tile[k] + first[k])).collect())
}

/// Where the surface crosses the lines between the corners of a tile, but for those that the next tiles have too.
fn in_tile(tile: I3, cell: f64, probe: &mut Probe) -> Vec<Spot> {
    let mut made = vec![];
    let first = place(tile, [0; 3], cell);
    let mut cells = vec![];
    let mut boxes = vec![([0; 3], [CELLS; 3])];
    while let Some((from, to)) = boxes.pop() {
        // what the gauge knows of all in a box is much less for a large one
        let middle = [0, 1, 2].map(|k| first[k] + 0.5 * (from[k] + to[k]) as f64 * cell);
        let [least, most] = probe.look(middle, 0.501 * cell * long([0, 1, 2].map(|k| (to[k] - from[k]) as f64)));
        if least > 0.0 || most < 0.0 {
            continue;
        }
        if to[0] - from[0] <= SMALL {
            cells.extend(every(from, to.map(|x| x - 1)));
            continue;
        }
        let half = [0, 1, 2].map(|k| (from[k] + to[k] + 1) / 2);
        for side in every([0; 3], [1; 3]) {
            let end = |k: usize| {
                if side[k] == 0 {
                    (from[k], half[k])
                } else {
                    (half[k], to[k])
                }
            };
            let ends = [0, 1, 2].map(end);
            boxes.push((ends.map(|e| e.0), ends.map(|e| e.1)));
        }
    }
    let mut values = vec![None; Tiles::CORNERS];
    let mut value =
        |at: I3, probe: &mut Probe| *values[index(at)].get_or_insert_with(|| probe.value(place(tile, at, cell)));
    for at in cells {
        let here = value(at, probe);
        for axis in 0..3 {
            let mut next = at;
            next[axis] += 1;
            let there = value(next, probe);
            if (here > 0.0) == (there > 0.0) {
                continue;
            }
            let from = place(tile, at, cell);
            let on = |by: f64| {
                let mut p = from;
                p[axis] += by * cell;
                p
            };
            let (mut a, mut b) = ((0.0, here), (1.0, there));
            let (mut by, mut left) = (0.5, f64::MAX);
            let small = 0.002 * cell;
            for i in 0..12 {
                // straight from one to the other, and by halves where that leads nowhere
                by = match i % 3 {
                    2 => 0.5 * (a.0 + b.0),
                    _ => a.0 + (b.0 - a.0) * (a.1 / (a.1 - b.1)),
                };
                left = probe.value(on(by));
                if left.abs() < small * 0.1 {
                    break;
                }
                if (left > 0.0) == (a.1 > 0.0) {
                    a = (by, left);
                } else {
                    b = (by, left);
                }
            }
            let p = on(by);
            // to one side each way, as at an edge it would be between the two otherwise
            let step = 0.02 * cell;
            let way = [0, 1, 2].map(|k| {
                let mut beside = p;
                beside[k] += step;
                (probe.value(beside) - left) / step
            });
            let much = long(way);
            let is_smooth = left.abs() < small && much > 1e-3 && much < 1.5;
            let up = is_smooth.then(|| (way.map(|x| x / much), much));
            made.push(Spot { at: p, up });
        }
    }
    made
}
