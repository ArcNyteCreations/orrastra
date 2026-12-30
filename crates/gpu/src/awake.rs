// SPDX-License-Identifier: GPL-3.0-or-later
//! A clock that stands still while the program does. A PC that slept for an hour has not waited an hour for its card.

use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const STEP: Duration = Duration::from_millis(250);

static RAN: AtomicU64 = AtomicU64::new(0); // milliseconds
static CLOCK: Once = Once::new();

/// A moment on that clock, exact to a quarter of a second. For how long a driver may take, not for measuring.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Awake(u64);

impl Awake {
    pub(crate) fn now() -> Awake {
        CLOCK.call_once(|| {
            std::thread::spawn(|| {
                let mut last = Instant::now();
                loop {
                    std::thread::sleep(STEP);
                    let now = Instant::now();
                    RAN.fetch_add(counts(now - last).as_millis() as u64, Ordering::Relaxed);
                    last = now;
                }
            });
        });
        Awake(RAN.load(Ordering::Relaxed))
    }

    pub(crate) fn elapsed(&self) -> Duration {
        Duration::from_millis(Awake::now().0 - self.0)
    }
}

/// How much of the time between two looks at the clock the program was running. Much more than it asked for means it was not.
fn counts(passed: Duration) -> Duration {
    passed.min(STEP * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_does_not_count() {
        assert_eq!(counts(STEP), STEP);
        assert!(counts(Duration::from_secs(3600)) < Duration::from_secs(1));
        let began = Awake::now();
        std::thread::sleep(Duration::from_secs(2));
        assert!(
            began.elapsed() > Duration::from_secs(1),
            "it has to go on while the program runs"
        );
    }
}
