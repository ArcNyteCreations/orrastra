// SPDX-License-Identifier: GPL-3.0-or-later
//! A thread that draws, so the window's thread never waits for the card or the screen.
//!
//! When the card is lost (its driver was reset or updated, or it was unplugged), the thread lets go of all that was made with it,
//! opens a card again, and draws the newest picture there. The window only hears of it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use ash::vk;

use crate::awake::Awake;
use crate::card::{Checker, lock};
use crate::screen::Place;
use crate::things::Format;
use crate::{Bright, Card, Image, Screen, Turns, Work};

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
/// While nothing is drawn, it looks this often whether the card is still there: a lost one can leave the window black.
const LOOKS: Duration = Duration::from_secs(1);
/// And this often whether the window came to another screen, where it may use an HDR one.
const MOVES: Duration = Duration::from_millis(250);
/// A card that is lost this often within [`WHILE`] is not tried again.
const LOSSES: usize = 3;
const WHILE: Duration = Duration::from_secs(60);
/// How long there may be no card that works, as while a driver is updated.
const AWAY: Duration = Duration::from_secs(300);
/// For so long only the card from before will do. Then any is better than none, such as the one built into the processor.
const SAME: Duration = Duration::from_secs(5);
const AGAIN: Duration = Duration::from_millis(250);
/// The longest a driver may take to let go of a lost card, or to open one. One that takes longer is left behind.
const DRIVER: Duration = Duration::from_secs(10);
/// A driver that takes longer than [`Card::stuck`] to answer one call will not. Making a program is one call, and can take many seconds.
/// The tests don't wait so long.
const SILENT: Option<Duration> = if cfg!(test) {
    Some(Duration::from_secs(10))
} else {
    None
};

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
    /// The card is lost. The window keeps its last picture until there is one again, a few minutes at most.
    Lost,
    /// The window is on an HDR screen from now on, or on none any more: [`Screen::bright`]. Its pictures come out right either way, and
    /// what makes them can now use the brightness.
    Bright(Option<Bright>),
    /// It draws again, and nothing is missing. Names the card when it is another one than at first.
    Back(Option<String>),
    /// It has stopped and draws nothing any more.
    Broke(anyhow::Error),
}

