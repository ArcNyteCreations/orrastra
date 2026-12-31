// SPDX-License-Identifier: GPL-3.0-or-later
//! How much a clip flickers.

use anyhow::{Result, ensure};

use super::Picture;
use super::flip::{Map, Score, distance, largest, mean, minus, scaled, seen};

/// What a clip does from frame to frame that its reference does not. A difference that stays the same doesn't count: that is for
/// `flip`. So noise that stands still on the screen while the camera moves is seen by `flip` only.
///
/// It puts more or less of the same kind of flicker in the order the eye does, checked against ColorVideoVDP. It doesn't compare
/// kinds: fine grain that boils, which the eye smooths over at 24 frames a second, counts for more here than it should beside
/// a slow pulse of the whole picture.
pub struct Flicker {
    /// The means over all changes from one frame to the next.
    pub mean: f32,
    pub p99: f32,
    /// The worst tile of any one change, and the frame it came with, counted from 0.
    pub worst_tile: f32,
    pub at: [usize; 2],
    pub frame: usize,
}

/// Takes the frames one by one, as pairs of reference and test, so a long clip needn't fit in memory.
pub fn flicker(frames: impl Iterator<Item = Result<(Picture, Picture)>>) -> Result<Flicker> {
    let largest = largest();
    let mut before: Option<([usize; 2], Vec<[f32; 3]>)> = None;
    let mut scores: Vec<Score> = Vec::new();
    for frame in frames {
        let (reference, test) = frame?;
        reference.ensure_same_size(&test)?;
        let size = test.size();
        let off: Vec<[f32; 3]> = seen(&test)
            .into_iter()
            .zip(seen(&reference))
            .map(|(t, r)| minus(t, r))
            .collect();
        if let Some((size_before, was)) = &before {
            ensure!(*size_before == size, "the frames have different sizes");
            let values = off
                .iter()
                .zip(was)
                .map(|(now, was)| scaled(distance(minus(*now, *was)), largest))
                .collect();
            scores.push(Map { size, values }.score());
        }
        before = Some((size, off));
    }
    ensure!(!scores.is_empty(), "one frame can't flicker: a clip needs two");
    let (change, worst) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.worst_tile.total_cmp(&b.1.worst_tile))
        .expect("there is one");
    Ok(Flicker {
        mean: mean(scores.iter().map(|s| s.mean)),
        p99: mean(scores.iter().map(|s| s.p99)),
        worst_tile: worst.worst_tile,
        at: worst.at,
        frame: change + 1,
    })
}
