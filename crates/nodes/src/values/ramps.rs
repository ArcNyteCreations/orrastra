// SPDX-License-Identifier: GPL-3.0-or-later
// The curve follows BKE_curvemapping of Blender, SPDX-FileCopyrightText: 2001-2026 Blender Authors, GPL-2.0-or-later.
//! Ramps of colors and curves that a person draws: how they are written, and what they give.

use std::fmt;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_geometry::{Compare, Evaluator, Formula, ValueKind};

use super::maths::smooth;
use super::{clamped, colors::table, colors::typed, mixed};

/// A color at a place of a [`Ramp`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RampStop {
    pub at: f64,
    /// Linear.
    pub color: [f64; 3],
}

/// Colors from place to place, in order. Written `0: 0 0 0, 1: 1 0.5 0`.
#[derive(Clone, Debug, PartialEq)]
pub struct Ramp(pub Vec<RampStop>);

/// Without the dust that sums leave.
fn short(x: f64) -> f64 {
    (x * 1e6).round() / 1e6 + 0.0
}

impl fmt::Display for Ramp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, RampStop { at, color }) in self.0.iter().enumerate() {
            let [r, g, b] = color.map(short);
            write!(f, "{}{}: {r} {g} {b}", if i > 0 { ", " } else { "" }, short(*at))?;
        }
        Ok(())
    }
}

impl Ramp {
    pub const MOST: usize = 32;

    pub fn read(text: &str) -> Result<Ramp> {
        const LIKE: &str = "like 0: 0 0 0, 1: 1 0.5 0";
        let mut all = vec![];
        for part in text.split([',', ';']).filter(|part| !part.trim().is_empty()) {
            let read = || {
                let (at, color) = part.split_once(':').unwrap_or((part, ""));
                let color = color.split_whitespace().map(typed).collect::<Option<Vec<f64>>>()?;
                Some((typed(at)?, color))
            };
            let (at, color) = read().ok_or_else(|| anyhow!("a ramp is stops {LIKE}; can't read {:?}", part.trim()))?;
            let color = match color[..] {
                [one] => [one; 3],
                [r, g, b] => [r, g, b],
                _ => bail!("a stop is a place and a color, {LIKE}"),
            };
            ensure!(
                at.is_finite() && color.iter().all(|x| x.is_finite()),
                "a ramp has a number that is too big"
            );
            all.push(RampStop { at, color });
        }
        ensure!(
            (1..=Ramp::MOST).contains(&all.len()),
            "a ramp has 1 to 32 stops, {LIKE}"
        );
        all.sort_by(|a, b| a.at.total_cmp(&b.at));
        Ok(Ramp(all))
    }

    /// How it looks at so many even places from 0 to 1.
    pub fn shown(&self, how: &str, many: usize) -> Vec<[f64; 3]> {
        let at = |i: usize| self.at(&Formula::number(i as f64 / (many.max(2) - 1) as f64), how);
        let all: Vec<Formula> = (0..many).map(at).collect();
        let worked = Evaluator::new(&all, |_| false).run(0, 1, 1, &[]);
        let color = |x: &Vec<f32>| [0, 1, 2].map(|k| f64::from(x[k]));
        worked.iter().map(color).collect()
    }

