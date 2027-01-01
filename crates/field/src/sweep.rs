// SPDX-License-Identifier: GPL-3.0-or-later
use crate::outline::drawn;
use crate::vec3::{add, cross, dot, long, scale, sub, unit};
use crate::{Tree, V3};

type P3 = [f64; 3];

/// An outline carried along a line of places. It turns as little as it can on its way, and by the tilt.
#[derive(Clone, Debug, PartialEq)]
pub struct Sweep {
    pub stops: Vec<Stop>,
    /// A place on the way from each stop to the next, half way along: the line goes through it in a part of a circle, half of one at most. None at
    /// all: straight from stop to stop. Only a round one can bend.
    pub middles: Vec<P3>,
    pub profile: Profile,
    /// Cut straight at both ends, square to the line. Off: a ball at each, which only a round one can have.
    pub flat: bool,
    /// The last stop is the first one again.
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub at: P3,
    /// How much bigger the outline is here.
    pub size: f64,
    /// Radians.
    pub tilt: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Profile {
    Round(f64),
    /// Half the width and height, and how round its corners are.
    Box([f64; 2], f64),
    Drawn(Vec<[f64; 2]>),
}

impl Profile {
    /// From its middle to the farthest point.
    fn reach(&self) -> f64 {
        match self {
            Profile::Round(r) => *r,
            Profile::Box([x, y], round) => (x * x + y * y).sqrt() + round,
            Profile::Drawn(points) => points.iter().fold(0.0, |a, [x, y]| a.max((x * x + y * y).sqrt())),
        }
    }
}

/// A sweep made ready to be measured.
#[derive(Debug)]
pub(crate) struct Swept {
    pub of: Sweep,
    pub legs: Vec<Leg>,
    tree: Tree,
    reach: f64,
    /// How much faster than the distance a value can grow.
    pub grows: f64,
}

#[derive(Debug)]
pub(crate) struct Leg {
    pub from: Stop,
    pub to: Stop,
    pub long: f64,
    /// Along, and the two axes of the outline before the tilt. Of one that bends they stand in its middle: along, away from what it bends
    /// around, and square to both.
    pub axes: [P3; 3],
    pub bend: Option<Bend>,
}

/// A leg that is a part of a circle, seen from its middle: X away from the middle of the circle, Y along.
#[derive(Debug)]
pub(crate) struct Bend {
    pub middle: P3,
    /// 1 through the radius of the circle. So one that hardly bends needs no large numbers.
    pub round: f64,
    /// Its end on the side of Y. The other one lies opposite.
    pub end: [f64; 2],
}

impl Sweep {
    /// Its line in straight pieces. Where it bends they turn by 2 degrees at most.
    pub fn line(&self) -> Vec<P3> {
        let mut all: Vec<P3> = self.stops.first().map(|stop| stop.at).into_iter().collect();
        for (i, two) in self.stops.windows(2).enumerate() {
            let middle = self
                .middles
                .get(i)
                .filter(|_| matches!(self.profile, Profile::Round(_)));
            if let Some((bend, [along, out, _], long)) = middle.and_then(|m| Bend::through(two[0].at, *m, two[1].at)) {
                let turn = long * bend.round;
                let many = (turn / 2f64.to_radians()).ceil() as usize;
                all.extend((1..many).map(|k| {
                    let (sin, cos) = libm::sincos(turn * (k as f64 / many as f64 - 0.5));
                    // 1 - cos, to the last digit
                    let back = sin * sin / (1.0 + cos);
                    let on = add(scale(along, sin), scale(out, -back));
                    add(bend.middle, scale(on, 1.0 / bend.round))
                }));
            }
            all.push(two[1].at);
        }
        all
    }
}

impl Bend {
    /// From one place to another through a third. None when that lies on the straight line.
    fn through(from: P3, middle: P3, to: P3) -> Option<(Bend, [P3; 3], f64)> {
        let (chord, half) = (sub(to, from), 0.5 * long(sub(to, from)));
        let along = scale(chord, 0.5 / half);
        let off = sub(middle, scale(add(from, to), 0.5));
        let out = sub(off, scale(along, dot(off, along)));
        let high = long(out);
        if high <= 1e-9 * half {
            return None;
        }
        let out = scale(out, 1.0 / high);
        let round = 2.0 * high / (half * half + high * high);
        let bend = Bend {
            middle: add(scale(add(from, to), 0.5), scale(out, high)),
            round,
            end: [-high, half],
        };
        Some((
            bend,
            [along, out, cross(out, along)],
            4.0 * libm::atan2(high, half) / round,
        ))
    }

