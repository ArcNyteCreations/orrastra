// SPDX-License-Identifier: GPL-3.0-or-later
//! The lines around faces that were drawn on others, as they show on the surface.

use super::Finder;
use crate::gauge::{Gauge, Probe, Route};
use crate::vec3::{add, long, scale, sub, unit};

type P3 = [f64; 3];
type P2 = [f64; 2];

/// More solids than these are not looked at.
const MOST: usize = 20_000;
/// A round line is drawn in straight pieces no more than this off, as a part of how wide the face is.
const OFF: f64 = 2e-4;
/// A straight one is looked at in so many places over the width of its face, and bent in so many where its face is.
const PLACES: f64 = 32.0;

/// A drawn face with what it takes to look at its lines.
struct Drawn<'a> {
    of: &'a Gauge,
    find: Finder<'a>,
    probe: Probe<'a>,
    route: Route,
    copy: u64,
    /// How high its plane lies, as its solid has it. An offset lifted it.
    high: f64,
    /// Its middle, and where X, Y and Z go. None when it is bent.
    straight: Option<[P3; 4]>,
    /// Where the last place was.
    last: Option<P3>,
    /// How far it goes from its middle.
    wide: f64,
}

/// The lines around the drawn faces, where the face inside and another one past it both show, and which way the surface faces there.
pub(crate) fn drawn_lines(of: &Gauge) -> Vec<([P3; 2], P3)> {
    let fine = 1e-6 * of.long();
    let (routes, _) = of.all_routes(MOST);
    let mut all = vec![];
    for route in routes.into_iter().filter(|route| of.leaf(route).is_drawn()) {
        let leaf = of.leaf(&route);
        let [low, top] = leaf.bounds()[0];
        let wide = (0..2).fold(0.0, |far: f64, k| far.max(-low[k]).max(top[k]));
        let (lines, high) = leaf.lines(OFF * wide);
        let back = of.back(&route, [0.0; 3]);
        let mut face = Drawn {
            of,
            find: Finder::new(of, fine),
            probe: of.probe(),
            high: high - back.plus / back.by,
            straight: None,
            last: None,
            wide,
            copy: of.copy(&route),
            route,
        };
        if of.is_straight(&face.route) {
            let ends = [[0.0; 2], [wide, 0.0], [0.0, wide]].map(|p| face.place(p, 0.0));
            let [Some(at), Some(x), Some(y)] = ends else { continue };
            let Some(z) = face.place([0.0; 2], wide) else { continue };
            let [x, y, z] = [x, y, z].map(|p| scale(sub(p, at), 1.0 / wide));
            face.straight = Some([at, x, y, z]);
        }
        for line in &lines {
            for two in line.windows(2) {
                face.pieces([two[0], two[1]], &mut all);
            }
        }
    }
    all
}

impl Drawn<'_> {
    /// Where a place of its plane is in the shape, or one over it.
    fn place(&mut self, [x, y]: P2, over: f64) -> Option<P3> {
        if let Some([at, a, b, c]) = self.straight {
            return Some(add(at, add(scale(a, x), add(scale(b, y), scale(c, over)))));
        }
        self.last = self.find.forth(&self.route, [x, y, self.high + over], self.last);
        self.last
    }

    /// Whether the face shows at a place. None where the surface is elsewhere.
    fn is_own(&mut self, p: P2) -> Option<bool> {
        let p = self.place(p, 0.0)?;
        let (v, who) = self.probe.owner(p);
        let is_drawn = self.of.solid(who.leaf).is_drawn();
        let own = is_drawn && who.copy == self.copy && self.of.is_one_step(who.leaf, self.route.leaf);
        (v.abs() <= self.find.fine).then_some(own)
    }

    /// Whether the line shows at a place of it, `beside` being a little to its left.
    fn shows(&mut self, [x, y]: P2, [u, v]: P2) -> bool {
        // one of several lines that come near each other, and no end
        let off = self.of.leaf(&self.route).value([x, y, 0.0]).abs();
        if off > 2.0 * OFF * self.wide {
            return false;
        }
        let two = [[x + u, y + v], [x - u, y - v]].map(|p| self.is_own(p));
        matches!(two, [Some(a), Some(b)] if a != b)
    }

    /// Puts what shows of a straight piece to the others.
    fn pieces(&mut self, [a, b]: [P2; 2], all: &mut Vec<([P3; 2], P3)>) {
        let to = [b[0] - a[0], b[1] - a[1]];
        let far = to[0].hypot(to[1]);
        if far <= 1e-9 * self.wide {
            return;
        }
        let many = (far / self.wide * PLACES).ceil();
        let beside = [-to[1], to[0]].map(|x| x / far * 3.0 * OFF * self.wide);
        let on = |t: f64| [a[0] + t * to[0], a[1] + t * to[1]];
        let mut look = |t: f64| self.shows(on(t), beside);
        // a short one shows as its middle does
        let ends = if many > 1.0 {
            [1e-3 / many, 1.0 - 1e-3 / many]
        } else {
            [0.5; 2]
        };
        let middles = (0..many as usize).map(|i| (i as f64 + 0.5) / many);
        let places = std::iter::once(ends[0]).chain(middles).chain([ends[1]]);
        let seen: Vec<(f64, bool)> = places.map(|t| (t, look(t))).collect();
        let mut from = seen[0].1.then_some(0.0);
        let mut shown = vec![];
        for two in seen.windows(2).filter(|two| two[0].1 != two[1].1) {
            let [mut low, mut high] = [two[0].0, two[1].0];
            for _ in 0..20 {
                let half = 0.5 * (low + high);
                *(if look(half) == two[0].1 { &mut low } else { &mut high }) = half;
            }
            match from.take() {
                Some(from) => shown.push([from, high]),
                None => from = Some(low),
            }
        }
        shown.extend(from.map(|from| [from, 1.0]));
        for [from, to] in shown {
            let n = if self.straight.is_some() {
                1.0
            } else {
                ((to - from) * many).ceil().max(1.0)
            };
            for i in 0..n as usize {
                let [s, t] = [i, i + 1].map(|i| on(from + (to - from) * i as f64 / n));
                let middle = [0, 1].map(|k| 0.5 * (s[k] + t[k]));
                let ends = [self.place(s, 0.0), self.place(t, 0.0)];
                let up = [self.place(middle, 0.0), self.place(middle, 1e-3 * self.wide)];
                if let ([Some(s), Some(t)], [Some(low), Some(high)]) = (ends, up)
                    && long(sub(high, low)) > 0.0
                {
                    all.push(([s, t], unit(sub(high, low))));
                }
            }
        }
    }
}
