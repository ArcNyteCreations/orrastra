// SPDX-License-Identifier: GPL-3.0-or-later
//! Has the picture engine make what the 3D views show. One engine does them one after the other: first each view that shows something old,
//! with as many pixels as it gets done in time, then all that rest, in turns. What it is given is worked out in jobs.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_color::{Check, Colors, Grade, Output};
use orrastra_core::{CardShare, CardUse, Desk, Only, PAINT, Rendered, Shading, Short, Urgency, shown_mask};
use orrastra_gpu::{Card, Image};
use orrastra_nodes::fog::fogs;
use orrastra_nodes::light::LIGHT;
use orrastra_nodes::light::front::has_pictures;
use orrastra_nodes::sky::skies;
use orrastra_nodes::smoke::smokes;
use orrastra_nodes::{Time, Want};
use orrastra_render::{
    Drawn, Follows, Heard, Limits, OnCard, Order, Plainly, Quality, Renderer, Shown as Made, Subject, View, Wanted,
};
use orrastra_scene::{Name, Scene};
use orrastra_ui::Ui;
use orrastra_view::{ByRays, Lag, Left, Parts, Rendering, Shown, Subjects, Surfaces, Tells};

use crate::view_pen::RESTS;
use crate::{Inside, Worked, version_of};

/// Samples of each pixel, for a view at rest. Several get them in turns, each up to the next of these numbers: every turn begins anew, so
/// what is lost with that is an eighth at most.
const SAMPLES: u32 = 1024;
const TURNS: [u32; 3] = [16, 128, SAMPLES];
/// What one picture of a view that moves may take, in seconds: it gets fewer pixels when it takes longer than the last, and more when
/// all of them would be done before the first.
const MOVING: [f32; 2] = [0.012, 0.022];
/// Of so many pixels each way only one is drawn, at most. So it is for the first picture after a rest: the card has fallen asleep.
const FEWEST: u32 = 8;
const ASLEEP: Duration = Duration::from_secs(2);
/// When no picture of what moves came for so long, the next one has as few pixels too.
const STUCK: Duration = Duration::from_millis(100);
/// Whose wish the nodes of materials are.
const WHO: &str = "rendered";
/// A picture that gets cleaner is looked at so often, and once it is a few seconds old, so often.
const LOOKS: Duration = Duration::from_millis(16);
const LOOKS_LATER: Duration = Duration::from_millis(100);
/// A plain view that moves is waited for so long, so that it goes with all else in the window, unless the last picture of it took longer:
/// then the wait would be for nothing, and the window show half as many pictures. And then it is looked for so often.
const WAITS: Duration = Duration::from_millis(12);
const LOOKS_NOW: Duration = Duration::from_millis(2);

/// How much room there is on the card is asked so often.
const ASKS: Duration = Duration::from_secs(1);

/// Has the views made. Lives on the thread that draws.
pub struct RenderPen {
    // in the order they have to go
    views: Vec<Seen>,
    plain: Vec<Option<Plain>>,
    card: Arc<Card>,
    quiet: Instant,
    _on_card: OnCard,
    renderer: Renderer,
    share: CardShare,
    /// When it was last asked how much room there is, and what doesn't allow more.
    asked: Option<Instant>,
    short: Short,
    /// The last ones. What the newest of them is of, the engine works on. None are left when it rests.
    orders: VecDeque<Ordered>,
    /// How often something a view shows changed, of all views.
    changes: u64,
    /// Since when a picture of something that moves is waited for.
    waits: Option<Instant>,
    /// Paths a second, as the last picture that moved had them.
    speed: f32,
    /// While something moves one of so many pixels is drawn, each way.
    fewer: u32,
    /// When a view moved last.
    moved: Instant,
    colors: Option<Arc<Colors>>,
    told: Arc<Told>,
    /// The last pictures of views that it no longer draws, until whoever draws them has one that is whole.
    left: Vec<Option<Drawn>>,
    /// Whom it told that it still waits for its first picture.
    waiting: Option<Arc<ByRays>>,
}

impl Drop for RenderPen {
    fn drop(&mut self) {
        self.hear(None);
    }
}

