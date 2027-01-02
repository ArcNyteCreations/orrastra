// SPDX-License-Identifier: GPL-3.0-or-later
//! Shapes bent, twisted, pulled long and laid along curves. A place in the deformed shape is taken back to where it was, and the
//! shape is measured there.

use std::sync::Arc;

use crate::Tree;
use crate::flow::{Flow, FlowSection};
use crate::sweep::{beside, outward};
use crate::vec3::{add, cross, dot, long, scale, sub, unit};

type P3 = [f64; 3];

/// Axes are 0, 1 and 2 for X, Y and Z, angles are radians.
#[derive(Clone, Debug, PartialEq)]
pub enum Deform {
    /// `axis` is bent toward another one, on a circle of this radius. Below 0 it goes the other way.
    Bend { axis: usize, toward: usize, radius: f64 },
    /// So much for each meter.
    Twist { axis: usize, rate: f64 },
    /// How much wider it gets with each meter. 1: twice as wide after a meter.
    Taper { axis: usize, rate: f64 },
    /// Longer along the axis, and so much wider across it.
    Stretch { axis: usize, along: f64, across: f64 },
    /// Moved toward an axis in waves that run along another one.
    Wave {
        axis: usize,
        toward: usize,
        height: f64,
        length: f64,
        phase: f64,
    },
    /// As the points of a cage around it are moved: 2 to 4 along each side, X the fastest.
    Cage {
        low: P3,
        high: P3,
        counts: [usize; 3],
        moved: Vec<P3>,
    },
    /// `axis` follows a line of points and goes straight on past its ends.
    Curve { axis: usize, points: Vec<P3> },
    /// Across the axis, moved, sized and turned as these say, and smoothly so between them. Beyond the first and the last as there.
    /// What is sized and turned stays where it is at `middle`. `square`: whether it begins and ends without a slope.
    Flow {
        axis: usize,
        middle: [f64; 2],
        sections: Vec<FlowSection>,
        square: [bool; 2],
    },
    /// The surface pushed out and in by noise.
    Noise {
        height: f64,
        scale: f64,
        octaves: u32,
        seed: i64,
    },
    /// The surface pushed out where a picture is bright. Seen along an axis it covers this many meters around the middle.
    Picture {
        height: f64,
        picture: Arc<Heights>,
        wide: f64,
        axis: usize,
    },
}

/// A picture as heights from 0 to 1, row by row from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Heights {
    pub wide: usize,
    pub all: Vec<f32>,
}

/// A deform made ready to measure through.
#[derive(Debug)]
pub(crate) struct Deformed {
    pub of: Deform,
    pub legs: Vec<Leg>,
    pub flow: Option<Flow>,
    tree: Tree,
    /// Of a curve: how sharply it turns at most. Of a cage: how much two moves can differ for each meter. Of what pushes the
    /// surface: how steep it is.
    pub much: f64,
    /// How steep what pushes the surface can really be.
    pub steep: f64,
    /// Of a curve: the widest angle between two legs.
    corner: f64,
}

/// One straight part of a curve.
#[derive(Debug)]
pub(crate) struct Leg {
    pub at: P3,
    /// Along it, and two across.
    pub axes: [P3; 3],
    pub long: f64,
    pub before: f64,
}

/// Two legs of a curve are as near as each other when this part of the way is all that differs.
const SAME: f64 = 1e-9;

/// The two axes beside one, in the order that keeps them right-handed.
fn others(axis: usize) -> [usize; 2] {
    [(axis + 1) % 3, (axis + 2) % 3]
}

/// How far from this axis something in a box can be.
fn off_axis(axis: usize, low: P3, high: P3) -> f64 {
    let [u, v] = others(axis).map(|k| low[k].abs().max(high[k].abs()));
    long([u, v, 0.0])
}

/// How much the slope `c` across a plane can lengthen something in it.
fn sheared(c: f64) -> f64 {
    0.5 * (c.abs() + (c * c + 4.0).sqrt())
}

