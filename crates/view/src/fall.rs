// SPDX-License-Identifier: GPL-3.0-or-later
//! Lets objects go straight one way until they rest on what is there. It goes by the shapes themselves, not by the boxes around them:
//! looking along the way, each spot of an object has a gap to what is behind it, and the least gap is how far it goes.
//!
//! To find that one, a square around the object is cut in four again and again. Of each square it is known that no gap in it is less
//! than some number, and the squares where it could be the least are looked at first. So a thin leg isn't missed.

use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_field::{Gauge, Probe, Shape};
use orrastra_geometry::Bench;
use orrastra_levels::Levels;
use orrastra_scene::{Matrix, Name, V3, across, dot, minus, onto, plus, unit, way};

use crate::choose::stretch;
use crate::meet::{Least, least};
use crate::parts::{Look, Part, Parts};

/// Which way things go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Toward {
    /// All of them the same way, of length 1.
    Way(V3),
    /// Away from here: from the eye to what is behind them.
    Away(V3),
    /// Each to the surface nearest to its origin.
    Nearest,
}

/// How things fall.
#[derive(Clone, Copy, Debug)]
pub struct Fall {
    pub toward: Toward,
    /// Where nothing else is in the way, or first of all: a plane through the first, facing the second, of length 1.
    pub floor: Option<[V3; 2]>,
    /// What is in the way holds them. Otherwise only the floor does.
    pub lands: bool,
    /// Turned so that their own Z stands on the surface.
    pub tilts: bool,
}

/// What goes as one.
#[derive(Clone, Debug)]
pub struct Faller {
    /// Its parts are these objects'.
    pub objects: Vec<Name>,
    /// What it turns about, and where it is when it has no shape.
    pub origin: V3,
    /// The way of its own Z, of length 1.
    pub up: V3,
}

/// Where one of them comes to rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rest {
    /// How far it goes.
    pub by: V3,
    /// Before that its own Z is turned this way.
    pub up: Option<V3>,
}

/// So many squares are looked at for one thing, and not longer than so.
const SQUARES: usize = 40_000;
const LONGEST: Duration = Duration::from_secs(2);
/// How often the least gap is looked for along another valley at most.
const VALLEYS: u32 = 4;
/// So many rounds of steps are taken from one place. A slanted valley takes any number of them, each a little better than the last, and is
/// followed in another way.
const ROUNDS: u32 = 400;
/// The smallest square is so much smaller than the thing.
const FINEST: f64 = 128.0;
/// What stands in something is lifted out, and may then stand in the next.
const LIFTS: usize = 8;

impl Fall {
    /// Where each of these comes to rest, in the order they were given. Those that are nearer to where they go come first, and the
    /// others land on them. None for one that has nothing to land on.
    pub fn all(&self, parts: &Parts, fallers: &[Faller], bench: &Bench) -> Result<Vec<Option<Rest>>> {
        let moving: HashSet<&Name> = fallers.iter().flat_map(|f| &f.objects).collect();
        let mut there: Vec<(Arc<Part>, [V3; 2])> = vec![];
        if self.lands {
            let still = parts.all.iter().filter(|part| !moving.contains(&part.object));
            there.extend(still.filter_map(|part| Some((part.clone(), room([&**part])?))));
        }
        let mut order: Vec<(f64, usize, Vec<Arc<Part>>)> = fallers
            .iter()
            .enumerate()
            .map(|(i, one)| {
                let own = one.objects.iter().filter_map(|id| parts.places.get(id));
                let own: Vec<Arc<Part>> = own.map(|at| parts.all[*at as usize].clone()).collect();
                let far = match self.toward {
                    Toward::Way(way) => own
                        .iter()
                        .flat_map(|p| p.corners())
                        .map(|c| dot(c, way))
                        .fold(dot(one.origin, way), f64::max),
                    Toward::Away(from) => long(minus(one.origin, from)),
                    Toward::Nearest => 0.0,
                };
                (far, i, own)
            })
            .collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut rests = vec![None; fallers.len()];
        let mut gauges = Gauges::default();
        let many = order.len();
        for (done, (_, i, own)) in order.into_iter().enumerate() {
            bench.job.is_at(done as f32 / many as f32)?;
            let rest = self.one(&fallers[i], &own, &there, &mut gauges, bench)?;
            rests[i] = rest;
            if self.lands {
                let rest = rest.unwrap_or(Rest { by: [0.0; 3], up: None });
                let moved = own.iter().filter_map(|part| part.stood(&rest.matrix(&fallers[i])));
                there.extend(moved.filter_map(|part| Some((Arc::new(part.clone()), room([&part])?))));
            }
        }
        Ok(rests)
    }

