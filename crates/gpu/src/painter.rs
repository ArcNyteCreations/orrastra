// SPDX-License-Identifier: GPL-3.0-or-later
//! A thread that draws, so the window's thread never waits for the card or the screen.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};

use crate::card::lock;
use crate::things::Format;
use crate::{Card, Image, Screen, Turns, Work};

/// The longest a window that closes waits for its painter. One that hangs in a driver is left behind.
const LAST: Duration = Duration::from_secs(2);
/// A picture that takes more than this share of a refresh of the screen, here and on the card together, may miss the next one.
/// Then the next picture begins as soon as the card is done with it, rather than when it is seen: else each would cost two
/// refreshes, and the window would show half as many as it could.
const SLOW: f32 = 0.85;
/// Below this it is fast again. Between the two it stays what it was, so the window doesn't change its ways all the time.
const FAST: f32 = 0.7;
/// A covered window may never show its picture.
const SEEN: Duration = Duration::from_millis(100);

/// Draws what the window's thread hands it. Only the newest counts: what comes while it is busy replaces what waits.
/// Dropping it waits a moment for the card: do that on another thread where a window stays open.
pub struct Painter<T> {
    shared: Arc<(Mutex<Waiting<T>>, Condvar)>,
}

struct Waiting<T> {
    next: Option<(T, [u32; 2])>,
    refresh: f32, // of the screen, in milliseconds
    free: bool,   // the card would begin with it at once
    over: bool,   // it should stop
    gone: bool,   // it has
}

/// What the painter tells the window, from its own thread.
#[derive(Debug)]
pub enum News {
    /// The card has room again: now is the moment to make the next picture, if something moves. One made earlier only waits,
    /// and shows the hand later.
    Ready,
    /// The card finished the oldest picture not told of yet, then. The screen shows it with its next refresh.
    Shown(Instant),
    /// It has stopped and draws nothing any more.
    Broke(anyhow::Error),
}

impl<T: Send + 'static> Painter<T> {
    /// `prepare` runs on the new thread, so it may take its time to make programs. What it returns draws one `T` into an
    /// image as big as the window. If it gives a time, it is asked to draw the same again when nothing newer came until then.
    pub fn start<D>(
        card: Arc<Card>,
        mut screen: Screen,
        prepare: impl FnOnce(&Arc<Card>) -> Result<D> + Send + 'static,
        tell: impl Fn(News) + Send + Sync + 'static,
    ) -> Result<Painter<T>>
    where
        D: FnMut(&mut Work, &Image, &T) -> Result<Option<Duration>>,
    {
        let shared = Arc::new((
            Mutex::new(Waiting {
                next: None,
                refresh: 1000.0 / 60.0,
                free: false,
                over: false,
                gone: false,
            }),
            Condvar::new(),
        ));
        let mine = shared.clone();
        std::thread::Builder::new().name("draws".into()).spawn(move || {
            // A panic would end this thread without a word, and leave a window that never changes again.
            let did = catch_unwind(AssertUnwindSafe(|| {
                let draw = prepare(&card)?;
                std::thread::scope(|s| {
                    let (done, pictures) = channel();
                    s.spawn(|| watch(&card, pictures, &tell));
                    paint(&card, &mut screen, draw, &mine, &tell, &done)
                })
            }));
            let did = did.unwrap_or_else(|_| Err(anyhow!("Drawing the window broke")));
            drop((screen, card));
            if let Err(e) = did {
                tell(News::Broke(e));
            }
            lock(&mine.0).gone = true;
            mine.1.notify_all();
        })?;
        Ok(Painter { shared })
    }

    /// Asks for this to be drawn into a window of `size` pixels. Never waits.
    pub fn show(&self, what: T, size: [u32; 2]) {
        lock(&self.shared.0).next = Some((what, size));
        self.shared.1.notify_one();
    }

    /// How often the screen the window is on shows a new picture, each second.
    pub fn refreshes(&self, each_second: f32) {
        lock(&self.shared.0).refresh = 1000.0 / each_second.max(1.0);
    }

    /// Whether a picture would be drawn at once. Until then a later one is better: see [`News::Ready`].
    pub fn ready(&self) -> bool {
        lock(&self.shared.0).ready()
    }
}

impl<T> Waiting<T> {
    fn ready(&self) -> bool {
        self.free && self.next.is_none()
    }

    /// The newest picture the window handed in, if there is one. Taking it shuts the door until the card has room again.
    /// Without one the door stays open: the thread may then draw the old picture once more (a strip of a resting view, new
    /// shapes being sorted), and the window must be able to hand in a new one meanwhile. Shutting it here kept typing waiting
    /// for up to 32 strips, 0.4 s on a fast card.
    fn take(&mut self) -> Option<(T, [u32; 2])> {
        let next = self.next.take();
        if next.is_some() {
            self.free = false;
        }
        next
    }
}

