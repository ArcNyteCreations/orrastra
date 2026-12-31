// SPDX-License-Identifier: GPL-3.0-or-later
//! The shape between two others, which can hold as much as they do.

use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{Gauge, ShapeKind};

use super::{P3, made};
use crate::{Call, Data};

/// Values worked out at a time.
const PIECE: usize = 1 << 12;

/// Places in even steps in all three directions, Z the fastest.
#[derive(Clone, Copy)]
pub(super) struct Lattice {
    pub low: P3,
    pub step: f64,
    pub many: [usize; 3],
}

impl Lattice {
    /// So many steps along the longest side of a box, which is all inside.
    fn over(low: P3, high: P3, cells: usize) -> Lattice {
        let long = (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max);
        let step = long / cells as f64;
        let many = std::array::from_fn(|k| (((high[k] - low[k]) / step).ceil() as usize + 1).max(2));
        Lattice { low, step, many }
    }

    pub fn all(&self) -> usize {
        self.many.iter().product()
    }

    pub fn place(&self, i: usize) -> P3 {
        let [_, y, z] = self.many;
        let at = [i / (y * z), i / z % y, i % z];
        std::array::from_fn(|k| self.low[k] + self.step * at[k] as f64)
    }

    /// What a shape's values are there.
    pub fn values(self, call: &Call, gauge: &Arc<Gauge>) -> Result<Vec<f64>> {
        let (gauge, all) = (gauge.clone(), self.all());
        let pieces = call.bench.job.share(all.div_ceil(PIECE), move |piece| {
            let (mut probe, from) = (gauge.probe(), piece * PIECE);
            let values = (from..(from + PIECE).min(all)).map(|i| probe.value(self.place(i)));
            let values: Vec<f64> = values.collect();
            probe.check()?;
            Ok(values)
        })?;
        Ok(pieces.concat())
    }
}

pub(super) fn needs(call: &Call) -> Result<u64> {
    Ok(24 * (call.number("detail") as u64 + 3).pow(3))
}

pub(super) fn morph(call: &Call) -> Result<Vec<Data>> {
    let (a, b, amount) = (call.shape("a")?, call.shape("b")?, call.number("amount"));
    let mut grown = 0.0;
    if call.on("keep_volume") && amount > 0.0 && amount < 1.0 {
        let gauges = [&a, &b].map(|shape| Arc::new(Gauge::new(shape)));
        let [[low, high], [low2, high2]] = [gauges[0].bounds(), gauges[1].bounds()];
        let (low, high): (P3, P3) = (
            std::array::from_fn(|k| low[k].min(low2[k])),
            std::array::from_fn(|k| high[k].max(high2[k])),
        );
        let pad = 0.08 * (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max);
        let cells = call.number("detail") as usize;
        let lattice = Lattice::over(low.map(|x| x - pad), high.map(|x| x + pad), cells);
        let (one, two) = (lattice.values(call, &gauges[0])?, lattice.values(call, &gauges[1])?);
        // how many cells are inside, those on the surface in part
        let step = lattice.step;
        let holds =
            |d: &dyn Fn(usize) -> f64| -> f64 { (0..one.len()).map(|i| (0.5 - d(i) / step).clamp(0.0, 1.0)).sum() };
        let want = (1.0 - amount) * holds(&|i| one[i]) + amount * holds(&|i| two[i]);
        let mixed: Vec<f64> = one
            .iter()
            .zip(&two)
            .map(|(a, b)| (1.0 - amount) * a + amount * b)
            .collect();
        let least = mixed.iter().copied().fold(f64::INFINITY, f64::min);
        let most = mixed.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let (mut low, mut high) = (least - most, most - least);
        while high - low >= 1e-4 * step {
            call.bench.job.check()?;
            grown = 0.5 * (low + high);
            if holds(&|i| mixed[i] - grown) < want {
                low = grown
            } else {
                high = grown
            }
        }
        grown = 0.5 * (low + high);
    }
    made(call, ShapeKind::Between { a, b, amount, grown })
}
