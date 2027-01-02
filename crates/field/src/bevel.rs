// SPDX-License-Identifier: GPL-3.0-or-later
//! What a bevel takes off along one edge, or fills in where the edge is an inside one: the space between the two walls that meet there
//! and the round or flat that takes the place of the edge. shaders/bevel.slang gives the same answers.
//!
//! The round is that of a ball which touches both walls, at whatever angle they meet. Its size can change along the edge. Where the
//! edge ends, a third wall stands, and the edges it makes with the first two may have bevels as well. All that ends in one corner works
//! out the finished corner from its three walls in the same way, so the pieces fit whichever was made first.

use crate::vec3::{Real, add, cross, dot, long, scale, sub, unit};

type P3 = [f64; 3];
/// Four numbers as the card reads them.
pub(crate) type Row<T> = [T; 4];

/// A flat or round wall that goes on without an end: a plane, a cylinder or a cone. Its value is `round` times the distance from the
/// surface of the cylinder of this radius along `way`, and the rest of it goes up along `way`. A plane has `round` 0 and faces `way`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    pub at: P3,
    pub way: P3,
    pub radius: f64,
    pub round: f64,
}

/// A place on the edge, and how large the bevel is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BevelStop {
    pub at: P3,
    pub size: f64,
}

/// How the three walls of a corner make up what is solid there, and how the bevels of its three edges come together. For an inside edge
/// that is said of the air.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    /// In all three. Each bevel runs out to the end.
    All,
    /// In all three, with rounds of one size: a ball stands in the corner.
    Ball,
    /// In all three, with rounds of unlike sizes: that of the first two walls is the largest, and the others roll over it.
    Over,
    /// The same when that of the first and third is.
    OverFirst,
    /// The same when that of the second and third is.
    OverSecond,
    /// In the two of the edge, or in the third: the edge runs into a wall.
    OrThird,
    /// In the second, and in the first or the third: the edge turns inward and goes on along the second.
    OnSecond,
    /// The same with first and second swapped.
    OnFirst,
}

impl Corner {
    pub const ALL: [Corner; 8] = [
        Corner::All,
        Corner::Ball,
        Corner::Over,
        Corner::OverFirst,
        Corner::OverSecond,
        Corner::OrThird,
        Corner::OnSecond,
        Corner::OnFirst,
    ];

    /// Whether a place is in what is solid there, by which of the three walls it is in.
    pub(crate) fn holds(self, a: bool, b: bool, c: bool) -> bool {
        match self {
            Corner::OrThird => a && b || c,
            Corner::OnSecond => b && (a || c),
            Corner::OnFirst => a && (b || c),
            _ => a && b && c,
        }
    }

    fn is_in_all(self) -> bool {
        self as u8 <= Corner::OverSecond as u8
    }
}

