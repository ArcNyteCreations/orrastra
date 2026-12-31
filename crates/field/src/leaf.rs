// SPDX-License-Identifier: GPL-3.0-or-later
//! The solids a shape starts from: how far a place is from each, in its own axes and in meters.

use std::sync::Arc;

use crate::nurbs::Smooth;
use crate::shape::{Bend, Contour, Ends, Pattern, Pulled};
use crate::solid::{both, drawn, regular};
use crate::sweep::Swept;
use crate::vec3::{add, cross, dot, long, scale, sub, unit};

type P3 = [f64; 3];

/// So far something without an end goes on: where it is said to end, and where it surely does.
const ENDLESS: [f64; 2] = [1e3, 1e6];

#[derive(Debug)]
pub(crate) enum Leaf {
    Pulled(Outlined),
    /// Bottom and top radius, half the height.
    Cone(P3),
    /// Ring and tube.
    Torus([f64; 2]),
    HalfSpace(P3, f64),
    Revolved(Vec<[f64; 2]>),
    Sweep(Swept),
    Surface(Smooth),
    Lattice(Pattern, f64, f64),
    Edge(Box<Along>),
    Rim {
        face: [P3; 2],
        middle: P3,
        radius: f64,
        hole: bool,
        size: f64,
        flat: bool,
        outside: bool,
    },
}

/// What [`Pulled`] says of its outline and ends.
#[derive(Debug)]
pub(crate) struct Outlined {
    pub outline: Outline,
    pub half: [f64; 2],
    pub tall: f64,
    pub corner: Bend,
    pub low: Bend,
    pub high: Bend,
    pub ends: Ends,
    pub wall: f64,
    names: Vec<Arc<str>>,
}

#[derive(Debug)]
pub(crate) enum Outline {
    Box,
    Circle,
    Sides(u32),
    Drawn(Vec<[f64; 2]>),
}

/// The piece along an edge.
#[derive(Debug)]
pub(crate) struct Along {
    pub normals: [P3; 2],
    pub from: P3,
    pub middle: P3,
    /// Along the edge, into the piece, and across.
    pub axes: [P3; 3],
    pub half: P3,
    pub size: f64,
    pub flat: bool,
    pub outside: bool,
}

impl Bend {
    fn both(self, a: f64, b: f64) -> f64 {
        both(a, b, self.size, self.flat && self.size > 0.0)
    }

    /// With a sharp corner where it has no size.
    fn cut(self, a: f64, b: f64) -> f64 {
        if self.size > 0.0 {
            both(a, b, self.size, self.flat)
        } else {
            a.max(b)
        }
    }
}

impl Leaf {
    pub fn pulled(p: &Pulled) -> Leaf {
        let outline = match &p.outline {
            Contour::Box => Outline::Box,
            Contour::Circle => Outline::Circle,
            Contour::Sides(n) => Outline::Sides(*n),
            Contour::Drawn(points) => Outline::Drawn(points.clone()),
        };
        Leaf::Pulled(Outlined {
            outline,
            half: p.half,
            tall: p.tall,
            corner: p.corner,
            low: p.low,
            high: p.high,
            ends: p.ends,
            wall: p.wall,
            names: p.names.clone(),
        })
    }

    pub fn edge([a, b]: [[P3; 2]; 2], ends: [P3; 2], size: f64, flat: bool, outside: bool) -> Leaf {
        let (n0, n1) = (a[0], b[0]);
        let along = unit(cross(n0, n1));
        let into = scale(unit(add(n0, n1)), if outside { -1.0 } else { 1.0 });
        let far = dot(sub(ends[1], ends[0]), along);
        Leaf::Edge(Box::new(Along {
            normals: [n0, n1],
            from: ends[0],
            middle: scale(add(ends[0], ends[1]), 0.5),
            axes: [along, into, cross(along, into)],
            half: [0.5 * far.max(1e-9), 2.0 * size, 2.0 * size],
            size,
            flat,
            outside,
        }))
    }

