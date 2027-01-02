// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's own thread. It feeds the card while someone else draws a window there, hands out the newest picture without anyone
//! waiting, and goes on with the same picture when the card is lost and another one comes.
//!
//! Everything it has on a card belongs to this thread. Whoever owns the card lends it with [`Renderer::use_card`]. When what that gave is
//! dropped, the thread lets go of all it has there first: a lost card can only be closed when nobody holds anything on it.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{JoinHandle, Scope, ScopedJoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use orrastra_color::{Check, Colors, Grade, Output};
use orrastra_gpu::{Card, Code, Compute, Format, Image};

use crate::calm::Calm;
use crate::camera::View;
use crate::elsewhere;
use crate::lights::{Lamp, LampKind, Lamps};
use crate::programs::{self, Rest};
use crate::screen::ToScreen;
use crate::solid::{self, Looks, Pane};
use crate::subject::Subject;
use crate::tracer::{Done, Limits, Load, Pixel, Plainly, Quality, Saved, Tracer};

/// The sums come down to main memory this often: so much a lost card costs.
const SAVES: Duration = Duration::from_secs(10);
/// A picture is not shown more often than this, and never so often that it takes more than a twentieth of the card.
const SHOWS: Duration = Duration::from_millis(16);
/// What it did is told so often.
const TELLS: Duration = Duration::from_millis(200);
/// After so long it says that it waits for programs. Those that were kept come sooner.
const SAYS: Duration = Duration::from_secs(1);
/// How long a lost card is kept waiting for the thread to let go of it.
const LETS_GO: Duration = Duration::from_secs(5);
/// The same for a card that works. The thread may be making programs, and a driver can't be stopped in that: the software driver took over
/// 20 s on a busy machine. Left behind in there when the process ends, it crashes it.
const MAKES: Duration = Duration::from_secs(120);

/// After so long without work the card has fallen asleep. The first picture of a view then has only one of `FEW` pixels each way.
const ASLEEP: Duration = Duration::from_secs(2);
/// Programs for later are made only after so long without a change.
const QUIET: Duration = Duration::from_secs(1);
const FEW: u32 = 8;
/// A plain view that rests this long gets smooth edges, as the mean of so many pictures.
const RESTS: Duration = Duration::from_millis(150);
const SMOOTH: u32 = 16;
/// While something finer is on its way, it is looked for so often.
const FINER: Duration = Duration::from_millis(4);
/// Large geometries may always have this much of the card.
const LEAST: u64 = 64 << 20;
/// What only pictures need that follow light stays on the card for so long after the last one.
const KEEPS: Duration = Duration::from_secs(10);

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

/// What a view shows: a plain picture, or one that follows light, with the lines of a plain view around things.
#[derive(Clone)]
pub struct Wanted {
    pub plainly: Plainly,
    pub size: [u32; 2],
    /// It shows what [`Renderer::render_in`] makes for it, and a plain picture until there is some of that.
    pub lit: bool,
    /// The grain is taken out of that while it moves. At rest the plain mean of all samples comes back.
    pub calm: bool,
}

/// A plain picture of a view.
#[derive(Clone)]
pub struct Drawn {
    /// Of another size than the view while the card wakes up.
    pub image: Arc<Image>,
    /// What [`Renderer::view`] gave.
    pub number: u64,
    /// Nothing better comes.
    pub finished: bool,
    /// How long it was in the making, as the one who waits for it has it.
    pub took: Duration,
}

/// A picture as far as it is. Nothing writes into the image while someone holds it. Work begun after this was handed out finds it there.
#[derive(Clone)]
pub struct Shown {
    /// Of the format [`ToScreen::format`] says for its colors, or of the view it was made for.
    pub image: Arc<Image>,
    /// Which order it is of: what [`Renderer::render`] gave.
    pub order: u64,
    pub colors: Arc<Colors>,
    /// Of each pixel. 0 is a first look without shadows.
    pub samples: f32,
    /// Pixels that have samples.
    pub size: [u32; 2],
    /// Whether there is anything in it that [`Wanted::calm`] brought. None: with so many samples it would be the same either way.
    pub calm: Option<bool>,
    pub finished: bool,
    /// How long after the order was begun, in seconds.
    pub took: f32,
}

/// What the thread tells of itself.
#[derive(Debug)]
pub enum Heard {
    /// There is a newer [`Shown`].
    Shown,
    /// Light waits for programs that the driver takes long to make: once for each of them, and then not again with this build.
    Waits,
    /// All programs are there, so many seconds after the card was.
    Ready(f32),
    /// What it did since the last time, a few times a second while it works, and in how many seconds. For the performance log.
    Did(Done, Load, f32),
    /// What [`Renderer::read`] asked for: from which pixel on, how many each way, and of which picture.
    Read([u32; 2], [u32; 2], u64, Vec<Pixel>),
    /// The order of this number can't be made, for example because the card has no room. The next one is tried again.
    Failed(u64, anyhow::Error),
    /// There is no room on the card for what takes out grain while a view moves. It goes on with its grain.
    NoRoomToCalm(anyhow::Error),
    /// The view with this number can't be drawn plainly, as it is since [`Renderer::view`] gave the other one.
    NotDrawn(usize, u64, anyhow::Error),
}