    fn one(
        &self,
        one: &Faller,
        own: &[Arc<Part>],
        there: &[(Arc<Part>, [V3; 2])],
        gauges: &mut Gauges,
        bench: &Bench,
    ) -> Result<Option<Rest>> {
        let toward = match self.toward {
            Toward::Way(way) => Some(way),
            Toward::Away(from) => unit(minus(one.origin, from)),
            Toward::Nearest => self.nearest(one.origin, there),
        };
        let Some(toward) = toward else { return Ok(None) };
        let frame = Frame::along(toward);
        let floor = self.floor.and_then(|[at, up]| Floor::of(&frame, at, up));
        let mut own: Vec<Part> = own.iter().map(|p| Part::clone(p)).collect();
        let mut search = Search::new(&frame, one.origin, &own, there, floor, gauges);
        let mut up = None;
        if self.tilts
            && let Some(faces) = search.faces()
        {
            let faces = frame.out(faces);
            let turned = Rest {
                by: [0.0; 3],
                up: Some(faces),
            }
            .matrix(one);
            own = own.iter().filter_map(|part| part.stood(&turned)).collect();
            search = Search::new(&frame, one.origin, &own, there, floor, gauges);
            up = Some(faces);
        }
        let far = search.falls(bench)?;
        Ok(far.map(|far| Rest {
            by: toward.map(|x| x * far),
            up,
        }))
    }

    /// The way to what is nearest to a place, the floor too.
    fn nearest(&self, from: V3, there: &[(Arc<Part>, [V3; 2])]) -> Option<V3> {
        const WAYS: usize = 200;
        let mut best: Option<(f64, V3)> = None;
        if let Some([at, up]) = self.floor {
            let off = dot(minus(from, at), up);
            best = Some((off.abs(), up.map(|x| x * -off.signum())));
        }
        let beside = |[low, high]: &[V3; 2]| {
            let off: V3 = std::array::from_fn(|k| (low[k] - from[k]).max(from[k] - high[k]).max(0.0));
            long(off)
        };
        let mut near: Vec<(f64, &Arc<Part>)> = there.iter().map(|(part, room)| (beside(room), part)).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        // spread evenly over a ball
        let ways = (0..WAYS).map(|i| {
            let z = 1.0 - (2 * i + 1) as f64 / WAYS as f64;
            let (sin, cos) = (i as f64 * 2.399_963_229_728_653).sin_cos();
            let wide = (1.0 - z * z).sqrt();
            [cos * wide, sin * wide, z]
        });
        let ways: Vec<V3> = ways.collect();
        for (beside, part) in near {
            if best.is_some_and(|(far, _)| beside >= far) {
                break;
            }
            let hit = |way: V3| part.hit(from, way, [0.0; 2]).map(|far| (far, way));
            let first = ways
                .iter()
                .filter_map(|way| hit(*way))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some(mut found) = first else { continue };
            let mut step = 0.1;
            while step > 1e-7 {
                let [x, y, _] = Frame::along(found.1).axes;
                let beside = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]].into_iter();
                let tries = beside.filter_map(|[a, b]| {
                    hit(unit(std::array::from_fn(|k| {
                        found.1[k] + (x[k] * a + y[k] * b) * step
                    }))?)
                });
                match tries.min_by(|a, b| a.0.total_cmp(&b.0)).filter(|b| b.0 < found.0) {
                    Some(better) => found = better,
                    None => step /= 2.0,
                }
            }
            if best.is_none_or(|(far, _)| found.0 < far) {
                best = Some(found);
            }
        }
        best.map(|(_, way)| way)
    }
}

fn long(v: V3) -> f64 {
    dot(v, v).sqrt()
}

/// The box around some parts, in the world.
fn room<'a>(parts: impl IntoIterator<Item = &'a Part>) -> Option<[V3; 2]> {
    let corners = parts.into_iter().flat_map(|p| p.corners());
    corners.fold(None, |all: Option<[V3; 2]>, c| {
        let [low, high] = all.unwrap_or([c, c]);
        Some([
            std::array::from_fn(|k| low[k].min(c[k])),
            std::array::from_fn(|k| high[k].max(c[k])),
        ])
    })
}

impl Rest {
    /// From where the thing stands to where it will.
    pub fn matrix(&self, of: &Faller) -> Matrix {
        let Some(up) = self.up else {
            return Matrix::moved(self.by);
        };
        let turn = onto(of.up, up);
        let at = plus(minus(of.origin, way(&turn, of.origin)), self.by);
        Matrix { turn, at }
    }
}

impl Part {
    /// The same, moved.
    fn stood(&self, by: &Matrix) -> Option<Part> {
        let place = by.of(&self.place);
        Some(Part {
            place,
            back: place.back()?,
            origin: by.point(self.origin),
            ..self.clone()
        })
    }
}

/// Axes of which the third is the way things go.
struct Frame {
    axes: [V3; 3],
}