    /// How far a place is from a round wire as thick as `radius` says at each share of the way. A flat end cuts it, another one is a ball.
    fn wire(&self, [x, y, z]: P3, flat: [bool; 2], radius: impl Fn(f64) -> f64) -> f64 {
        let (round, [back, half]) = (self.round, self.end);
        let (sin, cos) = (round * half, 1.0 + round * back);
        // past the plane that ends it on each side, and how far out on that plane
        let past = [-y, y].map(|y| (y - half) * cos - (x - back) * sin);
        let near = usize::from(y > 0.0);
        if past[near] > 0.0 {
            let out = (x - back) * cos + (y.abs() - half) * sin;
            let (from, radius) = ((out * out + z * z).sqrt(), radius(near as f64));
            return match flat[near] {
                true => corner(from - radius, past[near]),
                false => (from * from + past[near] * past[near]).sqrt() - radius,
            };
        }
        let (a, b) = (1.0 + round * x, round * y);
        let out = (2.0 * x + round * (x * x + y * y)) / ((a * a + b * b).sqrt() + 1.0);
        let share = 0.5 + 0.5 * libm::atan2(b, a) / libm::atan2(sin, cos);
        let cut = (0..2)
            .filter(|i| flat[*i])
            .map(|i| past[i])
            .fold(f64::NEG_INFINITY, f64::max);
        corner((out * out + z * z).sqrt() - radius(share), cut)
    }
}

impl Swept {
    pub fn new(sweep: &Sweep) -> Swept {
        let mut of = sweep.clone();
        if !of.middles.is_empty() {
            let keep: Vec<bool> = of
                .stops
                .windows(2)
                .map(|two| long(sub(two[1].at, two[0].at)) > 1e-12)
                .collect();
            let mut each = keep.iter();
            of.middles.retain(|_| *each.next().unwrap_or(&false));
            let mut each = [true].iter().chain(&keep);
            of.stops.retain(|_| *each.next().expect("one for each"));
        }
        of.stops.dedup_by(|b, a| long(sub(b.at, a.at)) <= 1e-12);
        of.flat |= !matches!(of.profile, Profile::Round(_));
        if let [one] = of.stops[..] {
            of.stops.push(Stop {
                at: add(one.at, [1e-9, 0.0, 0.0]),
                ..one
            });
        }
        let mut legs: Vec<Leg> = vec![];
        for (i, two) in of.stops.windows(2).enumerate() {
            let middle = of.middles.get(i).filter(|_| matches!(of.profile, Profile::Round(_)));
            if let Some((bend, axes, long)) = middle.and_then(|m| Bend::through(two[0].at, *m, two[1].at)) {
                legs.push(Leg {
                    from: two[0],
                    to: two[1],
                    long,
                    axes,
                    bend: Some(bend),
                });
                continue;
            }
            let (way, last) = (sub(two[1].at, two[0].at), legs.last());
            let long = long(way);
            let z = scale(way, 1.0 / long);
            let x = match last {
                None => {
                    let up = if z[2].abs() < 0.9 {
                        [0.0, 0.0, 1.0]
                    } else {
                        [1.0, 0.0, 0.0]
                    };
                    unit(cross(z, up))
                }
                Some(Leg {
                    axes: [before, x, _], ..
                }) => {
                    let flat = |v: P3| sub(v, scale(z, dot(v, z)));
                    let [on, turned] = [flat(*x), flat(scale(*before, -1.0))];
                    unit(if dot(on, on) > 1e-12 { on } else { turned }) // it turns to where X was
                }
            };
            legs.push(Leg {
                from: two[0],
                to: two[1],
                long,
                axes: [z, x, cross(z, x)],
                bend: None,
            });
        }
        let own = of.profile.reach();
        let reach = own * of.stops.iter().fold(0.0, |a, s| s.size.max(a));
        let most = |f: &dyn Fn(&Leg) -> f64| legs.iter().fold(0.0, |a, leg| f(leg).max(a));
        let wider = own * most(&|l| (l.to.size - l.from.size).abs() / l.long);
        let twist = match of.profile {
            Profile::Round(_) => 0.0,
            _ => reach * most(&|l| (l.to.tilt - l.from.tilt).abs() / l.long),
        };
        let boxes: Vec<[V3; 2]> = legs
            .iter()
            .map(|l| {
                let [low, high] = l.room();
                outward(low.map(|x| x - reach), high.map(|x| x + reach))
            })
            .collect();
        Swept {
            tree: Tree::new(&boxes, &|| Ok(())).expect("nothing stops it"),
            grows: (1.0 + (wider + twist).powi(2)).sqrt(),
            of,
            legs,
            reach,
        }
    }

