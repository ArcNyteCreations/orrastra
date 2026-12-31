// SPDX-License-Identifier: GPL-3.0-or-later
//! Which points become one because they are close.
//!
//! How many pairs are close grows with the square of the points, so no list of them is ever held: only of points with few
//! others around them. The rest needs none.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::near::Points;
use orrastra_geometry::vector::Vector;
use orrastra_geometry::{Bench, Held};

/// For each point the lowest number of those it becomes one with.
pub(super) struct Joined(pub Vec<usize>);

impl Joined {
    pub fn new(points: usize) -> Joined {
        Joined((0..points).collect())
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    pub fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }

    pub fn all(mut self) -> Vec<usize> {
        (0..self.0.len()).map(|i| self.root(i)).collect()
    }
}

/// A point with more than this many around it is in a crowd.
const FEW: usize = 64;

/// Points that are close become one with the first of them: a point that nobody took yet takes all after it that are no farther
/// than `reach`. With `chain`, those near one of them too, and so on. `rows` are the points that take part.
pub(super) fn close(bench: &Bench, held: &Held, rows: &[u64], reach: f64, chain: bool) -> Result<Vec<usize>> {
    const PART: usize = 1024;
    const PARTS: usize = 32;
    // for each its places, the tree and the cells of a crowd, and the lists of one round
    bench.needs((320 * rows.len() + 12 * FEW * rows.len().min(PART * PARTS)) as u64)?;
    let place = rows.iter().map(|row| held.place[*row as usize]).collect();
    let points = Arc::new(Points::new(place, &|| bench.job.check())?);
    let mut to = Joined::new(rows.len());
    let mut crowd = vec![];
    // what is near is found for many at once, but who takes whom goes by their order
    for first in (0..rows.len()).step_by(PART * PARTS) {
        let ask = first..(first + PART * PARTS).min(rows.len());
        let ask: Arc<Vec<usize>> = Arc::new(ask.filter(|i| chain || to.0[*i] == *i).collect());
        let points_too = points.clone();
        let near = bench.job.share(ask.len().div_ceil(PART), move |part| {
            let mut all = vec![];
            for i in &ask[part * PART..((part + 1) * PART).min(ask.len())] {
                let (before, mut around) = (all.len(), 0);
                points_too.within(points_too.place(*i), reach, |j| {
                    if j != *i && (chain || j > *i) {
                        all.push((*i as u32, Some(j as u32)));
                    }
                    around += 1;
                    around <= FEW
                });
                if around > FEW {
                    all.truncate(before);
                    all.push((*i as u32, None));
                }
            }
            Ok(all)
        })?;
        for (i, j) in near.into_iter().flatten() {
            let i = i as usize;
            match j.map(|j| j as usize) {
                Some(j) if chain => to.join(i, j),
                Some(j) => {
                    if to.0[i] == i && to.0[j] == j {
                        to.0[j] = i;
                    }
                }
                None if chain => crowd.push(i),
                // those that take are farther than `reach` from each other, so only few of them look at the same point
                None if to.0[i] == i => {
                    bench.job.check()?;
                    points.within(points.place(i), reach, |j| {
                        if j > i && to.0[j] == j {
                            to.0[j] = i;
                        }
                        true
                    });
                }
                None => {}
            }
        }
    }
    join_crowd(&points, crowd, reach, &mut to, &|| bench.job.check())?;
    let mut all: Vec<usize> = (0..held.place.len()).collect();
    for (i, root) in to.all().into_iter().enumerate() {
        all[rows[i] as usize] = rows[root] as usize;
    }
    Ok(all)
}

/// A cell of the grid that sorts a crowd, by its number each way.
type Cell = [u64; 3];

