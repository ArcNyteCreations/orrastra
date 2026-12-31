// SPDX-License-Identifier: GPL-3.0-or-later
//! From what the hand does to the points of a stroke. Goes sample by sample, so it makes no difference how many of them come
//! between two pictures.

use orrastra_scene::{V3, minus, way};

use crate::dabs::{Rules, dot};
use crate::stroke::on_grid;
use crate::{Point, Stroke};

/// Where the hand was at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// In the view, to the right and down, in pixels of a usual screen (points of the window).
    pub at: [f64; 2],
    /// From 0 to 1. A mouse presses fully.
    pub pressure: f64,
    /// How far the pen leans to the right and away on the screen, in degrees.
    pub tilt: [f64; 2],
    /// How far the pen is turned about itself, in degrees.
    pub turn: f64,
    /// In seconds.
    pub time: f64,
}

/// A place on what is painted or sculpted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// In the shape's own space.
    pub at: V3,
    /// Away from the surface there, in the shape's own space.
    pub out: V3,
    /// How large a pixel of the view is there, in meters of the world.
    pub pixel: f64,
}

/// What lies under a place of the view. While a stroke goes on it has to be the surface as it was when the stroke began: with
/// the one that is being changed, what comes out would depend on how quickly pictures are made.
pub trait Surface {
    fn under(&mut self, at: [f64; 2]) -> Option<Touch>;
}

impl<F: FnMut([f64; 2]) -> Option<Touch>> Surface for F {
    fn under(&mut self, at: [f64; 2]) -> Option<Touch> {
        self(at)
    }
}

/// A stroke that is being drawn.
pub struct Laying {
    stroke: Stroke,
    rules: Rules,
    method: Method,
    /// None: its size goes by the view, and is so many pixels.
    radius: Option<f64>,
    pixels: f64,
    string: f64,
    catch_up: bool,
    average: usize,
    rate: f64,
    began: Option<f64>,
    /// The last places of the hand, for their middle.
    lately: Vec<Sample>,
    /// The last places the brush was led through, at most four.
    path: Vec<Sample>,
    /// Where the brush is, on its way along the path. None when it is beside the surface.
    now: Option<(Sample, Touch)>,
    /// How far it is to the next dab, in meters of the world.
    left: f64,
    /// When the last dab was laid that the moving hand laid, and how many an airbrush laid since, at rest.
    laid: f64,
    rested: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Method {
    Space,
    Airbrush,
    Dots,
    Anchored,
    Stamp,
    Line,
}

/// Between two places of the surface that are so many times as far apart as they look, there is a gap: the brush went over an
/// edge to what lies behind.
const GAP: f64 = 12.0;

/// A hand that wasn't seen anywhere new for so long rests, in seconds. Pens and mice tell of themselves far oftener.
const RESTS: f64 = 0.05;

/// So many dabs an airbrush lays in one place. A PC that slept in the middle of a stroke wakes up hours later.
const MOST_AT_REST: u32 = 10_000;

impl Laying {
    /// Begins a stroke like this one, which has no points yet.
    pub fn new(stroke: Stroke) -> Laying {
        let brush = &stroke.brush;
        Laying {
            rules: Rules::of(brush),
            method: match brush.get("method").text() {
                Some("airbrush") => Method::Airbrush,
                Some("dots") => Method::Dots,
                Some("anchored") => Method::Anchored,
                Some("stamp") => Method::Stamp,
                Some("line") => Method::Line,
                _ => Method::Space,
            },
            radius: brush.has("unit", "scene").then(|| brush.number("radius")),
            pixels: brush.number("pixels"),
            string: brush.number("string"),
            catch_up: brush.is("catch_up"),
            average: brush.number("samples") as usize,
            rate: brush.number("rate"),
            began: None,
            lately: vec![],
            path: vec![],
            now: None,
            left: 0.0,
            laid: 0.0,
            rested: 0,
            stroke: Stroke {
                points: vec![],
                ..stroke
            },
        }
    }

    pub fn stroke(&self) -> &Stroke {
        &self.stroke
    }

    /// Where the brush is in the view: behind the hand when the stroke is steadied, with the string between them.
    pub fn brush_at(&self) -> Option<[f64; 2]> {
        self.path.last().map(|s| s.at)
    }

