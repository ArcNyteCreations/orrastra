// SPDX-License-Identifier: GPL-3.0-or-later
//! A drawn outline can have hundreds of points, and looking at all of them for every step of every ray is slow. So a flat grid
//! over the outline notes for each of its cells which sides can be the nearest there. The card then looks at a few.
//! `drawn_near` in shaders/solids.slang reads what is written here.

use std::collections::HashMap;

use crate::outline::{Beside, LIFTED, LinePoint, beside, bounds, drawn};
use crate::solid::Point;

/// With fewer points a look at all of them is as quick.
const FEW: usize = 8;

struct Making<'a> {
    points: &'a [Point],
    low: [f32; 2],
    cell: [f32; 2],
    n: u32,
    /// Nearer to the outline than this the distance has to be right. Farther off a smaller one does.
    exact: f32,
    /// In which row its sides start, how many there are, and whether its middle is inside (-1) or outside (1) of the
    /// straight lines between the points. The last number is 1 when some of its sides are bent. Without sides it is a distance that
    /// holds in all of the cell.
    cells: Vec<Point>,
    /// Where each side ends and starts. Where one of a list is bent, the bends of all follow, four in a row.
    sides: Vec<Point>,
    /// Cells beside each other often have the same sides, which are then kept once.
    lists: HashMap<Vec<u32>, usize>,
}

/// The grid as rows of four numbers: the first corner and a cell's size, how many cells each way, the cells, the sides.
/// (Plain numbers on purpose. With whole numbers packed in pairs, Mesa's software driver worked out wrong places.)
pub(crate) fn grid(points: &[Point], exact: f32) -> Option<Vec<Point>> {
    if points.len() <= FEW {
        return None;
    }
    let n = match points.len() {
        0..=24 => 8,
        25..=96 => 16,
        _ => 32,
    };
    let line: Vec<LinePoint> = points
        .iter()
        .map(|&[x, y, _, bend]| [x, y, bend].map(f64::from))
        .collect();
    let [low, high] = bounds(&line).map(|p| p.map(|x| x as f32));
    let [x, y] = [0, 1].map(|k| (low[k], high[k])).map(|(a, b)| {
        let more = exact + 1.0e-3 * (b - a) + 1.0e-3;
        (a - more, (b - a + 2.0 * more) / n as f32)
    });
    let mut making = Making {
        points,
        low: [x.0, y.0],
        cell: [x.1, y.1],
        n,
        exact,
        cells: vec![[0.0; 4]; (n * n) as usize],
        sides: vec![],
        lists: HashMap::new(),
    };
    let sides = (0..points.len() as u32).filter(|&i| points[before(points, i)][3] < LIFTED as f32);
    making.look([0, 0], n, &sides.collect::<Vec<_>>());
    let head = [making.low[0], making.low[1], making.cell[0], making.cell[1]];
    let rest = making.cells.into_iter().chain(making.sides);
    Some([head, [n as f32, 0.0, 0.0, 0.0]].into_iter().chain(rest).collect())
}

impl Making<'_> {
    /// Goes through a square of `n` cells each way, from `at` on. `near` are the sides that matter somewhere in it.
    fn look(&mut self, at: [u32; 2], n: u32, near: &[u32]) {
        let half = [0, 1].map(|k| 0.5 * n as f32 * self.cell[k]);
        let middle = [0, 1].map(|k| self.low[k] + at[k] as f32 * self.cell[k] + half[k]);
        let reach = half[0].hypot(half[1]) * 1.001;
        let far: Vec<f32> = near.iter().map(|&i| self.beside(i, middle).far.sqrt()).collect();
        let least = far.iter().fold(f32::MAX, |a, &b| a.min(b));
        // From anywhere in here the nearest side is no farther than `least + reach`, and this one no nearer than `far - reach`.
        let kept = near
            .iter()
            .zip(&far)
            .filter(|(_, far)| **far <= (least + 2.0 * reach) * 1.0001);
        let kept: Vec<u32> = kept.map(|(i, _)| *i).collect();
        if n > 1 {
            for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                self.look([at[0] + x * n / 2, at[1] + y * n / 2], n / 2, &kept);
            }
            return;
        }
        let inside = drawn(middle, self.points.iter().map(|&[x, y, _, bend]| [x, y, bend])) < 0.0;
        let sign = |inside: bool| if inside { -1.0 } else { 1.0 };
        let cell = (at[1] * self.n + at[0]) as usize;
        // Next to nothing would pass for the surface, so one distance for all of a cell has to be as large as the cell.
        self.cells[cell] = if least - reach > self.exact.max(reach) {
            [0.0, 0.0, sign(inside), sign(inside) * (least - reach)]
        } else {
            let (many, points) = (kept.len() as f32, self.points);
            // what lies between a bent side and its chord, the card works out for the place itself
            let between = kept.iter().filter(|i| self.beside(**i, middle).between).count();
            let inside = inside != (between % 2 == 1);
            let bends: Vec<f32> = kept.iter().map(|&i| points[before(points, i)][3]).collect();
            let bent = bends.iter().any(|b| *b != 0.0);
            let first = *self.lists.entry(kept).or_insert_with_key(|kept| {
                let first = 2 + self.cells.len() + self.sides.len();
                let side = |&i: &u32| {
                    let ([x, y, ..], [u, v, ..]) = (points[i as usize], points[before(points, i)]);
                    [x, y, u, v]
                };
                self.sides.extend(kept.iter().map(side));
                if bent {
                    let four = |some: &[f32]| std::array::from_fn(|k| some.get(k).copied().unwrap_or(0.0));
                    self.sides.extend(bends.chunks(4).map(four));
                }
                first
            });
            [first as f32, many, sign(inside), f32::from(u8::from(bent))]
        };
    }

    /// What a place is to the side that ends at point `i`.
    fn beside(&self, i: u32, p: [f32; 2]) -> Beside<f32> {
        let ([x, y, ..], [u, v, _, bend]) = (self.points[i as usize], self.points[before(self.points, i)]);
        beside(p, [u, v], [x, y], bend)
    }
}

/// The point that side `i` starts from.
fn before(points: &[Point], i: u32) -> usize {
    (i as usize + points.len() - 1) % points.len()
}
