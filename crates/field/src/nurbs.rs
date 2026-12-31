// SPDX-License-Identifier: GPL-3.0-or-later
//! Smooth curves and surfaces pulled by points, each with a weight (Piegl and Tiller, The NURBS Book, 1997), and how far a place
//! is from such a surface: to its nearest point, found by Newton's method from the nearest of many samples (Ma and Hewitt 2003).

use anyhow::{Result, ensure};

use crate::Tree;
use crate::sweep::{beside, outward};
use crate::vec3::{add, cross, dot, long, scale, sub};

type P3 = [f64; 3];
type P4 = [f64; 4];

/// The highest order, which is one more than the degree.
pub const MOST_ORDER: usize = 6;
/// Starts for Newton's method, taken from this many near samples so that they lie apart.
const STARTS: usize = 4;
const NEAR: usize = 48;
const TRIES: usize = 40;

/// Points in rows, those along V beside each other. The last of each point is its weight, above 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub points: Vec<P4>,
    pub many: [usize; 2],
    pub order: [usize; 2],
    /// As many as points and order together. They never go down.
    pub knots: [Vec<f64>; 2],
    pub thickness: f64,
    /// It closes on itself, and what is inside it belongs to it.
    pub solid: bool,
}

/// Knots of a curve that starts and ends on its end points.
pub fn end_knots(many: usize, order: usize) -> Vec<f64> {
    let inner = many - order + 2;
    let mut all = vec![0.0; order - 1];
    all.extend((0..inner).map(|i| i as f64 / (inner - 1) as f64));
    all.extend(vec![1.0; order - 1]);
    all
}

/// Whether these knots go with so many points.
pub fn check_knots(knots: &[f64], many: usize, order: usize) -> Result<()> {
    let need = many + order;
    ensure!(
        knots.len() == need && knots.iter().all(|k| k.is_finite()),
        "{many} points of order {order} need {need} knots, not {}",
        knots.len()
    );
    ensure!(
        knots.is_sorted() && knots[many] > knots[order - 1],
        "Knots never go down, and the last is above the first"
    );
    Ok(())
}

/// In which stretch between two knots a place on the curve lies.
fn span(knots: &[f64], order: usize, t: f64) -> usize {
    let many = knots.len() - order;
    let last = knots.partition_point(|k| *k < knots[many]).max(1) - 1;
    let i = knots.partition_point(|k| *k <= t).max(1) - 1;
    i.clamp(order - 1, last.max(order - 1))
}

/// How much each of the points around counts there, or how fast that changes.
fn basis(knots: &[f64], order: usize, t: f64, span: usize, deep: usize) -> [f64; MOST_ORDER] {
    let mut all = [0.0; MOST_ORDER];
    all[0] = if deep >= order { 0.0 } else { 1.0 };
    for k in 2..=order {
        // the last steps make the derivative
        let turned = k + deep > order;
        let (p, low) = (k - 1, all);
        all = [0.0; MOST_ORDER];
        for j in 0..p {
            let i = span + 1 + j - p;
            let (a, b) = (knots[i], knots[i + p]);
            let w = if b > a { low[j] / (b - a) } else { 0.0 };
            if turned {
                all[j] -= p as f64 * w;
                all[j + 1] += p as f64 * w;
            } else {
                all[j] += (b - t) * w;
                all[j + 1] += (t - a) * w;
            }
        }
    }
    all
}

/// A point of a curve through N numbers and a weight for each point.
pub fn curve_at<const N: usize>(points: &[([f64; N], f64)], knots: &[f64], order: usize, t: f64) -> [f64; N] {
    let s = span(knots, order, t);
    let part = basis(knots, order, t, s, 0);
    let (mut all, mut weight) = ([0.0; N], 0.0);
    for (j, part) in part.iter().enumerate().take(order) {
        let (at, w) = &points[s + 1 + j - order];
        weight += part * w;
        (0..N).for_each(|k| all[k] += part * w * at[k]);
    }
    all.map(|x| x / weight)
}

const ROOT: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// A whole turn in four arcs.
const ROUND: [[f64; 3]; 9] = [
    [1.0, 0.0, 1.0],
    [1.0, 1.0, ROOT],
    [0.0, 1.0, 1.0],
    [-1.0, 1.0, ROOT],
    [-1.0, 0.0, 1.0],
    [-1.0, -1.0, ROOT],
    [0.0, -1.0, 1.0],
    [1.0, -1.0, ROOT],
    [1.0, 0.0, 1.0],
];
const ROUND_KNOTS: [f64; 12] = [0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0];

