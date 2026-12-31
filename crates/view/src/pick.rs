// SPDX-License-Identifier: GPL-3.0-or-later
//! What is under the pointer, and what is in a box or a line drawn in the view. All of it is worked out from the shapes as
//! they are drawn, and none of it is quick enough for the window's own thread in a big scene.

use std::sync::Arc;

use orrastra_scene::{Matrix, V3};

use crate::Eye;
use crate::body::{Beam, Body};
use crate::choose::stretch;
use crate::meet::{self, Facet, facets};
use crate::parts::{Look, MM, Part, Parts, Placed};

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

impl Eye {
    /// Nearer than this nothing is seen, in meters.
    const NEAR: f64 = 1e-4;

    /// The line into the scene through a place in the view: up from -1 to 1, across by the same measure.
    fn ray(&self, [x, y]: [f64; 2]) -> [V3; 2] {
        let [right, up, back] = self.axes;
        let off: V3 = std::array::from_fn(|i| (right[i] * x + up[i] * y) * self.half);
        if self.flat {
            let from = std::array::from_fn(|i| self.at[i] + off[i] + back[i] * self.before);
            return [from, back.map(|b| -b)];
        }
        let to: V3 = std::array::from_fn(|i| off[i] - back[i]);
        let long = dot(to, to).sqrt();
        [self.at, to.map(|x| x / long)]
    }

    /// How wide the ray through `at` has to be, and how much wider each meter, to hold all of the view up to `half` away
    /// from it. None when no ray is so wide.
    fn around_ray(&self, at: [f64; 2], half: [f64; 2]) -> Option<[f64; 2]> {
        let wide = half[0].hypot(half[1]) * self.half;
        if self.flat {
            return Some([wide, 0.0]);
        }
        // a picture one meter ahead: the ray meets it `long` away, `off` from its middle
        let off = at[0].hypot(at[1]) * self.half;
        let long = off.hypot(1.0);
        let ahead = long - wide * off / long;
        (ahead > 0.0).then(|| [0.0, wide / ahead])
    }

    /// To the right, up and ahead of the eye, in meters.
    fn see(&self, p: V3) -> V3 {
        let to: V3 = std::array::from_fn(|i| p[i] - self.at[i]);
        let [right, up, back] = self.axes;
        [dot(right, to), dot(up, to), -dot(back, to)]
    }

    /// Where a line is in the view, but for what of it is behind the eye.
    pub fn line(&self, ends: [V3; 2]) -> Option<[[f64; 2]; 2]> {
        let [a, b] = ends.map(|p| self.see(p));
        self.seen(a, b)
    }

    fn seen(&self, a: V3, b: V3) -> Option<[[f64; 2]; 2]> {
        let place = |[x, y, far]: V3| {
            let size = if self.flat { self.half } else { far * self.half };
            [x / size, y / size]
        };
        if self.flat || a[2] >= Eye::NEAR && b[2] >= Eye::NEAR {
            return Some([place(a), place(b)]);
        }
        let cut = |from: V3, to: V3| -> V3 {
            let part = (Eye::NEAR - from[2]) / (to[2] - from[2]);
            std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part)
        };
        match (a[2] >= Eye::NEAR, b[2] >= Eye::NEAR) {
            (true, false) => Some([place(a), place(cut(b, a))]),
            (false, true) => Some([place(cut(a, b)), place(b)]),
            _ => None,
        }
    }

    /// Where the boxes of a part are in the view, and whether some of it is behind the eye. None when all of it is.
    fn around(&self, part: &Part) -> Option<([f64; 2], [f64; 2], bool)> {
        let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
        let mut behind = false;
        for body in &part.shape.bodies {
            let corners: [V3; 8] = std::array::from_fn(|k| {
                let own = std::array::from_fn(|i| body.bounds[k >> i & 1][i]);
                self.see(part.place.point(own))
            });
            let mut add = |p: [f64; 2]| {
                for i in 0..2 {
                    (low[i], high[i]) = (low[i].min(p[i]), high[i].max(p[i]));
                }
            };
            if self.flat || corners.iter().all(|c| c[2] >= Eye::NEAR) {
                let points = corners.iter().filter_map(|c| self.seen(*c, *c));
                points.for_each(|p| add(p[0]));
                continue;
            }
            behind = true;
            let edges =
                (0..8).flat_map(|k: usize| (0..3).filter(move |i| k >> i & 1 == 0).map(move |i| [k, k | 1 << i]));
            let cut = edges.filter_map(|[a, b]| self.seen(corners[a], corners[b]));
            cut.flatten().for_each(&mut add);
        }
        (low[0] <= high[0]).then_some((low, high, behind))
    }

    /// The box around a part in the view.
    pub fn bounds(&self, part: &Part) -> Option<[[f64; 2]; 2]> {
        self.around(part).map(|(low, high, _)| [low, high])
    }
}

