// SPDX-License-Identifier: GPL-3.0-or-later
//! Brushes in the 3D view. The window only notes where the hand goes; what it lays is worked out on threads beside it, and the scene gets
//! the stroke as one drag, so the view, the journal and undo follow as with every other tool. What a brush does to an object is in
//! `sculpting` and `painting`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_core::{Args, Ask, Brushes, Camera, Desk, Job, Kit, PAINT, SCULPT, Urgency, chance, onto_now};
use orrastra_field::{Gauge, Probe, Shape};
use orrastra_scene::{Kind, Map, Matrix, Name, Setting, V3, Value, dot, lengths, minus, unit};
use orrastra_sculpt::{masks, projects, pulls, sculpt_settings};
use orrastra_strokes::{
    Brush, Eye, Laying, Sample, Stroke, Surface, Symmetry, Touch as Place, brush_settings, has_size,
};
use orrastra_tools::{Control, Of, Strip};
use orrastra_ui::{Button, Color, Cursor, Entry, Face, Id, Passed, Rect, Touch, Ui, reckon, rect, theme as t};
use orrastra_view::{Part, Parts};

use crate::Inside;
use crate::grab::part_of;
use crate::overlays::on_screen;
use crate::painting::{paint_settings, set_paint};
use crate::sculpting::Fresh;
use crate::side::shown_unit;
use crate::sooner::Shaped;
use crate::view::seen_at;

/// A job lays dabs for so long, then the view shows them and the next one goes on.
pub(crate) const MOMENT: Duration = Duration::from_millis(25);
/// The brushes in sight; search has all.
const IN_SIGHT: usize = 8;
/// Out of a surface is asked around a place as large as this part of the brush.
const AROUND: f64 = 0.15;
/// The next place under the brush is got ready once it is this part of its radius away from the last one.
const AWAY: f64 = 0.25;
/// A straight stroke this near to an even angle is at that angle, in radians.
const NEARLY: f32 = 0.03;

type Ready = Mutex<Option<(Arc<Shape>, Arc<Gauge>)>>;

#[derive(Default)]
pub(crate) struct Brushing {
    /// What the brush is over, and what is being found.
    under: Option<(Asked, Option<Under>)>,
    finds: Option<(Asked, Receiver<Option<Under>>)>,
    /// The shape that was asked last, got ready.
    ready: Arc<Ready>,
    pub(crate) fresh: Arc<Fresh>,
    /// The place that is ready for a stroke, or soon is.
    ahead: Option<Ahead>,
    /// A press that isn't a stroke yet: nobody knows what it is on, or the last stroke isn't done.
    press: Option<Press>,
    stroke: Option<Arc<Drawn>>,
    /// The last one, until the results have all of it.
    shown: Option<Arc<Drawn>>,
    /// When the last stroke was done.
    last: Option<Instant>,
    /// The objects of the last strokes and where these ended: a straight one goes on from there.
    ends: Vec<(Name, End)>,
    /// The size or the strength follows the mouse.
    turns: Option<Turns>,
    /// The brushes as they were kept last.
    kept: Option<[Brushes; 2]>,
    /// How much of the view its brushes take, above what is written there.
    pub(crate) row: f32,
}

/// A place of the view, at one moment.
#[derive(Clone)]
struct Asked {
    parts: Parts,
    sight: Sight,
    at: [f32; 2],
    /// The radius of the brush, in points or in meters.
    wide: Result<f64, f64>,
    /// What Project goes onto, and how far that may be away, as a part of the radius.
    onto: Option<(Vec<Name>, f64)>,
}

