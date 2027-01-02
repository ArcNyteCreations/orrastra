// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the 3D views for the window's pictures. One the card is too slow for is drawn with fewer pixels while it moves, and
//! whole, in strips, once it rests. Then its edges are made smooth, picture by picture.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_core::{Desk, LooseDesk};
use orrastra_gpu::{Card, Image, Work};
use orrastra_view::{Shown, Viewer};

use crate::rendering::RenderPen;

/// Draws the 3D views, on the thread that draws.
pub struct ViewPen {
    /// The picture engine draws what it can: all but geometry that is too much without levels of detail. The rest of this is for that, and
    /// for the moment before its first picture.
    engine: Option<RenderPen>,
    card: Arc<Card>,
    desk: LooseDesk,
    viewer: Viewer,
    views: Vec<Kept>,
    /// Since when the window has asked for nothing new: no view moves, nobody types, nothing plays.
    quiet: Instant,
    /// When a hand last did something in the window. Work that comes in draws the window anew too, and holds up nothing.
    hand: Instant,
    /// When `viewer` drew last.
    drew: Instant,
    /// The view whose edges were made smoother last.
    softer: Option<usize>,
}

/// What is known of one view.
struct Kept {
    last: Option<Last>,
    /// While the view moves only one of so many pixels is drawn, each way, when all of them would take the card too long.
    fewer: u32,
    /// What all pixels would take, in milliseconds.
    whole: f32,
    /// The same as guessed from a picture with fewer pixels, until one with all of them shows how wrong that was.
    guess: f32,
    /// So many times as long as guessed it took. Else a guess that is too good would have it change back and forth.
    wrong: f32,
    /// What the last picture that made its edges smoother took, all parts together, and those of the next one so far.
    soft: [f32; 2],
    /// The picture may be only a rough one, which is known after so many more.
    unsure: u32,
}

/// The view as it was last drawn, since when it is that one, and how it was drawn.
struct Last {
    shown: Shown,
    size: [u32; 2],
    since: Instant,
    fewer: u32,
    /// It is new for its shapes, not for where one looks from: a hand may be dragging a number.
    changed: bool,
    /// It was drawn while it moved, with plainer shapes.
    plain: bool,
    /// How many parts of the whole picture are drawn, and of how many. A long one comes in parts, so keys needn't wait for it.
    parts: Option<(u32, u32)>,
    /// The same of the picture that makes its edges smoother.
    soft: Option<(u32, u32)>,
}

impl Last {
    /// How long until it gets its finer shapes, in a window that has asked for nothing new since then.
    fn finer_in(&self, hand: Instant) -> Duration {
        let hand = RESTS.saturating_sub(hand.elapsed());
        let still = self.since.elapsed();
        RESTS.saturating_sub(still).max(hand.min(FINER.saturating_sub(still)))
    }

    /// How long until it gets all its pixels. Between two values of a dragged number it would jump there and back.
    fn whole_in(&self, hand: Instant) -> Duration {
        if self.changed {
            self.finer_in(hand)
        } else {
            RESTS.saturating_sub(self.since.elapsed())
        }
    }
}

/// By view and `fewer`, what the card's times are kept under. The first is for the rough picture that comes before.
const VIEWS: [[&str; 4]; 16] = views!(1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16);

macro_rules! views {
    ($($n:literal)*) => {
        [$([concat!("rough view ", $n), concat!("view ", $n), concat!("half view ", $n), concat!("third view ", $n)]),*]
    };
}
use views;

/// The longest the moving views may keep the card busy together, in milliseconds.
const MOVING: f32 = 12.0;
/// Moving, they may never take longer than this together, whatever comes into sight. Before it draws a view the card tries how
/// long that takes, and leaves it at a rough picture.
const NEVER: f32 = 2.0 * MOVING;
/// A view that rests this long is drawn whole.
pub(crate) const RESTS: Duration = Duration::from_millis(150);
/// While a hand goes on it gets its finer shapes only after so long: a value that is dragged soon shows the next shape.
const FINER: Duration = Duration::from_secs(3);

