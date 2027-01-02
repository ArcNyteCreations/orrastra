// SPDX-License-Identifier: GPL-3.0-or-later
//! The line around an outline: from point to point, straight or as part of a circle. What is round stays round, however near one looks.

use crate::vec3::Real;

type P2 = [f64; 2];

/// A point of the line, and how the side that begins there goes to the next one: straight at 0, else round, by the tangent of a quarter
/// of the angle it goes round. Above 0 it bulges out on the right of the way it goes, as in DXF files, so 1 is half a circle.
/// After the last point it goes back to the first.
pub type LinePoint = [f64; 3];

/// In place of that number: no side begins here. So one list can hold more than one line, for what has holes: each line ends with its
/// first point once more, and that point has this.
pub const LIFTED: f64 = 1e30;

/// The same line `by` times as big.
pub(crate) fn scaled(points: &[LinePoint], by: f64) -> Vec<LinePoint> {
    points.iter().map(|[x, y, bend]| [x * by, y * by, *bend]).collect()
}

pub fn is_lifted(bend: f64) -> bool {
    bend >= LIFTED
}

/// With straight sides.
pub fn straight_line(points: impl IntoIterator<Item = P2>) -> Vec<LinePoint> {
    points.into_iter().map(|[x, y]| [x, y, 0.0]).collect()
}

/// What a place is to one side of a line.
pub(crate) struct Beside<T> {
    /// How far, squared.
    pub far: T,
    /// Whether the way from there straight along x crosses the chord, which is straight from end to end.
    pub crosses: bool,
    /// Whether it lies between the chord and the round side.
    pub between: bool,
}

/// Whether a place is on the right of the way a side goes. A place on the chord counts as a little higher, for all sides alike.
fn is_right<T: Real>(w: [T; 2], e: [T; 2]) -> bool {
    let (none, a, b) = (T::of(0.0), w[0] * e[1], w[1] * e[0]);
    a < b || a == b && (e[0] > none || e[0] == none && e[1] < none)
}

/// The side from `from` to `to`, as in shaders/solids.slang.
pub(crate) fn beside<T: Real>([x, y]: [T; 2], from: [T; 2], to: [T; 2], bend: T) -> Beside<T> {
    let (none, one) = (T::of(0.0), T::of(1.0));
    let (e, w) = ([from[0] - to[0], from[1] - to[1]], [x - to[0], y - to[1]]);
    let is_in = (to[1] > y) != (from[1] > y);
    if bend == none {
        let long = (e[0] * e[0] + e[1] * e[1]).max(T::of(1.0e-24));
        let on = ((w[0] * e[0] + w[1] * e[1]) / long).max(none).min(one);
        let (a, b) = (w[0] - e[0] * on, w[1] - e[1] * on);
        return Beside {
            far: a * a + b * b,
            crosses: is_in && (w[0] * e[1] < w[1] * e[0]) == (e[1] > none),
            between: false,
        };
    }
    let right = is_right(w, e);
    let Round { far, off } = round(w, e, bend);
    Beside {
        far,
        crosses: is_in && right == (e[1] > none),
        between: (bend > none) == right && off < none,
    }
}

struct Round<T> {
    /// How far from the side, squared.
    far: T,
    /// How far out of the whole circle it is part of.
    off: T,
}

/// Seen from the middle of the chord, `x` along it and `y` to where it bulges. All is told without the middle of the circle, which is
/// very far off when a side is nearly straight.
fn round<T: Real>(w: [T; 2], e: [T; 2], bend: T) -> Round<T> {
    let (none, one, two) = (T::of(0.0), T::of(1.0), T::of(2.0));
    let long = (e[0] * e[0] + e[1] * e[1]).sqrt().max(T::of(1.0e-12));
    let (half, b) = (long / two, bend.abs());
    let x = ((w[0] * e[0] + w[1] * e[1]) / long - half).abs();
    let across = (w[1] * e[0] - w[0] * e[1]) / long;
    let y = if bend > none { across } else { none - across };
    // the cosine of half its angle, and one over its radius
    let more = one + b * b;
    let (cos, by) = ((one - b * b) / more, two * b / (half * more));
    let up = y * by + cos;
    let off = (by * (x * x + y * y - half * half) + two * y * cos) / ((by * by * x * x + up * up).sqrt() + one);
    // beside what the circle has of it, or past one of its ends
    let far = if x * cos <= up * half {
        off * off
    } else {
        (x - half) * (x - half) + y * y
    };
    Round { far, off }
}