impl Deformed {
    pub fn new(of: &Deform) -> Deformed {
        let mut made = Deformed {
            of: of.clone(),
            legs: vec![],
            flow: None,
            tree: Tree::default(),
            much: 0.0,
            steep: 0.0,
            corner: 0.0,
        };
        match of {
            Deform::Curve { points, .. } => made.follow(points),
            Deform::Flow {
                middle,
                sections,
                square,
                ..
            } => made.flow = Some(Flow::new(*middle, sections, *square)),
            Deform::Cage {
                low,
                high,
                counts,
                moved,
            } => {
                let at = |i: [usize; 3]| moved[(i[2] * counts[1] + i[1]) * counts[0] + i[0]];
                // the bound the old app reckoned with, which decides how often it is gone back; and a true one
                let (mut old, mut most) = (0.0, 0.0);
                for k in 0..3 {
                    let (mut one, mut far) = (0f64, 0f64);
                    for i in 0..counts.iter().product() {
                        let i = [i % counts[0], i / counts[0] % counts[1], i / counts[0] / counts[1]];
                        if i[k] + 1 < counts[k] {
                            let mut next = i;
                            next[k] += 1;
                            let d = sub(at(next), at(i));
                            one = d.iter().fold(one, |a, x| a.max(x.abs()));
                            far = far.max(long(d));
                        }
                    }
                    let by = (counts[k] - 1) as f64 / (high[k] - low[k]);
                    old += (by * one).powi(2);
                    most += (by * far).powi(2);
                }
                (made.much, made.steep) = (f64::sqrt(old), f64::sqrt(most));
            }
            Deform::Noise { scale, octaves, .. } => {
                let (mut size, mut all, mut slope) = (1.0, 0.0, 0.0);
                for o in 0..*octaves {
                    all += size;
                    slope += size * f64::from(1u32 << o) / scale;
                    size *= 0.5;
                }
                made.much = slope * 1.5 * 3f64.sqrt() / all;
                // the fade is at most 1.875 steep, and two corners differ by at most 2
                made.steep = slope * 3.75 * 3f64.sqrt() / all;
            }
            Deform::Picture { picture, wide, .. } => {
                let (w, h) = (picture.wide, picture.all.len() / picture.wide);
                let at = |x: usize, y: usize| f64::from(picture.all[y * w + x]);
                let (mut across, mut down) = (0f64, 0f64);
                for y in 0..h {
                    for x in 0..w {
                        if x + 1 < w {
                            across = across.max((at(x + 1, y) - at(x, y)).abs());
                        }
                        if y + 1 < h {
                            down = down.max((at(x, y + 1) - at(x, y)).abs());
                        }
                    }
                }
                let (x, y) = (across * (w - 1) as f64 / wide, down * (h - 1) as f64 / wide);
                made.much = (x * x + y * y).sqrt();
                made.steep = made.much;
            }
            _ => {}
        }
        made
    }

    fn follow(&mut self, points: &[P3]) {
        let mut before = 0.0;
        for two in points.windows(2) {
            let way = sub(two[1], two[0]);
            let long = long(way);
            let z = scale(way, 1.0 / long.max(1e-12));
            let x = match self.legs.last() {
                None => {
                    let up = if z[2].abs() < 0.9 {
                        [0.0, 0.0, 1.0]
                    } else {
                        [1.0, 0.0, 0.0]
                    };
                    unit(cross(up, z))
                }
                Some(leg) => {
                    let x = leg.axes[1];
                    let flat = sub(x, scale(z, dot(x, z)));
                    let turn = libm::acos(dot(leg.axes[0], z).clamp(-1.0, 1.0));
                    self.much = self.much.max(turn / (0.5 * (leg.long + long)).max(1e-12));
                    self.corner = self.corner.max(turn);
                    if dot(flat, flat) > 1e-24 { unit(flat) } else { x }
                }
            };
            self.legs.push(Leg {
                at: two[0],
                axes: [z, x, cross(z, x)],
                long,
                before,
            });
            before += long;
        }
        let boxes: Vec<_> = points
            .windows(2)
            .map(|two| {
                outward(
                    std::array::from_fn(|i| two[0][i].min(two[1][i])),
                    std::array::from_fn(|i| two[0][i].max(two[1][i])),
                )
            })
            .collect();
        self.tree = Tree::new(&boxes, &|| Ok(())).expect("nothing stops it");
    }

    /// How far it moves a surface out or in after all, at most.
    pub fn height(&self) -> f64 {
        match &self.of {
            Deform::Noise { height, .. } | Deform::Picture { height, .. } => height.abs(),
            _ => 0.0,
        }
    }

