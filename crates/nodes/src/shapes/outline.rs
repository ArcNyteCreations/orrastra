// SPDX-License-Identifier: GPL-3.0-or-later
//! A cutter in one node: a drawn outline with its corners, a bevel on its floor, a wall, copies and a mirror.

use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::outline::{
    self as line, LIFTED, LinePoint, NearSides, after, before, is_inside, is_lifted, moved, side, sides, straight_line,
    ways,
};
use orrastra_field::{Bend, Contour, Ends, Pulled, ShapeKind, Spot};
use orrastra_scene::Value;

use super::{P3, ZERO, all, axis, made, middle, shape, straight};
use crate::{Call, Data};

type P2 = [f64; 2];

pub(super) fn outline(call: &Call) -> Result<Vec<Data>> {
    let along = axis(call, "along");
    let size: P3 = call.numbers("size");
    let [w, h, thick] = [1, 2, 3].map(|i| size[(along + i) % 3]);
    let [mut corner, mut cap, wall, turn] = ["corner", "cap", "wall", "turn"].map(|id| call.number(id));
    let (every, tall) = (call.number("corner_radius"), thick / 2.0);
    let (copies, mirror) = (call.word("copies") != "none", call.word("mirror") != "none");
    let around = |points: Vec<P2>| Some(vec![Line::new(straight_line(points))]);
    let lines = match call.word("shape") {
        "circle" => None,
        "ngon" => {
            let n = call.number("sides").max(3.0) as u32;
            let at = |i| {
                let (sin, cos) = libm::sincos(2.0 * PI * f64::from(i) / f64::from(n) + FRAC_PI_2);
                [0.5 * w * cos, 0.5 * w * sin]
            };
            around((0..n).map(at).collect())
        }
        "lasso" => Some(drawn(call.word("points"))?),
        _ => around(vec![
            [-0.5 * w, -0.5 * h],
            [0.5 * w, -0.5 * h],
            [0.5 * w, 0.5 * h],
            [-0.5 * w, 0.5 * h],
        ]),
    };
    let here = |solid: Pulled| {
        ShapeKind::Pulled(Pulled {
            at: middle(call),
            degrees: call.numbers("rotation"),
            off: call.numbers("off"),
            along,
            ..solid
        })
    };
    if [corner, cap, wall, turn] == [0.0; 4] && !copies && !mirror {
        // a plain slab has one rounding at every edge
        let half = [w / 2.0, h / 2.0];
        let bend = |most: f64| Bend {
            size: every.min(most),
            flat: false,
        };
        return made(
            call,
            here(match (call.word("shape"), lines) {
                ("box", _) => straight(Contour::Box, half, tall, bend(half[0].min(half[1]).min(tall))),
                (_, None) => straight(Contour::Circle, [half[0]; 2], tall, bend(half[0].min(tall))),
                (_, Some(lines)) => {
                    let Line { points, names, ids } = joined(lines);
                    // what was a box is round at every edge, as the box was
                    let was_box = names.iter().any(|n| n.starts_with(['+', '-']));
                    let (points, edge, corner) = match was_box && every > 0.0 {
                        true => {
                            let size = every.min(tall).min(corner_limit(&points, true));
                            (moved(&points, size), bend(size), bend(size))
                        }
                        false => (points, bend(tall), Bend::default()),
                    };
                    Pulled {
                        corner,
                        names,
                        points: ids,
                        ..straight(Contour::Drawn(points), half, tall, edge)
                    }
                }
            }),
        );
    }

    ensure!(
        along == 2 || !copies && !mirror,
        "With copies or a mirror an outline can only go along Z"
    );
    let (mut flat, mut flat_cap) = (call.word("corner_style") == "flat", call.word("cap_style") == "flat");
    if corner <= 0.0 && every > 0.0 {
        (corner, flat) = (every, false);
    }
    if cap <= 0.0 && every > 0.0 {
        (cap, flat_cap) = (every, false);
    }
    let bevel = Bend {
        size: cap.min(0.999 * thick),
        flat: flat_cap,
    };
    let [low, high] = match call.word("cap_end") {
        "top" => [Bend::default(), bevel],
        _ => [bevel, Bend::default()],
    };
    let one = |mirrored: bool| {
        let (mut outline, mut round) = (Contour::Circle, 0.0);
        let (mut names, mut ids) = (vec![], vec![]);
        if let Some(mut lines) = lines.clone() {
            if mirrored {
                lines.iter_mut().for_each(Line::mirror);
            }
            if corner > 0.0 && flat {
                lines = cut_corners(lines, corner);
            }
            let mut points;
            Line { points, names, ids } = joined(lines);
            if corner > 0.0 && !flat {
                round = corner.min(corner_limit(&points, true));
                points = moved(&points, round);
            }
            outline = Contour::Drawn(points);
        }
        let mut off: P3 = call.numbers("off");
        if mirrored {
            off[0] = 0.0 - off[0];
        }
        Pulled {
            at: off,
            off,
            corner: Bend {
                size: round,
                flat: false,
            },
            low,
            high,
            ends: Ends::Cut,
            wall,
            names,
            points: ids,
            along,
            ..straight(outline, [w / 2.0; 2], tall, Bend::default())
        }
    };
    let whole = Spot::new(call.numbers("center"), call.numbers("rotation"), 1.0);
    let made = places(call, turn).into_iter().map(|(at, turn, mirrored)| {
        let degrees = std::array::from_fn(|k| if k == along { turn } else { 0.0 });
        let own = Spot::new(at, degrees, 1.0);
        let spot = Spot {
            at: whole.outside(own.at),
            size: 1.0,
            axes: own.axes.map(|axis| whole.turn(axis)),
        };
        let solid = shape(call, ShapeKind::Pulled(one(mirrored)));
        match spot == Spot::new(ZERO, ZERO, 1.0) {
            true => solid,
            false => shape(call, ShapeKind::Placed(spot, solid)),
        }
    });
    let made: Vec<_> = made.collect();
    match &made[..] {
        [one] => Ok(vec![Data::Field(one.clone())]),
        _ => all(call, made),
    }
}