impl Asked {
    fn same(&self, o: &Asked) -> bool {
        self.at == o.at
            && self.sight == o.sight
            && self.wide == o.wide
            && self.onto == o.onto
            && self.parts.of == o.parts.of
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Sight {
    camera: Camera,
    view: Rect,
}

impl Sight {
    /// How large a point of the view is at this place of the world, in meters.
    fn pixel(&self, at: V3) -> f64 {
        2.0 * self.camera.half_at(at) / f64::from(self.view.h.max(1.0))
    }
}

/// What lies under the brush, in the world.
#[derive(Clone)]
struct Under {
    object: Name,
    at: V3,
    out: V3,
    pixel: f64,
    /// What Project goes onto is too far from here.
    misses: bool,
}

/// Where a stroke can begin without waiting.
struct Ahead {
    on: Arc<Shape>,
    brush: Brush,
    place: Matrix,
    at: V3,
}

struct Press {
    asked: Asked,
    answer: Option<Receiver<Option<Under>>>,
    under: Option<Option<Under>>,
    samples: VecDeque<Sample>,
    ended: bool,
    invert: bool,
    other: bool,
    /// A straight one, done with the click.
    line: bool,
}

/// A stroke that is being drawn.
pub(crate) struct Drawn {
    drag: u64,
    pub object: Name,
    pub begins: Stroke,
    /// From the shape to the world, and back.
    pub place: [Matrix; 2],
    pub sight: Sight,
    told: Mutex<Told>,
    lays: Mutex<Box<dyn Lays>>,
    busy: AtomicBool,
    /// Some of it is in the scene.
    asked: AtomicBool,
    /// There is more to do than the last job did.
    more: AtomicBool,
    done: AtomicBool,
}

/// What a brush does to an object, on threads beside the window.
pub(crate) trait Lays: Send {
    /// Lays what the hand did since the last time, for a moment.
    fn go_on(&mut self, drawn: &Drawn, job: &Arc<Job>, desk: &Desk) -> Result<Reached>;

    fn end(&self) -> Option<End>;

    /// Gets ready what the first dab will need, should the hand press here.
    fn look_ahead(&mut self, _: &Drawn, _: &Arc<Job>) -> Result<()> {
        Ok(())
    }
}

/// Where a stroke ends, in the space of its object, and where it is kept.
pub(crate) struct End {
    pub node: Name,
    pub id: Name,
    pub at: V3,
}

/// So many are known: more than that is never undone to draw a line again.
const ENDS: usize = 64;

/// How far a stroke is.
pub(crate) enum Reached {
    /// All that the hand did is laid.
    Here,
    /// There is more to do at once.
    More,
    /// The hand let go, and all of it is in the scene.
    End,
}

/// The way of the hand over a surface that stays as it was before the stroke.
pub(crate) struct Hand {
    /// None once it let go.
    laying: Option<Laying>,
    pub stroke: Stroke,
    hold: Option<Place>,
}

/// What the hand did that no job has seen yet.
#[derive(Default)]
struct Told {
    samples: VecDeque<Sample>,
    until: f64,
    ended: bool,
    /// Nothing of it stays.
    dropped: bool,
    shaped: Option<Shaped>,
}

impl Hand {
    pub fn new(begins: &Stroke) -> Hand {
        Hand {
            laying: Some(Laying::new(begins.clone())),
            stroke: begins.clone(),
            hold: None,
        }
    }

    /// Follows the hand for a moment. True when the stroke changed.
    pub fn follow(&mut self, drawn: &Drawn, surface: &Gauge) -> Result<bool> {
        let began = Instant::now();
        let mut seen = Seen {
            probe: surface.probe(),
            place: drawn.place,
            sight: drawn.sight,
            wide: wide(&drawn.begins.brush),
            hold: pulls(&drawn.begins.brush).then_some(&mut self.hold),
        };
        // the surface is the one from before the stroke, so it makes no difference how the samples come
        let mut changed = false;
        while self.laying.is_some() && began.elapsed() < MOMENT {
            let (sample, until, ended) = {
                let mut told = lock(&drawn.told);
                if told.dropped {
                    return Ok(false);
                }
                (told.samples.pop_front(), told.until, told.ended)
            };
            let laying = self.laying.as_mut().expect("just seen");
            if let Some(sample) = sample {
                laying.hand(sample, &mut seen);
                changed = true;
            } else if ended {
                let laying = self.laying.take().expect("just seen");
                self.stroke = laying.let_go(&mut seen);
                changed = true;
                break;
            } else {
                let many = laying.stroke().points.len();
                changed |= laying.until(until, &mut seen) < many || laying.stroke().points.len() != many;
                break;
            }
        }
        seen.probe.check()?;
        if let Some(laying) = self.laying.as_ref().filter(|_| changed) {
            self.stroke = laying.stroke().clone();
        }
        Ok(changed)
    }

    /// So many of its points stay as they are.
    pub fn ready(&self) -> usize {
        match &self.laying {
            Some(laying) => laying.ready(),
            None => self.stroke.points.len(),
        }
    }

    /// How far it is, once all that is ready is laid.
    pub fn reached(&self, drawn: &Drawn) -> Reached {
        if self.laying.is_none() {
            return Reached::End;
        }
        let told = lock(&drawn.told);
        if told.samples.is_empty() && !told.ended {
            Reached::Here
        } else {
            Reached::More
        }
    }
}

impl Drawn {
    fn go_on(&self, job: &Arc<Job>, desk: &Desk) -> Result<()> {
        match lock(&self.lays).go_on(self, job, desk)? {
            Reached::Here => {}
            Reached::More => self.more.store(true, Ordering::Release),
            Reached::End => self.done.store(true, Ordering::Release),
        }
        Ok(())
    }

    /// Gives the scene the stroke so far, and the view what it made of the shape: by this step, and the same that the step will make.
    pub fn ask(
        &self,
        desk: &Desk,
        id: &'static str,
        args: impl IntoIterator<Item = (&'static str, Value)>,
        made: Option<(&Name, Arc<Shape>)>,
    ) {
        let object = ("object", Value::Text(self.object.clone()));
        let args = args.into_iter().chain([object]);
        let mut told = lock(&self.told);
        if !told.dropped {
            self.asked.store(true, Ordering::Release);
            desk.ask(Ask {
                id: id.into(),
                args: Args(args.map(|(k, v)| (Name::from(k), v)).collect::<Map>()),
                drag: Some(self.drag),
            });
            let dragged = desk.dragged().filter(|d| d.number == self.drag);
            told.shaped = made.zip(dragged).map(|((node, shape), dragged)| Shaped {
                object: self.object.clone(),
                node: node.clone(),
                shape,
                asked: dragged.asked,
            });
        }
    }
}

struct Turns {
    strength: bool,
    from: [f32; 2],
    before: f64,
    typed: String,
}

pub(crate) fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a ray of the view meets a shape that lies there in the world.
struct Seen<'a> {
    probe: Probe<'a>,
    /// From the shape to the world, and back.
    place: [Matrix; 2],
    sight: Sight,
    wide: Result<f64, f64>,
    /// For a brush that pulls: what it has hold of. It goes on from there beside the screen.
    hold: Option<&'a mut Option<Place>>,
}

impl Surface for Seen<'_> {
    fn under(&mut self, at: [f64; 2]) -> Option<Place> {
        if let Some(Some(held)) = &self.hold {
            let [from, way] = self.sight.camera.ray(seen_at(self.sight.view, at.map(|x| x as f32)));
            let [_, _, toward] = self.sight.camera.axes();
            let over = self.place[0].point(held.at);
            let far = dot(minus(over, from), toward) / dot(way, toward);
            let world = std::array::from_fn(|k| from[k] + far * way[k]);
            return far.is_finite().then(|| Place {
                at: self.place[1].point(world),
                ..*held
            });
        }
        let found = self.on_it(at);
        if let Some(hold) = &mut self.hold {
            **hold = found;
        }
        found
    }
}

impl Seen<'_> {
    fn on_it(&mut self, at: [f64; 2]) -> Option<Place> {
        let [place, back] = &self.place;
        let seen = seen_at(self.sight.view, at.map(|x| x as f32));
        let [from, way] = self.sight.camera.ray(seen);
        let way = unit(back.way(way))?;
        let at = self.probe.hit(back.point(from), way, f64::MAX)?.at;
        let world = place.point(at);
        let pixel = self.sight.pixel(world);
        let wide = self.wide.map_or_else(|meters| meters, |points| points * pixel);
        // a meter of the world in the shape, along the way the ray goes
        let long = place.way(way).iter().map(|x| x * x).sum::<f64>().sqrt();
        let out = self.probe.normal(at, AROUND * wide / long.max(1e-12));
        Some(Place { at, out, pixel })
    }
}

