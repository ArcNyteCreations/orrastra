// SPDX-License-Identifier: GPL-3.0-or-later
//! Sculpting with the hand. The window only notes where the hand goes; the dabs are laid on threads beside it, and the scene gets the
//! stroke as one drag, so the view, the journal and undo follow as with every other tool.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use orrastra_core::{Args, Ask, Camera, Desk, Job, SCULPT, Sculpts, Urgency, chance, sculpted_by};
use orrastra_field::{Change, Gauge, Probe, Shape, ShapeKind};
use orrastra_scene::{Kind, Map, Matrix, Name, Setting, Turn, V3, Value, dot, minus, new_id, unit};
use orrastra_sculpt::{Below, Clay, Sculpting, Strokes, pulls, sculpt_settings};
use orrastra_strokes::{
    Brush, Eye, Laying, Sample, Stroke, Surface, Symmetry, Touch as Place, brush_settings, has_size,
};
use orrastra_tools::{Control, Of, Strip};
use orrastra_ui::{Button, Color, Cursor, Entry, Face, Id, Passed, Rect, Touch, Ui, reckon, rect, theme as t};
use orrastra_view::{Part, Parts};

use crate::Inside;
use crate::grab::part_of;
use crate::overlays::on_screen;
use crate::side::shown_unit;
use crate::view::seen_at;

/// A job lays dabs for so long, then the view shows them and the next one goes on.
const MOMENT: Duration = Duration::from_millis(25);
/// And at most, when it is behind.
const LONGEST: Duration = Duration::from_millis(100);
/// So many points at once, between two looks at the clock.
const PORTION: usize = 2;
/// The brushes in sight; search has all.
const IN_SIGHT: usize = 8;
/// Out of a surface is asked around a place as large as this part of the brush.
const AROUND: f64 = 0.15;
/// The next place under the brush is got ready once it is this part of its radius away from the last one.
const AWAY: f64 = 0.25;
/// A straight stroke this near to an even angle is at that angle, in radians.
const NEARLY: f32 = 0.03;

type Ready = Mutex<Option<(Arc<Shape>, Arc<Gauge>)>>;
/// The shape that no stroke lies on yet, and what its object does to it. Strokes know the same one again.
type Fresh = Mutex<Option<(Arc<Shape>, Turn, Arc<Below>)>>;

#[derive(Default)]
pub(crate) struct Sculpt {
    /// What the brush is over, and what is being found.
    under: Option<(Asked, Option<Under>)>,
    finds: Option<(Asked, Receiver<Option<Under>>)>,
    /// The shape that was asked last, got ready.
    ready: Arc<Ready>,
    fresh: Arc<Fresh>,
    /// The place that is ready for a stroke, or soon is.
    ahead: Option<Ahead>,
    /// A press that isn't a stroke yet: nobody knows what it is on, or the last stroke isn't done.
    press: Option<Press>,
    stroke: Option<Arc<Drawn>>,
    /// When the last stroke was done.
    last: Option<Instant>,
    /// Where the last strokes ended: a straight one goes on from there.
    ends: Vec<End>,
    /// The size or the strength follows the mouse.
    turns: Option<Turns>,
    /// The brushes as they were kept last.
    kept: Option<Sculpts>,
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
}