/// What is known of a view.
#[derive(Default)]
struct ViewState {
    wanted: Option<(u64, Wanted)>,
    drawn: Option<Drawn>,
    lit: Option<Shown>,
}

struct State {
    card: Option<Arc<Card>>,
    /// How many cards there were.
    cards: u64,
    /// The thread has things on a card.
    holds: bool,
    /// With the view it is for.
    order: Option<(Option<usize>, Order)>,
    orders: u64,
    views: BTreeMap<usize, ViewState>,
    wants: u64,
    /// When a hand did something last: see [`Renderer::stir`].
    stirred: Instant,
    /// See [`Renderer::paints`].
    paints: bool,
    colors: Arc<Colors>,
    /// Pixels someone wants to know of.
    read: Option<([u32; 2], [u32; 2])>,
    newest: Option<Shown>,
    /// What the thread has on the card, in bytes.
    bytes: u64,
    /// What it may have, and how much coarser large geometries are for want of more.
    room: Option<u64>,
    coarse: f64,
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
            views: BTreeMap::new(),
            wants: 0,
            stirred: Instant::now(),
            paints: false,
            colors: Arc::new(Colors::new(&Grade::default(), Output::Srgb, Check::None, None)),
            read: None,
            newest: None,
            bytes: 0,
            room: None,
            coarse: 0.0,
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
        self.orders(None, order)
    }

    /// The same for a view, where it shows with the lines of [`Renderer::view`] around things: [`Renderer::newest_in`].
    pub fn render_in(&self, view: usize, order: Order) -> u64 {
        self.orders(Some(view), order)
    }

    fn orders(&self, view: Option<usize>, order: Order) -> u64 {
        let mut state = lock(&self.shared);
        state.order = Some((view, order));
        state.orders += 1;
        self.shared.1.notify_all();
        state.orders
    }

    /// What this view shows from now on, and nothing for None. It is drawn before any light is followed. Gives its number.
    pub fn view(&self, view: usize, wanted: Option<Wanted>) -> u64 {
        let mut state = lock(&self.shared);
        state.wants += 1;
        let number = state.wants;
        match wanted {
            Some(wanted) => {
                let held = state.views.entry(view).or_default();
                held.lit.take_if(|_| !wanted.lit);
                held.wanted = Some((number, wanted));
            }
            None => drop(state.views.remove(&view)),
        }
        self.shared.1.notify_all();
        number
    }

    /// Something goes on beside the views, as when someone types. Edges get smooth only after that: it takes the card's time.
    pub fn stir(&self) {
        lock(&self.shared).stirred = Instant::now();
    }

    /// Whether paint is on something, or about to be. The programs for that take a driver long, so they are made at once,
    /// beside whatever else goes on, and the first stroke finds them there or on their way.
    pub fn paints(&self, paints: bool) {
        let mut state = lock(&self.shared);
        if state.paints != paints {
            state.paints = paints;
            self.shared.1.notify_all();
        }
    }

    /// The newest plain picture of a view.
    pub fn drawn(&self, view: usize) -> Option<Drawn> {
        lock(&self.shared).views.get(&view)?.drawn.clone()
    }

    /// The newest picture of a view that follows light.
    pub fn newest_in(&self, view: usize) -> Option<Shown> {
        lock(&self.shared).views.get(&view)?.lit.clone()
    }

    /// Waits until this view has a plain picture of what this number stands for, but no longer than `most`.
    pub fn wait(&self, view: usize, number: u64, most: Duration) {
        let comes = |s: &mut State| {
            let held = s.views.get(&view);
            held.is_some_and(|v| v.drawn.as_ref().is_none_or(|d| d.number < number))
        };
        drop(self.shared.1.wait_timeout_while(lock(&self.shared), most, comes));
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

    /// It may have so many bytes there. Large geometries are as coarse as that asks for; all else takes what it needs.
    pub fn room(&self, bytes: u64) {
        lock(&self.shared).room = Some(bytes);
    }

    /// How many times farther from the real shapes large geometries are for want of room. 0 or 1: not at all.
    pub fn coarse(&self) -> f64 {
        lock(&self.shared).coarse
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let mut state = lock(&self.shared);
        state.over = true;
        let card = state.card.clone();
        self.shared.1.notify_all();
        let answers = lets_go(&self.shared, state, card.as_deref(), |s| s.holds);
        if let Some(thread) = self.thread.take().filter(|_| answers) {
            let _ = thread.join(); // what broke there was told
        }
    }
}