    /// Whether it pushes the surface in and out instead of moving places.
    pub fn pushes(&self) -> bool {
        matches!(self.of, Deform::Noise { .. } | Deform::Picture { .. })
    }

    /// How much slower the value grows away from a surface that was pushed.
    pub fn slows(&self) -> f64 {
        match &self.of {
            Deform::Noise { height, .. } | Deform::Picture { height, .. } => 1.0 + height.abs() * self.much,
            _ => 1.0,
        }
    }

    /// How many times farther than the value says the surface of a shape in this box may move when it is made thicker: the value is
    /// for the way that got shortest, and others got longer. Round the middle of a bend that never ends, so this stops somewhere.
    pub fn slows_in(&self, [low, high]: [P3; 2]) -> f64 {
        if let Deform::Curve { axis, .. } = &self.of {
            // the outside of a turn is longer, and around a corner it goes on until it meets the next leg
            let off = 1.25 * off_axis(*axis, low, high);
            return (1.0 + self.much * off) / ((1.0 - self.much * off).max(0.1) * libm::cos(self.corner).max(0.05));
        }
        const MANY: usize = 4;
        let (mut most, mut longer) = (1f64, 1f64);
        for i in 0..(MANY + 1).pow(3) {
            let part = [i % (MANY + 1), i / (MANY + 1) % (MANY + 1), i / (MANY + 1).pow(2)];
            let q: P3 = std::array::from_fn(|k| low[k] + part[k] as f64 / MANY as f64 * (high[k] - low[k]));
            let grows = self.grows(q);
            longer = longer.max(grows);
            most = most.max(self.back(self.there(q), 0.0, &mut |_, _| {})[1] * grows);
        }
        if let Deform::Bend { toward, radius, .. } = &self.of {
            // it gets slower toward the middle, and what is made thicker grows that way
            let past = 0.25 * (high[*toward] - low[*toward]);
            let far = (low[*toward] - past - radius)
                .max(radius - high[*toward] - past)
                .max(0.0);
            most = most.max(radius.abs() / far * longer);
        }
        most.min(1e3)
    }

