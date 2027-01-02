// SPDX-License-Identifier: GPL-3.0-or-later
//! The pictures of an animation that wait for those beside them: each gets steadier from the two before it and the two after.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use anyhow::Result;
use orrastra_denoise::{Cleaned, Other, Steady, f16};
use orrastra_gpu::{Buffer, Card, Memory};
use orrastra_render::{Finder, Given, Saved, Sight, Subject, View};

/// A picture goes by so many before it, and as many after.
pub const AROUND: usize = 2;
/// PCs that share an animation take so many frames in a row: of each such block the ones right beside it are rendered twice.
const BLOCK: usize = 16;

/// What others need to know of a picture, and what it needs itself to get steady.
pub struct Beside {
    pub frame: i64,
    pub view: View,
    /// Which camera it is seen through.
    pub camera: String,
    pub size: [u32; 2],
    /// Only where things are.
    pub subject: Subject,
    pub given: Vec<Given>,
    /// None when its grain could not be taken out.
    pub clean: Option<Vec<Cleaned>>,
}

/// What makes pictures steady on one card.
pub struct Steadier {
    card: Arc<Card>,
    finder: Finder,
    steady: Steady,
}

/// The light it has, with what is known of the color of its pixels.
fn with_grain(saved: &Saved, given: &[Given]) -> Vec<Cleaned> {
    let light = saved.light(0..given.len());
    let one = |(light, given): ([f32; 3], &Given)| Cleaned {
        light,
        loose: f16::ZERO,
        color: given.gives_back().map(f16::from_f32),
    };
    light.into_iter().zip(given).map(one).collect()
}

/// The smallest step from one frame to the next.
pub fn step(frames: &[i64]) -> i64 {
    let steps = frames.windows(2).map(|two| two[1].abs_diff(two[0]) as i64);
    steps.min().unwrap_or(1).max(1)
}

impl Steadier {
    pub fn new(card: &Arc<Card>) -> Result<Steadier> {
        Ok(Steadier {
            card: card.clone(),
            finder: Finder::new(card)?,
            steady: Steady::new(card)?,
        })
    }

    /// The light of the picture at this place of the row. `saved`: its sums, which are needed when it still has its grain. None when there is
    /// nothing beside it to go by, or `goes` ended it.
    pub fn light(
        &mut self,
        row: &BTreeMap<usize, Beside>,
        at: usize,
        step: i64,
        saved: &Saved,
        goes: &mut dyn FnMut() -> Result<bool>,
    ) -> Result<Option<Vec<[f32; 3]>>> {
        let own = &row[&at];
        let fits = |other: &&Beside, n: usize| {
            // never across a cut, and not from a frame that is farther away than its place in the list
            other.clean.is_some()
                && other.camera == own.camera
                && other.frame.abs_diff(own.frame) <= step.unsigned_abs() * n as u64
        };
        let beside = |n: usize| [at.checked_sub(n), Some(at + n)].map(|i| row.get(&i?).filter(|o| fits(o, n)));
        if (1..=AROUND).all(|n| beside(n).iter().all(Option::is_none)) {
            return Ok(None);
        }
        let raw = own.clean.is_none();
        let grainy = raw.then(|| with_grain(saved, &own.given));
        let Some(given) = self.steady.send(&own.given, goes)? else {
            return Ok(None);
        };
        let clean = own.clean.as_ref().or(grainy.as_ref()).expect("one of them is there");
        let Some(clean) = self.steady.send(clean, goes)? else {
            return Ok(None);
        };
        let now = Sight {
            view: &own.view,
            size: own.size,
            subject: &own.subject,
            given: &given,
        };
        let mut borrows = self.steady.begin(clean, own.size, raw)?;
        for n in 1..=AROUND {
            let mut both = [None, None];
            for (there, other) in both.iter_mut().zip(beside(n)) {
                let Some(other) = other else { continue };
                let Some(given) = borrows.steady().send(&other.given, goes)? else {
                    return Ok(None);
                };
                let then = Sight {
                    view: &other.view,
                    size: other.size,
                    subject: &other.subject,
                    given: &given,
                };
                let pixels = u64::from(own.size[0]) * u64::from(own.size[1]);
                let places = Buffer::new(&self.card, pixels * 8, Memory::Card)?;
                if !self.finder.find(&now, &then, &places, goes)? {
                    return Ok(None);
                }
                let clean = other.clean.as_ref().expect("looked at above");
                let Some(all) = borrows.steady().send(clean, goes)? else {
                    return Ok(None);
                };
                *there = Some(Other {
                    all,
                    size: other.size,
                    places,
                });
            }
            if both.iter().any(Option::is_some) && !borrows.from(both.each_ref().map(Option::as_ref), goes)? {
                return Ok(None);
            }
        }
        borrows.made(goes)
    }
}