impl Frame {
    fn along(way: V3) -> Frame {
        // straight down keeps X and Y, so that what lies along them stays so to the last digit
        let near = (0..3)
            .min_by(|a, b| way[*a].abs().total_cmp(&way[*b].abs()))
            .unwrap_or(0);
        let one = std::array::from_fn(|k| f64::from(u8::from(k == near)));
        let y = unit(across(way, one)).expect("it is not along that");
        Frame {
            axes: [across(y, way), y, way],
        }
    }

    fn matrix(&self) -> Matrix {
        Matrix {
            turn: self.axes,
            at: [0.0; 3],
        }
    }

    fn out(&self, v: V3) -> V3 {
        std::array::from_fn(|k| (0..3).map(|i| self.axes[i][k] * v[i]).sum())
    }
}

/// How far a plane is along Z at a place: so much, and so much more for each meter of X and Y.
#[derive(Clone, Copy)]
struct Floor {
    at: f64,
    grows: [f64; 2],
    faces: V3,
}

impl Floor {
    /// None when it lies along the way, or faces it from behind.
    fn of(frame: &Frame, at: V3, up: V3) -> Option<Floor> {
        let (at, up) = (way(&frame.axes, at), way(&frame.axes, up));
        (up[2] < -1e-6).then(|| Floor {
            at: dot(at, up) / up[2],
            grows: [-up[0] / up[2], -up[1] / up[2]],
            faces: up,
        })
    }

    fn under(&self, [x, y]: [f64; 2]) -> f64 {
        self.at + self.grows[0] * x + self.grows[1] * y
    }
}

/// The shapes, ready to be asked. Many objects share one.
#[derive(Default)]
struct Gauges(HashMap<usize, Arc<Gauge>>);

impl Gauges {
    fn of(&mut self, shape: &Arc<Shape>) -> Arc<Gauge> {
        // the parts hold on to it, so nothing else can come to lie there
        let gauge = self.0.entry(Arc::as_ptr(shape).addr());
        gauge.or_insert_with(|| Arc::new(Gauge::new(shape))).clone()
    }
}

enum Solid {
    Shape(Arc<Gauge>),
    Mesh(Arc<Levels>),
}

/// Something in the way, or some of what falls, seen along Z.
struct Thing {
    solid: Solid,
    /// From its space to the frame's, and back.
    place: Matrix,
    back: Matrix,
    /// How long a meter along Z is in its space, and how long one can be whichever way it lies.
    long: f64,
    much: f64,
    room: [V3; 2],
}

/// Where something begins along Z.
#[derive(Clone, Copy)]
struct Met {
    z: f64,
    faces: Option<V3>,
    /// It was in the material from the start on.
    inside: bool,
}

impl Thing {
    fn all(part: &Part, frame: &Matrix, gauges: &mut Gauges) -> Vec<Thing> {
        let one = |solid: Solid, place: Matrix, bounds: Vec<[V3; 2]>| {
            let back = place.back()?;
            let along = back.way([0.0, 0.0, 1.0]);
            let corners = bounds
                .iter()
                .flat_map(|ends| (0..8).map(|k| place.point(std::array::from_fn(|i| ends[k >> i & 1][i]))));
            let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
            for c in corners {
                (low, high) = (
                    std::array::from_fn(|k| low[k].min(c[k])),
                    std::array::from_fn(|k| high[k].max(c[k])),
                );
            }
            Some(Thing {
                solid,
                long: long(along),
                much: stretch(&back.turn),
                room: [low, high],
                place,
                back,
            })
        };
        let place = frame.of(&part.place);
        if let Some(shape) = part.shape.shape() {
            let bounds = part.shape.bodies.iter().map(|b| b.bounds).collect();
            return one(Solid::Shape(gauges.of(shape)), place, bounds).into_iter().collect();
        }
        let bodies = part.shape.bodies.iter().filter_map(|b| match &b.look {
            Look::Levels(levels, inner) => {
                let there = inner.as_ref().map_or(place, |inner| place.of(inner));
                let bounds = levels.bounds()?;
                one(Solid::Mesh(levels.clone()), there, vec![bounds])
            }
            Look::Recipe(..) => None,
        });
        bodies.collect()
    }

    fn probe(&self) -> Option<Probe<'_>> {
        match &self.solid {
            Solid::Shape(gauge) => Some(gauge.probe()),
            Solid::Mesh(_) => None,
        }
    }

    /// Whether some of it can be over a square, from `start` on.
    fn is_over(&self, square: &[[f64; 2]; 2], start: f64) -> bool {
        let [low, high] = &self.room;
        (0..2).all(|k| low[k] <= square[1][k] && square[0][k] <= high[k]) && high[2] >= start - 1e-9
    }
}