    /// From where the places at most `d` away from `p` come: calls `each` with places and how far around them the rest lies.
    /// The first is where `p` itself comes from. Gives the least and the most that distances got longer.
    pub fn back(&self, p: P3, d: f64, each: &mut dyn FnMut(P3, f64)) -> [f64; 2] {
        match &self.of {
            Deform::Bend { axis, toward, radius } => {
                let (r, side) = (*radius, radius.signum());
                let (a, t) = (p[*axis], p[*toward]);
                let far = (a * a + (r - t) * (r - t)).sqrt();
                let on = libm::atan2(a * side, (r - t) * side) * r;
                let most = |far: f64| (r.abs() / far.max(1e-12)).max(1.0);
                let stretch = [most(far + d), most(far - d)];
                let mut q = p;
                (q[*axis], q[*toward]) = (on, r - side * far);
                each(q, d * stretch[1]);
                // behind the middle its two ends meet
                if d > 0.0 && (r - t) * side < d && a.abs() < d {
                    q[*axis] = on - 2.0 * std::f64::consts::PI * r.abs() * on.signum();
                    each(q, d * stretch[1]);
                }
                stretch
            }
            Deform::Twist { axis, rate } => {
                let [u, v] = others(*axis);
                let (sin, cos) = libm::sincos(-rate * p[*axis]);
                let mut q = p;
                (q[u], q[v]) = (cos * p[u] - sin * p[v], sin * p[u] + cos * p[v]);
                let far = (p[u] * p[u] + p[v] * p[v]).sqrt();
                let stretch = [(far - d).max(0.0), far + d].map(|r| sheared(rate * r));
                each(q, d * stretch[1]);
                stretch
            }
            Deform::Taper { axis, rate } => {
                let [u, v] = others(*axis);
                let wide = |along: f64| (1.0 + rate * along).max(0.05);
                let far = (p[u] * p[u] + p[v] * p[v]).sqrt();
                let at = |s: f64, far: f64| (sheared(rate * far / (s * s)) * (1.0 / s).max(1.0)).max(1.0 / s);
                let s = wide(p[*axis]);
                let mut q = p;
                (q[u], q[v]) = (p[u] / s, p[v] / s);
                let ends = [wide(p[*axis] - d), wide(p[*axis] + d)];
                let stretch = [
                    at(ends[0].max(ends[1]), (far - d).max(0.0)),
                    at(ends[0].min(ends[1]), far + d),
                ];
                each(q, d * stretch[1]);
                stretch
            }
            Deform::Stretch { axis, along, across } => {
                let by: P3 = std::array::from_fn(|i| if i == *axis { *along } else { *across });
                let stretch = (1.0 / along).max(1.0 / across);
                each(std::array::from_fn(|i| p[i] / by[i]), d * stretch);
                [stretch; 2]
            }
            Deform::Wave {
                axis,
                toward,
                height,
                length,
                phase,
            } => {
                let w = 2.0 * std::f64::consts::PI / length;
                let mut q = p;
                q[*toward] -= height * libm::sin(w * p[*axis] + phase);
                let stretch = sheared(height * w);
                each(q, d * stretch);
                [stretch; 2]
            }
            Deform::Cage { .. } => {
                let old = self.much.min(0.9);
                let (mut q, mut reach) = (p, 1.0);
                for _ in 0..if old > 0.5 { 12 } else { 6 } {
                    q = sub(p, self.moved(q));
                    reach = 1.0 + self.steep * reach;
                }
                each(q, d * reach);
                [1.0 / (1.0 - old); 2]
            }
            Deform::Curve { axis, .. } => self.back_along(*axis, p, d, each),
            Deform::Flow { axis, .. } => {
                let ([u, v], flow) = (others(*axis), self.flow());
                let here = flow.at(p[*axis]);
                let mut q = p;
                [q[u], q[v]] = here.back([p[u], p[v]]);
                let stretch = flow.stretch(&here, here.off([p[u], p[v]]), d);
                each(q, d * stretch[1]);
                stretch
            }
            Deform::Noise { .. } | Deform::Picture { .. } => {
                each(p, d);
                [1.0; 2]
            }
        }
    }

    /// Of a flow, which has it.
    fn flow(&self) -> &Flow {
        self.flow.as_ref().expect("a flow is made with it")
    }

    /// How far a place is from a leg, and where on the straight shape it comes from.
    fn on_leg(&self, i: usize, axis: usize, p: P3) -> (f64, P3) {
        let leg = &self.legs[i];
        let to = sub(p, leg.at);
        let on = dot(to, leg.axes[0]).clamp(
            if i == 0 { f64::NEG_INFINITY } else { 0.0 },
            if i + 1 == self.legs.len() {
                f64::INFINITY
            } else {
                leg.long
            },
        );
        let off = sub(to, scale(leg.axes[0], on));
        let [u, v] = others(axis);
        let mut q = [0.0; 3];
        (q[axis], q[u], q[v]) = (leg.before + on, dot(off, leg.axes[1]), dot(off, leg.axes[2]));
        (dot(off, off).sqrt(), q)
    }

    fn back_along(&self, axis: usize, p: P3, d: f64, each: &mut dyn FnMut(P3, f64)) -> [f64; 2] {
        let last = self.legs.len() - 1;
        let mut best = (f64::INFINITY, 0, [0.0; 3]);
        let mut look = |i: usize| {
            let (far, q) = self.on_leg(i, axis, p);
            // around a corner two legs are as near: always the same one, however it is rounded
            let as_near = SAME * far;
            if far < best.0 - as_near || far <= best.0 + as_near && i < best.1 {
                best = (far, i, q);
            }
            best.0 * (1.0 + 2.0 * SAME)
        };
        // the ends go on without an end, past their boxes
        let near = look(0).min(look(last)).next_up();
        let how_far = |low: [f32; 3], high: [f32; 3]| beside(p, low.map(f64::from), high.map(f64::from));
        self.tree.search(near, how_far, |i, _| look(i as usize).next_up());
        let (far, first, q) = best;
        let stretch = [(far - d).max(0.0), far + d].map(|far| 1.0 / (1.0 - self.much * far).max(0.1));
        each(q, d);
        if d > 0.0 {
            // the legs that are the nearest for some place around here: each one, or all in one ball when there are many
            let most = far * (1.0 + 2.0 * SAME) + 2.0 * d;
            let (mut all, mut low, mut high) = (vec![], q, q);
            let mut take = |i: usize| {
                let (off, q) = self.on_leg(i, axis, p);
                if i != first && off <= most {
                    low = std::array::from_fn(|k| low[k].min(q[k]));
                    high = std::array::from_fn(|k| high[k].max(q[k]));
                    all.push(q);
                }
                most.next_up()
            };
            self.tree.search(most.next_up(), how_far, |i, _| take(i as usize));
            for i in [0, last] {
                take(i);
            }
            if all.len() > 4 {
                each(scale(add(low, high), 0.5), d + 0.5 * long(sub(high, low)));
            } else {
                all.into_iter().for_each(|q| each(q, d));
            }
        }
        stretch
    }

