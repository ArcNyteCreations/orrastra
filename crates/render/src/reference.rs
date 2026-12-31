// SPDX-License-Identifier: GPL-3.0-or-later
//! A render so long that others are held to it. It is made twice with different grain, side by side: how much the two differ says how
//! far it can be trusted, and its picture is the mean of both.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use crate::camera::View;
use crate::judge::{Limits, Picture, Score, flip, light_error};
use crate::subject::Subject;
use crate::tracer::{Quality, Saved, Tracer};

/// From here on a round takes no more samples than the one before, so that this much work is lost at most when the PC goes off.
const ROUND: Duration = Duration::from_secs(150);

/// Its halves may differ by this part of what a shortcut may, so that a shortcut is judged and not the grain here.
pub const SURE: f32 = 0.5;

pub struct Reference {
    /// The mean of both halves.
    pub picture: Picture,
    /// In each pixel of each half.
    pub samples: u32,
    /// How different the halves look. The picture itself is about half as far from the truth.
    pub score: Score,
    /// All light of one half over all light of the other.
    pub brightness: f64,
    /// How often light was no number, in both halves from the first round on. The picture is wrong somewhere if it ever was.
    pub bad: u64,
}

impl Reference {
    /// It is good enough to judge shortcuts by.
    pub fn is_sure(&self) -> bool {
        Limits::SHORTCUT.times(SURE).broken_by(&self.score).is_empty()
    }
}

impl Tracer {
    /// The light of the picture as far as it is. Waits for the card.
    pub fn light(&mut self) -> Result<Picture> {
        self.show()?;
        let size = self.picture().context("no picture was begun")?.size();
        let pixels = self.read([0, 0], size)?;
        Picture::new(size.map(|s| s as usize), pixels.iter().map(|p| p.light).collect())
    }
}

/// Renders in rounds until `each` says that it is enough, which hears of it after every one, or until both halves have the samples of
/// `quality`. The halves have its seed and the next one.
pub fn reference(
    tracer: &mut Tracer,
    subject: &Subject,
    view: &View,
    size: [u32; 2],
    quality: Quality,
    mut each: impl FnMut(&Reference) -> Result<bool>,
) -> Result<Reference> {
    ensure!(quality.samples > 0, "a picture needs samples");
    tracer.ready()?;
    let mut halves: [Option<Saved>; 2] = [None, None];
    let (mut samples, mut more, mut same) = (0, quality.samples.min(64), false);
    let mut bad = 0;
    loop {
        let began = Instant::now();
        samples = quality.samples.min(samples + more);
        let mut pictures = vec![];
        for (i, half) in halves.iter_mut().enumerate() {
            let now = Quality {
                samples,
                seed: quality.seed.wrapping_add(i as u32),
                time: None,
                ..quality
            };
            tracer.begin(subject, same, view, size, now, half.as_ref())?;
            same = true;
            while !tracer.is_finished() {
                tracer.work()?;
            }
            bad += tracer.done().bad; // counted anew from each `begin`
            pictures.push(tracer.light()?);
            if samples < quality.samples {
                tracer.save();
                *half = loop {
                    tracer.work()?;
                    if let Some(saved) = tracer.saved() {
                        break Some(saved);
                    }
                };
            }
        }
        let done = Reference {
            picture: mean(&pictures[0], &pictures[1])?,
            samples,
            score: flip(&pictures[0], &pictures[1])?.score(),
            brightness: light_error(&pictures[0], &pictures[1])?.brightness,
            bad,
        };
        if !each(&done)? || samples == quality.samples {
            return Ok(done);
        }
        if began.elapsed() < ROUND {
            more = samples;
        }
    }
}

fn mean(one: &Picture, other: &Picture) -> Result<Picture> {
    let pairs = one.pixels().iter().zip(other.pixels());
    let mean = |(a, b): (&[f32; 3], &[f32; 3])| std::array::from_fn(|c| 0.5 * (a[c] + b[c]));
    Picture::new(one.size(), pairs.map(mean).collect())
}
