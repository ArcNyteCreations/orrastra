// SPDX-License-Identifier: GPL-3.0-or-later
//! Smooth curves and surfaces pulled by points, each with a weight (Piegl and Tiller, The NURBS Book, 1997), and how far a place
//! is from such a surface: to its nearest point, found by Newton's method on each of the small sheets it is cut into.

use std::collections::HashMap;

use anyhow::{Result, ensure};

use crate::Tree;
use crate::sweep::{beside, outward};
use crate::vec3::{add, cross, dot, long, scale, sub};

type P3 = [f64; 3];
type P4 = [f64; 4];

/// The highest order, which is one more than the degree.
pub const MOST_ORDER: usize = 6;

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

/// How much each of the points around counts there.
fn basis(knots: &[f64], order: usize, t: f64, span: usize) -> [f64; MOST_ORDER] {
    let mut all = [0.0; MOST_ORDER];
    all[0] = 1.0;
    for p in 1..order {
        let low = all;
        all = [0.0; MOST_ORDER];
        for j in 0..p {
            let i = span + 1 + j - p;
            let (a, b) = (knots[i], knots[i + p]);
            let w = if b > a { low[j] / (b - a) } else { 0.0 };
            all[j] += (b - t) * w;
            all[j + 1] += (t - a) * w;
        }
    }
    all
}

/// A point of a curve through N numbers and a weight for each point.
pub fn curve_at<const N: usize>(points: &[([f64; N], f64)], knots: &[f64], order: usize, t: f64) -> [f64; N] {
    let s = span(knots, order, t);
    let part = basis(knots, order, t, s);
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
    size: f64,
    low: [f64; 2],
    high: [f64; 2],
    /// Whether it goes round there and meets itself.
    round: [bool; 2],
    /// All of it, in parts that are so little bent that the nearest place on one is quickly found. Beside each other they share the same
    /// edge, however small either is. The card gets the same ones.
    sheets: Vec<Sheet>,
    tree: Tree,
    out: f64,
}

impl Smooth {
    pub fn new(of: &Surface) -> Smooth {
        let bounds = |f: fn(f64, f64) -> f64, k: usize| of.points.iter().map(|p| p[k]).reduce(f).unwrap_or(0.0);
        let size = long(std::array::from_fn(|k| bounds(f64::max, k) - bounds(f64::min, k)));
        let mut made = Smooth {
            size,
            low: [0, 1].map(|k| of.knots[k][of.order[k] - 1]),
            high: [0, 1].map(|k| of.knots[k][of.many[k]]),
            round: [false; 2],
            sheets: sheets(of, 1e-4 * size),
            tree: Tree::default(),
            out: 1.0,
            of: of.clone(),
        };
        made.round = [0, 1].map(|k| {
            let (a, b) = (made.edge(k, made.low[k]), made.edge(k, made.high[k]));
            let off = a.iter().zip(&b).flat_map(|(a, b)| sub(*a, *b));
            off.fold(0f64, |a, x| a.max(x.abs())) <= 1e-9 * size
        });
        let volume = made.sheets.iter().map(|sheet| {
            let [i, j] = sheet.order.map(|order| order - 1);
            let [a, b, c, d] = [[0, 0], [i, 0], [i, j], [0, j]].map(|[i, j]| sheet.at(i, j));
            dot(cross(a, b), c) + dot(cross(a, c), d)
        });
        if of.solid && volume.sum::<f64>() < 0.0 {
            made.out = -1.0;
        }
        if of.solid {
            made.corners(1e-7 * size);
        }
        let boxes: Vec<_> = made.sheets.iter().map(Sheet::bounds).collect();
        made.tree = Tree::new(&boxes, &|| Ok(())).expect("nothing stops it");
        made
    }

