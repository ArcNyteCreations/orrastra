// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's own thread. It feeds the card while someone else draws a window there, hands out the newest picture without anyone
//! waiting, and goes on with the same picture when the card is lost and another one comes.
//!
//! Everything it has on a card belongs to this thread. Whoever owns the card lends it with [`Renderer::use_card`]. When what that gave is
//! dropped, the thread lets go of all it has there first: a lost card can only be closed when nobody holds anything on it.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use orrastra_color::{Check, Colors, Grade, Output};
use orrastra_gpu::{Card, Image};

use crate::camera::View;
use crate::programs::Rest;
use crate::screen::ToScreen;
use crate::subject::Subject;
use crate::tracer::{Done, Limits, Load, Pixel, Quality, Saved, Tracer};

/// The sums come down to main memory this often: so much a lost card costs.
const SAVES: Duration = Duration::from_secs(10);
/// A picture is not shown more often than this, and never so often that it takes more than a twentieth of the card.
const SHOWS: Duration = Duration::from_millis(16);
/// What it did is told so often.
const TELLS: Duration = Duration::from_millis(200);
/// How long a card is kept waiting for the thread to let go of it. While the large programs are still being made it waits for them, a second
/// or two, since a driver can't be stopped in that; only one that does not answer takes as long as this.
const LETS_GO: Duration = Duration::from_secs(5);

/// How an order stands to those before and after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follows {
    /// To none: it begins with a first look at once, without shadows.
    None,
    /// One of many while something moves. It is shown once every pixel has a sample, and the next one waits for that however long it takes:
    /// else nothing would be shown at all when orders come quicker than pictures.
    Moving,
    /// The one after those, at rest. It is shown once every pixel has a sample too, but the next one waits for nothing.
    Resting,
}

/// A picture that is wanted.
#[derive(Clone)]
pub struct Order {
    /// The same one as before means that it did not change.
    pub subject: Arc<Subject>,
    pub view: View,
    pub size: [u32; 2],
    pub quality: Quality,
    pub follows: Follows,
}

/// A picture as far as it is. Nothing writes into the image while someone holds it. Work begun after this was handed out finds it there.
#[derive(Clone)]
pub struct Shown {
    /// Of the format [`ToScreen::format`] says for its colors.
    pub image: Arc<Image>,
    /// Which order it is of: what [`Renderer::render`] gave.
    pub order: u64,
    pub colors: Arc<Colors>,
    /// Of each pixel. 0 is a first look without shadows.
    pub samples: f32,
    pub finished: bool,
    /// How long after the order was begun, in seconds.
    pub took: f32,
}

/// What the thread tells of itself.
#[derive(Debug)]
pub enum Heard {
    /// There is a newer [`Shown`].
    Shown,
    /// All programs are there, so many seconds after the card was.
    Ready(f32),
    /// What it did since the last time, a few times a second while it works, and in how many seconds. For the performance log.
    Did(Done, Load, f32),
    /// What [`Renderer::read`] asked for: from which pixel on, how many each way, and of which picture.
    Read([u32; 2], [u32; 2], u64, Vec<Pixel>),
    /// The order of this number can't be made, for example because the card has no room. The next one is tried again.
    Failed(u64, anyhow::Error),
}

struct State {
    card: Option<Arc<Card>>,
    /// How many cards there were.
    cards: u64,
    /// The thread has things on a card.
    holds: bool,
    order: Option<Order>,
    orders: u64,
    colors: Arc<Colors>,
    /// Pixels someone wants to know of.
    read: Option<([u32; 2], [u32; 2])>,
    newest: Option<Shown>,
    /// What the thread has on the card, in bytes.
    bytes: u64,
    over: bool,
}

impl Default for State {
    fn default() -> State {
        State {
            card: None,
            cards: 0,
            holds: false,
            order: None,
            orders: 0,
            colors: Arc::new(Colors::new(&Grade::default(), Output::Srgb, Check::None, None)),
            read: None,
            newest: None,
            bytes: 0,
            over: false,
        }
    }
}

