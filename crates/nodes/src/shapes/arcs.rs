// SPDX-License-Identifier: GPL-3.0-or-later
//! The round pieces of a line. Read from a shape they come as hundreds of straight bits; what is made of them is a cylinder again.

use std::f64::consts::TAU;
use std::sync::Arc;

use orrastra_field::Rim;

type P2 = [f64; 2];

/// Fewer bits than these, or less of a turn, stay as they are.
const FEWEST: usize = 8;
const LEAST: f64 = 0.1;
/// Of its radius: so far from the circle the ends of its bits may be.
const OFF: f64 = 5e-4;
/// Where the bits stay, each turns this much at the most, so that no edge shows between two. Much less and the list of all edges takes long.
const SMOOTH: f64 = 7.5e-3;

/// A cylinder that is taken out of what is inside of a line, or that it is kept within.
pub(super) struct Round {
    pub center: P2,
    pub radius: f64,
    pub is_kept: bool,
}

/// Bits of a line from one of its points to another that lie on a circle.
pub(super) struct Bow {
    pub first: usize,
    pub many: usize,
    pub round: Round,
    /// Where it begins, and how far it turns. Above 0 to the left.
    pub from: f64,
    pub turn: f64,
}

/// A line with few points, their names, and the cylinders that make its round pieces. Where that could take or leave something that it
/// shouldn't, the bits stay.
pub(super) fn round(rim: &Rim) -> (Vec<P2>, Vec<Arc<str>>, Vec<Round>) {
    let n = rim.points.len();
    let (mut points, mut names, mut rounds) = (vec![], vec![], vec![]);
    let mut all = arcs(rim).into_iter().peekable();
    // the line begins where a side does, so none goes over its end
    let mut i = 0;
    while i < n {
        points.push(rim.points[i]);
        names.push(rim.sides[i].name.clone());
        let Some(arc) = all.next_if(|arc| arc.first == i) else {
            i += 1;
            continue;
        };
        let Round {
            center,
            radius,
            is_kept,
        } = arc.round;
        if !fits(rim, &arc) {
            points.pop();
            names.pop();
            let pieces = (arc.turn.abs() / arc.many as f64 / SMOOTH).ceil() as usize;
            for bit in i..i + arc.many {
                let (a, b) = (rim.points[bit], rim.points[(bit + 1) % n]);
                for k in 0..pieces {
                    let on = k as f64 / pieces as f64;
                    let p = [0, 1].map(|j| a[j] + on * (b[j] - a[j]));
                    // out to the circle from the straight bit
                    let out = if k == 0 { 1.0 } else { radius / far(p, center) };
                    points.push([0, 1].map(|j| center[j] + out * (p[j] - center[j])));
                    let name = &rim.sides[bit].name;
                    names.push(if k == 0 {
                        name.clone()
                    } else {
                        format!("{name}+{k}").into()
                    });
                }
            }
            i += arc.many;
            continue;
        }
        if is_kept {
            // around the circle and off it
            let pieces = (arc.turn / (0.25 * TAU)).ceil();
            let half = 0.5 * arc.turn / pieces;
            let far = 1.05 * radius / half.cos();
            for k in 0..pieces as usize {
                let (sin, cos) = libm::sincos(arc.from + (2 * k + 1) as f64 * half);
                points.push([center[0] + far * cos, center[1] + far * sin]);
                names.push(rim.sides[i + 1 + k].name.clone());
            }
        } else {
            points.push(center);
            names.push(rim.sides[i + 1].name.clone());
        }
        rounds.push(arc.round);
        i += arc.many;
    }
    (points, names, rounds)
}

/// The runs of bits beside one side of one solid that lie on a circle.
pub(super) fn arcs(rim: &Rim) -> Vec<Bow> {
    let n = rim.points.len();
    let mut all = vec![];
    let mut first = 0;
    while first < n {
        let goes_on = |i: &usize| rim.sides[*i].beside == rim.sides[first].beside;
        let many = (first..n).take_while(goes_on).count();
        all.extend((many >= FEWEST).then(|| bow(rim, first, many)).flatten());
        first += many;
    }
    all
}

fn bow(rim: &Rim, first: usize, many: usize) -> Option<Bow> {
    let n = rim.points.len();
    let at = |i: usize| rim.points[(first + i) % n];
    // its ends were moved to where the next lines are
    let [a, b, c] = [1, many / 2, many - 1].map(at);
    let (u, v) = (less(b, a), less(c, a));
    let across = 2.0 * (u[0] * v[1] - u[1] * v[0]);
    let (uu, vv) = (u[0] * u[0] + u[1] * u[1], v[0] * v[0] + v[1] * v[1]);
    if across.abs() <= 1e-9 * (uu * vv).sqrt() {
        return None;
    }
    let center = [
        a[0] + (v[1] * uu - u[1] * vv) / across,
        a[1] + (u[0] * vv - v[0] * uu) / across,
    ];
    let radius = far(a, center);
    let angle = |p: P2| libm::atan2(p[1] - center[1], p[0] - center[0]);
    let mut turn = 0.0;
    for i in 0..many {
        if (far(at(i), center) - radius).abs() > OFF * radius {
            return None;
        }
        let bit = (angle(at(i + 1)) - angle(at(i)) + 1.5 * TAU).rem_euclid(TAU) - 0.5 * TAU;
        if bit * across <= 0.0 || bit.abs() > LEAST {
            return None; // back, or too coarse to be a round wall
        }
        turn += bit;
    }
    let is_end = (far(at(many), center) - radius).abs() <= OFF * radius;
    (is_end && turn.abs() > LEAST && turn.abs() < TAU - LEAST).then(|| Bow {
        first,
        many,
        from: angle(at(0)),
        turn,
        round: Round {
            center,
            radius,
            is_kept: turn > 0.0,
        },
    })
}

/// Whether the whole line is on the one side of the circle where it has to be.
fn fits(rim: &Rim, bow: &Bow) -> bool {
    let n = rim.points.len();
    let Round {
        center,
        radius,
        is_kept,
    } = bow.round;
    let others = (bow.first + bow.many..n).chain(0..bow.first);
    others.into_iter().all(|i| {
        let (a, b) = (rim.points[i], rim.points[(i + 1) % n]);
        if is_kept {
            return far(a, center).max(far(b, center)) <= (1.0 + OFF) * radius;
        }
        // most lie far off along X or Y alone
        if (0..2).any(|k| a[k].min(b[k]) > center[k] + radius || a[k].max(b[k]) < center[k] - radius) {
            return true;
        }
        let to = less(b, a);
        let on =
            ((center[0] - a[0]) * to[0] + (center[1] - a[1]) * to[1]) / (to[0] * to[0] + to[1] * to[1]).max(1e-300);
        let on = on.clamp(0.0, 1.0);
        far(center, [a[0] + on * to[0], a[1] + on * to[1]]) >= (1.0 - OFF) * radius
    })
}

fn less(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn far(a: P2, b: P2) -> f64 {
    libm::hypot(a[0] - b[0], a[1] - b[1])
}
