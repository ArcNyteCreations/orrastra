// SPDX-License-Identifier: GPL-3.0-or-later
//! Few points for a line that a hand drew: smooth curves of the third degree from corner to corner, by least squares (after
//! Schneider, Graphics Gems, 1990).

use orrastra_scene::unit;

use super::{ControlPoint, P3, add, far, mix};
use orrastra_field::dot;

/// A place that the hand went through.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub at: P3,
    pub radius: f64,
    pub tilt: f64,
}

/// A curve of the third degree: its ends, and the two handles between them.
pub(super) type Cubic = [P3; 4];

pub(super) fn on([a, b, c, d]: &Cubic, t: f64) -> P3 {
    let (one, two, three) = (mix(*a, *b, t), mix(*b, *c, t), mix(*c, *d, t));
    mix(mix(one, two, t), mix(two, three, t), t)
}

/// Points whose curve goes no farther than `off` from any sample, nor from the straight lines between them by more than twice that. Where
/// the line turns by more than `corner` degrees it keeps its corner. `closed`: it goes on from the last sample to the first.
pub fn fit(samples: &[Sample], off: f64, corner: f64, closed: bool) -> Vec<ControlPoint> {
    let off = off.max(1e-9);
    let mut all: Vec<Sample> = vec![];
    for sample in samples {
        if all.last().is_none_or(|last| far(last.at, sample.at) > 1e-3 * off) {
            all.push(*sample);
        }
    }
    let Some(first) = all.first().copied() else {
        return vec![];
    };
    let closed = closed && all.len() > 2;
    if closed {
        if far(all[all.len() - 1].at, first.at) <= off {
            all.pop();
        }
        all.push(first);
    }
    let last = all.len() - 1;
    if last == 0 {
        return vec![point(&first)];
    }
    let places: Vec<P3> = all.iter().map(|s| s.at).collect();
    let mut stops = vec![0];
    stops.extend(corners(&places, off, corner));
    stops.push(last);
    let mut made = vec![point(&first)];
    for two in stops.windows(2) {
        let line = &places[two[0]..=two[1]];
        // round without a corner it goes on the way it came
        let smooth = closed && stops.len() == 2;
        let (from, to) = match smooth {
            true => {
                let way = ahead(&[&places[last - 1..last], &places[..2]].concat(), off);
                (way, way.map(|x| -x))
            }
            false => (ahead(line, off), ahead(&back(line), off)),
        };
        stretch(line, from, to, off, &mut |cubic, upto| {
            let end = made.len() - 1;
            made[end].right = cubic[1];
            made.push(ControlPoint {
                left: cubic[2],
                ..point(&all[two[0] + upto])
            });
        });
    }
    if closed {
        let end = made.pop().expect("it has an end");
        made[0].left = end.left;
    } else {
        let end = made.len() - 1;
        let out = |p: &ControlPoint, handle: P3| add(add(p.at, p.at, 1.0), handle, -1.0);
        made[0].left = out(&made[0], made[0].right);
        made[end].right = out(&made[end], made[end].left);
    }
    for p in &mut made {
        let sides = [p.left, p.right].map(|h| unit(add(h, p.at, -1.0)));
        if let [Some(a), Some(b)] = sides
            && dot(a, b) < -1.0 + 1e-9
        {
            p.handle = "aligned".into();
        }
    }
    made
}

fn point(of: &Sample) -> ControlPoint {
    ControlPoint {
        handle: "free".into(),
        radius: of.radius,
        tilt: of.tilt,
        ..ControlPoint::new(of.at)
    }
}

fn back(line: &[P3]) -> Vec<P3> {
    line.iter().rev().copied().collect()
}

