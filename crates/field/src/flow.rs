// SPDX-License-Identifier: GPL-3.0-or-later
//! What flows through sections: at each of them, all that stands across an axis is moved, sized and turned, and in between smoothly so.
//! Places keep their height along the axis, and a circle that is sized evenly stays a circle.

use crate::Gauge;
use crate::loft::{Way, at, flow, part, range, steepest};

type P2 = [f64; 2];

/// What becomes of a shape at one height of an axis. The other two axes follow in the order that keeps them right-handed.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowSection {
    /// Where on the axis.
    pub at: f64,
    /// So far to the side.
    pub moved: P2,
    /// So many times as large, above 0.
    pub size: P2,
    /// Radians round the axis.
    pub turn: f64,
}

impl FlowSection {
    /// What a shape that flows through these has at a height.
    pub fn between(sections: &[FlowSection], square: [bool; 2], at: f64) -> FlowSection {
        let here = Flow::new([0.0; 2], sections, square).at(at);
        FlowSection {
            at,
            moved: here.middle,
            size: here.size,
            turn: here.turn,
        }
    }
}

/// What goes smoothly from section to section: the way aside, the size and the turn.
const CHANNELS: usize = 5;
/// Each floor is looked at in so many pieces to find bounds.
const PIECES: u32 = 16;

#[derive(Debug)]
pub(crate) struct FlowFloor {
    pub low: f64,
    pub tall: f64,
    pub ways: [Way; CHANNELS],
    pub bounds: FlowBounds,
}

/// What holds for all heights of a floor.
#[derive(Debug, Default)]
pub(crate) struct FlowBounds {
    /// How much longer things get on the way back at most: across, by moving aside, and for each meter away from the middle.
    pub most: [f64; 3],
    /// The least of the first of these.
    pub least: f64,
    /// How fast the three change with the height at most, and how fast the middle moves aside.
    pub change: [f64; 4],
    /// The box the middle stays in, from where it was before.
    pub aside: [P2; 2],
    /// The least and the most of both sizes and the turn.
    pub ranges: [P2; 3],
}

/// Made ready to be asked.
#[derive(Debug)]
pub(crate) struct Flow {
    /// What is sized and turned stays where it is here.
    pub middle: P2,
    pub floors: Vec<FlowFloor>,
}

/// At one height.
#[derive(Clone, Copy)]
pub(crate) struct Here {
    height: f64,
    /// The number of the floor.
    floor: usize,
    /// Where the middle came from, and where it is.
    from: P2,
    middle: P2,
    size: P2,
    turn: f64,
    /// See [`FlowBounds::most`]: the same three, here.
    longer: [f64; 3],
    /// The same for the way there.
    there: [f64; 3],
}

/// The largest a length can get that is `m` times as long across and goes `v` aside for each meter along.
fn longest(m: f64, v: f64) -> f64 {
    0.5 * ((m + 1.0).hypot(v) + (m - 1.0).hypot(v))
}

impl FlowBounds {
    /// From the control points of each piece.
    fn new(ways: &[Way; CHANNELS], tall: f64) -> FlowBounds {
        let [x, y, w, h, turn] = ways.each_ref().map(range);
        let mut all = FlowBounds {
            least: f64::INFINITY,
            aside: [[x[0], y[0]], [x[1], y[1]]],
            ranges: [w, h, turn],
            ..FlowBounds::default()
        };
        for piece in 0..PIECES {
            let ends = [piece, piece + 1].map(|k| f64::from(k) / f64::from(PIECES));
            let tall = tall / f64::from(PIECES);
            let parts = ways.map(|way| part(&way, ends));
            let [_, _, w, h, _] = parts.map(|way| range(&way));
            let [dx, dy, dw, dh, turns] = parts.map(|way| steepest(&way, tall));
            let [bx, by, bw, bh, bends] = parts.map(|way| bent(&way, tall));
            let [small, large] = [w[0].min(h[0]), w[1].max(h[1])];
            let (longer, aside) = (1.0 / small, dx.hypot(dy));
            let sizes = (dw / w[0]).max(dh / h[0]);
            let uneven = (w[1] / h[0]).max(h[1] / w[0]);
            let most = [longer, longer * aside, longer * (sizes + turns * uneven)];
            // each of the three by the rule for products, with the most of every part
            let grows = longer * sizes;
            let sizes_change = (bw / w[0]).max(bh / h[0]) + sizes * sizes;
            let around = bends * uneven + 2.0 * turns * uneven * sizes;
            let change = [
                grows,
                grows * aside + longer * bx.hypot(by),
                grows * (sizes + turns * uneven) + longer * (sizes_change + around),
                aside,
            ];
            all.most = std::array::from_fn(|k| all.most[k].max(most[k]));
            all.change = std::array::from_fn(|k| all.change[k].max(change[k]));
            all.least = all.least.min(1.0 / large);
        }
        all
    }
}