/// A closed line, or more than one: how far a place is from it, below 0 inside. A hole is a line inside another.
pub(crate) fn drawn<T: Real>(p: [T; 2], points: impl DoubleEndedIterator<Item = [T; 3]> + Clone) -> T {
    let (none, one) = (T::of(0.0), T::of(1.0));
    let (mut near, mut inside) = (T::of(f64::from(f32::MAX)), false);
    let mut from = points.clone().next_back().expect("an outline has points");
    for to in points {
        if from[2] < T::of(LIFTED) {
            let side = beside(p, [from[0], from[1]], [to[0], to[1]], from[2]);
            near = near.min(side.far);
            inside ^= side.crosses != side.between;
        }
        from = to;
    }
    near.sqrt() * if inside { none - one } else { one }
}

/// Whether a place is inside the line.
pub fn is_inside(points: &[LinePoint], p: P2) -> bool {
    drawn(p, points.iter().copied()) < 0.0
}

/// The two ends of a side, and its bend.
pub fn side(points: &[LinePoint], i: usize) -> ([P2; 2], f64) {
    let ([a, b, bend], [c, d, _]) = (points[i], points[(i + 1) % points.len()]);
    ([[a, b], [c, d]], bend)
}

/// The sides there are, by the numbers of the points they begin at.
pub fn sides(points: &[LinePoint]) -> impl Iterator<Item = usize> + Clone + '_ {
    (0..points.len()).filter(|i| !is_lifted(points[*i][2]))
}

/// The point that the line before it came from, and so the side that ends at a point. Where an open line begins, none does: that one
/// is lifted.
pub fn before(points: &[LinePoint], i: usize) -> usize {
    let n = points.len();
    let k = (i + n - 1) % n;
    if !is_lifted(points[k][2]) {
        return k;
    }
    // the first of its line, which the last point of that line is once more, or the line is open
    let end = (i..n).find(|k| is_lifted(points[*k][2]));
    end.filter(|end| is_same(points, *end, i))
        .map_or(k, |end| (end + n - 1) % n)
}

fn is_same(points: &[LinePoint], a: usize, b: usize) -> bool {
    points[a][..2] == points[b][..2]
}

/// The side after one, on the same line. After the last of an open line comes its end, which is lifted.
pub fn after(points: &[LinePoint], i: usize) -> usize {
    let n = points.len();
    let k = (i + 1) % n;
    if !is_lifted(points[k][2]) {
        return k;
    }
    let first = (0..k).rev().find(|k| is_lifted(points[*k][2])).map_or(0, |end| end + 1);
    if is_same(points, k, first) { first } else { k }
}

/// How far a place is from one side, and how far it is on the right of that side when it goes on without an end: of a round one, the
/// whole circle.
pub fn from_side(p: P2, points: &[LinePoint], i: usize) -> [f64; 2] {
    let ([a, b], bend) = side(points, i);
    if is_lifted(bend) {
        return [f64::INFINITY; 2];
    }
    let (e, w) = ([a[0] - b[0], a[1] - b[1]], [p[0] - b[0], p[1] - b[1]]);
    let far = beside(p, a, b, bend).far.sqrt();
    let right = match bend == 0.0 {
        true => (w[1] * e[0] - w[0] * e[1]) / e[0].hypot(e[1]).max(1e-300),
        false => round(w, e, bend).off * bend.signum(),
    };
    [far, right]
}

/// The sides of an outline in boxes, and these in larger ones, so that a place is held against the near ones only.
pub struct NearSides<'a> {
    points: &'a [LinePoint],
    /// First a box for each side, then one for each few of the row before.
    rows: Vec<Vec<[P2; 2]>>,
}

/// So many boxes lie in one of the next row.
const IN_A_BOX: usize = 8;