/// A part of the view: what is in a box, or in a line drawn by hand. Places are as in [`Eye::ray`].
#[derive(Clone)]
pub struct Region {
    low: [f64; 2],
    high: [f64; 2],
    /// For a line: which small squares are in it, counted from the lower left as sums, so any rectangle is looked up at once.
    squares: Option<Squares>,
}

#[derive(Clone)]
struct Squares {
    size: f64,
    wide: usize,
    /// `sums[y * wide + x]`: how many to the left of x and below y are in it.
    sums: Vec<u32>,
}

impl Region {
    pub fn square(a: [f64; 2], b: [f64; 2]) -> Region {
        Region {
            low: [0, 1].map(|i| a[i].min(b[i])),
            high: [0, 1].map(|i| a[i].max(b[i])),
            squares: None,
        }
    }

    /// What a round brush goes over on its way.
    pub fn brushed(line: &[[f64; 2]], reach: f64) -> Region {
        const MOST: f64 = 1024.0;
        let end = |i: usize, f: fn(f64, f64) -> f64, from: f64| line.iter().map(|p| p[i]).fold(from, f);
        let low = [0, 1].map(|i| end(i, f64::min, f64::MAX) - reach);
        let high = [0, 1].map(|i| end(i, f64::max, f64::MIN) + reach);
        let size = ((high[0] - low[0]).max(high[1] - low[1]) / MOST).max(1e-4);
        let [w, h] = [0, 1].map(|i| ((high[i] - low[i]) / size).ceil().max(0.0) as usize);
        let mut on = vec![false; w * h];
        let ways = line.iter().zip(line.iter().skip(1).chain(line.last()));
        for (a, b) in ways {
            let place = |i: usize, x: f64| ((x - low[i]) / size).max(0.0) as usize;
            let ends =
                |i: usize| place(i, a[i].min(b[i]) - reach)..=place(i, a[i].max(b[i]) + reach).min([w, h][i] - 1);
            let way = [b[0] - a[0], b[1] - a[1]];
            let long = (way[0] * way[0] + way[1] * way[1]).max(1e-300);
            for y in ends(1) {
                for x in ends(0) {
                    let p = [
                        low[0] + (x as f64 + 0.5) * size - a[0],
                        low[1] + (y as f64 + 0.5) * size - a[1],
                    ];
                    let far = ((p[0] * way[0] + p[1] * way[1]) / long).clamp(0.0, 1.0);
                    on[y * w + x] |= (p[0] - far * way[0]).hypot(p[1] - far * way[1]) <= reach;
                }
            }
        }
        let wide = w + 1;
        let mut sums = vec![0u32; wide * (h + 1)];
        for y in 0..h {
            let mut row = 0;
            for x in 0..w {
                row += u32::from(on[y * w + x]);
                sums[(y + 1) * wide + x + 1] = sums[y * wide + x + 1] + row;
            }
        }
        Region {
            low,
            high,
            squares: Some(Squares { size, wide, sums }),
        }
    }