/// A thing, and what remembers its last answers.
struct Asked<'a> {
    of: &'a Thing,
    probe: Option<Probe<'a>>,
}

/// A mesh is asked for a square so small instead of a spot, so that what stands upright counts too, in meters.
const SPOT: f64 = 1e-9;

impl Asked<'_> {
    /// The first of it at a place from `start` on. What faces away counts from `out` on: something that begins there ends above.
    fn at(&mut self, [x, y]: [f64; 2], start: f64, out: f64) -> Option<Met> {
        let of = self.of;
        if !of.is_over(&[[x - SPOT, y - SPOT], [x + SPOT, y + SPOT]], start) {
            return None;
        }
        let (Some(probe), Solid::Shape(gauge)) = (&mut self.probe, &of.solid) else {
            let Solid::Mesh(levels) = &of.solid else { return None };
            let mut best = None;
            let square = [[x - SPOT, y - SPOT], [x + SPOT, y + SPOT]];
            least(levels, &of.place, &square, [start, out], &mut best);
            return best.map(|Least { at, faces }| Met {
                z: at[2],
                faces,
                inside: false,
            });
        };
        let start = start.max(of.room[0][2] - 1.0);
        let from = of.back.point([x, y, start]);
        let along = of.back.way([0.0, 0.0, 1.0 / of.long]);
        let size = long(minus(gauge.hold()[1], gauge.hold()[0])).min(1e3);
        if probe.value(from) < -1e-8 * size {
            return Some(Met {
                z: start,
                faces: None,
                inside: true,
            });
        }
        let found = probe.hit(from, along, f64::INFINITY)?;
        // the last bit of the way, straight to where it is 0
        let (at, eps) = (
            |far: f64| std::array::from_fn(|k| from[k] + along[k] * far),
            1e-6 * size,
        );
        let mut far = found.far;
        for _ in 0..3 {
            let v = probe.value(at(far));
            let falls = (v - probe.value(at(far - eps))) / eps;
            let step = -v / falls;
            if falls < -1e-3 && step.abs() < eps && far + step >= 0.0 {
                far += step;
            }
        }
        let own = probe.normal(at(far), eps);
        Some(Met {
            z: start + far / of.long,
            faces: Some(of.faces(own)),
            inside: false,
        })
    }

    /// Where the material ends that is at a place, going along Z or, with -1, back. `room` is how far to look.
    fn ends(&mut self, [x, y]: [f64; 2], start: f64, sign: f64) -> f64 {
        const STEPS: usize = 500;
        let Some(probe) = &mut self.probe else { return start };
        let of = self.of;
        let from = of.back.point([x, y, start]);
        let along = of.back.way([0.0, 0.0, sign / of.long]);
        let mut far = 0.0;
        for _ in 0..STEPS {
            let v = probe.distance(std::array::from_fn(|k| from[k] + along[k] * far));
            if v >= 0.0 || far > 1e6 {
                break;
            }
            far += (-v).max(1e-9 * far).max(1e-9);
        }
        start + sign * far / of.long
    }

    /// Nothing of it over a square comes before this, from `start` on, and a spot where that could be. None: there is nothing.
    fn bound(&mut self, square: &[[f64; 2]; 2], start: f64) -> Option<(f64, [f64; 2])> {
        let of = self.of;
        if !of.is_over(square, start) {
            return None;
        }
        let middle = [0, 1].map(|k| (square[0][k] + square[1][k]) / 2.0);
        let Some(probe) = &mut self.probe else {
            let Solid::Mesh(levels) = &of.solid else { return None };
            let mut best = None;
            least(levels, &of.place, square, [start; 2], &mut best);
            return best.map(|Least { at: [x, y, z], .. }| (z, [x, y]));
        };
        let wide = (square[1][0] - square[0][0]).hypot(square[1][1] - square[0][1]) / 2.0 * of.much;
        let mut z = start.max(of.room[0][2]);
        while z <= of.room[1][2] {
            let clear = probe.distance(of.back.point([middle[0], middle[1], z])) - wide;
            if clear <= 0.05 * wide {
                return Some((z, middle));
            }
            z += clear / of.long;
        }
        None
    }
}

impl Thing {
    /// Which way a side faces in the frame.
    fn faces(&self, own: V3) -> V3 {
        let back = &self.back.turn;
        std::array::from_fn(|k| (0..3).map(|i| back[i][k] * own[i]).sum())
    }
}

/// What falls and what is there, seen along the way.
struct Search {
    /// What falls, seen from the other end.
    own: Vec<Thing>,
    there: Vec<Thing>,
    floor: Option<Floor>,
    /// The origin of what falls.
    origin: V3,
    room: [V3; 2],
}

