// SPDX-License-Identifier: GPL-3.0-or-later
//! What a hand does to a curve.

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::dot;
use orrastra_field::nurbs::end_knots;
use orrastra_scene::{Value, neat, unit};

use super::fit::{Sample, fit, nearest};
use super::{CURVE_KINDS, ControlPoint, HANDLE_KINDS, MOST_POINTS, On, P3, Spline, add, between, far, mix};
use crate::shapes::list;

/// The side of a point that a handle is on: toward the point before or after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleSide {
    Left,
    Right,
}

impl Spline {
    /// A curve through places, with handles that follow them.
    pub fn through(places: &[P3]) -> Spline {
        let mut made = Spline {
            points: places.iter().map(|p| ControlPoint::new(*p)).collect(),
            closed: false,
            kind: "bezier".into(),
            order: 4,
            knots: "endpoint".into(),
            knot_vector: String::new(),
            taper: 1.0,
            twist: 0.0,
            profile: "circle".into(),
            shape: String::new(),
        };
        made.settle();
        made
    }

    /// Puts a point in before another one, or at the end.
    pub fn add(&mut self, point: ControlPoint, before: Option<usize>) -> Result<()> {
        ensure!(
            self.points.len() < MOST_POINTS,
            "A curve holds at most {MOST_POINTS} points"
        );
        self.plain_knots();
        let at = before.unwrap_or(self.points.len()).min(self.points.len());
        self.points.insert(at, point);
        self.settle();
        Ok(())
    }

    /// Goes on past an end to a new place, as thick and as tilted as it is there. Which point that is.
    pub fn extend(&mut self, at: P3, from_start: bool) -> Result<usize> {
        let end = if from_start {
            self.points.first()
        } else {
            self.points.last()
        };
        let mut point = ControlPoint::new(at);
        if let Some(end) = end {
            (point.radius, point.tilt) = (end.radius, end.tilt);
        }
        // one point alone has no start
        let first = from_start && self.points.len() > 1;
        self.add(point, first.then_some(0))?;
        Ok(if first { 0 } else { self.points.len() - 1 })
    }

    /// Moves points with their handles.
    pub fn change(&mut self, which: &[usize], to: impl Fn(P3) -> P3) -> Result<()> {
        self.check(which)?;
        for i in which {
            let p = &mut self.points[*i];
            (p.at, p.left, p.right) = (to(p.at), to(p.left), to(p.right));
        }
        self.settle();
        Ok(())
    }

    /// Puts a handle somewhere. One that followed its neighbors becomes the point's own, and of an aligned one the other side turns along.
    pub fn move_handle(&mut self, point: usize, side: HandleSide, to: P3) -> Result<()> {
        self.check(&[point])?;
        let p = &mut self.points[point];
        p.freeze();
        let (mine, other) = match side {
            HandleSide::Left => (&mut p.left, &mut p.right),
            HandleSide::Right => (&mut p.right, &mut p.left),
        };
        *mine = to;
        if p.handle == "aligned"
            && let Some(way) = unit(add(to, p.at, -1.0))
        {
            *other = add(p.at, way, -far(p.at, *other));
        }
        self.settle();
        Ok(())
    }

    pub fn set_handle(&mut self, which: &[usize], handle: &str) -> Result<()> {
        ensure!(
            HANDLE_KINDS.contains(&handle),
            "The handles are one of {}",
            HANDLE_KINDS.join(", ")
        );
        self.check(which)?;
        for i in which {
            let p = &mut self.points[*i];
            p.handle = handle.into();
            if handle == "aligned" {
                // both on one line, each as long as it was
                let way = add(p.right, p.left, -1.0);
                if let Some(way) = unit(way) {
                    let longs = [far(p.at, p.left), far(p.at, p.right)];
                    (p.left, p.right) = (add(p.at, way, -longs[0]), add(p.at, way, longs[1]));
                }
            }
        }
        self.settle();
        Ok(())
    }