    /// Works out which way the corners face: what each sheet there does, by the angle it takes up in the corner. Only that says for every place
    /// that is nearest to a corner whether it is inside (Baerentzen and Aanaes 2005, for meshes).
    fn corners(&mut self, near: f64) {
        let on = |p: P3| p.map(|x| (x / near).round() as i64);
        let mut all: HashMap<[i64; 3], P3> = HashMap::new();
        for sheet in &self.sheets {
            for corner in 0..4 {
                let (at, way) = sheet.corner(corner);
                let sum = all.entry(on(at)).or_default();
                *sum = add(*sum, way);
            }
        }
        for sheet in &mut self.sheets {
            sheet.corners = std::array::from_fn(|corner| {
                let [x, y, z] = on(sheet.corner(corner).0);
                // the same corner of another sheet may be rounded to the other side
                let beside = (0..27).map(|i| [x + i % 3 - 1, y + i / 3 % 3 - 1, z + i / 9 - 1]);
                let sum = beside
                    .filter_map(|at| all.get(&at))
                    .fold([0.0; 3], |sum, way| add(sum, *way));
                scale(sum, 1.0 / long(sum).max(1e-300))
            });
        }
    }

    /// Points along the edge where U (0) or V (1) is `end`.
    fn edge(&self, k: usize, end: f64) -> Vec<P3> {
        let other = 1 - k;
        let all = (0..17).map(|i| {
            let mut uv = [end; 2];
            uv[other] = self.low[other] + (self.high[other] - self.low[other]) * f64::from(i) / 16.0;
            self.place(uv)
        });
        all.collect()
    }

    fn place(&self, uv: [f64; 2]) -> P3 {
        let of = &self.of;
        let spans = [0, 1].map(|k| span(&of.knots[k], of.order[k], uv[k]));
        let parts = [0, 1].map(|k| basis(&of.knots[k], of.order[k], uv[k], spans[k]));
        let mut all = [0.0; 4];
        for i in 0..of.order[0] {
            let row = (spans[0] + 1 + i - of.order[0]) * of.many[1] + spans[1] + 1 - of.order[1];
            for (j, [x, y, z, w]) in of.points[row..][..of.order[1]].iter().enumerate() {
                let part = parts[0][i] * parts[1][j] * w;
                all = add4(all, [x * part, y * part, z * part, part]);
            }
        }
        [all[0], all[1], all[2]].map(|x| x / all[3])
    }

    /// Half of how thick it is. `Err` when what is inside belongs to it: then which way is out, as a sign.
    pub fn half(&self) -> std::result::Result<f64, f64> {
        if self.of.solid {
            Err(self.out)
        } else {
            Ok(0.5 * self.of.thickness)
        }
    }