impl Surface {
    /// An outline of distances from Z, heights and weights, turned all the way round Z.
    fn turned(outline: &[[f64; 3]], order: usize, knots: &[f64]) -> Surface {
        let rows = ROUND
            .iter()
            .flat_map(|[c, s, w]| outline.iter().map(move |[r, z, v]| [r * c, r * s, *z, w * v]));
        Surface {
            points: rows.collect(),
            many: [9, outline.len()],
            order: [3, order],
            knots: [ROUND_KNOTS.to_vec(), knots.to_vec()],
            thickness: 0.0,
            solid: false,
        }
    }

    /// Whether points that somebody wrote down make a surface.
    pub fn check(&self) -> Result<()> {
        let [u, v] = self.many;
        ensure!(
            u >= 2 && v >= 2 && Some(self.points.len()) == u.checked_mul(v),
            "A surface needs as many points as its rows and columns say, at least 2 of each"
        );
        ensure!(
            self.points.iter().flatten().all(|x| x.is_finite()) && self.points.iter().all(|p| p[3] > 0.0),
            "Each point of a surface needs a place and a weight above 0"
        );
        for k in 0..2 {
            let most = MOST_ORDER.min(self.many[k]);
            ensure!(
                (2..=most).contains(&self.order[k]),
                "The order of a surface with {} points is 2 to {most}",
                self.many[k]
            );
            check_knots(&self.knots[k], self.many[k], self.order[k])?;
        }
        Ok(())
    }

    pub fn sheet(size: [f64; 2], many: [usize; 2]) -> Surface {
        let order = many.map(|n| n.min(4));
        let along = |k: usize, i: usize| (i as f64 / (many[k] - 1) as f64 - 0.5) * size[k];
        let all = (0..many[0]).flat_map(|i| (0..many[1]).map(move |j| (i, j)));
        Surface {
            points: all.map(|(i, j)| [along(0, i), along(1, j), 0.0, 1.0]).collect(),
            many,
            order,
            knots: [0, 1].map(|k| end_knots(many[k], order[k])),
            thickness: 0.0,
            solid: false,
        }
    }

    pub fn tube(radius: f64, height: f64) -> Surface {
        let outline = [-0.5, 0.5].map(|z| [radius, z * height, 1.0]);
        Surface::turned(&outline, 2, &[0.0, 0.0, 1.0, 1.0])
    }

