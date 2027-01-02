// SPDX-License-Identifier: GPL-3.0-or-later
//! Strokes asked at single places, without a coat: for who asks a few thousand once.

use std::sync::Arc;

use orrastra_scene::V3;

use crate::laid::{Laid, Press, RUN, Room};

/// The dabs of some strokes that come near a place.
pub struct Near<'a>(Vec<One<'a>>);

struct One<'a> {
    laid: &'a Laid,
    /// None for a stroke that takes away.
    value: Option<f64>,
    runs: Vec<(Room, Vec<&'a Press>)>,
}

impl<'a> Near<'a> {
    /// What these strokes do to one channel that has one number, at most `far` from a place.
    pub fn of(strokes: &'a [Arc<Laid>], channel: usize, at: V3, far: f64) -> Near<'a> {
        let one = |laid: &'a Arc<Laid>| {
            if !laid.room.is_near(at, far) {
                return None;
            }
            let paints = laid.paints.iter().find(|(c, _)| *c == channel);
            let value = paints.filter(|_| !laid.erases).map(|(_, v)| f64::from(v[0]));
            let all = laid.erases && laid.paints.is_empty();
            if paints.is_none() && !all {
                return None;
            }
            let runs = laid.rooms.iter().zip(laid.dabs.chunks(RUN));
            let runs = runs.filter(|(room, _)| room.is_near(at, far)).map(|(room, dabs)| {
                let dabs: Vec<_> = dabs.iter().filter(|p| p.is_near(at, far)).collect();
                (*room, dabs)
            });
            let runs: Vec<_> = runs.filter(|(_, dabs)| !dabs.is_empty()).collect();
            (!runs.is_empty()).then_some(One { laid, value, runs })
        };
        Near(strokes.iter().filter_map(one).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether it counts which way the surface faces.
    pub fn asks_out(&self) -> bool {
        self.0.iter().any(|one| one.laid.asks_out)
    }

    /// The radius of the smallest dab of these strokes, in the shape's own space.
    pub fn thin(&self) -> f64 {
        self.0.iter().map(|one| one.laid.thin).fold(f64::INFINITY, f64::min)
    }

    /// The number of the channel at a place of the surface that faces this way, where it is 0 without any stroke. `wider`: strokes that lay more
    /// than a half count as so much wider, and the others as so much narrower. Below 0 it is the other way round.
    pub fn at(&self, at: V3, out: V3, wider: f64) -> f64 {
        let k = (1..3).fold(0, |k, i| if out[i].abs() > out[k].abs() { i } else { k });
        let side = 1 << (2 * k + usize::from(out[k] < 0.0));
        // from the last one back: nothing shows through one that covers all
        let (mut sum, mut shows) = (0.0, 1.0);
        for One { laid, value, runs } in self.0.iter().rev() {
            let value = value.unwrap_or(0.0);
            let wider = if value > 0.5 { wider } else { -wider };
            let near = runs.iter().filter(|(room, _)| room.is_near(at, wider.max(0.0)));
            let dabs = near
                .flat_map(|(_, dabs)| dabs.iter().copied())
                .filter(|p| p.sides & side != 0);
            let covers = laid.covers(dabs, at, laid.asks_out.then_some(out), wider);
            sum += shows * covers * value;
            shows *= 1.0 - covers;
            if shows == 0.0 {
                break;
            }
        }
        sum
    }
}