fn paint<T>(
    card: &Arc<Card>,
    screen: &mut Screen,
    mut draw: impl FnMut(&mut Work, &Image, &T) -> Result<Option<Duration>>,
    shared: &(Mutex<Waiting<T>>, Condvar),
    tell: &impl Fn(News),
    done: &Sender<Sent>,
) -> Result<()> {
    let mut turns = Turns::new(card)?;
    let mut canvas: Option<Image> = None;
    let mut now: Option<(T, [u32; 2])> = None;
    let mut again = false; // what is on screen is not what it should be
    let mut later: Option<Instant> = None; // then it draws the same once more, unless something new comes
    let mut told = false;
    let mut slow = false;
    let mut here = 0.0; // what the last picture took on this thread, in milliseconds
    let mut owed = 0; // pictures the window still has to hear of
    loop {
        // One picture at a time. A second one would only wait behind it, and show the hand as it was by then.
        let free = turns.free(slow || !screen.no_line(), Duration::from_secs(1))?;
        if free && !slow {
            screen.seen(SEEN);
        }
        if free && !told {
            lock(&shared.0).free = true;
            tell(News::Ready);
            told = true;
        }
        let (next, refresh) = {
            let waiting = lock(&shared.0);
            let idle = |w: &mut Waiting<T>| free && w.next.is_none() && !w.over && !again;
            let mut waiting = if let Some(later) = later {
                let long = later.saturating_duration_since(Instant::now());
                let woke = shared.1.wait_timeout_while(waiting, long, idle);
                woke.unwrap_or_else(PoisonError::into_inner).0
            } else {
                let woke = shared.1.wait_while(waiting, idle);
                woke.unwrap_or_else(PoisonError::into_inner)
            };
            if waiting.over {
                return turns.finish();
            }
            if !free {
                continue;
            }
            let next = waiting.take();
            if next.is_none() && later.is_some_and(|l| l <= Instant::now()) {
                again = true;
            }
            if next.is_some() {
                told = false;
            }
            if next.is_some() || again {
                later = None;
            }
            (next, waiting.refresh)
        };
        if next.is_some() {
            now = next;
            again = true;
            owed += 1;
        }
        let Some((what, size)) = now.as_ref().filter(|_| again) else {
            continue;
        };
        let began = Instant::now();
        let Some(mut work) = turns.begin(Duration::ZERO)? else {
            continue;
        };
        let took: f32 = work.times().iter().map(|t| t.1).sum();
        slow = took + here > refresh * if slow { FAST } else { SLOW };
        work.part("draw");
        let seen = size.map(|s| s.max(1));
        if canvas.as_ref().is_none_or(|c| c.size() != seen) {
            canvas = Some(Image::new(card, seen, Format::Color)?);
        }
        let canvas = canvas.as_ref().expect("just made");
        later = draw(&mut work, canvas, what)?.map(|long| Instant::now() + long);
        let number = work.number();
        here = began.elapsed().as_secs_f32() * 1000.0; // without the wait for the screen's image
        again = !screen.show(work, canvas, *size)?;
        if !again {
            let pictures = std::mem::take(&mut owed);
            let _ = done.send(Sent { number, pictures }); // the other end goes only when the card is lost
        }
    }
}

/// What went to the card.
struct Sent {
    number: u64,
    pictures: u32,
}

/// Says when the card is done with each picture. On a thread of its own, since the one that draws
/// is busy with the next by then.
fn watch(card: &Card, pictures: Receiver<Sent>, tell: &impl Fn(News)) {
    for sent in pictures {
        if card.wait(sent.number, Duration::MAX).is_err() {
            return; // the thread that draws finds out too, and tells
        }
        let now = Instant::now();
        for _ in 0..sent.pictures {
            tell(News::Shown(now));
        }
    }
}

impl<T> Drop for Painter<T> {
    fn drop(&mut self) {
        lock(&self.shared.0).over = true;
        self.shared.1.notify_all();
        let waiting = lock(&self.shared.0);
        let _ = self.shared.1.wait_timeout_while(waiting, LAST, |w| !w.gone); // it told of its trouble already
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_the_same_again_keeps_no_new_picture_waiting() {
        let mut waiting = Waiting {
            next: None,
            refresh: 1000.0 / 60.0,
            free: true,
            over: false,
            gone: false,
        };
        // the thread comes by with nothing new, to draw the old picture once more
        assert!(waiting.take().is_none());
        assert!(
            waiting.ready(),
            "the window may hand in a picture while the old one is drawn again"
        );
        waiting.next = Some(("typed", [1, 1]));
        assert_eq!(waiting.take(), Some(("typed", [1, 1])));
        assert!(!waiting.ready(), "one picture at a time: the next waits for the card");
    }
}