    /// What is in a line that closes itself. Where it crosses itself, every second part is in it, as when it is filled.
    pub fn around(line: &[[f64; 2]]) -> Region {
        const MOST: f64 = 1024.0;
        let end = |i: usize, f: fn(f64, f64) -> f64, from: f64| line.iter().map(|p| p[i]).fold(from, f);
        let low = [0, 1].map(|i| end(i, f64::min, f64::MAX));
        let high = [0, 1].map(|i| end(i, f64::max, f64::MIN));
        let size = ((high[0] - low[0]).max(high[1] - low[1]) / MOST).max(1e-4);
        let [w, h] = [0, 1].map(|i| ((high[i] - low[i]) / size).ceil().max(0.0) as usize);
        let wide = w + 1;
        let mut sums = vec![0u32; wide * (h + 1)];
        for y in 0..h {
            let at = low[1] + (y as f64 + 0.5) * size;
            let next = line.iter().skip(1).chain(line.first());
            let mut crossed: Vec<f64> = line
                .iter()
                .zip(next)
                .filter(|(a, b)| (a[1] > at) != (b[1] > at))
                .map(|(a, b)| a[0] + (b[0] - a[0]) * (at - a[1]) / (b[1] - a[1]))
                .collect();
            crossed.sort_by(f64::total_cmp);
            let (mut row, mut c) = (0, 0);
            for x in 0..w {
                let across = low[0] + (x as f64 + 0.5) * size;
                while crossed.get(c).is_some_and(|x| *x < across) {
                    c += 1;
                }
                row += (c % 2) as u32;
                sums[(y + 1) * wide + x + 1] = sums[y * wide + x + 1] + row;
            }
        }
        Region {
            low,
            high,
            squares: Some(Squares { size, wide, sums }),
        }
    }

    /// Whether all of a rectangle is in it. None when only some is.
    fn covers(&self, low: [f64; 2], high: [f64; 2]) -> Option<bool> {
        if (0..2).any(|i| high[i] < self.low[i] || low[i] > self.high[i]) {
            return Some(false);
        }
        let whole = (0..2).all(|i| self.low[i] <= low[i] && high[i] <= self.high[i]);
        let Some(s) = &self.squares else {
            return whole.then_some(true);
        };
        let tall = s.sums.len() / s.wide;
        let place = |i: usize, p: f64, up: bool| {
            let at = (p - self.low[i]) / s.size;
            let at = if up { at.floor() + 1.0 } else { at.floor() };
            (at.max(0.0) as usize).min([s.wide, tall][i] - 1)
        };
        let ([x0, y0], [x1, y1]) = (
            [place(0, low[0], false), place(1, low[1], false)],
            [place(0, high[0], true), place(1, high[1], true)],
        );
        let sum = |x: usize, y: usize| s.sums[y * s.wide + x];
        let many = (sum(x1, y1) + sum(x0, y0)) - (sum(x0, y1) + sum(x1, y0));
        match many as usize {
            0 => Some(false),
            many if whole && many == (x1 - x0) * (y1 - y0) => Some(true),
            _ => None,
        }
    }

    /// The lower left and the upper right corner of what holds it.
    pub fn ends(&self) -> [[f64; 2]; 2] {
        [self.low, self.high]
    }

    /// Whether some of a rectangle may be in it.
    pub fn touches(&self, [low, high]: [[f64; 2]; 2]) -> bool {
        self.covers(low, high) != Some(false)
    }

    pub fn has(&self, p: [f64; 2]) -> bool {
        self.covers(p, p) == Some(true)
    }

    /// Whether these lines of the scene reach into it, or lie in it as a whole.
    pub fn takes_lines(&self, eye: &Eye, lines: impl Iterator<Item = [V3; 2]>, wholly: bool) -> bool {
        const PARTS: usize = 32;
        let mut some = false;
        for ends in lines {
            let Some([a, b]) = eye.line(ends) else {
                if wholly {
                    return false;
                }
                continue;
            };
            some = true;
            let end = |f: fn(f64, f64) -> f64| [0, 1].map(|i| f(a[i], b[i]));
            match self.covers(end(f64::min), end(f64::max)) {
                Some(whole) if whole == wholly => continue,
                Some(_) => return !wholly,
                None => {}
            }
            let on = |k: usize| [0, 1].map(|i| a[i] + (b[i] - a[i]) * k as f64 / PARTS as f64);
            if (0..=PARTS).any(|k| self.has(on(k)) != wholly) {
                return !wholly;
            }
        }
        some && wholly
    }