impl NearSides<'_> {
    pub fn new(points: &[LinePoint]) -> NearSides<'_> {
        let one = |i: usize| {
            let ([a, b], bend) = side(points, i);
            if is_lifted(bend) {
                return [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
            }
            // a round side goes no farther out than this, to any side of its ends
            let more = 0.5 * bend.abs() * (b[0] - a[0]).hypot(b[1] - a[1]);
            [
                [0, 1].map(|k| a[k].min(b[k]) - more),
                [0, 1].map(|k| a[k].max(b[k]) + more),
            ]
        };
        let mut rows = vec![(0..points.len()).map(one).collect::<Vec<_>>()];
        while let Some(last) = rows.last().filter(|row| row.len() > IN_A_BOX) {
            let around = |some: &[[P2; 2]]| {
                let end = |e: usize, k: usize, f: fn(f64, f64) -> f64| some.iter().map(|b| b[e][k]).reduce(f);
                [
                    [0, 1].map(|k| end(0, k, f64::min).unwrap_or(f64::INFINITY)),
                    [0, 1].map(|k| end(1, k, f64::max).unwrap_or(f64::NEG_INFINITY)),
                ]
            };
            rows.push(last.chunks(IN_A_BOX).map(around).collect());
        }
        NearSides { points, rows }
    }

    /// Whether a place is farther than this from every side.
    pub fn all_beyond(&self, p: P2, far: f64) -> bool {
        let top = self.rows.len() - 1;
        (0..self.rows[top].len()).all(|i| self.is_beyond(p, far, top, i))
    }

    fn is_beyond(&self, p: P2, far: f64, row: usize, i: usize) -> bool {
        let [low, high] = self.rows[row][i];
        let [x, y] = [0, 1].map(|k| (low[k] - p[k]).max(p[k] - high[k]).max(0.0));
        if x.hypot(y) > far {
            return true;
        }
        if row == 0 {
            return from_side(p, self.points, i)[0] > far;
        }
        let end = ((i + 1) * IN_A_BOX).min(self.rows[row - 1].len());
        (i * IN_A_BOX..end).all(|k| self.is_beyond(p, far, row - 1, k))
    }
}

/// Of a round side: the middle of its circle, and its radius.
pub fn circle([a, b]: [P2; 2], bend: f64) -> Option<(P2, f64)> {
    if bend == 0.0 || is_lifted(bend) {
        return None;
    }
    let way = [b[0] - a[0], b[1] - a[1]];
    // from the middle of the chord to the left
    let up = (1.0 - bend * bend) / (4.0 * bend);
    let middle = [0.5 * (a[0] + b[0]) - up * way[1], 0.5 * (a[1] + b[1]) + up * way[0]];
    let radius = way[0].hypot(way[1]) * (1.0 + bend * bend) / (4.0 * bend.abs());
    Some((middle, radius))
}

/// A place on a side, `t` of the way along it, and which way it goes there.
pub fn along(ends: [P2; 2], bend: f64, t: f64) -> [P2; 2] {
    let [a, b] = ends;
    let to = [b[0] - a[0], b[1] - a[1]];
    let turned = |[x, y]: P2, by: f64| {
        let (sin, cos) = libm::sincos(by);
        [x * cos - y * sin, x * sin + y * cos]
    };
    let unit = |[x, y]: P2| {
        let long = x.hypot(y).max(1e-300);
        [x / long, y / long]
    };
    if bend == 0.0 || is_lifted(bend) {
        return [[a[0] + t * to[0], a[1] + t * to[1]], unit(to)];
    }
    // the chord to a place has turned half as far as the way there
    let half = 2.0 * libm::atan(bend);
    let chord = turned(to, (t - 1.0) * half);
    let long = libm::sin(t * half) / libm::sin(half);
    let at = if t == 1.0 {
        b
    } else {
        [a[0] + long * chord[0], a[1] + long * chord[1]]
    };
    [at, unit(turned(to, (2.0 * t - 1.0) * half))]
}

/// How long a side is.
pub fn long(ends: [P2; 2], bend: f64) -> f64 {
    let [a, b] = ends;
    let straight = (b[0] - a[0]).hypot(b[1] - a[1]);
    let half = 2.0 * libm::atan(bend).abs();
    straight * if half > 1e-9 { half / libm::sin(half) } else { 1.0 }
}