    /// Puts a point on the curve without changing it: in the stretch after this point, at a share of it. Which point it is.
    pub fn insert(&mut self, after: usize, t: f64) -> Result<usize> {
        self.check(&[after])?;
        ensure!(after < self.stretches(), "The curve ends at point {after}");
        ensure!(
            self.points.len() < MOST_POINTS,
            "A curve holds at most {MOST_POINTS} points"
        );
        let t = t.clamp(1e-6, 1.0 - 1e-6);
        if self.kind == "nurbs" {
            ensure!(
                !self.goes_round(),
                "A closed NURBS curve can't take a point without changing. Open it first, then close it again"
            );
            let mut nurbs = self.nurbs()?;
            let (a, b) = (nurbs.pulls_at(after), nurbs.pulls_at(after + 1));
            nurbs.insert(a + (b - a) * t);
            self.set_nurbs(&nurbs);
            return Ok(after + 1);
        }
        let next = (after + 1) % self.points.len();
        let straight = self.kind == "poly";
        let (a, b) = (self.points[after].clone(), self.points[next].clone());
        let (at, radius, tilt) = between(&a, &b, straight, t);
        let mut new = ControlPoint {
            radius,
            tilt,
            ..ControlPoint::new(at)
        };
        if straight {
            new.handle = "vector".into();
        } else {
            let (one, two, three) = (mix(a.at, a.right, t), mix(a.right, b.left, t), mix(b.left, b.at, t));
            (new.left, new.right, new.handle) = (mix(one, two, t), mix(two, three, t), "aligned".into());
            self.points[after].freeze();
            self.points[next].freeze();
            (self.points[after].right, self.points[next].left) = (one, three);
        }
        self.points.insert(after + 1, new);
        self.settle();
        Ok(after + 1)
    }

    /// Cuts the stretches between neighbors among these points in half. With one point, the one after it.
    pub fn subdivide(&mut self, which: &[usize]) -> Result<()> {
        self.check(which)?;
        let many = self.points.len();
        let has = |i: usize| which.contains(&i);
        let cut: Vec<usize> = (0..self.stretches())
            .filter(|i| has(*i) && (has((i + 1) % many) || which.len() == 1))
            .collect();
        ensure!(
            !cut.is_empty(),
            "Pick two points beside each other. A new one comes between them"
        );
        if self.kind == "nurbs" && !self.goes_round() {
            // all of them by where the points pull now, which each new one changes
            let mut nurbs = self.nurbs()?;
            let at = |i: &usize| 0.5 * (nurbs.pulls_at(*i) + nurbs.pulls_at(*i + 1));
            let at: Vec<f64> = cut.iter().map(at).collect();
            at.into_iter().for_each(|t| nurbs.insert(t));
            self.set_nurbs(&nurbs);
            return Ok(());
        }
        for i in cut.into_iter().rev() {
            self.insert(i, 0.5)?;
        }
        Ok(())
    }

    /// Takes points away. The curve goes straight on to the next ones, as their handles say.
    pub fn remove(&mut self, which: &[usize]) -> Result<()> {
        self.check(which)?;
        self.plain_knots();
        let mut i = 0;
        self.points.retain(|_| {
            i += 1;
            !which.contains(&(i - 1))
        });
        self.settle();
        Ok(())
    }

    /// The handles of the points beside a point when it is gone, for a curve that stays as near as it can to where it was, and how far
    /// from that it is.
    fn without(&self, i: usize) -> Option<(P3, P3, f64)> {
        let many = self.points.len();
        if many < 3 || self.kind != "bezier" || !self.goes_round() && (i == 0 || i + 1 == many) {
            return None;
        }
        let (a, p, b) = (
            &self.points[(i + many - 1) % many],
            &self.points[i],
            &self.points[(i + 1) % many],
        );
        const FINE: usize = 24;
        let half = |a, b, from: usize| (from..=FINE).map(move |k| between(a, b, false, k as f64 / FINE as f64).0);
        let line: Vec<P3> = half(a, p, 0).chain(half(p, b, 1)).collect();
        let way = |from: P3, to: P3, then: P3| unit(add(to, from, -1.0)).or_else(|| unit(add(then, from, -1.0)));
        let from = way(a.at, a.right, line[1])?;
        let to = way(b.at, b.left, line[line.len() - 2])?;
        // where a point was put in, its handles say at which share of the curve
        let (before, after) = (far(p.left, p.at), far(p.at, p.right));
        let share = if before + after > 0.0 {
            before / (before + after)
        } else {
            0.5
        };
        let on = |k: usize| k as f64 / FINE as f64;
        let at = (0..=FINE).map(|k| share * on(k));
        let at = at.chain((1..=FINE).map(|k| share + (1.0 - share) * on(k))).collect();
        let (cubic, worst, _) = nearest(&line, Some(at), from, to);
        Some((cubic[1], cubic[2], worst))
    }