/// Stage 2's drawing keeps what it has on the card for so long after its last picture.
const KEEPS: Duration = Duration::from_secs(3);

/// So many pictures make one with smooth edges. Not fewer on a slow card: a view at rest looks the same each time.
const SMOOTH: u32 = 16;

/// What the card's times for that are kept under.
const SOFTER: &str = "softer view";

/// In how many parts a picture is drawn that takes the card so many milliseconds.
fn strips(whole: f32) -> u32 {
    (whole / MOVING).ceil().clamp(1.0, 32.0) as u32
}

impl ViewPen {
    pub fn new(card: &Arc<Card>, desk: &Desk) -> Result<ViewPen> {
        Ok(ViewPen {
            engine: None,
            card: card.clone(),
            desk: desk.loose(),
            viewer: Viewer::new(card, desk.jobs(), desk.card_memory().share())?,
            views: vec![],
            quiet: Instant::now(),
            hand: Instant::now(),
            drew: Instant::now(),
            softer: None,
        })
    }

    /// Draws what is new, and gives the pictures of all. `again`: the window is the same as the last time. `hand`: a hand
    /// did something for it.
    pub fn draw(
        &mut self,
        work: &mut Work,
        views: &[(Shown, [u32; 2])],
        again: bool,
        hand: bool,
    ) -> Result<Vec<&Image>> {
        if !again {
            self.quiet = Instant::now();
            if hand {
                self.hand = self.quiet;
            }
        }
        let new = || Kept {
            last: None,
            fewer: 1,
            whole: 0.0,
            guess: 0.0,
            wrong: 1.0,
            soft: [0.0; 2],
            unsure: 0,
        };
        self.views.resize_with(views.len(), new);
        self.viewer.keep_views(views.len());
        self.render(views)?;
        let never = NEVER / views.len() as f32;
        // the times are those of the picture before the last
        let mut rough = vec![0.0; views.len()];
        for (name, took) in work.times() {
            if let Some(i) = self.softer.filter(|_| *name == SOFTER).filter(|i| *i < views.len()) {
                self.views[i].soft[1] += took;
            }
            let known = |names: &[&str; 4]| names.iter().position(|v| v == name);
            let of = VIEWS.iter().enumerate().find_map(|(i, names)| Some((i, known(names)?)));
            let Some((i, n)) = of.filter(|(i, _)| *i < views.len()) else {
                continue;
            };
            let all = took * (Viewer::ROUGH * Viewer::ROUGH) as f32; // pixels are what costs
            match n {
                // the card goes by steps of its own clock: right at the limit it may have drawn either
                0 if all > never * 0.99 => rough[i] = all,
                0 => {}
                n => {
                    let kept = &mut self.views[i];
                    kept.whole = if rough[i] > 0.0 { rough[i] } else { *took } * (n * n) as f32;
                    if n > 1 {
                        kept.guess = kept.whole;
                        kept.whole *= kept.wrong;
                    } else if kept.guess > 0.0 {
                        kept.wrong = (kept.whole / kept.guess).max(1.0);
                        kept.guess = 0.0;
                    }
                }
            }
        }
        let is_new = |(kept, (shown, size)): (&Kept, &(Shown, [u32; 2]))| {
            !kept
                .last
                .as_ref()
                .is_some_and(|l| l.shown.same_but_hover(shown) && l.size == *size)
        };
        let moves: Vec<bool> = self.views.iter().zip(views).map(is_new).collect();
        let whole: f32 = self
            .views
            .iter()
            .zip(&moves)
            .filter(|(_, m)| **m)
            .map(|(k, _)| k.whole)
            .sum();
        // It takes more pixels again only once that is surely quick enough.
        let enough = |n: u32, most: f32| n == 3 || whole <= most * (n * n) as f32;
        let need = |most| (1..=3).find(|n| enough(*n, most)).unwrap_or(3);
        let (least, most) = (need(MOVING), need(0.7 * MOVING));
        let mut part_drawn = false;
        for (i, ((kept, moves), (shown, size))) in self.views.iter_mut().zip(moves).zip(views).enumerate() {
            if self.engine.as_ref().is_some_and(|e| e.picture(i).is_some()) {
                if kept.last.take().is_some() {
                    self.viewer.forget(i);
                }
                continue;
            }
            let other = |l: &&Last| !Arc::ptr_eq(&l.shown.parts.all, &shown.parts.all);
            let before = kept.last.as_ref().filter(other).map(|l| l.fewer);
            if moves {
                kept.soft = [0.0; 2];
                kept.fewer = kept.fewer.clamp(least, most);
                if let Some(before) = before.filter(|_| most > 1) {
                    // as the last value was drawn, until the hand rests: each other way is a jump
                    kept.fewer = kept.fewer.max(before);
                }
            }
            let mut last = kept.last.take().filter(|_| !moves).unwrap_or_else(|| Last {
                shown: shown.clone(),
                size: *size,
                since: Instant::now(),
                fewer: kept.fewer,
                changed: before.is_some(),
                plain: false,
                parts: None,
                soft: None,
            });
            last.shown.hover.clone_from(&shown.hover);
            if !moves {
                kept.unsure = kept.unsure.saturating_sub(1);
                // also later than the first picture of a shape, which may still have shown the one before
                if kept.unsure == 0 && rough[i] > 0.0 && last.fewer < 3 {
                    self.viewer.forget(i);
                    last.fewer = 3;
                }
            }
            if last.plain && last.fewer == 1 && last.finer_in(self.hand).is_zero() {
                (last.plain, kept.wrong) = (false, 1.0);
                self.viewer.forget(i); // it gets its finer shapes
            }
            // a strip of one view at a time
            if last.fewer > 1 && last.whole_in(self.hand).is_zero() && self.viewer.is_whole(i) && !part_drawn {
                let (part, parts) = last.parts.unwrap_or((0, strips(kept.whole)));
                let name = "part of the view";
                self.viewer.draw_part(work, i, shown, *size, [part, parts], name)?;
                part_drawn = true;
                // all of it shows the same shapes: the first one waits for them
                let waits = part == 0 && self.viewer.waits();
                last.parts = (!waits).then_some((part + 1, parts));
                if part + 1 == parts && !waits {
                    (last.fewer, last.plain, kept.wrong) = (1, false, 1.0);
                }
            }
            let size = size.map(|s| s.div_ceil(last.fewer));
            let names = &VIEWS[i.min(VIEWS.len() - 1)];
            work.part("window"); // what comes before a view is drawn is none of its time
            if (moves || last.plain) && last.fewer < 3 {
                let names = [names[0], names[last.fewer as usize]];
                self.viewer.draw_quickly(work, i, shown, size, names, never)?;
                kept.unsure = if moves { 2 } else { kept.unsure };
                last.plain = self.viewer.is_plain(i) || !self.viewer.is_whole(i);
            } else {
                // what is drawn finer than while it moves says nothing of that
                let name = if moves { names[last.fewer as usize] } else { "window" };
                if last.fewer > 1 {
                    self.viewer.draw_small(work, i, shown, size, name)?;
                } else {
                    self.viewer.draw(work, i, shown, size, name)?;
                }
                kept.unsure = if moves { 0 } else { kept.unsure };
            }
            // never while anything else goes on: a hand that moves or types waits for no looks
            let rests = self.quiet.elapsed() >= RESTS && last.fewer == 1 && !last.plain && kept.unsure == 0;
            if rests && !part_drawn && self.viewer.has_steps(i, SMOOTH) {
                let (part, parts) = last.soft.unwrap_or_else(|| {
                    // the last one tells better than a guess from a rough picture
                    let known = if kept.soft[0] > 0.0 { kept.soft[0] } else { kept.whole };
                    (0, strips(known))
                });
                work.part(SOFTER);
                self.softer = Some(i);
                part_drawn = true;
                let drawn = self.viewer.soften_part(work, i, part, parts)?;
                last.soft = (drawn && part + 1 < parts).then_some((part + 1, parts));
                if drawn && last.soft.is_none() && kept.soft[1] > 0.0 {
                    // its last times are not here yet, but those of the one before came late as well
                    kept.soft = [kept.soft[1], 0.0];
                }
            }
            kept.last = Some(last);
            if let Some(engine) = self.engine.as_mut().filter(|_| self.viewer.is_whole(i)) {
                engine.is_followed(i);
            }
        }
        if self.others().next().is_some() {
            self.drew = Instant::now();
        } else if self.drew.elapsed() > KEEPS {
            self.viewer.rest();
        }
        Ok((0..views.len()).filter_map(|i| self.picture(i)).collect())
    }

