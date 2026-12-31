// SPDX-License-Identifier: GPL-3.0-or-later
//! The arrows, squares and rings in the view that a hand takes hold of: which there are, where they are seen, and which one the
//! pointer is on. As big on the screen from near as from far.

use orrastra_core::Camera;
use orrastra_scene::{STILL, V3};

use crate::vectors::{along, dot};
use crate::{Hold, Lock};

/// The tool with all of them at once. A drag beside them moves.
pub const TRANSFORM: &str = "transform";

/// From the middle to the end of an arrow, in points.
const LONG: f64 = 92.0;
/// So near to one counts as on it.
const NEAR: f64 = 7.0;
/// The ring in the middle.
const ROUND: f64 = 13.0;
const BOX: f64 = 5.0;
/// Of an axis that points at the person so little is seen that it can't be meant.
const SHORT: f64 = 0.17;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Line,
    Filled,
}

/// One thing to take hold of.
#[derive(Clone, Debug, PartialEq)]
pub struct Grip {
    /// The command it is for.
    pub tool: &'static str,
    pub lock: Lock,
    /// It turns about the line of sight, not about an axis.
    pub by_view: bool,
    /// What it looks like, as [`Camera::place`] counts. The first is what the pointer has to be on; a filled one is a face.
    pub lines: Vec<(Shown, Vec<[f64; 2]>)>,
}

/// All that is there for a tool, in the order they are drawn: what is nearer to the person comes last. `point` is how long a point
/// is as the camera counts.
pub fn grips(tool: &str, hold: &Hold, camera: &Camera, point: f64) -> Vec<Grip> {
    let middle = hold.middle;
    let [x, y, far] = camera.place(middle);
    if !camera.flat && far <= Camera::NEAR {
        return vec![];
    }
    let all = tool == TRANSFORM;
    let size = LONG * point * camera.half_at(middle);
    let [right, up, back] = camera.axes();
    // without the perspective it would have at its own depth: near the edge of the view it isn't pulled out of shape
    let seen = |v: V3| {
        [
            x + dot(v, right) / camera.half_at(middle),
            y + dot(v, up) / camera.half_at(middle),
        ]
    };
    let to = |axis: V3, long: f64| axis.map(|a| a * long * size);
    let mut found: Vec<(f64, Grip)> = vec![];
    let mut add = |near: f64, tool, lock, by_view, lines| {
        let grip = Grip {
            tool,
            lock,
            by_view,
            lines,
        };
        found.push((near, grip));
    };
    let ring = |a: V3, b: V3, r: f64, front: bool| -> Vec<[f64; 2]> {
        const PARTS: usize = 64;
        let at = |i: usize| {
            let (sin, cos) = (i as f64 / PARTS as f64 * std::f64::consts::TAU).sin_cos();
            along(to(a, r * cos), to(b, r * sin), 1.0)
        };
        let all: Vec<V3> = (0..=PARTS).map(at).collect();
        // the half behind the middle is left out. What is left is one piece, begun where it comes to the front
        let is_front = |p: &V3| !front || dot(*p, back) >= -0.03 * size;
        let first = (1..=PARTS)
            .find(|i| !is_front(&all[i - 1]) && is_front(&all[*i]))
            .unwrap_or(0);
        let around = (0..=PARTS).map(|k| all[(first + k) % PARTS]);
        around.take_while(is_front).map(&seen).collect()
    };
    let own = hold.axes;
    let turned = if hold.local { own } else { STILL };
    let axis = |of: &orrastra_scene::Turn, i: usize| -> V3 { of.map(|row| row[i]) };
    let on = |what: &str| all || tool == what;
    if on("rotate") {
        let r = if all { 0.78 } else { 0.9 };
        for i in 0..3 {
            let [a, b] = [1, 2].map(|k| axis(&turned, (i + k) % 3));
            add(
                0.0,
                "rotate",
                Lock::Axis(i),
                false,
                vec![(Shown::Line, ring(a, b, r, true))],
            );
        }
        add(
            -2.0,
            "rotate",
            Lock::Axis(2),
            true,
            vec![(Shown::Line, ring(right, up, 1.16, false))],
        );
    }
    for (what, of, least, most) in [
        ("move", &turned, 0.24, 1.0),
        ("scale", &own, 0.24, if all { 0.62 } else { 0.94 }),
    ] {
        if !on(what) {
            continue;
        }
        let mine = if what == "move" { "move" } else { "scale" };
        for i in 0..3 {
            let a = axis(of, i);
            let toward = dot(a, back);
            if 1.0 - toward * toward > SHORT * SHORT {
                let end = seen(to(a, most));
                let line = (Shown::Line, vec![seen(to(a, least)), end]);
                let way = [end[0] - x, end[1] - y];
                let long = way[0].hypot(way[1]);
                let [w, h] = [way[0] / long * point, way[1] / long * point];
                let tip = |on: f64, off: f64| [end[0] + w * on - h * off, end[1] + h * on + w * off];
                let head = match mine {
                    "move" => vec![tip(12.0, 0.0), tip(-4.0, 5.5), tip(-4.0, -5.5)],
                    _ => vec![tip(BOX, BOX), tip(-BOX, BOX), tip(-BOX, -BOX), tip(BOX, -BOX)],
                };
                add(toward, mine, Lock::Axis(i), false, vec![line, (Shown::Filled, head)]);
            }
            if toward.abs() > 2.0 * SHORT && !(all && mine == "scale") {
                let [a, b] = [1, 2].map(|k| axis(of, (i + k) % 3));
                let corner = |(p, q): (f64, f64)| seen(along(to(a, p), to(b, q), 1.0));
                let square = [(0.36, 0.36), (0.54, 0.36), (0.54, 0.54), (0.36, 0.54)].map(corner);
                add(-1.0, mine, Lock::Plane(i), false, vec![(Shown::Filled, square.into())]);
            }
        }
        if !(all && mine == "scale") {
            let r = ROUND / LONG;
            add(
                2.0,
                mine,
                Lock::Free,
                false,
                vec![(Shown::Line, ring(right, up, r, false))],
            );
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, grip)| grip).collect()
}

/// The one the pointer is on.
pub fn grip_at(grips: &[Grip], at: [f64; 2], point: f64) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for (i, grip) in grips.iter().enumerate() {
        let far = grip.lines.iter().map(|(shown, line)| {
            let sides = line.windows(2).map(|w| to_line(at, [w[0], w[1]]));
            let far = sides.fold(f64::MAX, f64::min) / point;
            match shown {
                Shown::Filled if is_inside(line, at) => 0.0,
                // all of the small ring in the middle
                Shown::Line if grip.lock == Lock::Free && is_inside(line, at) => 0.0,
                _ => far,
            }
        });
        let far = far.fold(f64::MAX, f64::min);
        // of two as near, the one that is drawn over the other
        if far <= NEAR && best.is_none_or(|(least, _)| far <= least) {
            best = Some((far, i));
        }
    }
    best.map(|(_, i)| i)
}

fn to_line(p: [f64; 2], [a, b]: [[f64; 2]; 2]) -> f64 {
    let (line, off) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let long = line[0] * line[0] + line[1] * line[1];
    let share = ((off[0] * line[0] + off[1] * line[1]) / long.max(1e-30)).clamp(0.0, 1.0);
    (off[0] - line[0] * share).hypot(off[1] - line[1] * share)
}

fn is_inside(line: &[[f64; 2]], p: [f64; 2]) -> bool {
    let next = line.iter().skip(1).chain(line.first());
    let crosses = line
        .iter()
        .zip(next)
        .filter(|(a, b)| (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
    crosses.count() % 2 == 1
}