    /// Takes points out and keeps the curve as it is, as well as it can.
    pub fn dissolve(&mut self, which: &[usize]) -> Result<()> {
        self.check(which)?;
        let mut which = which.to_vec();
        which.sort_unstable();
        which.dedup();
        for i in which.into_iter().rev() {
            self.dissolve_one(i)?;
        }
        Ok(())
    }

    fn dissolve_one(&mut self, i: usize) -> Result<()> {
        if let Some((right, left, _)) = self.without(i) {
            let many = self.points.len();
            let (a, b) = ((i + many - 1) % many, (i + 1) % many);
            self.points[a].freeze();
            self.points[b].freeze();
            (self.points[a].right, self.points[b].left) = (right, left);
        }
        self.remove(&[i])
    }

    /// Takes out every point that the curve hardly needs: without it, it stays this near to where it was. How many went.
    pub fn simplify(&mut self, off: f64) -> Result<usize> {
        ensure!(
            self.kind == "bezier",
            "Only a curve with handles can be simplified. Make it one first"
        );
        let many = self.points.len();
        // how far each stretch has come from where it was: small steps add up
        let mut gone = vec![0.0; self.stretches()];
        // how far it would be without each point, and by how much more that is
        let worth = |of: &Spline, gone: &[f64], i: usize| -> Option<[f64; 2]> {
            let count = of.points.len();
            let p = &of.points[i];
            let (a, b) = (&of.points[(i + count - 1) % count], &of.points[(i + 1) % count]);
            let on = far(a.at, p.at) / (far(a.at, p.at) + far(p.at, b.at)).max(1e-300);
            let on = on * on * (3.0 - 2.0 * on);
            let thick = (a.radius + (b.radius - a.radius) * on - p.radius).abs() <= 0.02 * p.radius.max(a.radius);
            let tilted = (a.tilt + (b.tilt - a.tilt) * on - p.tilt).abs() <= 1.0;
            let worst = of.without(i).filter(|_| thick && tilted)?.2;
            let all = gone[(i + count - 1) % count].max(gone[i]) + worst;
            (all <= off).then_some([all, worst])
        };
        let mut all: Vec<Option<[f64; 2]>> = (0..many).map(|i| worth(self, &gone, i)).collect();
        loop {
            let each = all.iter().enumerate().filter_map(|(i, w)| Some((i, (*w)?)));
            let Some((i, [now, _])) = each.min_by(|a, b| a.1[1].total_cmp(&b.1[1])) else {
                break;
            };
            self.dissolve_one(i)?;
            let before = (i + gone.len() - 1) % gone.len();
            gone[before] = now;
            gone.remove(i);
            all.remove(i);
            let count = self.points.len();
            for k in [(i + count - 1) % count, i % count] {
                all[k] = worth(self, &gone, k);
            }
        }
        Ok(many - self.points.len())
    }

    /// Goes the other way. The thickness, and the outline that is carried along, stay where they were.
    pub fn reverse(&mut self) -> Result<()> {
        let round = self.is_round_wire();
        let carried = match round {
            true => vec![0.0; self.points.len()],
            false => self.carried_back()?,
        };
        if self.kind == "nurbs" && self.knots == "custom" && !self.goes_round() {
            let knots = self.nurbs()?.knots;
            let both = knots[0] + knots[knots.len() - 1];
            let turned: Vec<f64> = knots.iter().rev().map(|k| both - k).collect();
            self.set_knots(&turned);
        }
        if self.taper != 1.0 && !(0.1..=10.0).contains(&self.taper) {
            self.bake()?; // the other way round its number would be too large
        }
        for (p, carried) in self.points.iter_mut().zip(carried) {
            std::mem::swap(&mut p.left, &mut p.right);
            p.radius *= self.taper;
            if !round {
                p.tilt = carried - p.tilt - self.twist;
            }
        }
        self.points.reverse();
        if self.goes_round() {
            self.points.rotate_right(1); // it still begins where it did
        }
        self.taper = 1.0 / self.taper;
        if self.profile == "custom" {
            // seen from behind, left is right
            let mirrored = |p: &Value| p.numbers::<2>().map(|[u, v]| Value::from([u, -v]));
            let points: Option<Vec<Value>> = list(&self.shape)?.iter().rev().map(mirrored).collect();
            let points = points.context("An outline is a list of points [x, y]")?;
            self.shape = Value::List(points.into()).write_short();
        }
        self.settle();
        Ok(())
    }