    pub(super) fn at(&self, t: &Formula, how: &str) -> Formula {
        let mut places: Vec<f64> = self.0.iter().map(|s| s.at).collect();
        let mut colors: Vec<Formula> = self
            .0
            .iter()
            .map(|s| Formula::fixed(&s.color, ValueKind::Color))
            .collect();
        let curved = matches!(how, "spline" | "cardinal") && self.0.len() > 1;
        if curved {
            // the curve goes on to both ends
            places.insert(0, places[0].min(0.0));
            places.push(places[places.len() - 1].max(1.0));
            colors.insert(0, colors[0].clone());
            colors.push(colors[colors.len() - 1].clone());
        }
        let last = colors.len() - 1;
        let mut made = colors[0].clone();
        for k in 1..=last {
            if how == "constant" {
                made = t.is(Compare::GreaterEqual, places[k]).choose(&colors[k], &made);
                continue;
            }
            let from = places[k - 1];
            // as numbers of 32 bits, as the places are
            let u = clamped(&((t - from) / (places[k] - from).max(1e-9)));
            let u = if how == "ease" { smooth(&u) } else { u };
            let part = if curved {
                let near = [k.saturating_sub(2), k - 1, k, (k + 1).min(last)];
                let all = weights(&u, how).into_iter().zip(near).map(|(w, i)| &colors[i] * w);
                clamped(&all.reduce(|a, b| a + b).expect("four"))
            } else {
                mixed(&colors[k - 1], &colors[k], &u)
            };
            made = match curved && k == 1 {
                true => part,
                false => t.is(Compare::GreaterEqual, from).choose(&part, &made),
            };
        }
        made
    }
}

/// How much of four stops in a row a place `u` between the middle two takes.
fn weights(u: &Formula, how: &str) -> [Formula; 4] {
    let v = &(1.0 - u);
    if how == "spline" {
        // near the stops, not through them
        let side = |x: &Formula| x * x * x * (1.0 / 6.0);
        let middle = |x: &Formula| x * x * x * 0.5 - x * x + 2.0 / 3.0;
        return [side(v), middle(u), middle(v), side(u)];
    }
    let c = 0.71; // through the stops, as Blender's cardinal
    let side = |x: &Formula| c * x * x * (x - 1.0);
    let middle = |x: &Formula| (2.0 - c) * x * x * x + (c - 3.0) * x * x + 1.0;
    [side(v), middle(u), middle(v), side(u)]
}

/// How a curve goes through one of its points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Handle {
    /// Blender's Auto.
    #[default]
    Smooth,
    /// Blender's Auto Clamped: smooth, and never above the highest point or below the lowest.
    Flat,
    /// Blender's Vector: straight toward its neighbors.
    Corner,
}

impl Handle {
    /// As it is written behind the point.
    const WORDS: [(&str, Handle); 3] = [
        ("smooth", Handle::Smooth),
        ("flat", Handle::Flat),
        ("corner", Handle::Corner),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurvePoint {
    pub at: [f64; 2],
    pub handle: Handle,
}

/// A line that a person drew through points, from left to right. Written `0,0 0.5,0.8 1,1`, with the way it goes through a point
/// behind it where that is not smooth: `0.5,0.8,corner`.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve(pub Vec<CurvePoint>);

impl fmt::Display for Curve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, CurvePoint { at, handle }) in self.0.iter().enumerate() {
            let [x, y] = at.map(short);
            write!(f, "{}{x},{y}", if i > 0 { " " } else { "" })?;
            let word = Handle::WORDS.iter().find(|(_, h)| h == handle);
            if let Some((word, _)) = word.filter(|_| *handle != Handle::Smooth) {
                write!(f, ",{word}")?;
            }
        }
        Ok(())
    }
}

impl Curve {
    pub const MOST: usize = 64;

    pub fn read(text: &str) -> Result<Curve> {
        let mut points = vec![];
        for part in text
            .split(|c: char| c == ';' || c.is_whitespace())
            .filter(|p| !p.is_empty())
        {
            let read = || {
                let mut parts = part.split(',');
                let at = [typed(parts.next()?)?, typed(parts.next()?)?];
                let handle = match parts.next() {
                    Some(word) => Handle::WORDS.iter().find(|(w, _)| *w == word)?.1,
                    None => Handle::Smooth,
                };
                parts.next().is_none().then_some(CurvePoint { at, handle })
            };
            let point = read().ok_or_else(|| anyhow!("a curve is points like 0,0 0.5,0.8 1,1; can't read {part:?}"))?;
            ensure!(
                point.at.iter().all(|x| x.is_finite()),
                "a curve has a number that is too big"
            );
            points.push(point);
        }
        ensure!(
            (2..=Curve::MOST).contains(&points.len()),
            "a curve has 2 to 64 points, like 0,0 0.5,0.8 1,1"
        );
        // those at the same x stay as they were written, so a point that a hand holds keeps its number
        points.sort_by(|a, b| a.at[0].total_cmp(&b.at[0]));
        Ok(Curve(points))
    }