/// The radius of a brush: points of the view, or meters.
fn wide(brush: &Brush) -> Result<f64, f64> {
    if brush.has("unit", "scene") {
        Err(brush.number("radius"))
    } else {
        Ok(brush.number("pixels"))
    }
}

impl Asked {
    /// Not on the window's thread: it asks the shapes.
    fn look(&self, ready: &Ready) -> Option<Under> {
        let [from, way] = self.sight.camera.ray(seen_at(self.sight.view, self.at));
        // what Project goes onto often lies over what it works on
        let is_onto = |p: &Part| self.onto.as_ref().is_some_and(|(all, _)| all.contains(&p.object));
        let hits = self.parts.hits(from, way, [0.0; 2], |p| p.selectable && !is_onto(p));
        let (far, part) = hits.first()?;
        let plain = || {
            let at = std::array::from_fn(|k| from[k] + way[k] * far);
            Under {
                object: part.object.clone(),
                at,
                out: way.map(|x| -x),
                pixel: self.sight.pixel(at),
                misses: false,
            }
        };
        let Some(shape) = part.shape.shape() else {
            return Some(plain());
        };
        let gauge = {
            let mut ready = lock(ready);
            match &*ready {
                Some((of, gauge)) if Arc::ptr_eq(of, shape) => gauge.clone(),
                _ => {
                    let gauge = Arc::new(Gauge::new(shape));
                    *ready = Some((shape.clone(), gauge.clone()));
                    gauge
                }
            }
        };
        let mut seen = Seen {
            probe: gauge.probe(),
            place: [part.place, part.back],
            sight: self.sight,
            wide: self.wide,
            hold: None,
        };
        let Some(found) = seen.under(self.at.map(f64::from)) else {
            return Some(plain());
        };
        let at = part.place.point(found.at);
        let radius = self.wide.map_or_else(|meters| meters, |points| points * found.pixel);
        Some(Under {
            object: part.object.clone(),
            at,
            out: out_in_world(part, found.out),
            pixel: found.pixel,
            misses: self.misses(at, radius),
        })
    }

    /// Whether what Project goes onto is nowhere near enough.
    fn misses(&self, at: V3, radius: f64) -> bool {
        let Some((onto, most)) = &self.onto else { return false };
        !onto.iter().any(|id| {
            let other = part_of(&self.parts, id).and_then(|part| Some((part, part.shape.shape()?)));
            // one that isn't shown says nothing
            other.is_none_or(|(part, shape)| {
                let long = lengths(&part.place.turn).into_iter().fold(0.0, f64::max);
                let far = Gauge::new(shape).probe().value(part.back.point(at)).abs();
                far * long <= most * radius
            })
        })
    }
}

/// What faces out of a shape goes by the turned inverse.
fn out_in_world(part: &Part, out: V3) -> V3 {
    let turn = &part.back.turn;
    let out = std::array::from_fn(|k| (0..3).map(|r| turn[r][k] * out[r]).sum());
    unit(out).unwrap_or([0.0, 0.0, 1.0])
}

impl Inside {
    fn brushes(&self) -> bool {
        [Some(SCULPT), Some(PAINT)].contains(&self.look.tool)
    }