impl<T: Send + 'static> Painter<T> {
    /// `prepare` runs on the new thread, so it may take its time to make programs. What it returns draws one `T` into an
    /// image as big as the window, of [`Format::Color`], or of [`Format::Light`] on an HDR screen ([`Screen::may_be_bright`]). If it gives a time, it is asked to draw the same again when nothing newer came until then.
    ///
    /// When the card is lost, what `prepare` returned is dropped, and it is asked again with a new card. So everything on the card
    /// belongs into what it returns, made only from what is not on the card, and nobody else keeps a hold of the card.
    pub fn start<D>(
        screen: Screen,
        prepare: impl FnMut(&Arc<Card>) -> Result<D> + Send + 'static,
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
            crate::go_first();
            // A panic would end this thread without a word, and leave a window that never changes again.
            let did = catch_unwind(AssertUnwindSafe(|| keep_painting(screen, prepare, &mine, &tell)));
            let did = did.unwrap_or_else(|_| Err(anyhow!("Drawing the window broke")));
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

/// What outlives a card.
struct Kept<T> {
    /// The HDR screen the window was told of.
    bright: Option<Bright>,
    /// What the window shows, or would.
    now: Option<(T, [u32; 2])>,
    /// Pictures the window still has to hear of.
    owed: u32,
}

/// Paints until the window closes, on one card after another.
fn keep_painting<T: Send, D>(
    mut screen: Screen,
    mut prepare: impl FnMut(&Arc<Card>) -> Result<D>,
    shared: &(Mutex<Waiting<T>>, Condvar),
    tell: &(impl Fn(News) + Sync),
) -> Result<()>
where
    D: FnMut(&mut Work, &Image, &T) -> Result<Option<Duration>>,
{
    let mut kept = Kept {
        bright: None,
        now: None,
        owed: 0,
    };
    let first = screen.card().name().to_owned();
    let mut losses: Vec<Instant> = vec![];
    let mut refused: Option<(Instant, String)> = None;
    let mut since: Option<Awake> = None; // when the card was lost that nothing was shown after yet
    loop {
        let card = screen.card().clone();
        let shown = AtomicBool::new(false);
        let works = || {
            if !shown.swap(true, Ordering::Relaxed) && since.is_some() {
                tell(News::Back(Some(card.name().to_owned()).filter(|n| *n != first)));
            }
        };
        let (done, pictures) = channel();
        let did = std::thread::scope(|s| {
            let watches = s.spawn(|| watch(&card, pictures, shared, &works, tell));
            let did = prepare(&card).and_then(|draw| paint(&card, &mut screen, draw, shared, tell, &done, &mut kept));
            drop(done);
            kept.owed += watches.join().unwrap_or(0);
            did
        });
        let Err(why) = did else { return Ok(()) };
        if lock(&shared.0).over {
            return Ok(()); // nobody waits for a picture any more
        }
        if card.look().is_ok() {
            // It is there and refuses something. Drivers don't always say "lost" first, and on a new card everything starts
            // empty, so that is tried once.
            let says = format!("{why:#}");
            let again = |(then, said): &(Instant, String)| *said == says && then.elapsed() < WHILE;
            if !why.chain().any(|e| e.is::<vk::Result>()) || refused.as_ref().is_some_and(again) {
                return Err(why);
            }
            refused = Some((Instant::now(), says));
        }
        lock(&shared.0).free = false;
        let shown = shown.into_inner();
        if shown || since.is_none() {
            tell(News::Lost);
            since = Some(Awake::now());
            losses.retain(|l| l.elapsed() < WHILE);
            losses.push(Instant::now());
        }
        let began = since.expect("set above");
        if losses.len() == LOSSES || began.elapsed() > AWAY {
            eprintln!("What the graphics card said last: {why:#}"); // no words for the person
        }
        if losses.len() == LOSSES {
            return Err(anyhow!(
                "The graphics card stopped working three times within a minute, so Orrastra can't draw any more. Restart the \
                 PC. If it happens again, install the newest driver for the card, from the website of its maker"
            ));
        }
        if began.elapsed() > AWAY {
            return Err(anyhow!(
                "The graphics card stopped working, and nothing can be drawn on it since. Restart the PC"
            ));
        }
        let (place, checker) = (screen.place(), card.checker());
        // The driver takes a card away only when nobody holds it, and a window takes one at a time.
        within(DRIVER, move || drop((screen, card)));
        let Some(new) = reopen(&place, &checker, &first, began, shown, shared)? else {
            return Ok(());
        };
        screen = new;
    }
}

/// Does this on a thread of its own, which is left behind when it takes longer: a driver gone wrong may never come back.
fn within<R: Send + 'static>(limit: Duration, what: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    let (done, did) = channel();
    std::thread::spawn(move || {
        let _ = done.send(what()); // nobody may be waiting any more
    });
    did.recv_timeout(limit).ok()
}

/// Opens a card in place of one that was lost then, the one of this name if it can be had. `None` when the window closes meanwhile.
fn reopen<T>(
    place: &Place,
    checker: &Checker,
    name: &str,
    lost: Awake,
    mut at_once: bool,
    shared: &(Mutex<Waiting<T>>, Condvar),
) -> Result<Option<Screen>> {
    loop {
        if !std::mem::replace(&mut at_once, false) {
            let waiting = shared.1.wait_timeout_while(lock(&shared.0), AGAIN, |w| !w.over);
            if waiting.unwrap_or_else(PoisonError::into_inner).0.over {
                return Ok(None);
            }
        }
        let (place, checker, same) = (place.clone(), checker.clone(), name.to_owned());
        let new = within(DRIVER, move || Screen::open(place, checker, &same));
        match new.unwrap_or_else(|| Err(anyhow!("Its driver does not answer"))) {
            Ok(new) if new.card().name() == name || lost.elapsed() > SAME => return Ok(Some(new)),
            Err(e) if lost.elapsed() > AWAY => {
                return Err(e).context(
                    "The graphics card stopped working and did not come back. Restart the PC, and see that the card's driver \
                     is installed",
                );
            }
            _ => {}
        }
    }
}