    /// Whether a part reaches into it, or lies in it as a whole. It goes by the shape itself, not by the box around it. `finest`
    /// is how small a detail counts, by the measure of the view.
    pub fn takes(&self, eye: &Eye, part: &Arc<Part>, wholly: bool, finest: f64) -> bool {
        let Some((low, high, behind)) = eye.around(part) else {
            return false;
        };
        if wholly && behind {
            return false;
        }
        if let Some(whole) = self.covers(low, high) {
            return whole;
        }
        // what decides: a spot of it in the region, or, when all of it has to be in there, a spot outside
        let decides = |low, high| match self.covers(low, high) {
            None => true,
            Some(whole) => whole != wholly,
        };
        // in the region only, unless it is about what lies outside of it
        let (low, high) = if wholly {
            (low, high)
        } else {
            (
                [0, 1].map(|i| low[i].max(self.low[i])),
                [0, 1].map(|i| high[i].min(self.high[i])),
            )
        };
        // no farther than the picture, where there is nothing to see
        let half = [0, 1].map(|i| ((high[i] - low[i]) / 2.0).min(20.0));
        let mut next = vec![([0, 1].map(|i| ((low[i] + high[i]) / 2.0).clamp(-20.0, 20.0)), half)];
        while let Some((at, half)) = next.pop() {
            if !decides([at[0] - half[0], at[1] - half[1]], [at[0] + half[0], at[1] + half[1]]) {
                continue;
            }
            let [from, way] = eye.ray(at);
            if eye
                .around_ray(at, half)
                .is_some_and(|wide| !part.is_near(from, way, wide))
            {
                continue;
            }
            let small = half[0].max(half[1]) <= finest;
            if self.has(at) != wholly && (small || part.hit(from, way, [0.0; 2]).is_some()) {
                return !wholly;
            }
            if small {
                continue;
            }
            // in four, or in two when it is long
            let cuts = [half[0] * 2.0 > half[1], half[1] * 2.0 > half[0]];
            let quarter = [0, 1].map(|i| if cuts[i] { half[i] / 2.0 } else { half[i] });
            let sides = |cut: bool| if cut { &[-1.0, 1.0][..] } else { &[0.0][..] };
            for x in sides(cuts[0]) {
                for y in sides(cuts[1]) {
                    next.push(([at[0] + x * quarter[0], at[1] + y * quarter[1]], quarter));
                }
            }
        }
        wholly
    }
}

/// A ray with a width, in meters: how wide it is where it starts, and how much wider it gets each meter.
struct Wide {
    from: V3,
    way: V3,
    wide: [f64; 2],
}