/// What it said of itself.
#[derive(Default)]
struct Told {
    /// The last order that can't be made.
    failed: AtomicU64,
    /// Numbers of views that can't be drawn.
    not_drawn: Mutex<Vec<u64>>,
}

/// How a view is drawn without light, or the lines around things in one with it.
struct Plain {
    shown: Shown,
    wanted: Wanted,
    /// What the engine calls it.
    number: u64,
    /// The newest picture, also of what was wanted before.
    drawn: Option<Drawn>,
    failed: bool,
}

/// How the scene wants light to be softened, in a view as in a render.
fn softened(scene: &Scene) -> Quality {
    let number = |id| scene.render_setting(id).number().unwrap_or_default() as f32;
    Quality {
        clamp_indirect: number("clamp_indirect"),
        filter_glossy: number("filter_glossy"),
        ..Default::default()
    }
}

/// What the picture of a view depends on.
#[derive(Clone)]
struct Asked {
    subject: Arc<Subject>,
    view: View,
    size: [u32; 2],
    quality: Quality,
}

impl Asked {
    fn same(&self, other: &Asked) -> bool {
        Arc::ptr_eq(&self.subject, &other.subject)
            && (self.view, self.size, self.quality) == (other.view, other.size, other.quality)
    }
}

#[derive(Default)]
struct Seen {
    asked: Option<Asked>,
    /// Its grain is to be taken out.
    calm: bool,
    /// Which change it shows, by [`RenderPen::changes`], when that was, and which was the first since it is rendered.
    change: u64,
    since: Option<Instant>,
    first: u64,
    /// Its newest picture, and of which order.
    made: Option<(Made, Ordered)>,
    /// The newest order for it that came to a picture, or failed.
    came: u64,
    /// One came since that was looked at last.
    news: bool,
    /// This change can't be made.
    failed: Option<u64>,
}

#[derive(Clone, Copy, PartialEq)]
struct Ordered {
    number: u64,
    view: usize,
    /// Of [`Seen::change`].
    change: u64,
    /// With every pixel, and up to so many samples. Else it is one of something that moves.
    whole: Option<u32>,
}

impl Seen {
    fn is_of(&self, order: &Ordered) -> bool {
        self.asked.is_some() && self.change == order.change
    }

    /// There can be a picture of what is asked now, and it is not there.
    fn is_old(&self) -> bool {
        let there = self.made.as_ref().is_some_and(|(_, of)| self.is_of(of));
        self.asked.is_some() && self.failed != Some(self.change) && !there
    }

    /// How many samples of all its pixels it has of what is asked now, in these colors.
    fn samples(&self, colors: &Option<Arc<Colors>>) -> u32 {
        let Some((made, of)) = &self.made else { return 0 };
        let colored = colors.as_ref().is_some_and(|c| Arc::ptr_eq(c, &made.colors));
        // one that began with its grain keeps it, and can't get rid of it any more
        let colored = colored && (self.calm || made.calm != Some(true));
        match of.whole.filter(|_| colored && self.is_of(of)) {
            Some(all) if made.finished => all,
            Some(all) => (made.samples as u32).min(all - 1),
            None => 0,
        }
    }

    /// Nothing better comes.
    fn is_done(&self, colors: &Option<Arc<Colors>>) -> bool {
        self.asked.is_none() || self.failed == Some(self.change) || self.samples(colors) == SAMPLES
    }

    fn rests(&self) -> bool {
        self.asked.is_none() || self.since.is_none_or(|s| s.elapsed() >= RESTS)
    }

    /// Whether a picture is better than the one there is.
    fn takes(&self, made: &Made, of: &Ordered) -> bool {
        let Some((old, was)) = &self.made else { return true };
        match of.change.cmp(&was.change) {
            std::cmp::Ordering::Equal if of.whole.is_some() == was.whole.is_some() => {
                made.samples >= old.samples || !Arc::ptr_eq(&made.colors, &old.colors) || made.calm != old.calm
            }
            std::cmp::Ordering::Equal => of.whole.is_some(),
            order => order.is_gt(),
        }
    }
}