/// Joins those of `crowd` that are near each other. In a cell so small that all in it are near each other they are one at once;
/// then a single near pair joins two cells.
fn join_crowd(
    points: &Points,
    crowd: Vec<usize>,
    reach: f64,
    to: &mut Joined,
    stop: &dyn Fn() -> Result<()>,
) -> Result<()> {
    let wide = reach.abs() / 3f64.sqrt() * 0.999;
    let same = reach * reach == 0.0; // only what is at the same place
    let at = |p: Vector| p.map(|x| if same { x } else { (x / wide).floor() } + 0.0); // no -0
    let mut sorted: Vec<(Cell, usize)> = crowd
        .into_iter()
        .map(|i| (at(points.place(i)).map(f64::to_bits), i))
        .collect();
    stop()?;
    sorted.sort_unstable();
    let cells: Vec<&[(Cell, usize)]> = sorted.chunk_by(|a, b| a.0 == b.0).collect();
    for cell in &cells {
        cell.iter().for_each(|(_, i)| to.join(cell[0].1, *i));
    }
    if same {
        return Ok(());
    }
    let known: HashMap<Cell, usize> = cells.iter().enumerate().map(|(n, cell)| (cell[0].0, n)).collect();
    let boxes = cells.iter().map(|cell| {
        let all = cell.iter().map(|(_, i)| points.place(*i));
        all.fold([[f64::MAX; 3], [f64::MIN; 3]], |[low, high], p| {
            let end = |a: Vector, pick: fn(f64, f64) -> f64| std::array::from_fn(|k| pick(a[k], p[k]));
            [end(low, f64::min), end(high, f64::max)]
        })
    });
    let boxes: Vec<[Vector; 2]> = boxes.collect();
    // `reach` is less than two cells; each pair of cells is looked at from one side
    let each = || (-2..=2).map(f64::from);
    let steps = each().flat_map(|x| each().flat_map(move |y| each().map(move |z| [x, y, z])));
    let steps: Vec<Vector> = steps.filter(|step| *step > [0.0; 3]).collect();
    for (n, cell) in cells.iter().enumerate() {
        if n % 256 == 0 {
            stop()?;
        }
        let own = cell[0].0.map(f64::from_bits);
        for step in &steps {
            let other: Vector = std::array::from_fn(|k| own[k] + step[k] + 0.0);
            let Some(other) = known.get(&other.map(f64::to_bits)) else {
                continue;
            };
            if to.root(cell[0].1) == to.root(cells[*other][0].1) {
                continue;
            }
            let (few, many) = if cell.len() < cells[*other].len() {
                (n, *other)
            } else {
                (*other, n)
            };
            let (few, many, around) = (cells[few], cells[many], boxes[many]);
            let there = |i: usize| at(points.place(i)).map(f64::to_bits) == many[0].0;
            for (_, i) in few {
                // others of that cell that are in no crowd are near all the same, and joined with it
                if points.any_within(points.place(*i), reach, around, there) {
                    to.join(*i, many[0].1);
                    break;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use orrastra_geometry::random::Random;
    use orrastra_geometry::vector::{dot, less};
    use orrastra_jobs::{Jobs, Urgency};
    use orrastra_store::{Budget, Store};

    use super::*;

    fn with_bench(hold: u64, test: impl FnOnce(Bench)) {
        let folder = tempfile::tempdir().unwrap();
        let budget = Budget::new(hold);
        let store = Store::new(folder.path().into(), false, &budget, 1 << 30, |_| None);
        let jobs = Jobs::new(4, &budget);
        let (to, from) = std::sync::mpsc::channel();
        let work = move |job: &Arc<orrastra_jobs::Job>| Ok(to.send(job.clone())?);
        jobs.start("", "Test", Urgency::Hand, work, |_| {});
        let job = from.recv().unwrap();
        test(Bench { job, store });
    }

    fn only_points(place: Vec<Vector>) -> Held {
        Held {
            place,
            point: vec![],
            start: vec![0],
            closed: vec![],
        }
    }

    /// The same as from looking at every pair: alone, in crowds, at the same place, and just as far as counts.
    #[test]
    fn the_same_points_join_as_by_every_pair() {
        with_bench(1 << 30, |bench| {
            let mut random = Random::new(&[7]);
            for (round, reach) in [0.0, 0.01, 0.05, 0.1, 0.25, 0.3, 1.0, 5.0].into_iter().enumerate() {
                for steps in [8.0, 1e6] {
                    // some in a heap, some far apart, some on a grid
                    let place: Vec<Vector> = (0..1500)
                        .map(|i| {
                            let wide = [0.2, 3.0, 1.0][i % 3];
                            let p: Vector = random.numbers();
                            p.map(|x| f64::from(((x - 0.5) * wide * steps).round() as f32 / steps as f32))
                        })
                        .collect();
                    let rows: Vec<u64> = (0..1500).filter(|i| i % 7 != round as u64 % 7).collect();
                    let near = |a: u64, b: u64| {
                        let way = less(place[a as usize], place[b as usize]);
                        dot(way, way) <= reach * reach
                    };
                    let (mut first, mut all) = ((0..1500).collect::<Vec<_>>(), Joined::new(1500));
                    for (n, a) in rows.iter().enumerate() {
                        for b in &rows[n + 1..] {
                            let (i, j) = (*a as usize, *b as usize);
                            if near(*a, *b) {
                                all.join(i, j);
                                if first[i] == i && first[j] == j {
                                    first[j] = i;
                                }
                            }
                        }
                    }
                    let held = only_points(place);
                    let ours = |chain| close(&bench, &held, &rows, reach, chain).unwrap();
                    assert!(ours(false) == first, "{reach} m, 1 / {steps} m");
                    assert!(ours(true) == all.all(), "{reach} m, 1 / {steps} m, in a chain");
                }
            }
        });
    }

    /// Every pair of these was held once, 15 GB of them, and a drag at the distance ended the program.
    #[test]
    fn a_distance_too_large_does_no_harm() {
        with_bench(200 << 20, |bench| {
            let grid = |i: usize| [(i % 500) as f64, (i / 500) as f64, 0.0].map(|x| x as f32 / 500.0);
            let grid: Vec<Vector> = (0..250_000).map(|i| grid(i).map(f64::from)).collect();
            let rows: Vec<u64> = (0..250_000).collect();
            let began = Instant::now();
            for (place, reach) in [(grid.clone(), 0.1), (grid, 3.0), (vec![[1.0; 3]; 250_000], 1.0)] {
                let held = only_points(place);
                let to = close(&bench, &held, &rows, reach, true).unwrap();
                assert!(to.iter().all(|i| *i == 0), "all hang together");
                let to = close(&bench, &held, &rows, reach, false).unwrap();
                let left = to.iter().enumerate().filter(|(i, to)| i == *to).count();
                assert!(left < 200, "{left} are left");
            }
            assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
            // the most memory this program ever had, where the system says so
            let told = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
            let most = told
                .lines()
                .find_map(|line| line.strip_prefix("VmHWM:")?.strip_suffix("kB"));
            let most: u64 = most.map_or(0, |kb| kb.trim().parse().unwrap());
            assert!(most < 500_000, "{most} kB");
        });
    }
}