/// One line along the way through what falls.
#[derive(Clone, Copy)]
struct Column {
    at: [f64; 2],
    /// How far it can go here, and what it meets then. None: there is nothing.
    gap: Option<(f64, Option<V3>)>,
    /// All of it stands in something here. That counts only when there is nothing else: a thing that is a hair in a wall is not lifted
    /// over it.
    buried: Option<f64>,
    /// Where the last of its material begins.
    from: f64,
}

/// A part of the square to look at.
struct Square {
    ends: [[f64; 2]; 2],
    /// No gap in it is less.
    least: f64,
    /// What is under it begins no earlier than the first, and what falls ends no later than the second.
    sides: [f64; 2],
    from: f64,
    deep: u32,
}

impl PartialEq for Square {
    fn eq(&self, o: &Square) -> bool {
        self.cmp(o).is_eq()
    }
}

impl Eq for Square {}

impl PartialOrd for Square {
    fn partial_cmp(&self, o: &Square) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Square {
    fn cmp(&self, o: &Square) -> std::cmp::Ordering {
        o.least.total_cmp(&self.least).then(o.deep.cmp(&self.deep)) // the least first
    }
}

impl Search {
    fn new(
        frame: &Frame,
        origin: V3,
        own: &[Part],
        there: &[(Arc<Part>, [V3; 2])],
        floor: Option<Floor>,
        gauges: &mut Gauges,
    ) -> Search {
        let to = frame.matrix();
        let origin = to.point(origin);
        // seen from below, its lowest spot comes first
        let mut from_below = to;
        from_below.turn[2] = to.turn[2].map(|x| -x);
        let own: Vec<Thing> = own
            .iter()
            .flat_map(|part| Thing::all(part, &from_below, gauges))
            .collect();
        let room = own
            .iter()
            .map(|t| &t.room)
            .fold(None, |all: Option<[V3; 2]>, [low, high]| {
                let (low, high) = ([low[0], low[1], -high[2]], [high[0], high[1], -low[2]]);
                let [l, h] = all.unwrap_or([low, high]);
                Some([
                    std::array::from_fn(|k| l[k].min(low[k])),
                    std::array::from_fn(|k| h[k].max(high[k])),
                ])
            });
        let room = room.unwrap_or([origin; 2]);
        // what is beside the way or behind the thing is never asked
        let is_there = |[low, high]: &[V3; 2]| {
            let (middle, half): (V3, V3) = (
                std::array::from_fn(|k| (low[k] + high[k]) / 2.0),
                std::array::from_fn(|k| (high[k] - low[k]) / 2.0),
            );
            let middle = to.point(middle);
            let half: V3 = std::array::from_fn(|r| (0..3).map(|k| (to.turn[r][k] * half[k]).abs()).sum());
            (0..2).all(|k| middle[k] - half[k] <= room[1][k] && room[0][k] <= middle[k] + half[k])
                && middle[2] + half[2] >= room[0][2]
        };
        let there = there.iter().filter(|(_, room)| is_there(room));
        let mut there: Vec<Thing> = there.flat_map(|(part, _)| Thing::all(part, &to, gauges)).collect();
        there.sort_by(|a, b| a.room[0][2].total_cmp(&b.room[0][2]));
        Search {
            own,
            there,
            floor,
            origin,
            room,
        }
    }

    /// Which way the surface faces that is under the middle of the thing, of length 1.
    fn faces(&self) -> Option<V3> {
        let middle = if self.own.is_empty() {
            [self.origin[0], self.origin[1]]
        } else {
            [0, 1].map(|k| (self.room[0][k] + self.room[1][k]) / 2.0)
        };
        let mut there = asked(&self.there);
        // from its top on, or from its middle when it stands deep in something
        let faces = [0.0, 0.5].into_iter().find_map(|part| {
            let from = self.room[0][2] + (self.room[1][2] - self.room[0][2]) * part;
            self.under(&mut there, middle, [from; 2]).0
        });
        let faces = unit(faces?.1?)?;
        Some(if faces[2] > 0.0 { faces.map(|x| -x) } else { faces })
    }

    /// Where the first thing or the floor is at a place, from the first of `starts` on, and how far up one has to go to be out of what
    /// is there all the way to the second.
    fn under(
        &self,
        there: &mut [Asked],
        at: [f64; 2],
        [start, end]: [f64; 2],
    ) -> (Option<(f64, Option<V3>)>, Option<f64>) {
        let hair = 1e-9 * (1.0 + end.abs());
        let (mut best, mut buried) = (None::<(f64, Option<V3>)>, None::<f64>);
        let mut deeper = |z: f64| buried = Some(buried.map_or(z, |b| b.min(z)));
        for thing in there {
            if best.is_some_and(|(z, _)| thing.of.room[0][2] >= z) {
                break; // they are sorted by where they begin
            }
            let mut met = thing.at(at, start, end - hair);
            if met.is_some_and(|m| m.inside) {
                let ends = thing.ends(at, start, 1.0);
                if ends >= end - hair {
                    deeper(thing.ends(at, start, -1.0));
                    continue;
                }
                met = thing.at(at, ends + 1e-7, end - hair).filter(|m| !m.inside);
            }
            if let Some(met) = met.filter(|met| best.is_none_or(|(z, _)| met.z < z)) {
                best = Some((met.z, met.faces));
            }
        }
        if let Some(floor) = self.floor {
            let z = floor.under(at);
            if z < start - hair {
                deeper(z);
            } else if best.is_none_or(|(b, _)| z < b) {
                best = Some((z, Some(floor.faces)));
            }
        }
        (best, buried)
    }