    /// What the brush does in the view, when no other tool runs. True while a tool with brushes has the mouse.
    pub(crate) fn brush(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts) -> bool {
        self.stroke_goes_on(ui, view);
        self.keep_brushes(ui);
        if !self.brushes() {
            self.brushing.ends.clear();
            return self.brushing.stroke.is_some();
        }
        if self.turns_brush(ui, view) {
            return true;
        }
        if self.carries_part() {
            // the arrows and rings have the mouse, see `gizmo`
            if ui.key("Escape") {
                self.look.tool = None;
                ui.again(0.0);
            }
            return true;
        }
        let Some(mouse) = ui.mouse() else { return true };
        let gives_up = ui.key("Escape") || ui.pressed(Button::Right);
        let drawing = self.brushing.press.is_some() || self.brushing.stroke.is_some();
        if gives_up {
            if drawing {
                self.drop_stroke();
            } else if !ui.pressed(Button::Right) && self.look.view().only.is_some() {
                self.look.view_mut().show_only(None);
            } else if !ui.pressed(Button::Right) {
                self.look.tool = None;
                ui.again(0.0);
            }
            return true;
        }
        let turned = (ui.input.ctrl && !ui.input.shift) != ui.input.pen.is_some_and(|p| p.flipped);
        let smooths = ui.input.shift && !ui.input.ctrl;
        // paint has nothing to turn round
        let paints = self.look.brushes().kit() == Kit::Paint;
        // and smoothing would change the shape, which nobody wants who masks
        let masks = self.has_mask_brush();
        let (other, invert) = (
            smooths && !masks || paints && turned,
            turned && !paints || masks && smooths,
        );
        let lines = ui.input.shift && ui.input.ctrl;
        let asked = Asked {
            parts: parts.clone(),
            sight: Sight {
                camera: self.look.view().camera,
                view,
            },
            at: mouse,
            wide: wide(&self.brush_now(other)),
            onto: self.onto_far(other),
        };
        let sight = asked.sight;
        if let Some((of, answer)) = &self.brushing.finds {
            match answer.try_recv() {
                Ok(under) => {
                    self.brushing.under = Some((of.clone(), under));
                    self.brushing.finds = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(_) => self.brushing.finds = None,
            }
        }
        let known = self.brushing.under.as_ref().filter(|(of, _)| of.same(&asked));
        let known_now = known.is_some();
        if touch.pressed && ui.held(Button::Left) && self.brushing.press.is_none() {
            let (at, time, pen) = (mouse, ui.input.time, ui.input.pen);
            let line = lines && (self.last_end().is_some() || self.brushing.stroke.is_some());
            self.brushing.press = Some(Press {
                answer: known.is_none().then(|| self.finds(&asked)),
                under: known.map(|(_, under)| under.clone()),
                asked: asked.clone(),
                samples: [sample(Passed { at, time, pen })].into(),
                ended: line,
                invert,
                line,
                other,
            });
        } else if touch.hover && known.is_none() && self.brushing.finds.is_none() {
            let answer = self.finds(&asked);
            self.brushing.finds = Some((asked.clone(), answer));
        }
        if touch.hover && known_now && self.brushing.press.is_none() && self.brushing.stroke.is_none() {
            self.look_ahead(&asked, other, ui.input.time);
        }
        self.begin_stroke(ui, view, parts);
        if touch.hover || drawing {
            if let Some([from, to]) = self.line_to(&sight, mouse, parts).filter(|_| lines && !drawing) {
                ui.line(from, to, 1.5, t::AMBER);
            }
            self.draw_ring(ui, view, mouse, other);
        }
        true
    }

    /// Where the last stroke ended that wasn't undone.
    fn last_end(&self) -> Option<&(Name, End)> {
        let behind = self.desk.behind(); // the last one may not be in the scene yet
        let is_there = |(_, end): &&(Name, End)| {
            let node = self.now.scene.nodes().get(&end.node);
            let strokes = node.and_then(|n| n.setting("strokes")?.map());
            behind || strokes.is_some_and(|all| all.get(&end.id).is_some())
        };
        self.brushing.ends.iter().rev().find(is_there)
    }

    /// A straight stroke, with Ctrl and Shift: from where the last stroke ended to the mouse, in the view. Nearly level, upright or halfway between is
    /// quite so.
    fn line_to(&self, sight: &Sight, mouse: [f32; 2], parts: &Parts) -> Option<[[f32; 2]; 2]> {
        let (object, end) = self.last_end()?;
        if self.now.active.as_ref() != Some(object) {
            return None;
        }
        let brush = self.look.brushes().brush(false);
        if pulls(&brush) || !brush.has("method", "space") {
            return None;
        }
        let end = part_of(parts, object)?.place.point(end.at);
        let from = on_screen(&sight.camera, sight.view, end)?;
        let to: [f32; 2] = std::array::from_fn(|k| mouse[k] - from[k]);
        let eighth = std::f32::consts::FRAC_PI_4;
        let turn = to[1].atan2(to[0]);
        let even = (turn / eighth).round() * eighth;
        let (sin, cos) = if (turn - even).abs() < NEARLY { even } else { turn }.sin_cos();
        let far = to[0].hypot(to[1]);
        Some([from, [from[0] + far * cos, from[1] + far * sin]])
    }

    /// Notes for the next start how the brushes are set, once the hand is off.
    fn keep_brushes(&mut self, ui: &Ui) {
        if ui.held(Button::Left) || self.brushing.turns.is_some() {
            return;
        }
        let now = [&self.look.sculpts, &self.look.paints];
        let before = self.brushing.kept.get_or_insert_with(|| now.map(Clone::clone));
        for (now, before) in now.into_iter().zip(before) {
            if before != now {
                self.desk.prefer([now.keep(&self.desk.preferences())]);
                before.clone_from(now);
            }
        }
    }

    /// What the brush in the hand goes onto, when it is one that does, and how far that may be away.
    fn onto_far(&self, other: bool) -> Option<(Vec<Name>, f64)> {
        let brush = self.look.brushes().brush(other);
        let object = self.now.active.as_ref().filter(|_| projects(&brush))?;
        let far = brush.get("distance").number().unwrap_or(1.0);
        Some((onto_now(&self.now, object), far))
    }

    fn finds(&self, asked: &Asked) -> Receiver<Option<Under>> {
        let (asked, ready) = (asked.clone(), self.brushing.ready.clone());
        self.work_out(move |_| Ok(asked.look(&ready)))
    }

    /// What a press becomes, once it is known what it is on.
    fn begin_stroke(&mut self, ui: &mut Ui, view: Rect, parts: &Parts) {
        let Some(press) = &mut self.brushing.press else { return };
        let (time, pen) = (ui.input.time, ui.input.pen);
        let (over, other) = (press.ended, press.other);
        let hand = ui.input.path.iter().copied().map(sample);
        if !over && (press.samples.len() > 1 || !ui.pressed(Button::Left)) {
            press.samples.extend(hand);
            if let Some(mouse) = ui.input.mouse
                && press.samples.back().is_some_and(|s| s.at != mouse.map(f64::from))
            {
                press.samples.push_back(sample(Passed { at: mouse, time, pen }));
            }
        }
        press.ended |= !ui.held(Button::Left);
        if let Some(answer) = &press.answer {
            match answer.try_recv() {
                Ok(under) => (press.under, press.answer) = (Some(under), None),
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => {
                    self.brushing.press = None;
                    return;
                }
            }
        }
        let active = self.now.active.clone().filter(|a| self.is_picked.contains(a));
        match &press.under {
            Some(None) => {
                let ended = press.ended;
                self.brushing.press = None;
                if !ended {
                    self.turns_with_left(ui, view, parts);
                }
                return;
            }
            Some(Some(under)) if Some(&under.object) != active.as_ref() => {
                // the first click only says which one is meant
                let object = under.object.clone();
                self.brushing.press = None;
                let now = match self.look.brushes().kit() {
                    Kit::Sculpt => "sculpted",
                    Kit::Paint => "painted",
                };
                let text = format!("{} is {now} now", self.now.scene.label(&object));
                self.select(&[object], "new");
                self.desk.note(&text);
                return;
            }
            _ => {}
        }
        let Some(object) = active else { return };
        let Some(part) = part_of(parts, &object).cloned() else {
            return;
        };
        let why = if part.shape.shape().is_none() {
            Some("made of points and faces, and brushes need a solid")
        } else if !has_size(&part.place.turn) {
            Some("flat, and brushes need something round or thick: give it a size on every axis")
        } else {
            None
        };
        if let Some(why) = why {
            self.brushing.press = None;
            let text = format!("{} is {why}", self.now.scene.label(&object));
            self.desk.tell(&text, true);
            return;
        }
        // the last stroke has to be in the scene, and the scene in this picture
        ui.again(0.0);
        if self.brushing.stroke.is_some() || self.desk.behind() || self.desk.now().version != self.now.version {
            return;
        }
        let asked = match self.look.brushes().kit() {
            Kit::Sculpt => self.sculpts(parts, &part, &self.look.brushes().brush(other)),
            Kit::Paint => self.paints(&object, &part, &self.look.brushes().brush(other)),
        };
        let lays = match asked {
            Ok(Some(lays)) => lays,
            Ok(None) => return, // the view is a little behind
            Err(why) => {
                self.brushing.press = None;
                self.desk.tell(&format!("{why:#}"), true);
                return;
            }
        };
        let mut press = self.brushing.press.take().expect("just seen");
        if press.line
            && let Some(ends) = self.line_to(&press.asked.sight, press.asked.at, parts)
        {
            let time = ui.input.time;
            press.samples = ends.map(|at| sample(Passed { at, time, pen: None })).into();
        }
        ui.drag += 1;
        let drawn = self.drawn(object, &part, lays, press, ui.input.time, (1 << 62) + ui.drag);
        let drawn = Arc::new(drawn);
        (self.brushing.stroke, self.brushing.shown) = (Some(drawn.clone()), Some(drawn));
        self.stroke_job();
    }

    fn drawn(&self, object: Name, part: &Part, lays: Box<dyn Lays>, press: Press, until: f64, drag: u64) -> Drawn {
        let brushes = self.look.brushes();
        let sight = press.asked.sight;
        let mut brush = self.brush_now(press.other);
        if press.line {
            // a hand that is steadied would stop before the end
            for (id, none) in [("string", 0.0), ("samples", 1.0)] {
                let _ = brush.set(id, none.into());
            }
        }
        let [right, _, toward] = sight.camera.axes();
        let seed = (chance() >> 96) as u32;
        let begins = Stroke {
            invert: press.invert && !press.other,
            seed,
            symmetry: Symmetry {
                mirror: brushes.mirror,
                ..Symmetry::default()
            },
            eye: Eye {
                at: (!sight.camera.flat).then(|| part.back.point(sight.camera.eye())),
                toward,
                right,
            },
            world: part.place.turn,
            ..Stroke::new(brush)
        };
        Drawn {
            drag,
            object,
            begins,
            place: [part.place, part.back],
            sight,
            told: Mutex::new(Told {
                samples: press.samples,
                until,
                ended: press.ended,
                dropped: false,
                shaped: None,
            }),
            lays: Mutex::new(lays),
            busy: AtomicBool::new(false),
            asked: AtomicBool::new(false),
            more: AtomicBool::new(true),
            done: AtomicBool::new(false),
        }
    }

    /// Gets the place under the brush ready while nobody presses yet, so that a stroke shows at once.
    fn look_ahead(&mut self, asked: &Asked, other: bool, time: f64) {
        let Some((_, Some(under))) = &self.brushing.under else {
            return;
        };
        let object = under.object.clone();
        let sculpts = self.look.brushes().kit() == Kit::Sculpt;
        if !sculpts || self.now.active.as_ref() != Some(&object) || !self.is_picked.contains(&object) {
            return;
        }
        let Some(part) = part_of(&asked.parts, &object).cloned() else {
            return;
        };
        let Some(shape) = part.shape.shape() else { return };
        if !has_size(&part.place.turn) || self.desk.behind() {
            return;
        }
        let brush = self.look.brushes().brush(other);
        let radius = wide(&brush).map_or_else(|meters| meters, |points| points * under.pixel);
        let is_ready = |ahead: &Ahead| {
            let off = minus(under.at, ahead.at);
            Arc::ptr_eq(&ahead.on, shape)
                && ahead.brush == brush
                && ahead.place == part.place
                && dot(off, off).sqrt() < AWAY * radius
        };
        if self.brushing.ahead.as_ref().is_some_and(is_ready) {
            return;
        }
        // what is wrong with it is said when the hand presses
        let Ok(Some(lays)) = self.sculpts(&asked.parts, &part, &brush) else {
            return;
        };
        let (at, on, place) = (under.at, shape.clone(), part.place);
        self.brushing.ahead = Some(Ahead { on, brush, place, at });
        let (at, pen) = (asked.at, None);
        let press = Press {
            answer: None,
            under: None,
            asked: asked.clone(),
            samples: [sample(Passed { at, time, pen })].into(),
            ended: false,
            invert: false,
            line: false,
            other,
        };
        let drawn = self.drawn(object, &part, lays, press, time, 0);
        // one for another place stops the last one, which keeps what it has found
        let work = move |job: &Arc<Job>| lock(&drawn.lays).look_ahead(&drawn, job);
        let name = "Getting ready to sculpt";
        self.desk.jobs().start(name, name, Urgency::Ahead, work, |_| {});
    }

    /// Tells the stroke where the hand went since the last picture.
    fn stroke_goes_on(&mut self, ui: &mut Ui, _: Rect) {
        let Some(stroke) = self.brushing.stroke.clone() else {
            return;
        };
        if self.brushing.press.is_none() {
            let mut told = lock(&stroke.told);
            if !told.ended && !told.dropped {
                told.samples.extend(ui.input.path.iter().copied().map(sample));
                if let Some(mouse) = ui.input.mouse
                    && ui.input.path.is_empty()
                    && ui.moved() != [0.0; 2]
                {
                    told.samples.push_back(sample(Passed {
                        at: mouse,
                        time: ui.input.time,
                        pen: ui.input.pen,
                    }));
                }
                told.until = ui.input.time;
                told.ended = !ui.held(Button::Left);
                stroke.more.store(true, Ordering::Release);
                ui.again(0.0);
            }
        }
        if stroke.busy.load(Ordering::Acquire) {
            return;
        }
        if lock(&stroke.told).dropped {
            if stroke.asked.load(Ordering::Acquire) {
                self.desk.take_back(stroke.drag);
            }
            (self.brushing.stroke, self.brushing.last) = (None, Some(Instant::now()));
        } else if stroke.done.load(Ordering::Acquire) {
            let end = lock(&stroke.lays).end();
            self.brushing.ends.extend(end.map(|end| (stroke.object.clone(), end)));
            let many = self.brushing.ends.len().saturating_sub(ENDS);
            self.brushing.ends.drain(..many);
            (self.brushing.stroke, self.brushing.last) = (None, Some(Instant::now()));
        } else if stroke.more.swap(false, Ordering::AcqRel) {
            self.stroke_job();
        }
        ui.again(0.0);
    }

    /// Whether strokes come one after the other. Nobody reads then what the object weighs, and to work that out takes the processors from
    /// the next stroke. Asks to be drawn again once it is over.
    pub(crate) fn is_brushing(&self, ui: &mut Ui) -> bool {
        const OVER: Duration = Duration::from_secs(1);
        let last = || Some(OVER.saturating_sub(self.brushing.last?.elapsed()));
        let left = match self.brushing.stroke {
            Some(_) => OVER,
            None => last().unwrap_or_default(),
        };
        if !left.is_zero() {
            ui.again(left.as_secs_f64());
        }
        !left.is_zero()
    }

    /// What the last stroke made, while the scene or the results lack it. So many commands are in the scene.
    pub(crate) fn shaped(&mut self, done: u64) -> Option<Shaped> {
        let shown = self.brushing.shown.as_ref()?;
        let shaped = {
            let told = lock(&shown.told);
            told.shaped.clone().filter(|_| !told.dropped)
        };
        let is_next = |shaped: &Shaped| shaped.is_next(&self.now.scene, done);
        let shaped = shaped.filter(is_next);
        let parts = self.parts.get();
        if self.brushing.stroke.is_none() && (shaped.is_none() || parts.is_settled() && parts.ahead.is_none()) {
            self.desk.used(self.brushing.shown.take());
            return None;
        }
        shaped.filter(|_| self.canvases.previewed().is_none() && !self.look.plays)
    }

    fn stroke_job(&self) {
        let Some(stroke) = self.brushing.stroke.clone() else {
            return;
        };
        stroke.busy.store(true, Ordering::Release);
        let (works, desk, wakes) = (stroke.clone(), self.desk.clone(), self.desk.clone());
        let work = move |job: &Arc<Job>| works.go_on(job, &desk);
        let after = move |done: Result<()>| {
            if let Err(why) = done {
                wakes.tell(&format!("{why:#}"), true);
                lock(&stroke.told).dropped = true;
            }
            stroke.busy.store(false, Ordering::Release);
            wakes.wake();
        };
        self.desk.jobs().must("Sculpting", work, after);
    }

    /// Whether a stroke is being drawn that changes the shape of an object.
    pub(crate) fn sculpts_now(&self) -> bool {
        let stroke = self.brushing.stroke.as_ref();
        stroke.is_some_and(|stroke| !masks(&stroke.begins.brush))
    }

    /// Nothing of the stroke that is being drawn stays.
    fn drop_stroke(&mut self) {
        self.brushing.press = None;
        if let Some(stroke) = &self.brushing.stroke {
            lock(&stroke.told).dropped = true;
        }
    }

    /// The keys of the brush: larger and smaller, and its size and strength by the mouse.
    pub(crate) fn stroke_keys(&mut self, ui: &mut Ui) {
        if !self.brushes() || self.brushing.turns.is_some() {
            return;
        }
        self.mask_keys(ui);
        for (key, by) in [("[", 1.0 / 1.1), ("]", 1.1)] {
            if ui.key(key) {
                let (setting, size) = self.look.brushes().size();
                let _ = self
                    .look
                    .brushes_mut()
                    .set(&setting.id, held(setting, size * by).into());
                ui.again(0.0);
            }
        }
        for (key, strength) in [("F", false), ("Shift+F", true)] {
            if let Some(from) = ui.mouse().filter(|m| self.view_area.has(*m))
                && self.brushing.stroke.is_none()
                && ui.key(key)
            {
                let before = if strength {
                    self.look.brushes().brush(false).number("strength")
                } else {
                    self.look.brushes().size().1
                };
                self.brushing.turns = Some(Turns {
                    strength,
                    from,
                    before,
                    typed: String::new(),
                });
                ui.again(0.0);
            }
        }
    }

    /// The size or the strength goes with the mouse until a click. True while it does.
    fn turns_brush(&mut self, ui: &mut Ui, view: Rect) -> bool {
        let Some(mut turns) = self.brushing.turns.take() else {
            return false;
        };
        let (setting, _) = self.look.brushes().size();
        let (id, setting) = if turns.strength {
            let strength = brush_settings().iter().find(|s| *s.id == *"strength");
            ("strength", strength.expect("every brush has one"))
        } else {
            (&*setting.id, setting)
        };
        if ui.key("Escape") || ui.pressed(Button::Right) {
            let _ = self.look.brushes_mut().set(id, turns.before.into());
            ui.again(0.0);
            return true;
        }
        if ui.key("Backspace") {
            turns.typed.pop();
        }
        for key in ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "."] {
            if ui.key(key) || ui.key(&format!("Num {key}")) {
                turns.typed.push_str(key);
            }
        }
        let over = ui.mouse().unwrap_or(turns.from);
        let goes = f64::from(over[0] - turns.from[0]);
        // the ring where it began: its rim follows the mouse
        let pixel = self.brushing.under.as_ref().and_then(|u| Some(u.1.as_ref()?.pixel));
        let pixel = pixel.unwrap_or_else(|| {
            let sight = Sight {
                camera: self.look.view().camera,
                view,
            };
            sight.pixel(sight.camera.target)
        });
        let in_points = *setting.unit != *"m";
        let typed = turns.typed.parse::<f64>().ok();
        let value = match typed {
            Some(x) if turns.strength || in_points => x,
            Some(x) => match reckon(&turns.typed, &shown_unit(&self.units, &setting.unit)) {
                Ok(Entry::To(x)) => x,
                _ => x,
            },
            None if turns.strength => turns.before + goes / 200.0,
            None if in_points => turns.before + goes,
            None => turns.before + goes * pixel,
        };
        let _ = self.look.brushes_mut().set(id, held(setting, value).into());
        let (_, size) = self.look.brushes().size();
        let points = (if in_points || turns.strength && !self.in_meters() {
            size
        } else {
            size / pixel
        }) as f32;
        let strength = self.look.brushes().brush(false).number("strength") as f32;
        circle(ui, turns.from, points, t::AMBER, 2.0);
        if turns.strength {
            circle(ui, turns.from, points * strength, t::AMBER, 1.5);
        }
        let now = if turns.strength { f64::from(strength) } else { size };
        let text = format!(
            "{}: {}",
            setting.name,
            crate::strip::said(setting, &now.into(), &self.units)
        );
        ui.write(
            turns.from[0] - 40.0,
            turns.from[1],
            &text,
            Face::Strong,
            t::BODY,
            t::VALUE,
        );
        ui.asks.cursor = Cursor::Wide;
        if !(ui.pressed(Button::Left) || ui.key("Return") || ui.key("Enter")) {
            self.brushing.turns = Some(turns);
        }
        true
    }