    pub fn sphere(r: f64) -> Surface {
        let outline = [
            [0.0, -r, 1.0],
            [r, -r, ROOT],
            [r, 0.0, 1.0],
            [r, r, ROOT],
            [0.0, r, 1.0],
        ];
        let knots = [0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
        Surface {
            solid: true,
            ..Surface::turned(&outline, 3, &knots)
        }
    }

    pub fn torus(ring: f64, tube: f64) -> Surface {
        let outline = ROUND.map(|[x, y, w]| [x * tube + ring, y * tube, w]);
        Surface {
            solid: true,
            ..Surface::turned(&outline, 3, &ROUND_KNOTS)
        }
    }

    /// Whether it closes on itself: its edges meet, or shrink to a point.
    pub fn closes(&self) -> bool {
        let made = Smooth::new(self);
        (0..2).all(|k| {
            made.round[k]
                || [made.low[k], made.high[k]].into_iter().all(|end| {
                    let edge = made.edge(k, end);
                    let spread = |i: usize| {
                        let all = edge.iter().map(|p| p[i]);
                        all.clone().fold(f64::MIN, f64::max) - all.fold(f64::MAX, f64::min)
                    };
                    (0..3).all(|i| spread(i) <= 1e-9 * made.size)
                })
        })
    }
}

/// A surface made ready to be measured.
#[derive(Debug)]
pub(crate) struct Smooth {
    of: Surface,
    /// The points times their weights, and the weights.
    points: Vec<P4>,
    size: f64,
    low: [f64; 2],
    high: [f64; 2],
    /// Whether it goes round there and meets itself.
    round: [bool; 2],
    /// Between two samples, at most.
    step: [f64; 2],
    samples: Vec<([f64; 2], P3)>,
    tree: Tree,
    /// Farther than this from its nearest sample no place on the surface is.
    apart: f64,
    out: f64,
}

/// A place on it, and how that changes: along U, along V, and both once more.
struct Place {
    at: P3,
    u: P3,
    v: P3,
    uu: P3,
    uv: P3,
    vv: P3,
}

impl Smooth {
    pub fn new(of: &Surface) -> Smooth {
        let bounds = |f: fn(f64, f64) -> f64, k: usize| of.points.iter().map(|p| p[k]).reduce(f).unwrap_or(0.0);
        let size = long(std::array::from_fn(|k| bounds(f64::max, k) - bounds(f64::min, k)));
        let mut made = Smooth {
            points: of.points.iter().map(|[x, y, z, w]| [x * w, y * w, z * w, *w]).collect(),
            size,
            low: [0, 1].map(|k| of.knots[k][of.order[k] - 1]),
            high: [0, 1].map(|k| of.knots[k][of.many[k]]),
            round: [false; 2],
            step: [0.0; 2],
            samples: vec![],
            tree: Tree::default(),
            apart: 0.0,
            out: 1.0,
            of: of.clone(),
        };
        made.round = [0, 1].map(|k| {
            let (a, b) = (made.edge(k, made.low[k]), made.edge(k, made.high[k]));
            let off = a.iter().zip(&b).flat_map(|(a, b)| sub(*a, *b));
            off.fold(0f64, |a, x| a.max(x.abs())) <= 1e-9 * size
        });
        // a few in each stretch between two knots, and both ends
        let along: [Vec<f64>; 2] = [0, 1].map(|k| {
            let mut knots: Vec<f64> = of.knots[k].iter().map(|x| x.clamp(made.low[k], made.high[k])).collect();
            knots.dedup();
            let per = 3 * of.order[k];
            let parts = knots.windows(2).flat_map(|w| {
                let (a, b) = (w[0], w[1]);
                (0..per).map(move |i| a + (b - a) * i as f64 / per as f64)
            });
            parts.chain([made.high[k]]).collect()
        });
        made.step = [0, 1].map(|k| along[k].windows(2).fold(0f64, |a, w| a.max(w[1] - w[0])));
        let wide = along[1].len();
        let mut all = vec![];
        for u in &along[0] {
            for v in &along[1] {
                all.push(([*u, *v], made.place([*u, *v], 1)));
            }
        }
        let at = |i: usize, j: usize| all[i * wide + j].1.at;
        let (mut volume, mut apart) = (0.0, 0f64);
        for i in 0..along[0].len() - 1 {
            for j in 0..wide - 1 {
                let [a, b, c, d] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                volume += dot(cross(a, b), c) + dot(cross(a, c), d);
                apart = apart.max(long(sub(a, c))).max(long(sub(b, d)));
            }
        }
        made.apart = apart;
        if of.solid && volume < 0.0 {
            made.out = -1.0;
        }
        // Not the second edge where it meets itself, nor an edge that is one point: Newton could not tell where to go there.
        let whole = [0, 1].map(|k| made.high[k] - made.low[k]);
        let good = |(uv, p): &([f64; 2], Place)| {
            (long(p.u) * whole[0]).min(long(p.v) * whole[1]) > 1e-9 * size
                && (0..2).all(|k| !made.round[k] || uv[k] < made.high[k])
        };
        let some = all.iter().any(good);
        let samples: Vec<_> = all
            .iter()
            .filter(|s| !some || good(s))
            .map(|(uv, p)| (*uv, p.at))
            .collect();
        let boxes: Vec<_> = samples.iter().map(|(_, p)| outward(*p, *p)).collect();
        made.tree = Tree::new(&boxes, &|| Ok(())).expect("nothing stops it");
        made.samples = samples;
        made
    }

    /// Points along the edge where U (0) or V (1) is `end`.
    fn edge(&self, k: usize, end: f64) -> Vec<P3> {
        let other = 1 - k;
        let all = (0..17).map(|i| {
            let mut uv = [end; 2];
            uv[other] = self.low[other] + (self.high[other] - self.low[other]) * f64::from(i) / 16.0;
            self.place(uv, 0).at
        });
        all.collect()
    }