    /// What a line through the thing meets, once the thing went `moved`. None when the line passes it by.
    fn column(&self, own: &mut [Asked], there: &mut [Asked], at: [f64; 2], moved: f64) -> Option<Column> {
        let (from, to) = if own.is_empty() {
            (self.origin[2], self.origin[2])
        } else {
            let mut last: Option<(f64, usize)> = None;
            for (i, thing) in own.iter_mut().enumerate() {
                if let Some(met) = thing.at(at, f64::MIN, f64::MIN)
                    && last.is_none_or(|(z, _)| met.z < z)
                {
                    last = Some((met.z, i));
                }
            }
            let (z, i) = last?;
            let hair = 1e-6 * (self.room[1][2] - self.room[0][2]);
            let mesh = own[i].probe.is_none();
            let ends = if mesh {
                own[i].at(at, z + hair, z + hair).map_or(z, |met| met.z)
            } else {
                own[i].ends(at, z + hair, 1.0)
            };
            // from just under its upper side on: what stands on that is not under it
            (-(ends - hair).max(z), -z)
        };
        let (from, to) = (from + moved, to + moved);
        let (met, buried) = self.under(there, at, [from, to]);
        Some(Column {
            at,
            gap: met.map(|(z, faces)| (z - to, faces)),
            buried: buried.map(|z| z - to),
            from,
        })
    }

    /// Whether it only touches there from the side: a hair to one side the thing ends, and a hair to the other what it would land on.
    fn grazes(&self, own: &mut [Asked], there: &mut [Asked], best: &Column, moved: f64) -> bool {
        let Some((gap, _)) = best.gap else { return false };
        let wide = (0..2).map(|k| self.room[1][k] - self.room[0][k]).fold(0.0, f64::max);
        let hair = (1e-3 * wide).min(1e-5);
        (0..4).any(|i| {
            let (sin, cos) = (std::f64::consts::FRAC_PI_4 * f64::from(i)).sin_cos();
            let [a, b] = [1.0, -1.0].map(|sign| {
                let at = [best.at[0] + cos * hair * sign, best.at[1] + sin * hair * sign];
                self.column(own, there, at, moved)
            });
            let falls = |c: &Column| c.gap.is_none_or(|(g, _)| g > gap + 20.0 * hair);
            match (a, b) {
                (None, Some(c)) | (Some(c), None) => falls(&c),
                _ => false,
            }
        })
    }

    /// How far the thing goes until it rests. None when there is nothing to rest on.
    fn falls(&self, bench: &Bench) -> Result<Option<f64>> {
        let (mut own, mut there) = (asked(&self.own), asked(&self.there));
        let mut moved = 0.0;
        for _ in 0..LIFTS {
            let (best, buried) = self.least(&mut own, &mut there, moved, bench)?;
            let gap = best.and_then(|b| b.gap).map(|g| g.0);
            let Some(gap) = gap.or(buried) else { return Ok(None) };
            moved += gap;
            if gap > -1e-9 {
                break;
            }
        }
        Ok(Some(if moved.abs() < 1e-9 { 0.0 } else { moved }))
    }