/// One closed line of an outline: its points, what the side at each is called, and what the point itself is.
#[derive(Clone, Default)]
pub(super) struct Line {
    pub points: Vec<LinePoint>,
    pub names: Vec<Arc<str>>,
    pub ids: Vec<Arc<str>>,
}

impl Line {
    pub fn new(points: Vec<LinePoint>) -> Line {
        Line {
            points,
            ..Line::default()
        }
    }

    fn is_open(&self) -> bool {
        self.points.last().is_some_and(|p| is_lifted(p[2]))
    }

    /// The other way round. Each side keeps its name, though it starts at its other end now.
    fn turn_round(&mut self) {
        let Line { points, names, ids } = self;
        let mut bends: Vec<f64> = points.iter().map(|p| -p[2]).collect();
        bends.reverse();
        bends.rotate_left(1);
        points.reverse();
        points.iter_mut().zip(bends).for_each(|(p, bend)| p[2] = bend);
        ids.reverse();
        names.reverse();
        let one = names.len().min(1);
        names.rotate_left(one);
    }

    /// As in a mirror, and then the other way round, so its inside stays on the left.
    fn mirror(&mut self) {
        for p in &mut self.points {
            (p[0], p[2]) = (-p[0], -p[2]);
        }
        self.turn_round();
    }
}

/// All lines as the field takes them.
pub(super) fn joined(mut lines: Vec<Line>) -> Line {
    if lines.len() > 1 {
        for line in lines.iter_mut().filter(|line| !line.is_open()) {
            let [x, y, _] = line.points[0];
            line.points.push([x, y, LIFTED]);
            for names in [&mut line.names, &mut line.ids] {
                names.extend(names.first().cloned());
            }
        }
    }
    let join = |mut all: Line, one: Line| {
        all.points.extend(one.points);
        all.names.extend(one.names);
        all.ids.extend(one.ids);
        all
    };
    lines.into_iter().reduce(join).unwrap_or_default()
}

/// An outline drawn by hand, each line the way round that has its inside on the left. Its points may have ids.
pub(super) fn drawn(text: &str) -> Result<Vec<Line>> {
    let (mut lines, has_ids) = called(text)?;
    if !has_ids {
        lines
            .iter_mut()
            .for_each(|line| (line.names, line.ids) = (vec![], vec![]));
    }
    Ok(lines)
}