    /// What the face nearest to a place on it is called.
    pub fn face(&self, p: P3) -> String {
        let out = p[0].hypot(p[1]);
        match self {
            Leaf::Pulled(pulled) => pulled.face(p),
            Leaf::Cone([low, high, tall]) => {
                let side = (2.0 * tall).hypot(low - high);
                let beside = (out - 0.5 * (low + high) + 0.5 * (low - high) * p[2] / tall) * 2.0 * tall / side;
                if p[2].abs() - tall > beside {
                    end(p[2])
                } else {
                    "wall".into()
                }
            }
            Leaf::Revolved(points) => format!("s{}", nearest([out, p[2]], points)),
            _ => "wall".into(),
        }
    }

    /// How fast the value grows outside of its box with the distance to it, at least.
    pub fn grows(&self) -> f64 {
        match self {
            Leaf::Pulled(p) => {
                let flat = [p.corner, p.low, p.high].iter().any(|b| b.flat && b.size > 0.0);
                if flat || p.ends == Ends::Cut {
                    1.0 / 3f64.sqrt()
                } else {
                    1.0
                }
            }
            _ => 1.0,
        }
    }

    /// How fast the value changes with the place, at most.
    pub fn slope(&self) -> f64 {
        match self {
            Leaf::Lattice(Pattern::Gyroid, ..) => 3f64.sqrt() / 1.5,
            Leaf::Lattice(Pattern::SchwarzP, ..) => 3f64.sqrt() / 1.6,
            Leaf::Edge(..) | Leaf::Rim { .. } => std::f64::consts::SQRT_2,
            _ => 1.0,
        }
    }

    /// The box the old app gives, and one that surely holds it.
    pub fn bounds(&self) -> [[P3; 2]; 2] {
        let even = |h: P3| [h.map(|x| -x), h];
        let one = match self {
            Leaf::Pulled(p) => {
                let around = |points: &mut dyn Iterator<Item = [f64; 2]>, more: f64| {
                    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
                    for q in points {
                        low = [0, 1].map(|k| low[k].min(q[k]));
                        high = [0, 1].map(|k| high[k].max(q[k]));
                    }
                    [
                        [low[0] - more, low[1] - more, -p.tall],
                        [high[0] + more, high[1] + more, p.tall],
                    ]
                };
                match &p.outline {
                    Outline::Box => even([p.half[0], p.half[1], p.tall]),
                    Outline::Circle => even([p.half[0], p.half[0], p.tall]),
                    Outline::Sides(n) => {
                        let mut points = (0..*n).map(|i| {
                            let turn = std::f64::consts::PI * (2.0 * f64::from(i) / f64::from(*n) + 0.5);
                            let (sin, cos) = libm::sincos(turn);
                            [p.half[0] * cos, p.half[0] * sin]
                        });
                        around(&mut points, 0.0)
                    }
                    Outline::Drawn(points) => around(&mut points.iter().copied(), p.corner.size),
                }
            }
            Leaf::Cone([a, b, h]) => even([a.max(*b), a.max(*b), *h]),
            Leaf::Torus([ring, tube]) => even([ring + tube, ring + tube, *tube]),
            Leaf::HalfSpace(n, offset) => {
                return ENDLESS.map(|far| {
                    let [mut low, mut high] = even([far; 3]);
                    for k in 0..3 {
                        // square to an axis it ends there
                        if n[k].abs() == 1.0 {
                            let (end, up) = (offset.clamp(-far, far), n[k] > 0.0);
                            if up { high[k] = end } else { low[k] = -end }
                        }
                    }
                    [low, high]
                });
            }
            Leaf::Revolved(points) => {
                let r = points.iter().fold(0f64, |a, p| a.max(p[0].abs()));
                let end = |f: fn(f64, f64) -> f64| points.iter().map(|p| p[1]).reduce(f).unwrap_or(0.0);
                [[-r, -r, end(f64::min)], [r, r, end(f64::max)]]
            }
            Leaf::Sweep(swept) => swept.bounds(),
            Leaf::Surface(smooth) => smooth.bounds(),
            Leaf::Lattice(..) => return ENDLESS.map(|far| even([far; 3])),
            Leaf::Edge(e) => {
                let along = scale(e.axes[0], e.half[0]);
                let ends = [sub(e.middle, along), add(e.middle, along)];
                [
                    std::array::from_fn(|i| ends[0][i].min(ends[1][i]) - 3.0 * e.size),
                    std::array::from_fn(|i| ends[0][i].max(ends[1][i]) + 3.0 * e.size),
                ]
            }
            Leaf::Rim {
                face: [normal, on],
                middle,
                radius,
                size,
                ..
            } => {
                let at = add(*middle, scale(*normal, dot(sub(*on, *middle), *normal)));
                let far = radius + 3.0 * size;
                [at.map(|x| x - far), at.map(|x| x + far)]
            }
        };
        [one; 2]
    }