    fn in_meters(&self) -> bool {
        *self.look.brushes().size().0.unit == *"m"
    }

    /// The ring on the shape, and where the mirrors have it.
    fn draw_ring(&self, ui: &mut Ui, view: Rect, mouse: [f32; 2], other: bool) {
        let brush = self.look.brushes().brush(other);
        let turned = ui.input.ctrl != ui.input.shift && (ui.input.ctrl || self.has_mask_brush());
        let color = match (other, turned) {
            (true, _) => t::VALUE,
            (_, true) => t::CYAN,
            _ => t::AMBER,
        };
        let under = self.brushing.under.as_ref().and_then(|(_, under)| under.as_ref());
        let active = self.now.active.as_ref();
        let Some(under) = under.filter(|u| Some(&u.object) == active) else {
            let points = wide(&brush).unwrap_or_else(|meters| {
                let camera = self.look.view().camera;
                let sight = Sight { camera, view };
                meters / sight.pixel(camera.target)
            });
            circle(ui, mouse, points as f32, color.thin(0.6), 1.0);
            return;
        };
        let radius = wide(&brush).map_or_else(|meters| meters, |points| points * under.pixel);
        let camera = &self.look.view().camera;
        let core = 0.5 * (1.0 + brush.number("hardness"));
        let rim = if under.misses { t::ERROR } else { color };
        ring(ui, camera, view, under.at, under.out, radius, rim);
        ring(ui, camera, view, under.at, under.out, core * radius, color.thin(0.5));
        let parts = self.parts.get();
        let Some(part) = part_of(&parts, &under.object) else {
            return;
        };
        for k in (0..3).filter(|k| self.look.brushes().mirror[*k]) {
            let (mut at, mut ahead) = (
                part.back.point(under.at),
                part.back
                    .point(std::array::from_fn(|i| under.at[i] + under.out[i] * radius)),
            );
            (at[k], ahead[k]) = (-at[k], -ahead[k]);
            let (at, ahead) = (part.place.point(at), part.place.point(ahead));
            if let Some(out) = unit(std::array::from_fn(|i| ahead[i] - at[i])) {
                ring(ui, camera, view, at, out, radius, color.thin(0.35));
            }
        }
    }

