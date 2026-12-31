// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves as places one after the other, and what lies between two of them.

use std::ops::Range;

use crate::Held;
use crate::vector::{Vector, less, long, plus, times};

/// All faces and curves of a geometry as lines. A closed face ends on the point it starts from.
pub struct Lines {
    /// The point of each step, one line after the other.
    pub point: Vec<usize>,
    pub place: Vec<Vector>,
    /// The first step of each line, and behind the last one the number of steps.
    pub start: Vec<usize>,
    /// How far along its line each step is.
    pub along: Vec<f64>,
    /// Which lines end where they start.
    pub round: Vec<bool>,
}

/// A place on a line: from one step to the other, this share of the way.
#[derive(Clone, Copy)]
pub struct Between {
    pub from: usize,
    pub to: usize,
    pub share: f64,
}

impl Held {
    pub fn lines(&self) -> Lines {
        let mut lines = Lines {
            point: vec![],
            place: vec![],
            start: vec![0],
            along: vec![],
            round: vec![],
        };
        for i in 0..self.faces() {
            let points = self.points(i);
            let again = points.first().filter(|_| self.closed[i]);
            let mut far = 0.0;
            let mut last: Option<Vector> = None;
            for p in points.iter().chain(again) {
                let place = self.place[*p];
                far += last.map_or(0.0, |last| long(less(place, last)));
                last = Some(place);
                lines.point.push(*p);
                lines.place.push(place);
                lines.along.push(far);
            }
            lines.start.push(lines.point.len());
            lines.round.push(self.closed[i] || self.meets(i));
        }
        lines
    }
}

impl Lines {
    pub fn many(&self) -> usize {
        self.round.len()
    }

    /// The steps of a line.
    pub fn steps(&self, line: usize) -> Range<usize> {
        self.start[line]..self.start[line + 1]
    }

    pub fn length(&self, line: usize) -> f64 {
        self.steps(line).last().map_or(0.0, |last| self.along[last])
    }

    /// The place this far along a line that has steps.
    pub fn at(&self, line: usize, far: f64) -> Between {
        let steps = self.steps(line);
        let before = self.along[steps.clone()].partition_point(|s| *s <= far);
        let last = steps.end - 1;
        let from = (steps.start + before.max(1) - 1).min(last.max(steps.start + 1) - 1);
        let to = (from + 1).min(last);
        let span = self.along[to] - self.along[from];
        let share = if span > 0.0 {
            (far - self.along[from]) / span
        } else {
            0.0
        };
        Between {
            from,
            to,
            share: share.clamp(0.0, 1.0),
        }
    }

    /// Which way a line runs at each of its steps: from the step before to the one behind, not made as long as 1.
    pub fn ways(&self, line: usize) -> Vec<Vector> {
        let steps = self.steps(line);
        let way = |i: usize| {
            let (from, to) = (i.max(steps.start + 1) - 1, (i + 1).min(steps.end - 1));
            less(self.place[to], self.place[from])
        };
        steps.clone().map(way).collect()
    }
}

impl Between {
    /// What lies there of the numbers that each step has.
    pub fn mix(self, all: &[Vector]) -> Vector {
        plus(times(all[self.from], 1.0 - self.share), all[self.to], self.share)
    }

    /// The step that is nearer.
    pub fn near(self) -> usize {
        if self.share < 0.5 { self.from } else { self.to }
    }
}