    fn is_round_wire(&self) -> bool {
        !["rect", "custom"].contains(&&*self.profile)
    }

    /// Writes how it gets thinner and turns along the way into its points.
    fn bake(&mut self) -> Result<()> {
        if self.taper == 1.0 && self.twist == 0.0 {
            return Ok(());
        }
        let shares = match self.kind == "nurbs" {
            true => (0..self.points.len())
                .map(|i| i as f64 / (self.points.len() - 1).max(1) as f64)
                .collect(),
            false => self.shares()?,
        };
        for (p, on) in self.points.iter_mut().zip(shares) {
            p.radius *= 1.0 + (self.taper - 1.0) * on;
            p.tilt += self.twist * on;
        }
        (self.taper, self.twist) = (1.0, 0.0);
        Ok(())
    }

    /// Cuts it in two at a point, and gives the second part. A closed one is opened there and stays whole.
    pub fn split(&mut self, at: usize) -> Result<Option<Spline>> {
        self.check(&[at])?;
        if self.goes_round() {
            self.open(at)?;
            return Ok(None);
        }
        ensure!(
            at > 0 && at + 1 < self.points.len(),
            "Point {at} is an end already. Pick one between the ends"
        );
        let mut rest = self.clone();
        if self.kind == "nurbs" {
            let nurbs = self.nurbs()?;
            let t = nurbs.pulls_at(at);
            let [from, to] = [nurbs.ends[0], nurbs.ends[nurbs.ends.len() - 1]];
            ensure!(t > from && t < to, "The curve begins or ends at point {at}");
            self.set_nurbs(&nurbs.part(from, t));
            rest.set_nurbs(&nurbs.part(t, to));
        } else {
            self.points[at].freeze();
            rest.points = self.points.split_off(at);
            self.points.push(rest.points[0].clone());
            self.settle();
            rest.settle();
        }
        let (mine, other) = (self.length()?, rest.length()?);
        let on = mine / (mine + other).max(1e-300);
        let size = 1.0 + (self.taper - 1.0) * on;
        let mut turned = self.twist * on;
        if !self.is_round_wire() {
            turned += self.carried(&self.line(32)?, 32);
        }
        for p in &mut rest.points {
            p.radius *= size;
            p.tilt += turned;
        }
        (self.taper, rest.taper) = (size, self.taper / size);
        (rest.twist, self.twist) = (self.twist * (1.0 - on), self.twist * on);
        Ok(Some(rest))
    }

    /// Takes away the stretch after a point. What is behind it is a curve of its own, unless the curve was closed.
    pub fn split_after(&mut self, at: usize) -> Result<Option<Spline>> {
        self.check(&[at])?;
        ensure!(at < self.stretches(), "The curve ends at point {at}");
        ensure!(
            self.kind != "nurbs",
            "A stretch of a NURBS curve hangs on several points. Make it a curve with handles first"
        );
        if self.goes_round() {
            self.open((at + 1) % self.points.len())?;
            self.points.pop();
            self.settle();
            return Ok(None);
        }
        ensure!(
            at > 0 && at + 2 < self.points.len(),
            "Only one point would be left on one side. Delete it instead"
        );
        self.bake()?;
        let mut rest = self.clone();
        self.points[at].freeze();
        rest.points = self.points.split_off(at + 1);
        rest.points[0].freeze();
        if !self.is_round_wire() {
            let mut upto = self.clone();
            upto.points.push(rest.points[0].clone());
            let turned = upto.carried(&upto.line(32)?, 32);
            rest.points.iter_mut().for_each(|p| p.tilt += turned);
        }
        self.settle();
        rest.settle();
        Ok(Some(rest))
    }

    /// Opens a closed curve at a point, which becomes both of its ends. A NURBS curve has no points on it, and opens where it begins.
    fn open(&mut self, at: usize) -> Result<()> {
        self.bake()?;
        if self.kind == "nurbs" {
            let nurbs = self.nurbs()?;
            let [from, to] = [nurbs.ends[0], nurbs.ends[nurbs.ends.len() - 1]];
            self.set_nurbs(&nurbs.part(from, to));
            return Ok(());
        }
        if at > 0 && !self.is_round_wire() {
            let fine = if self.kind == "poly" { 1 } else { 32 };
            let turned = self.carried(&self.line(fine)?[..=at * fine], fine);
            self.points.iter_mut().for_each(|p| p.tilt += turned);
        }
        self.points[at].freeze();
        self.points.rotate_left(at);
        self.points.push(self.points[0].clone());
        self.closed = false;
        self.settle();
        Ok(())
    }