/// Lines that end where their last points are, with corners as large as there is room for. One whose last point is its first again is
/// closed.
pub(super) fn open_lines(text: &str, corner: f64, flat: bool) -> Result<Vec<Line>> {
    let written = Value::read(text)?
        .outline()
        .context("A line is a list of points [x, y]")?;
    let has_ids = written.iter().flatten().any(|p| p.id.is_some());
    let mut many = 0;
    let mut lines = vec![];
    for points in &written {
        ensure!(points.len() >= 2, "A line needs at least 2 points");
        let mut line = Line::default();
        for p in points {
            let at = [p.at[0], p.at[1], p.bend];
            ensure!(
                at.iter().all(|x| x.is_finite()) && !is_lifted(p.bend.abs()),
                "A point of the line is no place"
            );
            // two in one place have no way between them
            if line.points.last().is_none_or(|last| last[..2] != at[..2]) {
                line.points.push(at);
                let id = p.id.clone().unwrap_or_else(|| many.to_string().into());
                line.ids.push(id);
            }
            many += 1;
        }
        ensure!(line.points.len() >= 2, "A line needs two places");
        line.points.last_mut().expect("there are two")[2] = LIFTED;
        line.names = line.ids.clone();
        let mut line = if corner > 0.0 {
            with_corners(&line, corner, flat)
        } else {
            line
        };
        if !has_ids {
            (line.names, line.ids) = (vec![], vec![]);
        }
        lines.push(line);
    }
    ensure!(!lines.is_empty(), "A line needs at least 2 points");
    Ok(lines)
}

/// Each corner between two straight sides of an open line goes back as far along both, or as far as they have room: round it is a part
/// of the circle that touches them there.
fn with_corners(line: &Line, size: f64, flat: bool) -> Line {
    let Line { points, names, ids } = line;
    let (mut new, last) = (Line::default(), points.len() - 1);
    for i in 0..=last {
        let [x, y, bend] = points[i];
        let is_straight = |k: usize| points[k][2] == 0.0;
        let keep = |new: &mut Line| {
            new.points.push([x, y, bend]);
            new.names.push(names[i].clone());
            new.ids.push(ids[i].clone());
        };
        if i == 0 || i == last || !is_straight(i - 1) || !is_straight(i) {
            keep(&mut new);
            continue;
        }
        let flat_of = |k: usize| [points[k][0], points[k][1]];
        let ((back, a), (on, b)) = (way([x, y], flat_of(i - 1)), way([x, y], flat_of(i + 1)));
        // from straight on, above 0 to the left
        let turn = libm::atan2(back[1] * on[0] - back[0] * on[1], -back[0] * on[0] - back[1] * on[1]);
        if turn.abs() < 1e-4 || turn.abs() > 3.1 {
            keep(&mut new);
            continue;
        }
        let asked = if flat { size } else { size * libm::tan(0.5 * turn.abs()) };
        let goes = asked.min(0.499 * a.min(b));
        let bend = if flat { 0.0 } else { libm::tan(0.25 * turn) };
        new.points.push([x + goes * back[0], y + goes * back[1], bend]);
        new.points.push([x + goes * on[0], y + goes * on[1], 0.0]);
        for (new, old) in [(&mut new.names, names), (&mut new.ids, ids)] {
            new.push(format!("{}, corner", old[i]).into());
            new.push(old[i].clone());
        }
    }
    new
}

/// An open line goes on this far, straight from both ends.
pub(super) fn go_on(line: &mut Line, far: f64) {
    let n = line.points.len();
    let [first, last] = ends_of(&line.points);
    let (Some(first), Some(last)) = (first, last) else {
        return;
    };
    let to = |[at, way]: [P2; 2]| [0, 1].map(|k| at[k] + far * way[k]);
    let ([x, y], [u, v]) = (to(first), to(last));
    line.points[n - 1][2] = 0.0;
    line.points.push([u, v, LIFTED]);
    line.points.insert(0, [x, y, 0.0]);
    for names in [&mut line.names, &mut line.ids] {
        if !names.is_empty() {
            names.insert(0, "before".into());
            names.push("beyond".into());
        }
    }
}

/// Where an open line ends, and which way out of it that is. None for a closed one.
fn ends_of(points: &[LinePoint]) -> [Option<[P2; 2]>; 2] {
    let n = points.len();
    if points[0][..2] == points[n - 1][..2] {
        return [None; 2];
    }
    let end = |i: usize, t: f64| {
        let (ends, bend) = side(points, i);
        line::along(ends, bend, t)
    };
    let ([a, from], [b, to]) = (end(0, 0.0), end(n - 2, 1.0));
    [Some([a, from.map(|x| -x)]), Some([b, to])]
}