impl RenderPen {
    pub fn new(card: &Arc<Card>, desk: &Desk) -> Result<RenderPen> {
        let (loose, told) = (desk.loose(), Arc::<Told>::default());
        let tells = told.clone();
        let tell = move |heard| match (heard, loose.desk()) {
            (Heard::NotDrawn(_, number, why), desk) => {
                tells
                    .not_drawn
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(number);
                if let Some(desk) = desk {
                    desk.note(&format!("The engine could not draw a view: {why:#}"));
                }
            }
            (Heard::Did(done, load, _), Some(desk)) => desk.performance().rendered(Rendered {
                paths: done.samples,
                rays: done.samples + done.bounces + done.shadows,
                works: load.works,
                took: load.busy,
                longest: load.longest,
                waited: load.waited,
                ready: load.ready,
                slow: load.slow,
            }),
            (Heard::Waits, Some(desk)) => desk.tell(
                "Your graphics card gets ready for this picture. The first time that takes up to half a minute",
                false,
            ),
            (Heard::NoRoomToCalm(why), Some(desk)) => {
                desk.tell(
                    &format!("A rendered view keeps its grain while it moves: {why:#}"),
                    false,
                );
            }
            (Heard::Failed(order, why), desk) => {
                tells.failed.store(order, Ordering::Release);
                if let Some(desk) = desk {
                    desk.tell(&format!("The rendered view could not be made: {why:#}"), true);
                }
            }
            _ => {}
        };
        let renderer = Renderer::start(Limits::default(), tell)?;
        let mut pen = RenderPen {
            views: vec![],
            plain: vec![],
            card: card.clone(),
            quiet: Instant::now(),
            _on_card: renderer.use_card(card),
            renderer,
            share: desk.card_memory().share(),
            asked: None,
            short: Short::default(),
            orders: VecDeque::new(),
            changes: 0,
            waits: None,
            speed: 0.0,
            fewer: FEWEST,
            moved: Instant::now(),
            colors: None,
            told,
            left: vec![],
            waiting: None,
        };
        pen.says();
        Ok(pen)
    }

    /// Asks for what these views show, and takes what is there.
    /// `quiet`: since when the window has shown nothing new.
    pub fn draw(&mut self, views: &[(Shown, [u32; 2])], quiet: Instant) {
        if quiet > self.quiet {
            self.quiet = quiet;
            self.renderer.stir();
        }
        self.renderer.paints(
            views
                .iter()
                .any(|(shown, _)| shown.rendering.as_ref().is_some_and(|r| r.paints)),
        );
        self.plainly(views);
        self.views.resize_with(views.len(), Seen::default);
        self.colors = None;
        let mut moves = false;
        for (seen, (shown, size)) in self.views.iter_mut().zip(views) {
            let Some((rendering, colors)) = shown.rendering.as_ref().and_then(|r| Some((r, r.colors.as_ref()?))) else {
                *seen = Seen::default();
                continue;
            };
            self.colors = Some(colors.clone());
            seen.calm = rendering.denoise;
            let asked = Asked {
                subject: rendering.subject.clone(),
                view: shown.view(),
                size: *size,
                quality: rendering.quality,
            };
            if !seen.asked.as_ref().is_some_and(|a| a.same(&asked)) {
                self.changes += 1;
                if seen.asked.is_none() {
                    seen.first = self.changes;
                }
                (seen.asked, seen.change, seen.since) = (Some(asked), self.changes, Some(Instant::now()));
                moves = true;
            }
        }
        if let Some(colors) = &self.colors {
            self.renderer.colors(colors.clone());
        }
        self.says();
        self.takes_failed();
        self.takes_newest();
        for (seen, (shown, _)) in self.views.iter_mut().zip(views) {
            let Some(rendering) = shown.rendering.as_ref().filter(|r| r.colors.is_some()) else {
                continue;
            };
            // while something moves, each is old at once
            if std::mem::take(&mut seen.news) || !seen.is_old() {
                rendering.lag.came();
            }
            if seen.is_old() {
                rendering.lag.waits(Some(&self.card));
            }
        }
        if moves {
            if self.moved.elapsed() > ASLEEP {
                self.fewer = FEWEST;
            }
            self.moved = Instant::now();
        }
        self.asks(moves);
        self.listen(views);
    }