impl Flow {
    pub fn new(middle: P2, sections: &[FlowSection], square: [bool; 2]) -> Flow {
        let mut all = sections.to_vec();
        all.sort_by(|a, b| a.at.total_cmp(&b.at));
        all.dedup_by(|b, a| b.at - a.at <= 1e-12);
        if let [one] = &all[..] {
            let at = one.at + 1.0;
            all.push(FlowSection { at, ..one.clone() });
        }
        let heights: Vec<f64> = all.iter().map(|s| s.at).collect();
        let ways: [Vec<Way>; CHANNELS] = std::array::from_fn(|c| {
            let of = |s: &FlowSection| [s.moved[0], s.moved[1], s.size[0].max(1e-3), s.size[1].max(1e-3), s.turn][c];
            flow(&heights, &all.iter().map(of).collect::<Vec<f64>>(), square)
        });
        let floors = heights.windows(2).enumerate().map(|(i, h)| FlowFloor {
            low: h[0],
            tall: h[1] - h[0],
            ways: std::array::from_fn(|c| ways[c][i]),
            bounds: FlowBounds::new(&ways.each_ref().map(|all| all[i]), h[1] - h[0]),
        });
        Flow {
            middle,
            floors: floors.collect(),
        }
    }

    /// The box across the axis of all that comes from between `low` and `high` at these heights. However short a floor is, it counts.
    pub fn bounds(&self, low: P2, high: P2, [from, to]: P2) -> [P2; 2] {
        let mut all = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
        let last = self.floors.len() - 1;
        for (i, floor) in self.floors.iter().enumerate() {
            for piece in 0..PIECES {
                let ends = [piece, piece + 1].map(|k| f64::from(k) / f64::from(PIECES));
                let [bottom, top] = ends.map(|t| floor.low + t * floor.tall);
                // beyond the first and the last it goes on as there
                let is_below = to < bottom && !(i == 0 && piece == 0);
                let is_above = from > top && !(i == last && piece == PIECES - 1);
                if is_below || is_above {
                    continue;
                }
                let [x, y, w, h, turn] = floor.ways.map(|way| range(&part(&way, ends)));
                let spread = turn[1] - turn[0];
                for k in 0..16 {
                    let pick = |bit: u32, of: P2| of[(k >> bit & 1) as usize];
                    let u = (pick(0, [low[0], high[0]]) - self.middle[0]) * pick(1, w);
                    let v = (pick(2, [low[1], high[1]]) - self.middle[1]) * pick(3, h);
                    // on its way round it goes that much farther than at both ends
                    let over = u.hypot(v) * (spread * spread / 8.0).min(2.0);
                    for turn in turn {
                        let (sin, cos) = libm::sincos(turn);
                        for (n, (at, aside)) in [(cos * u - sin * v, x), (sin * u + cos * v, y)].into_iter().enumerate()
                        {
                            all[0][n] = all[0][n].min(self.middle[n] + aside[0] + at - over);
                            all[1][n] = all[1][n].max(self.middle[n] + aside[1] + at + over);
                        }
                    }
                }
            }
        }
        all
    }

    pub fn at(&self, height: f64) -> Here {
        let number = self.floors.partition_point(|f| f.low <= height).max(1) - 1;
        let floor = &self.floors[number];
        let t = ((height - floor.low) / floor.tall).clamp(0.0, 1.0);
        let [x, y, w, h, turn] = floor.ways.map(|way| at(&way, t));
        let [dx, dy, dw, dh, turns] = floor.ways.map(|way| slope(&way, t) / floor.tall);
        let (longer, aside) = (1.0 / w.min(h), dx.hypot(dy));
        let (sizes, uneven) = ((dw / w).abs().max((dh / h).abs()), (w / h).max(h / w));
        Here {
            height,
            floor: number,
            from: self.middle,
            middle: [self.middle[0] + x, self.middle[1] + y],
            size: [w, h],
            turn,
            longer: [longer, longer * aside, longer * (sizes + turns.abs() * uneven)],
            there: [w.max(h), aside, dw.abs().max(dh.abs()) + turns.abs() * w.max(h)],
        }
    }

    /// The least and the most that distances got longer on the way back, for what is at most `d` from a place here that is `far` from
    /// the middle. A floor counts only where it is that near, so one that is steep costs nothing elsewhere.
    pub fn stretch(&self, here: &Here, far: f64, d: f64) -> P2 {
        let mut all = [f64::INFINITY, 0f64];
        for (i, floor) in self.floors.iter().enumerate() {
            let of = &floor.bounds;
            let [m, a, b] = of.most;
            let [low, high] = if i == here.floor {
                let goes = d * (1.0 + of.change[3]);
                let more = |k: usize| (here.longer[k] + d * of.change[k]).min(of.most[k].max(here.longer[k]));
                let less = |k: usize, least: f64| (here.longer[k] - d * of.change[k]).max(least.min(here.longer[k]));
                [
                    longest(less(0, of.least), less(1, 0.0) + less(2, 0.0) * (far - goes).max(0.0)),
                    longest(more(0), more(1) + more(2) * (far + goes)),
                ]
            } else if floor.low - d <= here.height && here.height <= floor.low + floor.tall + d {
                let off = |k: usize| {
                    let now = here.middle[k] - self.middle[k];
                    (of.aside[0][k] - now).abs().max((of.aside[1][k] - now).abs())
                };
                [
                    longest(of.least, 0.0),
                    longest(m, a + b * (far + d + off(0).hypot(off(1)))),
                ]
            } else {
                continue;
            };
            all = [all[0].min(low), all[1].max(high)];
        }
        all
    }
}

