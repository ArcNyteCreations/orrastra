// SPDX-License-Identifier: GPL-3.0-or-later
//! A thread that draws, so the window's thread never waits for the card or the screen.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};

use crate::card::lock;
use crate::things::Format;
use crate::{Card, Image, Screen, Turns, Work};

/// The longest a window that closes waits for its painter. One that hangs in a driver is left behind.
const LAST: Duration = Duration::from_secs(2);

/// Draws what the window's thread hands it. Only the newest counts: what comes while it is busy replaces what waits.
/// Dropping it waits a moment for the card: do that on another thread where a window stays open.
pub struct Painter<T> {
    shared: Arc<(Mutex<Waiting<T>>, Condvar)>,
}

struct Waiting<T> {
    next: Option<(T, [u32; 2])>,
    over: bool, // it should stop
    gone: bool, // it has
}

/// What the painter tells the window, from its own thread.
#[derive(Debug)]
pub enum News {
    /// It took what was waiting: a good moment to make the next one, if something moves.
    Ready,
    /// What it took last is on the screen since then.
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
        tell: impl Fn(News) + Send + 'static,
    ) -> Result<Painter<T>>
    where
        D: FnMut(&mut Work, &Image, &T) -> Result<()>,
    {
        let shared = Arc::new((
            Mutex::new(Waiting {
                next: None,
                over: false,
                gone: false,
            }),
            Condvar::new(),
        ));
        let mine = shared.clone();
        std::thread::Builder::new().name("draws".into()).spawn(move || {
            // A panic would end this thread without a word, and leave a window that never changes again.
            let did = catch_unwind(AssertUnwindSafe(|| {
                prepare(&card).and_then(|draw| paint(&card, &mut screen, draw, &mine, &tell))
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

    /// False while something still waits to be drawn: making another now would be for nothing.
    pub fn ready(&self) -> bool {
        lock(&self.shared.0).next.is_none()
    }
}

fn paint<T>(
    card: &Arc<Card>,
    screen: &mut Screen,
    mut draw: impl FnMut(&mut Work, &Image, &T) -> Result<()>,
    shared: &(Mutex<Waiting<T>>, Condvar),
    tell: &impl Fn(News),
) -> Result<()> {
    let mut turns = Turns::new(card)?;
    let mut canvas: Option<Image> = None;
    let mut now: Option<(T, [u32; 2])> = None;
    let mut again = false; // what is on screen is not what it should be
    loop {
        {
            let waiting = lock(&shared.0);
            let waiting = shared
                .1
                .wait_while(waiting, |w| w.next.is_none() && !w.over && !again)
                .unwrap_or_else(PoisonError::into_inner);
            if waiting.over {
                return turns.finish();
            }
        }
        // First a free turn, then the newest picture: the other way round it would be one old by the time it is drawn.
        let Some(mut work) = turns.begin(Duration::from_secs(1))? else {
            continue;
        };
        let next = lock(&shared.0).next.take();
        let new = next.is_some();
        if new {
            now = next;
            tell(News::Ready);
        }
        let Some((what, size)) = &now else { continue };
        let seen = size.map(|s| s.max(1));
        if canvas.as_ref().is_none_or(|c| c.size() != seen) {
            canvas = Some(Image::new(card, seen, Format::Color)?);
        }
        let canvas = canvas.as_ref().expect("just made");
        draw(&mut work, canvas, what)?;
        again = !screen.show(work, canvas, *size)?;
        if new {
            tell(News::Shown(Instant::now()));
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