    pub fn value(&self, p: P3) -> f64 {
        let [x, y, z] = p;
        let out = || (x * x + y * y).sqrt();
        match self {
            Leaf::Pulled(o) => o.value(p),
            Leaf::Cone([a, b, h]) => {
                let out = out();
                let (k1, k2) = ([*b, *h], [b - a, 2.0 * h]);
                let ca = [out - out.min(if z < 0.0 { *a } else { *b }), z.abs() - h];
                let t =
                    (((k1[0] - out) * k2[0] + (k1[1] - z) * k2[1]) / (k2[0] * k2[0] + k2[1] * k2[1])).clamp(0.0, 1.0);
                let cb = [out - k1[0] + k2[0] * t, z - k1[1] + k2[1] * t];
                let s = if cb[0] < 0.0 && ca[1] < 0.0 { -1.0 } else { 1.0 };
                s * (ca[0] * ca[0] + ca[1] * ca[1])
                    .min(cb[0] * cb[0] + cb[1] * cb[1])
                    .sqrt()
            }
            Leaf::Torus([ring, tube]) => {
                let off = out() - ring;
                (off * off + z * z).sqrt() - tube
            }
            Leaf::HalfSpace(n, offset) => dot(*n, p) - offset,
            Leaf::Revolved(points) => drawn([out(), z], points.iter().copied()),
            Leaf::Sweep(swept) => swept.value(p),
            Leaf::Surface(smooth) => smooth.value(p),
            Leaf::Lattice(pattern, cell, thick) => lattice(*pattern, *cell, p) - 0.5 * thick,
            Leaf::Edge(e) => {
                let to = sub(p, e.from);
                let body = taken(e.normals.map(|n| dot(to, n)), e.size, e.flat, e.outside);
                let q = e.axes.map(|a| dot(sub(p, e.middle), a));
                let q: P3 = std::array::from_fn(|i| q[i].abs() - e.half[i]);
                body.max(long(q.map(|x| x.max(0.0))) + q[0].max(q[1]).max(q[2]).min(0.0))
            }
            Leaf::Rim {
                face: [normal, on],
                middle,
                radius,
                hole,
                size,
                flat,
                outside,
            } => {
                let h0 = dot(sub(p, *on), *normal);
                let q = sub(p, *middle);
                let past = long(sub(q, scale(*normal, dot(q, *normal)))) - radius;
                let h1 = if *hole { -past } else { past };
                let body = taken([h0, h1], *size, *flat, *outside);
                body.max((h0 * h0 + past * past).sqrt() - 2.5 * size)
            }
        }
    }
}

/// Between the sharp edge of two faces and what replaces it.
fn taken([a, b]: [f64; 2], size: f64, flat: bool, outside: bool) -> f64 {
    if outside {
        a.max(b).max(-both(a, b, size, flat))
    } else {
        (-both(-a, -b, size, flat)).max(-a.min(b))
    }
}

