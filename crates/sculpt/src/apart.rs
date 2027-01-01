// SPDX-License-Identifier: GPL-3.0-or-later
//! Two lips, or a finger beside another: what lies near what a brush has hold of, but isn't one with it there, stays where it is.

use std::sync::Arc;

use anyhow::Result;
use orrastra_jobs::Job;

use crate::clay::{Ground, I3, P3, cell};
use crate::rules::Press;

/// What a brush has hold of.
const HELD: u8 = 1;
const OTHER: u8 = 2;
/// Above so many corners the pull takes all along.
const MANY: usize = 1_500_000;
/// Where the two are one, both are known so many corners into each other, or there would be a notch.
const OVER: usize = 2;

/// Distances to what is held and to the rest, each as if the other weren't there, on a grid around a pull.
pub(crate) struct Apart {
    low: I3,
    size: [usize; 3],
    cell: f64,
    parts: Vec<u8>,
    to: [Vec<f32>; 2],
}

/// The corners around, in rows of a grid of this size.
fn beside(size: [usize; 3], i: usize) -> impl Iterator<Item = usize> {
    let steps = [size[1] * size[2], size[2], 1];
    let at = [i / steps[0], i / steps[1] % size[1], i % size[2]];
    (0..3).flat_map(move |k| {
        let down = (at[k] > 0).then(|| i - steps[k]);
        let up = (at[k] + 1 < size[k]).then(|| i + steps[k]);
        [down, up].into_iter().flatten()
    })
}

impl Apart {
    /// None where the brush has hold of all there is under it.
    pub fn of(job: &Arc<Job>, ground: &Arc<Ground>, press: &Press, fine: i32) -> Result<Option<Apart>> {
        let cell = cell(fine);
        let far = press.dab.radius * press.longest();
        let [low, high] = press.reach;
        let low = low.map(|x| (x / cell).floor() as i64 - 1);
        let size: [usize; 3] = std::array::from_fn(|k| ((high[k] / cell).ceil() as i64 + 2 - low[k]) as usize);
        if size.iter().map(|n| *n as f64).product::<f64>() > MANY as f64 {
            return Ok(None);
        }
        let place = move |i: usize| -> P3 {
            let at = [i / (size[1] * size[2]), i / size[2] % size[1], i % size[2]];
            std::array::from_fn(|k| (low[k] + at[k] as i64) as f64 * cell)
        };
        let row = size[1] * size[2];
        let of = ground.clone();
        let rows = job.share(size[0], move |x| {
            let mut probe = of.below.look();
            let values = (x * row..(x + 1) * row).map(|i| of.value(&mut probe, place(i), fine, 0.0) as f32);
            let values: Vec<f32> = values.collect();
            probe.check()?;
            Ok(values)
        })?;
        let values = rows.concat();

        // what is one with the place under the brush, as far as the brush reaches
        let middle = press.dab.at;
        let off = |i: usize| {
            let p = place(i);
            (0..3).map(|k| (p[k] - middle[k]).powi(2)).sum::<f64>().sqrt()
        };
        let under = |i: &usize| values[*i] < 0.0 && off(*i) <= far;
        let all: Vec<usize> = (0..values.len()).filter(under).collect();
        let near = |a: &&usize, b: &&usize| off(**a).total_cmp(&off(**b)).then(a.cmp(b));
        let Some(first) = all.iter().min_by(near).filter(|i| off(**i) <= 3.0 * cell) else {
            return Ok(None);
        };
        let mut parts = vec![0u8; values.len()];
        let mut next = vec![*first];
        parts[*first] = HELD;
        while let Some(i) = next.pop() {
            for j in beside(size, i).filter(under) {
                if parts[j] == 0 {
                    parts[j] = HELD;
                    next.push(j);
                }
            }
        }
        // what is thinner than the cells falls into crumbs on the grid, so nobody can say what it is one with
        let is_thick = |of: &[usize]| of.iter().any(|i| f64::from(values[*i]) < -cell);
        let held: Vec<usize> = all.iter().copied().filter(|i| parts[*i] == HELD).collect();
        if !is_thick(&held) {
            return Ok(None);
        }
        let mut others = false;
        for &i in &all {
            if parts[i] != 0 {
                continue;
            }
            let (mut one, mut next) = (vec![i], vec![i]);
            parts[i] = OTHER;
            while let Some(i) = next.pop() {
                for j in beside(size, i).filter(under) {
                    if parts[j] == 0 {
                        parts[j] = OTHER;
                        one.push(j);
                        next.push(j);
                    }
                }
            }
            if is_thick(&one) {
                others = true;
            } else {
                one.iter().for_each(|i| parts[*i] = HELD);
            }
        }
        if !others {
            return Ok(None);
        }
        // from there both grow through the rest of the shape
        let mut front = all;
        while !front.is_empty() {
            let mut more = vec![];
            for i in front {
                for j in beside(size, i) {
                    if values[j] < 0.0 && parts[j] == 0 {
                        parts[j] = parts[i];
                        more.push(j);
                    }
                }
            }
            front = more;
        }
        for (part, _) in parts.iter_mut().zip(&values).filter(|(p, v)| **p == 0 && **v < 0.0) {
            *part = OTHER;
        }
        job.check()?;
        for _ in 0..OVER {
            let was = parts.clone();
            for (i, part) in parts.iter_mut().enumerate().filter(|(_, part)| **part != 0) {
                *part |= beside(size, i).fold(0, |all, j| all | was[j]);
            }
        }
        // outside, each place belongs to what is nearest: to where the distance falls
        let mut outside: Vec<usize> = (0..values.len()).filter(|i| values[*i] >= 0.0).collect();
        outside.sort_unstable_by(|a, b| values[*a].total_cmp(&values[*b]).then(a.cmp(b)));
        for i in outside {
            let known = beside(size, i).filter(|j| parts[*j] != 0);
            let least = known.min_by(|a, b| values[*a].total_cmp(&values[*b]).then(a.cmp(b)));
            parts[i] = least.map_or(OTHER, |j| parts[j]);
        }
        job.check()?;
        let to = [HELD, OTHER].map(|part| {
            let known = |i: usize| if parts[i] & part != 0 { values[i] } else { f32::MAX };
            let mut to: Vec<f32> = (0..values.len()).map(known).collect();
            spread(&mut to, size, cell as f32);
            to
        });
        Ok(Some(Apart {
            low,
            size,
            cell,
            parts,
            to,
        }))
    }