/// The ends of lines this wide to each side that no other part of them lies on.
fn free_ends(lines: &[Line], half: f64) -> Vec<End> {
    let of = |(i, line): (usize, &Line)| {
        let n = line.points.len();
        let own = ends_of(&line.points).into_iter().zip([0, n - 2]);
        let is_free = |([at, way], own): &([P2; 2], usize)| {
            let p = [0, 1].map(|k| at[k] + 0.5 * half * way[k]);
            lines.iter().enumerate().all(|(k, line)| {
                let all = sides(&line.points).filter(|side| (i, *own) != (k, *side));
                all.into_iter()
                    .all(|side| line::from_side(p, &line.points, side)[0] > half)
            })
        };
        let own = own.filter_map(|(end, own)| Some((end?, own)));
        own.filter(is_free)
            .map(|([at, way], own)| End { at, way, of: (i, own) })
            .collect::<Vec<_>>()
    };
    lines.iter().enumerate().flat_map(of).collect()
}

/// Where a line ends, which way it came there, and the line and the side that end.
struct End {
    at: P2,
    way: P2,
    of: (usize, usize),
}

/// Lines with their free ends, and apart from them each last side that has something else of them `near` the place this far `out` from its end.
#[expect(clippy::type_complexity)]
pub(super) fn ends_apart(
    mut lines: Vec<Line>,
    half: f64,
    out: f64,
    near: f64,
) -> (Vec<Line>, Vec<[P2; 2]>, Vec<(Line, Vec<[P2; 2]>)>) {
    let free = free_ends(&lines, half);
    let is_crowded = |end: &&End| {
        let p = [0, 1].map(|k| end.at[k] + out * end.way[k]);
        lines.iter().enumerate().any(|(k, line)| {
            let mut all = sides(&line.points).filter(|side| end.of != (k, *side));
            all.any(|side| line::from_side(p, &line.points, side)[0] < near)
        })
    };
    let mut apart: Vec<_> = free.iter().filter(is_crowded).map(|end| end.of).collect();
    apart.dedup();
    let ends = |of: &dyn Fn(&End) -> bool| -> Vec<[P2; 2]> {
        let all = free.iter().filter(|end| of(end));
        all.map(|end| [end.at, end.way]).collect()
    };
    if apart.is_empty() {
        return (lines, ends(&|_| true), vec![]);
    }
    // without ids a side goes by its number among all, which it would lose
    let all = lines.iter().map(|line| line.points.len()).sum::<usize>();
    let mut numbers = (0..all).map(|i| Arc::<str>::from(i.to_string()));
    for line in lines.iter_mut() {
        let own: Vec<_> = numbers.by_ref().take(line.points.len()).collect();
        if line.names.is_empty() {
            (line.names, line.ids) = (own.clone(), own);
        }
    }
    let part = |line: &Line, from: usize, to: usize| {
        let mut points = line.points[from..=to].to_vec();
        points[to - from][2] = LIFTED;
        let [names, ids] = [&line.names, &line.ids].map(|all| all[from..=to].to_vec());
        Line { points, names, ids }
    };
    let alone = apart.iter().map(|of| {
        let one = part(&lines[of.0], of.1, of.1 + 1);
        (one, ends(&|end| end.of == *of))
    });
    let mut alone: Vec<_> = alone.collect();
    let rest = lines.iter().enumerate().filter_map(|(i, line)| {
        let last = line.points.len() - 1;
        let from = usize::from(apart.contains(&(i, 0)));
        let to = last - usize::from(last > 0 && apart.contains(&(i, last - 1)));
        (from < to).then(|| part(line, from, to))
    });
    let rest: Vec<_> = rest.collect();
    if rest.is_empty() {
        let (one, its) = alone.remove(0);
        return (vec![one], its, alone);
    }
    (rest, ends(&|end| !apart.contains(&end.of)), alone)
}

/// Places all along open lines, close enough to see what they go over.
pub(super) fn along_lines(lines: &[Line]) -> Vec<P2> {
    const LOOKS: usize = 64;
    let many: usize = lines.iter().map(|line| sides(&line.points).count()).sum();
    let each = LOOKS.div_ceil(many.max(1));
    let of = |line: &Line| {
        let along = |i: usize| {
            let (ends, bend) = side(&line.points, i);
            (0..=each).map(move |k| line::along(ends, bend, k as f64 / each as f64)[0])
        };
        sides(&line.points).flat_map(along).collect::<Vec<_>>()
    };
    lines.iter().flat_map(of).collect()
}

