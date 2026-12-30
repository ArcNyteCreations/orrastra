// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D view's pictures. They are drawn on Qt's own drawing thread, in the middle of its frame and before what Qt draws is
//! handed over, so one thread alone gives the card work and nobody has to wait for the other.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_core::Clocks;
use orrastra_gpu::{Card, Turns, is_slow};
use orrastra_view::{Shown, Viewer};

struct Drawer {
    viewer: Viewer,
    turns: Turns,
    last: Option<[u64; 3]>,
    /// What the last picture shows, and how large it was asked for.
    of: Option<(Arc<Shown>, [u32; 2])>,
}

static DRAWER: Mutex<Option<Drawer>> = Mutex::new(None);
static SHOWN: Mutex<Option<Arc<Shown>>> = Mutex::new(None);
static CLOCKS: Mutex<Option<Clocks>> = Mutex::new(None);
static FOLLOWER: Mutex<Option<Follower>> = Mutex::new(None);
static BROKE: Mutex<Option<anyhow::Error>> = Mutex::new(None);

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes the programs for the card, which can take long. The view stays empty until then.
pub fn prepare(card: &Arc<Card>) -> Result<()> {
    let drawer = Drawer {
        viewer: Viewer::new(card)?,
        turns: Turns::new(card)?,
        last: None,
        of: None,
    };
    *lock(&DRAWER) = Some(drawer);
    Ok(())
}

/// What the next picture shows.
pub fn show(what: Shown) {
    *lock(&SHOWN) = Some(Arc::new(what));
}

/// The handle and the size of a new picture. None while there is nothing to draw, or no more.
pub fn draw(size: [u32; 2]) -> Option<[u64; 3]> {
    let shown = lock(&SHOWN).clone()?;
    let mut drawer = lock(&DRAWER);
    match drawer.as_mut()?.draw(&shown, size) {
        Ok(picture) => picture,
        Err(e) => {
            *drawer = None;
            broke(e);
            None
        }
    }
}

impl Drawer {
    fn draw(&mut self, shown: &Arc<Shown>, size: [u32; 2]) -> Result<Option<[u64; 3]>> {
        if self
            .of
            .as_ref()
            .is_some_and(|(s, z)| Arc::ptr_eq(s, shown) && *z == size)
        {
            return Ok(self.last); // only the panels changed
        }
        let Some(mut work) = self.turns.begin(Duration::from_secs(1))? else {
            crate::app::wake();
            return Ok(self.last); // the card is far behind; the picture before stays
        };
        let image = self.viewer.draw(&mut work, shown, size)?;
        let [width, height] = image.size();
        self.last = Some([image.raw(), width.into(), height.into()]);
        work.send()?;
        self.of = Some((shown.clone(), size));
        Ok(self.last)
    }
}

/// Starts to follow the pictures of the window until the card is done with them.
pub fn follow(card: &Arc<Card>) -> Result<()> {
    let (to, from) = channel();
    let mine = card.clone();
    *lock(&FOLLOWER) = Some(Follower {
        card: card.clone(),
        turns: Turns::new(card)?,
        untold: 0,
        to,
        thread: std::thread::spawn(move || watch(&mine, &from)),
    });
    Ok(())
}

/// Qt's drawing thread takes up a picture. The thread can be a new one when the window was hidden.
pub fn begun() {
    if let Some(f) = lock(&FOLLOWER).as_ref() {
        f.card.only_here();
    }
    clocks(|c| c.sent());
}

/// Qt has handed a picture over. Waits until there is room for the next one, on Qt's drawing thread: that is before the
/// window's thread asks for it, so that never waits for the card.
pub fn handed() {
    let mut follower = lock(&FOLLOWER);
    let Some(f) = follower.as_mut() else { return };
    if let Err(e) = f.handed() {
        *follower = None;
        broke(e);
    }
}

struct Follower {
    card: Arc<Card>,
    turns: Turns,
    /// Pictures that were handed over and that nobody waits for yet.
    untold: u32,
    to: Sender<Sent>,
    thread: JoinHandle<()>,
}

/// What went to the card: the number of the work behind it, when, and how many pictures.
type Sent = (u64, Instant, u32);

/// A picture takes the card longer than the screen waits for one. Then only one is under way: a second would show the hand
/// later and nothing sooner.
static SLOW: AtomicBool = AtomicBool::new(false);

impl Follower {
    fn handed(&mut self) -> Result<()> {
        let patience = Duration::from_secs(1);
        self.untold += 1;
        // Work with nothing in it, behind Qt's: it is over when all before it is. The card also needs it to know when an
        // image of ours that was dropped can go: Qt's own work, which reads it, has no number, but this one comes after it.
        if let Some(work) = self.turns.begin(patience)? {
            let number = work.number();
            work.send()?;
            let _ = self.to.send((number, Instant::now(), std::mem::take(&mut self.untold)));
        }
        self.turns.free(SLOW.load(Ordering::Relaxed), patience)?;
        Ok(())
    }
}

fn watch(card: &Card, pictures: &Receiver<Sent>) {
    let mut last: Option<Instant> = None;
    for (number, handed, count) in pictures {
        if card.wait(number, Duration::MAX).is_err() {
            return; // who draws finds out too, and tells
        }
        let now = Instant::now();
        let began = last.map_or(handed, |l| l.max(handed));
        SLOW.store(is_slow(now - began, SLOW.load(Ordering::Relaxed)), Ordering::Relaxed);
        last = Some(now);
        clocks(|c| (0..count).for_each(|_| c.shown(now)));
    }
}

/// Lets go of everything on the card, after the last picture.
pub fn end() {
    let follower = lock(&FOLLOWER).take();
    if let Some(Follower { turns, to, thread, .. }) = follower {
        drop((turns, to));
        let _ = thread.join();
    }
    *lock(&DRAWER) = None;
}

/// Keeps the first thing that went wrong, for the window to tell when it closes.
pub fn broke(why: anyhow::Error) {
    lock(&BROKE).get_or_insert(why);
}

pub fn has_broken() -> bool {
    lock(&BROKE).is_some()
}

pub fn why_broken() -> Option<anyhow::Error> {
    lock(&BROKE).take()
}

/// The clocks, while someone looks at them.
pub fn clocks<T>(with: impl FnOnce(&mut Clocks) -> T) -> Option<T> {
    lock(&CLOCKS).as_mut().map(with)
}

pub fn set_clocks(clocks: Option<Clocks>) {
    let old = std::mem::replace(&mut *lock(&CLOCKS), clocks);
    drop(old);
}