    /// How far a place on the straight shape is moved by the cage.
    fn moved(&self, q: P3) -> P3 {
        let Deform::Cage {
            low,
            high,
            counts,
            moved,
        } = &self.of
        else {
            return [0.0; 3];
        };
        let parts: [[f64; 4]; 3] = std::array::from_fn(|k| {
            let t = ((q[k] - low[k]) / (high[k] - low[k])).clamp(0.0, 1.0);
            let s = 1.0 - t;
            match counts[k] {
                2 => [s, t, 0.0, 0.0],
                3 => [s * s, 2.0 * s * t, t * t, 0.0],
                _ => [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t],
            }
        });
        let mut all = [0.0; 3];
        for (i, by) in moved.iter().enumerate() {
            let [x, y, z] = [i % counts[0], i / counts[0] % counts[1], i / counts[0] / counts[1]];
            all = add(all, scale(*by, parts[0][x] * parts[1][y] * parts[2][z]));
        }
        all
    }

    /// What a value becomes where the surface is pushed: the least and the most of it at most `d` away from `p`.
    pub fn pushed(&self, p: P3, d: f64, [low, high]: [f64; 2]) -> [f64; 2] {
        let (height, at, least) = match &self.of {
            Deform::Noise {
                height,
                scale,
                octaves,
                seed,
            } => {
                let (mut size, mut all, mut h) = (1.0, 0.0, 0.0);
                for o in 0..*octaves {
                    let by = f64::from(1u32 << o) / scale;
                    h += size * noise(crate::vec3::scale(p, by), seed + 17 * i64::from(o));
                    all += size;
                    size *= 0.5;
                }
                (*height, h / all, -1.0)
            }
            Deform::Picture {
                height,
                picture,
                wide,
                axis,
            } => {
                let [u, v] = [[1, 2], [0, 2], [0, 1]][*axis].map(|k| (p[k] / wide + 0.5).clamp(0.0, 1.0));
                (*height, picture.at(u, v), 0.0)
            }
            _ => return [low, high],
        };
        if height == 0.0 {
            return [low, high];
        }
        let push = [(at - self.steep * d).max(least), (at + self.steep * d).min(1.0)].map(|h| h * height);
        let by = self.slows();
        [(low - push[0].max(push[1])) / by, (high - push[0].min(push[1])) / by]
    }

    /// Where a place of the straight shape goes.
    fn there(&self, q: P3) -> P3 {
        let mut p = q;
        match &self.of {
            Deform::Bend { axis, toward, radius } => {
                let (sin, cos) = libm::sincos(q[*axis] / radius);
                let r = radius - q[*toward];
                (p[*axis], p[*toward]) = (r * sin, radius - r * cos);
            }
            Deform::Twist { axis, rate } => {
                let [u, v] = others(*axis);
                let (sin, cos) = libm::sincos(rate * q[*axis]);
                (p[u], p[v]) = (cos * q[u] - sin * q[v], sin * q[u] + cos * q[v]);
            }
            Deform::Taper { axis, rate } => {
                let s = (1.0 + rate * q[*axis]).max(0.05);
                others(*axis).into_iter().for_each(|k| p[k] *= s);
            }
            Deform::Stretch { axis, along, across } => {
                (0..3).for_each(|k| p[k] *= if k == *axis { *along } else { *across });
            }
            Deform::Wave {
                axis,
                toward,
                height,
                length,
                phase,
            } => p[*toward] += height * libm::sin(2.0 * std::f64::consts::PI / length * q[*axis] + phase),
            Deform::Cage { .. } => p = add(q, self.moved(q)),
            Deform::Curve { axis, .. } => {
                let [u, v] = others(*axis);
                let i = self.legs.partition_point(|leg| leg.before <= q[*axis]);
                let leg = &self.legs[i.clamp(1, self.legs.len()) - 1];
                let on = scale(leg.axes[0], q[*axis] - leg.before);
                let off = add(scale(leg.axes[1], q[u]), scale(leg.axes[2], q[v]));
                p = add(leg.at, add(on, off));
            }
            Deform::Flow { axis, .. } => {
                let [u, v] = others(*axis);
                [p[u], p[v]] = self.flow().at(q[*axis]).there([q[u], q[v]]);
            }
            Deform::Noise { .. } | Deform::Picture { .. } => {}
        }
        p
    }