    /// The brushes in sight, over the view.
    pub(crate) fn brush_row(&mut self, ui: &mut Ui, view: Rect, top: f32) {
        self.brushing.row = 0.0;
        if !self.brushes() {
            return;
        }
        let mut names = self.look.brushes().kit().names();
        names.truncate(IN_SIGHT);
        let now = self.look.brushes().name().clone();
        if !names.contains(&now) {
            names.push(now.clone());
        }
        let wide: Vec<f32> = names.iter().map(|n| ui.width(n, Face::Plain, t::BODY) + 20.0).collect();
        let (mut x, mut y) = (view.x + 12.0, view.y + top);
        for (name, w) in names.iter().zip(wide) {
            if x + w > view.right() - 12.0 {
                (x, y) = (view.x + 12.0, y + 32.0);
            }
            let r = rect(x, y, w, 28.0);
            if ui.state_button(Id::of(("brush", &**name)), r, name, *name == now) {
                self.look.brushes_mut().take(name);
                ui.again(0.0);
            }
            x += w + 4.0;
        }
        // paint lies in layers, and the button for their panel at the bottom has no name
        if self.look.brushes().kit() == Kit::Paint {
            let w = ui.width("Layers", Face::Plain, t::BODY) + 20.0;
            x += 16.0;
            if x + w > view.right() - 12.0 {
                (x, y) = (view.x + 12.0, y + 32.0);
            }
            let shown = self.is_on("toggle_layers").unwrap_or(false);
            if ui.state_button(Id::of("brush row layers"), rect(x, y, w, 28.0), "Layers", shown) {
                self.go(ui, "toggle_layers");
            }
        }
        self.brushing.row = y + 34.0 - view.y - top;
    }

