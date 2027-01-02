// SPDX-License-Identifier: GPL-3.0-or-later
//! Strokes asked at single places, without a coat: for who asks a few thousand once.

use std::sync::Arc;

use orrastra_scene::V3;

use crate::laid::{Laid, Press};

/// The dabs of some strokes that come near a place.
pub struct Near<'a>(Vec<(&'a Laid, Option<f64>, Vec<&'a Press>)>);

impl<'a> Near<'a> {
    /// What these strokes do to one channel that has one number, at most `far` from a place.
    pub fn of(strokes: &'a [Arc<Laid>], channel: usize, at: V3, far: f64) -> Near<'a> {
        let one = |laid: &'a Arc<Laid>| {
            let paints = laid.paints.iter().find(|(c, _)| *c == channel);
            let value = paints.filter(|_| !laid.erases).map(|(_, v)| f64::from(v[0]));
            let all = laid.erases && laid.paints.is_empty();
            if paints.is_none() && !all {
                return None;
            }
            let dabs: Vec<_> = laid.dabs.iter().filter(|p| p.dab.reaches_near(at, far)).collect();
            (!dabs.is_empty()).then_some((&**laid, value, dabs))
        };
        Near(strokes.iter().filter_map(one).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The number of the channel at a place of the surface that faces this way, where it is 0 without any stroke. `wider`: strokes that lay more
    /// than a half count as so much wider, and the others as so much narrower. Below 0 it is the other way round.
    pub fn at(&self, at: V3, out: V3, wider: f64) -> f64 {
        let k = (1..3).fold(0, |k, i| if out[i].abs() > out[k].abs() { i } else { k });
        let side = 1 << (2 * k + usize::from(out[k] < 0.0));
        self.0.iter().fold(0.0, |now, (laid, value, dabs)| {
            let dabs = dabs.iter().copied().filter(|p| p.sides & side != 0);
            let value = value.unwrap_or(0.0);
            let wider = if value > 0.5 { wider } else { -wider };
            let covers = laid.covers(dabs, at, laid.asks_out.then_some(out), wider);
            now + (value - now) * covers
        })
    }
}
