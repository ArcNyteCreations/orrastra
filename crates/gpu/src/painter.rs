// SPDX-License-Identifier: GPL-3.0-or-later
//! A thread that draws, so the window's thread never waits for the card or the screen.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};

use crate::card::lock;
use crate::things::Format;
use crate::{Card, Image, Screen, Turns, Work};

/// The longest a window that closes waits for its painter. One that hangs in a driver is left behind.
const LAST: Duration = Duration::from_secs(2);
/// A picture that keeps the card busy for longer is a slow one: a second one would only wait behind it, and be old by then.
const SLOW: Duration = Duration::from_millis(16);
/// Below this it is fast again. Between the two it stays what it was, so the window doesn't change its ways all the time.
const FAST: Duration = Duration::from_millis(12);

/// Draws what the window's thread hands it. Only the newest counts: what comes while it is busy replaces what waits.
/// Dropping it waits a moment for the card: do that on another thread where a window stays open.
pub struct Painter<T> {
    shared: Arc<(Mutex<Waiting<T>>, Condvar)>,
}

struct Waiting<T> {
    next: Option<(T, [u32; 2])>,
    free: bool, // the card would begin with it at once
    over: bool, // it should stop
    gone: bool, // it has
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
    /// image as big as the window.
    pub fn start<D>(
        card: Arc<Card>,
        mut screen: Screen,
        prepare: impl FnOnce(&Arc<Card>) -> Result<D> + Send + 'static,
        tell: impl Fn(News) + Send + Sync + 'static,
    ) -> Result<Painter<T>>
    where
        D: FnMut(&mut Work, &Image, &T) -> Result<()>,
    {
        let shared = Arc::new((
            Mutex::new(Waiting {
                next: None,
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
                let slow = AtomicBool::new(false);
                std::thread::scope(|s| {
                    let (done, pictures) = channel();
                    s.spawn(|| watch(&card, pictures, &slow, &tell));
                    paint(&card, &mut screen, draw, &mine, &tell, &slow, &done)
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

    /// Whether a picture would be drawn at once. Until then a later one is better: see [`News::Ready`].
    pub fn ready(&self) -> bool {
        let waiting = lock(&self.shared.0);
        waiting.free && waiting.next.is_none()
    }
}

fn paint<T>(
    card: &Arc<Card>,
    screen: &mut Screen,
    mut draw: impl FnMut(&mut Work, &Image, &T) -> Result<()>,
    shared: &(Mutex<Waiting<T>>, Condvar),
    tell: &impl Fn(News),
    slow: &AtomicBool,
    done: &Sender<Sent>,
) -> Result<()> {
    let mut turns = Turns::new(card)?;
    let mut canvas: Option<Image> = None;
    let mut now: Option<(T, [u32; 2])> = None;
    let mut again = false; // what is on screen is not what it should be
    let mut told = false;
    let mut owed = 0; // pictures the window still has to hear of
    loop {
        let free = turns.free(slow.load(Ordering::Relaxed), Duration::from_secs(1))?;
        if free && !told {
            lock(&shared.0).free = true;
            tell(News::Ready);
            told = true;
        }
        let next = {
            let waiting = lock(&shared.0);
            let mut waiting = shared
                .1
                .wait_while(waiting, |w| free && w.next.is_none() && !w.over && !again)
                .unwrap_or_else(PoisonError::into_inner);
            if waiting.over {
                return turns.finish();
            }
            if !free {
                continue;
            }
            let next = waiting.next.take();
            waiting.free &= next.is_none();
            next
        };
        if next.is_some() {
            now = next;
            again = true;
            told = false;
            owed += 1;
        }
        let Some((what, size)) = &now else { continue };
        let Some(mut work) = turns.begin(Duration::ZERO)? else {
            continue;
        };
        let seen = size.map(|s| s.max(1));
        if canvas.as_ref().is_none_or(|c| c.size() != seen) {
            canvas = Some(Image::new(card, seen, Format::Color)?);
        }
        let canvas = canvas.as_ref().expect("just made");
        draw(&mut work, canvas, what)?;
        let number = work.number();
        again = !screen.show(work, canvas, *size)?;
        if !again {
            let handed = Instant::now();
            let pictures = std::mem::take(&mut owed);
            let _ = done.send(Sent {
                number,
                handed,
                pictures,
            }); // the other end goes only when the card is lost
        }
    }
}

/// What went to the card.
struct Sent {
    number: u64,
    handed: Instant,
    pictures: u32,
}

/// Says when the card is done with each picture, and whether it is slow. On a thread of its own, since the one that draws
/// is busy with the next by then.
fn watch(card: &Card, pictures: Receiver<Sent>, slow: &AtomicBool, tell: &impl Fn(News)) {
    let mut last: Option<Instant> = None;
    for sent in pictures {
        if card.wait(sent.number, Duration::MAX).is_err() {
            return; // the thread that draws finds out too, and tells
        }
        let now = Instant::now();
        let began = last.map_or(sent.handed, |l| l.max(sent.handed));
        let limit = if slow.load(Ordering::Relaxed) { FAST } else { SLOW };
        slow.store(now - began > limit, Ordering::Relaxed);
        last = Some(now);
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