    /// So many points stay as they are. The others can still change with what comes: do nothing yet that can't be taken back.
    pub fn ready(&self) -> usize {
        match self.method {
            Method::Anchored | Method::Stamp | Method::Line => 0,
            // which way the first ones are turned shows only when it goes somewhere
            _ if self.stroke.brush.has("turns", "stroke") && !self.stroke.goes() => 0,
            // and so does how long a tip that isn't round is that way
            _ if !self.is_round() && !self.stroke.goes() => 0,
            _ => self.stroke.points.len(),
        }
    }

    fn is_round(&self) -> bool {
        self.stroke.brush.number("roundness") == 1.0 && self.stroke.brush.number("flatness") == 1.0
    }

    /// The hand was seen here. Gives the first point that is new or another one now.
    pub fn hand(&mut self, sample: Sample, surface: &mut impl Surface) -> usize {
        let numbers = [sample.pressure, sample.turn, sample.time].into_iter();
        if !numbers.chain(sample.at).chain(sample.tilt).all(f64::is_finite) {
            return self.stroke.points.len(); // a driver said nonsense
        }
        let began = *self.began.get_or_insert(sample.time);
        let last = self.lately.last().map_or(0.0, |s| s.time);
        let sample = Sample {
            time: (sample.time - began).max(last),
            ..sample
        };
        let from = self.rest(sample.time, surface);
        self.lately.push(sample);
        if self.lately.len() > self.average {
            self.lately.remove(0);
        }
        let middle = middle(&self.lately);
        match self.method {
            Method::Space | Method::Airbrush => {
                let rested = self.stroke.points.len();
                self.pull(middle, surface);
                self.moved(rested, sample.time);
                from
            }
            Method::Dots => {
                self.path = vec![middle];
                if let Some(touch) = surface.under(middle.at) {
                    self.lay(middle, touch);
                }
                from
            }
            Method::Anchored | Method::Stamp | Method::Line => {
                self.drag(middle, surface);
                0
            }
        }
    }

    /// It is this late, and nothing newer came from the hand: the brush gets to where the hand rests, and an airbrush goes on. To
    /// be said with each picture. Gives the same as [`Laying::hand`].
    pub fn until(&mut self, time: f64, surface: &mut impl Surface) -> usize {
        match self.began {
            Some(began) if time.is_finite() => self.rest(time - began, surface),
            _ => self.stroke.points.len(),
        }
    }

    /// The hand let go: what of the way is still to come, and the stroke.
    pub fn let_go(mut self, surface: &mut impl Surface) -> Stroke {
        if self.goes_on() {
            if let Some(hand) = self.lately.last().copied()
                && (self.string == 0.0 || self.catch_up)
            {
                self.lead(hand, surface);
            }
            self.end(surface);
        }
        self.stroke
    }

    /// Time goes by. Once the hand has rested a moment, the brush goes the last bit of the way too.
    fn rest(&mut self, time: f64, surface: &mut impl Surface) -> usize {
        let from = self.stroke.points.len();
        let moment = self.lately.last().map_or(f64::INFINITY, |s| s.time) + RESTS;
        if self.path.len() > 1 && time >= moment && self.goes_on() {
            self.spray(moment);
            let before = self.stroke.points.len();
            self.end(surface);
            self.path.drain(..self.path.len() - 1);
            self.moved(before, moment);
        }
        self.spray(time);
        from
    }

    /// Dabs of an airbrush where it is, up to this time.
    fn spray(&mut self, time: f64) {
        let each = 1.0 / self.rate;
        if self.method == Method::Airbrush
            && let Some((sample, touch)) = self.now
        {
            while self.rested < MOST_AT_REST {
                // from the last one of the moving hand, or pictures at other moments would add up to other times
                let next = self.laid + each * f64::from(self.rested + 1);
                if next > time {
                    break;
                }
                self.rested += 1;
                self.lay(Sample { time: next, ..sample }, touch);
            }
        }
    }

    /// If the moving brush laid dabs since this point, an airbrush counts anew from now on.
    fn moved(&mut self, from: usize, time: f64) {
        if self.stroke.points.len() > from {
            (self.laid, self.rested) = (time, 0);
        }
    }

    /// The last bit of the way, which nothing comes after.
    fn end(&mut self, surface: &mut impl Surface) {
        if let [.., a, b] = self.path[..] {
            let before = self.path.len().checked_sub(3).map(|i| self.path[i]);
            self.bend([before, Some(a), Some(b), None], surface);
        }
    }

    /// Whether it is laid along the way of the hand.
    fn goes_on(&self) -> bool {
        matches!(self.method, Method::Space | Method::Airbrush)
    }

