// SPDX-License-Identifier: GPL-3.0-or-later
//! Has the picture engine make what the 3D views show. One engine does them one after the other: first each view that shows something old,
//! with as many pixels as it gets done in time, then all that rest, in turns. What it is given is worked out in jobs.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_color::{Check, Colors, Output};
use orrastra_core::{CardShare, CardUse, Desk, Rendered, Shading, Urgency};
use orrastra_gpu::{Card, Image};
use orrastra_nodes::Time;
use orrastra_render::{Follows, Heard, Limits, OnCard, Order, Quality, Renderer, Shown as Made, Subject, View};
use orrastra_scene::Name;
use orrastra_view::{Parts, Rendering, Shown, Subjects};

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
/// With no view that needs it, it lets go of the card's memory after so long. It can't while its programs are made, so then it is asked
/// again this often.
const KEEPS: Duration = Duration::from_secs(10);
const ASKS: Duration = Duration::from_secs(1);

/// Has the views made that are rendered. Lives on the thread that draws.
pub struct RenderPen {
    // in the order they have to go
    views: Vec<Seen>,
    _on_card: OnCard,
    renderer: Renderer,
    share: CardShare,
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
    /// When one was last there that needs it.
    needed: Instant,
    colors: Option<Arc<Colors>>,
    told: Arc<Told>,
}

/// What it said of itself.
#[derive(Default)]
struct Told {
    /// Its programs are made, or can't be.
    ready: AtomicBool,
    /// The last order that can't be made.
    failed: AtomicU64,
}

/// What the picture of a view depends on.
#[derive(Clone)]
struct Asked {
    subject: Arc<Subject>,
    view: View,
    size: [u32; 2],
}

impl Asked {
    fn same(&self, other: &Asked) -> bool {
        Arc::ptr_eq(&self.subject, &other.subject) && (self.view, self.size) == (other.view, other.size)
    }
}

#[derive(Default)]
struct Seen {
    asked: Option<Asked>,
    /// Which change it shows, by [`RenderPen::changes`], when that was, and which was the first since it is rendered.
    change: u64,
    since: Option<Instant>,
    first: u64,
    /// Its newest picture, and of which order.
    made: Option<(Made, Ordered)>,
    /// The newest order for it that came to a picture, or failed.
    came: u64,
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
                made.samples >= old.samples || !Arc::ptr_eq(&made.colors, &old.colors)
            }
            std::cmp::Ordering::Equal => of.whole.is_some(),
            order => order.is_gt(),
        }
    }
}

impl RenderPen {
    pub fn new(card: &Arc<Card>, desk: &Desk) -> Result<RenderPen> {
        desk.note("The picture engine gets ready");
        let (loose, told) = (desk.loose(), Arc::<Told>::default());
        let tells = told.clone();
        let tell = move |heard| match (heard, loose.desk()) {
            (Heard::Ready(_), _) => tells.ready.store(true, Ordering::Release),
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
            (Heard::Failed(order, why), desk) => {
                tells.failed.store(order, Ordering::Release);
                tells.ready.store(true, Ordering::Release);
                if let Some(desk) = desk {
                    desk.tell(&format!("The rendered view could not be made: {why:#}"), true);
                }
            }
            _ => {}
        };
        let renderer = Renderer::start(Limits::default(), tell)?;
        let pen = RenderPen {
            views: vec![],
            _on_card: renderer.use_card(card),
            renderer,
            share: desk.card_memory().share(),
            orders: VecDeque::new(),
            changes: 0,
            waits: None,
            speed: 0.0,
            fewer: FEWEST,
            moved: Instant::now(),
            needed: Instant::now(),
            colors: None,
            told,
        };
        pen.says();
        Ok(pen)
    }