    pub fn bounds(&self) -> [P3; 2] {
        let all = self.legs.iter().map(Leg::room).reduce(|a, b| {
            [
                std::array::from_fn(|i| a[0][i].min(b[0][i])),
                std::array::from_fn(|i| a[1][i].max(b[1][i])),
            ]
        });
        let [low, high] = all.expect("it has a leg");
        [low.map(|x| x - self.reach), high.map(|x| x + self.reach)]
    }

    pub fn value(&self, p: P3) -> f64 {
        let mut best = f64::INFINITY;
        self.tree.search(
            f64::INFINITY,
            |low, high| beside(p, low.map(f64::from), high.map(f64::from)),
            |i, _| {
                best = best.min(self.leg(i as usize, p));
                best.max(f64::MIN_POSITIVE) // inside one, another may still be nearer to its middle
            },
        );
        best / self.grows
    }

    fn leg(&self, i: usize, p: P3) -> f64 {
        let (leg, [before, after]) = (&self.legs[i], [false, true].map(|after| self.neighbor(i, after)));
        if let (Some(bend), Profile::Round(r)) = (&leg.bend, &self.of.profile) {
            let to = sub(p, bend.middle);
            let [y, x, z] = leg.axes.map(|axis| dot(to, axis));
            return bend.wire(
                [x, y, z],
                [before, after].map(|next| next.is_none() && self.of.flat),
                |share| r * leg.size(share * leg.long),
            );
        }
        let to = sub(p, leg.from.at);
        let t = dot(to, leg.axes[0]);
        if let Profile::Round(r) = &self.of.profile {
            // a ball at each stop, so nothing is missing where it turns; a flat end cuts it
            let flat = |next: Option<usize>| next.is_none() && self.of.flat;
            let low = if flat(before) { f64::NEG_INFINITY } else { 0.0 };
            let high = if flat(after) { f64::INFINITY } else { leg.long };
            let round = long(sub(to, scale(leg.axes[0], t.clamp(low, high)))) - r * leg.size(t);
            return corner(round, self.past_ends(i, t));
        }
        let mut d = self.straight(i, p);
        // past a stop in the middle the next leg goes on
        if t < 0.0 && before.is_some() {
            d = corner(d, 0.0 - t);
        }
        if t > leg.long && after.is_some() {
            d = corner(d, t - leg.long);
        }
        if let Some(turn) = self.turn(i) {
            let (around, far) = self.around(i, &turn, p);
            d = d.min(if far > 0.0 { corner(around, far) } else { around });
        }
        if d < 0.0 {
            d = 0.0 - self.goes_on(i, p, true, self.goes_on(i, p, false, 0.0 - d));
        }
        d
    }