    /// The box around a shape after this, from the box around it: the old app's, and one that surely holds it.
    pub fn bounds(&self, low: P3, high: P3) -> [[P3; 2]; 2] {
        if let Deform::Noise { height, .. } | Deform::Picture { height, .. } = &self.of {
            let all = [low.map(|x| x - height.abs()), high.map(|x| x + height.abs())];
            return [all; 2];
        }
        if let Deform::Flow { axis, .. } = &self.of {
            // not by samples: a section that reaches only a little way would stand between them
            let [u, v] = others(*axis);
            let across = [low, high].map(|p| [p[u], p[v]]);
            let found = self.flow().bounds(across[0], across[1], [low[*axis], high[*axis]]);
            let (mut from, mut to) = (low, high);
            ([from[u], from[v]], [to[u], to[v]]) = (found[0], found[1]);
            return [[from, to]; 2];
        }
        const MANY: usize = 16;
        let (mut from, mut to) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        let mut grows = 1f64;
        for axis in 0..3 {
            for side in [0.0, 1.0] {
                for i in 0..(MANY + 1) * (MANY + 1) {
                    let mut part = [side; 3];
                    let [u, v] = others(axis);
                    (part[u], part[v]) = (
                        (i / (MANY + 1)) as f64 / MANY as f64,
                        (i % (MANY + 1)) as f64 / MANY as f64,
                    );
                    let q: P3 = std::array::from_fn(|k| low[k] + part[k] * (high[k] - low[k]));
                    let p = self.there(q);
                    grows = grows.max(self.grows(q));
                    from = std::array::from_fn(|k| from[k].min(p[k]));
                    to = std::array::from_fn(|k| to[k].max(p[k]));
                }
            }
        }
        let size = sub(high, low);
        let mut pad = 0.05 * size.iter().fold(0f64, |a, x| a.max(*x)) / MANY as f64 * 4.0;
        if let Deform::Cage { moved, .. } = &self.of {
            pad += moved.iter().flatten().fold(0f64, |a, x| a.max(x.abs()));
        }
        // the farthest place on a side is half a square of the samples away from one
        let mut sure = pad.max(0.75 * long(size) / MANY as f64 * grows);
        if let Deform::Curve { axis, .. } = &self.of {
            let off = off_axis(*axis, low, high);
            sure += off * (1.0 / libm::cos(0.5 * self.corner).max(0.05) - 1.0) + off * self.corner.min(2.0);
        }
        [pad, sure].map(|by| [from.map(|x| x - by), to.map(|x| x + by)])
    }