    /// The hand pulls the brush on its string.
    fn pull(&mut self, hand: Sample, surface: &mut impl Surface) {
        let brush = self.path.last().map(|s| s.at);
        let at = match brush.filter(|_| self.string > 0.0) {
            None => hand.at,
            Some(brush) => {
                let far = apart(brush, hand.at);
                if far <= self.string {
                    return;
                }
                lerp(brush, hand.at, 1.0 - self.string / far)
            }
        };
        self.lead(Sample { at, ..hand }, surface);
    }

    /// The brush goes through this place. The way to it is known only with the next one, so that it can be a smooth one.
    fn lead(&mut self, to: Sample, surface: &mut impl Surface) {
        match self.path.last_mut() {
            None => {
                self.path.push(to);
                self.start(to, surface);
                return;
            }
            Some(last) if apart(last.at, to.at) < 1e-3 => {
                *last = Sample { at: last.at, ..to };
                return;
            }
            _ => {}
        }
        self.path.push(to);
        if let [.., a, b, c] = self.path[..] {
            let before = self.path.len().checked_sub(4).map(|i| self.path[i]);
            self.bend([before, Some(a), Some(b), Some(c)], surface);
        }
        if self.path.len() > 3 {
            self.path.remove(0);
        }
    }

    fn start(&mut self, at: Sample, surface: &mut impl Surface) {
        self.now = surface.under(at.at).map(|touch| (at, touch));
        if let Some((at, touch)) = self.now {
            self.lay(at, touch);
        }
    }

    /// Goes from the second of these places to the third, on a curve that knows the ones around them (Catmull-Rom, by the root
    /// of the distances: it makes no loops).
    fn bend(&mut self, [before, a, b, next]: [Option<Sample>; 4], surface: &mut impl Surface) {
        let (Some(a), Some(b)) = (a, b) else { return };
        let on = |p: [f64; 2], q: [f64; 2]| [2.0 * p[0] - q[0], 2.0 * p[1] - q[1]];
        let p = before.map_or_else(|| on(a.at, b.at), |s| s.at);
        let q = next.map_or_else(|| on(b.at, a.at), |s| s.at);
        let [t0, t1, t2] = [[p, a.at], [a.at, b.at], [b.at, q]].map(|[p, q]| apart(p, q).sqrt().max(1e-6));
        let leaves = |p: [f64; 2], a: [f64; 2], b: [f64; 2], t0: f64, t1: f64| -> [f64; 2] {
            std::array::from_fn(|i| ((a[i] - p[i]) / t0 - (b[i] - p[i]) / (t0 + t1) + (b[i] - a[i]) / t1) * t1)
        };
        let from = leaves(p, a.at, b.at, t0, t1);
        let to = leaves(q, b.at, a.at, t2, t1).map(|x| -x);
        let curve = |t: f64| -> [f64; 2] {
            let (s, u) = (1.0 - t, t * t * (3.0 - 2.0 * t));
            std::array::from_fn(|i| a.at[i] + (b.at[i] - a.at[i]) * u + from[i] * t * s * s - to[i] * t * t * s)
        };
        self.go(a, b, curve, surface);
    }

    /// Goes along a way in the view and lays dabs at their distance.
    fn go(&mut self, a: Sample, b: Sample, curve: impl Fn(f64) -> [f64; 2], surface: &mut impl Surface) {
        let long: f64 = (0..8)
            .map(|i| apart(curve(f64::from(i) / 8.0), curve(f64::from(i + 1) / 8.0)))
            .sum();
        // looked at often enough to see each dab's surroundings, and no oftener: each look is a ray
        let step = self.now.map_or(4.0, |(s, touch)| {
            (self.next(&s, &touch) / touch.pixel.max(1e-12) / 4.0).clamp(1.0, 8.0)
        });
        let pieces = (long / step).ceil().max(1.0);
        let sample = |t: f64| Sample {
            at: curve(t),
            ..between(&a, &b, t)
        };
        let mut last = 0.0;
        for i in 1..=pieces as u64 {
            let t = i as f64 / pieces;
            let to = sample(t);
            let touch = surface.under(to.at);
            let (Some((from, was)), Some(is)) = (self.now, touch) else {
                self.now = touch.map(|touch| (to, touch));
                if let Some(is) = touch {
                    self.lay(to, is); // it came back to the surface
                }
                last = t;
                continue;
            };
            let far = self.far(&was, &is);
            if far > GAP * apart(from.at, to.at) * was.pixel.max(is.pixel) {
                self.lay(to, is);
            } else {
                let mut done = 0.0;
                while done + self.left <= far && far > 0.0 {
                    done += self.left;
                    let t = last + (t - last) * done / far;
                    let at = sample(t);
                    self.lay(at, surface.under(at.at).unwrap_or(is));
                }
                self.left -= far - done;
            }
            self.now = Some((to, is));
            last = t;
        }
    }

