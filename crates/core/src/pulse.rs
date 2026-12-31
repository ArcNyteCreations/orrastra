// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::lock;

const EVERY: Duration = Duration::from_millis(5);

/// Measures how long the window stands still. It asks the window's thread for a sign of life, over and over, the way the
/// toolkit wakes it; the longest time without an answer is the longest stop.
#[derive(Clone)]
pub struct Pulse(Arc<(Mutex<Beat>, Condvar)>);

struct Beat {
    asked: Option<Instant>,
    /// For the clocks, and for the performance log: each asks when it wants to.
    longest: [Duration; 2],
    over: bool,
}

impl Pulse {
    /// `ask` wakes the window's thread, which then calls [`Pulse::beat`].
    pub fn start(ask: impl Fn() + Send + 'static) -> Pulse {
        let pulse = Pulse(Arc::new((
            Mutex::new(Beat {
                asked: None,
                longest: [Duration::ZERO; 2],
                over: false,
            }),
            Condvar::new(),
        )));
        let mine = pulse.clone();
        std::thread::spawn(move || {
            loop {
                lock(&mine.0.0).asked = Some(Instant::now());
                ask();
                let mut beat = lock(&mine.0.0);
                while beat.asked.is_some() && !beat.over {
                    beat = mine.0.1.wait(beat).unwrap_or_else(std::sync::PoisonError::into_inner);
                }
                if beat.over {
                    return;
                }
                drop(beat);
                std::thread::sleep(EVERY);
            }
        });
        pulse
    }

    /// The window's thread is alive.
    pub fn beat(&self) {
        let mut beat = lock(&self.0.0);
        if let Some(asked) = beat.asked.take() {
            let took = asked.elapsed();
            beat.longest = beat.longest.map(|l| l.max(took));
        }
        self.0.1.notify_one();
    }

    /// The longest stop since the last call, one that still lasts included.
    pub fn longest(&self) -> Duration {
        self.longest_for(0)
    }

    /// The same, counted apart for the performance log.
    pub(crate) fn longest_logged(&self) -> Duration {
        self.longest_for(1)
    }

    fn longest_for(&self, who: usize) -> Duration {
        let mut beat = lock(&self.0.0);
        let now = beat.asked.map_or(Duration::ZERO, |a| a.elapsed());
        std::mem::take(&mut beat.longest[who]).max(now)
    }

    pub fn stop(&self) {
        let mut beat = lock(&self.0.0);
        (beat.over, beat.asked) = (true, None);
        drop(beat);
        self.0.1.notify_one();
    }
}
