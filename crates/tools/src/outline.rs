// SPDX-License-Identifier: GPL-3.0-or-later
//! An outline drawn on a plane, point by point or in one go with the button held down. In meters from where it began.

use orrastra_scene::Value;

type P2 = [f64; 2];

#[derive(Clone, Debug, Default)]
pub(crate) struct Drawing {
    points: Vec<P2>,
    /// Where the pointer is: the next point, if a click comes.
    now: P2,
    closed: bool,
    /// The outline is all that lies on the left of a line, as far as this. Below 0: on its right.
    pub side: Option<f64>,
}

fn far(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Drawing {
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn last(&self) -> Option<P2> {
        self.points.last().copied()
    }

    /// The pointer went on. `every`: it leaves a point behind whenever it has gone so far.
    pub fn goes(&mut self, to: P2, every: Option<f64>) {
        self.now = to;
        if self.closed {
            return;
        }
        if every.is_some_and(|step| self.last().is_none_or(|last| far(last, to) >= step)) {
            self.points.push(to);
        }
    }

    /// A click. On the first point, or twice on the last, it closes the outline. True when it is closed.
    pub fn click(&mut self, near: f64) -> bool {
        let on = |p: Option<&P2>| p.is_some_and(|p| far(*p, self.now) <= near);
        if on(self.points.last()) || self.points.len() > 2 && on(self.points.first()) {
            return self.close();
        }
        self.points.push(self.now);
        false
    }

    /// False when there is too little to close.
    pub fn close(&mut self) -> bool {
        if self.side.is_some() {
            self.points.push(self.now);
            self.closed = far(self.points[0], self.now) > 0.0;
            return self.closed;
        }
        self.closed = area(&self.points).abs() > 0.0;
        self.closed
    }

    /// One in one go: only the points that say how it goes, no more than `off` beside it.
    pub fn close_free(&mut self, off: f64) -> bool {
        // from the point farthest away on: the first one is as good as any other
        let first = self.points.first().copied().unwrap_or_default();
        let most = (0..self.points.len()).max_by(|a, b| {
            let [a, b] = [a, b].map(|i| far(self.points[*i], first));
            a.total_cmp(&b)
        });
        let Some(half) = most.filter(|_| self.points.len() > 2) else {
            return false;
        };
        let mut all = self.points.clone();
        all.push(first);
        let mut kept = vec![];
        for part in [&all[..=half], &all[half..]] {
            thin(part, off, &mut kept);
        }
        self.points = kept;
        self.close()
    }

    /// Takes the last point back. False when there is none.
    pub fn back(&mut self) -> bool {
        self.closed = false;
        self.points.pop().is_some()
    }

    /// As it would be if it were closed now.
    pub fn points(&self, free: bool) -> Vec<P2> {
        if let (Some(goes), Some(a)) = (self.side, self.points.first()) {
            let b = if self.closed { self.points[1] } else { self.now };
            let long = far(*a, b);
            if long <= 0.0 {
                return vec![];
            }
            let [x, y] = [(b[0] - a[0]) / long, (b[1] - a[1]) / long];
            let most = goes.abs();
            let at = |on: f64, off: f64| [a[0] + on * x - off * y, a[1] + on * y + off * x];
            return vec![at(-most, 0.0), at(most, 0.0), at(most, goes), at(-most, goes)];
        }
        let mut all = self.points.clone();
        if !self.closed && !free && !all.contains(&self.now) {
            all.push(self.now);
        }
        all
    }

    /// The same as a command takes it. Each point has a name, which its side is called by from now on. None while there is no
    /// surface in it.
    pub fn value(&self, free: bool) -> Option<Value> {
        let all = self.points(free);
        if area(&all).abs() <= 1e-12 {
            return None;
        }
        let neat = |x: f64| Value::from((x * 1e7).round() / 1e7);
        let one = |(i, [x, y]): (usize, P2)| Value::List([neat(x), neat(y), format!("p{i}").as_str().into()].into());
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