/// Which way a line sets out: that of a parabola through its start, along as much of the line as is nearly straight. So neither a
/// trembling of the hand nor the bend of the line turns it.
fn ahead(line: &[P3], off: f64) -> P3 {
    let from = line[0];
    let straight = |j: usize| line[1..j].iter().all(|p| beside(*p, from, line[j]) <= off);
    let mut many = 1;
    // in growing steps, as each looks at all before it
    while many + 1 < line.len() {
        let next = (many + 1 + many / 4).min(line.len() - 1);
        if far(from, line[next]) > 4.0 * off && !straight(next) {
            break;
        }
        many = next;
    }
    let (mut gone, mut before) = (0.0, from);
    let (mut m, mut v) = ([0.0; 3], [[0.0; 3]; 2]);
    for p in &line[1..=many] {
        gone += far(before, *p);
        before = *p;
        let (s, to) = (gone, add(*p, from, -1.0));
        (m[0], m[1], m[2]) = (m[0] + s * s, m[1] + s * s * s, m[2] + s * s * s * s);
        (v[0], v[1]) = (add(v[0], to, s), add(v[1], to, s * s));
    }
    let all = m[0] * m[2] - m[1] * m[1];
    let way = match many > 2 && all > 1e-9 * m[0] * m[2] {
        true => add(v[0].map(|x| x * m[2]), v[1], -m[1]),
        false => add(line[many], from, -1.0),
    };
    unit(way).unwrap_or([1.0, 0.0, 0.0])
}

/// Where a line turns sharply: seen from a little before to a little after, as a trembling turns at every sample.
fn corners(line: &[P3], off: f64, degrees: f64) -> Vec<usize> {
    let most = degrees.to_radians().cos();
    let reach = 6.0 * off;
    let sharp = |i: usize| -> Option<f64> {
        let here = line[i];
        let before = line[..i].iter().rev().find(|p| far(here, **p) >= reach);
        let after = line[i + 1..].iter().find(|p| far(here, **p) >= reach);
        let a = unit(add(here, *before.unwrap_or(&line[0]), -1.0))?;
        let b = unit(add(*after.unwrap_or(&line[line.len() - 1]), here, -1.0))?;
        Some(dot(a, b)).filter(|cos| *cos < most)
    };
    let mut all: Vec<(usize, f64)> = vec![];
    for i in 1..line.len() - 1 {
        let Some(cos) = sharp(i) else { continue };
        match all.last_mut() {
            // the sharpest of those around one corner
            Some(last) if far(line[last.0], line[i]) < 2.0 * reach => {
                if cos < last.1 {
                    *last = (i, cos);
                }
            }
            _ => all.push((i, cos)),
        }
    }
    all.into_iter().map(|(i, _)| i).collect()
}

/// As few curves as it takes along a line, one after the other, each with the place of the line that it ends at.
fn stretch(line: &[P3], from: P3, to: P3, off: f64, give: &mut dyn FnMut(Cubic, usize)) {
    // what is still to do, the next one last
    let mut todo = vec![(0, line.len() - 1, from, to)];
    while let Some((a, b, from, to)) = todo.pop() {
        let part = &line[a..=b];
        let (cubic, worst, at) = nearest(part, None, from, to);
        if worst <= off && stays_near(&cubic, part, 2.0 * off) {
            give(cubic, b);
        } else if b - a < 2 {
            let (p, q) = (line[a], line[b]);
            give([p, mix(p, q, 1.0 / 3.0), mix(p, q, 2.0 / 3.0), q], b);
        } else {
            let cut = a + at.clamp(1, b - a - 1);
            let (before, after) = (ahead(&back(&line[a..=cut]), off), ahead(&line[cut..=b], off));
            let way = unit(add(after, before, -1.0)).unwrap_or(after);
            todo.push((cut, b, way, to));
            todo.push((a, cut, from, way.map(|x| -x)));
        }
    }
}