    /// Has the plain views drawn, and the lines in the others.
    fn plainly(&mut self, views: &[(Shown, [u32; 2])]) {
        for i in views.len()..self.plain.len() {
            self.renderer.view(i, None);
        }
        self.plain.resize_with(views.len(), || None);
        self.left.resize_with(views.len(), || None);
        let not_drawn = std::mem::take(&mut *self.told.not_drawn.lock().unwrap_or_else(PoisonError::into_inner));
        let began = Instant::now();
        let mut new = vec![];
        for (i, (held, (shown, size))) in self.plain.iter_mut().zip(views).enumerate() {
            let Some(rendering) = &shown.rendering else {
                if let Some(old) = held.take() {
                    self.left[i] = old.drawn;
                    self.renderer.view(i, None);
                }
                continue;
            };
            self.left[i] = None;
            // the engine can be a step behind, and draws the colors of what it has
            let shown = Shown {
                parts: rendering.parts.clone(),
                ..shown.clone()
            };
            let failed = self.views.get(i).is_some_and(|s| s.failed == Some(s.change));
            let lit = rendering.colors.is_some() && !failed;
            let (subject, calm) = (&rendering.subject, rendering.denoise);
            let same = |p: &Plain| {
                let of = &p.wanted;
                p.shown.same(&shown)
                    && Arc::ptr_eq(&of.plainly.subject, subject)
                    && (of.size, of.lit, of.calm) == (*size, lit, calm)
            };
            if !held.as_ref().is_some_and(same) {
                let mut looks = shown.looks(subject);
                let drawn = held.take().and_then(|old| {
                    let tints = old.wanted.plainly.looks.tints;
                    if tints == looks.tints {
                        looks.tints = tints;
                    }
                    old.drawn
                });
                let wanted = Wanted {
                    plainly: Plainly {
                        subject: subject.clone(),
                        view: shown.view(),
                        looks,
                    },
                    size: *size,
                    lit,
                    calm,
                };
                let number = self.renderer.view(i, Some(wanted.clone()));
                if drawn.as_ref().is_some_and(|d| d.took < WAITS) && !lit {
                    new.push((i, number));
                }
                *held = Some(Plain {
                    shown,
                    wanted,
                    number,
                    drawn,
                    failed: false,
                });
            }
        }
        for (i, number) in new {
            self.renderer.wait(i, number, WAITS.saturating_sub(began.elapsed()));
        }
        for (i, held) in self.plain.iter_mut().enumerate() {
            let Some(held) = held else { continue };
            held.drawn = self.renderer.drawn(i).or(held.drawn.take());
            if not_drawn.contains(&held.number) {
                (held.failed, held.drawn) = (true, None);
                held.shown.parts.plain.by_rays.refused.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Says whether this window has a picture of the engine yet.
    fn listen(&mut self, views: &[(Shown, [u32; 2])]) {
        let Some((shown, _)) = views.first() else {
            return self.hear(None);
        };
        let all = shown.parts.plain.by_rays.clone();
        let has = (0..views.len()).any(|i| self.picture(i).is_some());
        if has {
            all.shown.store(true, Ordering::Relaxed);
        }
        self.hear((!has).then_some(all));
    }

    fn hear(&mut self, waits_for: Option<Arc<ByRays>>) {
        let same = match (&self.waiting, &waits_for) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if same {
            return;
        }
        if let Some(new) = &waits_for {
            new.waiting.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(old) = std::mem::replace(&mut self.waiting, waits_for) {
            old.waiting.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Gives the engine what is wanted most, unless it works on that.
    fn asks(&mut self, moves: bool) {
        let last = self.orders.back().copied();
        let current = last.filter(|o| self.views.get(o.view).is_some_and(|s| s.is_of(o)));
        // Whoever shows something old comes first, and of those the one that waited longest: several that move together would show one alone.
        let old = self.views.iter().enumerate().filter(|(_, s)| s.is_old());
        if let Some((i, _)) = old.min_by_key(|(_, s)| s.came) {
            let comes = current.is_some_and(|o| self.views[o.view].is_old() && (o.view == i || !moves));
            if !comes {
                self.order(i, None);
            }
            return;
        }
        if current.is_some() && !self.views.iter().all(Seen::rests) {
            return; // the next move comes at once
        }
        let goes_on = |o: &Ordered| {
            let seen = &self.views[o.view];
            let there = |all| seen.failed == Some(o.change) || seen.samples(&self.colors) >= all;
            o.whole.is_some_and(|all| !there(all))
        };
        if current.as_ref().is_some_and(goes_on) {
            return;
        }
        let undone = self.views.iter().enumerate().filter(|(_, s)| !s.is_done(&self.colors));
        let undone: Vec<_> = undone.map(|(i, s)| (s.samples(&self.colors), i)).collect();
        if let Some((has, i)) = undone.iter().min() {
            let turn = TURNS.into_iter().find(|t| t > has).unwrap_or(SAMPLES);
            self.order(*i, Some(if undone.len() > 1 { turn } else { SAMPLES }));
        } else if last.is_some() && current.is_none() {
            // what it works on is not wanted any more
            self.renderer.rest();
            self.orders.clear();
            self.waits = None;
        }
    }

    fn order(&mut self, i: usize, whole: Option<u32>) {
        let seen = &self.views[i];
        let Some(asked) = &seen.asked else { return };
        if whole.is_none() && self.waits.get_or_insert_with(Instant::now).elapsed() > STUCK {
            self.fewer = FEWEST;
        }
        let fewer = if whole.is_some() { 1 } else { self.fewer };
        let number = self.renderer.render_in(
            i,
            Order {
                subject: asked.subject.clone(),
                view: asked.view,
                size: asked.size.map(|s| s.div_ceil(fewer)),
                quality: Quality {
                    samples: whole.unwrap_or(SAMPLES),
                    ..asked.quality
                },
                follows: match whole {
                    Some(_) => Follows::Resting,
                    None => Follows::Moving,
                },
            },
        );
        self.orders.push_back(Ordered {
            number,
            view: i,
            change: seen.change,
            whole,
        });
        if self.orders.len() > 64 {
            self.orders.pop_front();
        }
    }

    /// What it has of the card's memory. It can't do without any of it, and before it has some it doesn't share with who can.
    fn says(&mut self) {
        let taken = self.renderer.memory();
        if self.asked.is_none_or(|asked| asked.elapsed() > ASKS) {
            self.asked = Some(Instant::now());
            let (room, short) = self.share.room(self.card.memory_free());
            self.renderer.room(room);
            self.short = short;
        }
        let needs = taken.max(1);
        self.share.say(CardUse {
            taken,
            most: needs,
            needs,
            coarse: self.renderer.coarse(),
            short: self.short,
            ..Default::default()
        });
    }

    fn takes_failed(&mut self) {
        let number = self.told.failed.swap(0, Ordering::AcqRel);
        let Some(of) = self.orders.iter().find(|o| o.number == number) else {
            return;
        };
        let Some(seen) = self.views.get_mut(of.view).filter(|s| of.change >= s.first) else {
            return;
        };
        (seen.failed, seen.came) = (Some(of.change), number);
        // the plain drawing is better than one that no longer follows
        seen.made.take_if(|(_, was)| was.change != of.change);
        self.waits = None;
    }

    fn takes_newest(&mut self) {
        for i in 0..self.views.len() {
            self.takes_newest_in(i);
        }
    }

    fn takes_newest_in(&mut self, i: usize) {
        let Some(made) = self.renderer.newest_in(i) else { return };
        let Some(of) = self.orders.iter().find(|o| o.number == made.order).copied() else {
            // it is an old one, but the lines around things may be others
            if let Some((old, _)) = self.views[i].made.as_mut().filter(|(old, _)| old.order == made.order) {
                *old = made;
            }
            return;
        };
        let mine = |s: &&mut Seen| s.asked.is_some() && of.change >= s.first;
        let Some(seen) = self.views.get_mut(of.view).filter(mine) else {
            return;
        };
        let is_first = of.number > seen.came;
        seen.came = seen.came.max(of.number);
        if is_first {
            seen.news = true;
        }
        if is_first && of.whole.is_none() && made.took > 0.0 {
            self.waits = None;
            let pixels = made.size.iter().map(|s| *s as f32).product::<f32>();
            self.speed = made.samples * pixels / made.took;
            let all = seen.asked.as_ref().map_or([0; 2], |a| a.size);
            let all = all.iter().map(|s| *s as f32).product::<f32>();
            let need = |time: f32| {
                (all / (self.speed * time).max(1.0))
                    .sqrt()
                    .ceil()
                    .clamp(1.0, FEWEST as f32) as u32
            };
            let [most, least] = MOVING.map(need);
            self.fewer = self.fewer.clamp(least, most.max(least));
        }
        if seen.takes(&made, &of) {
            seen.made = Some((made, of));
        }
    }

    /// The newest picture of a view. It may be of a moment before, or of another size. None: the engine can't draw it, or not yet.
    pub fn picture(&self, view: usize) -> Option<&Image> {
        let plain = self.plain.get(view)?.as_ref()?;
        let made = self.views.get(view).and_then(|s| s.made.as_ref());
        let drawn = plain.drawn.as_ref().map(|d| &*d.image);
        made.map(|(made, _)| &*made.image).or(drawn)
    }

    /// The last picture of a view that it no longer draws.
    pub fn left(&self, view: usize) -> Option<&Image> {
        Some(&*self.left.get(view)?.as_ref()?.image)
    }

    /// The other drawing has a whole picture of this view.
    pub fn is_followed(&mut self, view: usize) {
        if let Some(left) = self.left.get_mut(view) {
            *left = None;
        }
    }

    /// Whether that picture is of what the view shows now, with all its pixels.
    pub fn is_rough(&self, view: usize) -> bool {
        let Some(Some(plain)) = self.plain.get(view) else {
            return false;
        };
        let drawn = plain
            .drawn
            .as_ref()
            .is_some_and(|d| d.number == plain.number && d.image.size() == plain.wanted.size);
        !drawn && !plain.failed && self.views.get(view).is_none_or(|s| s.made.is_none())
    }

    /// When to draw again, for what is on its way.
    pub fn again(&self) -> Option<Duration> {
        let rough = (0..self.plain.len()).any(|i| self.is_rough(i)).then_some(LOOKS_NOW);
        let steps = |p: &Plain| !p.wanted.lit && !p.failed && !p.drawn.as_ref().is_some_and(|d| d.finished);
        let smooth = self.plain.iter().flatten().any(steps);
        let smooth = smooth.then(|| RESTS.saturating_sub(self.quiet.elapsed()).max(LOOKS));
        let young = self.views.iter().filter_map(|s| s.since).any(|s| s.elapsed() < ASLEEP);
        let waits = self.views.iter().any(|s| !s.is_done(&self.colors));
        let light = waits.then_some(if young { LOOKS } else { LOOKS_LATER });
        [rough, smooth, light].into_iter().flatten().min()
    }
}

/// What the engine is given, as far as it is worked out.
#[derive(Default)]
pub(crate) struct Prepared {
    subjects: Worked<(Parts, Subjects)>,
    /// The version of the scene and the moment for which the nodes of its materials are worked out, and the masks that are shown alone.
    looks: Option<(u64, Time, Vec<Name>)>,
    colors: Worked<Option<Arc<Colors>>>,
    /// For what is shown alone: as it is.
    flat: Worked<Option<Arc<Colors>>>,
    /// Of a view that shows no shapes.
    nothing: Arc<Subject>,
    /// Of each view, how long its rendered picture is on its way.
    lags: Vec<Arc<Lag>>,
    /// Nodes say something of how its materials, its sky or its smoke look.
    fed: bool,
}

impl Inside {
    /// What each view leaves out.
    pub(crate) fn leave_out(&self) -> Vec<Arc<HashSet<Name>>> {
        let views = self.look.views.iter().enumerate().filter(|(_, v)| v.shows.shapes);
        let mut all: Vec<Arc<HashSet<Name>>> = vec![];
        for hidden in views.map(|(i, _)| self.leaves_out(i)) {
            if !all.iter().any(|h| Arc::ptr_eq(h, hidden)) {
                all.push(hidden.clone());
            }
        }
        all
    }

    /// What a view that is rendered tells of surfaces.
    fn tells(&self, only: Option<Only>) -> Tells {
        match only {
            Some(Only::Channel(channel)) => Tells::Channel(channel),
            Some(Only::Mask) => shown_mask(&self.now).map_or(Tells::Lit, Tells::Mask),
            None => Tells::Lit,
        }
    }

    /// Has it worked out what the engine needs for the views that are rendered.
    pub(crate) fn render(&mut self) {
        let mut views: Vec<Left> = vec![];
        for (i, look) in self.look.views.iter().enumerate() {
            let (hidden, tells) = (self.leaves_out(i), self.tells(look.only));
            // by where it lies, as `Subjects::get` finds it
            let is_there = views.iter().any(|(h, t)| Arc::ptr_eq(h, hidden) && *t == tells);
            if look.shading == Shading::Rendered && look.shows.shapes && !is_there {
                views.push((hidden.clone(), tells));
            }
        }
        if views.is_empty() {
            if self.rendering.looks.is_some() {
                let (scene, time) = (&self.now.scene, self.wanted.time);
                let engine = self.desk.engine();
                engine.want(WHO, self.now.version, scene, time, Urgency::View, |_| vec![]);
                self.desk.used(std::mem::take(&mut self.rendering)); // it can be large
            }
            return;
        }
        self.rendering.lags.resize_with(self.look.views.len(), Arc::default);
        for (lag, view) in self.rendering.lags.iter().zip(&self.look.views) {
            if view.shading != Shading::Rendered {
                lag.came();
            }
        }
        let (parts, scene) = (self.parts.get(), self.now.scene.clone());
        let all: Vec<_> = views.iter().map(|(h, t)| (Arc::as_ptr(h).addr(), t.clone())).collect();
        let masks = views.iter().filter_map(|(_, tells)| match tells {
            Tells::Mask(mask) => Some(mask.clone()),
            _ => None,
        });
        let masks: Vec<Name> = masks.collect();
        let alone = masks.clone();
        // How materials look is asked of nodes only where a view shows it.
        let (engine, number, time) = (self.desk.engine().clone(), self.now.version, self.wanted.time);
        let covered = |id: &Name| scene.nodes().get(id).is_some_and(|node| has_pictures(&scene, node));
        let looks = Some((number, time, masks.clone()));
        let fed = match self.rendering.looks == looks {
            true => self.rendering.fed,
            false => {
                scene.has_paint()
                    || skies(&scene).chain(smokes(&scene)).chain(fogs(&scene)).next().is_some()
                    || scene.nodes_typed(LIGHT).any(covered)
                    || scene.materials().iter().any(|(_, m)| m.feeds().next().is_some())
                    || scene.output_shaders().next().is_some()
            }
        };
        if fed && self.rendering.looks != looks {
            engine.want(WHO, number, &scene, time, Urgency::View, move |scene| {
                let masks = masks.iter().map(|node| Want {
                    node: node.clone(),
                    facts: false,
                });
                Parts::default().looks(scene, time).into_iter().chain(masks).collect()
            });
        }
        self.rendering.looks = looks;
        self.rendering.fed = fed;
        let news = if fed { engine.number() } else { 0 };
        let of = version_of((self.parts.version, Arc::as_ptr(&parts).addr(), all, news));
        let version = (self.now.version, of, 0);
        let views_alone = views.iter().any(|(_, tells)| *tells != Tells::Lit);
        let (grade, desk) = (scene.grade(), self.desk.clone());
        let none = Surfaces::default(); // light follows what is exact
        self.rendering
            .subjects
            .keep_up(&self.desk, "Rendered view", version, move |before, job| {
                let (_, old) = before;
                let results = engine.results(WHO);
                // A view that just began to show a mask alone: the results are done, but for what was wanted before.
                let lacks = |mask: &Name| {
                    let want = Want {
                        node: mask.clone(),
                        facts: false,
                    };
                    results.scene.nodes().get(mask).is_some() && !results.all.contains_key(&want)
                };
                if fed && (!results.done || alone.iter().any(lacks)) {
                    return Ok(before.clone()); // they come, and until then the last ones are better than none
                }
                // while a hand drags, they are often a step behind: with the newest scene its paint would miss what was just wired
                let scene = if fed { &results.scene } else { &scene };
                let next = old.next(&parts, scene, &results, &views, &none, &engine.bench(job))?;
                for wrong in next.wrong.iter().filter(|w| !old.wrong.contains(w)) {
                    desk.tell(wrong, true);
                }
                Ok((parts.as_ref().clone(), next))
            });
        if views_alone {
            self.rendering.flat.keep_up(&self.desk, "Colors", (0, 0, 2), |_, _| {
                let colors = Colors::new(&Grade::default(), Output::Srgb, Check::None, None);
                Ok(Some(Arc::new(colors)))
            });
        }
        let version = (self.now.version, 0, 1);
        self.rendering
            .colors
            .keep_up(&self.desk, "Colors", version, move |old, _| {
                let same = old.as_ref().filter(|c| *c.grade() == grade).cloned();
                Ok(Some(same.unwrap_or_else(|| {
                    Arc::new(Colors::new(&grade, Output::Srgb, Check::None, old.as_deref()))
                })))
            });
    }

    /// What to say of a rendered picture that lets one wait: until it is there the view shows something else. Nothing when it is there, or
    /// comes soon.
    pub(crate) fn rendered_late(&self, ui: &mut Ui, view: usize) -> Vec<String> {
        const SOON: Duration = Duration::from_millis(500);
        let Some(late) = self.rendering.lags.get(view).and_then(|lag| lag.now()) else {
            return vec![];
        };
        let long = late.since.elapsed();
        ui.again(SOON.saturating_sub(long).as_secs_f64().max(0.1));
        let seconds = long.as_secs();
        let what = match self.look.tool {
            Some(PAINT) => "Paint",
            _ => "Rendered",
        };
        match late.programs {
            _ if long < SOON => vec![],
            Some([made, of]) => vec![
                format!("{what} gets ready: {made} of {of}, {seconds} s"),
                match what {
                    "Paint" => "Your strokes are kept and show when it is ready".into(),
                    _ => "The graphics card is set up for it. Next time it is quicker".into(),
                },
            ],
            None => vec![format!("The rendered picture is on its way, {seconds} s")],
        }
    }

    /// What the engine draws a view from, if that is there. `parts`: see [`Inside::drawn_in`].
    pub(crate) fn rendering(&self, view: usize, hidden: &Arc<HashSet<Name>>, parts: &Parts) -> Option<Rendering> {
        let look = &self.look.views[view];
        let paints = self.look.tool == Some(PAINT) || self.now.scene.has_paint();
        let plain = |subject: &Arc<Subject>| Rendering {
            subject: subject.clone(),
            parts: parts.clone(),
            colors: None,
            denoise: false,
            paints,
            quality: Quality::default(),
            lag: Arc::default(),
        };
        if !look.shows.shapes {
            return Some(plain(&self.rendering.nothing));
        }
        let lag = self
            .rendering
            .lags
            .get(view)
            .filter(|_| look.shading == Shading::Rendered);
        let tells = self.tells(look.only);
        let graded = match tells {
            Tells::Lit => &self.rendering.colors,
            _ => &self.rendering.flat,
        };
        let (made, colors) = (self.rendering.subjects.get(), graded.get());
        // what is shown alone has no grain
        let denoise = look.denoise && tells == Tells::Lit;
        if let (true, Some(subject), Some(colors)) = (
            look.shading == Shading::Rendered,
            made.1.get(&(hidden.clone(), tells)),
            &*colors,
        ) {
            return Some(Rendering {
                subject: subject.clone(),
                parts: made.0.clone(),
                colors: Some(colors.clone()),
                denoise,
                paints,
                quality: softened(&self.now.scene),
                lag: lag.cloned().unwrap_or_default(),
            });
        }
        if let Some(lag) = lag {
            let subjects = &self.rendering.subjects;
            // it failed, for example because the scene is too large, and that is said
            let colored = colors.is_some() && graded.is_done(graded.version);
            let is_over = colored
                && subjects.is_done(subjects.version)
                && (!self.rendering.fed || self.desk.engine().results(WHO).done);
            if is_over {
                lag.came();
            } else {
                lag.waits(None);
            }
        }
        let left = (hidden.clone(), Tells::Plain);
        let before = || {
            let before = parts.before.as_ref()?;
            Some(Rendering {
                parts: Parts::clone(before),
                ..plain(before.plain.get(&left)?)
            })
        };
        parts.plain.get(&left).map(plain).or_else(before)
    }
}