    /// `deep`: how many times it is derived.
    fn place(&self, uv: [f64; 2], deep: usize) -> Place {
        let of = &self.of;
        let spans = [0, 1].map(|k| span(&of.knots[k], of.order[k], uv[k]));
        let parts: [[[f64; MOST_ORDER]; 3]; 2] = std::array::from_fn(|k| {
            std::array::from_fn(|d| match d <= deep {
                true => basis(&of.knots[k], of.order[k], uv[k], spans[k], d),
                false => [0.0; MOST_ORDER],
            })
        });
        let mut all = [[0.0; 4]; 6];
        const WHICH: [[usize; 2]; 6] = [[0, 0], [1, 0], [0, 1], [2, 0], [1, 1], [0, 2]];
        let many = [1, 3, 6][deep];
        for i in 0..of.order[0] {
            let row = (spans[0] + 1 + i - of.order[0]) * of.many[1] + spans[1] + 1 - of.order[1];
            let points = &self.points[row..][..of.order[1]];
            // along V first
            let mut rows = [[0.0; 4]; 3];
            for (d, sum) in rows.iter_mut().enumerate().take(deep + 1) {
                for (p, part) in points.iter().zip(&parts[1][d]) {
                    (0..4).for_each(|k| sum[k] += part * p[k]);
                }
            }
            for (sum, [du, dv]) in all.iter_mut().zip(WHICH).take(many) {
                (0..4).for_each(|k| sum[k] += parts[0][du][i] * rows[dv][k]);
            }
        }
        let w = all[0][3];
        let three = |p: P4| [p[0], p[1], p[2]];
        let at = scale(three(all[0]), 1.0 / w);
        let once = |p: P4| scale(sub(three(p), scale(at, p[3])), 1.0 / w);
        let (u, v) = (once(all[1]), once(all[2]));
        let twice = |p: P4, a: f64, x: P3, b: f64, y: P3| {
            let rest = add(add(scale(x, a), scale(y, b)), scale(at, p[3]));
            scale(sub(three(p), rest), 1.0 / w)
        };
        let (wu, wv) = (all[1][3], all[2][3]);
        Place {
            at,
            u,
            v,
            uu: twice(all[3], wu, u, wu, u),
            uv: twice(all[4], wu, v, wv, u),
            vv: twice(all[5], wv, v, wv, v),
        }
    }

    /// Kept on the surface: round again where it meets itself, else no farther than its edge.
    fn hold(&self, uv: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|k| match self.round[k] {
            true => self.low[k] + (uv[k] - self.low[k]).rem_euclid(self.high[k] - self.low[k]),
            false => uv[k].clamp(self.low[k], self.high[k]),
        })
    }

    fn nearest(&self, p: P3) -> (f64, [f64; 2]) {
        // the nearest samples, sorted
        let mut near: Vec<(f64, u32)> = Vec::with_capacity(NEAR + 1);
        let most = |near: &Vec<(f64, u32)>| match near.get(NEAR - 1) {
            Some(last) => last.0,
            None => f64::INFINITY,
        };
        self.tree.search(
            f64::INFINITY,
            |low, high| beside(p, low.map(f64::from), high.map(f64::from)),
            |i, _| {
                let far = long(sub(self.samples[i as usize].1, p));
                if far < most(&near) {
                    let at = near.partition_point(|(d, j)| *d < far || *d == far && *j < i);
                    near.insert(at, (far, i));
                    near.truncate(NEAR);
                }
                most(&near)
            },
        );
        let mut best = (f64::INFINITY, [0.0; 2]);
        for _ in 0..STARTS {
            let Some((far, i)) = near.first().copied() else { break };
            if far - self.apart > best.0 {
                break; // nothing around it can be nearer
            }
            let uv = self.samples[i as usize].0;
            near.retain(|(_, j)| {
                let other = self.samples[*j as usize].0;
                (0..2).any(|k| {
                    let mut off = (other[k] - uv[k]).abs();
                    if self.round[k] {
                        off = off.min(self.high[k] - self.low[k] - off);
                    }
                    off > 2.5 * self.step[k]
                })
            });
            let found = self.newton(p, uv);
            if found.0 < best.0 {
                best = found;
            }
        }
        best
    }