    /// The column with the least gap, and how far up it goes where all of it stands in something.
    fn least<'b>(
        &self,
        own: &mut [Asked<'b>],
        there: &mut [Asked<'b>],
        moved: f64,
        bench: &Bench,
    ) -> Result<(Option<Column>, Option<f64>)> {
        let mut found = Found {
            search: self,
            own,
            there,
            moved,
            best: None,
            buried: None,
        };
        if found.own.is_empty() {
            found.look([self.origin[0], self.origin[1]]);
            return Ok((found.best, found.buried));
        }
        let [low, high] = &self.room;
        let size = [0, 1].map(|k| high[k] - low[k]);
        let wide = size[0].max(size[1]).max(1e-9);
        let many = size.map(|s| (s / wide * 4.0).ceil().max(1.0));
        let mut next = BinaryHeap::new();
        for x in 0..many[0] as usize {
            for y in 0..many[1] as usize {
                let end = |x: usize, y: usize| {
                    [
                        low[0] + size[0] * x as f64 / many[0],
                        low[1] + size[1] * y as f64 / many[1],
                    ]
                };
                next.push(Square {
                    ends: [end(x, y), end(x + 1, y + 1)],
                    least: f64::MIN,
                    sides: [f64::MIN, f64::MAX],
                    from: low[2] + moved,
                    deep: 0,
                });
            }
        }
        let (began, mut looked) = (Instant::now(), 0);
        while let Some(square) = next.pop() {
            if found.best_gap().is_some_and(|best| square.least >= best - 1e-12)
                || looked >= SQUARES
                || began.elapsed() > LONGEST
            {
                break;
            }
            looked += 1;
            if looked % 64 == 0 {
                bench.job.check()?;
            }
            let Square {
                ends: [a, b],
                from,
                deep,
                sides,
                ..
            } = square;
            let middle = [0, 1].map(|k| (a[k] + b[k]) / 2.0);
            let seen = found.look(middle);
            // what stands on or in the thing is under none of its material, once it is known where that begins
            let own_from = seen.map_or(from, |c| if deep < 2 { from } else { c.from });
            let half = [0, 1].map(|k| (b[k] - a[k]) / 2.0);
            if half[0].max(half[1]) * 2.0 * FINEST <= wide {
                found.ledge([a, b], sides, from);
                continue;
            }
            for i in 0..4 {
                let low = [0, 1].map(|k| if i >> k & 1 == 0 { a[k] } else { middle[k] });
                let ends = [low, [0, 1].map(|k| if i >> k & 1 == 0 { middle[k] } else { b[k] })];
                if let Some([under, low]) = found.bound(&ends, own_from) {
                    next.push(Square {
                        ends,
                        least: under - low,
                        sides: [under, low],
                        from: own_from,
                        deep: deep + 1,
                    });
                }
            }
        }
        found.closer(wide / FINEST, bench)?;
        Ok((found.best, found.buried))
    }
}

fn asked(all: &[Thing]) -> Vec<Asked<'_>> {
    all.iter().map(|of| Asked { of, probe: of.probe() }).collect()
}

/// The best so far.
struct Found<'a, 'b> {
    search: &'a Search,
    own: &'a mut [Asked<'b>],
    there: &'a mut [Asked<'b>],
    moved: f64,
    best: Option<Column>,
    buried: Option<f64>,
}

impl Found<'_, '_> {
    fn best_gap(&self) -> Option<f64> {
        self.best.and_then(|b| b.gap).map(|g| g.0)
    }

    /// Looks at one place.
    fn look(&mut self, at: [f64; 2]) -> Option<Column> {
        let column = self.search.column(self.own, self.there, at, self.moved)?;
        if let Some(gap) = column.buried {
            self.buried = Some(self.buried.map_or(gap, |b| b.min(gap)));
        }
        if let Some((gap, _)) = column.gap
            && self.best_gap().is_none_or(|best| gap < best)
            && !self.search.grazes(self.own, self.there, &column, self.moved)
        {
            self.best = Some(column);
        }
        Some(column)
    }

    /// What is under a square begins no earlier than the first, and what falls ends no later than the second: no gap is less than that. None when the thing is not there, or nothing is under it.
    fn bound(&mut self, square: &[[f64; 2]; 2], from: f64) -> Option<[f64; 2]> {
        let first = |all: &mut [Asked], start: f64| {
            let bounds = all
                .iter_mut()
                .filter_map(|thing| Some((thing.bound(square, start)?, thing.probe.is_none())));
            bounds.min_by(|a, b| a.0.0.total_cmp(&b.0.0))
        };
        let ((low, spot), exact) = first(self.own, f64::MIN)?;
        let low = -low + self.moved;
        // the lowest corner of a mesh is known to the last digit, and so is where it lands
        if exact {
            self.look(spot);
        }
        let under = first(self.there, from).map(|((z, spot), exact)| {
            if exact {
                self.look(spot);
            }
            z
        });
        let floor = self.search.floor.map(|floor| {
            let at = |i: usize| floor.under([square[i & 1][0], square[i >> 1][1]]);
            (0..4).map(at).fold(f64::MAX, f64::min)
        });
        let under = under.into_iter().chain(floor).min_by(f64::total_cmp)?;
        Some([under, low])
    }