fn paint<T>(
    card: &Arc<Card>,
    screen: &mut Screen,
    mut draw: impl FnMut(&mut Work, &Image, &T) -> Result<Option<Duration>>,
    shared: &(Mutex<Waiting<T>>, Condvar),
    tell: &impl Fn(News),
    done: &Sender<Sent>,
    Kept { bright, now, owed }: &mut Kept<T>,
) -> Result<()> {
    let mut turns = Turns::new(card)?;
    let mut canvas: Option<Image> = None;
    let mut again = now.is_some(); // what is on screen is not what it should be
    let mut later: Option<Instant> = None; // then it draws the same once more, unless something new comes
    let mut told = false;
    let mut slow = false;
    let mut here = 0.0; // what the last picture took on this thread, in milliseconds
    loop {
        // One picture at a time. A second one would only wait behind it, and show the hand as it was by then.
        let free = turns.free(slow || !screen.no_line(), Duration::from_secs(1))?;
        if free && !slow {
            screen.seen(SEEN);
        }
        if free && !told {
            // Its next picture goes first, and brings what is new as well. Drawn in between, the old one would take a refresh of the
            // screen from it: a flight through a town whose shapes still came showed half as many pictures as it could.
            let most = {
                let mut waiting = lock(&shared.0);
                waiting.free = true;
                Duration::from_secs_f32(waiting.refresh / 1000.0)
            };
            later = later.map(|l| l.max(Instant::now() + most));
            tell(News::Ready);
            told = true;
        }
        let there = screen.bright();
        if *bright != there {
            *bright = there;
            tell(News::Bright(there));
            again = now.is_some();
        }
        let looks = if screen.may_be_bright().load(Ordering::Relaxed) {
            MOVES
        } else {
            LOOKS
        };
        let (next, refresh) = {
            let waiting = lock(&shared.0);
            let idle = |w: &mut Waiting<T>| free && w.next.is_none() && !w.over && !again;
            let long = later.map_or(looks, |l| l.saturating_duration_since(Instant::now()).min(looks));
            let woke = shared.1.wait_timeout_while(waiting, long, idle);
            let (mut waiting, woke) = woke.unwrap_or_else(PoisonError::into_inner);
            if waiting.over {
                return turns.finish();
            }
            if !free {
                continue;
            }
            if woke.timed_out() && later.is_none_or(|l| l > Instant::now()) {
                drop(waiting);
                card.look()?;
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
            *now = next;
            again = true;
            *owed += 1;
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
        let format = if there.is_some() { Format::Light } else { Format::Color };
        if canvas.as_ref().is_none_or(|c| (c.size(), c.format()) != (seen, format)) {
            canvas = Some(Image::new(card, seen, format)?);
        }
        let canvas = canvas.as_ref().expect("just made");
        later = draw(&mut work, canvas, what)?.map(|long| Instant::now() + long);
        let number = work.number();
        here = began.elapsed().as_secs_f32() * 1000.0; // without the wait for the screen's image
        again = !screen.show(work, canvas, *size)?;
        if !again {
            let pictures = std::mem::take(owed);
            let _ = done.send(Sent { number, pictures }); // the other end stays until we go
        }
    }
}

/// What went to the card.
struct Sent {
    number: u64,
    pictures: u32,
}

/// Says when the card is done with each picture. On a thread of its own, since the one that draws
/// is busy with the next by then. Gives how many it could not tell of, because the card was lost.
///
/// It also notices when that thread is stuck in the driver. Nothing can get it out, and it holds the window, so no other card
/// could draw there: it is left behind, and the window hears that it is over.
fn watch<T: Send>(
    card: &Card,
    pictures: Receiver<Sent>,
    shared: &(Mutex<Waiting<T>>, Condvar),
    works: &impl Fn(),
    tell: &impl Fn(News),
) -> u32 {
    let mut left = 0;
    loop {
        let sent = match pictures.recv_timeout(LOOKS) {
            Ok(sent) => sent,
            Err(RecvTimeoutError::Disconnected) => return left,
            Err(RecvTimeoutError::Timeout) => {
                let mut waiting = lock(&shared.0);
                if card.silent() > SILENT.unwrap_or(card.stuck) && !waiting.over {
                    (waiting.over, waiting.gone) = (true, true); // should it come back, it stops
                    drop(waiting);
                    tell(News::Broke(anyhow!(
                        "The driver of the graphics card does not answer any more, so Orrastra can't draw. Restart the PC. \
                         If it happens again, install the newest driver for the card, from the website of its maker"
                    )));
                }
                continue;
            }
        };
        if card.wait(sent.number, Duration::MAX).is_err() {
            left += sent.pictures; // the thread that draws finds out too
            continue;
        }
        let now = Instant::now();
        works(); // also when the window waits for no picture: one that rests is only drawn again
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

/// Loses cards while they draw, into a window that isn't there. Windows' drivers have none of those; there and with a real
/// window `ci/lose-card.sh` and `ci/see-window.ps1` try the whole program.
#[cfg(all(test, target_os = "linux"))]
mod losing {
    use std::sync::MutexGuard;
    use std::sync::atomic::{AtomicU32, Ordering};

    use raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, WebDisplayHandle,
        WebWindowHandle, WindowHandle,
    };

    use super::*;
    use crate::card::Calls;
    use crate::{Buffer, Memory, Paint};

    struct NoWindow;

    impl HasDisplayHandle for NoWindow {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            // SAFETY: it holds nothing.
            Ok(unsafe { DisplayHandle::borrow_raw(WebDisplayHandle::new().into()) })
        }
    }

    impl HasWindowHandle for NoWindow {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            // SAFETY: only a number.
            Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Web(WebWindowHandle::new(1))) })
        }
    }

    /// A card of its own for a test. Vulkan's checker, which only Linux has here, keeps one list of all cards and guards it with nothing
    /// (1.3.275): a call for one card while another is opened or closed can go to nowhere and end the program. So there the tests
    /// take turns, for as long as they hold the first.
    fn open() -> (Option<MutexGuard<'static, ()>>, Arc<NoWindow>, Arc<Card>) {
        static TURN: Mutex<()> = Mutex::new(());
        let turn = cfg!(target_os = "linux").then(|| lock(&TURN));
        let window = Arc::new(NoWindow);
        let card = Arc::new(Card::open(Some(window.display_handle().unwrap().as_raw())).unwrap());
        (turn, window, card)
    }

    type Picture = [u8; 4]; // all of one color

    /// Fills the canvas from a buffer on the card, and compares what the picture before came out as.
    fn prepare(
        card: &Arc<Card>,
    ) -> Result<impl FnMut(&mut Work, &Image, &Picture) -> Result<Option<Duration>> + use<>> {
        let how = crate::How {
            into: Format::Color,
            over: false,
            sorts: false,
        };
        let _program = Paint::new(card, crate::code!("drawing"), "corner", "color", how)?;
        let seen = Buffer::new(card, 4, Memory::Read)?;
        let (card, mut before) = (card.clone(), None);
        Ok(move |work: &mut Work, canvas: &Image, picture: &Picture| {
            if let Some(before) = before.replace(*picture) {
                assert_eq!(seen.read::<u8>(), before, "the picture before this one came out wrong");
            }
            let [w, h] = canvas.size();
            let color = Buffer::of(&card, &picture.repeat((w * h) as usize))?;
            work.fill(canvas, [0, 0], [w, h], &color, 0);
            work.take(canvas, [0, 0], [1, 1], &seen);
            Ok(None)
        })
    }

    /// Shows five pictures in windows of several sizes. The first card is lost when it is asked something for the `at`th time.
    /// Gives how often it was asked, and whether it was lost before the window closed.
    fn show(at: u32) -> (u32, bool) {
        let (_turn, window, card) = open();
        let screen = Screen::new(&card, window, false).unwrap();
        let (calls, checker): (Arc<Calls>, _) = (card.calls.clone(), card.checker());
        calls.count.store(0, Ordering::Relaxed);
        calls.last.store(at, Ordering::Relaxed);
        drop(card);
        let (tell, news) = channel();
        let painter = Painter::start(screen, prepare, move |n| {
            let _ = tell.send(n);
        })
        .unwrap();
        let mut lost = 0;
        for (i, size) in [[64, 64], [96, 64], [96, 64], [0, 0], [32, 48]].into_iter().enumerate() {
            painter.show([i as u8 * 40, 255 - i as u8, 7, 255], size);
            loop {
                match news.recv_timeout(Duration::from_secs(20)) {
                    Ok(News::Shown(_)) => break,
                    Ok(News::Lost) => lost += 1,
                    Ok(News::Ready | News::Back(None)) => {}
                    other => panic!("lost at {at}, picture {i}: {other:?}"),
                }
            }
        }
        drop(painter);
        for left in news.try_iter() {
            assert!(
                !matches!(left, News::Shown(_) | News::Broke(_)),
                "lost at {at}: {left:?}"
            );
        }
        assert!(lost <= 1, "lost at {at}: the second card is fine");
        assert_eq!(
            checker.mistakes(),
            0,
            "lost at {at}: Vulkan's checker found mistakes, printed above"
        );
        (calls.count.load(Ordering::Relaxed), lost == 1)
    }

    /// Shapes still come, so each picture asks to be drawn again at once. While the window goes on with new ones, they go first. Once it
    /// rests, the old one is drawn again and again, without a wait each time.
    #[test]
    fn drawing_the_same_again_takes_no_turn_from_a_window_that_moves() {
        let (_turn, window, card) = open();
        let screen = Screen::new(&card, window, false).unwrap();
        drop(card);
        let (tell, news) = channel();
        let (drew, drawn) = channel();
        let draws = move |_: &Arc<Card>| {
            let drew = drew.clone();
            Ok(move |_: &mut Work, _: &Image, picture: &u32| {
                let _ = drew.send(*picture);
                Ok(Some(Duration::ZERO))
            })
        };
        let painter = Painter::start(screen, draws, move |n| drop(tell.send(n))).unwrap();
        painter.refreshes(1.0); // a slow machine has a second to hand in the next
        for i in 0..10 {
            while !matches!(news.recv_timeout(Duration::from_secs(20)).unwrap(), News::Ready) {}
            std::thread::sleep(Duration::from_millis(3)); // as long as the window takes to make one
            painter.show(i, [64, 64]);
        }
        let next = || drawn.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!((0..10).map(|_| next()).collect::<Vec<_>>(), (0..10).collect::<Vec<_>>());
        next();
        let began = Instant::now();
        (0..5).for_each(|_| assert_eq!(next(), 9));
        assert!(began.elapsed() < Duration::from_secs(3), "each waited for the window");
    }

    /// Every picture is shown, once, and right, wherever the card is lost.
    #[test]
    fn a_card_can_be_lost_at_any_moment() {
        let (all, _) = show(0);
        let (next, lost) = (AtomicU32::new(1), AtomicU32::new(0));
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    while let at = next.fetch_add(1, Ordering::Relaxed)
                        && at <= all
                    {
                        lost.fetch_add(show(at).1.into(), Ordering::Relaxed);
                    }
                });
            }
        });
        let lost = lost.into_inner();
        println!("lost {lost} cards, at each of {all} moments");
        assert!(lost > 20, "the card was lost only {lost} times");
    }

    /// What the window hears when it shows one picture after another, until it hears of `until` losses or the end.
    fn hear(prepare: impl FnMut(&Arc<Card>) -> Result<Draws> + Send + 'static, until: usize) -> Vec<News> {
        let (_turn, window, card) = open();
        let screen = Screen::new(&card, window, false).unwrap();
        drop(card);
        let (tell, news) = channel();
        let painter = Painter::start(screen, prepare, move |n| {
            let _ = tell.send(n);
        })
        .unwrap();
        painter.show([1, 2, 3, 255], [64, 64]);
        let mut all = vec![];
        loop {
            match news.recv_timeout(Duration::from_secs(20)).unwrap() {
                News::Ready => {}
                News::Shown(_) if all.len() == until => return all,
                News::Shown(_) => painter.show([1, 2, 3, 255], [64, 64]),
                News::Broke(why) => {
                    all.push(News::Broke(why));
                    return all;
                }
                other => all.push(other),
            }
        }
    }

    type Draws = Box<dyn FnMut(&mut Work, &Image, &Picture) -> Result<Option<Duration>>>;

    #[test]
    fn one_that_is_lost_again_and_again_is_given_up() {
        let all = hear(
            |card| {
                let (mut draw, card, mut times) = (prepare(card)?, card.clone(), 0);
                Ok(Box::new(move |work: &mut Work, canvas: &Image, picture: &Picture| {
                    times += 1;
                    if times == 2 {
                        card.lose();
                    }
                    draw(work, canvas, picture)
                }))
            },
            usize::MAX,
        );
        use News::{Back, Broke, Lost};
        let [Lost, Back(None), Lost, Back(None), Lost, Broke(why)] = &all[..] else {
            panic!("{all:?}");
        };
        assert!(format!("{why:#}").contains("three times within a minute"), "{why:#}");
    }

    /// While a driver is updated the card comes and goes. That is one loss, until a picture is shown again.
    #[test]
    fn a_card_that_comes_and_goes_is_waited_for() {
        let mut times = 0;
        let all = hear(
            move |card| {
                times += 1;
                if (2..7).contains(&times) {
                    card.lose();
                }
                let (mut draw, card, mut first) = (prepare(card)?, card.clone(), times == 1);
                Ok(Box::new(move |work: &mut Work, canvas: &Image, picture: &Picture| {
                    if std::mem::take(&mut first) {
                        card.lose();
                    }
                    draw(work, canvas, picture)
                }))
            },
            2,
        );
        assert!(matches!(all[..], [News::Lost, News::Back(None)]), "{all:?}");
    }

    /// A window that is carried to an HDR screen and back, while nothing moves in it: it hears of both, and each time its picture is drawn
    /// anew into an image that fits, and comes out of the last step as bright as it should.
    #[test]
    fn a_window_goes_to_an_hdr_screen_and_back() {
        let (_turn, window, card) = open();
        let screen = Screen::new(&card, window, false).unwrap();
        let checker = card.checker();
        drop(card);
        let may = screen.may_be_bright();
        may.store(true, Ordering::Relaxed);
        let (tell, news) = channel();
        let (drew, formats) = channel();
        let draws = move |_: &Arc<Card>| {
            let drew = drew.clone();
            Ok(move |_: &mut Work, canvas: &Image, _: &()| {
                let _ = drew.send(canvas.format());
                Ok(None)
            })
        };
        let painter = Painter::start(screen, draws, move |n| drop(tell.send(n))).unwrap();
        painter.show((), [64, 48]);
        let says = |bright: Option<Bright>| *lock(&crate::bright::system::SAYS) = bright;
        let hears = |wants: Option<Bright>| {
            loop {
                match news.recv_timeout(Duration::from_secs(20)).unwrap() {
                    News::Bright(got) => break assert_eq!(got, wants),
                    News::Broke(why) => panic!("{why:#}"),
                    _ => {}
                }
            }
        };
        let last = |wants| while formats.recv_timeout(Duration::from_secs(20)).unwrap() != wants {};
        let (dim, strong) = (
            Bright {
                white: 200.0,
                peak: 4.0,
            },
            Bright {
                white: 400.0,
                peak: 2.0,
            },
        );
        last(Format::Color);
        for bright in [dim, strong] {
            says(Some(bright));
            hears(Some(bright));
            last(Format::Light);
        }
        may.store(false, Ordering::Relaxed);
        hears(None);
        last(Format::Color);
        may.store(true, Ordering::Relaxed);
        hears(Some(strong));
        says(None);
        hears(None);
        drop(painter);
        assert_eq!(checker.mistakes(), 0);
    }

    /// A thread that is stuck in the driver can't be helped, but the window must hear of it, and close.
    #[test]
    fn a_driver_that_never_answers_is_left_behind() {
        let all = hear(
            |card| {
                let card = card.clone();
                Ok(Box::new(move |_: &mut Work, _: &Image, _: &Picture| {
                    card.ask(|_| {
                        loop {
                            std::thread::park();
                        }
                    })?
                }))
            },
            usize::MAX,
        );
        let [News::Broke(why)] = &all[..] else {
            panic!("{all:?}");
        };
        assert!(why.to_string().contains("does not answer"), "{why:#}");
    }

    /// A card that is there and refuses the same thing twice is not lost, and the person hears what it said.
    #[test]
    fn what_a_card_refuses_twice_is_told() {
        let refuse =
            |_: &Arc<Card>| Err(anyhow::Error::from(vk::Result::ERROR_FEATURE_NOT_PRESENT).context("no such thing"));
        let all = hear(refuse, usize::MAX);
        let [News::Lost, News::Broke(why)] = &all[..] else {
            panic!("{all:?}");
        };
        assert!(why.to_string().contains("no such thing"), "{why:#}");
    }
}