    /// What is at a place after a pull brought it there from another one.
    pub fn joined(&self, p: P3, from: P3, mut value: impl FnMut(P3) -> f64) -> f64 {
        let held = self.to(0, from, &mut value);
        held.min(self.to(1, p, &mut value))
    }

    fn to(&self, part: usize, p: P3, value: &mut impl FnMut(P3) -> f64) -> f64 {
        let at = p.map(|x| x / self.cell);
        let low: I3 = std::array::from_fn(|k| at[k].floor() as i64 - self.low[k]);
        if (0..3).any(|k| low[k] < 0 || low[k] + 1 >= self.size[k] as i64) {
            return value(p);
        }
        let on: P3 = std::array::from_fn(|k| at[k] - at[k].floor());
        let corners: [usize; 8] =
            std::array::from_fn(|c| (0..3).fold(0, |i, k| i * self.size[k] + low[k] as usize + (c >> (2 - k) & 1)));
        if corners.iter().all(|i| self.parts[*i] & (1 << part) != 0) {
            return value(p);
        }
        let share = |c: usize| {
            (0..3)
                .map(|k| if c >> (2 - k) & 1 == 1 { on[k] } else { 1.0 - on[k] })
                .product::<f64>()
        };
        corners
            .iter()
            .enumerate()
            .map(|(c, i)| share(c) * f64::from(self.to[part][*i]))
            .sum()
    }
}

/// Goes on with distances where there are none. A little less than they are, as the ways go along the grid.
fn spread(to: &mut [f32], size: [usize; 3], cell: f32) {
    const LESS: f32 = 0.9;
    let none: Vec<bool> = to.iter().map(|v| *v == f32::MAX).collect();
    let many = to.len() as i64;
    let steps = [(size[1] * size[2]) as i64, size[2] as i64, 1];
    let ways: Vec<(I3, f32)> = crate::clay::ways()
        .map(|way| {
            (
                way,
                way.iter().map(|x| (x * x) as f32).sum::<f32>().sqrt() * LESS * cell,
            )
        })
        .collect();
    for turn in 0..4 {
        let back = turn % 2 == 1;
        for n in 0..many {
            let i = if back { many - 1 - n } else { n };
            if !none[i as usize] {
                continue;
            }
            let at = [i / steps[0], i / steps[1] % size[1] as i64, i % steps[1]];
            let mut best = to[i as usize];
            for (way, far) in &ways {
                if (0..3).all(|k| (0..size[k] as i64).contains(&(at[k] + way[k]))) {
                    let j = i + (0..3).map(|k| way[k] * steps[k]).sum::<i64>();
                    let from = to[j as usize];
                    if from < f32::MAX {
                        best = best.min(from.max(0.0) + far);
                    }
                }
            }
            to[i as usize] = best;
        }
    }
}