type Shared = (Mutex<State>, Condvar);

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Renderer {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// The renderer works on a card as long as this is there. Dropping it waits until everything of it there is gone.
pub struct OnCard {
    shared: Arc<Shared>,
    number: u64,
}

impl Renderer {
    /// `tell` is called on the renderer's thread, so it should be quick.
    pub fn start(limits: Limits, tell: impl Fn(Heard) + Send + 'static) -> Result<Renderer> {
        let shared = Arc::new(Shared::default());
        let mine = shared.clone();
        let thread = std::thread::Builder::new()
            .name("renders".into())
            .spawn(move || run(&mine, limits, &tell))?;
        Ok(Renderer {
            shared,
            thread: Some(thread),
        })
    }

    /// From here on it works on this card.
    #[must_use = "it stops when this is dropped"]
    pub fn use_card(&self, card: &Arc<Card>) -> OnCard {
        let mut state = lock(&self.shared);
        state.card = Some(card.clone());
        state.cards += 1;
        self.shared.1.notify_all();
        OnCard {
            shared: self.shared.clone(),
            number: state.cards,
        }
    }

    /// Wants this picture instead of the one before, and gives its number.
    pub fn render(&self, order: Order) -> u64 {
        let mut state = lock(&self.shared);
        state.order = Some(order);
        state.orders += 1;
        self.shared.1.notify_all();
        state.orders
    }

    /// How light is shown from now on. The picture goes on as it is, and one that is finished is shown anew.
    pub fn colors(&self, colors: Arc<Colors>) {
        lock(&self.shared).colors = colors;
        self.shared.1.notify_all();
    }

    /// Asks for the pixels from this one on, so many each way, of the newest picture: [`Heard::Read`] brings them. What was asked before
    /// and has not come yet is forgotten.
    pub fn read(&self, at: [u32; 2], size: [u32; 2]) {
        lock(&self.shared).read = Some((at, size));
        self.shared.1.notify_all();
    }

    /// Wants nothing more. The newest picture stays.
    pub fn rest(&self) {
        let mut state = lock(&self.shared);
        state.order = None;
        state.orders += 1;
        self.shared.1.notify_all();
    }

    /// Whoever draws it holds on to it until that work is handed over. To be let go of before the [`OnCard`] is.
    pub fn newest(&self) -> Option<Shown> {
        lock(&self.shared).newest.clone()
    }

    /// How much of the card's memory it has.
    pub fn memory(&self) -> u64 {
        lock(&self.shared).bytes
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        lock(&self.shared).over = true;
        self.shared.1.notify_all();
        let waited = self
            .shared
            .1
            .wait_timeout_while(lock(&self.shared), LETS_GO, |s| s.holds);
        let answers = waited.is_ok_and(|(_, w)| !w.timed_out());
        if let Some(thread) = self.thread.take().filter(|_| answers) {
            let _ = thread.join(); // what broke there was told
        }
    }
}

impl Drop for OnCard {
    fn drop(&mut self) {
        let mut state = lock(&self.shared);
        if state.cards == self.number {
            (state.card, state.newest, state.bytes) = (None, None, 0);
        }
        self.shared.1.notify_all();
        let newer = |s: &mut State| s.holds && s.cards == self.number;
        let _ = self.shared.1.wait_timeout_while(state, LETS_GO, newer);
    }
}

/// What outlives a card: of which order, and how far it was.
type Kept = Option<(u64, Saved)>;

fn run(shared: &Arc<Shared>, limits: Limits, tell: &dyn Fn(Heard)) {
    let mut kept: Kept = None;
    loop {
        let waits = shared.1.wait_while(lock(shared), |s| !s.over && s.card.is_none());
        let mut state = waits.unwrap_or_else(PoisonError::into_inner);
        if state.over {
            return;
        }
        let (Some(card), cards, orders) = (state.card.clone(), state.cards, state.orders) else {
            continue;
        };
        state.holds = true;
        drop(state);
        let mut tried = orders;
        let did = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            on_card(shared, &card, cards, limits, &mut kept, &mut tried, tell)
        }));
        let did = did.unwrap_or_else(|_| Err(anyhow!("Working out the picture broke")));
        let lost = did.is_err() && card.is_lost();
        drop(card);
        let mut state = lock(shared);
        state.holds = false;
        shared.1.notify_all();
        let Err(why) = did else { continue };
        if !lost {
            drop(state);
            tell(Heard::Failed(tried, why));
            state = lock(shared);
        }
        // a lost card is replaced by whoever owns it; after anything else the next order may be easier
        let same = |s: &mut State| {
            let waits = lost || s.orders == tried || s.order.is_none();
            !s.over && s.cards == cards && s.card.is_some() && waits
        };
        drop(shared.1.wait_while(state, same));
    }
}