    fn newton(&self, p: P3, start: [f64; 2]) -> (f64, [f64; 2]) {
        let (mut best, mut far) = (start, f64::INFINITY);
        let (mut now, mut way, mut part) = (start, [0f64; 2], 1f64);
        for i in 0..TRIES {
            let s = self.place(now, 2);
            let r = sub(s.at, p);
            let good = dot(r, r) <= far;
            if good {
                (best, far, part) = (now, dot(r, r), 1.0);
            } else {
                part *= 0.25;
            }
            let moves = (0..2).any(|k| (part * way[k]).abs() > 1e-14 * (self.high[k] - self.low[k]));
            if i > 0 && !moves {
                break;
            }
            if good {
                let (f, g) = (dot(r, s.u), dot(r, s.v));
                let (uu, vv) = (dot(s.u, s.u), dot(s.v, s.v));
                let bent = [uu + dot(r, s.uu), dot(s.u, s.v) + dot(r, s.uv), vv + dot(r, s.vv)];
                let [a, b, c] = uphill(bent, uu, vv);
                // an edge it would leave through holds that one, and the other still moves
                let stop: [bool; 2] = std::array::from_fn(|k| {
                    let h = [f, g][k];
                    !self.round[k] && (now[k] <= self.low[k] && h > 0.0 || now[k] >= self.high[k] && h < 0.0)
                });
                let all = a * c - b * b;
                let u = if stop[1] { -f / a } else { -(c * f - b * g) / all };
                let v = if stop[0] { -g / c } else { -(a * g - b * f) / all };
                let to = [u, v];
                way = std::array::from_fn(|k| match stop[k] {
                    true => 0.0,
                    false => to[k].clamp(-2.0 * self.step[k], 2.0 * self.step[k]),
                });
            }
            now = self.hold([0, 1].map(|k| best[k] + part * way[k]));
        }
        (far.sqrt(), best)
    }

    /// Which way is out. From four places around, so there is one at a pole and at a crease too.
    fn normal(&self, uv: [f64; 2]) -> P3 {
        let mut all = [0.0; 3];
        for (a, b) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            let e = [0, 1].map(|k| 1e-5 * (self.high[k] - self.low[k]));
            let s = self.place(self.hold([uv[0] + a * e[0], uv[1] + b * e[1]]), 1);
            let n = cross(s.u, s.v);
            let long = long(n);
            all = add(all, scale(n, if long > 0.0 { 1.0 / long } else { 1.0 }));
        }
        scale(all, self.out)
    }

    pub fn value(&self, p: P3) -> f64 {
        let (mut far, uv) = self.nearest(p);
        if self.of.solid && dot(sub(p, self.place(uv, 0).at), self.normal(uv)) < 0.0 {
            far = -far;
        }
        far - 0.5 * self.of.thickness
    }

    /// It lies within its points, and so within their box.
    pub fn bounds(&self) -> [P3; 2] {
        let end = |f: fn(f64, f64) -> f64, by: f64| -> P3 {
            std::array::from_fn(|k| self.of.points.iter().map(|p| p[k]).reduce(f).unwrap_or(0.0) + by)
        };
        let half = 0.5 * self.of.thickness;
        [end(f64::min, -half), end(f64::max, half)]
    }
}

/// Second derivatives with every bend downward turned up, so that a step by them always goes down and leaves a saddle or a ridge
/// quickly (Dauphin and others, 2014). `uu` and `vv` are the squared lengths of the first ones: bends are judged by the meter.
fn uphill([a, b, c]: [f64; 3], uu: f64, vv: f64) -> [f64; 3] {
    let least = 1e-9 * (uu + vv) + 1e-300;
    let (u, v) = ((uu + least).sqrt(), (vv + least).sqrt());
    let (x, y, z) = (a / (u * u), b / (u * v), c / (v * v));
    let half = 0.5 * (x - z);
    let (m, h) = (0.5 * (x + z), (half * half + y * y).sqrt());
    let (high, low) = ((m + h).abs().max(1e-9), (m - h).abs().max(1e-9));
    let (p, q) = if m - h > 1e-9 {
        (1.0, 0.0)
    } else if h > 0.0 {
        let p = (high - low) / (2.0 * h);
        (p, high - p * (m + h))
    } else {
        (0.0, high)
    };
    [(p * x + q) * u * u, p * y * u * v, (p * z + q) * v * v]
}
