// SPDX-License-Identifier: GPL-3.0-or-later
//! How far places beside a bevel are from the surface. Its own numbers say that only on the surface: a little farther away they stay as
//! they are, or jump. A brush that moves such numbers along, or keeps what lies between them, would leave splinters.

use std::sync::{Arc, Mutex, PoisonError};

use orrastra_field::{Probe, Tiles, add, dot, long, scale, sub};
use rustc_hash::FxHashMap;

use crate::Below;
use crate::blocks::{MANY, between};
use crate::clay::{P3, Slot, ways};

/// So many cells around a tile are looked at, and no distance is followed farther.
const AROUND: usize = 4;
/// The corners looked at along an axis.
const WIDE: usize = Tiles::SIDE + 2 * AROUND;
const STEPS: [usize; 3] = [WIDE * WIDE, WIDE, 1];
/// Numbers that grow less or more than this from one cell to the next, as a part of its size, aren't distances.
const STEADY: [f64; 2] = [0.9, 1.1];
/// So near the surface, in cells, the shape's own numbers are right again.
const NEAR: f64 = 0.25;
/// A value below this, in cells, is on the surface.
const ON: f64 = 1e-3;

/// The distances at the corners of a tile. None where the shape's own numbers are right.
pub(crate) type Measured = Option<Arc<[f32]>>;

/// What was worked out, for each tile.
#[derive(Default)]
pub(crate) struct Distances(Mutex<FxHashMap<Slot, Measured>>);

impl Distances {
    /// At the corners of a tile.
    pub fn of(&self, below: &Below, probe: &mut Probe, slot: Slot) -> Measured {
        let all = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = all().get(&slot) {
            return known.clone();
        }
        // two may work out the same at once, and get the same
        let made = measured(below, probe, slot);
        all().insert(slot, made.clone());
        made
    }
}

/// The distance at a place in a tile, from those at its corners.
pub(crate) fn at(probe: &mut Probe, p: P3, slot: Slot, all: &[f32]) -> f64 {
    let low = slot.low();
    let on = std::array::from_fn(|k| (p[k] - low[k]) / slot.cell());
    toward(between(on, |i| f64::from(all[i])), slot, || probe.value(p))
}

/// A distance, or near the surface more and more the shape's own number.
pub(crate) fn toward(far: f64, slot: Slot, value: impl FnOnce() -> f64) -> f64 {
    let near = NEAR * slot.cell();
    if far.abs() >= near {
        return far;
    }
    let value = value();
    value + far.abs() / near * (far - value)
}

fn measured(below: &Below, probe: &mut Probe, slot: Slot) -> Measured {
    let cell = slot.cell();
    let most = AROUND as f64 * cell;
    // nothing near it, or no bevel near that, and nothing else that makes its numbers no distances
    if probe.value(slot.middle()).abs() > 1.3 * (0.87 * slot.size() + most)
        || !below.is_stretched() && !below.has_bevel_near(slot.middle(), 0.87 * slot.size() + most + 2.0 * cell)
    {
        return None;
    }
    let low = slot.low();
    let on = |i: usize| [i / STEPS[0], i / WIDE % WIDE, i % WIDE];
    let place = |i: usize| -> P3 {
        let on = on(i);
        std::array::from_fn(|k| low[k] + (on[k] as f64 - AROUND as f64) * cell)
    };
    let values = around(below, probe, slot);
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
    let mut found: Vec<(P3, Option<P3>)> = vec![];
    for i in 0..values.len() {
        let at = on(i);
        for k in (0..3).filter(|k| at[*k] + 1 < WIDE) {
            let (a, b) = (values[i], values[i + STEPS[k]]);
            if (a < 0.0) != (b < 0.0) {
                found.push((crossing(probe, [place(i), place(i + STEPS[k])], [a, b], cell), None));
            }
        }
    }
    let one = |i: usize| {
        let p = slot.corner(i);
        let at = crate::blocks::on(i).map(|x| x + AROUND);
        let value = values[(0..3).map(|k| at[k] * STEPS[k]).sum::<usize>()];
        let off = |q: &P3| dot(sub(*q, p), sub(*q, p));
        let (mut nearest, mut least) = (None, most * most);
        for (i, (q, _)) in found.iter().enumerate() {
            let off = off(q);
            if off < least {
                (nearest, least) = (Some(i), off);
            }
        }
        let sign = if value < 0.0 { -1.0 } else { 1.0 };
        let Some(nearest) = nearest else {
            return (sign * value.abs().max(most)) as f32;
        };
        let (q, out) = &mut found[nearest];
        let out = *out.get_or_insert_with(|| probe.normal(*q, 1e-3 * cell));
        (sign * nearer(probe, p, *q, out, cell)) as f32
    };
    Some((0..MANY).map(one).collect())
}