    /// Has the picture engine draw what it can.
    fn render(&mut self, views: &[(Shown, [u32; 2])]) -> Result<()> {
        if views.iter().any(|(shown, _)| shown.rendering.is_some())
            && self.engine.is_none()
            && let Some(desk) = self.desk.desk()
        {
            self.engine = Some(RenderPen::new(&self.card, &desk)?);
        }
        if let Some(engine) = &mut self.engine {
            engine.draw(views, self.quiet);
        }
        Ok(())
    }

    /// Whether a view has all its pixels, or draws them in parts by now. How long the parts take is the card's matter.
    pub fn sharpens(&self, view: usize) -> bool {
        if let Some(engine) = self.engine.as_ref().filter(|e| e.picture(view).is_some()) {
            return !engine.is_rough(view);
        }
        let last = self.views.get(view).and_then(|kept| kept.last.as_ref());
        last.is_some_and(|last| last.fewer == 1 || last.parts.is_some())
    }

    /// A view as it was drawn last.
    pub fn picture(&self, view: usize) -> Option<&Image> {
        let engine = self
            .engine
            .as_ref()
            .and_then(|e| e.picture(view).or_else(|| e.left(view)));
        engine.or_else(|| self.viewer.picture(view))
    }

    /// The views that the engine does not draw.
    fn others(&self) -> impl Iterator<Item = usize> {
        (0..self.views.len()).filter(|i| self.views[*i].last.is_some())
    }