    /// Closes it, or opens it again. Ends that lie in one place become one point.
    pub fn toggle_closed(&mut self) -> Result<()> {
        let last = self.points.len().saturating_sub(1);
        if !self.closed && last > 2 && self.kind != "nurbs" && self.meets(self.points[0].at, self.points[last].at) {
            let end = self.points.pop().expect("there are some");
            self.points[0].freeze();
            self.points[0].left = end.left;
            self.points[0].handle = met(&self.points[0]);
        }
        self.closed = !self.closed;
        self.settle();
        Ok(())
    }

    fn meets(&self, a: P3, b: P3) -> bool {
        let size = self
            .points
            .iter()
            .fold(0.0, |s: f64, p| s.max(far(self.points[0].at, p.at)));
        far(a, b) <= 1e-6 * size
    }

    /// Goes on along another curve, from one end of this one to one end of that. Ends that lie in one place become one point. What this
    /// curve says beside its points stays, so the other one has to be in its space and its size.
    pub fn join(&mut self, from_start: bool, mut other: Spline, to_start: bool) -> Result<()> {
        ensure!(
            !self.goes_round() && !other.goes_round(),
            "A closed curve has no end to join. Open it first"
        );
        ensure!(
            self.points.len() + other.points.len() <= MOST_POINTS,
            "A curve holds at most {MOST_POINTS} points"
        );
        self.bake()?;
        other.bake()?;
        if self.kind != other.kind || self.kind == "nurbs" {
            self.set_kind("bezier")?;
            other.set_kind("bezier")?;
        }
        other.profile = self.profile.clone();
        other.shape = self.shape.clone();
        // the other one goes on from here, or up to here
        if from_start == to_start {
            other.reverse()?;
        }
        let mine = std::mem::take(&mut self.points);
        let (mut first, mut then) = match from_start {
            true => (other.points, mine),
            false => (mine, other.points),
        };
        if first.is_empty() || then.is_empty() {
            bail!("There is nothing to join");
        }
        self.points = first.clone();
        self.points.extend(then.iter().cloned());
        let last = first.len() - 1;
        if self.meets(first[last].at, then[0].at) {
            let next = then.remove(0);
            first[last].freeze();
            first[last].right = next.right;
            first[last].handle = met(&first[last]);
            if let Some(after) = then.first_mut() {
                after.freeze(); // it followed a point that was an end
            }
        }
        self.points = first;
        let joint = self.points.len();
        self.points.extend(then);
        self.closed = false;
        self.settle();
        if !self.is_round_wire() && joint < self.points.len() {
            let mut upto = self.clone();
            upto.points.truncate(joint + 1);
            let turned = upto.carried(&upto.line(32)?, 32);
            self.points[joint..].iter_mut().for_each(|p| p.tilt -= turned);
        }
        Ok(())
    }

    /// Makes it a curve of another kind, and keeps its form as near as that kind can. False when it can't: then it goes another way now.
    pub fn set_kind(&mut self, kind: &str) -> Result<bool> {
        ensure!(
            CURVE_KINDS.contains(&kind),
            "A curve is one of {}",
            CURVE_KINDS.join(", ")
        );
        if self.kind == kind || self.points.len() < 2 {
            self.kind = kind.into();
            return Ok(true);
        }
        let was = self.kind.clone();
        let stays = match (&*was, kind) {
            ("poly", "bezier") => {
                self.points.iter_mut().for_each(|p| p.handle = "vector".into());
                true
            }
            ("poly", _) => {
                (self.order, self.knots) = (2, "endpoint".into());
                self.knot_vector.clear();
                true
            }
            ("nurbs", "bezier") => {
                let round = self.goes_round();
                let line = self.along(48)?;
                let size = line.iter().fold(0.0, |s: f64, p| s.max(far(line[0].0, p.0)));
                let sample = |on: &On| Sample {
                    at: on.0,
                    radius: on.1,
                    tilt: on.2,
                };
                let samples: Vec<Sample> = line.iter().map(sample).collect();
                self.points = fit(&samples, 1e-4 * size, 20.0, round);
                true
            }
            ("nurbs", _) => self.nurbs()?.is_straight,
            (_, "nurbs") => {
                self.as_nurbs();
                !self.goes_round()
            }
            _ => self.points.iter().all(|p| p.handle == "vector"),
        };
        self.kind = kind.into();
        self.settle();
        Ok(stays)
    }