impl Drop for OnCard {
    fn drop(&mut self) {
        let mut state = lock(&self.shared);
        let mut card = None;
        if state.cards == self.number {
            card = state.card.take();
            (state.newest, state.bytes) = (None, 0);
            for view in state.views.values_mut() {
                (view.drawn, view.lit) = (None, None);
            }
        }
        self.shared.1.notify_all();
        lets_go(&self.shared, state, card.as_deref(), |s| {
            s.holds && s.cards == self.number
        });
    }
}

/// Waits until the thread has let go of its card. Gives whether it did in time.
fn lets_go(shared: &Shared, state: MutexGuard<State>, card: Option<&Card>, holds: impl Fn(&State) -> bool) -> bool {
    let began = Instant::now();
    let mut state = Some(state);
    while let Some(now) = state.take().filter(|s| holds(s)) {
        let works = card.is_some_and(|card| !card.is_lost());
        if began.elapsed() >= if works { MAKES } else { LETS_GO } {
            return false;
        }
        // not longer at once, as the card may be lost meanwhile
        let waited = shared.1.wait_timeout(now, Duration::from_millis(100));
        state = Some(waited.unwrap_or_else(PoisonError::into_inner).0);
    }
    true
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
        let mut making = Making {
            shared,
            card,
            tell,
            scope: s,
            own_walk: limits.own_walk,
            rest: None,
            more: None,
            says: None,
            begun: false,
            came: began,
            began,
            order: None,
            place: None,
            subject: None,
            tried,
            images: vec![],
            colors: lock(shared).colors.clone(),
            shown: None,
            saved: Instant::now(),
            told: (Instant::now(), Done::default()),
            views: BTreeMap::new(),
            busy: None,
            asleep: true,
            changed: Instant::now(),
            lit: None,
            later: Later::default(),
            ahead: Ahead::default(),
            details: 0,
        };
        while making.step(&mut tracer, cards, kept)? {}
        Ok(())
    })
}