    /// The settings of the brush in the hand.
    pub(crate) fn brush_strip(&self) -> Option<Strip> {
        if !self.brushes() || self.carries_part() {
            return None;
        }
        let brushes = self.look.brushes();
        let brush = self.brush_now(false);
        let (size, _) = brushes.size();
        let control = |setting: &Setting, value| Control {
            setting: setting.clone(),
            value,
            key: None,
            moves: false,
            typed: false,
        };
        let mut controls = vec![control(size, brush.get(&size.id))];
        let settings = brush_settings().iter().chain(sculpt_settings());
        let mut show = |shown: &dyn Fn(&str) -> bool| {
            let shown = settings.clone().filter(|s| shown(&s.id));
            controls.extend(shown.map(|s| control(s, brush.get(&s.id))));
        };
        match brushes.kit() {
            Kit::Sculpt => {
                // what only some brushes have, they say themselves
                let own = ["height", "pinch", "plane_offset", "auto_smooth", "distance", "sides"];
                let has = |id: &str| brush.get(id) != Value::Null;
                let pulled = pulls(&brush);
                show(&|id| {
                    ["strength", "hardness", "string", "build_up", "front_only"].contains(&id)
                        || own.contains(&id) && has(id)
                        || pulled && id == "connected"
                });
            }
            Kit::Paint => {
                show(&|id| ["strength", "flow", "hardness"].contains(&id));
                controls.extend(paint_settings(&brush).iter().map(|(s, now)| control(s, now.clone())));
            }
        }
        let sides = [("mirror_x", "Mirror X"), ("mirror_y", "Y"), ("mirror_z", "Z")];
        controls.extend(sides.into_iter().zip(brushes.mirror).map(|((id, name), on)| {
            let setting = Setting {
                id: id.into(),
                name: name.into(),
                help: "What the brush does on one side of the object it does on the other too".into(),
                unit: "".into(),
                kind: Kind::Switch,
                default: false.into(),
            };
            control(&setting, on.into())
        }));
        Some(Strip {
            of: Of::Brush,
            title: brushes.name().clone(),
            controls,
        })
    }