    /// Where a leg ends, the outline goes around the stop to where the next one starts: how far a place is from the outline
    /// there, at the nearest place that it goes through, and how far that is.
    fn around(&self, i: usize, turn: &Turn, p: P3) -> (f64, f64) {
        let leg = &self.legs[i];
        let from = sub(p, leg.to.at);
        let along = scale(turn.hinge, dot(from, turn.hinge));
        let on = |far: f64| self.outline(i, add(scale(turn.out, far), along), leg.long);
        let high = long(sub(from, along));
        if dot(from, turn.next) < 0.0 && dot(from, leg.axes[0]) > 0.0 {
            return (on(high), 0.0);
        }
        let side = dot(from, turn.last).max(dot(from, turn.out)).max(0.0);
        (on(side), (high * high - side * side).max(0.0).sqrt())
    }

    /// The leg after this one or before it, unless it ends here.
    pub fn neighbor(&self, i: usize, after: bool) -> Option<usize> {
        let many = self.legs.len();
        let next = if after { i + 1 } else { i + many - 1 };
        (self.of.closed || next / many == usize::from(!after)).then_some(next % many)
    }

    /// How far past the ends of the whole line, on the leg that ends there.
    fn past_ends(&self, i: usize, t: f64) -> f64 {
        let past = |after: bool, far: f64| match self.neighbor(i, after) {
            None if self.of.flat => far,
            _ => f64::NEG_INFINITY,
        };
        past(false, -t).max(past(true, t - self.legs[i].long))
    }

    /// Where a leg ends and the next one starts another way.
    fn turn(&self, i: usize) -> Option<Turn> {
        let (z, next) = (self.legs[i].axes[0], self.legs[self.neighbor(i, true)?].axes[0]);
        let out = sub(scale(z, dot(z, next)), next);
        (dot(out, out) > 1e-24).then(|| Turn {
            next,
            hinge: unit(cross(z, next)),
            out: unit(out),
            last: unit(sub(z, scale(next, dot(z, next)))),
        })
    }

    /// How far a place is from a leg that only the ends of the whole line cut off.
    fn straight(&self, i: usize, p: P3) -> f64 {
        let to = sub(p, self.legs[i].from.at);
        let t = dot(to, self.legs[i].axes[0]);
        corner(self.outline(i, to, t), self.past_ends(i, t))
    }

    /// How far a place is from the outline, so far along a leg.
    fn outline(&self, i: usize, off: P3, t: f64) -> f64 {
        let leg = &self.legs[i];
        let (size, part) = (leg.size(t), (t / leg.long).clamp(0.0, 1.0));
        let (sin, cos) = libm::sincos(leg.from.tilt + (leg.to.tilt - leg.from.tilt) * part);
        let [a, b] = [leg.axes[1], leg.axes[2]].map(|axis| dot(off, axis));
        let [u, v] = [cos * a + sin * b, cos * b - sin * a];
        match &self.of.profile {
            Profile::Round(r) => (u * u + v * v).sqrt() - r * size,
            Profile::Box(half, round) => {
                let [x, y] = [u.abs() - (half[0] * size - round), v.abs() - (half[1] * size - round)];
                corner(x, y) - round
            }
            Profile::Drawn(points) => {
                let by = size.max(1e-12);
                drawn([u / by, v / by], points.iter().map(|&[x, y]| [x, y, 0.0])) * size
            }
        }
    }