impl Wide {
    /// Whether something of a body may be in it. The body's middle stands at `at` in the space of `place`.
    fn is_near(&self, body: &Body, place: &Matrix, back: &Matrix, at: V3) -> bool {
        let ([wide, grows], from, way) = (self.wide, self.from, self.way);
        let (own, own_way) = (back.point(from), back.way(way));
        let long = dot(own_way, own_way).sqrt();
        let own_way = own_way.map(|x| x / long);
        // how much longer a length can be in the shape's own space, whichever way it lies there
        let much = stretch(&back.turn);
        let unit = f64::from(body.unit) / MM;
        let (low, high) = (body.low.map(f64::from), body.high.map(f64::from));
        // from where to where along the ray it lies, in meters
        let ends = (0..8).map(|k: usize| {
            let end = |i: usize| at[i] + if k >> i & 1 == 0 { low[i] } else { high[i] } * unit;
            let there = place.point(std::array::from_fn(end));
            dot(std::array::from_fn(|i| there[i] - from[i]), way)
        });
        let (first, last) = ends.fold((f64::MAX, 0f64), |(a, b), x| (a.min(x), b.max(x)));
        // the same in its own space, where the width of the ray can lie askew and is longer one way than another
        let (mut enter, mut leave) = (first.max(0.0) * long / unit, last * long / unit);
        let most = (wide + grows * last) * much / unit;
        let own: V3 = std::array::from_fn(|i| (own[i] - at[i]) / unit);
        for i in 0..3 {
            let step = if own_way[i].abs() < 1e-9 { 1e-9 } else { own_way[i] };
            let (a, b) = ((low[i] - most - own[i]) / step, (high[i] + most - own[i]) / step);
            (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
        }
        if enter > leave {
            return false;
        }
        let wide = wide + grows * enter * unit / long;
        body.is_near(&Beam {
            from: std::array::from_fn(|i| (own[i] + own_way[i] * enter) as f32),
            way: own_way.map(|x| x as f32),
            far: (leave - enter) as f32,
            wide: [wide * much / unit, grows * much / long].map(|x| x as f32),
        })
    }
}

impl Part {
    /// Whether something of it may be in a ray that is this wide where it starts, and gets wider by so much a meter.
    fn is_near(&self, from: V3, way: V3, wide: [f64; 2]) -> bool {
        let ray = Wide { from, way, wide };
        let thin = crate::ray::Wide {
            way: way.map(|x| x as f32),
            wide: wide.map(|x| x as f32),
        };
        self.shape.bodies.iter().any(|p| match &p.look {
            Look::Recipe(body, at) => ray.is_near(body, &self.place, &self.back, *at),
            Look::Levels(levels, inner) => {
                let place = inner.as_ref().map_or(self.place, |inner| self.place.of(inner));
                meet::is_near(levels, &place, from, &thin)
            }
        })
    }

    /// Where a ray meets it first, in meters.
    pub fn hit(self: &Arc<Part>, from: V3, way: V3, slack: [f64; 2]) -> Option<f64> {
        let near = self.near(from, way, slack);
        near.filter_map(|n| n.hit()).min_by(f64::total_cmp)
    }
}

impl Parts {
    /// All parts a ray meets, among those that `counts`, the nearest first, and how many meters away each is. `slack` is as for
    /// [`Parts::hit`].
    pub fn hits(&self, from: V3, way: V3, slack: [f64; 2], counts: impl Fn(&Part) -> bool) -> Vec<(f64, &Arc<Part>)> {
        let all = self.all.iter().filter(|p| counts(p));
        let mut hits: Vec<_> = all.filter_map(|p| Some((p.hit(from, way, slack)?, p))).collect();
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        hits
    }

    /// The parts whose box a ray comes through or passes within `slack`, the nearest first. It asks nothing of what is in the box.
    pub fn near(&self, from: V3, way: V3, slack: [f64; 2], counts: impl Fn(&Part) -> bool) -> Vec<&Arc<Part>> {
        let all = self.all.iter().filter(|p| counts(p));
        let first = |p| Part::near(p, from, way, slack).map(|n| n.enter).min_by(f64::total_cmp);
        let mut near: Vec<_> = all.filter_map(|p| Some((first(p)?, p))).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter().map(|(_, part)| part).collect()
    }
}

impl Part {
    /// The triangles, lines and dots of geometry around a ray, in the world. None of a shape, which has points and edges of its own.
    /// `slack` is as for [`Parts::hit`].
    pub fn facets(&self, from: V3, way: V3, slack: [f64; 2]) -> Vec<Facet> {
        let (from, way) = (self.back.point(from), self.back.way(way));
        let long = way.iter().map(|x| x * x).sum::<f64>().sqrt();
        let way = way.map(|x| x / long);
        let mut all = vec![];
        for levels in self
            .shape
            .bodies
            .iter()
            .filter(|_| self.shape.shape().is_none())
            .filter_map(Placed::levels)
        {
            facets(levels, &self.place, from, way, [slack[0] * long, slack[1]], &mut all);
        }
        all
    }
}