/// The curve that sets out and comes in these ways and lies nearest to a line, how far from it the worst place is and which one. `at`: at
/// which share of the curve each place lies, if that is known about.
pub(super) fn nearest(line: &[P3], at: Option<Vec<f64>>, from: P3, to: P3) -> (Cubic, f64, usize) {
    let (a, d) = (line[0], line[line.len() - 1]);
    let mut gone = vec![0.0];
    for two in line.windows(2) {
        gone.push(gone[gone.len() - 1] + far(two[0], two[1]));
    }
    let long = gone[gone.len() - 1].max(1e-300);
    let mut at: Vec<f64> = at.unwrap_or_else(|| gone.iter().map(|g| g / long).collect());
    let mut best: Option<(Cubic, f64, usize)> = None;
    for _ in 0..12 {
        let (mut m, mut v) = ([[0.0; 2]; 2], [0.0; 2]);
        for (p, t) in line.iter().zip(&at) {
            let u = 1.0 - t;
            let (b0, b1, b2, b3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            let (x, y) = (from.map(|k| k * b1), to.map(|k| k * b2));
            let still: P3 = std::array::from_fn(|k| a[k] * (b0 + b1) + d[k] * (b2 + b3));
            let left = add(*p, still, -1.0);
            m[0][0] += dot(x, x);
            m[0][1] += dot(x, y);
            m[1][1] += dot(y, y);
            v[0] += dot(x, left);
            v[1] += dot(y, left);
        }
        let all = m[0][0] * m[1][1] - m[0][1] * m[0][1];
        let mut longs = [
            (v[0] * m[1][1] - v[1] * m[0][1]) / all,
            (v[1] * m[0][0] - v[0] * m[0][1]) / all,
        ];
        // a handle longer than the line makes a loop, one that points back a spike
        if !longs.iter().all(|x| *x > 1e-3 * long && *x < long) {
            longs = [far(a, d) / 3.0; 2];
        }
        let cubic = [a, add(a, from, longs[0]), add(d, to, longs[1]), d];
        let (mut worst, mut which) = (0.0, 0);
        for (i, (p, t)) in line.iter().zip(&mut at).enumerate() {
            *t = closer(&cubic, *p, *t);
            let off = far(on(&cubic, *t), *p);
            if off > worst {
                (worst, which) = (off, i);
            }
        }
        if best.as_ref().is_none_or(|b| worst < b.1) {
            best = Some((cubic, worst, which));
        }
    }
    best.expect("it was tried once")
}

/// A step by Newton's method to where a curve is nearer to a place.
fn closer([a, b, c, d]: &Cubic, p: P3, t: f64) -> f64 {
    let way = [(a, b), (b, c), (c, d)].map(|(a, b)| add(*b, *a, -1.0).map(|x| 3.0 * x));
    let once = mix(mix(way[0], way[1], t), mix(way[1], way[2], t), t);
    let bend = mix(add(way[1], way[0], -1.0), add(way[2], way[1], -1.0), t).map(|x| 2.0 * x);
    let to = add(on(&[*a, *b, *c, *d], t), p, -1.0);
    let steep = dot(once, once) + dot(to, bend);
    let next = t - dot(to, once) / steep;
    if steep > 0.0 && next.is_finite() {
        next.clamp(0.0, 1.0)
    } else {
        t
    }
}

/// Between its samples too a curve keeps to the line.
fn stays_near(cubic: &Cubic, line: &[P3], most: f64) -> bool {
    let many = (4 * line.len()).clamp(8, 64);
    let mut from = 0;
    (1..many).all(|k| {
        let p = on(cubic, k as f64 / many as f64);
        // it goes along the line, so it is never looked through from the start
        let near = (from..line.len() - 1).find(|i| beside(p, line[*i], line[i + 1]) <= most);
        from = near.unwrap_or(from).saturating_sub(2);
        near.is_some()
    })
}

/// How far a place is from the straight line between two.
fn beside(p: P3, a: P3, b: P3) -> f64 {
    let (way, to) = (add(b, a, -1.0), add(p, a, -1.0));
    let on = (dot(to, way) / dot(way, way).max(1e-300)).clamp(0.0, 1.0);
    far(p, add(a, way, on))
}