    /// From one leg to the next the outline can jump a little, as each has its own axes. So how deep a place lies also hangs on
    /// what can be reached from there: as deep as the nearest place in it, or as far as that is.
    fn goes_on(&self, mut i: usize, p: P3, after: bool, mut deep: f64) -> f64 {
        let mut at = p;
        for k in 0..self.legs.len() {
            let Some(next) = self.neighbor(i, after) else { break };
            let [one, two] = if after { [i, next] } else { [next, i] };
            let (stop, z) = (self.legs[one].to.at, self.legs[one].axes[0]);
            let from = sub(at, stop);
            let turn = self.turn(one);
            let start = turn.as_ref().map_or(z, |turn| turn.next);
            let far = |to: P3| long(sub(to, p));
            // Of the first leg, of the next one, and between them. Around a corner places beside the leg it came from lie beside the
            // other one as well: only past the end of its own can it be reached
            let [end, back] = [z, start].map(|way| scale(way, -1.0));
            let (first, second) = if after {
                (into(from, end, end), into(from, z, start))
            } else {
                (into(from, end, back), into(from, start, start))
            };
            let [first, second] = [first, second].map(|to| add(stop, to));
            let mut reach = |d: f64, far: f64| deep = deep.min(far.max(0.0 - d));
            reach(self.straight(one, first), far(first));
            if after || k > 0 {
                reach(self.straight(two, second), far(second)); // it begins in the next one, or around its other end
            }
            if let Some(turn) = &turn {
                let (d, beyond) = self.around(one, turn, at);
                // what lies past another leg is no nearer than that leg
                reach(d, (beyond - far(at)).max(far(at)));
            }
            at = if after { second } else { first };
            if far(at) >= deep {
                break;
            }
            i = next;
        }
        deep
    }
}

impl Leg {
    /// A box round its line.
    fn room(&self) -> [P3; 2] {
        let ends = [self.from.at, self.to.at];
        // one that bends lies between its chord and the line beside that through its middle
        let high = self
            .bend
            .as_ref()
            .map_or([0.0; 3], |bend| scale(self.axes[1], -bend.end[0]));
        let all = [ends[0], ends[1], add(ends[0], high), add(ends[1], high)];
        [f64::min, f64::max].map(|f| {
            all.into_iter()
                .reduce(|a, b| std::array::from_fn(|i| f(a[i], b[i])))
                .expect("four")
        })
    }

    fn size(&self, t: f64) -> f64 {
        self.from.size + (self.to.size - self.from.size) * (t / self.long).clamp(0.0, 1.0)
    }
}

/// The outline goes around a stop, from one leg to the next.
struct Turn {
    /// Where the next leg goes.
    next: P3,
    /// What it turns about.
    hinge: P3,
    /// Square to the first leg, to the side that opens.
    out: P3,
    /// The same side where the next leg starts.
    last: P3,
}

/// The nearest place on the far side of two planes through the middle.
fn into(p: P3, one: P3, two: P3) -> P3 {
    let onto = |z: P3| sub(p, scale(z, dot(p, z).min(0.0)));
    let (a, b) = (onto(one), onto(two));
    if dot(a, two) >= -1e-12 {
        return a;
    }
    if dot(b, one) >= -1e-12 {
        return b;
    }
    let hinge = unit(cross(one, two));
    scale(hinge, dot(p, hinge))
}

/// How far something is from the corner of two edges, from how far it is past each.
fn corner(x: f64, y: f64) -> f64 {
    let (a, b) = (x.max(0.0), y.max(0.0));
    (a * a + b * b).sqrt() + x.max(y).min(0.0)
}

/// How far a box is from a place. 0 inside.
pub(crate) fn beside(p: P3, low: P3, high: P3) -> f64 {
    long(std::array::from_fn(|i| (low[i] - p[i]).max(p[i] - high[i]).max(0.0)))
}

/// A box in 32 bits that is surely no smaller.
pub(crate) fn outward(low: P3, high: P3) -> [V3; 2] {
    [low.map(|x| (x as f32).next_down()), high.map(|x| (x as f32).next_up())]
}