    /// Looks whether the two overlap by a strip in a square, too narrow for the middles of squares to meet it.
    fn ledge(&mut self, [a, b]: [[f64; 2]; 2], [under, low]: [f64; 2], from: f64) {
        const NARROWEST: f64 = 1e-6;
        let less = self.best_gap().unwrap_or(f64::MAX) - 1e-9;
        // whether it is far enough down there, and whether something is far enough up
        let mut falls = |at: [f64; 2]| {
            let all = self.own.iter_mut().filter_map(|thing| thing.at(at, f64::MIN, f64::MIN));
            let z = all.map(|met| met.z).min_by(f64::total_cmp);
            z.is_some_and(|z| under - (self.moved - z) < less)
        };
        let mut holds = |at: [f64; 2]| {
            let (met, _) = self.search.under(self.there, at, [from; 2]);
            met.is_some_and(|(z, _)| z - low < less)
        };
        let corners = [a, [b[0], a[1]], [a[0], b[1]], b];
        let seen = corners.map(|at| (falls(at), holds(at)));
        let of = |want| seen.iter().position(|s| *s == want).map(|i| corners[i]);
        if let Some(both) = of((true, true)) {
            self.look(both);
            return;
        }
        let (Some(one), Some(other)) = (of((true, false)), of((false, true))) else {
            return;
        };
        let on = |share: f64| [0, 1].map(|k| one[k] + (other[k] - one[k]) * share);
        let far = (other[0] - one[0]).hypot(other[1] - one[1]);
        // from one to the other: how far the first goes, and from where on the second is there
        let ends = |is: &mut dyn FnMut([f64; 2]) -> bool, at_first: bool| {
            let (mut low, mut high) = (0.0, 1.0);
            while (high - low) * far > NARROWEST {
                let middle = (low + high) / 2.0;
                if is(on(middle)) == at_first {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            (low + high) / 2.0
        };
        let (last, first) = (ends(&mut falls, true), ends(&mut holds, false));
        if last > first {
            self.look(on((last + first) / 2.0));
        }
    }

    /// From the best place found so far on to where the gap is least, to the last digit.
    fn closer(&mut self, wide: f64, bench: &Bench) -> Result<()> {
        let began = Instant::now();
        self.around(wide, bench)?;
        // a rim or two crossing edges make a valley with steep sides, which steps get stuck in: along it, and across it at each place
        let far = 4.0 * wide;
        for round in 0..VALLEYS {
            let Some(best) = self.best.filter(|_| began.elapsed() < LONGEST) else {
                break;
            };
            bench.job.check()?;
            let before = self.best_gap();
            let (sin, cos) = (0.3 + 1.1 * f64::from(round)).sin_cos();
            let end = 1e-11 * (1.0 + wide);
            least_on([-far, far], 1e-6 * far, |t| {
                if began.elapsed() > LONGEST || bench.job.stopped() {
                    return f64::MAX;
                }
                least_on([-far, far], end, |s| {
                    let at = [best.at[0] + cos * t - sin * s, best.at[1] + sin * t + cos * s];
                    let gap = self.look(at).and_then(|c| c.gap);
                    gap.map_or(f64::MAX, |g| g.0)
                })
            });
            if self.best_gap() >= before.map(|b| b - 1e-10) {
                return Ok(());
            }
        }
        self.around(1e-4 * wide, bench)
    }

    /// Goes on in steps to any side for as long as that is better, and then in shorter ones.
    fn around(&mut self, wide: f64, bench: &Bench) -> Result<()> {
        let mut step = wide;
        let (mut round, mut missed) = (0, 0);
        while step > 1e-11 * (1.0 + wide)
            && round < ROUNDS
            && let Some(best) = self.best
        {
            // each time another way: a ridge can be narrow
            round += 1;
            bench.job.check()?;
            let before = self.best_gap();
            for i in 0..8 {
                let (sin, cos) = (f64::from(i) * std::f64::consts::FRAC_PI_4 + f64::from(round) * 0.618).sin_cos();
                self.look([best.at[0] + cos * step, best.at[1] + sin * step]);
            }
            if self.best_gap() < before.map(|b| b - 1e-13) {
                missed = 0;
                continue;
            }
            missed += 1;
            if missed >= 2 {
                (step, missed) = (step / 2.0, 0);
            }
        }
        Ok(())
    }
}

/// The least of what has one valley between two ends, by golden sections. `f64::MAX` is where there is nothing: it is then looked for nearer to 0.
fn least_on([mut low, mut high]: [f64; 2], end: f64, mut of: impl FnMut(f64) -> f64) -> f64 {
    const SHARE: f64 = 0.618_033_988_749_894_9;
    let (mut a, mut b) = (high - SHARE * (high - low), low + SHARE * (high - low));
    let (mut at_a, mut at_b) = (of(a), of(b));
    while high - low > end {
        let nothing = at_a == f64::MAX && at_b == f64::MAX;
        if if nothing { a + b > 0.0 } else { at_a < at_b } {
            (high, b, at_b) = (b, a, at_a);
            a = high - SHARE * (high - low);
            at_a = of(a);
        } else {
            (low, a, at_a) = (a, b, at_b);
            b = low + SHARE * (high - low);
            at_b = of(b);
        }
    }
    at_a.min(at_b)
}