    /// When a view is only drawn roughly, or with steps along its edges: how long until drawing the same again draws more of it.
    pub fn again(&self) -> Option<Duration> {
        let steps = self.others().any(|i| self.viewer.has_steps(i, SMOOTH));
        let smooth = steps.then(|| RESTS.saturating_sub(self.quiet.elapsed()));
        let rendered = self.engine.as_ref().and_then(RenderPen::again);
        self.rough().into_iter().chain(smooth).chain(rendered).min()
    }

    /// The same for one that is only drawn roughly.
    pub fn rough(&self) -> Option<Duration> {
        // shapes are missing; with several views, also in one that was not drawn last
        let mut others = self.others().peekable();
        if others.peek().is_some() && (self.viewer.waits() || others.any(|i| !self.viewer.is_whole(i))) {
            return Some(Duration::ZERO);
        }
        if let Some(engine) = &self.engine
            && (0..self.views.len()).any(|i| engine.is_rough(i))
        {
            return Some(Duration::from_millis(2));
        }
        // Not sooner, also when it is only unsure: each would take the turn of the next picture of a view that moves.
        let rough = self.views.iter().filter_map(|k| {
            let last = k.last.as_ref()?;
            if last.fewer > 1 {
                Some(last.whole_in(self.hand))
            } else if k.unsure > 0 {
                Some(RESTS.saturating_sub(last.since.elapsed()))
            } else {
                last.plain.then(|| last.finer_in(self.hand))
            }
        });
        rough.min()
    }
}