    /// A curve with handles as a NURBS curve: the very same when it is open, and through the same points when it is closed.
    fn as_nurbs(&mut self) {
        let many = self.points.len();
        self.order = 4;
        if !self.goes_round() {
            let mut all: Vec<ControlPoint> = vec![];
            for (i, p) in self.points.iter().enumerate() {
                let beside = |at: P3| ControlPoint {
                    at,
                    left: at,
                    right: at,
                    ..p.clone()
                };
                all.extend((i > 0).then(|| beside(p.left)));
                all.push(p.clone());
                all.extend((i + 1 < many).then(|| beside(p.right)));
            }
            self.points = all;
            let inner = (1..many - 1).flat_map(|i| [i as f64; 3]);
            let knots: Vec<f64> = [0.0; 4]
                .into_iter()
                .chain(inner)
                .chain([(many - 1) as f64; 4])
                .collect();
            self.set_knots(&knots);
            debug_assert!(knots.len() == end_knots(self.points.len(), 4).len());
            return;
        }
        // each place on the curve is a sixth of the points beside it and four of its own: turned around by going over it again and again
        let want: Vec<P3> = self.points.iter().map(|p| p.at).collect();
        let mut at = want.clone();
        for _ in 0..60 {
            for i in 0..many {
                let (a, b) = (at[(i + many - 1) % many], at[(i + 1) % many]);
                at[i] = std::array::from_fn(|k| (6.0 * want[i][k] - a[k] - b[k]) / 4.0);
            }
        }
        self.points.iter_mut().zip(at).for_each(|(p, at)| p.at = at);
        self.points.rotate_right(1); // it begins at the second of them
        self.knots = "uniform".into();
        self.knot_vector.clear();
    }

    /// Each of these as thick and as tilted as it and its neighbors are on average.
    pub fn smooth(&mut self, which: &[usize], radius: bool, tilt: bool) -> Result<()> {
        self.check(which)?;
        let (many, round) = (self.points.len(), self.goes_round());
        let was: Vec<[f64; 2]> = self.points.iter().map(|p| [p.radius, p.tilt]).collect();
        for &i in which {
            let before = (i > 0 || round).then(|| was[(i + many - 1) % many]);
            let after = (i + 1 < many || round).then(|| was[(i + 1) % many]);
            let all: Vec<[f64; 2]> = [before, Some(was[i]), after].into_iter().flatten().collect();
            let mean = |k: usize| all.iter().map(|v| v[k]).sum::<f64>() / all.len() as f64;
            let p = &mut self.points[i];
            if radius {
                p.radius = neat(mean(0));
            }
            if tilt {
                p.tilt = neat(mean(1));
            }
        }
        Ok(())
    }

    /// Bends the stretch after a point, so that it goes through another place there. Only the handles at its ends move.
    pub fn bend(&mut self, after: usize, t: f64, by: P3) -> Result<()> {
        self.check(&[after])?;
        ensure!(after < self.stretches(), "The curve ends at point {after}");
        ensure!(self.kind == "bezier", "Only a curve with handles can be bent by hand");
        // near a point its handle can hardly do anything
        let t = t.clamp(0.1, 0.9);
        let u = 1.0 - t;
        let share = [3.0 * u * u * t, 3.0 * u * t * t];
        let whole = share[0] * share[0] + share[1] * share[1];
        let next = (after + 1) % self.points.len();
        let right = add(self.points[after].right, by, share[0] / whole);
        let left = add(self.points[next].left, by, share[1] / whole);
        self.move_handle(after, HandleSide::Right, right)?;
        self.move_handle(next, HandleSide::Left, left)
    }
}

/// What holds for the handles of two ends that became one point.
fn met(p: &ControlPoint) -> String {
    let sides = [p.left, p.right].map(|h| unit(add(h, p.at, -1.0)));
    match sides {
        [Some(a), Some(b)] if dot(a, b) < -1.0 + 1e-9 => "aligned".into(),
        _ => "free".into(),
    }
}