    fn ends(&self) -> [f64; 2] {
        let (low, high) = (self.0[0].at[0], self.0[self.0.len() - 1].at[0]);
        [low, if high > low { high } else { low + 1.0 }]
    }

    /// Its heights at 257 even places between its ends.
    pub fn heights(&self) -> Vec<f32> {
        heights(&self.0, self.ends())
    }

    /// Past its ends it stays level.
    pub(super) fn at(&self, x: &Formula) -> Formula {
        let [low, high] = self.ends();
        let wide = Formula::number(high) - low;
        table(self.heights(), &clamped(&((x - low) / wide)))
    }
}

/// The curve at 257 even places: Bezier pieces, with the handles that Blender gives such points.
fn heights(points: &[CurvePoint], [low, high]: [f64; 2]) -> Vec<f32> {
    type Two = [f64; 2];
    const EVEN: usize = 256;
    let long = |v: Two| libm::hypot(v[0], v[1]);
    let add = |a: Two, b: Two, much: f64| -> Two { [a[0] + b[0] * much, a[1] + b[1] * much] };
    let way = |from: Two, to: Two| add(to, from, -1.0);
    let p: Vec<Two> = points.iter().map(|point| point.at).collect();
    let last = p.len() - 1;
    let (mut before, mut behind) = (p.to_vec(), p.to_vec());
    for k in 0..=last {
        // an end goes on as it came
        let a = if k > 0 { way(p[k - 1], p[k]) } else { way(p[0], p[1]) };
        let b = if k < last {
            way(p[k], p[k + 1])
        } else {
            way(p[last - 1], p[last])
        };
        if points[k].handle == Handle::Corner {
            before[k] = add(p[k], a, -1.0 / 3.0);
            behind[k] = add(p[k], b, 1.0 / 3.0);
            continue;
        }
        let size = |v: Two| if long(v) == 0.0 { 1.0 } else { long(v) };
        let (la, lb) = (size(a), size(b));
        let t = add(a.map(|x| x / la), b, 1.0 / lb);
        let all = long(t) * 2.5614;
        if all != 0.0 {
            before[k] = add(p[k], t, -la / all);
            behind[k] = add(p[k], t, lb / all);
        }
        // a hill's top stays the top
        if points[k].handle == Handle::Flat && k > 0 && k < last && a[1] * b[1] <= 0.0 {
            before[k][1] = p[k][1];
            behind[k][1] = p[k][1];
        }
    }
    if last > 1 {
        // the ends point at their neighbor's handle
        for (end, near, sign) in [(0, before[1], 1.0), (last, behind[last - 1], -1.0)] {
            if points[end].handle == Handle::Corner {
                continue;
            }
            let handle = if end == 0 { &mut behind[0] } else { &mut before[last] };
            let mut to = way(p[end], near);
            to[0] = (to[0] * sign).max(0.0) * sign;
            let all = long(to);
            if all > 1e-5 {
                *handle = add(p[end], to, long(way(p[end], *handle)) / all);
            }
        }
    }
    let mut line: Vec<Two> = vec![];
    for k in 0..last {
        let (mut u, mut v) = (way(p[k], behind[k]), way(p[k + 1], before[k + 1]));
        let (room, used) = (p[k + 1][0] - p[k][0], u[0].abs() + v[0].abs());
        if used > room {
            // handles that would make it run backwards
            (u, v) = (u.map(|x| x * room / used), v.map(|x| x * room / used));
        }
        let four = [p[k], add(p[k], u, 1.0), add(p[k + 1], v, 1.0), p[k + 1]];
        for i in 0..32 {
            let s = f64::from(i) / 31.0;
            let r = 1.0 - s;
            let much = [r * r * r, 3.0 * s * r * r, 3.0 * s * s * r, s * s * s];
            line.push([0, 1].map(|k| (0..4).map(|i| four[i][k] * much[i]).sum()));
        }
    }
    let mut most = f64::MIN;
    for point in &mut line {
        most = most.max(point[0]);
        point[0] = most;
    }
    let height = |i: usize| {
        let x = low + (high - low) * i as f64 / EVEN as f64;
        let next = line.partition_point(|point| point[0] <= x);
        let (Some(a), b) = (next.checked_sub(1), line.get(next)) else {
            return line[0][1];
        };
        let a = line[a];
        match b {
            Some(b) => a[1] + (b[1] - a[1]) / (b[0] - a[0]) * (x - a[0]),
            None => a[1],
        }
    };
    (0..=EVEN).map(|i| height(i) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with Blender 5.3, by its Float Curve node: at 0, 0.1, 0.2 and so on.
    #[rustfmt::skip]
    const BLENDER: [(&str, &[f64]); 5] = [
        ("0,0 0.3,0.9 0.6,0.2 1,1", &[0.0000, 0.7507, 0.8693, 0.8999, 0.7606, 0.3456, 0.2002, 0.2121, 0.2662, 0.4078, 1.0000]),
        ("0,0 0.3,0.9,corner 0.6,0.2 1,1", &[0.0000, 0.3000, 0.6000, 0.8965, 0.4637, 0.2474, 0.2001, 0.2121, 0.2662, 0.4078, 1.0000]),
        ("0,0 0.3,0.9,flat 0.6,0.2,flat 1,1", &[0.0000, 0.7562, 0.8729, 0.8999, 0.7570, 0.3425, 0.2002, 0.2147, 0.2705, 0.4122, 1.0000]),
        ("0,0,corner 0.5,0.8 1,0.4,corner", &[0.0000, 0.2342, 0.5200, 0.6861, 0.7663, 0.8000, 0.7970, 0.7461, 0.6407, 0.5067, 0.4000]),
        ("0.1,0.2,flat 0.4,0.3,corner 0.7,0.9 0.8,0.5,flat", &[0.2000, 0.2003, 0.2333, 0.2667, 0.3017, 0.6713, 0.8684, 0.8999, 0.5031, 0.5000, 0.5000]),
    ];

    #[test]
    fn a_curve_goes_as_in_blender() {
        for (text, wanted) in BLENDER {
            let curve = Curve::read(text).unwrap();
            assert_eq!(curve.to_string(), text);
            let at = |i: usize| curve.at(&Formula::number(i as f64 / 10.0));
            let all: Vec<Formula> = (0..=10).map(at).collect();
            let made = Evaluator::new(&all, |_| false).run(0, 1, 1, &[]);
            for (i, (made, wanted)) in made.iter().zip(wanted).enumerate() {
                assert!(
                    (f64::from(made[0]) - wanted).abs() < 6e-3,
                    "{text} at {i}: {made:?}, Blender {wanted}"
                );
            }
        }
        assert!(Curve::read("0,0 0.5,0.5,round 1,1").is_err());
        let step = "0,0 0.5,1 0.5,0 1,1";
        assert_eq!(Curve::read(step).unwrap().to_string(), step);
    }

    #[test]
    fn a_ramp_is_written_as_it_is_read() {
        let ramp = Ramp::read("1: 1 0.5 0; 0: 0.1").unwrap();
        assert_eq!(ramp.to_string(), "0: 0.1 0.1 0.1, 1: 1 0.5 0");
        let shown = ramp.shown("linear", 3);
        assert!(
            (shown[1][0] - 0.55).abs() < 1e-6 && (shown[1][2] - 0.05).abs() < 1e-6,
            "{shown:?}"
        );
    }
}
