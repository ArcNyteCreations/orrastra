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
const STEPS: [usize; 3] = [WIDE * WIDE, WIDE, 1];
/// Numbers that grow less or more than this from one cell to the next, as a part of its size, aren't distances.
const STEADY: [f64; 2] = [0.9, 1.1];
/// So near the surface, in cells, the shape's own numbers are right again.
const NEAR: f64 = 0.25;

/// What was worked out, for each tile. None where the shape's own numbers are right.
#[derive(Default)]
pub(crate) struct Distances(Mutex<HashMap<Slot, Option<Arc<[f32]>>>>);

impl Distances {
    /// The distance at a place, whose number in the shape is `value`, by cells as fine as these.
    pub fn at(&self, probe: &mut Probe, p: P3, value: f64, fine: i32) -> f64 {
        let slot = Slot::of(p, fine);
        let cell = slot.cell();
        let Some(all) = self.of(probe, slot) else {
            return value;
        };
        let low = slot.low();
        let on = std::array::from_fn(|k| (p[k] - low[k]) / cell);
        let far = between(on, |i| f64::from(all[i]));
        let by = (far.abs() / (NEAR * cell)).min(1.0);
        value + by * (far - value)
    }

    fn of(&self, probe: &mut Probe, slot: Slot) -> Option<Arc<[f32]>> {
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

fn measured(probe: &mut Probe, slot: Slot) -> Option<Arc<[f32]>> {
    let cell = slot.cell();
    let most = AROUND as f64 * cell;
    // nothing near it
    if probe.value(slot.middle()).abs() > 2.0 * (slot.size() + most) {
        return None;
    }
    let low = slot.low();
    let on = |i: usize| [i / STEPS[0], i / WIDE % WIDE, i % WIDE];
    let place = |i: usize| -> P3 {
        let on = on(i);
        std::array::from_fn(|k| low[k] + (on[k] as f64 - AROUND as f64) * cell)
    };
    let values: Vec<f64> = (0..WIDE.pow(3)).map(|i| probe.value(place(i))).collect();
    // how much the numbers grow away from the surface, by the nearer one on each axis
    let is_steady = |i: usize| {
        let (v, on) = (values[i], on(i));
        let grows = |k: usize| {
            let down = (on[k] > 0).then(|| values[i - STEPS[k]]);
            let up = (on[k] + 1 < WIDE).then(|| values[i + STEPS[k]]);
            let all = [down, up].into_iter().flatten();
            all.map(|x| v.signum() * (v - x) / cell).fold(0.0, f64::max)
        };
        let by = long([grows(0), grows(1), grows(2)]);
        // on the outside the nearer one can be missing
        let inside = on.iter().all(|x| (1..WIDE - 1).contains(x));
        !inside || v.abs() > most || (STEADY[0]..=STEADY[1]).contains(&by)
    };
    if (0..values.len()).all(is_steady) {
        return None;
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
        let nearest = found.iter().min_by(|a, b| off(&a.0).total_cmp(&off(&b.0)));
        let sign = if value < 0.0 { -1.0 } else { 1.0 };
        let Some((q, out)) = nearest.filter(|q| off(&q.0) < most * most) else {
            return (sign * value.abs().max(most)) as f32;
        };
        (sign * nearer(probe, p, *q, *out, cell)) as f32
    };
    Some((0..MANY).map(one).collect())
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