/// The box around it.
pub fn bounds(points: &[LinePoint]) -> [P2; 2] {
    let mut all = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
    let mut put = |p: P2| {
        for k in 0..2 {
            all[0][k] = all[0][k].min(p[k]);
            all[1][k] = all[1][k].max(p[k]);
        }
    };
    points.iter().for_each(|p| put([p[0], p[1]]));
    for i in sides(points) {
        let ([a, b], bend) = side(points, i);
        let Some((middle, r)) = circle([a, b], bend) else {
            continue;
        };
        for [x, y] in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
            let p = [middle[0] + r * x, middle[1] + r * y];
            let right = (p[0] - b[0]) * (a[1] - b[1]) < (p[1] - b[1]) * (a[0] - b[0]);
            if right == (bend > 0.0) {
                put(p);
            }
        }
    }
    all
}

/// Twice what it covers, below 0 when it goes round to the right.
pub fn area(points: &[LinePoint]) -> f64 {
    let one = |i: usize| {
        let ([a, b], bend) = side(points, i);
        let chord = a[0] * b[1] - b[0] * a[1];
        let Some((_, r)) = circle([a, b], bend) else {
            return chord;
        };
        let turn = 4.0 * libm::atan(bend);
        // for a small one the difference would be lost
        let between = match turn.abs() < 1e-3 {
            true => turn.powi(3) / 6.0,
            false => turn - libm::sin(turn),
        };
        chord + r * r * between
    };
    sides(points).map(one).sum()
}

/// The same line in straight pieces, none of which turns by more than this.
pub fn in_pieces(points: &[LinePoint], turn: f64) -> Vec<P2> {
    let mut all = vec![];
    for i in sides(points) {
        let (ends, bend) = side(points, i);
        let many = (4.0 * libm::atan(bend).abs() / turn).ceil().max(1.0);
        all.extend((0..many as usize).map(|k| along(ends, bend, k as f64 / many)[0]));
    }
    all
}

/// In how many straight pieces a round line has to go, so long and turning by so much, for none to be more than `fine` off.
pub(crate) fn pieces(long: f64, by: f64, fine: f64) -> usize {
    (long * by / (8.0 * fine)).sqrt().ceil().max(1.0) as usize
}

/// The lines that are this far from one, below 0 inside of it, also round its corners, in straight pieces no more than `fine` off. Together
/// they hold the end of all that is that near to it, and where it comes near itself more than that.
pub(crate) fn lines_beside(points: &[LinePoint], far: f64, fine: f64) -> Vec<Vec<P2>> {
    const HALF: f64 = std::f64::consts::PI;
    let off = |[p, way]: [P2; 2], sign: f64| [p[0] - sign * far * way[1], p[1] + sign * far * way[0]];
    let mut comes: Vec<bool> = vec![false; points.len()];
    sides(points).for_each(|i| comes[after(points, i)] = true);
    let mut all: Vec<Vec<P2>> = vec![];
    for i in sides(points) {
        let (ends, bend) = side(points, i);
        let by = 4.0 * libm::atan(bend).abs();
        let n = pieces(long(ends, bend) + far.abs() * by, by, fine);
        let on = |k: usize| along(ends, bend, k as f64 / n as f64);
        // whether its inside is on its left, at both of its ends. An open line has none
        let (near, tiny) = ([0.02, 0.98], 1e-4 * long(ends, bend));
        let left = near.map(|t| {
            let [p, way] = along(ends, bend, t);
            let beside = |by: f64| is_inside(points, [p[0] - by * way[1], p[1] + by * way[0]]);
            [beside(tiny), beside(-tiny)]
        });
        let signs: &[f64] = match left {
            [[true, false], [true, false]] => &[-1.0],
            [[false, true], [false, true]] => &[1.0],
            _ => &[1.0, -1.0],
        };
        let beside = |sign: &f64| (0..=n).map(|k| off(on(k), *sign)).collect();
        all.extend(signs.iter().map(beside));
        if far == 0.0 {
            continue;
        }
        let mut round = |[p, from]: [P2; 2], by: f64, signs: &[f64]| {
            let n = pieces(far.abs() * by.abs(), by.abs(), fine);
            let way = |k: usize| {
                let (sin, cos) = libm::sincos(by * k as f64 / n as f64);
                [from[0] * cos - from[1] * sin, from[0] * sin + from[1] * cos]
            };
            let beside = |sign: &f64| (0..=n).map(|k| off([p, way(k)], *sign)).collect();
            all.extend(signs.iter().map(beside));
        };
        let (next, end) = (after(points, i), on(n));
        let by = match is_lifted(points[next][2]) {
            true => HALF,
            false => {
                let (ends, bend) = side(points, next);
                let ([a, b], [c, d]) = (end[1], along(ends, bend, 0.0)[1]);
                libm::atan2(a * d - b * c, a * c + b * d)
            }
        };
        // where it goes back the way it came it ends, as an open line does: from its left round to its right
        match by.abs() > HALF - 1e-6 {
            true => round(end, -HALF, &[1.0]),
            false if by.abs() > 1e-9 => round(end, by, signs),
            false => {}
        }
        if !comes[i] {
            round(on(0), HALF, &[1.0]);
        }
    }
    all
}