impl Here {
    /// How far a place at this height is from the middle there.
    pub fn off(&self, [u, v]: P2) -> f64 {
        (u - self.middle[0]).hypot(v - self.middle[1])
    }

    /// Where a place was before.
    pub fn back(&self, [u, v]: P2) -> P2 {
        let (sin, cos) = libm::sincos(self.turn);
        let (u, v) = (u - self.middle[0], v - self.middle[1]);
        [
            self.from[0] + (cos * u + sin * v) / self.size[0],
            self.from[1] + (cos * v - sin * u) / self.size[1],
        ]
    }

    /// Where it goes.
    pub fn there(&self, [u, v]: P2) -> P2 {
        let (sin, cos) = libm::sincos(self.turn);
        let (u, v) = ((u - self.from[0]) * self.size[0], (v - self.from[1]) * self.size[1]);
        [self.middle[0] + cos * u - sin * v, self.middle[1] + sin * u + cos * v]
    }

    /// How much longer things get around a place on the way there.
    pub fn grows(&self, [u, v]: P2) -> f64 {
        let far = (u - self.from[0]).hypot(v - self.from[1]);
        let [m, a, b] = self.there;
        longest(m, a + b * far)
    }
}

/// How fast it changes, for the whole of it as 1.
fn slope(way: &Way, t: f64) -> f64 {
    let u = 1.0 - t;
    let d: [f64; 5] = std::array::from_fn(|i| 5.0 * (way[i + 1] - way[i]));
    let (t2, u2) = (t * t, u * u);
    u2 * u2 * d[0] + 4.0 * u2 * u * t * d[1] + 6.0 * u2 * t2 * d[2] + 4.0 * u * t2 * t * d[3] + t2 * t2 * d[4]
}

/// How fast its slope changes, at most.
fn bent(way: &Way, tall: f64) -> f64 {
    let most = way.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs());
    most.fold(0.0, f64::max) * 20.0 / (tall * tall)
}

/// The line all the way round a shape square to an axis, through a place on its surface. None where it doesn't close: where it has too
/// many bends to follow, or no end.
pub fn ring(gauge: &Gauge, axis: usize, on: [f64; 3]) -> Option<Vec<[f64; 3]>> {
    /// So many steps go round something round, and at most so many round anything.
    const STEPS: [f64; 2] = [160.0, 1500.0];
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let (mut probe, [low, high]) = (gauge.probe(), gauge.whole());
    let wide = (high[u] - low[u]).hypot(high[v] - low[v]);
    let (step, small) = (wide * std::f64::consts::PI / STEPS[0], 1e-5 * wide);
    let mut value = |p: P2| {
        let mut q = on;
        (q[u], q[v]) = (p[0], p[1]);
        probe.value(q)
    };
    let mut out = |p: P2| {
        let by = |k: usize, by: f64| {
            let mut q = p;
            q[k] += by;
            q
        };
        let [x, y] = [0, 1].map(|k| value(by(k, small)) - value(by(k, -small)));
        let far = x.hypot(y);
        (far > 1e-3 * small).then(|| ([x / far, y / far], value(p) * 2.0 * small / far))
    };
    let mut onto = |mut p: P2| {
        for _ in 0..6 {
            let ([x, y], far) = out(p)?;
            p = [p[0] - far * x, p[1] - far * y];
        }
        Some((p, out(p)?.0))
    };
    let (first, mut way) = onto([on[u], on[v]])?;
    let (mut now, mut all, mut gone) = (first, vec![first], 0.0);
    for _ in 0..STEPS[1] as usize {
        // along the surface, and at a corner to where it goes on: with a smaller step until it got somewhere
        let mut by = step;
        let (next, turned) = loop {
            let ahead = onto([now[0] - by * way[1], now[1] + by * way[0]])?;
            let far = (ahead.0[0] - now[0]).hypot(ahead.0[1] - now[1]);
            if far > 0.3 * by && far < 1.7 * by || by < 1e-3 * step {
                break ahead;
            }
            by *= 0.5;
        };
        gone += (next[0] - now[0]).hypot(next[1] - now[1]);
        (now, way) = (next, turned);
        all.push(now);
        if gone > 3.0 * step && (now[0] - first[0]).hypot(now[1] - first[1]) < 0.9 * step {
            all.push(first);
            let place = |p: P2| {
                let mut q = on;
                (q[u], q[v]) = (p[0], p[1]);
                q
            };
            return Some(all.into_iter().map(place).collect());
        }
    }
    None
}