    /// A setting of the strip was turned.
    pub(crate) fn set_brush(&mut self, id: &str, value: Value) {
        let brushes = self.look.brushes_mut();
        match set_paint(brushes, id, &value) {
            Ok(false) => {}
            Ok(true) => return,
            Err(why) => return self.desk.tell(&format!("{why:#}"), true),
        }
        let side = ["mirror_x", "mirror_y", "mirror_z"].iter().position(|side| *side == id);
        if let Some(side) = side {
            brushes.mirror[side] = value == Value::Bool(true);
        } else if let Err(why) = brushes.set(id, value) {
            self.desk.tell(&format!("{why:#}"), true);
        }
    }

    /// What the bar below says.
    pub(crate) fn brush_says(&self) -> Option<[String; 2]> {
        if !self.brushes() {
            return None;
        }
        let name = self.look.brushes().name().to_string();
        if self.carries_part() {
            let keys = match self.masked() {
                Some(_) => "Arrows, rings or G, R, S: move, turn, size what is not masked   Escape: put it away",
                None => "Mask with the Mask brush what is to stay. The rest can then be moved, turned and sized",
            };
            return Some([name, keys.into()]);
        }
        Some(if self.brushing.turns.is_some() {
            [
                name,
                "Move the mouse or type a number   Click, Enter: keep   Escape: back".into(),
            ]
        } else if self.brushing.stroke.is_some() {
            [name, "Let go: done   Escape: back".into()]
        } else {
            let does = match self.look.brushes().kit() {
                Kit::Sculpt if self.has_mask_brush() => {
                    "Drag: mask   Ctrl, Shift: free   Ctrl+I: turn round   Alt+M: clear"
                }
                Kit::Sculpt => "Drag: sculpt   Ctrl: the other way   Shift: smooth",
                Kit::Paint => "Drag: paint   Ctrl, Shift: erase",
            };
            let keys = format!(
                "{does}   Ctrl+Shift+Click: a line from the last one   F: size   Shift+F: strength   [ ]: smaller, larger   \
                 Drag beside it: turn the view   Escape: put the brush away"
            );
            [name, keys]
        })
    }
}

/// A mouse presses fully.
fn sample(Passed { at, time, pen }: Passed) -> Sample {
    Sample {
        at: at.map(f64::from),
        pressure: pen.map_or(1.0, |p| p.pressure.into()),
        tilt: pen.map_or([0.0; 2], |p| p.tilt.map(f64::from)),
        turn: pen.map_or(0.0, |p| p.turn.into()),
        time,
    }
}

fn held(setting: &Setting, x: f64) -> f64 {
    match &setting.kind {
        Kind::Number(range) => x.clamp(range.min, range.max),
        _ => x,
    }
}

const SIDES: usize = 48;

fn circle(ui: &mut Ui, c: [f32; 2], r: f32, color: Color, width: f32) {
    let at = |i: usize| {
        let turn = std::f32::consts::TAU * i as f32 / SIDES as f32;
        [c[0] + r * turn.cos(), c[1] + r * turn.sin()]
    };
    for i in 0..SIDES {
        ui.line(at(i), at(i + 1), width, color);
    }
}

/// A circle in the world that faces this way.
pub(crate) fn ring(ui: &mut Ui, camera: &Camera, view: Rect, at: V3, out: V3, radius: f64, color: Color) {
    let beside = if out[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let Some(x) = unit(orrastra_scene::across(beside, out)) else {
        return;
    };
    let y = orrastra_scene::across(out, x);
    let on = |i: usize| {
        let (sin, cos) = (std::f64::consts::TAU * i as f64 / SIDES as f64).sin_cos();
        on_screen(
            camera,
            view,
            std::array::from_fn(|k| at[k] + radius * (x[k] * cos + y[k] * sin)),
        )
    };
    for i in 0..SIDES {
        if let (Some(a), Some(b)) = (on(i), on(i + 1)) {
            ui.line(a, b, 1.5, color);
        }
    }
}