fn lattice(pattern: Pattern, cell: f64, p: P3) -> f64 {
    if pattern == Pattern::Cubic {
        let [x, y, z] = p.map(|x| {
            let on = x + 0.5 * cell;
            (on - cell * (on / cell).floor() - 0.5 * cell).abs()
        });
        let far = |a: f64, b: f64| (a * a + b * b).sqrt();
        return far(y, z).min(far(x, z)).min(far(x, y));
    }
    let k = 2.0 * std::f64::consts::PI / cell;
    let [(sx, cx), (sy, cy), (sz, cz)] = p.map(|x| libm::sincos(x * k));
    // divided by how steep it is on its surface, about
    match pattern {
        Pattern::Gyroid => (sx * cy + sy * cz + sz * cx).abs() / (1.5 * k),
        _ => (cx + cy + cz).abs() / (1.6 * k),
    }
}

fn end(z: f64) -> String {
    (if z > 0.0 { "+z" } else { "-z" }).into()
}

/// The number of the side of an outline that is nearest.
fn nearest(p: [f64; 2], points: &[[f64; 2]]) -> usize {
    let far = |i: usize| drawn(p, [points[i], points[(i + 1) % points.len()]].into_iter()).abs();
    (0..points.len())
        .min_by(|a, b| far(*a).total_cmp(&far(*b)))
        .unwrap_or_default()
}

impl Outlined {
    /// As [`Pulled::side`] reads it. The inside of a wall says so.
    fn face(&self, [x, y, z]: P3) -> String {
        let out = x.hypot(y);
        let (beside, name) = match &self.outline {
            Outline::Box => {
                let [a, b] = [x.abs() - self.half[0], y.abs() - self.half[1]];
                let (far, at, name) = if a > b { (a, x, 'x') } else { (b, y, 'y') };
                (far, format!("{}{name}", if at > 0.0 { '+' } else { '-' }))
            }
            Outline::Circle => (out - self.half[0], "wall".into()),
            Outline::Sides(n) => {
                let n = (*n).max(3);
                // from the corner at +Y on
                let on = (x.atan2(y) / std::f64::consts::TAU * f64::from(n)).floor() as i64;
                (
                    regular(x, y, n, self.half[0], 0.0),
                    format!("s{}", on.rem_euclid(i64::from(n))),
                )
            }
            Outline::Drawn(points) => {
                let i = nearest([x, y], points);
                let name = self.names.get(i).map_or_else(|| i.to_string(), |id| id.to_string());
                (
                    drawn([x, y], points.iter().copied()) - self.corner.size,
                    format!("s{name}"),
                )
            }
        };
        let is_inner = self.wall > 0.0 && beside < -0.5 * self.wall;
        let beside = if is_inner { -beside - self.wall } else { beside };
        match z.abs() - self.tall > beside {
            true => end(z),
            false if is_inner => name + ", inside",
            false => name,
        }
    }

    fn value(&self, [x, y, z]: P3) -> f64 {
        let sides = [x.abs() - self.half[0], y.abs() - self.half[1]];
        if self.ends == Ends::Block {
            let flat = Bend {
                flat: true,
                ..self.corner
            };
            let end = z.abs() - self.tall;
            let sharp = sides[0].max(sides[1]).max(end);
            if flat.size <= 0.0 {
                return Bend::default().both(Bend::default().both(sides[0], sides[1]), end);
            }
            let cut = (sides[0] + sides[1]).max(sides[1] + end).max(sides[0] + end) + flat.size;
            return sharp.max(cut * std::f64::consts::FRAC_1_SQRT_2);
        }
        let mut side = match &self.outline {
            Outline::Box => self.corner.both(sides[0], sides[1]),
            Outline::Circle => (x * x + y * y).sqrt() - self.half[0],
            Outline::Sides(n) => regular(x, y, (*n).max(3), self.half[0], self.corner.size),
            Outline::Drawn(points) => drawn([x, y], points.iter().copied()) - self.corner.size,
        };
        if self.wall > 0.0 {
            side = side.max(-side - self.wall);
        }
        let (low, high) = (-self.tall - z, z - self.tall);
        match self.ends {
            Ends::Cut => self.high.cut(self.low.cut(side, low), high),
            _ => self.high.both(self.low.both(side, low), high),
        }
    }
}