/// For the sides and for the points of a drawn outline, as the shape counts them: what each is called in the list as it is written,
/// by its id or its place there. `flat` is how far its corners are cut off flat. The bool says whether the shape itself has these names.
pub fn drawn_names(text: &str, flat: f64) -> Result<([Vec<Arc<str>>; 2], bool)> {
    let (mut lines, has_ids) = called(text)?;
    if flat > 0.0 {
        lines = cut_corners(lines, flat);
    }
    let Line { names, ids, .. } = joined(lines);
    Ok(([names, ids], has_ids))
}

/// Where a point has no id, its place in the list is its name, counted through all lines.
fn called(text: &str) -> Result<(Vec<Line>, bool)> {
    let written = match text.trim() {
        "" => vec![],
        text => Value::read(text)?
            .outline()
            .context("An outline is a list of points [x, y]")?,
    };
    let has_ids = written.iter().flatten().any(|p| p.id.is_some());
    let mut many = 0;
    let mut lines = vec![];
    for points in &written {
        let name = |(i, id): (usize, &Option<Arc<str>>)| id.clone().unwrap_or_else(|| (many + i).to_string().into());
        let names: Vec<_> = points.iter().map(|p| &p.id).enumerate().map(name).collect();
        many += points.len();
        let least = if points.iter().any(|p| p.bend != 0.0) { 2 } else { 3 };
        ensure!(points.len() >= least, "A drawn outline needs at least 3 points");
        let points: Vec<LinePoint> = points.iter().map(|p| [p.at[0], p.at[1], p.bend]).collect();
        ensure!(
            points.iter().flatten().all(|x| x.is_finite()) && !points.iter().any(|p| is_lifted(p[2].abs())),
            "A point of the outline is no place"
        );
        let ids = names.clone();
        lines.push(Line { points, names, ids });
    }
    ensure!(!lines.is_empty(), "A drawn outline needs at least 3 points");
    // a line inside another is a hole, and one inside of that is no hole again
    for i in 0..lines.len() {
        let (ends, bend) = side(&lines[i].points, 0);
        let [at, _] = line::along(ends, bend, 0.5);
        let around = (0..lines.len()).filter(|k| *k != i && is_inside(&lines[*k].points, at));
        let is_hole = around.count() % 2 == 1;
        if (line::area(&lines[i].points) < 0.0) != is_hole {
            lines[i].turn_round();
        }
    }
    Ok((lines, has_ids))
}

fn way(a: P2, b: P2) -> (P2, f64) {
    let to = [b[0] - a[0], b[1] - a[1]];
    let long = libm::hypot(to[0], to[1]);
    (to.map(|x| x / long), long)
}

/// The largest corners that leave something of every side.
pub(super) fn corner_limit(points: &[LinePoint], round: bool) -> f64 {
    let uses: Vec<f64> = (0..points.len())
        .map(|i| {
            let [a, b] = ways(points, i);
            let turn = libm::atan2(a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1]); // above 0 at an outside corner
            match round {
                true => libm::tan(0.5 * turn.clamp(0.0, 3.0)),
                false => f64::from(u8::from(turn > 0.1)),
            }
        })
        .collect();
    let mut most = f64::INFINITY;
    for i in sides(points) {
        let need = uses[i] + uses[after(points, i)];
        let (ends, bend) = side(points, i);
        if need > 1e-6 {
            most = most.min(line::long(ends, bend) / need);
        }
        // one that bulges out gets smaller, and goes when it has no radius left
        if let Some((_, r)) = line::circle(ends, bend).filter(|_| round && bend > 0.0) {
            most = most.min(r);
        }
    }
    let most = if most.is_finite() { 0.999 * most } else { 0.0 };
    let near = NearSides::new(points);
    let fits = |r: f64| fits(points, &near, r);
    if !round || fits(most) {
        return most;
    }
    // a thin neck: no rounder than half of it, or the outline would turn inside out there
    let (mut low, mut high) = (0.0, most);
    for _ in 0..30 {
        let middle = 0.5 * (low + high);
        if fits(middle) { low = middle } else { high = middle }
    }
    0.98 * low
}