    /// Its sheets, at most [`BESIDE`] that lie beside each other at a time.
    pub fn groups(&self) -> Vec<Vec<&Sheet>> {
        fn cut<'a>(sheets: &'a [Sheet], items: &[u32], into: &mut Vec<Vec<&'a Sheet>>) {
            if items.len() <= BESIDE {
                into.push(items.iter().map(|i| &sheets[*i as usize]).collect());
                return;
            }
            // the tree halved them the same way
            let (a, b) = items.split_at(items.len() / 2);
            cut(sheets, a, into);
            cut(sheets, b, into);
        }
        let mut all = Vec::new();
        cut(&self.sheets, self.tree.items(), &mut all);
        all
    }

    pub fn value(&self, p: P3) -> f64 {
        // how far, and how much the sheet looks toward the place there: that of two at an edge that does so more knows its side
        let mut best = (f64::INFINITY, 0.0);
        self.tree.search(
            f64::INFINITY,
            |low, high| beside(p, low.map(f64::from), high.map(f64::from)),
            |i, _| {
                let (far, to) = self.sheets[i as usize].nearest(p);
                let as_far = far < best.0 * (1.0 + 1e-9) + 1e-15;
                if far < best.0 * (1.0 - 1e-9) - 1e-15 || as_far && to.abs() > f64::abs(best.1) {
                    best = (far.min(best.0), to);
                }
                best.0 * (1.0 + 1e-9) + 1e-15
            },
        );
        match self.half() {
            Ok(half) => best.0 - half,
            Err(out) if best.1 * out < 0.0 => -best.0,
            Err(_) => best.0,
        }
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

fn add4(a: P4, b: P4) -> P4 {
    std::array::from_fn(|k| a[k] + b[k])
}

/// A surface in sheets of which none is bent much. What is smaller than `least` is never cut.
fn sheets(of: &Surface, least: f64) -> Vec<Sheet> {
    // they count beside each other only, and the card has no numbers for very large or very small ones
    let most = of.points.iter().map(|p| p[3]).fold(1e-300, f64::max);
    let stretches = |k: usize| {
        let knots = &of.knots[k];
        (of.order[k] - 1..of.many[k]).filter(move |i| knots[i + 1] > knots[*i])
    };
    let mut all = vec![];
    for i in stretches(0) {
        for j in stretches(1) {
            let [first, second] = [i + 1 - of.order[0], j + 1 - of.order[1]];
            let rows = (0..of.order[0]).map(|r| {
                let row = &of.points[(first + r) * of.many[1] + second..][..of.order[1]];
                let row: Vec<P4> = row
                    .iter()
                    .map(|[x, y, z, w]| [x * w, y * w, z * w, *w].map(|n| n / most))
                    .collect();
                between_knots(&row, &of.knots[1], j)
            });
            let rows: Vec<Vec<P4>> = rows.collect();
            let columns = (0..of.order[1]).map(|c| {
                let column: Vec<P4> = rows.iter().map(|row| row[c]).collect();
                between_knots(&column, &of.knots[0], i)
            });
            let columns: Vec<Vec<P4>> = columns.collect();
            let points = (0..of.order[0]).flat_map(|r| columns.iter().map(move |column| column[r]));
            let mut left = vec![Sheet {
                points: points.collect(),
                order: of.order,
                corners: [[0.0; 3]; 4],
            }];
            while let Some(sheet) = left.pop() {
                match sheet.bent(least) {
                    Some(k) => left.extend(sheet.halves(k)),
                    None => all.push(sheet),
                }
            }
        }
    }
    all
}

/// Part of a surface between two knots each way: points times their weights, and the weights (a Bezier patch). It begins and ends on those at
/// its corners. Rows as in [`Surface`].
#[derive(Clone, Debug)]
pub(crate) struct Sheet {
    pub points: Vec<P4>,
    pub order: [usize; 2],
    /// Which way all that meets in each corner faces, V the fastest. Only of what is solid.
    pub corners: [P3; 4],
}

/// So far, as part of its length, a sheet may be from being flat and evenly laid out.
const BENT: f64 = 0.25;
/// So many sheets are one step on the card, at most: it looks through these one by one.
const BESIDE: usize = 16;

impl Sheet {
    fn at(&self, i: usize, j: usize) -> P3 {
        let [x, y, z, w] = self.points[i * self.order[1] + j];
        [x / w, y / w, z / w]
    }

    /// Along which side it has to be cut in half, if it is bent too much. What is smaller than `least` is never cut.
    fn bent(&self, least: f64) -> Option<usize> {
        let off = [0, 1].map(|k| {
            let (many, across) = (self.order[k], self.order[1 - k]);
            let at = |i: usize, row: usize| if k == 0 { self.at(i, row) } else { self.at(row, i) };
            let (mut wide, mut off) = (0f64, 0f64);
            for row in 0..across {
                let [a, b] = [at(0, row), at(many - 1, row)];
                wide = wide.max((1..many).map(|i| long(sub(at(i, row), at(i - 1, row)))).sum());
                // points with more weight pull it to themselves
                let weight = |i: usize| self.points[if k == 0 { i * across + row } else { row * many + i }][3];
                let (w, v) = (weight(0), weight(many - 1));
                off = off.max(0.5 * long(sub(b, a)) * (w - v).abs() / (w + v));
                for i in 1..many - 1 {
                    let even = add(a, scale(sub(b, a), i as f64 / (many - 1) as f64));
                    off = off.max(long(sub(at(i, row), even)));
                }
            }
            // the sides it begins and ends on, where they go different ways
            let [one, other] = [0, many - 1].map(|i| sub(at(i, across - 1), at(i, 0)));
            let (a, b) = (long(one), long(other));
            let twist = if a.min(b) > least {
                long(sub(scale(one, 1.0 / a), scale(other, 1.0 / b)))
            } else {
                0.0
            };
            if wide <= least {
                0.0
            } else {
                (off / wide).max(0.25 * twist)
            }
        });
        let k = usize::from(off[1] > off[0]);
        (off[k] > BENT).then_some(k)
    }

    /// It lies within its points, and so within their box.
    fn bounds(&self) -> [crate::V3; 2] {
        let end = |f: fn(f64, f64) -> f64, k: usize| {
            self.points
                .iter()
                .map(|p| p[k] / p[3])
                .reduce(f)
                .expect("it has points")
        };
        outward(
            std::array::from_fn(|k| end(f64::min, k)),
            std::array::from_fn(|k| end(f64::max, k)),
        )
    }

    fn place(&self, t: [f64; 2], from: P3) -> OnSheet {
        let [us, vs] = [0, 1].map(|k| parts_at(self.order[k], t[k]));
        // by how often it is derived along U and V
        const WHICH: [[usize; 2]; 6] = [[0, 0], [1, 0], [0, 1], [2, 0], [1, 1], [0, 2]];
        let mut all = [[0.0; 4]; 6];
        for (points, u) in self.points.chunks(self.order[1]).zip(&us) {
            let mut rows = [[0.0; 4]; 3];
            for (d, row) in rows.iter_mut().enumerate() {
                for (p, v) in points.iter().zip(&vs) {
                    *row = add4(*row, p.map(|x| x * v[d]));
                }
            }
            for (sum, [du, dv]) in all.iter_mut().zip(WHICH) {
                *sum = add4(*sum, rows[dv].map(|x| x * u[du]));
            }
        }
        // the points come times their weights
        let over = 1.0 / all[0][3];
        let w = all.map(|p| p[3]);
        let p = all.map(|p| [p[0], p[1], p[2]]);
        let at = scale(p[0], over);
        let less =
            |k: usize, by: &[(P3, f64)]| scale(by.iter().fold(p[k], |all, (a, w)| sub(all, scale(*a, *w))), over);
        let (u, v) = (less(1, &[(at, w[1])]), less(2, &[(at, w[2])]));
        OnSheet {
            to: sub(from, at),
            u,
            v,
            uu: less(3, &[(u, 2.0 * w[1]), (at, w[3])]),
            uv: less(4, &[(u, w[2]), (v, w[1]), (at, w[4])]),
            vv: less(5, &[(v, 2.0 * w[2]), (at, w[5])]),
        }
    }

    /// How far a place is from it. And how much it faces that where it is nearest, below 0 from behind: 1 is straight. The same as `to_smooth` in
    /// shaders/recipe.slang.
    fn nearest(&self, p: P3) -> (f64, f64) {
        const GOES: usize = 24;
        let [i, j] = self.order.map(|order| order - 1);
        let to_corner = |on: [usize; 2]| long(sub(p, self.at(on[0] * i, on[1] * j)));
        let corner = [[0, 0], [1, 0], [0, 1], [1, 1]]
            .into_iter()
            .min_by(|a, b| to_corner(*a).total_cmp(&to_corner(*b)))
            .expect("there are four");
        let (mut t, mut best, mut way, mut part) = ([0.5; 2], [0.5; 2], [0.0; 2], 1.0);
        let (mut far, mut to, mut up) = (f64::INFINITY, [0.0; 3], [0.0; 3]);
        for go in 1..=GOES {
            let on = self.place(t, p);
            let now = long(on.to);
            if now <= far {
                (far, best, to, up) = (now, t, on.to, cross(on.u, on.v));
                (way, part) = (on.downhill(t), 1.0);
            } else {
                part *= 0.25;
            }
            t = [0, 1].map(|k| (best[k] + part * way[k]).clamp(0.0, 1.0));
            if go < GOES && (0..2).any(|k| (t[k] - best[k]).abs() >= 1e-12) {
                continue;
            }
            // from the hollow side a sheet can have several places that are nearer than all beside them
            if go < GOES && to_corner(corner) < far * (1.0 - 1e-9) {
                t = corner.map(|x| x as f64);
                continue;
            }
            // where all of an edge is one point there is no way up: a little beside it there is
            if long(up) <= 1e-3 * (dot(on.u, on.u) + dot(on.v, on.v)) {
                let on = self.place(best.map(|t| t + 0.01 * (0.5 - t)), p);
                up = cross(on.u, on.v);
            }
            break;
        }
        // in a corner no sheet alone knows the side
        if best.iter().all(|t| *t <= 1e-9 || *t >= 1.0 - 1e-9) {
            let all = self.corners[2 * best[0].round() as usize + best[1].round() as usize];
            if all != [0.0; 3] {
                up = all;
            }
        }
        (far, dot(to, up) / (far * long(up)).max(1e-300))
    }

    /// Where a corner is, V the fastest, and which way the sheet faces there, as long as the angle it takes up.
    fn corner(&self, corner: usize) -> (P3, P3) {
        let ends = self.order.map(|order| order - 1);
        let on = [corner / 2, corner % 2].map(|x| x as i64);
        let at = |i: i64, j: i64| self.at(i as usize, j as usize);
        let from: [i64; 2] = std::array::from_fn(|k| on[k] * ends[k] as i64);
        let here = at(from[0], from[1]);
        // along the side K to the first point that is another one, seen from this corner or the other end of the side across
        let along = |k: usize, far: bool| {
            let mut first = from;
            if far {
                first[1 - k] = ends[1 - k] as i64 - from[1 - k];
            }
            let start = at(first[0], first[1]);
            (1..=ends[k] as i64).find_map(|n| {
                let mut to = first;
                to[k] += if on[k] == 0 { n } else { -n };
                let way = sub(at(to[0], to[1]), start);
                (long(way) > 1e-9 * long(sub(start, at(0, 0))).max(1e-12)).then(|| scale(way, 1.0 / long(way)))
            })
        };
        // a side that is one point leaves the angle between the two beside it, and both its corners have half of that
        let (u, v, part) = match (along(0, false), along(1, false)) {
            (Some(u), Some(v)) => (u, v, 1.0),
            (Some(u), None) => (u, along(0, true).unwrap_or(u), 0.5),
            (None, Some(v)) => (along(1, true).unwrap_or(v), v, 0.5),
            (None, None) => return (here, [0.0; 3]),
        };
        let up = cross(u, v);
        let turned = if on[0] == on[1] { 1.0 } else { -1.0 };
        let angle = long(up).atan2(dot(u, v));
        (here, scale(up, part * turned * angle / long(up).max(1e-300)))
    }

    /// The middle of its points, and how far it is from there at most: a part of a surface lies between its points.
    pub fn ball(&self) -> (P3, f64) {
        let all = || self.points.iter().map(|[x, y, z, w]| [x / w, y / w, z / w]);
        let middle = scale(all().fold([0.0; 3], add), 1.0 / self.points.len() as f64);
        (middle, all().map(|p| long(sub(p, middle))).fold(0.0, f64::max))
    }

    /// The way across it, and how far it is at most from the plane through `middle` that faces that way.
    pub fn slab(&self, middle: P3) -> (P3, f64) {
        let [i, j] = self.order.map(|order| order - 1);
        let up = cross(sub(self.at(i, j), self.at(0, 0)), sub(self.at(0, j), self.at(i, 0)));
        let up = match long(up) {
            much if much > 1e-300 => scale(up, 1.0 / much),
            _ => [0.0, 0.0, 1.0],
        };
        let all = self.points.iter().map(|[x, y, z, w]| [x / w, y / w, z / w]);
        (up, all.map(|p| dot(sub(p, middle), up).abs()).fold(0.0, f64::max))
    }

    fn halves(&self, k: usize) -> [Sheet; 2] {
        let mut two = [self.clone(), self.clone()];
        let [rows, columns] = self.order;
        let (many, across) = (self.order[k], self.order[1 - k]);
        let place = |i: usize, row: usize| if k == 0 { i * columns + row } else { row * columns + i };
        debug_assert_eq!(rows * columns, self.points.len());
        for row in 0..across {
            let mut now: Vec<P4> = (0..many).map(|i| self.points[place(i, row)]).collect();
            for done in 0..many {
                two[0].points[place(done, row)] = now[0];
                two[1].points[place(many - 1 - done, row)] = now[many - 1 - done];
                for i in 0..many - 1 - done {
                    now[i] = std::array::from_fn(|c| 0.5 * (now[i][c] + now[i + 1][c]));
                }
            }
        }
        two
    }
}

/// The points of a curve between the knots `i` and `i + 1` alone, from those of the curve that count there (Ramshaw's blossoms).
fn between_knots(points: &[P4], knots: &[f64], i: usize) -> Vec<P4> {
    let p = points.len() - 1;
    let one = |second: usize| {
        let mut now = points.to_vec();
        for r in 1..=p {
            let t = knots[if r <= second { i + 1 } else { i }];
            for j in (r..=p).rev() {
                let (a, b) = (knots[i + j - p], knots[i + j + 1 - r]);
                let by = (t - a) / (b - a);
                now[j] = std::array::from_fn(|c| (1.0 - by) * now[j - 1][c] + by * now[j][c]);
            }
        }
        now[p]
    };
    (0..=p).map(one).collect()
}

/// How much each of the points along one side of a sheet counts, and how that changes once and twice.
fn parts_at(order: usize, t: f64) -> [[f64; 3]; MOST_ORDER] {
    let mut all = [[0.0; 3]; MOST_ORDER];
    all[0][0] = 1.0;
    for k in 1..order {
        for j in (0..=k).rev() {
            let a = if j < k { all[j] } else { [0.0; 3] };
            let b = if j > 0 { all[j - 1] } else { [0.0; 3] };
            let by = sub(b, a);
            all[j] = add(add(a, scale(by, t)), [0.0, by[0], 2.0 * by[1]]);
        }
    }
    all
}

/// A place on a sheet: from there to somewhere, and how it changes along U, along V, and both once more.
struct OnSheet {
    to: P3,
    u: P3,
    v: P3,
    uu: P3,
    uv: P3,
    vv: P3,
}

impl OnSheet {
    /// A step to where it is nearer, by Newton's method, no farther than to the next edge. Every bend downward is turned up, so it always
    /// goes down and leaves a saddle or a ridge quickly (Dauphin and others, 2014).
    fn downhill(&self, t: [f64; 2]) -> [f64; 2] {
        const EDGE: f64 = 1e-9;
        let (uu, vv) = (dot(self.u, self.u), dot(self.v, self.v));
        let least = 1e-12 * (uu + vv) + 1e-300;
        let one = [(uu + least).sqrt(), (vv + least).sqrt()]; // bends are judged by the meter
        let slope = [-dot(self.to, self.u) / one[0], -dot(self.to, self.v) / one[1]];
        let x = (uu - dot(self.to, self.uu)) / (one[0] * one[0]);
        let z = (vv - dot(self.to, self.vv)) / (one[1] * one[1]);
        let y = (dot(self.u, self.v) - dot(self.to, self.uv)) / (one[0] * one[1]);
        let half = 0.5 * (x - z);
        let (m, h) = (0.5 * (x + z), (half * half + y * y).sqrt());
        let (high, low) = ((m + h).abs().max(1e-6), (m - h).abs().max(1e-6));
        let (p, q) = if m - h > 1e-6 {
            (1.0, 0.0)
        } else if h > 0.0 {
            let p = (high - low) / (2.0 * h);
            (p, high - p * (m + h))
        } else {
            (0.0, high)
        };
        let (x, y, z) = (p * x + q, p * y, p * z + q);
        let all = (x * z - y * y).max(1e-12);
        let mut way = [
            -(z * slope[0] - y * slope[1]) / all,
            -(x * slope[1] - y * slope[0]) / all,
        ];
        // an edge that the way down leads out of holds it, and it still moves along that. If none does, one that this way leaves through
        let leaves = |by: [f64; 2]| [0, 1].map(|k| t[k] <= EDGE && by[k] < 0.0 || t[k] >= 1.0 - EDGE && by[k] > 0.0);
        let mut stops = leaves(slope.map(|x| -x));
        if stops == [false; 2] {
            stops = leaves(way);
        }
        if stops[1] {
            way[0] = -slope[0] / x;
        }
        if stops[0] {
            way[1] = -slope[1] / z;
        }
        let way = [0, 1].map(|k| if stops[k] { 0.0 } else { way[k] / one[k] });
        // beyond the next edge it may go uphill
        let room = [0, 1].map(|k| match way[k] {
            0.0 => f64::INFINITY,
            by if by > 0.0 => (1.0 - t[k]) / by,
            by => t[k] / -by,
        });
        way.map(|by| by * room[0].min(room[1]).min(1.0))
    }
}

/// Beside a crease and off the corners of a surface too, no point of it is nearer than its value says, and one is that near.
#[test]
fn its_value_is_how_far_its_nearest_point_is() {
    let mut roll = 1u64;
    let mut some = |far: f64| {
        roll = roll
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        far * ((roll >> 33) as f64 / f64::from(1u32 << 30) - 1.0)
    };
    for order in [[2, 2], [2, 4], [3, 3], [6, 4]] {
        let mut of = Surface::sheet([2.0; 2], [7, 6]);
        for p in &mut of.points {
            p[2] = some(0.4);
            p[3] = 1.2 + some(0.8);
        }
        of.order = order;
        of.knots = [0, 1].map(|k| end_knots(of.many[k], order[k]));
        let made = Smooth::new(&of);
        let all: Vec<P3> = (0..201 * 201)
            .map(|i| made.place([i % 201, i / 201].map(|i| f64::from(i) / 200.0)))
            .collect();
        let mut worst = 0f64;
        for _ in 0..500 {
            let p = [0; 3].map(|_| some(1.5));
            let far = all.iter().map(|q| long(sub(p, *q))).fold(f64::INFINITY, f64::min);
            let v = made.value(p);
            // one of several places that are nearer than all beside them may be missed, if it is hardly farther
            worst = worst.max(v / far);
            assert!(v > far - 0.02, "{v} for {far} at {p:?} of order {order:?}");
        }
        assert!(worst < 1.01, "{worst} times too far for order {order:?}");
    }
}

/// Where several creases meet in a corner, the sheet that looks most toward a place can have it on the wrong side: all of them together know.
/// Found by chance; how often the surface goes around these places is 0.
#[test]
fn a_corner_knows_what_is_inside() {
    let mut of = Surface::torus(0.8, 0.35);
    let columns = of.many[1];
    let moved = [
        [[-0.42, 0.34, 0.28], [-0.59, 0.20, -0.09], [-0.72, 0.34, -0.62]],
        [[-0.57, 0.13, 0.14], [-0.37, -0.10, 0.25], [-0.47, -0.04, -0.13]],
        [[-0.29, -0.26, 0.19], [-0.17, -0.52, -0.28], [-0.59, -0.67, -0.45]],
    ];
    for (i, row) in moved.iter().enumerate() {
        for (j, p) in row.iter().enumerate() {
            of.points[(3 + i) * columns + 3 + j][..3].copy_from_slice(p);
        }
    }
    let made = Smooth::new(&of);
    for p in [[-0.41, -0.04, 0.53], [-0.47, -0.11, 0.53]] {
        let (v, far) = (made.value(p), long(sub(p, moved[1][1])));
        assert!((v - far).abs() < 1e-9, "{v}, not {far}, at {p:?}");
    }
}
