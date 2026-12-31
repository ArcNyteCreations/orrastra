// SPDX-License-Identifier: GPL-3.0-or-later
//! Has the picture engine make what the 3D views show. One engine does them one after the other: first a view that moves, with as many
//! pixels as it gets done in time, then each that rests. What it is given is worked out in jobs.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_color::{Check, Colors, Output};
use orrastra_core::{CardShare, CardUse, Desk, Rendered, Shading};
use orrastra_gpu::{Card, Image};
use orrastra_render::{Follows, Heard, Limits, OnCard, Order, Quality, Renderer, Shown as Made, Subject, View};
use orrastra_scene::Name;
use orrastra_view::{Rendering, Shown, Subjects};

use crate::view_pen::RESTS;
use crate::{Inside, Worked, version_of};

/// Samples of each pixel, for a view at rest.
const SAMPLES: u32 = 1024;
/// What one picture of a view that moves may take, in seconds: it gets fewer pixels when it takes longer than the last, and more when
/// all of them would be done before the first.
const MOVING: [f32; 2] = [0.012, 0.022];
/// Of so many pixels each way only one is drawn, at most. So it is for the first picture after a rest: the card has fallen asleep.
const FEWEST: u32 = 8;
const ASLEEP: Duration = Duration::from_secs(2);
/// A picture that gets cleaner is looked at so often, and once it is a few seconds old, so often.
const LOOKS: Duration = Duration::from_millis(16);
const LOOKS_LATER: Duration = Duration::from_millis(100);
/// With no view that needs it, it lets go of the card's memory after so long.
const KEEPS: Duration = Duration::from_secs(10);

/// Has the views made that are rendered. Lives on the thread that draws.
pub struct RenderPen {
    // in the order they have to go
    views: Vec<Seen>,
    _on_card: OnCard,
    renderer: Renderer,
    share: CardShare,
    orders: VecDeque<Ordered>,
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
    ready: AtomicBool,
    /// The last order can't be made.
    failed: AtomicBool,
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
    /// How often that changed, and when it did last.
    changes: u64,
    since: Option<Instant>,
    /// Its newest picture, and of which order.
    made: Option<(Made, Ordered)>,
    /// The last order for it.
    ordered: u64,
}

#[derive(Clone, Copy, PartialEq)]
struct Ordered {
    number: u64,
    view: usize,
    /// Of [`Seen::changes`].
    change: u64,
    whole: bool,
}

impl Seen {
    /// It has all samples of what is asked now, and these colors.
    fn is_done(&self, colors: &Option<Arc<Colors>>) -> bool {
        let done = |(made, of): &(Made, Ordered)| {
            let colored = colors.as_ref().is_some_and(|c| Arc::ptr_eq(c, &made.colors));
            of.whole && of.change == self.changes && made.finished && colored
        };
        self.asked.is_none() || self.made.as_ref().is_some_and(done)
    }

    fn rests(&self) -> bool {
        self.since.is_none_or(|s| s.elapsed() >= RESTS)
    }

    /// Whether a picture is better than the one there is.
    fn takes(&self, made: &Made, of: &Ordered) -> bool {
        let Some((old, was)) = &self.made else { return true };
        match of.change.cmp(&was.change) {
            std::cmp::Ordering::Equal if of.whole == was.whole => {
                made.samples >= old.samples || !Arc::ptr_eq(&made.colors, &old.colors)
            }
            std::cmp::Ordering::Equal => of.whole,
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
            (Heard::Failed(why), desk) => {
                tells.failed.store(true, Ordering::Release);
                if let Some(desk) = desk {
                    desk.tell(&format!("The rendered view could not be made: {why:#}"), true);
                }
            }
            _ => {}
        };
        let renderer = Renderer::start(Limits::default(), tell)?;
        Ok(RenderPen {
            views: vec![],
            _on_card: renderer.use_card(card),
            renderer,
            share: desk.card_memory().share(),
            orders: VecDeque::new(),
            speed: 0.0,
            fewer: FEWEST,
            moved: Instant::now(),
            needed: Instant::now(),
            colors: None,
            told,
        })
    }