/// Works on this card until it is taken away.
fn on_card(
    shared: &Shared,
    card: &Arc<Card>,
    cards: u64,
    limits: Limits,
    kept: &mut Kept,
    tried: &mut u64,
    tell: &dyn Fn(Heard),
) -> Result<()> {
    let began = Instant::now();
    let mut tracer = Tracer::new(card, limits)?;
    std::thread::scope(|s| {
        // the first pictures come while the large programs are still being made
        let (send, rest) = channel();
        s.spawn(move || {
            let _ = send.send(Rest::new(card, limits.own_walk)); // nobody waits any more when the card is gone
        });
        let mut making = Making {
            shared,
            card,
            tell,
            rest: Some(rest),
            came: began,
            began,
            order: None,
            subject: None,
            tried,
            images: vec![],
            colors: lock(shared).colors.clone(),
            shown: None,
            saved: Instant::now(),
            told: (Instant::now(), Done::default()),
        };
        while making.step(&mut tracer, cards, kept)? {}
        Ok(())
    })
}

struct Making<'a> {
    shared: &'a Shared,
    card: &'a Arc<Card>,
    tell: &'a dyn Fn(Heard),
    /// The programs that are still being made.
    rest: Option<Receiver<Result<Rest>>>,
    /// When the card came, and when the order did.
    came: Instant,
    began: Instant,
    order: Option<(u64, Order)>,
    /// What the tracer holds on the card. It stays there while nothing is wanted.
    subject: Option<Arc<Subject>>,
    /// The newest order that was begun, whether it could be made or not.
    tried: &'a mut u64,
    images: Vec<Arc<Image>>,
    colors: Arc<Colors>,
    /// When a picture was shown last, how many samples were in it, and whether it was the last one.
    shown: Option<(Instant, u64, bool)>,
    saved: Instant,
    told: (Instant, Done),
}