/// How a bevel ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BevelEnd {
    pub wall: Wall,
    pub corner: Corner,
    /// Of the bevel between the first wall and this one: how far it goes on each of the two. Then between the second and this one.
    /// 0: none there. Below 0: a flat one.
    pub beside: [[f64; 2]; 2],
    /// Where three flat bevels meet: the way out of the triangle there, and how far out it lies.
    pub triangle: Option<(P3, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bevel {
    /// Which of the edges its step was given, from 0. It says whose it is, not how it looks.
    pub edge: usize,
    /// The size that was asked for. The stops say what became of it.
    pub asked: f64,
    /// It was asked to get smaller where a wall is too thin, see [`crate::Bevels`].
    pub held: bool,
    /// It is taken off. Else it is filled in.
    pub outside: bool,
    /// They face away from what is taken off or filled in.
    pub walls: [Wall; 2],
    pub flat: bool,
    /// How much farther it goes on the second wall than on the first. Only of a flat one.
    pub ratio: f64,
    /// Along the edge. Closed, the last goes on to the first.
    pub stops: Vec<BevelStop>,
    pub ends: Option<[BevelEnd; 2]>,
    /// So much farther past its walls than it has to be. An offset after it moves the walls out, and by half of this
    /// at the most it still takes off the edge between them.
    pub over: f64,
}

/// Before the stops.
const HEAD: usize = 14;
/// What is taken off goes so far past its walls, in sizes, and what is filled in so far into them. If it ended just there, a skin
/// without thickness would be left.
const PAST: [f64; 2] = [0.1, 0.02];

/// Which numbers of [`Bevel::points`] are lengths.
pub(crate) fn lengths() -> impl Iterator<Item = [bool; 4]> {
    let (all, none, at, end) = (
        [true; 4],
        [false; 4],
        [true, true, true, false],
        [false, false, false, true],
    );
    let wall = [all, none];
    let ending = [all, none, all, end];
    let head = [
        vec![at, at],
        vec![[false, false, true, false], [false, true, false, false]],
        [wall; 2].concat(),
        [ending; 2].concat(),
    ];
    head.concat().into_iter().chain(std::iter::repeat(all))
}

impl Wall {
    pub fn plane(at: P3, way: P3) -> Wall {
        let (radius, round) = (0.0, 0.0);
        Wall { at, way, radius, round }
    }

    /// The other side of it.
    pub fn flipped(self) -> Wall {
        Wall {
            way: scale(self.way, -1.0),
            round: -self.round,
            ..self
        }
    }

    pub fn is_flat(&self) -> bool {
        self.round == 0.0
    }

    fn rows(&self, middle: P3, by: f64) -> [Row<f64>; 2] {
        let at = scale(sub(self.at, middle), by);
        [with(at, self.radius * by), with(self.way, self.round)]
    }

    /// How far a place is from it, below 0 inside, and which way that grows.
    pub fn look(&self, p: P3) -> (f64, P3) {
        let seen = wall(&self.rows([0.0; 3], 1.0), p);
        (seen.v, seen.g)
    }
}

fn with([x, y, z]: P3, w: f64) -> Row<f64> {
    [x, y, z, w]
}

impl Bevel {
    /// For the steps of a [`crate::Recipe`]: the middle of it, and what [`crate::Outline::Bevel`] goes through, with all lengths times `by`.
    /// The fourth number of the first two is its slope.
    pub fn points(&self, by: f64) -> (P3, Vec<crate::Point>) {
        let ([low, high], middle) = (self.bounds(), self.middle());
        let corners = [low, high].map(|p| with(scale(sub(p, middle), by), self.slope()));
        let rows = corners.into_iter().chain(self.rows(middle, by));
        (middle, rows.map(|row| row.map(|x| x as f32)).collect())
    }

    /// How fast its value changes with the place, at most. Where one end is a corner in all three walls and the other isn't, both ends
    /// add to the value of the edge alone. Past the walls it is up to 5/3 ([`over_round`]), and more where the ends are not alike.
    pub(crate) fn slope(&self) -> f64 {
        match self.ends.map(|ends| ends.map(|end| end.corner)) {
            Some([a, b]) if a.is_in_all() != b.is_in_all() => 3.0,
            Some([a, b]) if a != b && !a.is_in_all() => 2.0,
            _ => 5.0 / 3.0,
        }
    }

    /// The box around it.
    pub(crate) fn bounds(&self) -> [P3; 2] {
        let [far, more] = self.reach();
        let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for stop in &self.stops {
            let r = far * stop.size + more;
            low = std::array::from_fn(|i| low[i].min(stop.at[i] - r));
            high = std::array::from_fn(|i| high[i].max(stop.at[i] + r));
        }
        [low, high]
    }

    pub(crate) fn middle(&self) -> P3 {
        let [low, high] = self.bounds();
        scale(add(low, high), 0.5)
    }

    /// How far from the edge it touches its walls where it is this large.
    pub(crate) fn near(&self, size: f64) -> f64 {
        let far = match self.flat {
            true => self.ratio,
            false => touches(self.walls.map(|w| w.look(self.stops[0].at).1)),
        };
        size * far.max(1.0)
    }

    /// How far from the edge it can be, in sizes, and what comes to that because the edge is given by straight pieces.
    fn reach(&self) -> [f64; 2] {
        let n = self.stops.len();
        let (mut far, mut more) = (1.0f64, 0.0f64);
        for i in 0..n {
            let [a, b] = [i, (i + 1) % n].map(|i| self.stops[i].at);
            let ways = self.walls.map(|w| w.look(a).1);
            far = far.max(if self.flat { self.ratio } else { touches(ways) });
            if i + 1 < n || self.ends.is_none() {
                let half = scale(add(a, b), 0.5);
                more = self.walls.iter().map(|w| w.look(half).0.abs()).fold(more, f64::max);
            }
        }
        // a larger one that ends in the same corner is rolled over by this one there
        for (end, stop) in self.ends.iter().flatten().zip([0, n - 1]) {
            let BevelStop { at, size } = self.stops[stop];
            let way = end.wall.look(at).1;
            let on = |i: usize| {
                let [a, b] = end.beside[i];
                let by = if a > 0.0 {
                    touches([self.walls[i].look(at).1, way])
                } else {
                    1.0
                };
                a.abs().max(b.abs()) * by
            };
            more = more.max(on(0).max(on(1)) - 0.6 * far * size);
        }
        // beside a wall that leans the end of it lies farther from the end of the edge
        [1.6 * far, 1.5 * more + 1e-6 * far * self.most() + 1.6 * far * self.over]
    }

    pub(crate) fn most(&self) -> f64 {
        self.stops.iter().map(|s| s.size).fold(0.0, f64::max)
    }

    /// As [`value`] reads it: around `middle`, with all lengths times `by`.
    pub(crate) fn rows(&self, middle: P3, by: f64) -> Vec<Row<f64>> {
        let [far, more] = self.reach();
        let corner = |i: usize| self.ends.map_or(0.0, |ends| 1.0 + f64::from(ends[i].corner as u8));
        let on = |yes: bool| if yes { 1.0 } else { 0.0 };
        let mut rows = vec![
            [
                self.stops.len() as f64,
                on(self.ends.is_none()) + 2.0 * on(self.outside) + 4.0 * on(self.flat),
                self.over * by,
                self.ratio,
            ],
            [far, more * by, corner(0), corner(1)],
        ];
        self.walls.iter().for_each(|w| rows.extend(w.rows(middle, by)));
        for i in 0..2 {
            let Some(ends) = &self.ends else {
                rows.extend([[0.0; 4]; 4]);
                continue;
            };
            let [[a, b], [c, d]] = ends[i].beside;
            rows.extend(ends[i].wall.rows(middle, by));
            rows.push([a * by, b * by, c * by, d * by]);
            rows.push(
                ends[i]
                    .triangle
                    .map_or([0.0; 4], |(way, far)| with(way, (far - dot(way, middle)) * by)),
            );
        }
        debug_assert_eq!(rows.len(), HEAD);
        rows.extend(
            self.stops
                .iter()
                .map(|s| with(scale(sub(s.at, middle), by), s.size * by)),
        );
        rows
    }
}

/// How far from the edge a ball of size 1 touches two walls that face these ways.
fn touches([a, b]: [P3; 2]) -> f64 {
    ((1.0 - dot(a, b)) / (1.0 + dot(a, b)).max(1e-6)).sqrt()
}

/// How far a place is from something and which way that grows. `v` is as if every wall were flat, `real` as it is.
#[derive(Clone, Copy)]
struct Seen<T> {
    v: T,
    real: T,
    g: [T; 3],
}

impl<T: Real> Seen<T> {
    fn new(v: T, g: [T; 3]) -> Seen<T> {
        Seen { v, real: v, g }
    }

    fn turned(self) -> Seen<T> {
        let minus = T::of(-1.0);
        Seen {
            v: self.v * minus,
            real: self.real * minus,
            g: scale(self.g, minus),
        }
    }

    fn or_more(self, o: Seen<T>) -> Seen<T> {
        Seen {
            real: self.real.max(o.real),
            ..if self.v >= o.v { self } else { o }
        }
    }
}

fn wall<T: Real>([a, b]: &[Row<T>; 2], p: [T; 3]) -> Seen<T> {
    let (way, round) = ([b[0], b[1], b[2]], b[3]);
    let off = sub(p, [a[0], a[1], a[2]]);
    let up = dot(off, way);
    if round == T::of(0.0) {
        return Seen::new(up, way);
    }
    let out = sub(off, scale(way, up));
    let far = long(out).max(T::of(1e-12));
    let rise = (T::of(1.0) - round * round).max(T::of(0.0)).sqrt();
    let g = add(scale(out, round / far), scale(way, rise));
    Seen::new(round * (far - a[3]) + rise * up, g)
}

/// The face of a flat bevel between two walls.
fn slant<T: Real>(a: Seen<T>, b: Seen<T>, [on_a, on_b]: [T; 2]) -> Seen<T> {
    let (none, one) = (T::of(0.0), T::of(1.0));
    let c = dot(a.g, b.g);
    let square = (one - c * c).max(T::of(1e-6));
    let g = sub([none; 3], add(scale(a.g, one / on_b), scale(b.g, one / on_a)));
    let much = long(g).max(T::of(1e-12));
    let v = (square.sqrt() - a.v / on_b - b.v / on_a) / much;
    Seen::new(v, scale(g, one / much))
}

/// What is in both, with a bevel where the two meet that goes so far on each of them. 0: none. Below 0: a flat one.
fn both<T: Real>(a: Seen<T>, b: Seen<T>, [on_a, on_b]: [T; 2]) -> Seen<T> {
    let none = T::of(0.0);
    let sharp = a.or_more(b);
    if on_a == none {
        return sharp;
    }
    let c = dot(a.g, b.g);
    if c > T::of(0.9999) {
        return sharp; // they face the same way
    }
    let square = (T::of(1.0) - c * c).max(T::of(1e-6));
    if on_a < none {
        return sharp.or_more(slant(a, b, [on_a, on_b]));
    }
    // from the middle of the ball, by how much of each way it is
    let (x, y) = (a.v + on_a, b.v + on_a);
    let (l, m) = ((x - y * c) / square, (y - x * c) / square);
    if !(l > none && m > none) {
        return sharp;
    }
    let far = (x * l + y * m).max(none).sqrt().max(T::of(1e-12));
    let g = scale(add(scale(a.g, l), scale(b.g, m)), T::of(1.0) / far);
    // Which way something grows can change at once. Far beyond both walls the value would then jump by as much as it is large: there it
    // grows no quicker than the walls do.
    let more = (T::of(2.0) / (T::of(1.0) + c).max(T::of(1e-6))).sqrt() - T::of(1.0);
    let deep = more * (on_a + sharp.v.max(none).min(T::of(2.0) * on_a));
    Seen::new((far - on_a).min(sharp.v + deep), g)
}

/// What is in either, with the inside edge filled in.
fn either<T: Real>(a: Seen<T>, b: Seen<T>, on: [T; 2]) -> Seen<T> {
    both(a.turned(), b.turned(), on).turned()
}

/// Between two sizes, by how much farther out the one is than the other.
fn between<T: Real>(a: T, b: T, more: T, over: T) -> [T; 2] {
    let part = (T::of(0.5) + T::of(0.5) * more / over.max(T::of(1e-12)))
        .max(T::of(0.0))
        .min(T::of(1.0));
    [b + (a - b) * part; 2]
}

/// A round over a bevel of the first two, and the third. Largest first, so it rolls over what is there.
fn over<T: Real>(a: Seen<T>, b: Seen<T>, c: Seen<T>, ab: T, ac: T, bc: T) -> Seen<T> {
    let first = both(a, b, [ab, ab]);
    both(first, c, between(ac, bc, a.v - b.v, ab))
}

/// Three walls with a round of one size: a ball stands in the corner.
fn ball<T: Real>(a: Seen<T>, b: Seen<T>, c: Seen<T>, r: T) -> Option<Seen<T>> {
    let whole = dot(a.g, cross(b.g, c.g));
    if whole.abs() < T::of(1e-3) {
        return None;
    }
    let by = T::of(1.0) / whole;
    let [u, v, w] = [cross(b.g, c.g), cross(c.g, a.g), cross(a.g, b.g)].map(|x| scale(x, by));
    let d = add(add(scale(u, a.v + r), scale(v, b.v + r)), scale(w, c.v + r));
    // how much of each way it is
    let none = T::of(0.0);
    if [u, v, w].iter().any(|x| dot(*x, d) <= none) {
        return None;
    }
    let far = long(d).max(T::of(1e-12));
    Some(Seen::new(far - r, scale(d, T::of(1.0) / far)))
}

/// The finished corner of three walls. `ab` and the others: how far the bevel between two goes on each.
#[allow(clippy::too_many_arguments)]
fn corner<T: Real>(
    kind: Corner,
    a: Seen<T>,
    b: Seen<T>,
    c: Seen<T>,
    ab: [T; 2],
    ac: [T; 2],
    bc: [T; 2],
    triangle: Option<Seen<T>>,
) -> Seen<T> {
    match kind {
        Corner::Over => over(a, b, c, ab[0], ac[0], bc[0]),
        Corner::OverFirst => over(a, c, b, ac[0], ab[0], bc[0]),
        Corner::OverSecond => over(b, c, a, bc[0], ab[0], ac[0]),
        Corner::All | Corner::Ball => {
            if kind == Corner::Ball
                && let Some(ball) = ball(a, b, c, ab[0])
            {
                return ball;
            }
            let all = both(a, b, ab).or_more(both(a, c, ac)).or_more(both(b, c, bc));
            triangle.map_or(all, |t| all.or_more(t))
        }
        Corner::OrThird => or_third([a, b, c], ab, ac, bc),
        // in the one wall, and in the first or the third, is the same seen from the air
        Corner::OnSecond => or_third([a, c, b].map(Seen::turned), ac, ab, [bc[1], bc[0]]).turned(),
        Corner::OnFirst => or_third([b, c, a].map(Seen::turned), bc, [ab[1], ab[0]], [ac[1], ac[0]]).turned(),
    }
}

/// What is in the first two walls, or in the third. The formulas for two walls take them as flat, so none is given a crease: over
/// one it would jump.
fn or_third<T: Real>([a, b, c]: [Seen<T>; 3], ab: [T; 2], ac: [T; 2], bc: [T; 2]) -> Seen<T> {
    let none = T::of(0.0);
    if ab[0] > none {
        let differ = (ac[0] - bc[0]).max(bc[0] - ac[0]);
        if differ > T::of(2.0) * ab[0] {
            return both(either(a, c, ac), either(b, c, bc), ab); // so small a round is nearly a crease
        }
        // between unlike sizes the round goes over from one to the other on twice as much length
        return either(
            both(a, b, ab),
            c,
            between(ac[0], bc[0], a.v - b.v, ab[0].max(T::of(2.0) * differ)),
        );
    }
    let all = either(a, c, ac).or_more(either(b, c, bc));
    if ab[0] == none {
        return all;
    }
    let on = [0, 1].map(|i| T::of(0.5) * (ac[i] + bc[i]));
    all.or_more(either(slant(a, b, ab), c, on))
}

/// How far a place is from what a bevel changes, below 0 inside. `rows` is what [`Bevel::rows`] gives.
pub(crate) fn value<T: Real>(rows: &[Row<T>], p: [T; 3]) -> T {
    value_and_done(rows, p).0
}

/// And how far it is from the finished corner, above 0 where that leaves nothing.
pub(crate) fn value_and_done<T: Real>(rows: &[Row<T>], p: [T; 3]) -> (T, T) {
    let (none, half) = (T::of(0.0), T::of(0.5));
    let xyz = |r: &Row<T>| [r[0], r[1], r[2]];
    let stops = &rows[HEAD..];
    let (flat, kind) = match rows[0][1] >= T::of(4.0) {
        true => (true, rows[0][1] - T::of(4.0)),
        false => (false, rows[0][1]),
    };
    let (outside, closed) = (kind >= T::of(2.0), kind == T::of(1.0) || kind == T::of(3.0));
    let over = rows[0][2];
    let many = if closed { stops.len() } else { stops.len() - 1 };
    let (mut near, mut size) = (T::of(1e30), none);
    for i in 0..many {
        let (a, b) = (&stops[i], &stops[(i + 1) % stops.len()]);
        let (e, w) = (sub(xyz(b), xyz(a)), sub(p, xyz(a)));
        let on = (dot(w, e) / dot(e, e).max(T::of(1e-24))).max(none).min(T::of(1.0));
        let off = sub(w, scale(e, on));
        let far = dot(off, off);
        if far < near {
            (near, size) = (far, a[3] + (b[3] - a[3]) * on);
        }
    }
    let beside = near.sqrt() - rows[1][0] * size - rows[1][1];
    if size <= none {
        return (beside.max(T::of(1e-6)), none);
    }
    let walls = [2, 4].map(|i| [rows[i], rows[i + 1]]);
    let is_round = walls.iter().any(|w| w[1][3] != none);
    // The middle of the ball. The walls are taken as flat from how they stand there: that is where it touches them.
    let mut middle = p;
    for _ in 0..if is_round { 4 } else { 0 } {
        let [a, b] = [0, 1].map(|i| wall(&walls[i], middle));
        let c = dot(a.g, b.g);
        let square = (T::of(1.0) - c * c).max(T::of(1e-3));
        let (x, y) = (a.v + size, b.v + size);
        let by = add(scale(a.g, (x - y * c) / square), scale(b.g, (y - x * c) / square));
        // and along the walls to where it is nearest
        let along = cross(a.g, b.g);
        let on = dot(sub(p, middle), along) / dot(along, along).max(T::of(1e-6));
        middle = add(sub(middle, by), scale(along, on));
    }
    let to = sub(p, middle);
    let as_flat = |w: &[Row<T>; 2]| {
        let seen = wall(w, middle);
        Seen {
            v: seen.v + dot(seen.g, to),
            real: wall(w, p).v,
            g: seen.g,
        }
    };
    let own = match flat {
        true => [none - size, none - size * rows[0][3]],
        false => [size; 2],
    };
    let [a, b] = [0, 1].map(|i| as_flat(&walls[i]));
    let here = walls.each_ref().map(|w| wall(w, p));
    let past = size * T::of(PAST[usize::from(!outside)]) + over;
    // at an end wall it is the other way around: there a cut goes out, and what is filled in ends flush
    let (into, out) = if outside { (none, past) } else { (past, none) };
    let (x, y) = (a.real - past, b.real - past);
    if closed {
        let done = both(a, b, own).real;
        let all = x
            .max(y)
            .max(none - done)
            .max(over_round(a.real.max(b.real) - over, done));
        return (all.min(beside.max(none) + half * size).max(beside), done);
    }
    // What stands there with sharp edges, and the finished corner of each end. Both ends count everywhere, so nothing jumps between them.
    let (mut sharp, mut ends) = ([x, y, T::of(-1e30)], [(none, false); 2]);
    let mut before = [none; 2];
    let mut most = [deep(a, b, own[1]), deep(a, b, own[0])];
    for (i, at) in [(0, 6), (1, 10)] {
        let (on, triangle) = (rows[at + 2], rows[at + 3]);
        let tip = (dot(xyz(&triangle), xyz(&triangle)) > half)
            .then(|| Seen::new(dot(xyz(&triangle), p) - triangle[3], xyz(&triangle)));
        let c = as_flat(&[rows[at], rows[at + 1]]);
        let kind = Corner::ALL
            .iter()
            .find(|k| rows[1][2 + i] < T::of(f64::from(**k as u8) + 1.5));
        let kind = *kind.unwrap_or(&Corner::OnFirst);
        let done = corner(kind, a, b, c, own, [on[0], on[1]], [on[2], on[3]], tip);
        let others = [deep(a, c, on[1]), deep(b, c, on[3])];
        for k in 0..2 {
            most[k] = most[k].max(others[k]);
        }
        ends[i] = (done.real, kind.is_in_all());
        // where the third makes an inside edge with one of them, or with both, a round may lie in it: that is there before this one
        let third = wall(&[rows[at], rows[at + 1]], p);
        let [ac, bc] = [0, 1].map(|i| either(here[i], third, [on[2 * i], on[2 * i + 1]]).real);
        before[i] = match kind {
            Corner::OnSecond => ac.max(b.real),
            Corner::OnFirst => bc.max(a.real),
            Corner::OrThird => ac.max(bc),
            _ => a.real.max(b.real).max(c.real),
        };
        match kind {
            // and along the edge that goes on there, until the round has the size it has on that
            Corner::OnSecond => {
                sharp[0] = sharp[0].min((ac - out).max(a.v.min(a.real) - on_around(own[0], [on[0], on[3]])))
            }
            Corner::OnFirst => {
                sharp[1] = sharp[1].min((bc - out).max(b.v.min(b.real) - on_around(own[1], [on[2], on[1]])))
            }
            Corner::OrThird => {
                let both = before[i] - past;
                (sharp[0], sharp[1]) = (sharp[0].min(both), sharp[1].min(both));
                sharp[2] = sharp[2].max(none - c.real - into); // nothing is changed in the wall it runs into
            }
            _ => sharp[2] = sharp[2].max(c.real - out),
        }
    }
    let of_both = |[one, other]: [T; 2], alone: T| match [ends[0].1, ends[1].1] {
        [true, true] => one.max(other),
        [false, false] => one.min(other),
        // what each adds to the edge alone, or takes away
        _ => one + other - alone,
    };
    let done = of_both(ends.map(|e| e.0), both(a, b, own).real);
    let before = of_both(before, a.real.max(b.real));
    let all = sharp[0].max(sharp[1]).max(sharp[2]).max(none - done);
    let all = all.max(over_round(before - over, done));
    // what the others beside it do farther along their own edges is theirs
    let all = [(a, most[0]), (b, most[1])].into_iter().fold(all, |all, (w, most)| {
        all.max(none - w.v.max(w.real) - most - half * over)
    });
    // far away it is enough to know how far it is at least
    (all.min(beside.max(none) + half * size).max(beside), done)
}

/// How far below the one wall a bevel between two reaches: it lies there on the other wall, so far from the edge.
fn deep<T: Real>(a: Seen<T>, b: Seen<T>, on: T) -> T {
    match on < T::of(0.0) {
        true => T::of(0.0) - on,
        false => on * (T::of(1.0) - dot(a.g, b.g)),
    }
}

/// Where an edge turns inward: how far along the next one its bevel has its say. `beside`: the round of the turn, and the next bevel.
pub(crate) fn on_around<T: Real>(own: T, [turn, next]: [T; 2]) -> T {
    let none = T::of(0.0);
    let much = |x: T| x.max(none - x);
    much(own).max(much(turn)).max(T::of(2.0) * much(own - next))
}

/// Past the walls it goes three times as far as the bevel lies below them, so nothing is cut into what stands beside it: `before` is how
/// far a place is from the walls with their sharp edges, `done` with the bevel. On the walls it is as far as the bevel is, or a ray would
/// take the place where the walls had been for the surface.
fn over_round<T: Real>(before: T, done: T) -> T {
    T::of(4.0 / 3.0) * before - done
}

/// The flat triangle where three flat bevels meet in a corner. `beside` as in [`BevelEnd`], and `own` the same for the first two.
pub(crate) fn triangle(at: P3, ways: [P3; 3], own: [f64; 2], beside: [[f64; 2]; 2]) -> Option<(P3, f64)> {
    let [[ac, ca], [bc, cb]] = beside;
    if own.iter().chain(beside.iter().flatten()).any(|s| *s >= 0.0) {
        return None;
    }
    let (ab, ba) = (own[0], own[1]);
    // on each wall the place that is so far from both of its edges
    let on = |wall: usize, others: [usize; 2], far: [f64; 2]| {
        let n = ways[wall];
        let [u, v] = others.map(|i| unit(sub(ways[i], scale(n, dot(n, ways[i])))));
        let c = dot(u, v);
        let square = 1.0 - c * c;
        // far below 0 already: inward
        let (x, y) = (far[0], far[1]);
        let to = add(scale(u, (x - y * c) / square), scale(v, (y - x * c) / square));
        add(at, to)
    };
    let a = on(0, [1, 2], [ab, ac]);
    let b = on(1, [0, 2], [ba, bc]);
    let c = on(2, [0, 1], [ca, cb]);
    // where the bevel across from a wall reaches past its place, two bevels meet in a line and leave no triangle
    let gone = |p: P3, [i, k]: [usize; 2], far: [f64; 2]| {
        let [x, y] = [i, k].map(|i| Seen::new(dot(ways[i], sub(p, at)), ways[i]));
        both(x, y, far).v > 1e-9 * ab.abs()
    };
    if gone(a, [1, 2], [bc, cb]) || gone(b, [0, 2], [ac, ca]) || gone(c, [0, 1], [ab, ba]) {
        return None;
    }
    let way = unit(cross(sub(b, a), sub(c, a)));
    if !way.iter().all(|x| x.is_finite()) {
        return None;
    }
    let way = scale(way, dot(way, sub(at, a)).signum());
    Some((way, dot(way, a)))
}
