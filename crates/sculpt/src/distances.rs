// SPDX-License-Identifier: GPL-3.0-or-later
//! How far places beside a bevel are from the surface. Its own numbers say that only on the surface: a little farther away they stay as
//! they are, or jump. A brush that moves such numbers along, or keeps what lies between them, would leave splinters.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use orrastra_field::{Probe, Tiles, add, dot, long, scale, sub};

use crate::blocks::{MANY, between};
use crate::clay::{P3, Slot};

/// So many cells around a tile are looked at, and no distance is followed farther.
const AROUND: usize = 4;
/// The corners looked at along an axis.
const WIDE: usize = Tiles::SIDE + 2 * AROUND;
/// So many corners along an axis are asked about at once.
const GROUP: usize = 4;
const GROUPS: usize = WIDE / GROUP;
const STEPS: [usize; 3] = [WIDE * WIDE, WIDE, 1];
/// Numbers that grow less or more than this from one cell to the next, as a part of its size, aren't distances.
const STEADY: [f64; 2] = [0.9, 1.1];
/// So near the surface, in cells, the shape's own numbers are right again.
const NEAR: f64 = 0.25;

/// The distances at the corners of a tile. None where the shape's own numbers are right.
pub(crate) type Measured = Option<Arc<[f32]>>;

/// What was worked out, for each tile.
#[derive(Default)]
pub(crate) struct Distances(Mutex<HashMap<Slot, Measured>>);

impl Distances {
    /// At the corners of a tile.
    pub fn of(&self, probe: &mut Probe, slot: Slot) -> Measured {
        let all = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = all().get(&slot) {
            return known.clone();
        }
        // two may work out the same at once, and get the same
        let made = measured(probe, slot);
        all().insert(slot, made.clone());
        made
    }
}

/// The distance at a place in a tile, from those at its corners.
pub(crate) fn at(probe: &mut Probe, p: P3, slot: Slot, all: &[f32]) -> f64 {
    let (low, near) = (slot.low(), NEAR * slot.cell());
    let on = std::array::from_fn(|k| (p[k] - low[k]) / slot.cell());
    let far = between(on, |i| f64::from(all[i]));
    if far.abs() >= near {
        return far;
    }
    let value = probe.value(p);
    value + far.abs() / near * (far - value)
}

fn measured(probe: &mut Probe, slot: Slot) -> Measured {
    let cell = slot.cell();
    let most = AROUND as f64 * cell;
    // nothing near it
    if probe.value(slot.middle()).abs() > 1.3 * (0.87 * slot.size() + most) {
        return None;
    }
    let low = slot.low();
    let on = |i: usize| [i / STEPS[0], i / WIDE % WIDE, i % WIDE];
    let place = |i: usize| -> P3 {
        let on = on(i);
        std::array::from_fn(|k| low[k] + (on[k] as f64 - AROUND as f64) * cell)
    };
    // most places are far from the surface, and one question for some at once says so
    let far = far(probe, low, cell);
    let of = |i: usize| on(i).map(|x| x / GROUP).into_iter().fold(0, |all, x| all * GROUPS + x);
    // the tile and a corner around it say whether there is anything to do
    let near = |i: usize| on(i).iter().all(|x| (AROUND - 1..WIDE + 1 - AROUND).contains(x));
    let mut values: Vec<f64> = (0..WIDE.pow(3))
        .map(|i| match far[of(i)] {
            by if by.abs() > most => by,
            _ if near(i) => probe.value(place(i)),
            by => by,
        })
        .collect();
    // how much the numbers grow away from the surface, by the nearer one on each axis
    let is_steady = |i: usize| {
        let v = values[i];
        let grows = |k: usize| {
            let all = [values[i - STEPS[k]], values[i + STEPS[k]]];
            all.map(|x| v.signum() * (v - x) / cell).into_iter().fold(0.0, f64::max)
        };
        v.abs() > most || (STEADY[0]..=STEADY[1]).contains(&long([grows(0), grows(1), grows(2)]))
    };
    let own = |i: &usize| on(*i).iter().all(|x| (AROUND..WIDE - AROUND).contains(x));
    if (0..values.len()).filter(own).all(is_steady) {
        return None;
    }
    for i in 0..values.len() {
        let by = far[of(i)];
        if own(&i) && by.abs() > most || !near(i) && by == 0.0 {
            values[i] = probe.value(place(i));
        }
    }
    let mut found: Vec<(P3, P3)> = vec![];
    for i in 0..values.len() {
        let at = on(i);
        for k in (0..3).filter(|k| at[*k] + 1 < WIDE) {
            let (a, b) = (values[i], values[i + STEPS[k]]);
            if (a < 0.0) != (b < 0.0) {
                found.push(crossing(probe, [place(i), place(i + STEPS[k])], [a, b], cell));
            }
        }
    }
    let one = |i: usize| {
        let p = slot.corner(i);
        let at = crate::blocks::on(i).map(|x| x + AROUND);
        let value = values[(0..3).map(|k| at[k] * STEPS[k]).sum::<usize>()];
        let off = |q: &P3| dot(sub(*q, p), sub(*q, p));
        let (mut nearest, mut least) = (None, most * most);
        for one in &found {
            let off = off(&one.0);
            if off < least {
                (nearest, least) = (Some(one), off);
            }
        }
        let sign = if value < 0.0 { -1.0 } else { 1.0 };
        let Some((q, out)) = nearest else {
            return (sign * value.abs().max(most)) as f32;
        };
        (sign * nearer(probe, p, *q, *out, cell)) as f32
    };
    Some((0..MANY).map(one).collect())
}