    /// Of strokes that are one thing until the hand lets go: it is made anew.
    fn drag(&mut self, hand: Sample, surface: &mut impl Surface) {
        let start = *self.path.first().unwrap_or(&hand);
        // the pen gets lighter as it leaves, and that is no wish
        let hand = Sample {
            pressure: self.path.iter().map(|s| s.pressure).fold(hand.pressure, f64::max),
            ..hand
        };
        self.path = vec![start, hand];
        self.stroke.points.clear();
        match self.method {
            Method::Line => {
                let start = Sample {
                    pressure: hand.pressure,
                    ..start
                };
                self.start(start, surface);
                if apart(start.at, hand.at) > 1e-3 {
                    self.go(start, hand, |t| lerp(start.at, hand.at, t), surface);
                }
            }
            Method::Anchored => {
                let far = apart(start.at, hand.at);
                let Some(touch) = surface.under(start.at).filter(|_| far > 0.0) else {
                    return;
                };
                let turn = -(hand.at[1] - start.at[1]).atan2(hand.at[0] - start.at[0]);
                let sample = Sample {
                    turn: turn.to_degrees(),
                    ..hand
                };
                self.radius = Some(far * touch.pixel);
                self.lay(sample, touch);
            }
            _ => {
                if let Some(touch) = surface.under(hand.at) {
                    self.lay(hand, touch);
                }
            }
        }
    }

    fn radius(&self, touch: &Touch) -> f64 {
        self.radius.unwrap_or(self.pixels * touch.pixel).max(1e-9)
    }

    /// From a dab here to the next one. Finer than a quarter of a pixel nobody sees.
    fn next(&self, sample: &Sample, touch: &Touch) -> f64 {
        let next = self.rules.next(self.radius(touch), sample.pressure);
        next.max(0.25 * touch.pixel).max(1e-9)
    }

    fn far(&self, a: &Touch, b: &Touch) -> f64 {
        let step = way(&self.stroke.world, minus(b.at, a.at));
        dot(step, step).sqrt()
    }

    fn lay(&mut self, sample: Sample, touch: Touch) {
        let points = &self.stroke.points;
        let at = on_grid(touch.at);
        let point = Point {
            at,
            out: orrastra_scene::unit(touch.out).unwrap_or([0.0, 0.0, 1.0]),
            radius: self.radius(&touch),
            apart: self.next(&sample, &touch),
            pressure: sample.pressure,
            tilt: sample.tilt,
            turn: sample.turn,
            time: sample.time.max(points.last().map_or(0.0, |p| p.time)),
        };
        let kept = point.kept(points.first().map_or(at, |p| p.at));
        self.left = self.next(&sample, &touch);
        // so far away that no file could give it back
        if kept.is_sound() {
            self.stroke.points.push(kept);
        }
    }
}

fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn lerp<const N: usize>(a: [f64; N], b: [f64; N], t: f64) -> [f64; N] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// All of it but the place, somewhere between two.
fn between(a: &Sample, b: &Sample, t: f64) -> Sample {
    let mix = |a: f64, b: f64| a + (b - a) * t;
    // a pen turns the short way round
    let turned = b.turn - a.turn - 360.0 * ((b.turn - a.turn) / 360.0).round();
    Sample {
        at: a.at,
        pressure: mix(a.pressure, b.pressure),
        tilt: lerp(a.tilt, b.tilt, t),
        turn: a.turn + turned * t,
        time: mix(a.time, b.time),
    }
}

/// The middle of the last places. The pen's turn is that of the newest: 359 and 1 have no middle.
fn middle(all: &[Sample]) -> Sample {
    let newest = *all.last().expect("one was just added");
    let of = |what: fn(&Sample) -> f64| all.iter().map(what).sum::<f64>() / all.len() as f64;
    if all.len() == 1 {
        return newest;
    }
    Sample {
        at: [of(|s| s.at[0]), of(|s| s.at[1])],
        pressure: of(|s| s.pressure),
        tilt: [of(|s| s.tilt[0]), of(|s| s.tilt[1])],
        ..newest
    }
}
