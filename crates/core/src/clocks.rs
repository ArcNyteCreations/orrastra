// SPDX-License-Identifier: GPL-3.0-or-later
//! The three clocks the window is judged by: how long it stands still, how long between two
//! pictures while something moves, and how long from the hand to the picture that shows it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{Pulse, lock};

/// The worst of each since the last look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Speeds {
    pub stop: Duration,
    pub gap: Duration,
    pub lag: Duration,
}

#[derive(Clone)]
struct Asked {
    /// When the first thing happened that this picture shows.
    why: Instant,
    /// The same for a key or the mouse.
    hand: Option<Instant>,
}

/// What the window did since the performance log asked last.
#[derive(Clone, Debug, Default)]
pub(crate) struct WindowSecond {
    pub pictures: u32,
    pub speeds: Speeds,
    /// What the hand did, or what moved by itself.
    pub doing: Vec<&'static str>,
    /// What the card worked for pictures, in milliseconds for each part of them.
    pub card: Vec<(&'static str, f32)>,
    /// How often the window's thread made each part of a picture, how long in all, and at most.
    pub parts: Vec<(&'static str, u32, Duration, Duration)>,
}

/// Where the performance log hears of the window, from any thread. Copies are the same.
#[derive(Clone)]
pub struct WindowMeter {
    pulse: Pulse,
    now: Arc<Mutex<WindowSecond>>,
}

impl WindowMeter {
    /// What is going on while a picture is made, in words of the program.
    pub fn doing(&self, what: &'static str) {
        let mut now = lock(&self.now);
        if !now.doing.contains(&what) {
            now.doing.push(what);
        }
    }

    /// What the card took for the parts of a picture.
    pub fn card_took(&self, parts: &[(&'static str, f32)]) {
        let mut now = lock(&self.now);
        for (part, took) in parts {
            match now.card.iter_mut().find(|p| p.0 == *part) {
                Some(p) => p.1 += took,
                None => now.card.push((part, *took)),
            }
        }
    }

    /// What the window's thread took to make the parts of a picture.
    pub fn window_took(&self, parts: &[(&'static str, Duration)]) {
        let mut now = lock(&self.now);
        for (part, took) in parts {
            match now.parts.iter_mut().find(|p| p.0 == *part) {
                Some((_, times, all, most)) => (*times, *all, *most) = (*times + 1, *all + *took, *took.max(most)),
                None => now.parts.push((part, 1, *took, *took)),
            }
        }
    }

    pub(crate) fn take(&self) -> WindowSecond {
        let mut last = std::mem::take(&mut *lock(&self.now));
        last.speeds.stop = self.pulse.longest_logged();
        last
    }
}

/// What a picture has to do with a drag, by the numbers of [`crate::Desk::asked`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Answers {
    /// What the hand did for this picture asked for this change of a shape.
    pub asks: Option<u64>,
    /// The shapes in it have every change up to this one.
    pub has: u64,
}

/// Belongs to the window's thread.
pub struct Clocks {
    pulse: Pulse,
    meter: WindowMeter,
    next: Option<Asked>,
    drawing: VecDeque<Asked>,
    /// Changes of a shape that no picture had yet, and when the hand made them.
    waiting: VecDeque<(u64, Instant)>,
    last: Option<Instant>,
    worst: Speeds,
    /// From the hand to the picture, for each since the last look.
    lags: Vec<Duration>,
}

impl Clocks {
    /// `ask` wakes the window's thread the way its toolkit does; it then calls [`Clocks::beat`].
    pub fn start(ask: impl Fn() + Send + 'static) -> Clocks {
        let pulse = Pulse::start(ask);
        Clocks {
            meter: WindowMeter {
                pulse: pulse.clone(),
                now: Arc::default(),
            },
            pulse,
            next: None,
            drawing: VecDeque::new(),
            waiting: VecDeque::new(),
            last: None,
            worst: Speeds::default(),
            lags: vec![],
        }
    }

    pub fn meter(&self) -> &WindowMeter {
        &self.meter
    }

    pub fn beat(&self) {
        self.pulse.beat();
    }

    /// Something happened that needs a new picture.
    pub fn happened(&mut self, by_hand: bool) {
        let now = Instant::now();
        let next = self.next.get_or_insert(Asked { why: now, hand: None });
        if by_hand {
            next.hand.get_or_insert(now);
        }
    }

    /// A picture of everything so far goes to be drawn. Every one of these is shown in the end. What a hand did is answered by it,
    /// but for a change of a shape: that is answered by the first picture whose shapes have it.
    pub fn sent(&mut self, answers: Answers) {
        let now = Instant::now();
        let mut sent = self.next.take().unwrap_or(Asked { why: now, hand: None });
        if let Some(asks) = answers.asks
            && let Some(hand) = sent.hand.take()
        {
            self.waiting.push_back((asks, hand));
        }
        while let Some((_, hand)) = self.waiting.pop_front_if(|w| w.0 <= answers.has) {
            sent.hand = Some(sent.hand.map_or(hand, |h| h.min(hand)));
        }
        self.drawing.push_back(sent);
    }

    /// The card finished the oldest picture that was sent, at `at`. The screen adds up to one refresh to that, which no window
    /// can see.
    pub fn shown(&mut self, at: Instant) {
        let Some(asked) = self.drawing.pop_front() else { return };
        // The person has waited since the last picture, or since there was a reason for a new one.
        let from = self.last.map_or(asked.why, |l| l.max(asked.why));
        let gap = at.saturating_duration_since(from);
        let lag = asked
            .hand
            .map_or(Duration::ZERO, |hand| at.saturating_duration_since(hand));
        let mut logged = lock(&self.meter.now);
        logged.pictures += 1;
        for worst in [&mut self.worst, &mut logged.speeds] {
            (worst.gap, worst.lag) = (worst.gap.max(gap), worst.lag.max(lag));
        }
        drop(logged);
        if asked.hand.is_some() {
            self.lags.push(lag);
        }
        if self.last.is_none() {
            // The window has only now appeared: nobody waited for an answer in it before.
            self.waiting.clear();
            self.drawing
                .iter_mut()
                .chain(&mut self.next)
                .for_each(|a| a.hand = None);
        }
        self.last = Some(at);
    }

    /// Whether a picture was ever shown. Until then the program still starts, which no trial is about.
    pub fn started(&self) -> bool {
        self.last.is_some()
    }

    /// How long the pictures that a hand waited for took since [`Clocks::take`]: the middle one, and 99 of 100.
    pub fn waits(&self) -> [Duration; 2] {
        let mut all = self.lags.clone();
        all.sort_unstable();
        let at = |share: f64| all.get((share * all.len().saturating_sub(1) as f64) as usize);
        [0.5, 0.99].map(|share| at(share).copied().unwrap_or_default())
    }

    /// The worst since the last call.
    pub fn take(&mut self) -> Speeds {
        self.lags.clear();
        Speeds {
            stop: self.pulse.longest(),
            ..std::mem::take(&mut self.worst)
        }
    }
}

impl Drop for Clocks {
    fn drop(&mut self) {
        self.pulse.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The clock ends with the picture that has the new shape, not with the first one after the hand.
    #[test]
    fn a_dragged_shape_is_waited_for() {
        let mut clocks = Clocks::start(|| {});
        clocks.sent(Answers::default());
        clocks.shown(Instant::now());
        clocks.take();
        let began = Instant::now();
        let after = |ms| began + Duration::from_millis(ms);
        clocks.happened(true);
        clocks.sent(Answers { asks: Some(7), has: 6 });
        clocks.shown(after(1000));
        assert_eq!(clocks.take().lag, Duration::ZERO, "nothing of it is there yet");
        clocks.sent(Answers { asks: None, has: 7 });
        clocks.shown(after(3000));
        assert!(clocks.take().lag > Duration::from_millis(2900));
        // what changes no shape is answered by the next picture
        clocks.happened(true);
        clocks.sent(Answers { asks: None, has: 7 });
        clocks.shown(after(4000));
        assert!(clocks.take().lag > Duration::from_millis(3900));
    }
}