    /// The box to look for the surface in: along a curve what lies along each leg and around each corner, else what
    /// [`Deformed::bounds`] guesses. `hold` surely has all of it.
    pub fn whole(&self, low: P3, high: P3, hold: [P3; 2]) -> [P3; 2] {
        let Deform::Curve { axis, .. } = &self.of else {
            return self.bounds(low, high)[0];
        };
        let [u, v] = others(*axis);
        let (first, last) = (low[*axis], high[*axis]);
        // a corner just past an end counts too: what is made thicker is around it at once
        let soon = 0.1 * (last - first);
        let [mut from, mut to] = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        for (i, leg) in self.legs.iter().enumerate() {
            let next = self.legs.get(i + 1);
            let corner = leg.before + leg.long;
            let begin = if i == 0 { first } else { first.max(leg.before) };
            let end = if next.is_none() { last } else { last.min(corner) };
            let turns = next.filter(|_| (first - soon..=last + soon).contains(&corner));
            for k in 0..4 {
                let off = add(
                    scale(leg.axes[1], [low, high][k % 2][u]),
                    scale(leg.axes[2], [low, high][k / 2][v]),
                );
                let mut take = |on: f64| {
                    let p = add(leg.at, add(scale(leg.axes[0], on - leg.before), off));
                    from = std::array::from_fn(|k| from[k].min(p[k]));
                    to = std::array::from_fn(|k| to[k].max(p[k]));
                };
                if begin <= end {
                    take(begin);
                    take(end);
                }
                if let Some(next) = turns {
                    // on the outside both legs are as near, and the first one counts
                    let past = (-dot(off, next.axes[0])).max(0.0) / dot(leg.axes[0], next.axes[0]).max(1e-3);
                    take(corner);
                    take(corner + past);
                }
            }
        }
        [
            std::array::from_fn(|k| from[k].max(hold[0][k])),
            std::array::from_fn(|k| to[k].min(hold[1][k])),
        ]
    }

    /// How much longer things can get around a place of the straight shape.
    fn grows(&self, q: P3) -> f64 {
        let across = |axis: usize| {
            let [u, v] = others(axis);
            (q[u] * q[u] + q[v] * q[v]).sqrt()
        };
        match &self.of {
            Deform::Bend { toward, radius, .. } => ((radius - q[*toward]) / radius).abs().max(1.0),
            Deform::Twist { axis, rate } => sheared(rate * across(*axis)),
            Deform::Taper { axis, rate } => sheared(rate * across(*axis)) * (1.0 + rate * q[*axis]).max(1.0),
            Deform::Stretch { along, across, .. } => along.max(*across),
            Deform::Wave { height, length, .. } => sheared(height * 2.0 * std::f64::consts::PI / length),
            Deform::Cage { .. } => 1.0 + self.steep,
            Deform::Flow { axis, .. } => {
                let [u, v] = others(*axis);
                self.flow().at(q[*axis]).grows([q[u], q[v]])
            }
            _ => 1.0,
        }
    }
}

impl Heights {
    /// From 0 to 1 across and down.
    fn at(&self, u: f64, v: f64) -> f64 {
        let (w, h) = (self.wide, self.all.len() / self.wide);
        let (x, y) = (u * (w - 1) as f64, v * (h - 1) as f64);
        let (i, j) = ((x as usize).min(w - 2), (y as usize).min(h - 2));
        let (fx, fy) = (x - i as f64, y - j as f64);
        let at = |i: usize, j: usize| f64::from(self.all[j * w + i]);
        (at(i, j) * (1.0 - fx) + at(i + 1, j) * fx) * (1.0 - fy)
            + (at(i, j + 1) * (1.0 - fx) + at(i + 1, j + 1) * fx) * fy
    }
}

/// Smooth noise from -1 to 1, one bump for each whole number.
fn noise(p: P3, seed: i64) -> f64 {
    let whole = p.map(|x| x.floor() as i64);
    let fade: P3 = std::array::from_fn(|i| {
        let f = p[i] - p[i].floor();
        f * f * f * (f * (f * 6.0 - 15.0) + 10.0)
    });
    let corner = |i: usize| {
        let on: [i64; 3] = std::array::from_fn(|k| (i >> (2 - k) & 1) as i64);
        let part: f64 = (0..3)
            .map(|k| if on[k] == 1 { fade[k] } else { 1.0 - fade[k] })
            .product();
        let [x, y, z]: [i64; 3] = std::array::from_fn(|k| whole[k] + on[k]);
        let mut h = x.wrapping_mul(73_856_093)
            ^ y.wrapping_mul(19_349_663)
            ^ z.wrapping_mul(83_492_791)
            ^ seed.wrapping_mul(2_654_435_761);
        h = (h ^ h >> 13).wrapping_mul(1_274_126_177);
        h ^= h >> 16;
        part * ((h & 0xff_ffff) as f64 / 16_777_215.0 * 2.0 - 1.0)
    };
    (0..8).map(corner).sum()
}