    /// Asks for what these views show, and takes what is there.
    pub fn draw(&mut self, views: &[(Shown, [u32; 2])]) {
        self.views.resize_with(views.len(), Seen::default);
        self.colors = None;
        let mut moves = false;
        for (seen, (shown, size)) in self.views.iter_mut().zip(views) {
            let Some(rendering) = &shown.rendering else {
                *seen = Seen::default();
                continue;
            };
            self.colors = Some(rendering.colors.clone());
            let asked = Asked {
                subject: rendering.subject.clone(),
                view: shown.eye.view(),
                size: *size,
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
            self.needed = Instant::now();
            self.renderer.colors(colors.clone());
        }
        self.says();
        self.takes_failed();
        self.takes_newest();
        if moves {
            if self.moved.elapsed() > ASLEEP {
                self.fewer = FEWEST;
            }
            self.moved = Instant::now();
        }
        self.asks(moves);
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
        let number = self.renderer.render(Order {
            subject: asked.subject.clone(),
            view: asked.view,
            size: asked.size.map(|s| s.div_ceil(fewer)),
            quality: Quality {
                samples: whole.unwrap_or(SAMPLES),
                ..Default::default()
            },
            follows: match whole {
                Some(_) => Follows::Resting,
                None => Follows::Moving,
            },
        });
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
    fn says(&self) {
        let taken = self.renderer.memory();
        self.share.say(CardUse {
            taken,
            most: taken,
            needs: taken.max(1),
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
        let Some(made) = self.renderer.newest() else { return };
        let Some(of) = self.orders.iter().find(|o| o.number == made.order).copied() else {
            return;
        };
        let mine = |s: &&mut Seen| s.asked.is_some() && of.change >= s.first;
        let Some(seen) = self.views.get_mut(of.view).filter(mine) else {
            return;
        };
        let is_first = of.number > seen.came;
        seen.came = seen.came.max(of.number);
        if is_first && of.whole.is_none() && made.took > 0.0 {
            self.waits = None;
            let pixels = made.image.size().iter().map(|s| *s as f32).product::<f32>();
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

    /// The newest picture of a view. It may be of a moment before.
    pub fn picture(&self, view: usize) -> Option<&Image> {
        let (made, _) = self.views.get(view)?.made.as_ref()?;
        Some(&made.image)
    }

    /// When to draw again, for what is on its way.
    pub fn again(&self) -> Option<Duration> {
        if self.views.iter().all(|s| s.asked.is_none()) {
            let ready = self.told.ready.load(Ordering::Acquire);
            let left = KEEPS.saturating_sub(self.needed.elapsed());
            return Some(if ready { left } else { left.max(ASKS) });
        }
        let young = self.views.iter().filter_map(|s| s.since).any(|s| s.elapsed() < ASLEEP);
        let waits = self.views.iter().any(|s| !s.is_done(&self.colors));
        waits.then_some(if young { LOOKS } else { LOOKS_LATER })
    }

    /// Nothing has needed it for a while. It can't stop while its programs are made.
    pub fn is_over(&self) -> bool {
        self.needed.elapsed() >= KEEPS && self.told.ready.load(Ordering::Acquire)
    }
}

/// What the engine is given, as far as it is worked out.
#[derive(Default)]
pub(crate) struct Prepared {
    subjects: Worked<Subjects>,
    /// The version of the scene and the moment for which the nodes of its materials are worked out.
    looks: Option<(u64, Time)>,
    colors: Worked<Option<Arc<Colors>>>,
}

impl Inside {
    /// What each view leaves out that is rendered.
    fn renders(&self) -> Vec<Arc<HashSet<Name>>> {
        let views = self.look.views.iter().enumerate();
        let views = views.filter(|(_, v)| v.shading == Shading::Rendered && v.shows.shapes);
        let mut all: Vec<Arc<HashSet<Name>>> = vec![];
        for hidden in views.map(|(i, _)| self.leaves_out(i)) {
            if !all.iter().any(|h| Arc::ptr_eq(h, hidden)) {
                all.push(hidden.clone());
            }
        }
        all
    }

    /// Has it worked out what the engine needs for the views that are rendered.
    pub(crate) fn render(&mut self) {
        let views = self.renders();
        if views.is_empty() {
            if self.rendering.looks.is_some() {
                let (scene, time) = (&self.now.scene, self.wanted.time);
                let engine = self.desk.engine();
                engine.want(WHO, self.now.version, scene, time, Urgency::View, |_| vec![]);
                self.desk.used(std::mem::take(&mut self.rendering)); // it can be large
            }
            return;
        }
        let (parts, scene) = (self.parts.get(), self.now.scene.clone());
        let hidden: Vec<_> = views.iter().map(|h| Arc::as_ptr(h).addr()).collect();
        // How materials look is asked of nodes only where a view shows it.
        let (engine, number, time) = (self.desk.engine().clone(), self.now.version, self.wanted.time);
        let fed = scene.has_paint() || scene.materials().iter().any(|(_, m)| m.feeds().next().is_some());
        if fed && self.rendering.looks != Some((number, time)) {
            engine.want(WHO, number, &scene, time, Urgency::View, move |scene| {
                Parts::default().looks(scene, time)
            });
        }
        self.rendering.looks = Some((number, time));
        let news = if fed { engine.number() } else { 0 };
        let of = version_of((self.parts.version, Arc::as_ptr(&parts).addr(), hidden, news));
        let version = (self.now.version, of, 0);
        let (grade, desk) = (scene.grade(), self.desk.clone());
        self.rendering
            .subjects
            .keep_up(&self.desk, "Rendered view", version, move |old, job| {
                let results = engine.results(WHO);
                if fed && !results.done {
                    return Ok(old.clone()); // they come, and until then the last ones are better than none
                }
                let next = old.next(&parts, &scene, &results, &views, &engine.bench(job))?;
                for wrong in next.wrong.iter().filter(|w| !old.wrong.contains(w)) {
                    desk.tell(wrong, true);
                }
                Ok(next)
            });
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

    /// What the engine draws a view from, if that is rendered and it is there.
    pub(crate) fn rendering(&self, view: usize, hidden: &Arc<HashSet<Name>>) -> Option<Rendering> {
        let look = &self.look.views[view];
        if look.shading != Shading::Rendered || !look.shows.shapes {
            return None;
        }
        Some(Rendering {
            subject: self.rendering.subjects.get().get(hidden)?.clone(),
            colors: Option::clone(&self.rendering.colors.get())?,
        })
    }
}