/// Programs that something will want sooner or later, made while nothing else is wanted. Another process makes them, so none of them holds
/// memory of the card here: see [`elsewhere`].
#[derive(Default)]
struct Later<'s> {
    /// What was wanted on this PC before, the longest first: after an update nobody has to wait for it again. The next one is at the end, as in
    /// the others. None: nobody has asked yet which.
    before: Option<Vec<(Code, &'static str)>>,
    plain: Option<Vec<(Code, &'static str)>>,
    /// Those for paint, on a plain shape and on one with bevels: they take the longest, so they don't wait for a rendered view.
    paint: Option<Vec<(Code, &'static str)>>,
    lit: Option<Vec<(Code, &'static str)>>,
    goes: Vec<ScopedJoinHandle<'s, ()>>,
}

impl Later<'_> {
    /// As many at once as leave most of the processor to everybody else.
    fn is_busy(&mut self) -> bool {
        let most = std::thread::available_parallelism()
            .map_or(1, |n| n.get() / 8)
            .clamp(1, 4);
        self.goes.retain(|g| !g.is_finished());
        self.goes.len() >= most
    }

    /// `light`: someone followed light already.
    fn next(&mut self, card: &Card, own_walk: bool, light: bool) -> Option<(Code, &'static str)> {
        let own = own_walk || !card.asks_rays();
        let turned = |mut all: Vec<_>| {
            all.reverse();
            all
        };
        let before = || {
            let wanted = card.wanted_before();
            let all = programs::all().into_iter();
            turned(all.filter(|(code, name)| wanted(*code, name)).collect())
        };
        let before = self.before.get_or_insert_with(before).pop();
        let plain = || self.plain.get_or_insert_with(|| turned(solid::later(own))).pop();
        let paint = || {
            let both = || {
                [false, true]
                    .into_iter()
                    .flat_map(|pieces| Rest::for_paint(card, own, [pieces, false, false]))
            };
            self.paint.get_or_insert_with(|| turned(both().collect())).pop()
        };
        let lit = || self.lit.get_or_insert_with(|| turned(Rest::later(card, own))).pop();
        let next = before.or_else(plain).or_else(paint);
        next.or_else(|| light.then(lit).flatten())
    }
}

/// What was made ahead for paint, and what for.
#[derive(Default)]
struct Ahead {
    /// Looked at last. Another one may want other programs.
    of: Option<Arc<Subject>>,
    /// With bevels or not, with lamps or not.
    made: Vec<[bool; 3]>,
}

struct Making<'a, 's, 'e> {
    scope: &'s Scope<'s, 'e>,
    own_walk: bool,
    shared: &'e Shared,
    card: &'a Arc<Card>,
    tell: &'a dyn Fn(Heard),
    /// The programs that follow light, while they are made. That begins with the first order, and a first look comes before they are there.
    rest: Option<Receiver<Result<Rest>>>,
    /// What one picture needs beyond those, while it is made, and when to say so.
    more: Option<Receiver<Result<()>>>,
    says: Option<Instant>,
    begun: bool,
    /// When the card came, and when the order did.
    came: Instant,
    began: Instant,
    order: Option<(u64, Order)>,
    /// The view it is for.
    place: Option<usize>,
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
    views: BTreeMap<usize, ViewThere>,
    /// When the card had work last, and whether it slept before the order.
    busy: Option<Instant>,
    asleep: bool,
    /// When something else was wanted last.
    changed: Instant,
    /// When light was followed last, as long as what that needs is on the card.
    lit: Option<Instant>,
    later: Later<'s>,
    ahead: Ahead,
    /// Which state of large geometries the plain pictures are of.
    details: u64,
}

/// A view on the card.
#[derive(Default)]
struct ViewThere {
    /// For all pixels, and for the few of a first picture.
    panes: [Option<Pane>; 2],
    wanted: Option<(u64, Wanted)>,
    /// The newest number of which something was drawn: with few pixels, and with all.
    drawn: [u64; 2],
    images: Vec<Arc<Image>>,
    light: Option<Light>,
    /// What takes the grain out, and the order it did that for last.
    calm: Option<(Calm, u64)>,
    /// There was no room for that, and until something changes it isn't tried again.
    no_room: bool,
    /// What the large pane holds a plain picture of.
    before: Option<Plainly>,
}

/// A picture that follows light, without the lines around things.
struct Light {
    image: Image,
    of: Shown,
    view: View,
    /// The looks it was shown with, and the pane holds what it sees.
    looks: Option<Looks>,
}

impl ViewThere {
    fn image(&mut self, card: &Arc<Card>, size: [u32; 2]) -> Result<Arc<Image>> {
        free(&mut self.images, card, size, Format::Color)
    }

    fn pane(&mut self, card: &Arc<Card>, size: [u32; 2], few: bool) -> Result<&mut Pane> {
        let pane = &mut self.panes[usize::from(few)];
        pane.take_if(|p| p.size() != size);
        if pane.is_none() {
            *pane = Some(Pane::new(card, size)?);
        }
        Ok(pane.as_mut().expect("just made"))
    }

    /// The grain is to be taken out of a picture of this size.
    fn calms(&self, size: [u32; 2]) -> bool {
        Calm::fits(size) && !self.no_room && self.wanted.as_ref().is_some_and(|(_, w)| w.calm && w.lit)
    }

    /// Takes the grain out of the picture that was just shown. When there is no room for that it keeps it.
    fn cleans(
        &mut self,
        card: &Arc<Card>,
        tracer: &mut Tracer,
        (number, order): (u64, &Order),
        samples: f32,
        tell: &dyn Fn(Heard),
    ) -> Result<()> {
        let had = self.calm.take();
        let again = had.as_ref().is_some_and(|(_, of)| *of == number);
        let made = match had {
            Some((calm, _)) => Ok(calm),
            None => Calm::new(card, order.size),
        };
        let cleaned = made.and_then(|mut calm| {
            tracer.calm(&mut calm, (&order.subject, &order.view), samples, again)?;
            Ok(calm)
        });
        match cleaned {
            Ok(calm) => self.calm = Some((calm, number)),
            Err(why) if card.is_lost() => return Err(why),
            Err(why) => {
                self.no_room = true;
                tell(Heard::NoRoomToCalm(why));
            }
        }
        Ok(())
    }

    /// Something else is wanted than what was drawn last.
    fn is_old(&self) -> bool {
        self.wanted.as_ref().is_some_and(|(number, _)| self.drawn[1] < *number)
    }

    /// Its edges can still get smoother.
    fn has_steps(&self) -> bool {
        let many = self.panes[0].as_ref().map_or(0, Pane::many);
        self.light.is_none() && !self.is_old() && (1..SMOOTH).contains(&many)
    }

    fn bytes(&self) -> u64 {
        let panes = self.panes.iter().flatten().map(Pane::bytes).sum::<u64>();
        let images = self.images.iter().map(|i| i.bytes()).sum::<u64>();
        let calm = self.calm.as_ref().map_or(0, |(calm, _)| calm.bytes());
        panes + images + calm + self.light.as_ref().map_or(0, |l| l.image.bytes())
    }
}

/// An image that nobody holds: the newest is held in `State`, and one or two by whoever draws.
fn free(images: &mut Vec<Arc<Image>>, card: &Arc<Card>, size: [u32; 2], format: Format) -> Result<Arc<Image>> {
    images.retain(|i| i.size() == size && i.format() == format);
    if let Some(image) = images.iter().find(|i| Arc::strong_count(i) == 1) {
        return Ok(image.clone());
    }
    let new = Arc::new(Image::new(card, size, format)?);
    images.push(new.clone());
    Ok(new)
}

fn pixels_of(size: [u32; 2]) -> u64 {
    u64::from(size[0]) * u64::from(size[1])
}

fn each(samples: u64, size: [u32; 2]) -> f32 {
    (samples as f64 / pixels_of(size) as f64) as f32
}

fn few(size: [u32; 2]) -> [u32; 2] {
    size.map(|s| s.div_ceil(FEW))
}

impl<'s> Making<'_, 's, '_> {
    /// One step of the way. False when the card is wanted back.
    fn step(&mut self, tracer: &mut Tracer, cards: u64, kept: &mut Kept) -> Result<bool> {
        let done = self.shown.is_some_and(|s| s.2);
        let idle = self.order.is_none() || done || self.makes(tracer);
        let mut state = lock(self.shared);
        let mine = self.order.as_ref().map(|o| o.0);
        let old = |s: &State| {
            let known = |i: &usize| self.views.get(i).and_then(|v| v.wanted.as_ref()).map(|w| w.0);
            let changed = |(i, v): (&usize, &ViewState)| v.wanted.as_ref().map(|w| w.0) != known(i);
            s.views.len() != self.views.len() || s.views.iter().any(changed)
        };
        let steps = self.views.values().any(ViewThere::has_steps);
        let turned = self.is_turned();
        let works = turned || self.views.values().any(ViewThere::is_old) || steps && self.changed.elapsed() >= RESTS;
        let same = |s: &State| {
            let wants = mine.is_some() && (s.read.is_some() || !Arc::ptr_eq(&s.colors, &self.colors));
            let wants = wants || works || old(s);
            !s.over && s.cards == cards && s.card.is_some() && !wants && (s.order.is_none() || Some(s.orders) == mine)
        };
        if idle && same(&state) {
            // also those of plain views, each of which is made when first needed
            if !steps && !self.makes(tracer) && !self.later.is_busy() {
                let quiet = !self.views.is_empty() && self.changed.elapsed() >= QUIET && self.card.keeps_programs();
                let quiet = quiet && elsewhere::can();
                let card = self.card.clone();
                if card.has_new_programs() {
                    self.scope.spawn(move || card.save_programs());
                } else if let Some(next) = quiet
                    .then(|| self.later.next(self.card, self.own_walk, self.begun))
                    .flatten()
                {
                    let shared = self.shared;
                    let goes_on = move || {
                        let state = lock(shared);
                        !state.over && state.cards == cards && state.card.is_some()
                    };
                    // one that can't be made is told by whoever wants it
                    let makes = move || elsewhere::make_elsewhere(&card, next, goes_on);
                    self.later.goes.push(self.scope.spawn(move || _ = makes()));
                }
            }
            let long = Duration::from_millis(if self.makes(tracer) { 3 } else { 500 });
            let long = if steps { long.min(RESTS) } else { long };
            let long = if tracer.details().0 { long.min(FINER) } else { long };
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
        let first = self.shown.is_some_and(|s| s.1 == 0) && !self.makes(tracer);
        let holds = first && matches!(&self.order, Some((_, o)) if o.follows == Follows::Moving);
        if old(&state) {
            self.views.retain(|i, _| state.views.contains_key(i));
            for (i, view) in &state.views {
                let there = self.views.entry(*i).or_default();
                there.wanted = view.wanted.clone();
                there
                    .light
                    .take_if(|_| view.wanted.as_ref().is_none_or(|(_, w)| !w.lit));
                if view.wanted.as_ref().is_none_or(|(_, w)| !w.lit || !w.calm) {
                    (there.calm, there.no_room) = (None, false);
                }
            }
            self.changed = Instant::now();
        }
        let room = state.room;
        let newer = state
            .order
            .clone()
            .filter(|_| Some(state.orders) != mine && !holds)
            .map(|o| (state.orders, o));
        let rests = state.order.is_none() && self.order.is_some();
        let read = state.read.take();
        let paints = state.paints.then(|| {
            let lit = newer
                .as_ref()
                .map(|(_, (_, o))| o)
                .or(self.order.as_ref().map(|o| &o.1));
            let plain = || state.views.values().find_map(|v| v.wanted.as_ref());
            lit.map(|o| o.subject.clone())
                .or_else(|| plain().map(|(_, w)| w.plainly.subject.clone()))
        });
        let others = !Arc::ptr_eq(&state.colors, &self.colors);
        self.colors = state.colors.clone();
        self.changed = self.changed.max(state.stirred);
        drop(state);
        // before anything below makes a program and holds this thread
        if let Some(subject) = paints.flatten() {
            self.makes_ahead(subject);
        }
        if rests {
            self.order = None;
            self.tells(tracer);
        }
        if self.order.is_none() && self.lit.is_some_and(|l| l.elapsed() > KEEPS) {
            (self.lit, self.subject) = (None, None);
            self.images.clear();
            tracer.rest();
            self.counts(tracer);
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
        if let Some(room) = room {
            let (all, own) = (tracer.memory().iter().sum::<u64>(), tracer.memory_of_details());
            tracer.room(room.saturating_sub(all - own).max(LEAST));
        }
        let plain = self.views.values().filter_map(|v| v.wanted.as_ref());
        let plain = plain.filter(|(_, w)| !w.lit).map(|(_, w)| (&w.plainly, w.size));
        tracer.watch(plain)?;
        let (_, details) = tracer.details();
        if std::mem::replace(&mut self.details, details) != details {
            for view in self.views.values_mut().filter(|v| v.light.is_none()) {
                (view.drawn[1], view.before) = (0, None);
            }
        }
        if self.makes(tracer) && self.says.take_if(|at| Instant::now() > *at).is_some() {
            (self.tell)(Heard::Waits);
        }
        if let Some(more) = &self.more {
            match more.try_recv() {
                Ok(made) => {
                    (self.more, self.says) = (None, None);
                    self.began = Instant::now();
                    made?;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return Err(anyhow!("Making the programs broke")),
            }
        }
        // what one sees at once comes before light
        if self.draws(tracer)? {
            return Ok(true);
        }
        if let Some((number, (place, order))) = newer {
            self.place = place;
            self.begins(tracer, number, order, kept)?;
            return Ok(true);
        }
        let looks = |b: &(Instant, u64, bool)| {
            let begins = |o: &(u64, Order)| o.1.follows == Follows::None;
            b.1 > 0 || self.order.as_ref().is_some_and(begins)
        };
        let others = others || turned;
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
        if self.makes(tracer) || done {
            return Ok(true);
        }
        if let Some(makes) = tracer.missing() {
            let ((send, more), card) = (channel(), self.card.clone());
            self.scope.spawn(move || {
                let _ = send.send(makes()); // nobody waits any more when the card is gone
                card.save_programs();
            });
            (self.more, self.says) = (Some(more), Some(Instant::now() + SAYS));
            return Ok(true);
        }
        tracer.work()?;
        (self.busy, self.lit) = (Some(Instant::now()), Some(Instant::now()));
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
            at.elapsed() > often && samples > before && samples > pixels / 8 && !self.stays(*number, order)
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

    /// Light waits for programs that are made.
    fn makes(&self, tracer: &Tracer) -> bool {
        self.rest.is_some() || self.more.is_some() && tracer.missing().is_some()
    }

    /// Makes what paint on this will need, each program on a thread of its own. They are let go of again, as those of [`Later`]:
    /// whoever wants one meanwhile waits for it, and after that has it at once.
    fn makes_ahead(&mut self, subject: Arc<Subject>) {
        let is_known = self.ahead.of.as_ref().is_some_and(|of| Arc::ptr_eq(of, &subject));
        // (smoke and fog have programs of its own, which are made when they are there)
        if is_known || !self.card.keeps_programs() || !subject.smokes.is_empty() || !subject.fogs.is_empty() {
            return;
        }
        // no sky is for the lone sun, nor is a sun with something in front of it; their pictures are not on the card yet
        let has_pictures = |l: &Lamp| matches!(l.kind, LampKind::Sky { .. }) || l.front.is_some();
        let lamps = subject.lamps.iter().any(has_pictures)
            || !Lamps::new(&subject.lamps, &[], Default::default(), &[], vec![]).are_plain();
        let what = [subject.has_pieces(), subject.has_glass(), lamps];
        self.ahead.of = Some(subject);
        if self.ahead.made.contains(&what) {
            return;
        }
        self.ahead.made.push(what);
        let own = self.own_walk || !self.card.asks_rays();
        for (code, name) in Rest::for_paint(self.card, own, what) {
            let card = self.card.clone();
            // one that can't be made is told by whoever wants it
            self.scope.spawn(move || drop(Compute::new(&card, code, name)));
        }
    }

    /// Draws what is wanted of one view, if anything is.
    fn draws(&mut self, tracer: &mut Tracer) -> Result<bool> {
        let oldest = self
            .views
            .iter()
            .filter(|(_, v)| v.is_old())
            .min_by_key(|(_, v)| v.drawn[1]);
        let steps = || {
            let rests = self.changed.elapsed() >= RESTS;
            self.views.iter().find(|(_, v)| rests && v.has_steps())
        };
        let Some(i) = oldest.or_else(steps).map(|(i, _)| *i) else {
            return Ok(false);
        };
        let (began, asleep) = (Instant::now(), self.busy.is_none_or(|b| b.elapsed() > ASLEEP));
        let there = self.views.get_mut(&i).expect("just found");
        let (number, wanted) = there.wanted.clone().expect("it is old or has steps");
        let drawn = match there.light {
            Some(_) => Self::lines(there, self.card, tracer, &wanted).map(|lit| (None, lit)),
            None => Self::plain(there, self.card, tracer, number, &wanted, asleep).map(|drawn| (Some(drawn), None)),
        };
        self.busy = Some(Instant::now());
        match drawn {
            Ok((drawn, lit)) => {
                let mut state = lock(self.shared);
                let took = began.elapsed();
                let drawn = drawn.map(|drawn| Drawn { took, ..drawn });
                // it may have been wanted back by now, and a picture would hold it
                let is_ours = state.card.as_ref().is_some_and(|c| Arc::ptr_eq(c, self.card));
                if let Some(view) = state.views.get_mut(&i).filter(|_| is_ours) {
                    view.drawn = drawn.or(view.drawn.take());
                    view.lit = lit.or(view.lit.take());
                }
                self.shared.1.notify_all();
                drop(state);
                self.counts(tracer);
                (self.tell)(Heard::Shown);
            }
            Err(why) if self.card.is_lost() => return Err(why),
            Err(why) => {
                tracer.breaks_off()?;
                // it is tried again once it is another one
                *there = ViewThere {
                    drawn: [number; 2],
                    wanted: there.wanted.take(),
                    ..Default::default()
                };
                (self.tell)(Heard::NotDrawn(i, number, why));
            }
        }
        Ok(true)
    }

    fn plain(
        there: &mut ViewThere,
        card: &Arc<Card>,
        tracer: &mut Tracer,
        number: u64,
        wanted: &Wanted,
        asleep: bool,
    ) -> Result<Drawn> {
        let Wanted { plainly, size, .. } = wanted;
        // Only for another view. Where just a shape changed, as by a stroke, they would hold up the whole picture: all work goes through one
        // queue, so the window can't show them any sooner.
        let same_view = there.before.as_ref().is_some_and(|b| b.view == plainly.view);
        if asleep && !same_view && there.is_old() && there.drawn[0] < number {
            let size = few(*size);
            let image = there.image(card, size)?;
            tracer.plain(there.pane(card, size, true)?, plainly, None, &image)?;
            there.drawn[0] = number;
            return Ok(Drawn {
                image,
                number,
                finished: false,
                took: Duration::ZERO,
            });
        }
        let image = there.image(card, *size)?;
        let before = there.before.replace(plainly.clone());
        let hovers = there.is_old() && before.is_some_and(|b| b.same_but_hover(plainly));
        let next = if there.is_old() {
            0
        } else {
            there.pane(card, *size, false)?.many()
        };
        let pane = there.pane(card, *size, false)?;
        if hovers && pane.many() > 0 {
            tracer.hover(pane, &plainly.view, &plainly.looks, &image)?;
        } else {
            tracer.plain(pane, plainly, Some(next), &image)?;
        }
        let finished = pane.many() >= SMOOTH && !tracer.details().0;
        there.drawn = [number; 2];
        Ok(Drawn {
            image,
            number,
            finished,
            took: Duration::ZERO,
        })
    }

    /// Other lines over the same light, where they changed.
    fn lines(there: &mut ViewThere, card: &Arc<Card>, tracer: &mut Tracer, wanted: &Wanted) -> Result<Option<Shown>> {
        there.drawn = there.wanted.as_ref().map_or(there.drawn, |(number, _)| [*number; 2]);
        let light = there.light.as_ref().expect("it is lit");
        let looks = &wanted.plainly.looks;
        let size = match &light.looks {
            Some(l) if l.same_but_hover(looks) && l.hover == looks.hover => return Ok(None),
            Some(_) => there.panes[0].as_ref().map(Pane::size),
            None => None,
        };
        let Some(size) = size else { return Ok(None) }; // the next picture that follows light has them
        let image = there.image(card, size)?;
        let (Some(pane), Some(light)) = (&mut there.panes[0], &mut there.light) else {
            return Ok(None);
        };
        tracer.lit(pane, &light.view, looks, &light.image, false, &image)?;
        light.looks = Some(looks.clone());
        light.of.image = image;
        Ok(Some(light.of.clone()))
    }

    /// Says what it has of the card's memory.
    fn counts(&self, tracer: &Tracer) {
        let bytes = tracer.memory().iter().sum::<u64>() + self.images.iter().map(|i| i.bytes()).sum::<u64>();
        let mut state = lock(self.shared);
        state.bytes = bytes + self.views.values().map(ViewThere::bytes).sum::<u64>();
        state.coarse = tracer.coarse();
    }

    fn begins(&mut self, tracer: &mut Tracer, number: u64, order: Order, kept: &mut Kept) -> Result<()> {
        if self.order.is_none() || self.shown.is_some_and(|s| s.2) {
            self.told.0 = Instant::now(); // it had nothing to do
        }
        if !self.begun {
            self.begun = true;
            let (send, rest) = channel();
            let (card, own_walk) = (self.card.clone(), self.own_walk);
            self.scope.spawn(move || {
                let _ = send.send(Rest::new(&card, own_walk)); // nobody waits any more when the card is gone
            });
            (self.rest, self.came) = (Some(rest), Instant::now());
        }
        *self.tried = number;
        self.began = Instant::now();
        self.lit = Some(self.began);
        self.asleep = self.busy.is_none_or(|b| b.elapsed() > ASLEEP);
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
        let calm = self
            .place
            .and_then(|i| self.views.get(&i))
            .is_some_and(|v| v.calms(order.size));
        let quality = Quality {
            // grain that is another one each time is what pictures after each other can help with
            seed: match order.follows {
                Follows::Moving if calm => order.quality.seed.wrapping_add(number as u32),
                _ => order.quality.seed,
            },
            ..order.quality
        };
        tracer.begin(&order.subject, same, &order.view, order.size, quality, saved)?;
        tracer.once(!first);
        self.subject = Some(order.subject.clone());
        self.order = Some((number, order));
        self.told.1 = tracer.done();
        self.saved = Instant::now();
        self.counts(tracer);
        if first {
            return self.hand_out(tracer, tracer.done().samples, false);
        }
        self.shown = Some((self.began, 0, false));
        Ok(())
    }

    /// Whether the picture of a move stays as it was cleaned first, until the next one. More samples would bring its grain back: a small picture
    /// gets hundreds of them in its sky while the rest still has its first, and only their mean is known.
    fn stays(&self, number: u64, order: &Order) -> bool {
        let there = self.place.and_then(|i| self.views.get(&i));
        let cleaned = |v: &ViewThere| v.calms(order.size) && v.calm.as_ref().is_some_and(|(_, of)| *of == number);
        order.follows == Follows::Moving && there.is_some_and(cleaned)
    }

    /// Whether the view that is worked on has its light with its grain and wants it without, or the other way round.
    fn is_turned(&self) -> bool {
        let (Some((number, _)), Some(there)) = (&self.order, self.place.and_then(|i| self.views.get(&i))) else {
            return false;
        };
        let wants = there.wanted.as_ref().is_some_and(|(_, w)| w.calm);
        let has = there.calm.as_ref().is_some_and(|(_, of)| of == number);
        let shows = there
            .light
            .as_ref()
            .filter(|l| l.of.order == *number)
            .and_then(|l| l.of.calm);
        shows.is_some_and(|shows| shows != (wants && has))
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
        let samples_each = each(samples, order.size);
        let shown = |image, calm| Shown {
            image,
            order: *number,
            colors: self.colors.clone(),
            samples: samples_each,
            size: order.size,
            calm,
            finished,
            took: self.began.elapsed().as_secs_f32(),
        };
        let format = ToScreen::format(&self.colors);
        let there = self.place.map(|i| (i, self.views.get_mut(&i)));
        let (view, shown) = match there {
            None => {
                let image = free(&mut self.images, self.card, order.size, format)?;
                tracer.to_screen(&image, &self.colors)?;
                (None, shown(image, None))
            }
            Some((i, Some(there))) if there.wanted.as_ref().is_some_and(|(_, w)| w.lit) => {
                let wanted = there.wanted.as_ref().expect("just seen").1.clone();
                // the card is still slow: few pixels see what stands there, and the next picture has them all
                let few_ = std::mem::take(&mut self.asleep) && order.follows == Follows::Moving;
                let size = if few_ { few(wanted.size) } else { wanted.size };
                let image = there.image(self.card, size)?;
                let fits = |l: &Light| l.image.size() == order.size && l.image.format() == format;
                let old = there.light.take().filter(fits);
                let holds = old.as_ref().is_some_and(|l| l.looks.is_some() && l.of.order == *number);
                let light = match old {
                    Some(old) => old.image,
                    None => Image::new(self.card, order.size, format)?,
                };
                let cleans = there.calms(order.size)
                    && match &there.calm {
                        Some((calm, of)) if of == number => calm.is_old(samples_each),
                        // each pixel has to have one
                        _ => order.follows != Follows::None && samples >= pixels_of(order.size),
                    };
                if cleans {
                    there.cleans(self.card, tracer, (*number, order), samples_each, self.tell)?;
                }
                let calm = there.calm.as_mut().filter(|(_, of)| wanted.calm && of == number);
                let is_calm = (!Calm::is_plain(samples_each)).then_some(calm.is_some());
                match calm {
                    Some((calm, _)) => tracer.calm_to_screen(calm, samples_each, &light, &self.colors)?,
                    None => tracer.to_screen(&light, &self.colors)?,
                }
                let looks = wanted.plainly.looks;
                let pane = there.pane(self.card, size, few_)?;
                tracer.lit(pane, &order.view, &looks, &light, !holds, &image)?;
                let of = shown(image, is_calm);
                there.light = Some(Light {
                    image: light,
                    of: of.clone(),
                    view: order.view,
                    looks: (!few_).then_some(looks),
                });
                there.before = None;
                (Some(i), of)
            }
            _ => {
                self.shown = Some((Instant::now(), samples, finished));
                return Ok(()); // nobody wants it any more
            }
        };
        self.shown = Some((Instant::now(), samples, finished));
        let mut state = lock(self.shared);
        match view {
            _ if state.card.is_none() => {}
            None => state.newest = Some(shown),
            Some(i) => {
                if let Some(view) = state.views.get_mut(&i) {
                    (view.lit, view.drawn) = (Some(shown), None);
                }
            }
        }
        self.shared.1.notify_all();
        drop(state);
        (self.tell)(Heard::Shown);
        Ok(())
    }
}