/// The shape's own numbers at the corners in and around a tile. Where the surface is not, one that no corner is nearer than.
fn around(below: &Below, probe: &mut Probe, slot: Slot) -> Vec<f64> {
    const CELLS: usize = Tiles::CELLS;
    let (low, cell) = (slot.low(), slot.cell());
    let mut values = vec![0.0; WIDE.pow(3)];
    for way in std::iter::once([0; 3]).chain(ways()) {
        // the corners that no one before had, from the first to the last of them
        let of = |k: usize| match way[k] {
            -1 => [0, AROUND - 1],
            0 => [AROUND, AROUND + CELLS],
            _ => [AROUND + CELLS + 1, WIDE - 1],
        };
        let all = [of(0), of(1), of(2)];
        let middle = |k: usize| 0.5 * (all[k][0] + all[k][1]) as f64 - AROUND as f64;
        let half = long(std::array::from_fn(|k| 0.5 * (all[k][1] - all[k][0]) as f64));
        // the next ones are asked too, for the way there
        let [least, most] = probe.look(std::array::from_fn(|k| low[k] + middle(k) * cell), (half + 1.0) * cell);
        let far = if least > 0.0 { least } else { most.min(0.0) };
        let other = slot.beside(way);
        let base = (way == [0; 3] || far == 0.0).then(|| below.base(probe, other).all);
        for x in all[0][0]..=all[0][1] {
            for y in all[1][0]..=all[1][1] {
                for z in all[2][0]..=all[2][1] {
                    let at = [x, y, z];
                    values[(0..3).map(|k| at[k] * STEPS[k]).sum::<usize>()] = base.as_ref().map_or(far, |base| {
                        let on = |k: usize| (at[k] as i64 - AROUND as i64 - way[k] * CELLS as i64) as usize;
                        f64::from(base[(0..3).map(|k| on(k) * crate::blocks::STEPS[k]).sum::<usize>()])
                    });
                }
            }
        }
    }
    values
}

/// Where the surface goes through between two places.
fn crossing(probe: &mut Probe, [mut a, mut b]: [P3; 2], [mut low, mut high]: [f64; 2], cell: f64) -> P3 {
    for i in 0..8 {
        // by halves every other time, as the numbers can jump
        let by = if i % 2 == 1 {
            0.5
        } else {
            (low / (low - high)).clamp(0.01, 0.99)
        };
        let middle = add(a, scale(sub(b, a), by));
        let value = probe.value(middle);
        if value.abs() < ON * cell {
            return middle;
        }
        if (value < 0.0) == (low < 0.0) {
            (a, low) = (middle, value);
        } else {
            (b, high) = (middle, value);
        }
    }
    add(a, scale(sub(b, a), (low / (low - high)).clamp(0.0, 1.0)))
}

/// How far a place is from the surface, which goes through `q` and faces `out` there.
fn nearer(probe: &mut Probe, p: P3, mut q: P3, mut out: P3, cell: f64) -> f64 {
    /// So little beside the nearest place, in cells, makes no difference to how far that is.
    const BESIDE: f64 = 0.02;
    let mut best = long(sub(p, q));
    for _ in 0..6 {
        // straight under it in the plane there, and from that place onto the surface
        let along = sub(sub(p, q), scale(out, dot(sub(p, q), out)));
        let step = long(along);
        if step < BESIDE * cell {
            break;
        }
        let mut on = add(q, scale(along, (cell / step).min(1.0)));
        let mut value = probe.value(on);
        for _ in 0..4 {
            if value.abs() < ON * cell {
                break;
            }
            out = probe.normal(on, 1e-3 * cell);
            on = sub(on, scale(out, value));
            value = probe.value(on);
        }
        if value.abs() > 1e-2 * cell {
            break;
        }
        let far = long(sub(p, on));
        if far >= best {
            break;
        }
        (best, q, out) = (far, on, probe.normal(on, 1e-3 * cell));
    }
    best
}
