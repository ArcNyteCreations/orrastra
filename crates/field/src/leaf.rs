// SPDX-License-Identifier: GPL-3.0-or-later
//! The solids a shape starts from: how far a place is from each, in its own axes and in meters.

use std::sync::Arc;

use crate::bevel::{self, Bevel, Row};
use crate::cage::Cage;
use crate::loft::Lofted;
use crate::nurbs::Smooth;
use crate::outline::{self, LinePoint, after, before, drawn, from_side};
use crate::shape::{Bend, Contour, Ends, Lean, Pattern, Pulled, Thread};
use crate::solid::{both, regular};
use crate::sweep::{Swept, beside};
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
    Revolved(Vec<LinePoint>),
    Thread(Thread),
    Sweep(Swept),
    Loft(Lofted),
    Surface(Smooth),
    Cage(Arc<Cage>),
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
    Bevel(Box<AlongEdge>),
}

#[derive(Debug)]
pub(crate) struct AlongEdge {
    pub of: Bevel,
    rows: Vec<Row<f64>>,
    around: [P3; 2],
}

const AXES: [&str; 3] = ["x", "y", "z"];

/// A side that is called after the way it faced when it was the side of a box.
fn is_way(id: &str) -> bool {
    id.starts_with(['+', '-'])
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
    pub lean: Lean,
    pub ends: Ends,
    pub wall: f64,
    names: Vec<Arc<str>>,
    points: Vec<Arc<str>>,
    /// As [`Pulled::along`].
    along: usize,
    /// 1 when the points of a drawn outline go round to the left, -1 to the right.
    round: f64,
}

