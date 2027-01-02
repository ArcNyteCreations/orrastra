// SPDX-License-Identifier: GPL-3.0-or-later
//! An outline drawn on a plane, point by point or in one go with the button held down. In meters from where it began.

use orrastra_field::outline::{self, LinePoint};
use orrastra_scene::Value;

type P2 = [f64; 2];

#[derive(Clone, Debug, Default)]
pub(crate) struct Drawing {
    points: Vec<LinePoint>,
    /// Where the pointer is: the next point, if a click comes.
    now: P2,
    closed: bool,
    /// The next side is a part of a circle.
    pub arc: bool,
    /// The outline is all that lies on the left of a line, as far as this. Below 0: on its right.
    pub side: Option<f64>,
    /// It is a line with two ends, not the way around something. On its first point again it goes round.
    pub open: bool,
    /// It is done with so many points.
    pub many: Option<usize>,
}

fn flat(p: &LinePoint) -> P2 {
    [p[0], p[1]]
}

fn has_surface(points: &[LinePoint]) -> bool {
    points.len() > 1 && outline::area(points).abs() > 1e-12
}

fn far(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Drawing {
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn last(&self) -> Option<P2> {
        self.points.last().map(flat)
    }

    /// How far a place is from the line that is drawn.
    pub fn far_from(&self, at: P2) -> f64 {
        let mut near = f64::INFINITY;
        for i in 0..self.points.len().saturating_sub(1) {
            let (ends, bend) = outline::side(&self.points, i);
            let parts = if bend == 0.0 { 1 } else { 64 };
            let all: Vec<P2> = (0..=parts)
                .map(|k| outline::along(ends, bend, f64::from(k) / f64::from(parts))[0])
                .collect();
            for two in all.windows(2) {
                let [a, b] = [two[0], two[1]];
                let (to, off) = ([b[0] - a[0], b[1] - a[1]], [at[0] - a[0], at[1] - a[1]]);
                let long = (to[0] * to[0] + to[1] * to[1]).max(1e-300);
                let on = ((to[0] * off[0] + to[1] * off[1]) / long).clamp(0.0, 1.0);
                near = near.min(far(at, [a[0] + on * to[0], a[1] + on * to[1]]));
            }
        }
        if near.is_finite() { near } else { 0.0 }
    }

    /// How much the next side bends on its way there: it goes on smoothly from the one before. The first is a quarter of a circle.
    fn bend(&self, to: P2) -> f64 {
        let (Some(last), true) = (self.last(), self.arc) else {
            return 0.0;
        };
        let many = self.points.len();
        if many < 2 {
            return std::f64::consts::FRAC_PI_8.tan();
        }
        let (ends, bend) = outline::side(&self.points, many - 2);
        let [_, way] = outline::along(ends, bend, 1.0);
        let goes = [to[0] - last[0], to[1] - last[1]];
        let turns = (way[0] * goes[1] - way[1] * goes[0]).atan2(way[0] * goes[0] + way[1] * goes[1]);
        let most = 0.95 * std::f64::consts::PI; // straight back would be a circle without an end
        let bend = (0.5 * turns.clamp(-most, most)).tan();
        if bend.abs() < 1e-6 { 0.0 } else { bend }
    }

    /// Ends the last side there.
    fn ends(&mut self, to: P2) {
        let bend = self.bend(to);
        if let Some(last) = self.points.last_mut() {
            last[2] = bend;
        }
    }

    /// The pointer went on. `every`: it leaves a point behind whenever it has gone so far.
    pub fn goes(&mut self, to: P2, every: Option<f64>) {
        self.now = to;
        if self.closed {
            return;
        }
        if every.is_some_and(|step| self.last().is_none_or(|last| far(last, to) >= step)) {
            self.points.push([to[0], to[1], 0.0]);
        }
    }

    /// A click. On the first point, or twice on the last, it closes the outline. True when it is closed.
    pub fn click(&mut self, near: f64) -> bool {
        if self.closed {
            return true; // Enter did
        }
        let on = |p: Option<&LinePoint>| p.is_some_and(|p| far(flat(p), self.now) <= near);
        let least = if self.points.iter().any(|p| p[2] != 0.0) || self.arc {
            1
        } else {
            2
        };
        if on(self.points.last()) {
            return self.close();
        }
        if self.points.len() > least && on(self.points.first()) {
            if self.open {
                let first = flat(&self.points[0]);
                self.ends(first);
                self.points.push([first[0], first[1], 0.0]);
            }
            return self.close();
        }
        self.ends(self.now);
        self.points.push([self.now[0], self.now[1], 0.0]);
        self.many == Some(self.points.len()) && self.close()
    }

    /// False when there is too little to close.
    pub fn close(&mut self) -> bool {
        if self.side.is_some() {
            self.points.push([self.now[0], self.now[1], 0.0]);
            self.closed = far(flat(&self.points[0]), self.now) > 0.0;
            return self.closed;
        }
        if self.open {
            self.closed = self.points.len() > 1;
            return self.closed;
        }
        if let Some(first) = self.points.first().map(flat) {
            self.ends(first);
        }
        self.closed = has_surface(&self.points);
        self.closed
    }

    /// One in one go: only the points that say how it goes, no more than `off` beside it.
    pub fn close_free(&mut self, off: f64) -> bool {
        // from the point farthest away on: the first one is as good as any other
        let line: Vec<P2> = self.points.iter().map(flat).collect();
        let first = line.first().copied().unwrap_or_default();
        let most = (0..line.len()).max_by(|a, b| {
            let [a, b] = [a, b].map(|i| far(line[*i], first));
            a.total_cmp(&b)
        });
        let Some(half) = most.filter(|_| line.len() > 2) else {
            return false;
        };
        let mut all = line;
        all.push(first);
        let mut kept = vec![];
        for part in [&all[..=half], &all[half..]] {
            thin(part, off, &mut kept);
        }
        self.points = kept.into_iter().map(|[x, y]| [x, y, 0.0]).collect();
        self.close()
    }

    /// Takes the last point back. False when there is none.
    pub fn back(&mut self) -> bool {
        self.closed = false;
        let gone = self.points.pop().is_some();
        if let Some(last) = self.points.last_mut() {
            last[2] = 0.0; // its side is open again
        }
        gone
    }

    /// As it would be if it were closed now.
    pub fn points(&self, free: bool) -> Vec<LinePoint> {
        if let (Some(goes), Some(a)) = (self.side, self.points.first().map(flat)) {
            let b = if self.closed { flat(&self.points[1]) } else { self.now };
            let long = far(a, b);
            if long <= 0.0 {
                return vec![];
            }
            let [x, y] = [(b[0] - a[0]) / long, (b[1] - a[1]) / long];
            let most = goes.abs();
            let at = |on: f64, off: f64| [a[0] + on * x - off * y, a[1] + on * y + off * x, 0.0];
            return vec![at(-most, 0.0), at(most, 0.0), at(most, goes), at(-most, goes)];
        }
        let mut all = self.points.clone();
        if !self.closed && !free && !all.iter().any(|p| flat(p) == self.now) {
            if let Some(last) = all.last_mut() {
                last[2] = self.bend(self.now);
            }
            all.push([self.now[0], self.now[1], 0.0]);
        }
        all
    }

    /// The same as a command takes it. Each point has a name, which its side is called by from now on. None while there is no
    /// surface in it, or no way from end to end of a line.
    pub fn value(&self, free: bool) -> Option<Value> {
        let all = self.points(free);
        let goes = |all: &[LinePoint]| all.windows(2).any(|two| far(flat(&two[0]), flat(&two[1])) > 1e-9);
        if if self.open { !goes(&all) } else { !has_surface(&all) } {
            return None;
        }
        let neat = |x: f64| Value::from((x * 1e7).round() / 1e7);
        let one = |(i, [x, y, bend]): (usize, LinePoint)| {
            let mut point = vec![neat(x), neat(y), format!("p{i}").as_str().into()];
            point.extend((bend != 0.0).then(|| Value::from(bend)));
            Value::List(point.into())
        };
        let all: Vec<Value> = all.into_iter().enumerate().map(one).collect();
        Some(Value::List(all.into()).write_short().as_str().into())
    }
}

/// An outline whose sides are so far out, or in below 0. None when nothing is left of it. Only to look at: where it would cross
/// itself it does.
pub(crate) fn beside(points: &[P2], by: f64) -> Option<Vec<P2>> {
    let turns = area(points).signum();
    let way = |a: P2, b: P2| {
        let long = far(a, b).max(1e-12);
        [(b[1] - a[1]) / long * turns, (a[0] - b[0]) / long * turns] // out of it
    };
    let many = points.len();
    let moved = |i: usize| {
        let p = points[i];
        let (a, b) = (way(points[(i + many - 1) % many], p), way(p, points[(i + 1) % many]));
        // a very sharp corner goes no farther than four times as much
        let share = by / (1.0 + a[0] * b[0] + a[1] * b[1]).max(0.125);
        [p[0] + share * (a[0] + b[0]), p[1] + share * (a[1] + b[1])]
    };
    let all: Vec<P2> = (0..many).map(moved).collect();
    // turned inside out, every side points the other way
    let same = (0..many).any(|i| {
        let k = (i + 1) % many;
        let (a, b) = (way(points[i], points[k]), way(all[i], all[k]));
        a[0] * b[0] + a[1] * b[1] > 0.0
    });
    (same && area(&all) * turns > 0.0).then_some(all)
}

/// Twice what it covers.
fn area(points: &[P2]) -> f64 {
    let next = points.iter().cycle().skip(1);
    points.iter().zip(next).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum()
}

/// The points of a line that it can't do without, but for the last one.
fn thin(line: &[P2], off: f64, kept: &mut Vec<P2>) {
    let (Some(a), Some(b)) = (line.first(), line.last()) else {
        return;
    };
    let long = far(*a, *b);
    let beside = |p: &P2| match long > 0.0 {
        true => ((p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])).abs() / long,
        false => far(*p, *a),
    };
    let most = (1..line.len().saturating_sub(1)).max_by(|i, k| beside(&line[*i]).total_cmp(&beside(&line[*k])));
    match most.filter(|i| beside(&line[*i]) > off) {
        Some(i) => {
            thin(&line[..=i], off, kept);
            thin(&line[i..], off, kept);
        }
        None => kept.push(*a),
    }
}