/// Which way the side that ends at a point comes there, and which way the next one goes on.
pub fn ways(points: &[LinePoint], at: usize) -> [P2; 2] {
    let way = |i: usize, t: f64| {
        let (ends, bend) = side(points, i);
        along(ends, bend, t)[1]
    };
    [way(before(points, at), 1.0), way(at, 0.0)]
}

/// The same line with every side moved to its left. A round side keeps its middle, and where two sides meet they do so again.
pub fn moved(points: &[LinePoint], by: f64) -> Vec<LinePoint> {
    each_moved(points, |_| by)
}

/// The same with a length for each side, by its number.
fn each_moved(points: &[LinePoint], by: impl Fn(usize) -> f64) -> Vec<LinePoint> {
    let corner = |i: usize| -> P2 {
        let (i, k) = match is_lifted(points[i][2]) {
            true => (after(points, before(points, i)), before(points, i)),
            false => (i, before(points, i)),
        };
        let (p, [a, b]) = (points[i], ways(points, i).map(|[x, y]| [-y, x]));
        let goes = [k, i].map(&by);
        let turn = a[0] * b[1] - a[1] * b[0];
        let mut q = match goes[0] == goes[1] {
            true => {
                let share = goes[0] / (1.0 + a[0] * b[0] + a[1] * b[1]).max(1e-3);
                [p[0] + share * (a[0] + b[0]), p[1] + share * (a[1] + b[1])]
            }
            false if turn.abs() < 1e-3 => {
                // they go the same way, so it can be beside one of them only
                let (by, a) = if goes[0].abs() > goes[1].abs() {
                    (goes[0], a)
                } else {
                    (goes[1], b)
                };
                return [p[0] + by * a[0], p[1] + by * a[1]];
            }
            false => [
                p[0] + (goes[0] * b[1] - goes[1] * a[1]) / turn,
                p[1] + (goes[1] * a[0] - goes[0] * b[0]) / turn,
            ],
        };
        if points[i][2] == 0.0 && points[k][2] == 0.0 {
            return q;
        }
        // that holds for straight sides. Of round ones it is where to begin to look
        for _ in 0..20 {
            // which way is out to the right of each, and how far it still has to go
            let [(u, m), (v, n)] = [(k, goes[0]), (i, goes[1])].map(|(i, by)| {
                let (ends, bend) = side(points, i);
                let right = match circle(ends, bend) {
                    Some((c, _)) => {
                        let (to, s) = ([q[0] - c[0], q[1] - c[1]], bend.signum());
                        let long = to[0].hypot(to[1]).max(1e-300);
                        [s * to[0] / long, s * to[1] / long]
                    }
                    None => {
                        let [x, y] = along(ends, 0.0, 0.0)[1];
                        [y, -x]
                    }
                };
                (right, -by - from_side(q, points, i)[1])
            });
            let turn = u[0] * v[1] - u[1] * v[0];
            if turn.abs() < 1e-6 || m.abs().max(n.abs()) <= 1e-15 * goes[0].abs().max(goes[1].abs()) {
                break; // one goes on as the other came: they have one place beside them
            }
            q = [q[0] + (m * v[1] - n * u[1]) / turn, q[1] + (n * u[0] - m * v[0]) / turn];
        }
        q
    };
    let at: Vec<P2> = (0..points.len()).map(corner).collect();
    let one = |i: usize| {
        let (ends, bend) = side(points, i);
        let bend = circle(ends, bend).map_or(bend, |(c, _)| {
            let [a, b] = [at[i], at[(i + 1) % at.len()]].map(|p| [p[0] - c[0], p[1] - c[1]]);
            let turn = bend.signum() * libm::atan2(a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1]);
            let was = 4.0 * libm::atan(bend.abs());
            // the whole turn that it is nearest to
            let turn = turn + std::f64::consts::TAU * ((was - turn) / std::f64::consts::TAU).round();
            bend.signum() * libm::tan(0.25 * turn)
        });
        [at[i][0], at[i][1], bend]
    };
    (0..points.len()).map(one).collect()
}