impl Asked {
    fn same(&self, o: &Asked) -> bool {
        self.at == o.at && self.sight == o.sight && self.wide == o.wide && self.parts.of == o.parts.of
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Sight {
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
    smooths: bool,
    /// A straight one, done with the click.
    line: bool,
}

/// Where a stroke ended, in the space of its object, and where it is kept.
struct End {
    object: Name,
    node: Name,
    id: Name,
    at: V3,
}

/// So many are known: more than that is never undone to draw a line again.
const ENDS: usize = 64;

/// A stroke that is being drawn.
struct Drawn {
    drag: u64,
    object: Name,
    node: Name,
    id: Name,
    /// What the brush goes over, the object's sculpt so far.
    on: Arc<Shape>,
    strokes: Value,
    tiles: Value,
    opacity: f64,
    begins: Stroke,
    place: [Matrix; 2],
    sight: Sight,
    fresh: Arc<Fresh>,
    told: Mutex<Told>,
    laid: Mutex<Option<Laid>>,
    busy: AtomicBool,
    /// Some of it is in the scene.
    asked: AtomicBool,
    /// There is more to do than the last job did.
    more: AtomicBool,
    done: AtomicBool,
}

/// What the hand did that no job has seen yet.
#[derive(Default)]
struct Told {
    samples: VecDeque<Sample>,
    until: f64,
    ended: bool,
    /// Nothing of it stays.
    dropped: bool,
}

/// What is laid so far.
struct Laid {
    /// None once the hand let go.
    laying: Option<Laying>,
    stroke: Stroke,
    surface: Arc<Gauge>,
    hold: Option<Place>,
    below: Arc<Below>,
    before: Clay,
    sculpting: Option<Sculpting>,
    /// So many points of it.
    points: usize,
    /// What it took the last time to make tiles of them and tell the scene.
    showing: Duration,
}

struct Turns {
    strength: bool,
    from: [f32; 2],
    before: f64,
    typed: String,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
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
        let hits = self.parts.hits(from, way, [0.0; 2], |p| p.selectable);
        let (far, part) = hits.first()?;
        let plain = || {
            let at = std::array::from_fn(|k| from[k] + way[k] * far);
            Under {
                object: part.object.clone(),
                at,
                out: way.map(|x| -x),
                pixel: self.sight.pixel(at),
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
        Some(Under {
            object: part.object.clone(),
            at: part.place.point(found.at),
            out: out_in_world(part, found.out),
            pixel: found.pixel,
        })
    }
}

/// What faces out of a shape goes by the turned inverse.
fn out_in_world(part: &Part, out: V3) -> V3 {
    let turn = &part.back.turn;
    let out = std::array::from_fn(|k| (0..3).map(|r| turn[r][k] * out[r]).sum());
    unit(out).unwrap_or([0.0, 0.0, 1.0])
}

/// The shape that the strokes of an object lie on, or will lie on. None while the view shows another one.
fn below(part: &Part, node: &Name, goes_on: bool) -> Option<Arc<Shape>> {
    let shape = part.shape.shape()?;
    if part.node != *node {
        return None;
    }
    match &shape.kind {
        ShapeKind::Changed {
            of,
            change: Change::Tiles { .. },
        } if goes_on => Some(of.clone()),
        _ => Some(shape.clone()),
    }
}

impl Drawn {
    /// Lays what the hand did since the last job, for a moment.
    fn go_on(&self, job: &Arc<Job>, desk: &Desk) -> Result<()> {
        let began = Instant::now();
        let mut laid = lock(&self.laid);
        let now = match laid.as_mut() {
            Some(now) => now,
            None => laid.insert(self.begin(job)?),
        };
        let surface = now.surface.clone();
        let mut seen = self.seen(&surface, &mut now.hold);
        // the surface is the one from before the stroke, so it makes no difference how the samples come
        let mut changed = false;
        while now.laying.is_some() && began.elapsed() < MOMENT {
            let (sample, until, ended) = {
                let mut told = lock(&self.told);
                if told.dropped {
                    return Ok(());
                }
                (told.samples.pop_front(), told.until, told.ended)
            };
            let laying = now.laying.as_mut().expect("just seen");
            if let Some(sample) = sample {
                laying.hand(sample, &mut seen);
                changed = true;
            } else if ended {
                let laying = now.laying.take().expect("just seen");
                now.stroke = laying.let_go(&mut seen);
                changed = true;
                break;
            } else {
                let many = laying.stroke().points.len();
                changed |= laying.until(until, &mut seen) < many || laying.stroke().points.len() != many;
                break;
            }
        }
        seen.probe.check()?;
        drop(seen);
        let ready = match &now.laying {
            Some(laying) => {
                if changed {
                    now.stroke = laying.stroke().clone();
                }
                laying.ready()
            }
            None => now.stroke.points.len(),
        };
        let mut new = changed && ready == 0;
        // behind the hand, no less time goes into dabs than into showing them
        let moment = MOMENT.max(now.showing.min(LONGEST));
        while now.points < ready {
            let to = ready.min(now.points + PORTION);
            let sculpting = match &mut now.sculpting {
                Some(sculpting) => sculpting,
                none => none.insert(Sculpting::new(job, &now.below, &now.before, &now.stroke)?),
            };
            sculpting.lay(&now.stroke, now.points..to)?;
            (now.points, new) = (to, true);
            if began.elapsed() > moment {
                break;
            }
        }
        let shows = Instant::now();
        let all_in = now.points >= ready;
        let told = lock(&self.told);
        let more = !all_in || now.laying.is_some() && (!told.samples.is_empty() || told.ended);
        drop(told);
        self.more.store(more, Ordering::Release);
        if new && !now.stroke.points.is_empty() {
            let (stroke, clay) = if ready == 0 {
                // all of it can still change, so it is laid anew
                let clay = orrastra_sculpt::play(job, &now.below, &now.before, &now.stroke)?;
                (now.stroke.clone(), clay)
            } else {
                let points = now.stroke.points[..now.points].to_vec();
                let stroke = Stroke {
                    points,
                    ..now.stroke.clone()
                };
                (stroke, now.sculpting.as_mut().context("nothing is laid")?.clay()?)
            };
            self.tell(desk, now, &stroke, &clay)?;
            now.showing = shows.elapsed();
        }
        if now.laying.is_none() && all_in {
            self.done.store(true, Ordering::Release);
        }
        Ok(())
    }

    fn begin(&self, job: &Arc<Job>) -> Result<Laid> {
        let strokes = Strokes::read(&self.strokes)?;
        let (below, before) = if strokes.is_empty() {
            let below = self.fresh();
            let none = Clay::on(&below);
            (below, none)
        } else {
            orrastra_sculpt::clay(job, &self.node, &self.on, &strokes, &self.tiles)?
        };
        let surface = if before.is_empty() {
            Gauge::new(&self.on)
        } else {
            let change = before.faded(self.opacity).change(&below);
            let of = self.on.clone();
            Gauge::new(&Shape::new(ShapeKind::Changed { of, change }, &"".into()))
        };
        Ok(Laid {
            laying: Some(Laying::new(self.begins.clone())),
            stroke: self.begins.clone(),
            surface: Arc::new(surface),
            hold: None,
            below,
            before,
            sculpting: None,
            points: 0,
            showing: Duration::ZERO,
        })
    }

    fn fresh(&self) -> Arc<Below> {
        let world = self.begins.world;
        let mut fresh = lock(&self.fresh);
        match &*fresh {
            Some((of, seen, below)) if Arc::ptr_eq(of, &self.on) && *seen == world => below.clone(),
            _ => {
                let below = Arc::new(Below::new(&self.on, &world));
                *fresh = Some((self.on.clone(), world, below.clone()));
                below
            }
        }
    }

    /// Gets ready what the first dab will need, should the hand press here.
    fn look_ahead(&self, job: &Arc<Job>) -> Result<()> {
        let now = self.begin(job)?;
        let (Some(mut laying), Some(sample)) = (now.laying, lock(&self.told).samples.pop_front()) else {
            return Ok(());
        };
        let mut hold = now.hold;
        laying.hand(sample, &mut self.seen(&now.surface, &mut hold));
        let stroke = laying.stroke();
        if stroke.points.is_empty() {
            return Ok(());
        }
        Sculpting::new(job, &now.below, &now.before, stroke)?.look_ahead(stroke)
    }

    fn seen<'a>(&self, surface: &'a Gauge, hold: &'a mut Option<Place>) -> Seen<'a> {
        Seen {
            probe: surface.probe(),
            place: self.place,
            sight: self.sight,
            wide: wide(&self.begins.brush),
            hold: pulls(&self.begins.brush).then_some(hold),
        }
    }

    /// Gives the scene the stroke so far, and the node what it left: so nothing is played again.
    fn tell(&self, desk: &Desk, now: &Laid, stroke: &Stroke, clay: &Clay) -> Result<()> {
        let text = Value::Map(stroke.write()).write_short();
        let mut all = self.strokes.map().cloned().unwrap_or_default();
        all.set(&self.id, text.as_str().into());
        orrastra_sculpt::keep(&self.node, &now.below, &Strokes::read(&Value::Map(all))?, clay);
        let args: [(&str, Value); 4] = [
            ("object", Value::Text(self.object.clone())),
            ("stroke", text.as_str().into()),
            ("id", Value::Text(self.id.clone())),
            ("new", Value::Text(self.node.clone())),
        ];
        let told = lock(&self.told);
        if !told.dropped {
            self.asked.store(true, Ordering::Release);
            desk.ask(Ask {
                id: "sculpt_stroke".into(),
                args: Args(args.into_iter().map(|(k, v)| (Name::from(k), v)).collect::<Map>()),
                drag: Some(self.drag),
            });
        }
        Ok(())
    }
}

impl Inside {
    fn sculpts(&self) -> bool {
        self.look.tool == Some(SCULPT)
    }

    /// What the brush does in the view, when no other tool runs. True while the Sculpt tool has the mouse.
    pub(crate) fn sculpt(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts) -> bool {
        self.stroke_goes_on(ui, view);
        self.keep_brushes(ui);
        if !self.sculpts() {
            self.sculpt.ends.clear();
            return self.sculpt.stroke.is_some();
        }
        if self.turns_brush(ui, view) {
            return true;
        }
        let Some(mouse) = ui.mouse() else { return true };
        let gives_up = ui.key("Escape") || ui.pressed(Button::Right);
        let drawing = self.sculpt.press.is_some() || self.sculpt.stroke.is_some();
        if gives_up {
            if drawing {
                self.drop_stroke();
            } else if !ui.pressed(Button::Right) {
                self.look.tool = None;
                ui.again(0.0);
            }
            return true;
        }
        let smooths = ui.input.shift && !ui.input.ctrl;
        let lines = ui.input.shift && ui.input.ctrl;
        let asked = Asked {
            parts: parts.clone(),
            sight: Sight {
                camera: self.look.view().camera,
                view,
            },
            at: mouse,
            wide: wide(&self.look.sculpts.brush(smooths)),
        };
        let sight = asked.sight;
        if let Some((of, answer)) = &self.sculpt.finds {
            match answer.try_recv() {
                Ok(under) => {
                    self.sculpt.under = Some((of.clone(), under));
                    self.sculpt.finds = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(_) => self.sculpt.finds = None,
            }
        }
        let known = self.sculpt.under.as_ref().filter(|(of, _)| of.same(&asked));
        let known_now = known.is_some();
        if touch.pressed && ui.held(Button::Left) && self.sculpt.press.is_none() {
            let (at, time, pen) = (mouse, ui.input.time, ui.input.pen);
            let line = lines && (self.last_end().is_some() || self.sculpt.stroke.is_some());
            self.sculpt.press = Some(Press {
                answer: known.is_none().then(|| self.finds(&asked)),
                under: known.map(|(_, under)| under.clone()),
                asked: asked.clone(),
                samples: [sample(Passed { at, time, pen })].into(),
                ended: line,
                invert: (ui.input.ctrl && !ui.input.shift) != pen.is_some_and(|p| p.flipped),
                line,
                smooths,
            });
        } else if touch.hover && known.is_none() && self.sculpt.finds.is_none() {
            let answer = self.finds(&asked);
            self.sculpt.finds = Some((asked.clone(), answer));
        }
        if touch.hover && known_now && self.sculpt.press.is_none() && self.sculpt.stroke.is_none() {
            self.look_ahead(&asked, smooths, ui.input.time);
        }
        self.begin_stroke(ui, view, parts);
        if touch.hover || drawing {
            if let Some([from, to]) = self.line_to(&sight, mouse, parts).filter(|_| lines && !drawing) {
                ui.line(from, to, 1.5, t::AMBER);
            }
            self.draw_ring(ui, view, mouse, smooths);
        }
        true
    }

    /// Where the last stroke ended that wasn't undone.
    fn last_end(&self) -> Option<&End> {
        let behind = self.desk.behind(); // the last one may not be in the scene yet
        let is_there = |end: &&End| {
            let node = self.now.scene.nodes().get(&end.node);
            let strokes = node.and_then(|n| n.setting("strokes")?.map());
            behind || strokes.is_some_and(|all| all.get(&end.id).is_some())
        };
        self.sculpt.ends.iter().rev().find(is_there)
    }

    /// A straight stroke, with Ctrl and Shift: from where the last stroke ended to the mouse, in the view. Nearly level, upright or halfway between is
    /// quite so.
    fn line_to(&self, sight: &Sight, mouse: [f32; 2], parts: &Parts) -> Option<[[f32; 2]; 2]> {
        let End { object, at, .. } = self.last_end()?;
        if self.now.active.as_ref() != Some(object) {
            return None;
        }
        let brush = self.look.sculpts.brush(false);
        if pulls(&brush) || !brush.has("method", "space") {
            return None;
        }
        let end = part_of(parts, object)?.place.point(*at);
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
        if ui.held(Button::Left) || self.sculpt.turns.is_some() {
            return;
        }
        let now = &self.look.sculpts;
        let before = self.sculpt.kept.get_or_insert_with(|| now.clone());
        if before != now {
            self.desk.prefer([now.keep(&self.desk.preferences())]);
            before.clone_from(now);
        }
    }

    fn finds(&self, asked: &Asked) -> Receiver<Option<Under>> {
        let (asked, ready) = (asked.clone(), self.sculpt.ready.clone());
        self.work_out(move |_| Ok(asked.look(&ready)))
    }

    /// What a press becomes, once it is known what it is on.
    fn begin_stroke(&mut self, ui: &mut Ui, view: Rect, parts: &Parts) {
        let Some(press) = &mut self.sculpt.press else { return };
        let (time, pen) = (ui.input.time, ui.input.pen);
        let over = press.ended;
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
                    self.sculpt.press = None;
                    return;
                }
            }
        }
        let active = self.now.active.clone().filter(|a| self.is_picked.contains(a));
        match &press.under {
            Some(None) => {
                let ended = press.ended;
                self.sculpt.press = None;
                if !ended {
                    self.turns_with_left(ui, view, parts);
                }
                return;
            }
            Some(Some(under)) if Some(&under.object) != active.as_ref() => {
                // the first click only says which one is meant
                let object = under.object.clone();
                self.sculpt.press = None;
                let text = format!("{} is sculpted now", self.now.scene.label(&object));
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
            Some("flat, so there is nothing to sculpt on: give it a size on every axis")
        } else {
            None
        };
        if let Some(why) = why {
            self.sculpt.press = None;
            let text = format!("{} is {why}", self.now.scene.label(&object));
            self.desk.tell(&text, true);
            return;
        }
        // the last stroke has to be in the scene, and the scene in this picture
        ui.again(0.0);
        if self.sculpt.stroke.is_some() || self.desk.behind() || self.desk.now().version != self.now.version {
            return;
        }
        let Some(ground) = self.ground(&object, &part) else {
            return; // the view is a little behind
        };
        let mut press = self.sculpt.press.take().expect("just seen");
        if press.line
            && let Some(ends) = self.line_to(&press.asked.sight, press.asked.at, parts)
        {
            let time = ui.input.time;
            press.samples = ends.map(|at| sample(Passed { at, time, pen: None })).into();
        }
        ui.drag += 1;
        let drawn = self.drawn(object, &part, ground, press, ui.input.time, (1 << 62) + ui.drag);
        self.sculpt.stroke = Some(Arc::new(drawn));
        self.stroke_job();
    }

    /// What a stroke on this object lies on: its sculpt, where it has one, and the shape below that.
    fn ground(&self, object: &Name, part: &Part) -> Option<(Option<Name>, Arc<Shape>)> {
        let scene = &self.now.scene;
        let node = scene.objects().get(object)?.node()?;
        let goes_on = sculpted_by(scene, object, &part.place.turn);
        let on = below(part, node, goes_on.is_some())?;
        Some((goes_on, on))
    }

    fn drawn(
        &self,
        object: Name,
        part: &Part,
        (goes_on, on): (Option<Name>, Arc<Shape>),
        press: Press,
        until: f64,
        drag: u64,
    ) -> Drawn {
        let setting = |id: &str| {
            let node = self.now.scene.nodes().get(goes_on.as_ref()?)?;
            node.setting(id).cloned()
        };
        let sculpts = &self.look.sculpts;
        let sight = press.asked.sight;
        let mut brush = sculpts.brush(press.smooths);
        if press.line {
            // a hand that is steadied would stop before the end
            for (id, none) in [("string", 0.0), ("samples", 1.0)] {
                let _ = brush.set(id, none.into());
            }
        }
        let [right, _, toward] = sight.camera.axes();
        let seed = (chance() >> 96) as u32;
        let begins = Stroke {
            invert: press.invert && !press.smooths,
            seed,
            symmetry: Symmetry {
                mirror: sculpts.mirror,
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
            node: goes_on.clone().unwrap_or_else(|| new_id(chance())),
            id: new_id(chance()),
            on,
            strokes: setting("strokes").unwrap_or(Value::Null),
            tiles: setting("tiles").unwrap_or(Value::Null),
            opacity: setting("opacity").as_ref().and_then(Value::number).unwrap_or(1.0),
            begins,
            place: [part.place, part.back],
            sight,
            fresh: self.sculpt.fresh.clone(),
            told: Mutex::new(Told {
                samples: press.samples,
                until,
                ended: press.ended,
                dropped: false,
            }),
            laid: Mutex::default(),
            busy: AtomicBool::new(false),
            asked: AtomicBool::new(false),
            more: AtomicBool::new(true),
            done: AtomicBool::new(false),
        }
    }

    /// Gets the place under the brush ready while nobody presses yet, so that a stroke shows at once.
    fn look_ahead(&mut self, asked: &Asked, smooths: bool, time: f64) {
        let Some((_, Some(under))) = &self.sculpt.under else {
            return;
        };
        let object = under.object.clone();
        if self.now.active.as_ref() != Some(&object) || !self.is_picked.contains(&object) {
            return;
        }
        let Some(part) = part_of(&asked.parts, &object).cloned() else {
            return;
        };
        if !has_size(&part.place.turn) || self.desk.behind() {
            return;
        }
        let Some(ground) = self.ground(&object, &part) else {
            return;
        };
        let brush = self.look.sculpts.brush(smooths);
        let radius = wide(&brush).map_or_else(|meters| meters, |points| points * under.pixel);
        let shape = part.shape.shape().expect("it has a ground");
        let is_ready = |ahead: &Ahead| {
            let off = minus(under.at, ahead.at);
            Arc::ptr_eq(&ahead.on, shape)
                && ahead.brush == brush
                && ahead.place == part.place
                && dot(off, off).sqrt() < AWAY * radius
        };
        if self.sculpt.ahead.as_ref().is_some_and(is_ready) {
            return;
        }
        let (at, on, place) = (under.at, shape.clone(), part.place);
        self.sculpt.ahead = Some(Ahead { on, brush, place, at });
        let press = Press {
            answer: None,
            under: None,
            asked: asked.clone(),
            samples: [sample(Passed {
                at: asked.at,
                time,
                pen: None,
            })]
            .into(),
            ended: false,
            invert: false,
            line: false,
            smooths,
        };
        let drawn = self.drawn(object, &part, ground, press, time, 0);
        // one for another place stops the last one, which keeps what it has found
        let work = move |job: &Arc<Job>| drawn.look_ahead(job);
        let name = "Getting ready to sculpt";
        self.desk.jobs().start(name, name, Urgency::Ahead, work, |_| {});
    }

    /// Tells the stroke where the hand went since the last picture.
    fn stroke_goes_on(&mut self, ui: &mut Ui, _: Rect) {
        let Some(stroke) = self.sculpt.stroke.clone() else {
            return;
        };
        if self.sculpt.press.is_none() {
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
            (self.sculpt.stroke, self.sculpt.last) = (None, Some(Instant::now()));
        } else if stroke.done.load(Ordering::Acquire) {
            let end = lock(&stroke.laid)
                .as_ref()
                .and_then(|l| Some(l.stroke.points.last()?.at));
            let (object, node, id) = (stroke.object.clone(), stroke.node.clone(), stroke.id.clone());
            self.sculpt.ends.extend(end.map(|at| End { object, node, id, at }));
            let many = self.sculpt.ends.len().saturating_sub(ENDS);
            self.sculpt.ends.drain(..many);
            (self.sculpt.stroke, self.sculpt.last) = (None, Some(Instant::now()));
        } else if stroke.more.swap(false, Ordering::AcqRel) {
            self.stroke_job();
        }
        ui.again(0.0);
    }

    /// Whether strokes come one after the other. Nobody reads then what the object weighs, and to work that out takes the processors from
    /// the next stroke. Asks to be drawn again once it is over.
    pub(crate) fn is_sculpting(&self, ui: &mut Ui) -> bool {
        const OVER: Duration = Duration::from_secs(1);
        let last = || Some(OVER.saturating_sub(self.sculpt.last?.elapsed()));
        let left = match self.sculpt.stroke {
            Some(_) => OVER,
            None => last().unwrap_or_default(),
        };
        if !left.is_zero() {
            ui.again(left.as_secs_f64());
        }
        !left.is_zero()
    }

    fn stroke_job(&self) {
        let Some(stroke) = self.sculpt.stroke.clone() else {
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

    /// Nothing of the stroke that is being drawn stays.
    fn drop_stroke(&mut self) {
        self.sculpt.press = None;
        if let Some(stroke) = &self.sculpt.stroke {
            lock(&stroke.told).dropped = true;
        }
    }

    /// The keys of the brush: larger and smaller, and its size and strength by the mouse.
    pub(crate) fn sculpt_keys(&mut self, ui: &mut Ui) {
        if !self.sculpts() || self.sculpt.turns.is_some() {
            return;
        }
        for (key, by) in [("[", 1.0 / 1.1), ("]", 1.1)] {
            if ui.key(key) {
                let (setting, size) = self.look.sculpts.size();
                let _ = self.look.sculpts.set(&setting.id, held(setting, size * by).into());
                ui.again(0.0);
            }
        }
        for (key, strength) in [("F", false), ("Shift+F", true)] {
            if let Some(from) = ui.mouse().filter(|m| self.view_area.has(*m))
                && self.sculpt.stroke.is_none()
                && ui.key(key)
            {
                let before = if strength {
                    self.look.sculpts.brush(false).number("strength")
                } else {
                    self.look.sculpts.size().1
                };
                self.sculpt.turns = Some(Turns {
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
        let Some(mut turns) = self.sculpt.turns.take() else {
            return false;
        };
        let (setting, _) = self.look.sculpts.size();
        let (id, setting) = if turns.strength {
            let strength = brush_settings().iter().find(|s| *s.id == *"strength");
            ("strength", strength.expect("every brush has one"))
        } else {
            (&*setting.id, setting)
        };
        if ui.key("Escape") || ui.pressed(Button::Right) {
            let _ = self.look.sculpts.set(id, turns.before.into());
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
        let pixel = self.sculpt.under.as_ref().and_then(|u| Some(u.1.as_ref()?.pixel));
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
        let _ = self.look.sculpts.set(id, held(setting, value).into());
        let (_, size) = self.look.sculpts.size();
        let points = (if in_points || turns.strength && !self.in_meters() {
            size
        } else {
            size / pixel
        }) as f32;
        let strength = self.look.sculpts.brush(false).number("strength") as f32;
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
            self.sculpt.turns = Some(turns);
        }
        true
    }

    fn in_meters(&self) -> bool {
        *self.look.sculpts.size().0.unit == *"m"
    }

    /// The ring on the shape, and where the mirrors have it.
    fn draw_ring(&self, ui: &mut Ui, view: Rect, mouse: [f32; 2], smooths: bool) {
        let brush = self.look.sculpts.brush(smooths);
        let color = match (smooths, ui.input.ctrl) {
            (true, _) => t::VALUE,
            (_, true) => t::CYAN,
            _ => t::AMBER,
        };
        let under = self.sculpt.under.as_ref().and_then(|(_, under)| under.as_ref());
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
        ring(ui, camera, view, under.at, under.out, radius, color);
        ring(ui, camera, view, under.at, under.out, core * radius, color.thin(0.5));
        let parts = self.parts.get();
        let Some(part) = part_of(&parts, &under.object) else {
            return;
        };
        for k in (0..3).filter(|k| self.look.sculpts.mirror[*k]) {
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
        self.sculpt.row = 0.0;
        if !self.sculpts() {
            return;
        }
        let all = orrastra_sculpt::brushes().iter().take(IN_SIGHT);
        let mut names: Vec<Name> = all.filter_map(|b| Some(b.get("name").text()?.into())).collect();
        let now = self.look.sculpts.name().clone();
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
                self.look.sculpts.take(name);
                ui.again(0.0);
            }
            x += w + 4.0;
        }
        self.sculpt.row = y + 34.0 - view.y - top;
    }

    /// The settings of the brush in the hand.
    pub(crate) fn brush_strip(&self) -> Option<Strip> {
        if !self.sculpts() {
            return None;
        }
        let sculpts = &self.look.sculpts;
        let brush = sculpts.brush(false);
        let (size, _) = sculpts.size();
        let usual = brush_settings().iter().chain(sculpt_settings());
        let control = |setting: &Setting, value| Control {
            setting: setting.clone(),
            value,
            key: None,
            moves: false,
            typed: false,
        };
        let shown = ["strength", "hardness", "string", "build_up", "front_only"];
        // what only some brushes have, they say themselves
        let own = ["height", "pinch", "plane_offset", "auto_smooth"];
        let has = |id: &str| brush.get(id) != Value::Null;
        let pulled = pulls(&brush);
        let mut controls = vec![control(size, brush.get(&size.id))];
        controls.extend(
            usual
                .filter(|s| {
                    shown.contains(&&*s.id) || own.contains(&&*s.id) && has(&s.id) || pulled && &*s.id == "connected"
                })
                .map(|s| control(s, brush.get(&s.id))),
        );
        let sides = [("mirror_x", "Mirror X"), ("mirror_y", "Y"), ("mirror_z", "Z")];
        controls.extend(sides.into_iter().zip(sculpts.mirror).map(|((id, name), on)| {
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
            title: sculpts.name().clone(),
            controls,
        })
    }

    /// A setting of the strip was turned.
    pub(crate) fn set_brush(&mut self, id: &str, value: Value) {
        let sculpts = &mut self.look.sculpts;
        let side = ["mirror_x", "mirror_y", "mirror_z"].iter().position(|side| *side == id);
        if let Some(side) = side {
            sculpts.mirror[side] = value == Value::Bool(true);
        } else if let Err(why) = sculpts.set(id, value) {
            self.desk.tell(&format!("{why:#}"), true);
        }
    }

    /// What the bar below says.
    pub(crate) fn sculpt_says(&self) -> Option<[String; 2]> {
        if !self.sculpts() {
            return None;
        }
        let name = self.look.sculpts.name().to_string();
        Some(if self.sculpt.turns.is_some() {
            [
                name,
                "Move the mouse or type a number   Click, Enter: keep   Escape: back".into(),
            ]
        } else if self.sculpt.stroke.is_some() {
            [name, "Let go: done   Escape: back".into()]
        } else {
            let keys = "Drag: sculpt   Ctrl: the other way   Shift: smooth   Ctrl+Shift+Click: a line from the last one   F: size   Shift+F: strength   [ ]: smaller, larger   \
                        Drag beside it: turn the view   Escape: put the brush away";
            [name, keys.into()]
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