/// Whether the outline moved in by `r` is still that far from every side of the first.
fn fits(points: &[LinePoint], near: &NearSides, r: f64) -> bool {
    let inner = moved(points, r);
    sides(points).all(|i| {
        let ((was, bend), (now, bent)) = (side(points, i), side(&inner, i));
        let [a, b] = [was, now].map(|[a, b]| [b[0] - a[0], b[1] - a[1]]);
        let same_way = match bend == 0.0 {
            true => a[0] * b[0] + a[1] * b[1] >= 0.0,
            false => (libm::atan(bend) - libm::atan(bent)).abs() < 0.25 * PI,
        };
        same_way
            && [0.0, 0.25, 0.5, 0.75].iter().all(|s| {
                let [q, _] = line::along(now, bent, *s);
                near.all_beyond(q, 0.999 * r)
            })
    })
}

/// Every outside corner cut flat, this far back along each side. What is new is called after the point it replaces.
pub(super) fn cut_corners(lines: Vec<Line>, size: f64) -> Vec<Line> {
    let limit = corner_limit(&joined(lines.clone()).points, false);
    let size = size.min(limit);
    let cut = |Line { points, names, ids }: Line| {
        let is_cut: Vec<bool> = (0..points.len())
            .map(|i| {
                let [a, b] = ways(&points, i);
                let a = a.map(|x| -x); // back along the side before
                let (cross, along) = (a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1]);
                cross < -f64::sin(0.1) || along > 0.0 && cross < 0.0
            })
            .collect();
        let mut new = Line::default();
        for i in 0..points.len() {
            let k = before(&points, i);
            if is_cut[i] {
                let (ends, bend) = side(&points, k);
                let [[x, y], _] = match bend == 0.0 {
                    true => {
                        let (to, _) = way(ends[1], ends[0]);
                        [[0, 1].map(|k| ends[1][k] + size * to[k]), to]
                    }
                    false => line::along(ends, bend, 1.0 - size / line::long(ends, bend)),
                };
                new.points.push([x, y, 0.0]);
                for (new, old) in [(&mut new.names, &names), (&mut new.ids, &ids)] {
                    new.extend(old.get(i).map(|name| format!("{name}, corner").into()));
                }
            }
            let (ends, bend) = side(&points, i);
            let share = size / line::long(ends, bend);
            let gone = [i, after(&points, i)].map(|i| if is_cut[i] { share } else { 0.0 });
            let [x, y] = match (is_cut[i], bend == 0.0) {
                (false, _) => ends[0],
                (true, true) => {
                    let (to, _) = way(ends[0], ends[1]);
                    [0, 1].map(|k| ends[0][k] + size * to[k])
                }
                (true, false) => line::along(ends, bend, share)[0],
            };
            let bend = match gone == [0.0; 2] {
                true => bend,
                false => libm::tan(libm::atan(bend) * (1.0 - gone[0] - gone[1])),
            };
            new.points.push([x, y, bend]);
            new.names.extend(names.get(i).cloned());
            new.ids.extend(ids.get(i).cloned());
        }
        new
    };
    lines.into_iter().map(cut).collect()
}

/// Where each copy goes on the plane, how many degrees it is turned, and whether it is mirrored.
fn places(call: &Call, turn: f64) -> Vec<(P3, f64, bool)> {
    let many = call.number("count").clamp(1.0, 64.0) as u32;
    let mut all = vec![(ZERO, turn, false)];
    match call.word("copies") {
        "line" => {
            let step: P3 = call.numbers("step");
            all = (0..many)
                .map(|i| (step.map(|x| x * f64::from(i)), turn, false))
                .collect();
        }
        "ring" => {
            let center: P3 = call.numbers("ring_at");
            all.extend((1..many).map(|i| {
                let by = 360.0 * f64::from(i) / f64::from(many);
                (super::about(center, [0.0, 0.0, by], 1.0, ZERO), turn + by, false)
            }));
        }
        _ => {}
    }
    let at: P3 = call.numbers("mirror_at");
    for (axis, name) in ["x", "y"].into_iter().enumerate() {
        if call.word("mirror") != "none" && call.word("mirror").contains(name) {
            let more: Vec<_> = all
                .iter()
                .map(|(to, turn, mirrored)| {
                    let mut to = *to;
                    to[axis] = 2.0 * at[axis] - to[axis];
                    (to, if axis == 0 { -turn } else { 180.0 - turn }, !mirrored)
                })
                .collect();
            all.extend(more);
        }
    }
    all
}