impl Making<'_> {
    /// One step of the way. False when the card is wanted back.
    fn step(&mut self, tracer: &mut Tracer, cards: u64, kept: &mut Kept) -> Result<bool> {
        let done = self.shown.is_some_and(|s| s.2);
        let idle = self.order.is_none() || done || self.rest.is_some();
        let mut state = lock(self.shared);
        let mine = self.order.as_ref().map(|o| o.0);
        let same = |s: &State| {
            let wants = mine.is_some() && (s.read.is_some() || !Arc::ptr_eq(&s.colors, &self.colors));
            !s.over && s.cards == cards && s.card.is_some() && !wants && (s.order.is_none() || Some(s.orders) == mine)
        };
        if idle && same(&state) {
            let long = Duration::from_millis(if self.rest.is_some() { 3 } else { 500 });
            state = self
                .shared
                .1
                .wait_timeout(state, long)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if state.over || state.cards != cards || state.card.is_none() {
            return Ok(false);
        }
        // whoever moves something would see only first looks, or nothing at all
        let first = self.shown.is_some_and(|s| s.1 == 0) && self.rest.is_none();
        let holds = first && matches!(&self.order, Some((_, o)) if o.follows == Follows::Moving);
        let newer = state
            .order
            .clone()
            .filter(|_| Some(state.orders) != mine && !holds)
            .map(|o| (state.orders, o));
        let rests = state.order.is_none() && self.order.is_some();
        let read = state.read.take();
        let others = !Arc::ptr_eq(&state.colors, &self.colors);
        self.colors = state.colors.clone();
        drop(state);
        if rests {
            self.order = None;
            self.tells(tracer);
        }

        if let Some(rest) = &self.rest {
            match rest.try_recv() {
                Ok(rest) => {
                    tracer.take(rest?);
                    self.rest = None;
                    (self.tell)(Heard::Ready(self.came.elapsed().as_secs_f32()));
                    self.card.save_programs();
                    self.saved = Instant::now();
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return Err(anyhow!("Making the programs broke")),
            }
        }
        if let Some((number, order)) = newer {
            self.begins(tracer, number, order, kept)?;
            return Ok(true);
        }
        let looks = |b: &(Instant, u64, bool)| {
            let begins = |o: &(u64, Order)| o.1.follows == Follows::None;
            b.1 > 0 || self.order.as_ref().is_some_and(begins)
        };
        if let (true, Some(before)) = (others && self.order.is_some(), self.shown.filter(looks)) {
            self.hand_out(tracer, before.1, before.2)?;
            self.shown = Some(before); // the light in it is as old as it was
        }
        let Some((number, order)) = &self.order else {
            return Ok(true);
        };
        if let Some((at, size)) = read
            && (0..2).all(|k| size[k] > 0 && at[k] < order.size[k] && size[k] <= order.size[k] - at[k])
        {
            (self.tell)(Heard::Read(at, size, *number, tracer.read(at, size)?));
        }
        if self.rest.is_some() || done {
            return Ok(true);
        }
        tracer.work()?;
        if order.quality.time.is_some_and(|t| self.began.elapsed() > t) {
            tracer.stop();
        }
        if let Some(saved) = tracer.saved() {
            *kept = Some((*number, saved));
            self.saved = Instant::now();
        }
        if self.saved.elapsed() > SAVES {
            tracer.save(); // nothing new while one is still coming
        }
        let (finished, samples) = (tracer.is_finished(), tracer.done().samples);
        let pixels = order.size.iter().map(|s| u64::from(*s)).product::<u64>();
        let (at, before, _) = self.shown.expect("a first look came with the order");
        let often = SHOWS.max(Duration::from_secs_f32(tracer.show_took() * 20.0 / 1e3));
        let ready = if before == 0 && order.follows != Follows::None {
            samples >= pixels
        } else {
            // no pixel is newly complete before a good part of them had another sample
            at.elapsed() > often && samples > before && samples > pixels / 8
        };
        if finished || ready {
            tracer.show()?;
            tracer.once(false);
            self.hand_out(tracer, samples, finished)?;
        }
        if self.told.0.elapsed() > TELLS || finished {
            self.tells(tracer);
        }
        Ok(true)
    }

    fn begins(&mut self, tracer: &mut Tracer, number: u64, order: Order, kept: &mut Kept) -> Result<()> {
        if self.order.is_none() || self.shown.is_some_and(|s| s.2) {
            self.told.0 = Instant::now(); // it had nothing to do
        }
        *self.tried = number;
        self.began = Instant::now();
        let first = order.follows == Follows::None;
        // taken out: if it breaks halfway, nothing is known of what the tracer holds
        let had = self.subject.take();
        let same = had.is_some_and(|old| Arc::ptr_eq(&old, &order.subject));
        if kept.as_ref().is_some_and(|k| k.0 != number) {
            *kept = None;
        }
        let saved = kept.as_ref().map(|k| &k.1);
        self.tells(tracer);
        self.order = None; // what is there for the old one goes
        tracer.moves(order.follows == Follows::Moving);
        tracer.begin(&order.subject, same, &order.view, order.size, order.quality, saved)?;
        tracer.once(!first);
        self.subject = Some(order.subject.clone());
        self.order = Some((number, order));
        self.told.1 = tracer.done();
        self.saved = Instant::now();
        let bytes = tracer.memory().iter().sum::<u64>();
        lock(self.shared).bytes = bytes + self.images.iter().map(|i| i.bytes()).sum::<u64>();
        if first {
            return self.hand_out(tracer, tracer.done().samples, false);
        }
        self.shown = Some((self.began, 0, false));
        Ok(())
    }

    fn tells(&mut self, tracer: &mut Tracer) {
        let (load, done) = (tracer.load(), tracer.done());
        if load.works > 0 {
            let long = self.told.0.elapsed().as_secs_f32();
            (self.tell)(Heard::Did(done.since(&self.told.1), load, long));
            self.told.0 = Instant::now();
        }
        self.told.1 = done;
    }

    /// Makes what the tracer shows the newest picture.
    fn hand_out(&mut self, tracer: &mut Tracer, samples: u64, finished: bool) -> Result<()> {
        let (number, order) = self.order.as_ref().expect("one is being made");
        // into one that nobody holds: the newest is held in `State`, and one or two by whoever draws
        let format = ToScreen::format(&self.colors);
        self.images.retain(|i| i.size() == order.size && i.format() == format);
        let free = self.images.iter().position(|i| Arc::strong_count(i) == 1);
        let image = match free {
            Some(i) => self.images[i].clone(),
            None => {
                let new = Arc::new(Image::new(self.card, order.size, format)?);
                self.images.push(new.clone());
                new
            }
        };
        tracer.to_screen(&image, &self.colors)?;
        let pixels = order.size.iter().map(|s| *s as f32).product::<f32>();
        let shown = Shown {
            image,
            order: *number,
            colors: self.colors.clone(),
            samples: samples as f32 / pixels,
            finished,
            took: self.began.elapsed().as_secs_f32(),
        };
        self.shown = Some((Instant::now(), samples, finished));
        let mut state = lock(self.shared);
        if state.card.is_some() {
            state.newest = Some(shown);
        }
        drop(state);
        (self.tell)(Heard::Shown);
        Ok(())
    }
}