/// For each group of corners, what none of them is nearer to the surface than: 0 where it may go through there or on the way to the next.
fn far(probe: &mut Probe, low: P3, cell: f64) -> Vec<f64> {
    let reach = 3f64.sqrt() * (0.5 * GROUP as f64 + 0.5) * cell;
    let one = |i: usize| {
        let on = [i / GROUPS.pow(2), i / GROUPS % GROUPS, i % GROUPS];
        let middle = on.map(|x| (x * GROUP) as f64 + 0.5 * (GROUP - 1) as f64 - AROUND as f64);
        let [least, most] = probe.look(std::array::from_fn(|k| low[k] + middle[k] * cell), reach);
        if least > 0.0 { least } else { most.min(0.0) }
    };
    (0..GROUPS.pow(3)).map(one).collect()
}

/// Where the surface goes through between two places, and which way it faces there.
fn crossing(probe: &mut Probe, [mut a, mut b]: [P3; 2], [mut low, mut high]: [f64; 2], cell: f64) -> (P3, P3) {
    for i in 0..8 {
        // by halves every other time, as the numbers can jump
        let by = if i % 2 == 0 {
            0.5
        } else {
            (low / (low - high)).clamp(0.01, 0.99)
        };
        let middle = add(a, scale(sub(b, a), by));
        let value = probe.value(middle);
        if (value < 0.0) == (low < 0.0) {
            (a, low) = (middle, value);
        } else {
            (b, high) = (middle, value);
        }
    }
    let on = add(a, scale(sub(b, a), (low / (low - high)).clamp(0.0, 1.0)));
    (on, probe.normal(on, 1e-3 * cell))
}

/// How far a place is from the surface, which goes through `q` and faces `out` there.
fn nearer(probe: &mut Probe, p: P3, mut q: P3, mut out: P3, cell: f64) -> f64 {
    let mut best = long(sub(p, q));
    for _ in 0..6 {
        // straight under it in the plane there, and from that place onto the surface
        let along = sub(sub(p, q), scale(out, dot(sub(p, q), out)));
        let step = long(along);
        if step < 1e-3 * cell {
            break;
        }
        let mut on = add(q, scale(along, (cell / step).min(1.0)));
        for _ in 0..3 {
            out = probe.normal(on, 1e-3 * cell);
            on = sub(on, scale(out, probe.value(on)));
        }
        if probe.value(on).abs() > 1e-2 * cell {
            break;
        }
        let far = long(sub(p, on));
        if far >= best {
            break;
        }
        (best, q) = (far, on);
    }
    best
}