#[derive(Debug)]
pub(crate) enum Outline {
    Box,
    Circle,
    Sides(u32),
    Drawn(Vec<LinePoint>),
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

/// The corners of a regular shape, the first at the top and then round to the left.
fn on_circle(r: f64, i: u32, many: u32) -> [f64; 2] {
    let (sin, cos) = libm::sincos(std::f64::consts::TAU * f64::from(i) / f64::from(many));
    [-r * sin, r * cos]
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
            lean: match p.ends {
                Ends::Block => Lean::default(),
                _ => p.lean,
            },
            ends: p.ends,
            wall: p.wall,
            names: p.names.clone(),
            points: p.points.clone(),
            along: p.along,
            round: match &p.outline {
                Contour::Drawn(points) => outline::area(points).signum(),
                _ => 1.0,
            },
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

    pub fn bevel(b: &Bevel) -> Leaf {
        Leaf::Bevel(Box::new(AlongEdge {
            of: b.clone(),
            rows: b.rows([0.0; 3], 1.0),
            around: b.bounds(),
        }))
    }

    /// The side nearest to a place on it, by its number.
    pub fn side_at(&self, p: P3) -> u32 {
        let out = p[0].hypot(p[1]);
        match self {
            Leaf::Pulled(pulled) => pulled.side_at(p),
            Leaf::Cone([_, _, tall]) if p[2].abs() - tall > self.side(WALL, p) => end(p[2]),
            Leaf::Cone(_) => WALL,
            Leaf::Loft(l) if past(l, p) > l.wall(p) => end(p[2] - 0.5 * (l.ends()[0] + l.ends()[1])),
            Leaf::Thread(t) if p[2].abs() - t.tall > self.side(WALL, p) => end(p[2]),
            Leaf::Revolved(points) => WALL + nearest([out, p[2]], points) as u32,
            Leaf::Cage(cage) => cage.side_at(p),
            _ => WALL,
        }
    }

    /// The sides that come within `d` of a place.
    pub fn sides(&self, p: P3, d: f64) -> Vec<u32> {
        if self.value(p).abs() > d {
            return vec![];
        }
        let mut all = match self {
            Leaf::Cage(cage) => return cage.sides(p, d),
            Leaf::Pulled(o) => o.sides(p, d),
            Leaf::Cone(_) | Leaf::Thread(_) | Leaf::Loft(_) => vec![LOW, HIGH, WALL],
            Leaf::Revolved(points) => (0..points.len() as u32)
                .filter(|i| from_side([p[0].hypot(p[1]), p[2]], points, *i as usize)[0] <= d)
                .map(|i| WALL + i)
                .collect(),
            _ => vec![WALL],
        };
        all.retain(|side| self.side(*side, p).abs() <= d);
        all
    }

    /// How far a place is from a side that goes on without an end, below 0 on the inside.
    pub fn side(&self, side: u32, p: P3) -> f64 {
        let out = p[0].hypot(p[1]);
        match self {
            Leaf::Cage(cage) => cage.side(side, p),
            Leaf::Pulled(o) => o.side(side, p),
            Leaf::Cone([.., tall]) if side < WALL => far_end(side, p, *tall),
            Leaf::Thread(t) if side < WALL => far_end(side, p, t.tall),
            Leaf::Thread(t) => ridges(t, out, p),
            Leaf::Loft(l) if side == LOW => l.ends()[0] - p[2],
            Leaf::Loft(l) if side == HIGH => p[2] - l.ends()[1],
            Leaf::Loft(l) => l.wall(p),
            Leaf::Cone([low, high, tall]) => {
                let long = (2.0 * tall).hypot(low - high);
                (out - 0.5 * (low + high) + 0.5 * (low - high) * p[2] / tall) * 2.0 * tall / long
            }
            Leaf::Revolved(points) => {
                let i = (side - WALL) as usize;
                from_side([out, p[2]], points, i)[1] * outline::area(points).signum()
            }
            _ => self.value(p),
        }
    }

    /// Which axis of its own its X, Y and Z are.
    pub fn ways(&self) -> [usize; 3] {
        match self {
            Leaf::Pulled(o) => [1, 2, 3].map(|i| (o.along + i) % 3),
            _ => [0, 1, 2],
        }
    }

    /// Whether this is a face drawn on another, see [`Ends::Drawn`].
    pub fn is_drawn(&self) -> bool {
        matches!(self, Leaf::Pulled(o) if o.ends == Ends::Drawn)
    }

    /// Whether a side is the line around a drawn face, which has no height.
    pub fn is_outline(&self, side: u32) -> bool {
        side >= WALL && self.is_drawn()
    }

    /// The lines around a drawn face in its own plane and how high that lies, in straight pieces no more than `fine` off. There
    /// can be more lines than are around it, where they come near each other.
    pub fn lines(&self, fine: f64) -> (Vec<Vec<[f64; 2]>>, f64) {
        match self {
            Leaf::Pulled(o) if self.is_drawn() => (o.lines(fine), o.tall),
            _ => (vec![], 0.0),
        }
    }

    /// What a side is called.
    pub fn side_name(&self, side: u32) -> String {
        match self {
            Leaf::Pulled(o) => o.side_name(side),
            Leaf::Cage(cage) => cage.side_name(side).into(),
            _ if side == LOW => "-z".into(),
            _ if side == HIGH => "+z".into(),
            Leaf::Revolved(_) => format!("s{}", side - WALL),
            _ => "wall".into(),
        }
    }

    /// What the edge is called where two sides of a drawn outline follow each other: by the point there.
    pub fn point_name(&self, a: u32, b: u32) -> Option<String> {
        match self {
            Leaf::Pulled(o) => o.point_name(a, b),
            _ => None,
        }
    }

    /// The sides a name stands for: one, or the two at a point of a drawn outline. Of a folded face each flat piece alone. Empty when
    /// there is none.
    pub fn named(&self, name: &str) -> Vec<Vec<u32>> {
        let all = match self {
            Leaf::Cage(cage) => return cage.named(name).into_iter().map(|side| vec![side]).collect(),
            Leaf::Pulled(o) => o.named(name),
            Leaf::Cone(_) | Leaf::Thread(_) | Leaf::Loft(_) => match name {
                "-z" => vec![LOW],
                "+z" => vec![HIGH],
                "wall" => vec![WALL],
                _ => vec![],
            },
            Leaf::Revolved(points) => {
                let i = name.strip_prefix('s').and_then(|i| i.parse().ok());
                i.filter(|i| (*i as usize) < points.len())
                    .map(|i: u32| WALL + i)
                    .into_iter()
                    .collect()
            }
            _ if name == "wall" => vec![WALL],
            _ => vec![],
        };
        if all.is_empty() { vec![] } else { vec![all] }
    }

    /// Of what [`Leaf::named`] gives, the sides that a place belongs to. Of a folded face that is the piece it lies on.
    pub fn meant(&self, sides: &[Vec<u32>], rest: P3) -> Vec<u32> {
        let (Leaf::Cage(cage), true) = (self, sides.len() > 1) else {
            return sides.concat();
        };
        let far = |side: &u32| cage.off(*side, rest);
        let best = sides.iter().flatten().min_by(|a, b| far(a).total_cmp(&far(b)));
        best.copied().into_iter().collect()
    }

    /// Whether sides can have a place in common where a point or an edge is.
    pub fn meet(&self, sides: &[u32]) -> bool {
        match self {
            Leaf::Cage(cage) => match sides {
                [a, b] => cage.beside(*a, *b),
                _ => cage.meet(sides),
            },
            _ => true,
        }
    }

    /// Whether two sides are one face that is folded there.
    pub fn is_fold(&self, a: u32, b: u32) -> bool {
        matches!(self, Leaf::Cage(cage) if cage.beside(a, b) && cage.side_name(a) == cage.side_name(b))
    }

    /// Where two walls of a drawn outline go on smoothly from one to the other at this height, and which way the line goes there.
    pub fn joint(&self, a: u32, b: u32, z: f64) -> Option<[[f64; 2]; 2]> {
        let (Leaf::Pulled(o), true) = (self, a.min(b) >= WALL && a % 2 == b % 2) else {
            return None;
        };
        let Outline::Drawn(points) = &o.outline else {
            return None;
        };
        let [i, k] = [a, b].map(|side| ((side - WALL) / 2) as usize);
        let at = match () {
            _ if outline::after(points, i) == k => k,
            _ if outline::after(points, k) == i => i,
            _ => return None,
        };
        (!is_sharp(points, at)).then(|| {
            let ([x, y, _], [u, v]) = (points[at], outline::ways(points, at)[1]);
            let out = o.lean.grows(z) * o.round;
            [[x + out * v, y - out * u], [u, v]]
        })
    }

    /// Whether two sides of it can meet at an edge. A few that can't may be said to.
    pub fn touch(&self, a: u32, b: u32) -> bool {
        if let Leaf::Cage(cage) = self {
            return cage.beside(a, b) && cage.side_name(a) != cage.side_name(b);
        }
        let (Leaf::Pulled(o), true) = (self, a.min(b) >= WALL) else {
            return a != b;
        };
        let (i, k, n) = ((a - WALL) / 2, (b - WALL) / 2, o.around());
        let next = match &o.outline {
            Outline::Drawn(points) => {
                let is_corner =
                    |a: u32, b: u32| after(points, a as usize) == b as usize && is_sharp(points, b as usize);
                is_corner(i, k) || is_corner(k, i)
            }
            _ => (i + 1) % n == k || (k + 1) % n == i,
        };
        (a + b).is_multiple_of(2) && (next || matches!(o.outline, Outline::Box))
    }

    pub fn is_flat(&self, side: u32) -> bool {
        match self {
            Leaf::Pulled(o) => side < WALL || o.round_wall(side).is_none(),
            Leaf::HalfSpace(..) | Leaf::Cage(_) => true,
            Leaf::Cone(_) | Leaf::Loft(_) => side < WALL,
            _ => false,
        }
    }

    /// Of the round wall of a cylinder.
    pub fn radius(&self, side: u32) -> Option<f64> {
        match self {
            Leaf::Pulled(o) if side >= WALL && o.lean.rate == 0.0 => Some(o.round_wall(side)?.1),
            _ => None,
        }
    }

    /// Where in its own X and Y the middle line of a round wall is.
    pub fn middle_line(&self, side: u32) -> [f64; 2] {
        match self {
            Leaf::Pulled(o) if side >= WALL => o.round_wall(side).map_or([0.0; 2], |(at, _)| at),
            _ => [0.0; 2],
        }
    }

    /// How the upright corners of an outline are taken off.
    pub fn corner(&self) -> Option<Bend> {
        match self {
            Leaf::Pulled(o) => Some(o.corner),
            _ => None,
        }
    }

    /// What a round wall goes round, from end to end, and the straight line on the wall through a place on it, where it has one.
    pub fn axis(&self, side: u32, p: P3) -> Option<([P3; 2], Option<[P3; 2]>)> {
        let radii = match self {
            Leaf::Pulled(o) if side >= WALL && o.round_wall(side).is_some() => {
                let (_, r) = o.round_wall(side)?;
                Some([-o.tall, o.tall].map(|z| r + o.faces(side) * o.lean.grows(z)))
            }
            Leaf::Cone([low, high, _]) if side >= WALL => Some([*low, *high]),
            Leaf::Revolved(_) | Leaf::Torus(_) => None,
            _ => return None,
        };
        let ([[.., low], [.., high]], [x, y]) = (self.bounds()[0], self.middle_line(side));
        let line = radii.map(|r| {
            let here = r[0] + (r[1] - r[0]) * (p[2] - low) / (high - low);
            [(r[0], low), (r[1], high)].map(|(r, z)| [x + (p[0] - x) * r / here, y + (p[1] - y) * r / here, z])
        });
        Some(([[x, y, low], [x, y, high]], line))
    }

    /// The middle of a flat side.
    pub fn middle(&self, side: u32) -> Option<P3> {
        let end = |tall: f64| [0.0, 0.0, if side == HIGH { tall } else { -tall }];
        match self {
            Leaf::Pulled(o) if side >= WALL && o.lean.rate != 0.0 => {
                let p = o.middle(side)?;
                // its side is flat, so this says exactly how far it is from it, and which way
                let ahead = [0, 1].map(|k| {
                    let (mut a, mut b) = (p, p);
                    (a[k], b[k]) = (p[k] - o.tall, p[k] + o.tall);
                    0.5 * (o.side(side, b) - o.side(side, a)) / o.tall
                });
                let by = o.side(side, p) / (ahead[0] * ahead[0] + ahead[1] * ahead[1]);
                Some([p[0] - by * ahead[0], p[1] - by * ahead[1], p[2]])
            }
            Leaf::Pulled(o) => o.middle(side),
            Leaf::Cage(cage) => cage.middle(side),
            Leaf::Cone([.., tall]) if side < WALL => Some(end(*tall)),
            Leaf::Thread(t) if side < WALL => Some(end(t.tall)),
            Leaf::Loft(l) if side < WALL => Some(l.end(side == HIGH)),
            _ => None,
        }
    }

    /// How fast the value grows outside of its box with the distance to it, at least.
    pub fn grows(&self) -> f64 {
        match self {
            Leaf::Pulled(p) => {
                let flat = [p.corner, p.low, p.high].iter().any(|b| b.flat && b.size > 0.0);
                // inside of a drawn line, a corner of the box is farther from it than its sides are
                if flat || p.corner.size < 0.0 || p.ends == Ends::Cut || !p.lean.is_upright() {
                    p.lean.grows_outside()
                } else {
                    1.0
                }
            }
            // beyond the rim of an end it goes by the farther of the two
            Leaf::Thread(t) => std::f64::consts::FRAC_1_SQRT_2 / t.steep(),
            _ => 1.0,
        }
    }

    /// How fast the value changes at most in what is no farther than `d` from a place.
    pub fn slope(&self, p: P3, d: f64) -> f64 {
        match self {
            Leaf::Lattice(Pattern::Gyroid, ..) => 3f64.sqrt() / 1.5,
            Leaf::Lattice(Pattern::SchwarzP, ..) => 3f64.sqrt() / 1.6,
            Leaf::Edge(..) | Leaf::Rim { .. } => std::f64::consts::SQRT_2,
            Leaf::Bevel(bevel) => bevel.of.slope(),
            Leaf::Loft(loft) => loft.slope(p[2], d),
            // round an edge that isn't square
            Leaf::Pulled(p) => p.lean.slope(),
            _ => 1.0,
        }
    }

    /// The box the old app gives, and one that surely holds it.
    pub fn bounds(&self) -> [[P3; 2]; 2] {
        let even = |h: P3| [h.map(|x| -x), h];
        let one = match self {
            Leaf::Pulled(p) => p.bounds(),
            Leaf::Cone([a, b, h]) => even([a.max(*b), a.max(*b), *h]),
            Leaf::Thread(t) => even([t.radius, t.radius, t.tall]),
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
            Leaf::Loft(loft) => loft.bounds(),
            Leaf::Surface(smooth) => smooth.bounds(),
            Leaf::Cage(cage) => cage.bounds(),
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
            Leaf::Bevel(bevel) => bevel.around,
        };
        [one; 2]
    }

    pub fn is_bevel(&self) -> bool {
        matches!(self, Leaf::Edge(_) | Leaf::Rim { .. } | Leaf::Bevel(_))
    }

    /// Whether it is a bevel that may change something within `d` of a place.
    pub fn is_bevel_near(&self, p: P3, d: f64) -> bool {
        let [_, [low, high]] = self.bounds();
        self.is_bevel()
            && beside(p, low, high) <= d
            && match self {
                // its value is above the distance by less than the half of its size
                Leaf::Bevel(bevel) => self.value(p) <= d + 0.5 * bevel.of.most(),
                _ => true,
            }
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
            Leaf::Thread(t) => ridges(t, out(), p).max(z.abs() - t.tall),
            Leaf::Torus([ring, tube]) => {
                let off = out() - ring;
                (off * off + z * z).sqrt() - tube
            }
            Leaf::HalfSpace(n, offset) => dot(*n, p) - offset,
            Leaf::Revolved(points) => drawn([out(), z], points.iter().copied()),
            Leaf::Sweep(swept) => swept.value(p),
            Leaf::Loft(loft) => loft.value(p),
            Leaf::Surface(smooth) => smooth.value(p),
            Leaf::Cage(cage) => cage.value(p),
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
            Leaf::Bevel(bevel) => bevel::value(&bevel.rows, p),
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

/// How far a place is from the wall of a thread without ends. `out`: from its axis.
fn ridges(t: &Thread, out: f64, [x, y, z]: P3) -> f64 {
    let pitch = t.pitch.abs();
    let turns = z / t.pitch - libm::atan2(y, x) / std::f64::consts::TAU;
    // along the axis from the middle of the nearest ridge, less half of its top
    let beside = pitch * ((turns - turns.round()).abs() - 1.0 / 16.0);
    let over = out - t.radius;
    let ridge = over.max(0.5 * over + 0.75f64.sqrt() * beside);
    ridge.min(out - t.core()) / t.steep()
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

/// The numbers of sides: the two ends, then those around. Of an outline every second is the inside of a wall.
const LOW: u32 = 0;
pub(crate) const HIGH: u32 = 1;
const WALL: u32 = 2;

fn end(z: f64) -> u32 {
    if z > 0.0 { HIGH } else { LOW }
}

fn far_end(side: u32, p: P3, tall: f64) -> f64 {
    (if side == HIGH { p[2] } else { -p[2] }) - tall
}

/// How far a place is below or above a loft.
fn past(l: &Lofted, p: P3) -> f64 {
    let [low, high] = l.ends();
    (low - p[2]).max(p[2] - high)
}

/// Whether an outline turns at a point, or goes on as it came.
fn is_sharp(points: &[LinePoint], at: usize) -> bool {
    let [a, b] = outline::ways(points, at);
    (a[0] * b[1] - a[1] * b[0]).abs() > 1e-4 || a[0] * b[0] + a[1] * b[1] < 0.0
}

/// The number of the side of an outline that is nearest.
fn nearest(p: [f64; 2], points: &[LinePoint]) -> usize {
    (0..points.len())
        .min_by(|a, b| from_side(p, points, *a)[0].total_cmp(&from_side(p, points, *b)[0]))
        .unwrap_or_default()
}

/// Ends the name of a side that is the inside of a wall.
const INSIDE: &str = ", inside";

impl Outlined {
    fn around(&self) -> u32 {
        match &self.outline {
            Outline::Box => 4,
            Outline::Circle => 1,
            Outline::Sides(n) => (*n).max(3),
            Outline::Drawn(points) => points.len() as u32,
        }
    }

    /// How much farther a corner goes when the sides move out by 1.
    fn corners(&self) -> f64 {
        match &self.outline {
            Outline::Sides(n) => 1.0 / libm::cos(std::f64::consts::PI / f64::from((*n).max(3))),
            _ => 1.0,
        }
    }

    /// The box around the outline as it is drawn.
    fn around_line(&self) -> [[f64; 2]; 2] {
        let [x, y] = self.half;
        let more = match &self.outline {
            Outline::Drawn(_) => self.corner.size,
            _ => 0.0,
        };
        let points: Vec<[f64; 2]> = match &self.outline {
            Outline::Box => return [[-x, -y], [x, y]],
            Outline::Circle => return [[-x; 2], [x; 2]],
            Outline::Sides(n) => (0..*n)
                .map(|i| {
                    let turn = std::f64::consts::PI * (2.0 * f64::from(i) / f64::from(*n) + 0.5);
                    let (sin, cos) = libm::sincos(turn);
                    [x * cos, x * sin]
                })
                .collect(),
            Outline::Drawn(points) => outline::bounds(points).into(),
        };
        let end = |k: usize, f: fn(f64, f64) -> f64, none: f64| points.iter().map(|p| p[k]).fold(none, f);
        [
            [0, 1].map(|k| end(k, f64::min, f64::INFINITY) - more),
            [0, 1].map(|k| end(k, f64::max, f64::NEG_INFINITY) + more),
        ]
    }

    /// The highest that an end goes over the outline, when it goes up by so much along X and Y.
    fn highest([u, v]: [f64; 2], [low, high]: [[f64; 2]; 2]) -> f64 {
        (u * low[0]).max(u * high[0]) + (v * low[1]).max(v * high[1])
    }

    /// How far out its sides go at most, from where they are drawn.
    pub fn most_grown(&self) -> f64 {
        let Lean { rate, level, ends } = self.lean;
        // at the end where it is the widest. That may slope, so it goes up as the sides go out
        let ([u, v], level) = match rate > 0.0 {
            true => (ends[1], level),
            false => (ends[0].map(|x| -x), -level),
        };
        let by = (u.abs() + v.abs()) * self.corners() * rate.abs();
        let top = (self.tall + Self::highest([u, v], self.around_line()) - by * level) / (1.0 - by).max(0.01);
        (rate.abs() * (top - level)).max(0.0)
    }

    /// How far its sides move at most, out or in, from where they are drawn. In, no farther than to its middle.
    pub fn most_moved(&self) -> f64 {
        let Lean { rate, level, ends } = self.lean;
        if rate == 0.0 {
            return 0.0;
        }
        // at the other end, where it is the narrowest
        let ([u, v], level) = match rate > 0.0 {
            true => (ends[0].map(|x| -x), -level),
            false => (ends[1], level),
        };
        let line = self.around_line();
        let sinks = rate.abs() * (self.tall + Self::highest([u, v], line) - level);
        let [low, high] = line;
        let half = 0.5 * (high[0] - low[0]).min(high[1] - low[1]);
        self.most_grown().max(sinks.min(half))
    }

    fn bounds(&self) -> [P3; 2] {
        let more = self.most_grown() * self.corners();
        let [low, high] = self.around_line();
        let (low, high) = (low.map(|x| x - more), high.map(|x| x + more));
        let [down, up] = self.lean.ends;
        [
            [
                low[0],
                low[1],
                -self.tall - Self::highest(down.map(|x| -x), [low, high]),
            ],
            [high[0], high[1], self.tall + Self::highest(up, [low, high])],
        ]
    }

    /// 1 for a round wall with its middle line inside of it, -1 for one that is seen from there.
    fn faces(&self, side: u32) -> f64 {
        let inner = if (side - WALL) % 2 == 1 { -1.0 } else { 1.0 };
        match &self.outline {
            Outline::Drawn(points) => {
                let (_, bend) = outline::side(points, (side - WALL) as usize / 2);
                inner * bend.signum() * self.round
            }
            _ => inner,
        }
    }

    /// Of a wall that is part of a cylinder: where its middle line is, and its radius.
    fn round_wall(&self, side: u32) -> Option<([f64; 2], f64)> {
        let inner = if (side - WALL) % 2 == 1 { self.wall } else { 0.0 };
        match &self.outline {
            Outline::Circle => Some(([0.0; 2], self.half[0] - inner)),
            Outline::Drawn(points) => {
                let (ends, bend) = outline::side(points, (side - WALL) as usize / 2);
                let (middle, r) = outline::circle(ends, bend)?;
                Some((middle, r + bend.signum() * self.round * (self.corner.size - inner)))
            }
            _ => None,
        }
    }

    fn side_at(&self, [x, y, z]: P3) -> u32 {
        let (beside, i) = match &self.outline {
            Outline::Box => {
                let [a, b] = [x.abs() - self.half[0], y.abs() - self.half[1]];
                if a > b {
                    (a, u32::from(x <= 0.0))
                } else {
                    (b, 2 + u32::from(y <= 0.0))
                }
            }
            Outline::Circle => (x.hypot(y) - self.half[0], 0),
            Outline::Sides(n) => {
                let n = (*n).max(3);
                // from the corner at +Y on
                let on = (x.atan2(y) / std::f64::consts::TAU * f64::from(n)).floor() as i64;
                (regular(x, y, n, self.half[0], 0.0), on.rem_euclid(i64::from(n)) as u32)
            }
            Outline::Drawn(points) => {
                let far = drawn([x, y], points.iter().copied()) - self.corner.size;
                (far, nearest([x, y], points) as u32)
            }
        };
        let beside = beside - self.lean.grows(z);
        let is_inner = self.wall > 0.0 && beside < -0.5 * self.wall;
        let beside = if is_inner { -beside - self.wall } else { beside };
        let [low, high] = self.lean.past_ends([x, y, z], self.tall);
        match low.max(high) > beside * self.lean.nearer() {
            true => u32::from(high > low),
            false => WALL + 2 * i + u32::from(is_inner),
        }
    }

    fn sides(&self, [x, y, z]: P3, d: f64) -> Vec<u32> {
        let far = d / self.lean.nearer() + self.lean.grows(z).abs() + self.wall + self.corner.size.abs();
        let near = |i: &u32| match &self.outline {
            Outline::Drawn(points) => from_side([x, y], points, *i as usize)[0] <= far,
            _ => true,
        };
        let around = (0..self.around()).filter(near).flat_map(|i| {
            let inner = (self.wall > 0.0).then_some(WALL + 2 * i + 1);
            [Some(WALL + 2 * i), inner].into_iter().flatten()
        });
        [LOW, HIGH].into_iter().chain(around).collect()
    }

    fn side(&self, side: u32, p: P3) -> f64 {
        if side < WALL {
            return self.lean.past_ends(p, self.tall)[side as usize];
        }
        let (i, [x, y, z]) = ((side - WALL) / 2, p);
        let far = match &self.outline {
            Outline::Box => [x - self.half[0], -x - self.half[0], y - self.half[1], -y - self.half[1]][i as usize],
            Outline::Circle => x.hypot(y) - self.half[0],
            Outline::Sides(n) => {
                let slice = std::f64::consts::PI / f64::from((*n).max(3));
                let (sin, cos) = libm::sincos(slice * f64::from(2 * i + 1));
                x * sin + y * cos - self.half[0] * libm::cos(slice)
            }
            Outline::Drawn(points) => from_side([x, y], points, i as usize)[1] * self.round - self.corner.size,
        };
        let far = far - self.lean.grows(z);
        let far = if (side - WALL) % 2 == 1 { -far - self.wall } else { far };
        far * self.lean.nearer()
    }

    /// The middle of a side. Of an end, the middle of the box around the outline.
    fn middle(&self, side: u32) -> Option<P3> {
        let corners: Vec<[f64; 2]> = match &self.outline {
            Outline::Box => {
                let [x, y] = self.half;
                vec![[x, y], [-x, y], [-x, -y], [x, -y]]
            }
            Outline::Circle if side >= WALL => return None,
            Outline::Circle => vec![[0.0; 2]],
            Outline::Sides(n) => (0..(*n).max(3))
                .map(|i| {
                    let (sin, cos) = libm::sincos(std::f64::consts::TAU * f64::from(i) / f64::from((*n).max(3)));
                    [self.half[0] * sin, self.half[0] * cos]
                })
                .collect(),
            Outline::Drawn(points) if side < WALL => outline::bounds(points).into(),
            Outline::Drawn(points) => {
                let (ends, bend) = outline::side(points, (side - WALL) as usize / 2);
                let [[x, y], _] = outline::along(ends, bend, 0.5);
                return (bend == 0.0).then_some([x, y, 0.0]);
            }
        };
        if side < WALL {
            let end = |k: usize, f: fn(f64, f64) -> f64| corners.iter().map(|c| c[k]).reduce(f).unwrap_or(0.0);
            let [x, y] = [0, 1].map(|k| 0.5 * (end(k, f64::min) + end(k, f64::max)));
            let [u, v] = self.lean.ends[side as usize];
            let up = if side == HIGH { self.tall } else { -self.tall };
            return Some([x, y, up + u * x + v * y]);
        }
        let i = ((side - WALL) / 2) as usize;
        if matches!(self.outline, Outline::Box) {
            let [x, y] = self.half;
            return Some([[x, 0.0, 0.0], [-x, 0.0, 0.0], [0.0, y, 0.0], [0.0, -y, 0.0]][i]);
        }
        let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
        Some([0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1]), 0.0])
    }

    fn lines(&self, fine: f64) -> Vec<Vec<[f64; 2]>> {
        let inner = (self.wall > 0.0).then_some(self.wall);
        let all = std::iter::once(0.0).chain(inner).flat_map(|deep| {
            let (size, flat) = (self.corner.size.max(0.0), self.corner.flat);
            // a line, and how far from it the end is
            let (corners, far) = match &self.outline {
                Outline::Drawn(points) => {
                    return outline::lines_beside(points, self.corner.size - deep, fine);
                }
                Outline::Circle => {
                    let r = self.half[0] - deep;
                    let whole = std::f64::consts::TAU;
                    let many = outline::pieces(whole * r, whole, fine) as u32;
                    return vec![(0..=many).map(|i| on_circle(r, i % many, many)).collect()];
                }
                Outline::Box if flat && size > 0.0 => {
                    let [x, y] = self.half;
                    let [u, v] = [x - size, y - size];
                    let cut = [[x, v], [u, y], [-u, y], [-x, v], [-x, -v], [-u, -y], [u, -y], [x, -v]];
                    let line = outline::moved(&outline::straight_line(cut), deep);
                    return outline::lines_beside(&line, 0.0, fine);
                }
                Outline::Box => {
                    let [x, y] = self.half.map(|half| half - size.max(deep));
                    (vec![[x, y], [-x, y], [-x, -y], [x, -y]], size.max(deep) - deep)
                }
                Outline::Sides(n) => {
                    let n = (*n).max(3);
                    let cos = libm::cos(std::f64::consts::PI / f64::from(n));
                    let less = size.min(0.999 * self.half[0] * cos).max(deep);
                    let corner = |i| on_circle(self.half[0] - less / cos, i, n);
                    ((0..n).map(corner).collect(), less - deep)
                }
            };
            outline::lines_beside(&outline::straight_line(corners), far, fine)
        });
        all.collect()
    }

    /// As [`Pulled::side`] reads it. The inside of a wall says so.
    fn side_name(&self, side: u32) -> String {
        if side < WALL {
            let ends = match self.ends {
                Ends::Pushed(_) => ["+", "-"],
                _ => ["-", "+"],
            };
            return ends[side as usize].to_owned() + AXES[self.along];
        }
        let i = (side - WALL) as usize / 2;
        let name = match &self.outline {
            Outline::Box => ["+", "-"][i % 2].to_owned() + AXES[(self.along + 1 + i / 2) % 3],
            Outline::Circle => "wall".into(),
            Outline::Sides(_) => format!("s{i}"),
            Outline::Drawn(_) => match self.names.get(i) {
                None => format!("s{i}"),
                // the ends are called by the way they go, so a wall that stands there is not
                Some(id) if is_way(id) && !id.ends_with(AXES[self.along]) => id.to_string(),
                Some(id) => format!("s{id}"),
            },
        };
        if (side - WALL) % 2 == 1 { name + INSIDE } else { name }
    }

    fn point_name(&self, a: u32, b: u32) -> Option<String> {
        let Outline::Drawn(points) = &self.outline else {
            return None;
        };
        if a.min(b) < WALL || (a + b) % 2 == 1 {
            return None;
        }
        let (i, k) = ((a - WALL) as usize / 2, (b - WALL) as usize / 2);
        let at = match () {
            () if after(points, i) == k => k,
            () if after(points, k) == i => i,
            () => return None,
        };
        if self.points.get(at).is_some_and(|id| is_way(id)) {
            return None;
        }
        let name = self
            .points
            .get(at)
            .map_or_else(|| format!("p{at}"), |id| format!("p{id}"));
        Some(if (a - WALL) % 2 == 1 { name + INSIDE } else { name })
    }

    fn named(&self, name: &str) -> Vec<u32> {
        let (plain, inner) = match name.strip_suffix(INSIDE) {
            Some(plain) if self.wall > 0.0 => (plain, 1),
            Some(_) => return vec![],
            None => (name, 0),
        };
        if let (Outline::Drawn(points), Some(id)) = (&self.outline, plain.strip_prefix('p')) {
            let n = self.around();
            let at = self.points.iter().position(|p| **p == *id).map(|i| i as u32);
            let at = at.or_else(|| id.parse().ok().filter(|i| self.points.is_empty() && *i < n));
            return at.map_or(vec![], |i| {
                [before(points, i as usize) as u32, i]
                    .map(|i| WALL + 2 * i + inner)
                    .into()
            });
        }
        let around = (0..self.around()).map(|i| WALL + 2 * i + inner);
        let ends = [LOW, HIGH].into_iter().filter(|_| inner == 0);
        ends.chain(around)
            .find(|side| self.side_name(*side) == name)
            .into_iter()
            .collect()
    }

    fn value(&self, [x, y, z]: P3) -> f64 {
        let grown = self.lean.grows(z);
        let sides = [x.abs() - self.half[0] - grown, y.abs() - self.half[1] - grown];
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
            Outline::Circle => (x * x + y * y).sqrt() - self.half[0] - grown,
            Outline::Sides(n) => regular(x, y, (*n).max(3), self.half[0], self.corner.size) - grown,
            Outline::Drawn(points) => drawn([x, y], points.iter().copied()) - self.corner.size - grown,
        };
        if self.wall > 0.0 {
            side = side.max(-side - self.wall);
        }
        side *= self.lean.nearer();
        let [low, high] = self.lean.past_ends([x, y, z], self.tall);
        match self.ends {
            Ends::Cut => self.high.cut(self.low.cut(side, low), high),
            _ => self.high.both(self.low.both(side, low), high),
        }
    }
}