/// The same line with one side pulled to its right. A round side that runs on smoothly into straight ones does so afterwards too:
/// the end of a slot goes along with it, and a round corner gets larger or smaller.
pub fn pulled(points: &[LinePoint], i: usize, by: f64) -> Vec<LinePoint> {
    let dot = |a: P2, b: P2| a[0] * b[0] + a[1] * b[1];
    let plus = |a: P2, b: P2, by: f64| [a[0] + by * b[0], a[1] + by * b[1]];
    let smooth = |at: usize| {
        let [a, b] = ways(points, at);
        (a[0] * b[1] - a[1] * b[0]).abs() < 1e-4 && dot(a, b) > 0.0
    };
    // the way of the straight side on the other side of a round one, and that one before or after it
    let beyond = |k: usize, ahead: bool| {
        let next = if ahead { after(points, k) } else { before(points, k) };
        let at = if ahead { next } else { k };
        (smooth(at) && points[next][2] == 0.0 && next != k).then(|| ways(points, at)[0])
    };
    let mut all = each_moved(points, |k| if k == i { -by } else { 0.0 });
    let ([a, b], bend) = side(points, i);
    let put = |all: &mut Vec<LinePoint>, k: usize, p: P2| (all[k][0], all[k][1]) = (p[0], p[1]);
    if bend != 0.0 {
        let (Some(u), Some(v)) = (beyond(i, false), beyond(i, true)) else {
            return all;
        };
        let [middle, way] = along([a, b], bend, 0.5);
        let out = [way[1], -way[0]];
        let turn = u[0] * v[1] - u[1] * v[0];
        let to = match turn.abs() < 1e-3 {
            true => [a, b].map(|p| plus(p, out, by)),
            false => {
                // about the corner that it rounds
                let t = ((b[0] - a[0]) * v[1] - (b[1] - a[1]) * v[0]) / turn;
                let corner = plus(a, u, t);
                let off = plus(middle, corner, -1.0);
                let times = (1.0 + by * dot(out, off) / dot(off, off).max(1e-300)).max(0.0);
                [a, b].map(|p| plus(corner, plus(p, corner, -1.0), times))
            }
        };
        put(&mut all, i, to[0]);
        put(&mut all, after(points, i), to[1]);
        all[i][2] = bend;
        for k in [before(points, i), after(points, i)] {
            all[k][2] = points[k][2];
        }
        return all;
    }
    let way = along([a, b], 0.0, 0.0)[1];
    let out = [way[1], -way[0]];
    for ahead in [false, true] {
        let k = if ahead { after(points, i) } else { before(points, i) };
        if points[k][2] == 0.0 || !smooth(if ahead { k } else { i }) {
            continue;
        }
        let Some(goes) = beyond(k, ahead).filter(|goes| dot(*goes, out).abs() > 0.1) else {
            continue;
        };
        let ends = side(points, k).0.map(|p| plus(p, goes, by / dot(goes, out)));
        put(&mut all, k, ends[0]);
        put(&mut all, after(points, k), ends[1]);
        all[k][2] = points[k][2];
    }
    all
}