/// The parts of a list of frames that are gone through one after the other. PCs that share the work take blocks of it, so that few pictures
/// beside them have to be made twice.
pub fn parts(frames: usize, shared: bool) -> Vec<Range<usize>> {
    let block = if shared { BLOCK } else { frames.max(1) };
    (0..frames).step_by(block).map(|i| i..(i + block).min(frames)).collect()
}

#[cfg(test)]
mod tests {
    use orrastra_denoise::Denoiser;
    use orrastra_render::trials::{block, look, subject, upright};
    use orrastra_render::{Lamp, LampKind, Limits, Quality, Tracer};

    use super::*;

    const SIZE: [u32; 2] = [128, 72];

    fn make(tracer: &mut Tracer, denoiser: &mut Denoiser, frame: i64, samples: u32) -> (Beside, Saved) {
        let place = LampKind::Point {
            at: [-2.0, -1.0, 1.9],
            radius: 0.3,
        };
        let lamp = Lamp::new([60.0, 50.0, 40.0], place);
        let things = [(0, upright([0.0, 0.0, -0.5], 0.01)), (1, upright([0.0; 3], 0.001))];
        let subject = subject(&[block([500.0, 400.0, 20.0]), block([500.0; 3])], &things, lamp);
        let view = look([1.0 + 0.03 * frame as f64, -3.0, 1.5], [0.0; 3], 0.5);
        let quality = Quality {
            samples,
            bounces: 3,
            seed: 1000 * frame as u32 + samples,
            time: None,
            ..Default::default()
        };
        tracer.begin(&subject, false, &view, SIZE, quality, None).unwrap();
        while !tracer.is_finished() {
            tracer.work().unwrap();
        }
        let grainy = tracer.grainy(|| Ok(true)).unwrap().unwrap();
        let clean = denoiser.clean(&grainy, SIZE, |_| Ok(true)).unwrap();
        tracer.save();
        let saved = loop {
            tracer.work().unwrap();
            if let Some(saved) = tracer.saved() {
                break saved;
            }
        };
        let beside = Beside {
            frame,
            view,
            camera: "one".into(),
            size: SIZE,
            subject: subject.places(None),
            given: saved.given(),
            clean,
        };
        (beside, saved)
    }

    /// When the grain of one frame could not be taken out, it would flash in the animation. It takes the light of those beside it instead,
    /// but never across a cut.
    #[test]
    fn a_frame_with_its_grain_goes_by_those_beside_it() {
        let card = Arc::new(Card::open(None).unwrap());
        let mut tracer = Tracer::new(&card, Limits::default()).unwrap();
        tracer.ready().unwrap();
        let mut denoiser = Denoiser::new(&card).unwrap();
        let (mut row, mut saved) = (BTreeMap::new(), None);
        for at in 0..3 {
            let (mut one, sums) = make(&mut tracer, &mut denoiser, at as i64, 4);
            if let Some(before) = row.get(&0) {
                let before: &Beside = before;
                one.subject = one.subject.places(Some(&before.subject));
            }
            row.insert(at, one);
            saved = saved.or((at == 1).then_some(sums));
        }
        let saved = saved.unwrap();
        let own = row.get_mut(&1).unwrap();
        own.clean = None;
        let grain = with_grain(&saved, &own.given);

        let truth = make(&mut tracer, &mut denoiser, 1, 64).0.clean.unwrap();
        let mut steadier = Steadier::new(&card).unwrap();
        let made = steadier.light(&row, 1, 1, &saved, &mut || Ok(true)).unwrap().unwrap();
        let off = |light: &mut dyn Iterator<Item = [f32; 3]>| -> f32 {
            let one =
                |(a, b): ([f32; 3], &Cleaned)| (0..3).map(|c| (a[c].sqrt() - b.light[c].sqrt()).abs()).sum::<f32>();
            light.zip(&truth).map(one).sum()
        };
        let now = off(&mut made.into_iter());
        let before = off(&mut grain.iter().map(|g| g.light));
        // what is left is at the edge against the dark, which is never the same part of a pixel
        assert!(now < before * 0.6, "{now} {before}");

        row.values_mut()
            .for_each(|one| one.camera = format!("camera {}", one.frame));
        assert!(steadier.light(&row, 1, 1, &saved, &mut || Ok(true)).unwrap().is_none());
    }
}