    /// Asks for what these views show, and takes what is there.
    pub fn draw(&mut self, views: &[(Shown, [u32; 2])]) {
        self.views.resize_with(views.len(), Seen::default);
        self.colors = None;
        let mut moves = vec![];
        for (i, (seen, (shown, size))) in self.views.iter_mut().zip(views).enumerate() {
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
                (seen.asked, seen.since) = (Some(asked), Some(Instant::now()));
                seen.changes += 1;
                moves.push(i);
            }
        }
        if let Some(colors) = &self.colors {
            self.needed = Instant::now();
            self.renderer.colors(colors.clone());
        }
        self.takes_newest();
        if self.told.failed.load(Ordering::Acquire) {
            // the plain drawing is better than one that no longer follows
            self.views.iter_mut().for_each(|s| s.made = None);
        }
        if !moves.is_empty() {
            if self.moved.elapsed() > ASLEEP {
                self.fewer = FEWEST;
            }
            self.moved = Instant::now();
        }
        // the one that waited longest, or several that move together would show one alone
        let next = moves.into_iter().min_by_key(|i| self.views[*i].ordered);
        if let Some(i) = next {
            return self.order(i, false);
        }
        let last = self.orders.back().copied();
        let goes_on = last.filter(|o| {
            let seen = self.views.get(o.view);
            seen.is_some_and(|s| s.changes == o.change && s.asked.is_some() && !(o.whole && s.is_done(&self.colors)))
        });
        match goes_on {
            Some(o) if o.whole => {}
            Some(o) if !self.views[o.view].rests() => {}
            Some(o) => self.order(o.view, true),
            None => {
                let next = self.views.iter().position(|s| !s.is_done(&self.colors) && s.rests());
                if let Some(i) = next {
                    self.order(i, true);
                }
            }
        }
    }

    fn order(&mut self, i: usize, whole: bool) {
        let seen = &mut self.views[i];
        let Some(asked) = &seen.asked else { return };
        self.told.failed.store(false, Ordering::Release);
        let fewer = if whole { 1 } else { self.fewer };
        let number = self.renderer.render(Order {
            subject: asked.subject.clone(),
            view: asked.view,
            size: asked.size.map(|s| s.div_ceil(fewer)),
            quality: Quality {
                samples: SAMPLES,
                ..Default::default()
            },
            follows: if whole { Follows::Resting } else { Follows::Moving },
        });
        seen.ordered = number;
        self.orders.push_back(Ordered {
            number,
            view: i,
            change: seen.changes,
            whole,
        });
        if self.orders.len() > 64 {
            self.orders.pop_front();
        }
    }

    fn takes_newest(&mut self) {
        let taken = self.renderer.memory();
        self.share.say(CardUse {
            taken,
            most: taken,
            needs: taken,
            ..Default::default()
        });
        let Some(made) = self.renderer.newest() else { return };
        let Some(of) = self.orders.iter().find(|o| o.number == made.order).copied() else {
            return;
        };
        let Some(seen) = self.views.get_mut(of.view).filter(|s| s.asked.is_some()) else {
            return;
        };
        let is_first = seen.made.as_ref().is_none_or(|(_, was)| was.number != of.number);
        if is_first && !of.whole && made.took > 0.0 {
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
            return Some(KEEPS.saturating_sub(self.needed.elapsed()));
        }
        let young = self.views.iter().filter_map(|s| s.since).any(|s| s.elapsed() < ASLEEP);
        let failed = self.told.failed.load(Ordering::Acquire); // only something else may do better
        let waits = !failed && self.views.iter().any(|s| !s.is_done(&self.colors));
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
            if !self.rendering.subjects.get().is_empty() {
                self.desk.used(std::mem::take(&mut self.rendering)); // it can be large
            }
            return;
        }
        let (parts, scene) = (self.parts.get(), self.now.scene.clone());
        let hidden: Vec<_> = views.iter().map(|h| Arc::as_ptr(h).addr()).collect();
        let of = version_of((self.parts.version, Arc::as_ptr(&parts).addr(), hidden));
        let version = (self.now.version, of, 0);
        let grade = scene.grade();
        self.rendering
            .subjects
            .keep_up(&self.desk, "Rendered view", version, move |old, _| {
                old.next(&parts, &scene, &views)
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