/// Sides along a curve that is known by places on it and its way there, never more than `fine` beside them. Each goes on smoothly from
/// the one before. Ends with the side to the last place, without that place itself.
pub fn fitted(curve: &[[P2; 2]], fine: f64) -> Vec<LinePoint> {
    let last = curve.len().saturating_sub(1);
    let sides = |i: usize, k: usize| {
        let sides = two_sides(curve[i], curve[k]);
        let [[x, y], _] = curve[k];
        let line: Vec<LinePoint> = sides.iter().copied().chain([[x, y, LIFTED]]).collect();
        let is_near = |[p, _]: &[P2; 2]| (0..sides.len()).any(|s| from_side(*p, &line, s)[0].abs() <= fine);
        // no side goes round by more than half
        let does = sides.iter().all(|p| p[2].abs() < 1.0 + 1e-6) && curve[i + 1..k].iter().all(is_near);
        (does || k == i + 1).then_some(sides)
    };
    let (mut all, mut i) = (vec![], 0);
    while i < last {
        // as far as one or two sides go: first in larger and larger steps, then in smaller ones
        let (mut good, mut step) = (i + 1, 1);
        while good + step <= last && sides(i, good + step).is_some() {
            good += step;
            step *= 2;
        }
        while step > 0 {
            if good + step <= last && sides(i, good + step).is_some() {
                good += step;
            }
            step /= 2;
        }
        all.extend(sides(i, good).expect("it was looked at, or is the next one"));
        i = good;
    }
    all
}

/// From one place to another, leaving and coming the given ways: one side where that will do, else two that meet smoothly.
fn two_sides([a, u]: [P2; 2], [b, v]: [P2; 2]) -> Vec<LinePoint> {
    let dot = |a: P2, b: P2| a[0] * b[0] + a[1] * b[1];
    let angle = |a: P2, b: P2| (a[0] * b[1] - a[1] * b[0]).atan2(dot(a, b));
    let bend = |x: f64| if x.abs() < 1e-7 { 0.0 } else { (0.5 * x).tan() };
    let goes = [b[0] - a[0], b[1] - a[1]];
    let [leaves, comes] = [angle(u, goes), angle(goes, v)];
    if (leaves - comes).abs() < 1e-5 {
        return vec![[a[0], a[1], bend(0.5 * (leaves + comes))]];
    }
    // both end as far from where they meet, measured along the ways
    let (square, on) = (dot(goes, goes), dot(goes, [u[0] + v[0], u[1] + v[1]]));
    let apart = 2.0 * (1.0 - dot(u, v));
    let far = if apart > 1e-12 {
        ((on * on + apart * square).sqrt() - on) / apart
    } else {
        square / (2.0 * on)
    };
    if !far.is_finite() || far <= 0.0 {
        return vec![[a[0], a[1], 0.0]];
    }
    let half = [0, 1].map(|k| 0.5 * (a[k] + far * u[k] + b[k] - far * v[k]));
    let [first, second] = [[half[0] - a[0], half[1] - a[1]], [b[0] - half[0], b[1] - half[1]]];
    vec![
        [a[0], a[1], bend(angle(u, first))],
        [half[0], half[1], bend(angle(second, v))],
    ]
}

/// Places on a smooth curve with its way at each: that of the circle through it and its neighbors. `round`: the last goes on to the first,
/// which isn't there again.
pub fn with_ways(places: &[P2], round: bool) -> Vec<[P2; 2]> {
    let n = places.len();
    let way = |i: usize| {
        let (a, b) = match round {
            true => ((i + n - 1) % n, (i + 1) % n),
            false => (i.saturating_sub(1), (i + 1).min(n - 1)),
        };
        let to = |a: usize, b: usize| [places[b][0] - places[a][0], places[b][1] - places[a][1]];
        let unit = |[x, y]: P2| {
            let long = x.hypot(y).max(1e-300);
            [x / long, y / long]
        };
        // on a circle a chord is turned from the way at its end by half the angle it spans, and so is what one place sees of two others
        let turned = |[x, y]: P2, [a, b]: P2, [c, d]: P2| {
            let (cos, sin) = (a * c + b * d, a * d - b * c);
            [x * cos - y * sin, x * sin + y * cos]
        };
        let way = match (a == i, b == i) {
            _ if n < 3 => to(0, n - 1),
            (true, _) => turned(to(0, 1), to(1, 2), to(0, 2)),
            (_, true) => turned(to(n - 2, n - 1), to(n - 3, n - 2), to(n - 3, n - 1)),
            _ => turned(to(i, b), to(a, b), to(a, i)),
        };
        unit(way)
    };
    (0..n).map(|i| [places[i], way(i)]).collect()
}
